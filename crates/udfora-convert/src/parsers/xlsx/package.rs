//! Bounded access to the XML parts and relationships of the workbook archive.

use std::cell::Cell;
use std::collections::HashMap;

use roxmltree::{Document as XmlDoc, Error as XmlError, Node, ParsingOptions};
use udfora_core::{CoreError, SafeZipArchive, SecurityLimits};

use crate::error::{ConvertError, Result};

#[derive(Debug, Clone)]
pub(super) struct Relationship {
    /// Last path segment of the relationship type; identical in transitional and strict files.
    pub kind: String,
    /// Archive path for internal targets, the raw address for external ones.
    pub target: String,
    pub external: bool,
}

pub(super) type Relationships = HashMap<String, Relationship>;

pub(super) struct Package<'a> {
    pub archive: &'a SafeZipArchive,
    pub limits: &'a SecurityLimits,
    parsed_bytes: Cell<u64>,
}

impl<'a> Package<'a> {
    pub fn new(archive: &'a SafeZipArchive, limits: &'a SecurityLimits) -> Self {
        Self {
            archive,
            limits,
            parsed_bytes: Cell::new(0),
        }
    }

    /// Part names are case-insensitive in OPC, and some generators rely on it.
    pub fn bytes(&self, part: &str) -> Option<&'a [u8]> {
        self.archive.get_bytes(part).or_else(|| {
            self.archive
                .iter()
                .find(|(name, _)| name.eq_ignore_ascii_case(part))
                .map(|(_, entry)| entry.bytes.as_slice())
        })
    }

    pub fn text(&self, part: &str) -> Result<Option<&'a str>> {
        let Some(raw) = self.bytes(part) else {
            return Ok(None);
        };
        // Thousands of sheets may point at one large part; count every parse, not every part.
        let parsed = self.parsed_bytes.get().saturating_add(raw.len() as u64);
        self.parsed_bytes.set(parsed);
        if raw.len() > self.limits.max_xml_bytes
            || parsed > self.limits.max_uncompressed_total_bytes
        {
            return Err(limit("XLSX XML size exceeds the configured limit"));
        }
        let raw = raw.strip_prefix(&[0xEF, 0xBB, 0xBF]).unwrap_or(raw);
        std::str::from_utf8(raw)
            .map(Some)
            .map_err(|_| invalid(format!("{part} is not valid UTF-8")))
    }

    pub fn parse<'t>(&self, text: &'t str, part: &str) -> Result<XmlDoc<'t>> {
        let options = ParsingOptions {
            allow_dtd: false,
            nodes_limit: u32::try_from(self.limits.max_xml_nodes).unwrap_or(u32::MAX),
            ..Default::default()
        };
        let xml = XmlDoc::parse_with_options(text, options).map_err(|e| match e {
            XmlError::DtdDetected => limit("XLSX XML contains a forbidden DTD"),
            XmlError::NodesLimitReached => limit("XLSX XML node count exceeds the limit"),
            other => invalid(format!("XML error in {part}: {other}")),
        })?;
        check_depth(xml.root(), self.limits.max_xml_depth)?;
        Ok(xml)
    }

    pub fn relationships(&self, part: &str) -> Result<Relationships> {
        let (directory, name) = part.rsplit_once('/').unwrap_or(("", part));
        let path = if directory.is_empty() {
            format!("_rels/{name}.rels")
        } else {
            format!("{directory}/_rels/{name}.rels")
        };
        let Some(text) = self.text(&path)? else {
            return Ok(Relationships::new());
        };
        let xml = self.parse(text, &path)?;
        let mut relationships = Relationships::new();
        for node in elements(xml.root_element()) {
            let (Some(id), Some(target)) = (node.attribute("Id"), node.attribute("Target")) else {
                continue;
            };
            let external = node
                .attribute("TargetMode")
                .is_some_and(|m| m.eq_ignore_ascii_case("external"));
            let kind = node.attribute("Type").unwrap_or_default();
            relationships.insert(
                id.to_string(),
                Relationship {
                    kind: kind.rsplit('/').next().unwrap_or_default().to_string(),
                    target: if external {
                        target.to_string()
                    } else {
                        resolve_target(directory, target)?
                    },
                    external,
                },
            );
        }
        Ok(relationships)
    }
}

pub(super) fn limit(message: impl Into<String>) -> ConvertError {
    CoreError::SecurityLimitExceeded(message.into()).into()
}

pub(super) fn invalid(message: impl Into<String>) -> ConvertError {
    ConvertError::InvalidDocument(message.into())
}

fn resolve_target(directory: &str, target: &str) -> Result<String> {
    let mut segments: Vec<&str> = if target.starts_with('/') {
        Vec::new()
    } else {
        directory.split('/').filter(|s| !s.is_empty()).collect()
    };
    for segment in target.split('/') {
        match segment {
            "" | "." => {}
            ".." if segments.pop().is_some() => {}
            s if s == ".." || s.contains('\\') || s.contains('\0') => {
                return Err(CoreError::UnsafeArchiveEntry(
                    "XLSX relationship target leaves the archive".to_string(),
                )
                .into());
            }
            s => segments.push(s),
        }
    }
    Ok(segments.join("/"))
}

fn check_depth(node: Node<'_, '_>, remaining: usize) -> Result<()> {
    for child in elements(node) {
        if remaining == 0 {
            return Err(limit("XLSX XML nesting exceeds the configured limit"));
        }
        check_depth(child, remaining - 1)?;
    }
    Ok(())
}

pub(super) fn elements<'a, 'i>(node: Node<'a, 'i>) -> impl Iterator<Item = Node<'a, 'i>> {
    node.children().filter(Node::is_element)
}

pub(super) fn child<'a, 'i>(node: Node<'a, 'i>, name: &str) -> Option<Node<'a, 'i>> {
    elements(node).find(|n| n.tag_name().name() == name)
}

/// Looks an attribute up by local name, whatever prefix the file uses for `r:id` and friends.
pub(super) fn attribute<'a>(node: Node<'a, '_>, name: &str) -> Option<&'a str> {
    node.attributes()
        .find(|a| a.name() == name)
        .map(|a| a.value())
}

/// The `r:id` attribute. Unlike a plain `id` it is always namespaced.
pub(super) fn relation_id<'a>(node: Node<'a, '_>, name: &str) -> Option<&'a str> {
    node.attributes()
        .find(|a| a.name() == name && a.namespace().is_some())
        .map(|a| a.value())
}

pub(super) fn number(node: Node<'_, '_>, name: &str) -> Option<f64> {
    node.attribute(name)?
        .trim()
        .parse::<f64>()
        .ok()
        .filter(|v| v.is_finite())
}

pub(super) fn integer(node: Node<'_, '_>, name: &str) -> Option<u32> {
    node.attribute(name)?.trim().parse().ok()
}

pub(super) fn is_true(node: Node<'_, '_>, name: &str) -> bool {
    matches!(node.attribute(name), Some("1" | "true" | "on"))
}

/// Decodes the `_x000D_` escapes that OOXML uses for characters XML cannot carry.
pub(super) fn decode_escapes(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find("_x") {
        let code = rest
            .get(at + 2..at + 6)
            .filter(|_| rest.as_bytes().get(at + 6) == Some(&b'_'));
        let decoded = code
            .filter(|c| c.bytes().all(|b| b.is_ascii_hexdigit()))
            .and_then(|c| u32::from_str_radix(c, 16).ok())
            .and_then(char::from_u32);
        out.push_str(&rest[..at]);
        match decoded {
            Some(ch) => {
                out.push(ch);
                rest = &rest[at + 7..];
            }
            None => {
                out.push_str("_x");
                rest = &rest[at + 2..];
            }
        }
    }
    out.push_str(rest);
    out.replace("\r\n", "\n").replace('\r', "\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn targets_resolve_inside_the_archive_and_never_leave_it() {
        let resolve = |d: &str, t: &str| resolve_target(d, t).ok();
        assert_eq!(
            resolve("xl/worksheets", "../drawings/drawing1.xml").as_deref(),
            Some("xl/drawings/drawing1.xml")
        );
        assert_eq!(
            resolve("xl", "/xl/worksheets/sheet1.xml").as_deref(),
            Some("xl/worksheets/sheet1.xml")
        );
        assert_eq!(resolve("xl", "../../etc/passwd"), None);
        assert_eq!(resolve("xl", "..\\secret"), None);
    }

    #[test]
    fn escaped_characters_are_decoded_without_touching_ordinary_text() {
        assert_eq!(decode_escapes("satır_x000D_\nson"), "satır\nson");
        assert_eq!(decode_escapes("a_x005F_x000D_b"), "a_x000D_b");
        assert_eq!(decode_escapes("dosya_xyz _x12 ığ_x"), "dosya_xyz _x12 ığ_x");
    }
}
