//! List and heading numbering: counters, label formatting and label indents.

use std::collections::HashMap;

use super::styles::Resolved;
use super::xml::{
    FO, LOEXT, Ns, STYLE, TEXT, XNode, attr, attr_is, attr_pt, attr_usize, child, elements, kind,
};

pub(super) const MAX_LIST_LEVEL: usize = 10;
/// Beyond this, letter labels such as `aaaa…` stop being meaningful and would grow without bound.
const MAX_LETTER_VALUE: u32 = 26 * 20;

type Counters = [Option<u32>; MAX_LIST_LEVEL];

struct ListRun {
    style: Option<String>,
    counters: Counters,
    paragraphs: usize,
}

/// Remembers the numbering of every list, because later lists may continue earlier ones.
#[derive(Default)]
pub(super) struct ListTracker {
    runs: Vec<ListRun>,
    by_id: HashMap<String, usize>,
    outline: Counters,
}

impl ListTracker {
    pub(super) fn start(&mut self, style: Option<&str>, id: Option<&str>) -> usize {
        self.runs.push(ListRun {
            style: style.map(ToString::to_string),
            counters: Counters::default(),
            paragraphs: 0,
        });
        let run = self.runs.len() - 1;
        self.remember(id, run);
        run
    }

    pub(super) fn remember(&mut self, id: Option<&str>, run: usize) {
        if let Some(id) = id {
            self.by_id.insert(id.to_string(), run);
        }
    }

    pub(super) fn by_id(&self, id: &str) -> Option<usize> {
        self.by_id.get(id).copied()
    }

    /// `text:continue-numbering` only applies when the previous list has the same style.
    pub(super) fn previous(&self, style: Option<&str>) -> Option<usize> {
        let last = self.runs.len().checked_sub(1)?;
        (self.runs[last].style.as_deref() == style).then_some(last)
    }

    pub(super) fn paragraphs(&self, run: usize) -> usize {
        self.runs[run].paragraphs
    }

    /// A second sub-list inside the same item starts again.
    pub(super) fn restart_from(&mut self, run: usize, level: usize) {
        self.runs[run].counters[level - 1..].fill(None);
    }

    /// A paragraph without a number still ends the numbering of deeper levels.
    pub(super) fn pass(&mut self, run: usize, level: usize) {
        self.runs[run].paragraphs += 1;
        self.runs[run].counters[level..].fill(None);
    }

    pub(super) fn advance(
        &mut self,
        run: usize,
        level: usize,
        restart: Option<u32>,
        style: &LevelStyle<'_>,
    ) {
        self.pass(run, level);
        step(&mut self.runs[run].counters, level, restart, style);
    }

    pub(super) fn label(&self, run: usize, level: usize, style: Option<XNode<'_>>) -> Label {
        format_label(&self.runs[run].counters, level, style)
    }

    pub(super) fn outline_label(
        &mut self,
        outline: XNode<'_>,
        level: usize,
        restart: Option<u32>,
    ) -> Label {
        self.outline[level..].fill(None);
        let style = LevelStyle::find(Some(outline), level);
        step(&mut self.outline, level, restart, &style);
        format_label(&self.outline, level, Some(outline))
    }
}

fn step(counters: &mut Counters, level: usize, restart: Option<u32>, style: &LevelStyle<'_>) {
    let slot = &mut counters[level - 1];
    *slot = Some(match (restart, *slot) {
        (Some(value), _) => value,
        (None, Some(previous)) => previous.saturating_add(1),
        (None, None) => style.start(),
    });
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub(super) struct Label {
    pub(super) text: String,
    pub(super) unknown_format: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum LabelGap {
    Tab,
    Space,
    None,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct LevelIndent {
    pub(super) left_pt: Option<f64>,
    /// Negative when the label hangs to the left of the text.
    pub(super) first_line_pt: Option<f64>,
    pub(super) gap: LabelGap,
    /// Old style indents are added to the paragraph's own margin instead of replacing it.
    pub(super) adds_to_paragraph: bool,
}

/// One `text:list-level-style-*` element, or the application default when it is missing.
#[derive(Clone, Copy)]
pub(super) struct LevelStyle<'a> {
    node: Option<XNode<'a>>,
    list_has_style: bool,
}

impl<'a> LevelStyle<'a> {
    pub(super) fn find(list: Option<XNode<'a>>, level: usize) -> Self {
        let node =
            list.and_then(|l| elements(l).find(|n| attr_usize(*n, TEXT, "level") == Some(level)));
        Self {
            node,
            list_has_style: list.is_some(),
        }
    }

    /// The bullet character, or `None` for a numbered level.
    pub(super) fn bullet(&self) -> Option<&'a str> {
        match self.node.map(kind) {
            Some((Ns::Text, "list-level-style-bullet")) => Some(
                self.attr("bullet-char")
                    .filter(|c| !c.is_empty())
                    .unwrap_or("•"),
            ),
            Some((Ns::Text, "list-level-style-image")) => Some("•"),
            Some(_) => None,
            None => (!self.list_has_style).then_some("•"),
        }
    }

    pub(super) fn text_style(&self) -> Option<&'a str> {
        self.attr("style-name")
    }

    pub(super) fn is_plain_decimal(&self) -> bool {
        self.number_format() == "1"
            && self.start() == 1
            && self.display_levels() == 1
            && matches!(self.affixes(), ("", "." | ")"))
            && self.pattern().is_none_or(|p| matches!(p, "%1%." | "%1%)"))
    }

    pub(super) fn native_number_type(&self) -> &'static str {
        match self.affixes().1 {
            ")" => "NUMBER_TYPE_NUMBER_PARANTHESE",
            _ => "NUMBER_TYPE_NUMBER_DOT",
        }
    }

    pub(super) fn indent(&self) -> LevelIndent {
        let none = LevelIndent {
            left_pt: None,
            first_line_pt: None,
            gap: LabelGap::Space,
            adds_to_paragraph: false,
        };
        let Some(props) = self
            .node
            .and_then(|n| child(n, STYLE, "list-level-properties"))
        else {
            return none;
        };
        if let Some(align) = child(props, STYLE, "list-level-label-alignment") {
            let left_pt = attr_pt(align, FO, "margin-left");
            let first_line_pt = attr_pt(align, FO, "text-indent");
            let gap = match attr(align, TEXT, "label-followed-by") {
                Some("nothing") => LabelGap::None,
                Some("space") => LabelGap::Space,
                _ if first_line_pt.is_some_and(|v| v < 0.0) => LabelGap::Tab,
                _ => LabelGap::Space,
            };
            return LevelIndent {
                left_pt,
                first_line_pt,
                gap,
                adds_to_paragraph: false,
            };
        }
        let before = attr_pt(props, TEXT, "space-before").unwrap_or(0.0);
        let label_width = attr_pt(props, TEXT, "min-label-width").unwrap_or(0.0);
        LevelIndent {
            left_pt: Some(before + label_width),
            first_line_pt: Some(-label_width),
            gap: if label_width > 0.0 {
                LabelGap::Tab
            } else {
                LabelGap::Space
            },
            adds_to_paragraph: true,
        }
    }

    fn attr(&self, name: &str) -> Option<&'a str> {
        self.node.and_then(|n| attr(n, TEXT, name))
    }

    fn style_attr(&self, name: &str) -> Option<&'a str> {
        self.node.and_then(|n| attr(n, STYLE, name))
    }

    fn start(&self) -> u32 {
        self.attr("start-value")
            .and_then(|v| v.parse().ok())
            .unwrap_or(1)
    }

    fn number_format(&self) -> &'a str {
        match self.node {
            Some(_) => self.style_attr("num-format").unwrap_or(""),
            None => "1",
        }
    }

    fn display_levels(&self) -> usize {
        self.attr("display-levels")
            .and_then(|v| v.parse().ok())
            .unwrap_or(1)
    }

    fn affixes(&self) -> (&'a str, &'a str) {
        match self.node {
            Some(_) => (
                self.style_attr("num-prefix").unwrap_or(""),
                self.style_attr("num-suffix").unwrap_or(""),
            ),
            None => ("", "."),
        }
    }

    /// `%1%.%2%)`: written by recent LibreOffice versions and more precise than prefix and suffix.
    fn pattern(&self) -> Option<&'a str> {
        self.style_attr("num-list-format")
            .or_else(|| self.node.and_then(|n| attr(n, LOEXT, "num-list-format")))
    }

    fn letters_repeat(&self) -> bool {
        self.node
            .is_some_and(|n| attr_is(n, STYLE, "num-letter-sync", "true"))
    }
}

fn format_label(counters: &Counters, level: usize, list: Option<XNode<'_>>) -> Label {
    let own = LevelStyle::find(list, level);
    let mut unknown_format = false;
    let mut number_at = |at: usize| -> Option<String> {
        let style = LevelStyle::find(list, at);
        let format = style.number_format();
        if format.is_empty() {
            return None;
        }
        let value = counters[at - 1].unwrap_or_else(|| style.start());
        Some(
            format_number(value, format, style.letters_repeat()).unwrap_or_else(|| {
                unknown_format = true;
                value.to_string()
            }),
        )
    };

    let text = if let Some(pattern) = own.pattern() {
        expand_pattern(pattern, &mut number_at)
    } else {
        let numbers = if own.number_format().is_empty() {
            String::new()
        } else {
            let first = (level + 1).saturating_sub(own.display_levels()).max(1);
            (first..=level)
                .filter_map(&mut number_at)
                .collect::<Vec<_>>()
                .join(".")
        };
        let (prefix, suffix) = own.affixes();
        format!("{prefix}{numbers}{suffix}")
    };
    Label {
        text,
        unknown_format,
    }
}

fn expand_pattern(pattern: &str, number_at: &mut dyn FnMut(usize) -> Option<String>) -> String {
    let mut out = String::new();
    let mut rest = pattern;
    while let Some(start) = rest.find('%') {
        out.push_str(&rest[..start]);
        let after = &rest[start + 1..];
        let placeholder = after.find('%').and_then(|end| {
            let level = after[..end].parse::<usize>().ok()?;
            (1..=MAX_LIST_LEVEL)
                .contains(&level)
                .then_some((level, end))
        });
        match placeholder {
            Some((level, end)) => {
                out.push_str(&number_at(level).unwrap_or_default());
                rest = &after[end + 1..];
            }
            None => {
                out.push('%');
                rest = after;
            }
        }
    }
    out.push_str(rest);
    out
}

fn format_number(value: u32, format: &str, letters_repeat: bool) -> Option<String> {
    match format {
        "1" => Some(value.to_string()),
        "01, 02, 03, ..." => Some(format!("{value:02}")),
        "a" => letters(value, letters_repeat),
        "A" => letters(value, letters_repeat).map(|s| s.to_uppercase()),
        "i" => roman(value).map(|s| s.to_lowercase()),
        "I" => roman(value),
        _ => None,
    }
}

fn letters(value: u32, repeat: bool) -> Option<String> {
    if value == 0 || value > MAX_LETTER_VALUE {
        return None;
    }
    let letter = |index: u32| char::from(b'a' + (index % 26) as u8);
    if repeat {
        let count = (value - 1) / 26 + 1;
        return Some((0..count).map(|_| letter(value - 1)).collect());
    }
    let mut rest = value;
    let mut reversed = Vec::new();
    while rest > 0 {
        reversed.push(letter(rest - 1));
        rest = (rest - 1) / 26;
    }
    Some(reversed.iter().rev().collect())
}

fn roman(mut value: u32) -> Option<String> {
    const DIGITS: [(u32, &str); 13] = [
        (1000, "M"),
        (900, "CM"),
        (500, "D"),
        (400, "CD"),
        (100, "C"),
        (90, "XC"),
        (50, "L"),
        (40, "XL"),
        (10, "X"),
        (9, "IX"),
        (5, "V"),
        (4, "IV"),
        (1, "I"),
    ];
    if !(1..4_000).contains(&value) {
        return None;
    }
    let mut out = String::new();
    for (weight, digits) in DIGITS {
        while value >= weight {
            out.push_str(digits);
            value -= weight;
        }
    }
    Some(out)
}

/// Maps a bullet character to the UYAP bullet that looks the same.
///
/// `None` means UYAP has no equivalent and the character itself has to be written.
pub(super) fn native_bullet(bullet: &str) -> Option<&'static str> {
    let c = bullet.chars().next()?;
    Some(match c {
        '•' | '●' | '∙' | '·' | '\u{F0B7}' | '\u{F06C}' => "BULLET_TYPE_ELLIPSE",
        '▪' | '■' | '\u{F0A7}' | '\u{F06E}' => "BULLET_TYPE_RECTANGLE",
        '➢' | '➔' | '►' | '\u{F0D8}' | '\u{F0E0}' => "BULLET_TYPE_ARROW",
        '◆' | '♦' | '❖' | '\u{F076}' | '\u{F075}' => "BULLET_TYPE_DIAMOND",
        // Other private-use characters only have a shape in the symbol font of the source, and UDF
        // cannot store characters outside the BMP.
        '\u{E000}'..='\u{F8FF}' | '\u{10000}'.. => "BULLET_TYPE_ELLIPSE",
        _ => return None,
    })
}

/// Heading level that takes part in chapter numbering, following LibreOffice.
pub(super) fn outline_level(node: XNode<'_>, style: &Resolved) -> Option<usize> {
    if attr_is(node, TEXT, "is-list-header", "true")
        || style.list_style.as_deref().is_some_and(str::is_empty)
    {
        return None;
    }
    let stated = (kind(node) == (Ns::Text, "h"))
        .then(|| attr_usize(node, TEXT, "outline-level").unwrap_or(1));
    stated
        .or(style.outline_level)
        .filter(|l| (1..=MAX_LIST_LEVEL).contains(l))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn letters_and_roman_numbers_match_the_source_application() {
        assert_eq!(letters(26, false).as_deref(), Some("z"));
        assert_eq!(letters(27, false).as_deref(), Some("aa"));
        assert_eq!(letters(28, false).as_deref(), Some("ab"));
        assert_eq!(letters(28, true).as_deref(), Some("bb"));
        assert_eq!(letters(u32::MAX, true), None);
        assert_eq!(roman(1994).as_deref(), Some("MCMXCIV"));
        assert_eq!(roman(0), None);
    }

    #[test]
    fn number_patterns_keep_text_around_placeholders() {
        let mut number = |level: usize| Some(format!("n{level}"));
        assert_eq!(
            expand_pattern("Madde %1%/%2%) %", &mut number),
            "Madde n1/n2) %"
        );
        assert_eq!(expand_pattern("%99% %x%", &mut number), "%99% %x%");
    }
}
