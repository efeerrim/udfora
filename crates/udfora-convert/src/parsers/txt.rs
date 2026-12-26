//! Plain-text reader. A text file states neither its encoding nor any layout, so every decision
//! made here is deterministic and reported.

use std::borrow::Cow;

use encoding_rs::{UTF_16BE, UTF_16LE, WINDOWS_1254};
use udfora_core::{
    CoreError, Diagnostic, DiagnosticCategory, DiagnosticCollector, DiagnosticSeverity,
    SecurityLimits, SourceFormat,
};
use udfora_document::{Block, Document, Inline, Paragraph, TextRun, TextStyle};

use crate::error::{ConvertError, Result};

/// A paragraph becomes at least this many XML nodes in the output.
const NODES_PER_PARAGRAPH: usize = 4;
const NODES_PER_SEPARATOR: usize = 2;
const ENCODING_SAMPLE_BYTES: usize = 64 * 1024;

struct DecodedText<'a> {
    text: Cow<'a, str>,
    encoding: &'static str,
    /// Why this encoding was chosen (English, Turkish) when the file does not prove it.
    guess: Option<(&'static str, &'static str)>,
    /// Characters replaced with U+FFFD because the bytes have no meaning in this encoding.
    damaged: usize,
}

pub fn parse_txt_bytes(
    bytes: &[u8],
    limits: &SecurityLimits,
    diagnostics: &mut DiagnosticCollector,
) -> Result<Document> {
    if bytes.len() as u64 > limits.max_compressed_bytes {
        return Err(limit("the text file is larger than the configured maximum"));
    }
    let decoded = decode(bytes);
    reject_binary(&decoded)?;
    report_encoding(&decoded, diagnostics);

    // Old DOS programs end a text file with Ctrl-Z.
    let text = decoded.text.trim_end_matches('\u{1A}');
    let mut builder = TextBuilder {
        limits,
        style: TextStyle::default(),
        nodes: 0,
        removed_controls: 0,
        body: Vec::new(),
    };
    if has_aligned_columns(text) {
        builder.style.font_family = Some("Courier New".to_string());
        builder.style.font_size_pt = Some(10.0);
        diagnostics.push(Diagnostic::new(
            "txt.fixed_width_font",
            DiagnosticSeverity::Info,
            DiagnosticCategory::Compatibility,
            "document",
            "Columns in this file are lined up with spaces, so a fixed-width font (Courier New, 10 pt) was used.",
            "Bu dosyada sütunlar boşluklarla hizalanmış; bu yüzden sabit genişlikli yazı tipi (Courier New, 10 pt) kullanıldı.",
        ));
    }
    for line in (Lines { rest: text }) {
        builder.add_line(line)?;
    }

    let removed = builder.removed_controls;
    if removed > 0 {
        diagnostics.push(Diagnostic::new(
            "txt.control_characters_removed",
            DiagnosticSeverity::Warning,
            DiagnosticCategory::Fidelity,
            "document",
            format!(
                "{removed} invisible control characters were removed because UDF cannot store them."
            ),
            format!("UDF'de saklanamadığı için {removed} görünmez denetim karakteri kaldırıldı."),
        ));
    }
    let mut document = Document {
        body: builder.body,
        ..Document::default()
    };
    document.metadata.source_format = Some(SourceFormat::Txt);
    Ok(document)
}

fn limit(what: &str) -> ConvertError {
    CoreError::SecurityLimitExceeded(what.to_string()).into()
}

fn decode(bytes: &[u8]) -> DecodedText<'_> {
    if let Some(rest) = bytes.strip_prefix(&[0xEF, 0xBB, 0xBF]) {
        let text = String::from_utf8_lossy(rest);
        return DecodedText {
            damaged: match &text {
                Cow::Borrowed(_) => 0,
                Cow::Owned(text) => replacement_count(text),
            },
            text,
            encoding: "UTF-8",
            guess: None,
        };
    }
    if let Some(rest) = bytes.strip_prefix(&[0xFF, 0xFE]) {
        return decode_utf16(rest, UTF_16LE, None);
    }
    if let Some(rest) = bytes.strip_prefix(&[0xFE, 0xFF]) {
        return decode_utf16(rest, UTF_16BE, None);
    }
    if let Some(encoding) = utf16_without_mark(bytes) {
        return decode_utf16(
            bytes,
            encoding,
            Some(("every second byte is zero", "baytların her ikincisi sıfır")),
        );
    }
    if let Ok(text) = std::str::from_utf8(bytes) {
        return DecodedText {
            text: Cow::Borrowed(text),
            encoding: "UTF-8",
            guess: None,
            damaged: 0,
        };
    }

    // ISO-8859-9 and windows-1254 agree on every letter. They differ only in 0x80-0x9F, where
    // ISO-8859-9 has nothing but control codes, so any byte there settles the question.
    let (text, _) = WINDOWS_1254.decode_without_bom_handling(bytes);
    let undefined = text.chars().filter(|ch| is_c1_control(*ch)).count();
    let windows_only = bytes.iter().any(|b| matches!(b, 0x80..=0x9F));
    DecodedText {
        text: if undefined > 0 {
            Cow::Owned(text.replace(is_c1_control, "\u{FFFD}"))
        } else {
            text
        },
        encoding: if windows_only {
            "windows-1254"
        } else {
            "ISO-8859-9"
        },
        guess: Some(if windows_only {
            (
                "it is not UTF-8 and uses characters that ISO-8859-9 does not have",
                "UTF-8 değil ve ISO-8859-9'da bulunmayan karakterler içeriyor",
            )
        } else {
            (
                "it is not UTF-8; windows-1254 would give the same text",
                "UTF-8 değil; windows-1254 de aynı metni verir",
            )
        }),
        damaged: undefined,
    }
}

fn decode_utf16<'a>(
    bytes: &'a [u8],
    encoding: &'static encoding_rs::Encoding,
    guess: Option<(&'static str, &'static str)>,
) -> DecodedText<'a> {
    let (text, had_errors) = encoding.decode_without_bom_handling(bytes);
    DecodedText {
        damaged: if had_errors {
            replacement_count(&text)
        } else {
            0
        },
        text,
        encoding: encoding.name(),
        guess,
    }
}

/// Recognises UTF-16 without a byte order mark by the zero half of its Latin letters.
fn utf16_without_mark(bytes: &[u8]) -> Option<&'static encoding_rs::Encoding> {
    if bytes.is_empty() || !bytes.len().is_multiple_of(2) {
        return None;
    }
    let sample = &bytes[..bytes.len().min(ENCODING_SAMPLE_BYTES)];
    let pairs = sample.len() / 2;
    let zeros = |offset: usize| {
        let half = sample.iter().skip(offset).step_by(2);
        half.filter(|b| **b == 0).count()
    };
    let (first, second) = (zeros(0), zeros(1));
    let mostly = |count: usize| count * 10 >= pairs * 4;
    let hardly = |count: usize| count * 50 <= pairs;
    if mostly(second) && hardly(first) {
        Some(UTF_16LE)
    } else if mostly(first) && hardly(second) {
        Some(UTF_16BE)
    } else {
        None
    }
}

fn is_c1_control(ch: char) -> bool {
    matches!(ch, '\u{80}'..='\u{9F}')
}

fn replacement_count(text: &str) -> usize {
    text.matches(char::REPLACEMENT_CHARACTER).count()
}

fn reject_binary(decoded: &DecodedText<'_>) -> Result<()> {
    let (mut total, mut controls) = (0usize, 0usize);
    for ch in decoded.text.chars() {
        if ch == '\0' {
            return Err(not_text());
        }
        total += 1;
        controls += usize::from(
            ch.is_ascii_control() && !matches!(ch, '\t' | '\n' | '\r' | '\u{0C}' | '\u{0B}'),
        );
    }
    if controls * 20 > total.max(20) || decoded.damaged * 4 > total {
        return Err(not_text());
    }
    Ok(())
}

fn not_text() -> ConvertError {
    ConvertError::InvalidDocument(
        "the file contains binary data and is not a plain-text document".to_string(),
    )
}

fn report_encoding(decoded: &DecodedText<'_>, diagnostics: &mut DiagnosticCollector) {
    let encoding = decoded.encoding;
    diagnostics.push(match decoded.guess {
        None => Diagnostic::new(
            "txt.encoding",
            DiagnosticSeverity::Info,
            DiagnosticCategory::Compatibility,
            "document",
            format!("The text was read as {encoding}."),
            format!("Metin {encoding} olarak okundu."),
        ),
        Some((why_en, why_tr)) => Diagnostic::new(
            "txt.encoding_guessed",
            DiagnosticSeverity::Warning,
            DiagnosticCategory::Fidelity,
            "document",
            format!(
                "The file does not state its encoding. It was read as {encoding} because {why_en}. Check letters such as ğ, ı, İ and ş."
            ),
            format!(
                "Dosya, kodlamasını belirtmiyor. {encoding} olarak okundu; nedeni: {why_tr}. ğ, ı, İ ve ş gibi harfleri kontrol edin."
            ),
        ),
    });
    let damaged = decoded.damaged;
    if damaged > 0 {
        diagnostics.push(Diagnostic::new(
            "txt.undecodable_bytes",
            DiagnosticSeverity::Error,
            DiagnosticCategory::Fidelity,
            "document",
            format!(
                "{damaged} characters have no meaning in {encoding} and were replaced with U+FFFD. The file may be damaged or come from an old DOS program; save it as UTF-8 and try again."
            ),
            format!(
                "{damaged} karakterin {encoding} kodlamasında karşılığı yok; yerlerine U+FFFD konuldu. Dosya bozuk olabilir ya da eski bir DOS programından gelmiş olabilir; UTF-8 olarak kaydedip yeniden deneyin."
            ),
        ));
    }
}

/// Lines ended by CRLF, CR or LF. A terminator at the very end does not start another line.
struct Lines<'a> {
    rest: &'a str,
}

impl<'a> Iterator for Lines<'a> {
    type Item = &'a str;

    fn next(&mut self) -> Option<&'a str> {
        if self.rest.is_empty() {
            return None;
        }
        let Some(at) = self.rest.find(['\r', '\n']) else {
            return Some(std::mem::take(&mut self.rest));
        };
        let (line, terminator) = self.rest.split_at(at);
        let skip = if terminator.starts_with("\r\n") { 2 } else { 1 };
        self.rest = &terminator[skip..];
        Some(line)
    }
}

/// True when at least two lines place text in columns with spaces or `|`, as laboratory reports and
/// ledgers do. A proportional font would move such values under the wrong heading.
fn has_aligned_columns(text: &str) -> bool {
    let is_aligned = |line: &str| {
        let line = line.trim_matches(' ');
        line.contains("   ") || line.matches('|').count() >= 2
    };
    (Lines { rest: text })
        .filter(|line| is_aligned(line))
        .nth(1)
        .is_some()
}

struct TextBuilder<'l> {
    limits: &'l SecurityLimits,
    style: TextStyle,
    nodes: usize,
    removed_controls: usize,
    body: Vec<Block>,
}

impl TextBuilder<'_> {
    fn add_line(&mut self, line: &str) -> Result<()> {
        for (index, part) in line.split('\u{0C}').enumerate() {
            if index > 0 {
                self.charge(NODES_PER_PARAGRAPH)?;
                self.body.push(Block::PageBreak);
            }
            // The empty text around a form feed is not a blank line of its own.
            if !part.is_empty() || part.len() == line.len() {
                self.add_paragraph(part)?;
            }
        }
        Ok(())
    }

    fn add_paragraph(&mut self, text: &str) -> Result<()> {
        let separators = text.matches(is_separator).count();
        self.charge(NODES_PER_PARAGRAPH + NODES_PER_SEPARATOR * separators)?;
        let mut inlines = Vec::with_capacity(separators + 1);
        for piece in text.split_inclusive(is_separator) {
            let words = piece.trim_end_matches(is_separator);
            if !words.is_empty() {
                let visible = words.replace(is_unstorable, "");
                if visible.len() < words.len() {
                    self.removed_controls += words.matches(is_unstorable).count();
                }
                if !visible.is_empty() {
                    inlines.push(Inline::TextRun(TextRun {
                        text: visible,
                        style: self.style.clone(),
                    }));
                }
            }
            match piece[words.len()..].chars().next() {
                Some('\t') => inlines.push(Inline::Tab),
                Some(_) => inlines.push(Inline::LineBreak),
                None => {}
            }
        }
        self.body.push(Block::Paragraph(Paragraph {
            style_name: Some("hvl-default".to_string()),
            default_text_style: self.style.clone(),
            inlines,
            ..Paragraph::default()
        }));
        Ok(())
    }

    fn charge(&mut self, nodes: usize) -> Result<()> {
        self.nodes = self.nodes.saturating_add(nodes);
        if self.nodes > self.limits.max_xml_nodes {
            return Err(limit("the text file has too many lines or tabs"));
        }
        Ok(())
    }
}

/// Tab, vertical tab and the Unicode line separators, which end a line without ending the paragraph.
fn is_separator(ch: char) -> bool {
    matches!(ch, '\t' | '\u{0B}' | '\u{85}' | '\u{2028}' | '\u{2029}')
}

fn is_unstorable(ch: char) -> bool {
    ch.is_control() || matches!(ch, '\u{FFFE}' | '\u{FFFF}')
}
