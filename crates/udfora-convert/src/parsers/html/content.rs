//! Questions about page content that both the converter and the sanitizer need answered the same
//! way: what a form field shows, which text a drawing contains, how a list item is numbered.

use super::css::contains_url;
use super::dom::{Dom, Element, Namespace, NodeData, NodeId};
use super::report::{self, Report};
use super::source::strip_prefix_ignore_case;
use super::style::{Marker, Style, TextCase};

/// Reports active content and references that are dropped wherever they appear.
pub(super) fn report_active_content(dom: &Dom, report: &mut Report) {
    for id in dom.all() {
        let Some(element) = dom.element(id) else {
            continue;
        };
        let line = dom.line(id);
        match element.name.as_str() {
            "script" => report.add(report::SCRIPT_IGNORED, line),
            "base" => report.add(report::BASE_OR_REFRESH_IGNORED, line),
            "meta"
                if element
                    .attr("http-equiv")
                    .is_some_and(|v| v.trim().eq_ignore_ascii_case("refresh")) =>
            {
                report.add(report::BASE_OR_REFRESH_IGNORED, line);
            }
            _ => {}
        }
        for (name, value) in element.attrs() {
            if name.len() > 2 && name.starts_with("on") {
                report.add(report::EVENT_HANDLER_IGNORED, line);
            } else if matches!(name, "href" | "xlink:href" | "action" | "formaction")
                && is_script_url(value)
            {
                report.add(report::SCRIPT_LINK_REMOVED, line);
            }
        }
    }
}

/// Address as a browser sees it: control characters and line breaks inside it do not count.
fn normalized_url(url: &str) -> String {
    url.trim_matches(|c: char| c.is_ascii_whitespace() || c.is_control())
        .chars()
        .filter(|c| !matches!(c, '\t' | '\n' | '\r'))
        .collect()
}

fn is_script_url(url: &str) -> bool {
    let url = normalized_url(url);
    ["javascript:", "vbscript:", "data:"]
        .iter()
        .any(|scheme| strip_prefix_ignore_case(&url, scheme).is_some())
}

pub(super) enum LinkKind {
    /// Safe to keep as a clickable link.
    Web(String),
    /// Reported separately by [`report_active_content`].
    Script,
    /// Local file, relative address or a place in the page.
    Other,
}

pub(super) fn classify_link(href: &str) -> LinkKind {
    let url = normalized_url(href);
    if is_script_url(&url) {
        return LinkKind::Script;
    }
    let is_web = ["http://", "https://", "mailto:"]
        .iter()
        .any(|scheme| strip_prefix_ignore_case(&url, scheme).is_some());
    if is_web && url.len() <= 2048 && !url.chars().any(char::is_control) {
        LinkKind::Web(url)
    } else {
        LinkKind::Other
    }
}

/// Elements whose text is never shown and never missed.
pub(super) fn is_metadata(element: &Element) -> bool {
    element.namespace == Namespace::Html
        && matches!(
            element.name.as_str(),
            "head"
                | "script"
                | "style"
                | "title"
                | "meta"
                | "link"
                | "base"
                | "template"
                | "param"
                | "source"
                | "track"
                | "area"
                | "datalist"
                | "noframes"
                | "noembed"
                | "basefont"
                | "bgsound"
        )
}

/// Whether the subtree holds anything a reader could see.
pub(super) fn has_content(dom: &Dom, root: NodeId) -> bool {
    let is_shown = |id: NodeId| {
        let stop = dom.parent(root);
        std::iter::successors(Some(id), |n| dom.parent(*n).filter(|p| Some(*p) != stop))
            .all(|n| dom.element(n).is_none_or(|e| !is_metadata(e)))
    };
    dom.descendants(root).any(|id| {
        let is_visible_kind = match dom.data(id) {
            NodeData::Text(text) => text.chars().any(|c| !c.is_whitespace()),
            NodeData::Element(e) => matches!(e.name.as_str(), "img" | "svg" | "object" | "embed"),
            NodeData::Document => false,
        };
        is_visible_kind && is_shown(id)
    })
}

/// Collapses all white space to single spaces.
pub(super) fn squeeze(text: &str) -> String {
    text.split_ascii_whitespace().collect::<Vec<_>>().join(" ")
}

/// Text that stands in for a drawing, formula, video or sound.
pub(super) fn graphic_text(dom: &Dom, node: NodeId) -> Option<String> {
    let element = dom.element(node)?;
    let text = if element.namespace == Namespace::Svg {
        let collect = |wanted: &[&str]| {
            dom.descendants(node)
                .filter(|id| {
                    dom.element(*id)
                        .is_some_and(|e| wanted.contains(&e.name.as_str()))
                })
                .map(|id| squeeze(&dom.text_content(id)))
                .filter(|t| !t.is_empty())
                .collect::<Vec<_>>()
                .join(" ")
        };
        let drawn = collect(&["text", "foreignobject"]);
        if drawn.is_empty() {
            collect(&["title", "desc"])
        } else {
            drawn
        }
    } else {
        squeeze(&dom.text_content(node))
    };
    let text = if text.is_empty() {
        element
            .attr("aria-label")
            .or_else(|| element.attr("alttext"))
            .or_else(|| element.attr("title"))
            .map(squeeze)
            .unwrap_or_default()
    } else {
        text
    };
    (!text.is_empty()).then_some(text)
}

/// Value shown by an `<input>`, `<select>` or `<textarea>`; `None` when it shows nothing.
pub(super) fn control_value(dom: &Dom, node: NodeId, report: &mut Report) -> Option<String> {
    let element = dom.element(node)?;
    let value = match element.name.as_str() {
        "textarea" => dom.text_content(node),
        "select" => selected_options(dom, node, element, report),
        "progress" | "meter" => {
            let maximum = element.attr("max").map_or("1", str::trim);
            element
                .attr("value")
                .map(|value| format!("{}/{maximum}", value.trim()))
                .unwrap_or_default()
        }
        _ => {
            let kind = element.attr("type").unwrap_or("text").to_ascii_lowercase();
            let checked = element.has_attr("checked");
            match kind.trim() {
                "hidden" | "image" => return None,
                "file" | "color" | "range" => String::new(),
                "checkbox" => if checked { "\u{2612}" } else { "\u{2610}" }.to_string(),
                "radio" => if checked { "\u{25C9}" } else { "\u{25CB}" }.to_string(),
                "password" => {
                    let length = element.attr("value").map_or(0, |v| v.chars().count());
                    "\u{2022}".repeat(length.min(32))
                }
                _ => element.attr("value").unwrap_or_default().to_string(),
            }
        }
    };
    report.add(report::FORM_CONTROL_FLATTENED, dom.line(node));
    Some(value).filter(|v| !v.trim().is_empty())
}

fn selected_options(dom: &Dom, node: NodeId, element: &Element, report: &mut Report) -> String {
    let options: Vec<NodeId> = dom
        .descendants(node)
        .filter(|id| dom.element(*id).is_some_and(|e| e.is_html("option")))
        .collect();
    let is_selected = |id: &NodeId| dom.element(*id).is_some_and(|e| e.has_attr("selected"));
    let is_box = element.has_attr("multiple")
        || element
            .attr("size")
            .and_then(|s| s.trim().parse::<u32>().ok())
            .is_some_and(|s| s > 1);
    let shown: Vec<NodeId> = if is_box {
        options.iter().copied().filter(is_selected).collect()
    } else {
        options
            .iter()
            .copied()
            .rfind(is_selected)
            .or_else(|| options.first().copied())
            .into_iter()
            .collect()
    };
    if shown.len() < options.len() {
        report.add(report::SELECT_OPTIONS_OMITTED, dom.line(node));
    }
    shown
        .iter()
        .map(|id| {
            let label = dom.element(*id).and_then(|e| e.attr("label"));
            label.map_or_else(|| squeeze(&dom.text_content(*id)), squeeze)
        })
        .filter(|t| !t.is_empty())
        .collect::<Vec<_>>()
        .join(", ")
}

/// Writes a list number in the given style, e.g. 4 as `iv`.
pub(super) fn format_number(number: i64, marker: Marker) -> String {
    match marker {
        Marker::DecimalLeadingZero => format!("{number:02}"),
        Marker::LowerLetter => letters(number, b'a'),
        Marker::UpperLetter => letters(number, b'A'),
        Marker::LowerRoman => roman(number).to_ascii_lowercase(),
        Marker::UpperRoman => roman(number),
        _ => number.to_string(),
    }
}

fn letters(number: i64, first: u8) -> String {
    if number < 1 {
        return number.to_string();
    }
    let mut rest = number;
    let mut out = Vec::new();
    while rest > 0 {
        rest -= 1;
        out.push(char::from(first + (rest % 26) as u8));
        rest /= 26;
    }
    out.iter().rev().collect()
}

fn roman(number: i64) -> String {
    const STEPS: [(i64, &str); 13] = [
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
    if !(1..4000).contains(&number) {
        return number.to_string();
    }
    let mut rest = number;
    let mut out = String::new();
    for (value, text) in STEPS {
        while rest >= value {
            out.push_str(text);
            rest -= value;
        }
    }
    out
}

pub(super) enum Generated {
    Text(String),
    /// Uses images, attributes or counters that cannot be reproduced reliably.
    Unsupported,
}

/// Evaluates a CSS `content` value. `ordinal` is the number of the surrounding list item, which
/// is what office and Google Docs exports count with `counter()`.
pub(super) fn generated_content(value: &str, ordinal: Option<i64>) -> Generated {
    let mut out = String::new();
    let mut rest = value.trim();
    while let Some(first) = rest.chars().next() {
        if first == '"' || first == '\'' {
            let body = &rest[1..];
            let Some(end) = body.find(first) else {
                return Generated::Unsupported;
            };
            out.push_str(&body[..end]);
            rest = body[end + 1..].trim_start();
        } else if let Some(arguments) = strip_prefix_ignore_case(rest, "counter(") {
            let (Some(end), Some(ordinal)) = (arguments.find(')'), ordinal) else {
                return Generated::Unsupported;
            };
            let style = arguments[..end].split(',').nth(1).unwrap_or("decimal");
            let marker = Marker::parse(&style.trim().to_ascii_lowercase());
            let Some(marker) = marker.filter(|m| m.is_numbered()) else {
                return Generated::Unsupported;
            };
            out.push_str(&format_number(ordinal, marker));
            rest = arguments[end + 1..].trim_start();
        } else {
            let keyword = rest.split_ascii_whitespace().next().unwrap_or_default();
            match keyword.to_ascii_lowercase().as_str() {
                "none" | "normal" | "initial" | "inherit" => {}
                "open-quote" => out.push('\u{201C}'),
                "close-quote" => out.push('\u{201D}'),
                _ => return Generated::Unsupported,
            }
            rest = rest[keyword.len()..].trim_start();
        }
    }
    if contains_url(value) {
        return Generated::Unsupported;
    }
    Generated::Text(out)
}

/// Unicode superscript or subscript form of numbers and signs. `None` when some character has no
/// such form, so that the text is never half converted.
pub(super) fn script_text(text: &str, superscript: bool) -> Option<String> {
    let mut converted = false;
    let result: Option<String> = text
        .chars()
        .map(|c| {
            let mapped = match (c, superscript) {
                ('0', true) => '\u{2070}',
                ('1', true) => '\u{B9}',
                ('2', true) => '\u{B2}',
                ('3', true) => '\u{B3}',
                ('4'..='9', true) => char::from_u32(0x2070 + c as u32 - '0' as u32)?,
                ('0'..='9', false) => char::from_u32(0x2080 + c as u32 - '0' as u32)?,
                ('+', true) => '\u{207A}',
                ('-' | '\u{2212}' | '\u{2013}', true) => '\u{207B}',
                ('=', true) => '\u{207C}',
                ('(', true) => '\u{207D}',
                (')', true) => '\u{207E}',
                ('n', true) => '\u{207F}',
                ('+', false) => '\u{208A}',
                ('-' | '\u{2212}' | '\u{2013}', false) => '\u{208B}',
                ('=', false) => '\u{208C}',
                ('(', false) => '\u{208D}',
                (')', false) => '\u{208E}',
                (',' | '.' | ';' | ':' | '*' | '[' | ']' | '\u{A0}', _) => return Some(c),
                _ if c.is_ascii_whitespace() => return Some(c),
                _ => return None,
            };
            converted = true;
            Some(mapped)
        })
        .collect();
    result.filter(|_| converted)
}

/// Applies `text-transform`, with Turkish dotted and dotless i where the language asks for it.
/// Returns `None` when the text stays as written.
pub(super) fn apply_case(text: &str, style: &Style, previous: Option<char>) -> Option<String> {
    let upper = |c: char, out: &mut String| match c {
        'i' if style.turkish => out.push('İ'),
        _ => out.extend(c.to_uppercase()),
    };
    let mut out = String::with_capacity(text.len());
    match style.text_case {
        TextCase::AsWritten => return None,
        TextCase::Upper => text.chars().for_each(|c| upper(c, &mut out)),
        TextCase::Lower => {
            for c in text.chars() {
                match c {
                    'I' if style.turkish => out.push('ı'),
                    'İ' => out.push('i'),
                    _ => out.extend(c.to_lowercase()),
                }
            }
        }
        TextCase::Capitalize => {
            let mut previous = previous;
            for c in text.chars() {
                let starts_word =
                    previous.is_none_or(|p| !p.is_alphanumeric() && p != '\'' && p != '\u{2019}');
                if starts_word {
                    upper(c, &mut out);
                } else {
                    out.push(c);
                }
                previous = Some(c);
            }
        }
    }
    Some(out)
}
