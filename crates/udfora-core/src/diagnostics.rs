use serde::{Deserialize, Serialize};

use crate::i18n::Locale;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DiagnosticSeverity {
    Info,
    Warning,
    Error,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DiagnosticCategory {
    Structure,
    Fidelity,
    Compatibility,
    Security,
    Visual,
    Signature,
}

/// Structured, redaction-safe diagnostic emitted by parsers, analyzers, serializers, and validators.
///
/// Diagnostics MUST NOT embed raw document text or sensitive full filesystem paths.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Diagnostic {
    pub code: String,
    pub severity: DiagnosticSeverity,
    pub category: DiagnosticCategory,
    pub location: String,
    pub message_en: String,
    pub message_tr: String,
}

impl Diagnostic {
    pub fn new(
        code: impl Into<String>,
        severity: DiagnosticSeverity,
        category: DiagnosticCategory,
        location: impl Into<String>,
        message_en: impl Into<String>,
        message_tr: impl Into<String>,
    ) -> Self {
        Self {
            code: code.into(),
            severity,
            category,
            location: location.into(),
            message_en: sanitize_text_for_log(&message_en.into(), 512),
            message_tr: sanitize_text_for_log(&message_tr.into(), 512),
        }
    }

    pub fn message(&self, locale: Locale) -> &str {
        match locale {
            Locale::En => &self.message_en,
            Locale::Tr => &self.message_tr,
        }
    }
}

/// Strips control/ANSI-escape characters and bounds length so untrusted XML tokens or filenames
/// cannot inject terminal escape sequences or blow up logs.
pub fn sanitize_text_for_log(input: &str, max_chars: usize) -> String {
    let mut out = String::with_capacity(input.len().min(max_chars));
    let mut count = 0usize;
    for ch in input.chars() {
        if count >= max_chars {
            out.push('…');
            break;
        }
        if ch.is_control() {
            continue;
        }
        out.push(ch);
        count += 1;
    }
    out
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DiagnosticCollector {
    max_entries: usize,
    truncated: bool,
    total_error_count: usize,
    has_security_error: bool,
    has_structure_error: bool,
    has_fidelity_error: bool,
    items: Vec<Diagnostic>,
}

impl Default for DiagnosticCollector {
    fn default() -> Self {
        Self::new(512)
    }
}

impl DiagnosticCollector {
    pub fn new(max_entries: usize) -> Self {
        Self {
            max_entries: max_entries.max(2),
            truncated: false,
            total_error_count: 0,
            has_security_error: false,
            has_structure_error: false,
            has_fidelity_error: false,
            items: Vec::new(),
        }
    }

    pub fn push(&mut self, diagnostic: Diagnostic) {
        if diagnostic.severity == DiagnosticSeverity::Error {
            self.total_error_count = self.total_error_count.saturating_add(1);
            match diagnostic.category {
                DiagnosticCategory::Security => self.has_security_error = true,
                DiagnosticCategory::Structure => self.has_structure_error = true,
                DiagnosticCategory::Fidelity => self.has_fidelity_error = true,
                _ => {}
            }
        }

        if self.items.len() < self.max_entries {
            self.items.push(diagnostic);
            return;
        }

        // Priority retention under truncation:
        // Security/Structure Errors > Fidelity Errors > Warnings/Info.
        if diagnostic.severity == DiagnosticSeverity::Error {
            let is_critical = matches!(
                diagnostic.category,
                DiagnosticCategory::Security | DiagnosticCategory::Structure
            );
            let victim = self
                .items
                .iter()
                .rposition(|d| {
                    d.severity != DiagnosticSeverity::Error && d.code != "diagnostics.truncated"
                })
                .or_else(|| {
                    if is_critical {
                        self.items.iter().rposition(|d| {
                            !matches!(
                                d.category,
                                DiagnosticCategory::Security | DiagnosticCategory::Structure
                            )
                        })
                    } else {
                        None
                    }
                });
            if let Some(idx) = victim {
                self.items[idx] = diagnostic;
            }
        }

        if !self.truncated {
            self.truncated = true;
            if let Some(idx) = self
                .items
                .iter()
                .rposition(|d| d.severity != DiagnosticSeverity::Error)
            {
                self.items[idx] = Diagnostic::new(
                    "diagnostics.truncated",
                    DiagnosticSeverity::Warning,
                    DiagnosticCategory::Structure,
                    "document",
                    "Additional non-error diagnostics were omitted after reaching the configured limit.",
                    "Yapılandırılan sınır aşıldığı için ek hata dışı tanılama iletileri kısaltıldı.",
                );
            }
        }
    }

    pub fn extend<I: IntoIterator<Item = Diagnostic>>(&mut self, iter: I) {
        for item in iter {
            self.push(item);
        }
    }

    pub fn items(&self) -> &[Diagnostic] {
        &self.items
    }

    pub fn into_vec(self) -> Vec<Diagnostic> {
        self.items
    }

    pub fn has_errors(&self) -> bool {
        self.total_error_count > 0
    }

    pub fn has_blocking_error(&self) -> bool {
        self.has_security_error || self.has_structure_error || self.has_fidelity_error
    }

    /// Returns `true` if any `Security` or `Structure` error was recorded.
    /// These errors MUST NEVER be bypassed by `--allow-degraded`.
    pub fn has_unbypassable_error(&self) -> bool {
        self.has_security_error || self.has_structure_error
    }

    pub fn has_security_error(&self) -> bool {
        self.has_security_error
    }

    pub fn has_structure_error(&self) -> bool {
        self.has_structure_error
    }

    pub fn has_fidelity_error(&self) -> bool {
        self.has_fidelity_error
    }

    pub fn has_warnings(&self) -> bool {
        self.items
            .iter()
            .any(|d| d.severity == DiagnosticSeverity::Warning)
    }

    pub fn error_count(&self) -> usize {
        self.total_error_count
    }

    pub fn is_truncated(&self) -> bool {
        self.truncated
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn truncation_never_hides_error_diagnostics() {
        let mut c = DiagnosticCollector::new(5);
        for i in 0..10 {
            c.push(Diagnostic::new(
                format!("warn.{i}"),
                DiagnosticSeverity::Warning,
                DiagnosticCategory::Compatibility,
                "doc",
                "warn",
                "uyarı",
            ));
        }
        c.push(Diagnostic::new(
            "sec.bad",
            DiagnosticSeverity::Error,
            DiagnosticCategory::Security,
            "doc",
            "security error",
            "güvenlik hatası",
        ));
        assert!(c.has_errors());
        assert!(c.has_blocking_error());
        assert!(c.is_truncated());
        assert!(c.items().iter().any(|d| d.code == "sec.bad"));
    }
}
