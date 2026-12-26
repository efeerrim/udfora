//! Header and footer codes such as `&LMahkeme&C&"Arial,Bold"&12Bilanço&RSayfa &P / &N`.

use udfora_document::{
    Block, Color, FieldElement, HeaderFooterKind, HeaderFooterSection, Inline, Paragraph,
    ParagraphStyle, TabAlignment, TabLeader, TabStop, TextAlignment, TextRun, TextStyle,
};

use super::findings::{self, Report};
use super::sheet::{HeaderFooterCodes, PrintSetup};
use super::styles::Theme;

/// Words that only introduce a page number, so they go when UYAP draws the number itself.
const PAGE_WORDS: [&str; 9] = [
    "sayfa",
    "page",
    "sf",
    "syf",
    "s",
    "of",
    "no",
    "toplam",
    "sayfanın",
];

type Line = Vec<Inline>;

#[derive(Debug, Default, Clone, PartialEq)]
struct Part {
    /// Lines of the left, centre and right section.
    sections: [Vec<Line>; 3],
    has_page_number: bool,
}

/// Headers and footers of one sheet, ready to be compared with those of the other sheets.
#[derive(Debug, Default, Clone, PartialEq)]
pub(super) struct SheetHeaders {
    header: Part,
    footer: Part,
    first: Option<(Part, Part)>,
}

impl SheetHeaders {
    pub fn read(
        print: &PrintSetup,
        sheet_name: &str,
        base: &TextStyle,
        theme: &Theme,
        report: &mut Report<'_>,
    ) -> Self {
        let mut reader = Reader {
            sheet_name,
            base,
            theme,
            report,
        };
        if print
            .even
            .as_ref()
            .is_some_and(|even| *even != print.odd && *even != HeaderFooterCodes::default())
        {
            reader.report.note(&findings::EVEN_HEADER, "headerFooter");
        }
        Self {
            header: reader.read(&print.odd.header),
            footer: reader.read(&print.odd.footer),
            first: print
                .first
                .as_ref()
                .map(|codes| (reader.read(&codes.header), reader.read(&codes.footer))),
        }
    }

    /// Document-wide header and footer, for workbooks whose sheets all agree.
    pub fn into_sections(
        self,
        width_pt: f64,
        report: &mut Report<'_>,
    ) -> (Vec<HeaderFooterSection>, Vec<HeaderFooterSection>) {
        let page_number_above = self.header.has_page_number && !self.footer.has_page_number;
        if page_number_above {
            report.note(&findings::PAGE_NUMBER_MOVED, "headerFooter");
        }
        let start_page = if self.first.is_some() { 2 } else { 1 };
        let mut footer_blocks = blocks(&self.footer, width_pt);
        if self.has_page_number() {
            footer_blocks.push(page_number());
        }
        let section = |kind, blocks: Vec<Block>| {
            (!blocks.is_empty())
                .then_some(HeaderFooterSection {
                    kind,
                    start_page,
                    blocks,
                })
                .into_iter()
                .collect()
        };
        (
            section(HeaderFooterKind::Header, blocks(&self.header, width_pt)),
            section(HeaderFooterKind::Footer, footer_blocks),
        )
    }

    /// Header and footer of the first page only, as blocks before and after the sheet.
    pub fn first_page_blocks(&self, width_pt: f64) -> (Vec<Block>, Vec<Block>) {
        match &self.first {
            Some((header, footer)) => (blocks(header, width_pt), blocks(footer, width_pt)),
            None => (Vec::new(), Vec::new()),
        }
    }

    /// Header and footer of every page, as blocks before and after the sheet.
    pub fn body_blocks(&self, width_pt: f64) -> (Vec<Block>, Vec<Block>) {
        (
            blocks(&self.header, width_pt),
            blocks(&self.footer, width_pt),
        )
    }

    pub fn has_page_number(&self) -> bool {
        self.header.has_page_number || self.footer.has_page_number
    }
}

/// Footer that only numbers the pages, for workbooks whose other headers went into the text.
pub(super) fn page_number_footer() -> HeaderFooterSection {
    HeaderFooterSection {
        kind: HeaderFooterKind::Footer,
        start_page: 1,
        blocks: vec![page_number()],
    }
}

fn page_number() -> Block {
    Block::Paragraph(Paragraph {
        inlines: vec![Inline::Field(FieldElement {
            name: "PAGE".to_string(),
            field_type: Some("page_number".to_string()),
            group_name: None,
            display_text: String::new(),
            style: TextStyle::default(),
        })],
        ..Paragraph::default()
    })
}

struct Reader<'a, 'r, 'd> {
    sheet_name: &'a str,
    base: &'a TextStyle,
    theme: &'a Theme,
    report: &'r mut Report<'d>,
}

impl Reader<'_, '_, '_> {
    fn read(&mut self, codes: &str) -> Part {
        let mut part = Part::default();
        let mut section = 1usize;
        let mut style = self.base.clone();
        let mut lines = [(); 3].map(|()| vec![Line::new()]);
        let mut numbered = [(); 3].map(|()| vec![false]);
        let mut text = String::new();
        let mut rest = codes;
        // Every step either adds to `text` or first moves it into the current line.
        while let Some(ch) = rest.chars().next() {
            rest = &rest[ch.len_utf8()..];
            if ch != '&' && ch != '\n' {
                text.push(ch);
                continue;
            }
            let code = if ch == '&' { rest.chars().next() } else { None };
            if code == Some('&') {
                text.push('&');
                rest = &rest[1..];
                continue;
            }
            if code.is_some_and(|c| c.eq_ignore_ascii_case(&'a')) {
                text.push_str(self.sheet_name);
                rest = &rest[1..];
                continue;
            }
            flush(&mut text, &style, &mut lines[section]);
            if ch == '\n' {
                lines[section].push(Line::new());
                numbered[section].push(false);
                continue;
            }
            let Some(code) = code else {
                continue;
            };
            rest = &rest[code.len_utf8()..];
            let toggle = |flag: &mut Option<bool>| *flag = Some(*flag != Some(true));
            match code.to_ascii_uppercase() {
                'L' | 'C' | 'R' => {
                    section = match code.to_ascii_uppercase() {
                        'L' => 0,
                        'C' => 1,
                        _ => 2,
                    };
                    style = self.base.clone();
                }
                'P' => {
                    part.has_page_number = true;
                    if let Some(last) = numbered[section].last_mut() {
                        *last = true;
                    }
                    // `&P+1` shifts the number, which UDF cannot do; the offset is not text.
                    rest = skip_page_offset(rest);
                }
                'N' => {
                    self.report.note(&findings::PAGE_COUNT, "headerFooter");
                    if let Some(last) = numbered[section].last_mut() {
                        *last = true;
                    }
                }
                'D' | 'T' | 'F' | 'Z' => {
                    self.report.note(&findings::HEADER_VOLATILE, "headerFooter");
                }
                'G' => self.report.note(&findings::HEADER_PICTURE, "headerFooter"),
                'B' => toggle(&mut style.bold),
                'I' => toggle(&mut style.italic),
                'U' | 'E' => toggle(&mut style.underline),
                'S' => toggle(&mut style.strikethrough),
                '"' => {
                    let end = rest.find('"').unwrap_or(rest.len());
                    apply_font(&rest[..end], self.base, &mut style);
                    rest = rest.get(end + 1..).unwrap_or_default();
                }
                'K' => {
                    let length = rest.char_indices().nth(6).map_or(rest.len(), |(at, _)| at);
                    style.foreground = self.color(&rest[..length]);
                    rest = &rest[length..];
                }
                digit if digit.is_ascii_digit() => {
                    let more = rest.bytes().take(2).take_while(u8::is_ascii_digit).count();
                    let size: f64 = format!("{digit}{}", &rest[..more]).parse().unwrap_or(0.0);
                    if (1.0..=409.0).contains(&size) {
                        style.font_size_pt = Some(size);
                    }
                    rest = &rest[more..];
                }
                // Outline, shadow, superscript and subscript only change the look.
                _ => {}
            }
        }
        flush(&mut text, &style, &mut lines[section]);

        for (section, (lines, numbered)) in lines.into_iter().zip(numbered).enumerate() {
            part.sections[section] = lines
                .into_iter()
                .zip(numbered)
                .map(|(line, numbered)| {
                    if numbered && !line.is_empty() && only_introduces_number(&line) {
                        self.report.note(&findings::PAGE_LABEL, "headerFooter");
                        Line::new()
                    } else {
                        line
                    }
                })
                .collect();
            while part.sections[section].last().is_some_and(Vec::is_empty) {
                part.sections[section].pop();
            }
        }
        part
    }

    /// `RRGGBB`, or a theme slot with a tint such as `01+024`.
    fn color(&self, code: &str) -> Option<Color> {
        if code.len() == 6 && code.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Color::from_hex(code);
        }
        let index: usize = code.get(..2)?.parse().ok()?;
        let tint: f64 = code.get(2..)?.parse().ok()?;
        self.theme.color(index, tint / 100.0)
    }
}

fn flush(text: &mut String, style: &TextStyle, lines: &mut [Line]) {
    let text = std::mem::take(text);
    if let Some(line) = lines.last_mut()
        && !text.is_empty()
    {
        line.push(Inline::TextRun(TextRun {
            text,
            style: style.clone(),
        }));
    }
}

fn skip_page_offset(rest: &str) -> &str {
    let Some(digits) = rest.strip_prefix(['+', '-']) else {
        return rest;
    };
    let count = digits.bytes().take_while(u8::is_ascii_digit).count();
    if count == 0 { rest } else { &digits[count..] }
}

fn apply_font(code: &str, base: &TextStyle, style: &mut TextStyle) {
    let (family, variant) = code.split_once(',').unwrap_or((code, ""));
    // A dash stands for the default font of the workbook.
    style.font_family = match family.trim() {
        "" | "-" => base.font_family.clone(),
        name => Some(name.to_string()),
    };
    let variant = variant.to_lowercase();
    style.bold = Some(variant.contains("bold") || variant.contains("kalın"));
    style.italic = Some(
        ["italic", "oblique", "italik", "i̇talik"]
            .iter()
            .any(|v| variant.contains(v)),
    );
}

fn only_introduces_number(line: &[Inline]) -> bool {
    let text: String = line
        .iter()
        .map(|i| match i {
            Inline::TextRun(run) => run.text.to_lowercase(),
            _ => String::new(),
        })
        .collect();
    text.split(|c: char| !c.is_alphanumeric())
        .filter(|word| !word.is_empty())
        .all(|word| PAGE_WORDS.contains(&word))
}

fn blocks(part: &Part, width_pt: f64) -> Vec<Block> {
    let filled: Vec<usize> = (0..3)
        .filter(|s| part.sections[*s].iter().any(|line| !line.is_empty()))
        .collect();
    let paragraph = |alignment: TextAlignment, tabs: Vec<TabStop>, inlines: Line| {
        Block::Paragraph(Paragraph {
            style: ParagraphStyle {
                alignment: Some(alignment),
                tabs,
                ..ParagraphStyle::default()
            },
            inlines,
            ..Paragraph::default()
        })
    };
    if let [only] = filled[..] {
        let alignment = [
            TextAlignment::Left,
            TextAlignment::Center,
            TextAlignment::Right,
        ][only];
        return part.sections[only]
            .iter()
            .map(|line| paragraph(alignment, Vec::new(), line.clone()))
            .collect();
    }

    // Sections that share a line are set with tab stops at the centre and the right edge.
    let height = part.sections.iter().map(Vec::len).max().unwrap_or(0);
    (0..height)
        .map(|index| {
            let mut inlines = Line::new();
            for (at, section) in part.sections.iter().enumerate() {
                if at > 0 {
                    inlines.push(Inline::Tab);
                }
                inlines.extend(section.get(index).cloned().unwrap_or_default());
            }
            while inlines.last() == Some(&Inline::Tab) {
                inlines.pop();
            }
            let stop = |position_pt: f64, alignment: TabAlignment| TabStop {
                position_pt,
                alignment,
                leader: TabLeader::None,
            };
            let tabs = vec![
                stop(width_pt / 2.0, TabAlignment::Center),
                stop(width_pt, TabAlignment::Right),
            ];
            paragraph(TextAlignment::Left, tabs, inlines)
        })
        .collect()
}
