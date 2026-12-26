//! HTML tokenizer: turns decoded text into tags and text in one forward pass.
//!
//! Follows the HTML standard for tag, attribute, comment and raw-text syntax. Every byte is
//! consumed exactly once, so malformed input cannot make it slow.

use udfora_core::CoreError;

use super::entities;
use crate::error::Result;

/// Real pages stay far below this; more attributes on one tag only serve to exhaust memory.
pub(super) const MAX_ATTRIBUTES: usize = 256;

pub(super) enum Token {
    Start(StartTag),
    End(String),
    Text(String),
    Doctype(String),
    Eof,
}

pub(super) struct StartTag {
    pub(super) name: String,
    pub(super) attrs: Vec<(String, String)>,
    pub(super) self_closing: bool,
}

/// How the content of an element is read when it is not ordinary markup.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum RawKind {
    /// `<title>` and `<textarea>`: character references are decoded, tags are not.
    Escapable,
    Raw,
    Script,
    /// `<plaintext>`: everything up to the end of the file.
    Plain,
}

pub(super) struct Tokenizer<'a> {
    src: &'a str,
    pos: usize,
    line: u32,
    line_pos: usize,
    raw: Option<(String, RawKind)>,
    /// XML syntax (`<?xml` prolog): `<div/>` closes itself and CDATA is text.
    pub(super) xml: bool,
    /// Set by the tree builder while the insertion point is inside `<svg>` or `<math>`.
    pub(super) allow_cdata: bool,
    /// Line at which the file ended inside a tag, comment or raw-text element.
    pub(super) truncated_at: Option<u32>,
}

impl<'a> Tokenizer<'a> {
    pub(super) fn new(src: &'a str) -> Self {
        Self {
            src,
            pos: 0,
            line: 1,
            line_pos: 0,
            raw: None,
            xml: src
                .trim_start_matches(|c: char| c.is_ascii_whitespace() || c == '\u{feff}')
                .starts_with("<?xml"),
            allow_cdata: false,
            truncated_at: None,
        }
    }

    /// Line of the most recently started token.
    pub(super) fn line(&self) -> u32 {
        self.line
    }

    pub(super) fn enter_raw(&mut self, name: &str, kind: RawKind) {
        self.raw = Some((name.to_string(), kind));
    }

    pub(super) fn next_token(&mut self) -> Result<Token> {
        loop {
            self.sync_line();
            if let Some((name, kind)) = self.raw.take() {
                let text = self.read_raw(&name, kind);
                if !text.is_empty() {
                    return Ok(Token::Text(text));
                }
                continue;
            }
            let rest = &self.src[self.pos..];
            if rest.is_empty() {
                return Ok(Token::Eof);
            }
            if !rest.starts_with('<') {
                let len = rest.find('<').unwrap_or(rest.len());
                self.pos += len;
                return Ok(Token::Text(entities::decode(&rest[..len], false)));
            }
            let bytes = rest.as_bytes();
            match bytes.get(1) {
                Some(b) if b.is_ascii_alphabetic() => match self.read_tag(1)? {
                    Some(tag) => return Ok(Token::Start(tag)),
                    None => return Ok(Token::Eof),
                },
                Some(b'/') => match bytes.get(2) {
                    Some(b) if b.is_ascii_alphabetic() => match self.read_tag(2)? {
                        Some(tag) => return Ok(Token::End(tag.name)),
                        None => return Ok(Token::Eof),
                    },
                    Some(b'>') => self.pos += 3,
                    Some(_) => self.skip_bogus_comment(),
                    None => {
                        self.pos = self.src.len();
                        self.mark_truncated();
                        return Ok(Token::Text("</".to_string()));
                    }
                },
                Some(b'!') => {
                    if rest.starts_with("<!--") {
                        self.skip_comment();
                    } else if starts_with_ignore_case(&rest[2..], "doctype") {
                        let end = rest.find('>').unwrap_or(rest.len());
                        let body = rest[9..end].to_ascii_lowercase();
                        self.finish_declaration(end);
                        return Ok(Token::Doctype(body));
                    } else if (self.xml || self.allow_cdata) && rest.starts_with("<![CDATA[") {
                        let body = &rest[9..];
                        let end = body.find("]]>");
                        if end.is_none() {
                            self.mark_truncated();
                        }
                        let len = end.unwrap_or(body.len());
                        self.pos += 9 + len + if end.is_some() { 3 } else { 0 };
                        if len > 0 {
                            return Ok(Token::Text(body[..len].to_string()));
                        }
                    } else {
                        self.skip_bogus_comment();
                    }
                }
                Some(b'?') => self.skip_bogus_comment(),
                other => {
                    if other.is_none() {
                        self.mark_truncated();
                    }
                    self.pos += 1;
                    return Ok(Token::Text("<".to_string()));
                }
            }
        }
    }

    fn sync_line(&mut self) {
        let newlines = self.src.as_bytes()[self.line_pos..self.pos]
            .iter()
            .filter(|b| **b == b'\n')
            .count();
        self.line = self
            .line
            .saturating_add(u32::try_from(newlines).unwrap_or(u32::MAX));
        self.line_pos = self.pos;
    }

    fn mark_truncated(&mut self) {
        self.truncated_at.get_or_insert(self.line);
    }

    fn finish_declaration(&mut self, len: usize) {
        self.pos += len;
        if self.pos < self.src.len() {
            self.pos += 1;
        } else {
            self.mark_truncated();
        }
    }

    fn skip_bogus_comment(&mut self) {
        let rest = &self.src[self.pos..];
        self.finish_declaration(rest.find('>').unwrap_or(rest.len()));
    }

    fn skip_comment(&mut self) {
        let bytes = self.src.as_bytes();
        let start = self.pos + 4;
        if bytes.get(start) == Some(&b'>') {
            self.pos = start + 1;
            return;
        }
        if bytes[start..].starts_with(b"->") {
            self.pos = start + 2;
            return;
        }
        let mut at = start;
        while at < bytes.len() {
            if bytes[at..].starts_with(b"-->") {
                self.pos = at + 3;
                return;
            }
            if bytes[at..].starts_with(b"--!>") {
                self.pos = at + 4;
                return;
            }
            at += 1;
        }
        self.pos = bytes.len();
        self.mark_truncated();
    }

    /// Reads a start or end tag whose name begins `skip` bytes after the `<`. Returns `None`
    /// when the file ends inside the tag; like browsers, the partial tag is dropped.
    fn read_tag(&mut self, skip: usize) -> Result<Option<StartTag>> {
        let bytes = self.src.as_bytes();
        let mut at = self.pos + skip;
        let name_start = at;
        while at < bytes.len() && !is_space(bytes[at]) && bytes[at] != b'/' && bytes[at] != b'>' {
            at += 1;
        }
        let name = self.src[name_start..at].to_ascii_lowercase();
        let mut attrs: Vec<(String, String)> = Vec::new();
        let mut self_closing = false;

        loop {
            while at < bytes.len() && (is_space(bytes[at]) || bytes[at] == b'/') {
                self_closing = bytes[at] == b'/';
                at += 1;
            }
            let Some(&first) = bytes.get(at) else {
                self.pos = bytes.len();
                self.mark_truncated();
                return Ok(None);
            };
            if first == b'>' {
                self.pos = at + 1;
                return Ok(Some(StartTag {
                    name,
                    attrs,
                    self_closing,
                }));
            }

            self_closing = false;
            let attr_start = at;
            at += 1;
            while at < bytes.len()
                && !is_space(bytes[at])
                && !matches!(bytes[at], b'/' | b'>' | b'=')
            {
                at += 1;
            }
            let attr_name = self.src[attr_start..at].to_ascii_lowercase();
            let mut value_at = at;
            while value_at < bytes.len() && is_space(bytes[value_at]) {
                value_at += 1;
            }
            let mut value = "";
            if bytes.get(value_at) == Some(&b'=') {
                at = value_at + 1;
                while at < bytes.len() && is_space(bytes[at]) {
                    at += 1;
                }
                match bytes.get(at) {
                    Some(quote @ (b'"' | b'\'')) => {
                        let body = &self.src[at + 1..];
                        let Some(len) = body.find(char::from(*quote)) else {
                            self.pos = bytes.len();
                            self.mark_truncated();
                            return Ok(None);
                        };
                        value = &body[..len];
                        at += len + 2;
                    }
                    _ => {
                        let start = at;
                        while at < bytes.len() && !is_space(bytes[at]) && bytes[at] != b'>' {
                            at += 1;
                        }
                        value = &self.src[start..at];
                    }
                }
            }
            if attrs.iter().any(|(existing, _)| *existing == attr_name) {
                continue;
            }
            if attrs.len() >= MAX_ATTRIBUTES {
                return Err(CoreError::SecurityLimitExceeded(format!(
                    "HTML tag has more than {MAX_ATTRIBUTES} attributes"
                ))
                .into());
            }
            attrs.push((attr_name, entities::decode(value, true)));
        }
    }

    /// Reads the text of a raw element and stops in front of its end tag.
    fn read_raw(&mut self, name: &str, kind: RawKind) -> String {
        let rest = &self.src[self.pos..];
        let end = match kind {
            RawKind::Plain => Some(rest.len()),
            RawKind::Script => find_script_end(rest),
            RawKind::Raw | RawKind::Escapable => find_end_tag(rest, 0, name),
        };
        if end.is_none() {
            self.mark_truncated();
        }
        let text = &rest[..end.unwrap_or(rest.len())];
        self.pos += text.len();
        if kind == RawKind::Escapable {
            entities::decode(text, false)
        } else {
            text.to_string()
        }
    }
}

pub(super) fn is_space(byte: u8) -> bool {
    matches!(byte, b' ' | b'\t' | b'\n' | b'\r' | 0x0C)
}

fn starts_with_ignore_case(text: &str, prefix: &str) -> bool {
    text.as_bytes()
        .get(..prefix.len())
        .is_some_and(|head| head.eq_ignore_ascii_case(prefix.as_bytes()))
}

fn closes_tag(rest: &str, name: &str) -> bool {
    starts_with_ignore_case(rest, name)
        && rest
            .as_bytes()
            .get(name.len())
            .is_some_and(|b| is_space(*b) || matches!(b, b'/' | b'>'))
}

fn find_end_tag(text: &str, from: usize, name: &str) -> Option<usize> {
    let mut at = from;
    while let Some(offset) = text[at..].find("</") {
        at += offset;
        if closes_tag(&text[at + 2..], name) {
            return Some(at);
        }
        at += 2;
    }
    None
}

/// Finds the `</script>` that ends a script, honouring the `<!-- <script> ... </script> -->`
/// form in which the inner end tag belongs to the script text.
fn find_script_end(text: &str) -> Option<usize> {
    let bytes = text.as_bytes();
    let (mut escaped, mut nested) = (false, false);
    let mut at = 0;
    while at < bytes.len() {
        let rest = &bytes[at..];
        if !escaped && rest.starts_with(b"<!--") {
            // `<!-->` opens and closes the escape at once, so the dashes are examined again.
            escaped = true;
            at += 2;
        } else if escaped && rest.starts_with(b"-->") {
            (escaped, nested) = (false, false);
            at += 3;
        } else if rest.starts_with(b"</") && closes_tag(&text[at + 2..], "script") {
            if !nested {
                return Some(at);
            }
            nested = false;
            at += 2;
        } else if escaped && rest[0] == b'<' && closes_tag(&text[at + 1..], "script") {
            nested = true;
            at += 1;
        } else {
            at += 1;
        }
    }
    None
}
