//! The two output channels: results on stdout, everything meant for a person on stderr.

use std::ffi::OsStr;
use std::io::{self, Write};
use std::path::Path;

use serde_json::Value;
use udfora_core::{Diagnostic, DiagnosticSeverity, Locale};

use crate::exit;

/// Picks one of two texts, always written side by side so that no message exists in one language
/// only.
pub fn pick<T>(locale: Locale, tr: T, en: T) -> T {
    match locale {
        Locale::Tr => tr,
        Locale::En => en,
    }
}

#[derive(Debug, Clone, Copy)]
pub struct Output {
    pub locale: Locale,
    pub json: bool,
}

impl Output {
    /// Writes a result to stdout and turns a failed write into an exit code.
    pub fn result(self, text: &str, code: u8) -> u8 {
        self.result_bytes(text.as_bytes(), code)
    }

    pub fn json(self, value: &Value, code: u8) -> u8 {
        self.result(&format!("{value:#}"), code)
    }

    /// One output path per line, byte for byte, so that names which are not valid Unicode can
    /// still be used by the next program in a pipe.
    pub fn path(self, path: &Path, code: u8) -> u8 {
        self.result_bytes(path.as_os_str().as_encoded_bytes(), code)
    }

    fn result_bytes(self, bytes: &[u8], code: u8) -> u8 {
        let mut stdout = io::stdout().lock();
        let written = stdout
            .write_all(bytes)
            .and_then(|()| stdout.write_all(b"\n"))
            .and_then(|()| stdout.flush());
        match written {
            Ok(()) => code,
            // The reader closed the pipe early, for example "udfora formats | head".
            Err(e) if e.kind() == io::ErrorKind::BrokenPipe => code,
            Err(e) => {
                self.note(&format!(
                    "{}: {e}",
                    pick(
                        self.locale,
                        "Sonuç yazılamadı",
                        "Could not write the result"
                    )
                ));
                exit::ERROR
            }
        }
    }

    /// Progress, reports and warnings. A closed terminal must not stop a conversion, so write
    /// errors are ignored.
    pub fn note(self, text: &str) {
        let _ = writeln!(io::stderr().lock(), "{text}");
    }

    /// A failure outside the per-file reports. Exactly one JSON document is printed in JSON mode.
    pub fn error(self, message: &str, code: u8) -> u8 {
        if self.json {
            return self.json(
                &serde_json::json!({ "error": message, "exit_code": code }),
                code,
            );
        }
        self.note(&format!(
            "{}: {message}",
            pick(self.locale, "Hata", "Error")
        ));
        code
    }
}

/// File name without its folder, safe to print: control characters could drive the terminal and
/// bidirectional overrides could disguise the extension.
pub fn file_label(path: &Path) -> String {
    let name = path.file_name().unwrap_or(path.as_os_str());
    printable(&OsStr::to_string_lossy(name))
}

pub fn printable(text: &str) -> String {
    text.chars()
        .map(|ch| match ch {
            '\u{200e}' | '\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}' => {
                '\u{fffd}'
            }
            ch if ch.is_control() => '\u{fffd}',
            ch => ch,
        })
        .collect()
}

pub fn diagnostic_lines(
    diagnostics: &[Diagnostic],
    minimum: DiagnosticSeverity,
    locale: Locale,
) -> Vec<String> {
    diagnostics
        .iter()
        .filter(|d| rank(d.severity) >= rank(minimum))
        .map(|d| {
            let level = match d.severity {
                DiagnosticSeverity::Error => pick(locale, "HATA", "ERROR"),
                DiagnosticSeverity::Warning => pick(locale, "UYARI", "WARNING"),
                DiagnosticSeverity::Info => pick(locale, "BİLGİ", "INFO"),
            };
            printable(&format!(
                "  [{level}] {} ({}): {}",
                d.code,
                d.location,
                d.message(locale)
            ))
        })
        .collect()
}

fn rank(severity: DiagnosticSeverity) -> u8 {
    match severity {
        DiagnosticSeverity::Info => 0,
        DiagnosticSeverity::Warning => 1,
        DiagnosticSeverity::Error => 2,
    }
}
