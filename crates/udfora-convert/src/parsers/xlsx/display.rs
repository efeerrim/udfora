//! Turns a stored cell value into the text Excel shows for it.

use udfora_document::{Hyperlink, Inline, TextRun, TextStyle, UnsupportedElement};

use super::findings::{self, Report};
use super::number_format::{Conventions, Exactness, NumberFormat, Rendered, TextDisplay};
use super::package::limit;
use super::sheet::{Cell, RichText, Run, Value};
use super::styles::{CellStyle, Font, FormatSource, Script, Styles};
use crate::error::Result;

const DEFAULT_FONT_SIZE_PT: f64 = 11.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Kind {
    Text,
    Number,
    /// Logical values and errors, which Excel centres by default.
    Centered,
}

#[derive(Debug, Clone)]
pub(super) struct Display {
    pub inlines: Vec<Inline>,
    pub kind: Kind,
    /// Estimated width of the longest line at full size.
    pub width_pt: f64,
}

impl Display {
    /// Turns the text into a link without touching line breaks.
    pub fn link_to(&mut self, target: &str) {
        for inline in &mut self.inlines {
            if let Inline::TextRun(run) = inline {
                *inline = Inline::Hyperlink(Hyperlink {
                    target: target.to_string(),
                    runs: vec![run.clone()],
                });
            }
        }
    }
}

pub(super) struct Displayer<'a> {
    pub styles: &'a Styles,
    pub shared: &'a [RichText],
    pub conventions: Conventions,
    pub date1904: bool,
    /// One shared string can be used by every cell, so the produced text is bounded, not the
    /// stored one.
    pub text_budget: usize,
}

impl Displayer<'_> {
    /// `None` when Excel shows nothing for the cell.
    pub fn display(
        &mut self,
        cell: &Cell,
        position: (u32, u32),
        show_zeros: bool,
        report: &mut Report<'_>,
    ) -> Result<Option<Display>> {
        let style = match self.styles.cell(cell.style) {
            Some(style) => style,
            None => {
                if cell.value != Value::Blank {
                    report.note_cell(&findings::NUMBER_FORMAT_UNDECLARED, position);
                }
                self.styles.fallback_cell()
            }
        };
        let turkish = self.conventions == Conventions::Turkish;
        let plain = |text: String| -> RichText { vec![Run { text, font: None }] };
        let (runs, kind) = match &cell.value {
            Value::Blank => return Ok(None),
            Value::Number(value) if *value == 0.0 && !show_zeros => {
                report.note_cell(&findings::ZERO_HIDDEN, position);
                return Ok(None);
            }
            Value::Number(value) => {
                let shown = self.number(*value, style, position, report);
                if shown.text.is_empty() {
                    let finding = if *value == 0.0 {
                        &findings::ZERO_HIDDEN
                    } else {
                        &findings::VALUE_HIDDEN
                    };
                    report.note_cell(finding, position);
                    return Ok(None);
                }
                let font = shown.color.map(|color| {
                    let mut font = style.font.clone();
                    font.style.foreground = Some(color);
                    font
                });
                let text = shown.text;
                (vec![Run { text, font }], Kind::Number)
            }
            Value::Shared(index) => match self.shared.get(*index) {
                Some(text) => (self.text(text, style, position, report), Kind::Text),
                None => {
                    report.note_cell(&findings::UNREADABLE_VALUE, position);
                    return Ok(Some(placeholder("v", "[okunamayan değer]")));
                }
            },
            Value::Text(text) => (self.text(text, style, position, report), Kind::Text),
            Value::Bool(value) => {
                let text = match (value, turkish) {
                    (true, true) => "DOĞRU",
                    (false, true) => "YANLIŞ",
                    (true, false) => "TRUE",
                    (false, false) => "FALSE",
                };
                (plain(text.to_string()), Kind::Centered)
            }
            Value::ErrorCode(code) => {
                let text = if turkish { turkish_error(code) } else { code };
                (plain(text.to_string()), Kind::Centered)
            }
            Value::Unreadable(raw) => {
                report.note_cell(&findings::UNREADABLE_VALUE, position);
                (plain(raw.clone()), Kind::Text)
            }
            Value::MissingResult => {
                report.note_cell(&findings::FORMULA_WITHOUT_VALUE, position);
                return Ok(Some(placeholder("f", "[formül sonucu yok]")));
            }
            Value::EmbeddedObject => {
                report.note_cell(&findings::RICH_VALUE, position);
                return Ok(Some(placeholder("c", "[hücre içi resim]")));
            }
        };
        if runs.iter().all(|r| r.text.is_empty()) {
            return Ok(None);
        }

        let length: usize = runs.iter().map(|r| r.text.len()).sum();
        self.text_budget = self
            .text_budget
            .checked_sub(length)
            .ok_or_else(|| limit("XLSX text exceeds the output size limit"))?;
        Ok(Some(to_display(&runs, &style.font, kind, position, report)))
    }

    fn number(
        &self,
        value: f64,
        style: &CellStyle,
        position: (u32, u32),
        report: &mut Report<'_>,
    ) -> Rendered {
        let shown = match self.styles.format(style) {
            FormatSource::Known(format) => format.render(value, self.date1904),
            FormatSource::CurrencyWithoutSymbol(format) => {
                report.note_cell(&findings::CURRENCY_SYMBOL_UNKNOWN, position);
                format.render(value, self.date1904)
            }
            FormatSource::Undeclared => {
                report.note_cell(&findings::NUMBER_FORMAT_UNDECLARED, position);
                NumberFormat::general(self.conventions).render(value, self.date1904)
            }
        };
        match shown.exactness {
            Exactness::Exact => {}
            Exactness::Approximate => {
                report.note_cell(&findings::NUMBER_FORMAT_APPROXIMATED, position);
            }
            Exactness::InvalidDate => report.note_cell(&findings::DATE_OUT_OF_RANGE, position),
            Exactness::Unsupported => {
                report.note_cell(&findings::NUMBER_FORMAT_UNSUPPORTED, position);
            }
        }
        if shown.region_dependent && self.conventions == Conventions::Unstated {
            report.note_cell(&findings::REGION_UNSTATED, position);
        }
        if shown.rounded {
            report.note_cell(&findings::GENERAL_ROUNDED, position);
        }
        shown
    }

    /// Applies the text section of the number format, such as `"Sn. "@`.
    fn text(
        &self,
        text: &RichText,
        style: &CellStyle,
        position: (u32, u32),
        report: &mut Report<'_>,
    ) -> RichText {
        let (FormatSource::Known(format) | FormatSource::CurrencyWithoutSymbol(format)) =
            self.styles.format(style)
        else {
            return text.clone();
        };
        let color = format.text_color();
        let colored = |run: &Run| {
            let mut run = run.clone();
            if let Some(color) = color {
                let mut font = run.font.unwrap_or_else(|| style.font.clone());
                font.style.foreground = Some(color);
                run.font = Some(font);
            }
            run
        };
        let literal = |text: String| colored(&Run { text, font: None });
        match format.text_display() {
            TextDisplay::AsIs => text.iter().map(colored).collect(),
            TextDisplay::Wrapped { prefix, suffix } => {
                let mut runs = vec![literal(prefix)];
                runs.extend(text.iter().map(colored));
                runs.push(literal(suffix));
                runs
            }
            TextDisplay::Replaced(shown) => {
                report.note_cell(&findings::VALUE_HIDDEN, position);
                vec![literal(shown)]
            }
        }
    }
}

/// Stands where content could not be produced, so that a forced conversion still shows the gap.
fn placeholder(tag: &str, text: &str) -> Display {
    Display {
        inlines: vec![Inline::Unsupported(UnsupportedElement {
            source_tag: tag.to_string(),
            reason: "no displayable value stored in the file".to_string(),
            fallback_text: Some(text.to_string()),
        })],
        kind: Kind::Text,
        width_pt: text_width_pt(text, &TextStyle::default()),
    }
}

fn turkish_error(code: &str) -> &str {
    match code {
        "#N/A" => "#YOK",
        "#DIV/0!" => "#SAYI/0!",
        "#VALUE!" => "#DEĞER!",
        "#REF!" => "#BAŞV!",
        "#NAME?" => "#AD?",
        "#NUM!" => "#SAYI!",
        "#NULL!" => "#BOŞ!",
        other => other,
    }
}

fn to_display(
    runs: &[Run],
    cell_font: &Font,
    kind: Kind,
    position: (u32, u32),
    report: &mut Report<'_>,
) -> Display {
    let mut inlines = Vec::new();
    let mut line_width = 0.0f64;
    let mut width_pt = 0.0f64;
    for run in runs {
        let font = run.font.as_ref().unwrap_or(cell_font);
        let raised = font.script.and_then(|script| in_script(&run.text, script));
        if font.script.is_some() && raised.is_none() {
            report.note_cell(&findings::SCRIPT_TEXT, position);
        }
        let text = raised.as_deref().unwrap_or(&run.text);
        let style = run
            .font
            .as_ref()
            .map(|f| f.style.clone())
            .unwrap_or_default();
        for (index, line) in text.split('\n').enumerate() {
            if index > 0 {
                inlines.push(Inline::LineBreak);
                line_width = 0.0;
            }
            if !line.is_empty() {
                line_width += text_width_pt(line, &font.style);
                width_pt = width_pt.max(line_width);
                inlines.push(Inline::TextRun(TextRun {
                    text: line.to_string(),
                    style: style.clone(),
                }));
            }
        }
    }
    Display {
        inlines,
        kind,
        width_pt,
    }
}

/// UDF has no raised text, and "10" followed by a flattened "3" would read as 103. Digits and
/// signs therefore become the matching Unicode characters; other text returns `None`.
fn in_script(text: &str, script: Script) -> Option<String> {
    const PLAIN: &str = "0123456789+-=()";
    let raised = match script {
        Script::Superscript => "⁰¹²³⁴⁵⁶⁷⁸⁹⁺⁻⁼⁽⁾",
        Script::Subscript => "₀₁₂₃₄₅₆₇₈₉₊₋₌₍₎",
    };
    text.chars()
        .map(|c| match PLAIN.chars().position(|p| p == c) {
            Some(at) => raised.chars().nth(at),
            None => c.is_whitespace().then_some(c),
        })
        .collect()
}

/// Rough width of a line in a proportional sans-serif font. Errs on the wide side, because a
/// column that is slightly too wide is harmless and one that breaks a number is not.
pub(super) fn text_width_pt(text: &str, style: &TextStyle) -> f64 {
    let size = style.font_size_pt.unwrap_or(DEFAULT_FONT_SIZE_PT);
    let ems: f64 = text
        .chars()
        .map(|c| match c {
            'i' | 'ı' | 'j' | 'l' | '\'' | '|' => 0.25,
            ' ' | '.' | ',' | ':' | ';' | '!' | 't' | 'f' | 'r' | 'I' | 'İ' | '/' | '(' | ')'
            | '[' | ']' | '-' => 0.34,
            'm' | 'M' | 'W' | '%' | '@' => 0.89,
            'w' => 0.73,
            c if c.is_ascii_digit() => 0.556,
            c if c.is_uppercase() => 0.7,
            c if (c as u32) < 0x2E80 => 0.56,
            _ => 1.0,
        })
        .sum();
    ems * size * if style.bold == Some(true) { 1.07 } else { 1.0 }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn raised_digits_survive_as_unicode_and_letters_are_reported() {
        assert_eq!(in_script("3", Script::Superscript).as_deref(), Some("³"));
        assert_eq!(
            in_script("-12", Script::Superscript).as_deref(),
            Some("⁻¹²")
        );
        assert_eq!(in_script("2", Script::Subscript).as_deref(), Some("₂"));
        assert_eq!(in_script("er", Script::Superscript), None);
    }
}
