//! Turns raw file bytes into HTML text: character encoding detection and web archives (MHTML).

use std::borrow::Cow;

use base64::Engine;
use base64::alphabet;
use base64::engine::{DecodePaddingMode, GeneralPurpose, GeneralPurposeConfig};
use encoding_rs::{Encoding, UTF_8, UTF_16BE, UTF_16LE, WINDOWS_1252, WINDOWS_1254};
use udfora_core::{CoreError, SecurityLimits};

use super::report::{self, Report};
use crate::error::{ConvertError, Result};

/// Browsers look at the first kilobyte; Word writes its declaration slightly later.
const DECLARATION_SEARCH_BYTES: usize = 4096;
const MIME_HEADER_BYTES: usize = 16 * 1024;
const MIME_MAX_DEPTH: usize = 4;

pub(super) struct Source {
    pub(super) text: String,
    /// Images and style sheets stored next to the page in a web archive.
    parts: Vec<Part>,
    /// Address the archived page was saved from; relative references resolve against it.
    base: String,
}

pub(super) struct Part {
    media_type: String,
    charset: Option<String>,
    location: String,
    content_id: String,
    pub(super) bytes: Vec<u8>,
}

impl Part {
    /// Decodes a style sheet stored in the archive.
    pub(super) fn as_css(&self) -> Option<Cow<'_, str>> {
        (self.media_type == "text/css").then(|| String::from_utf8_lossy(&self.bytes))
    }
}

impl Source {
    pub(super) fn load(bytes: &[u8], limits: &SecurityLimits, report: &mut Report) -> Result<Self> {
        if bytes.len() as u64 > limits.max_compressed_bytes {
            return Err(CoreError::SecurityLimitExceeded(format!(
                "HTML file is larger than {} bytes",
                limits.max_compressed_bytes
            ))
            .into());
        }
        if !is_mime_message(bytes) {
            return Ok(Self {
                text: decode_text(bytes, None, report),
                parts: Vec::new(),
                base: String::new(),
            });
        }
        let mut parts = Vec::new();
        read_mime_entity(bytes, 0, limits, &mut parts)?;
        let page = parts
            .iter()
            .position(|p| matches!(p.media_type.as_str(), "text/html" | "application/xhtml+xml"))
            .ok_or_else(|| {
                ConvertError::InvalidDocument("web archive contains no HTML page".to_string())
            })?;
        let page = parts.remove(page);
        report.add(report::WEB_ARCHIVE, 1);
        Ok(Self {
            text: decode_text(&page.bytes, page.charset.as_deref(), report),
            parts,
            base: page.location,
        })
    }

    /// Finds a resource that is stored inside the same file. Never touches disk or network.
    pub(super) fn embedded(&self, reference: &str) -> Option<&Part> {
        if self.parts.is_empty() {
            return None;
        }
        let reference = reference.trim();
        if let Some(id) = strip_prefix_ignore_case(reference, "cid:") {
            return self.parts.iter().find(|p| {
                p.content_id == id || p.location.eq_ignore_ascii_case(&format!("cid:{id}"))
            });
        }
        let resolved = self.base.rfind(['/', '\\']).map(|end| {
            let relative = reference.trim_start_matches("./");
            format!("{}{relative}", &self.base[..=end])
        });
        self.parts.iter().find(|p| {
            !p.location.is_empty()
                && (p.location == reference || Some(p.location.as_str()) == resolved.as_deref())
        })
    }
}

// ---- character encoding -----------------------------------------------------------------------

fn decode_text(bytes: &[u8], header_charset: Option<&str>, report: &mut Report) -> String {
    let text = decode_bytes(bytes, header_charset, report);
    let mut text = text.into_owned();
    if text.contains('\0') {
        text.retain(|c| c != '\0');
    }
    if text.contains('\r') {
        text = text.replace("\r\n", "\n").replace('\r', "\n");
    }
    text
}

fn decode_bytes<'a>(
    bytes: &'a [u8],
    header_charset: Option<&str>,
    report: &mut Report,
) -> Cow<'a, str> {
    let unmarked_utf16 = match bytes {
        [b'<', 0, ..] => Some(UTF_16LE),
        [0, b'<', ..] => Some(UTF_16BE),
        _ => None,
    };
    let bom = Encoding::for_bom(bytes);
    if let Some(encoding) = bom.map(|(e, _)| e).or(unmarked_utf16) {
        let (text, _, broken) = encoding.decode(bytes);
        if broken {
            report.add(report::ENCODING_ERRORS, 1);
        }
        return text;
    }

    let declared = header_charset
        .and_then(|label| Encoding::for_label(label.as_bytes()))
        .or_else(|| declared_encoding(bytes))
        // A file that can be scanned as ASCII is not UTF-16, whatever it says.
        .map(|e| {
            if e == UTF_16LE || e == UTF_16BE {
                UTF_8
            } else {
                e
            }
        });

    if let Ok(text) = std::str::from_utf8(bytes) {
        let is_utf8 = declared.is_none_or(|e| e == UTF_8);
        if is_utf8 || (!text.is_ascii() && declared.is_some_and(Encoding::is_single_byte)) {
            if !is_utf8 {
                report.add(report::ENCODING_LABEL_WRONG, 1);
            }
            return Cow::Borrowed(text);
        }
    }

    let encoding = match declared {
        Some(e) if e != UTF_8 => e,
        _ if mostly_utf8(bytes) => UTF_8,
        Some(_) => {
            report.add(report::ENCODING_LABEL_WRONG, 1);
            WINDOWS_1254
        }
        None => {
            report.add(report::ENCODING_GUESSED, 1);
            WINDOWS_1254
        }
    };
    let (text, broken) = encoding.decode_without_bom_handling(bytes);
    if broken {
        report.add(report::ENCODING_ERRORS, 1);
    }
    // ý þ ð Ý Þ Ð sit where Turkish encodings have ı ş ğ İ Ş Ğ.
    if encoding == WINDOWS_1252 && text.contains(['ý', 'þ', 'ð', 'Ý', 'Þ', 'Ð']) {
        report.add(report::ENCODING_SUSPICIOUS, 1);
    }
    text
}

/// Tells a damaged UTF-8 file from one that uses a single-byte encoding: in the latter, valid
/// multi-byte sequences practically never occur.
fn mostly_utf8(bytes: &[u8]) -> bool {
    let (mut valid, mut invalid) = (0usize, 0usize);
    for chunk in bytes.utf8_chunks() {
        valid += chunk.valid().chars().filter(|c| !c.is_ascii()).count();
        invalid += usize::from(!chunk.invalid().is_empty());
    }
    valid > invalid
}

fn declared_encoding(bytes: &[u8]) -> Option<&'static Encoding> {
    let head = &bytes[..bytes.len().min(DECLARATION_SEARCH_BYTES)];
    let head = String::from_utf8_lossy(head).to_ascii_lowercase();
    if let Some(prolog) = head.trim_start().strip_prefix("<?xml") {
        let prolog = &prolog[..prolog.find('>').unwrap_or(prolog.len())];
        if let Some(label) = label_after(prolog, "encoding") {
            return Encoding::for_label(label.as_bytes());
        }
    }
    let mut rest = head.as_str();
    while let Some(at) = rest.find('<') {
        rest = &rest[at..];
        if let Some(comment) = rest.strip_prefix("<!--") {
            rest = &comment[comment.find("-->")?..];
            continue;
        }
        let tag = &rest[..rest.find('>').unwrap_or(rest.len())];
        if tag.starts_with("<meta")
            && let Some(encoding) = label_after(tag, "charset").and_then(|label| {
                if label == "x-user-defined" {
                    Some(WINDOWS_1252)
                } else {
                    Encoding::for_label(label.as_bytes())
                }
            })
        {
            return Some(encoding);
        }
        rest = &rest[tag.len()..];
    }
    None
}

fn label_after<'a>(text: &'a str, key: &str) -> Option<&'a str> {
    let after = &text[text.find(key)? + key.len()..];
    let value = after.trim_start().strip_prefix('=')?.trim_start();
    let value = value.trim_start_matches(['"', '\'']);
    let end = value
        .find(|c: char| c.is_ascii_whitespace() || matches!(c, '"' | '\'' | ';' | '/' | '?'))
        .unwrap_or(value.len());
    (end > 0).then(|| &value[..end])
}

// ---- web archives ---------------------------------------------------------------------------

struct MimeHeaders {
    media_type: String,
    boundary: Option<String>,
    charset: Option<String>,
    encoding: String,
    location: String,
    content_id: String,
}

fn is_mime_message(bytes: &[u8]) -> bool {
    let head = String::from_utf8_lossy(&bytes[..bytes.len().min(MIME_HEADER_BYTES)]);
    let head = head.trim_start_matches(|c: char| c == '\u{feff}' || c.is_ascii_whitespace());
    let headers = head
        .find("\n\n")
        .or_else(|| head.find("\r\n\r\n"))
        .map_or(head, |end| &head[..end]);
    let mut lines = headers.lines();
    let starts_with_header = lines.next().is_some_and(|line| {
        line.split_once(':').is_some_and(|(name, _)| {
            !name.is_empty() && name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
        })
    });
    let headers = headers.to_ascii_lowercase();
    starts_with_header && headers.contains("mime-version:") && headers.contains("content-type:")
}

fn read_mime_entity(
    bytes: &[u8],
    depth: usize,
    limits: &SecurityLimits,
    parts: &mut Vec<Part>,
) -> Result<()> {
    let limit_error = |what: &str| CoreError::SecurityLimitExceeded(format!("web archive {what}"));
    if depth > MIME_MAX_DEPTH {
        return Err(limit_error("parts are nested too deeply").into());
    }
    let (headers, body) = split_mime_headers(bytes);
    if let (true, Some(boundary)) = (
        headers.media_type.starts_with("multipart/"),
        headers.boundary.as_deref(),
    ) {
        for section in split_mime_sections(body, boundary) {
            read_mime_entity(section, depth + 1, limits, parts)?;
        }
        return Ok(());
    }
    if parts.len() >= limits.max_archive_entries {
        return Err(limit_error("has too many parts").into());
    }
    let bytes = match headers.encoding.as_str() {
        "base64" => decode_base64(body).ok_or_else(|| {
            ConvertError::InvalidDocument("web archive part is not valid Base64".to_string())
        })?,
        "quoted-printable" => decode_quoted_printable(body),
        _ => body.to_vec(),
    };
    parts.push(Part {
        media_type: headers.media_type,
        charset: headers.charset,
        location: headers.location,
        content_id: headers.content_id,
        bytes,
    });
    Ok(())
}

fn split_mime_headers(bytes: &[u8]) -> (MimeHeaders, &[u8]) {
    let mut headers = MimeHeaders {
        media_type: "text/plain".to_string(),
        boundary: None,
        charset: None,
        encoding: String::new(),
        location: String::new(),
        content_id: String::new(),
    };
    let mut fields: Vec<String> = Vec::new();
    let mut at = 0;
    while at < bytes.len() {
        let len = bytes[at..]
            .iter()
            .position(|b| *b == b'\n')
            .map_or(bytes.len() - at, |i| i + 1);
        let line = String::from_utf8_lossy(&bytes[at..at + len]);
        at += len;
        if line.trim().is_empty() {
            if fields.is_empty() {
                continue;
            }
            break;
        }
        match fields.last_mut() {
            Some(last) if line.starts_with([' ', '\t']) => last.push_str(&line),
            _ => fields.push(line.into_owned()),
        }
    }
    for field in &fields {
        let Some((name, value)) = field.split_once(':') else {
            continue;
        };
        let value = value.trim();
        match name.trim().to_ascii_lowercase().as_str() {
            "content-type" => {
                let media_type = value.split(';').next().unwrap_or_default().trim();
                headers.media_type = media_type.to_ascii_lowercase();
                headers.boundary = mime_parameter(value, "boundary");
                headers.charset = mime_parameter(value, "charset");
            }
            "content-transfer-encoding" => headers.encoding = value.to_ascii_lowercase(),
            "content-location" => {
                headers.location = value.split_whitespace().collect();
            }
            "content-id" => {
                headers.content_id = value.trim_matches(['<', '>']).to_string();
            }
            _ => {}
        }
    }
    (headers, &bytes[at..])
}

fn mime_parameter(value: &str, name: &str) -> Option<String> {
    value.split(';').skip(1).find_map(|parameter| {
        let (key, value) = parameter.split_once('=')?;
        key.trim()
            .eq_ignore_ascii_case(name)
            .then(|| value.trim().trim_matches('"').to_string())
            .filter(|v| !v.is_empty())
    })
}

fn split_mime_sections<'a>(body: &'a [u8], boundary: &str) -> Vec<&'a [u8]> {
    let marker = format!("--{boundary}");
    let mut sections = Vec::new();
    let mut open: Option<usize> = None;
    let mut at = 0;
    while at < body.len() {
        let len = body[at..]
            .iter()
            .position(|b| *b == b'\n')
            .map_or(body.len() - at, |i| i + 1);
        let line = body[at..at + len].trim_ascii_end();
        if let Some(tail) = line.strip_prefix(marker.as_bytes())
            && (tail.is_empty() || tail == b"--")
        {
            if let Some(start) = open.take() {
                sections.push(&body[start..at]);
            }
            if tail.is_empty() {
                open = Some(at + len);
            }
        }
        at += len;
    }
    if let Some(start) = open {
        sections.push(&body[start..]);
    }
    sections
}

/// Decodes Base64 that may contain line breaks and may lack padding.
pub(super) fn decode_base64(encoded: &[u8]) -> Option<Vec<u8>> {
    const LENIENT: GeneralPurpose = GeneralPurpose::new(
        &alphabet::STANDARD,
        GeneralPurposeConfig::new().with_decode_padding_mode(DecodePaddingMode::Indifferent),
    );
    let compact: Vec<u8> = encoded
        .iter()
        .copied()
        .filter(|b| !b.is_ascii_whitespace())
        .collect();
    LENIENT.decode(compact).ok()
}

fn decode_quoted_printable(body: &[u8]) -> Vec<u8> {
    let hex = |b: Option<&u8>| b.and_then(|b| (*b as char).to_digit(16));
    let mut out = Vec::with_capacity(body.len());
    let mut at = 0;
    while at < body.len() {
        if body[at] != b'=' {
            out.push(body[at]);
            at += 1;
        } else if let (Some(high), Some(low)) = (hex(body.get(at + 1)), hex(body.get(at + 2))) {
            out.push((high * 16 + low) as u8);
            at += 3;
        } else {
            let rest = &body[at + 1..];
            let blanks = rest
                .iter()
                .take_while(|b| matches!(b, b' ' | b'\t' | b'\r'))
                .count();
            if rest.get(blanks) == Some(&b'\n') || blanks == rest.len() {
                at += 1 + blanks + usize::from(blanks < rest.len());
            } else {
                out.push(b'=');
                at += 1;
            }
        }
    }
    out
}

pub(super) fn strip_prefix_ignore_case<'a>(text: &'a str, prefix: &str) -> Option<&'a str> {
    let head = text.as_bytes().get(..prefix.len())?;
    head.eq_ignore_ascii_case(prefix.as_bytes())
        .then(|| &text[prefix.len()..])
}
