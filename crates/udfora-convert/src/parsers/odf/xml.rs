//! Bounded XML access and ODF attribute parsing shared by the ODT and ODS parsers.

use roxmltree::{Document as XmlDoc, Error as XmlError, Node, ParsingOptions};
use udfora_core::{CoreError, SafeZipArchive, SecurityLimits};
use udfora_document::Color;

use crate::error::{ConvertError, Result};

pub(super) type XNode<'a> = Node<'a, 'a>;

pub(super) const OFFICE: &str = "urn:oasis:names:tc:opendocument:xmlns:office:1.0";
pub(super) const STYLE: &str = "urn:oasis:names:tc:opendocument:xmlns:style:1.0";
pub(super) const TEXT: &str = "urn:oasis:names:tc:opendocument:xmlns:text:1.0";
pub(super) const TABLE: &str = "urn:oasis:names:tc:opendocument:xmlns:table:1.0";
pub(super) const DRAW: &str = "urn:oasis:names:tc:opendocument:xmlns:drawing:1.0";
pub(super) const FO: &str = "urn:oasis:names:tc:opendocument:xmlns:xsl-fo-compatible:1.0";
pub(super) const SVG: &str = "urn:oasis:names:tc:opendocument:xmlns:svg-compatible:1.0";
pub(super) const FORM: &str = "urn:oasis:names:tc:opendocument:xmlns:form:1.0";
pub(super) const META: &str = "urn:oasis:names:tc:opendocument:xmlns:meta:1.0";
pub(super) const CONFIG: &str = "urn:oasis:names:tc:opendocument:xmlns:config:1.0";
pub(super) const DR3D: &str = "urn:oasis:names:tc:opendocument:xmlns:dr3d:1.0";
pub(super) const LOEXT: &str =
    "urn:org:documentfoundation:names:experimental:office:xmlns:loext:1.0";
pub(super) const DC: &str = "http://purl.org/dc/elements/1.1/";
pub(super) const XLINK: &str = "http://www.w3.org/1999/xlink";
pub(super) const XML: &str = "http://www.w3.org/XML/1998/namespace";

const POINTS_PER_INCH: f64 = 72.0;
/// Larger lengths are damaged or hostile; they are treated as if the attribute were missing.
const MAX_LENGTH_PT: f64 = 20_000.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Ns {
    Office,
    Text,
    Table,
    Draw,
    Dr3d,
    Svg,
    Style,
    Loext,
    Other,
}

/// Namespace class and local name of an element, ready for exhaustive matching.
pub(super) fn kind<'a>(node: XNode<'a>) -> (Ns, &'a str) {
    let tag = node.tag_name();
    let ns = match tag.namespace() {
        Some(OFFICE) => Ns::Office,
        Some(TEXT) => Ns::Text,
        Some(TABLE) => Ns::Table,
        Some(DRAW) => Ns::Draw,
        Some(DR3D) => Ns::Dr3d,
        Some(SVG) => Ns::Svg,
        Some(STYLE) => Ns::Style,
        Some(LOEXT) => Ns::Loext,
        _ => Ns::Other,
    };
    (ns, tag.name())
}

pub(super) fn elements<'a>(node: XNode<'a>) -> impl Iterator<Item = XNode<'a>> {
    node.children().filter(XNode::is_element)
}

pub(super) fn child<'a>(node: XNode<'a>, ns: &str, local: &str) -> Option<XNode<'a>> {
    elements(node).find(|n| n.tag_name().name() == local && n.tag_name().namespace() == Some(ns))
}

pub(super) fn attr<'a>(node: XNode<'a>, ns: &str, local: &str) -> Option<&'a str> {
    node.attribute((ns, local))
}

pub(super) fn attr_pt(node: XNode<'_>, ns: &str, local: &str) -> Option<f64> {
    attr(node, ns, local).and_then(length_pt)
}

pub(super) fn attr_usize(node: XNode<'_>, ns: &str, local: &str) -> Option<usize> {
    attr(node, ns, local).and_then(|v| v.trim().parse::<usize>().ok())
}

pub(super) fn attr_is(node: XNode<'_>, ns: &str, local: &str, value: &str) -> bool {
    attr(node, ns, local) == Some(value)
}

/// All character data below `node`, without interpreting any element.
pub(super) fn raw_text(node: XNode<'_>) -> String {
    node.descendants()
        .filter(XNode::is_text)
        .filter_map(|n| n.text())
        .collect()
}

pub(super) fn has_text(node: XNode<'_>) -> bool {
    node.descendants()
        .any(|n| n.is_text() && n.text().is_some_and(|t| !t.trim().is_empty()))
}

pub(super) fn part_text<'a>(
    archive: &'a SafeZipArchive,
    entry: &str,
    limits: &SecurityLimits,
) -> Result<Option<&'a str>> {
    let Some(raw) = archive.get_bytes(entry) else {
        return Ok(None);
    };
    if raw.len() > limits.max_xml_bytes {
        return Err(CoreError::SecurityLimitExceeded(format!(
            "OpenDocument XML entry '{entry}' size {} exceeds limit {}",
            raw.len(),
            limits.max_xml_bytes
        ))
        .into());
    }
    let raw = raw.strip_prefix(&[0xEF, 0xBB, 0xBF]).unwrap_or(raw);
    std::str::from_utf8(raw)
        .map(Some)
        .map_err(|e| ConvertError::InvalidDocument(format!("invalid UTF-8 in {entry}: {e}")))
}

pub(super) fn parse_part<'a>(
    text: &'a str,
    entry: &str,
    limits: &SecurityLimits,
) -> Result<XmlDoc<'a>> {
    let options = ParsingOptions {
        allow_dtd: false,
        nodes_limit: u32::try_from(limits.max_xml_nodes).unwrap_or(u32::MAX),
        ..Default::default()
    };
    let doc = XmlDoc::parse_with_options(text, options).map_err(|e| match e {
        XmlError::NodesLimitReached => {
            ConvertError::from(CoreError::SecurityLimitExceeded(format!(
                "XML node count in '{entry}' exceeds {}",
                limits.max_xml_nodes
            )))
        }
        other => ConvertError::InvalidDocument(format!("XML error in {entry}: {other}")),
    })?;
    ensure_depth(&doc, entry, limits.max_xml_depth)?;
    Ok(doc)
}

/// Walks the tree without recursion, so that the check itself cannot exhaust the stack.
fn ensure_depth(doc: &XmlDoc<'_>, entry: &str, max: usize) -> Result<()> {
    let mut node = doc.root();
    let mut depth = 0usize;
    loop {
        if let Some(first) = node.first_child() {
            depth += 1;
            if depth > max {
                return Err(CoreError::SecurityLimitExceeded(format!(
                    "XML depth in '{entry}' exceeds {max}"
                ))
                .into());
            }
            node = first;
            continue;
        }
        loop {
            if let Some(next) = node.next_sibling() {
                node = next;
                break;
            }
            let Some(parent) = node.parent() else {
                return Ok(());
            };
            depth -= 1;
            node = parent;
        }
    }
}

pub(super) fn length_pt(raw: &str) -> Option<f64> {
    let s = raw.trim();
    let split = s
        .find(|c: char| c.is_ascii_alphabetic() || c == '%' || c == '*')
        .unwrap_or(s.len());
    let value = s[..split].trim().parse::<f64>().ok()?;
    let factor = match &s[split..] {
        "pt" => 1.0,
        "cm" => POINTS_PER_INCH / 2.54,
        "mm" => POINTS_PER_INCH / 25.4,
        "in" | "inch" => POINTS_PER_INCH,
        "pc" => 12.0,
        "px" => 0.75,
        "" if value == 0.0 => 1.0,
        _ => return None,
    };
    let pt = value * factor;
    (pt.is_finite() && pt.abs() <= MAX_LENGTH_PT).then_some(pt)
}

/// Returns `1.2` for `"120%"`.
pub(super) fn percent(raw: &str) -> Option<f64> {
    let value = raw.trim().strip_suffix('%')?.trim().parse::<f64>().ok()?;
    (value.is_finite() && value.abs() <= 10_000.0).then_some(value / 100.0)
}

pub(super) fn color(raw: &str) -> Option<Color> {
    let s = raw.trim();
    (s.len() == 7 && s.is_ascii() && s.starts_with('#'))
        .then(|| Color::from_hex(s))
        .flatten()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lengths_accept_odf_units_and_reject_hostile_values() {
        assert_eq!(length_pt("2.54cm"), Some(72.0));
        assert_eq!(length_pt(" -1in "), Some(-72.0));
        assert_eq!(length_pt("0"), Some(0.0));
        for bad in ["", "12", "NaNcm", "infpt", "1e300in", "50%", "3*", "ğcm"] {
            assert_eq!(length_pt(bad), None, "{bad}");
        }
    }

    #[test]
    fn colors_reject_multibyte_input_instead_of_panicking() {
        assert_eq!(color("#ff0000"), Some(Color::rgb(255, 0, 0)));
        assert_eq!(color("#şşş"), None);
        assert_eq!(color("transparent"), None);
    }
}
