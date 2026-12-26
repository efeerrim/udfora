//! A Calc printout is an intermediate artifact. It can already have omitted a label,
//! shown ###, or rounded a stored amount before producing any PDF drawing commands.
//! Compare the frequencies of words and plain numeric tokens without logging them.
//! This is a loss detector. It cannot certify cell positions or number formats.

use std::collections::HashMap;

use udfora_core::{
    CoreError, Diagnostic, DiagnosticCategory, DiagnosticCollector, DiagnosticSeverity,
    SecurityLimits,
};
use udfora_document::{Block, Document, Inline};

use crate::Result;

pub(crate) enum PrintCheck {
    Spreadsheet(SpreadsheetPrintCheck),
    Office { require_images: bool },
}

#[derive(Default)]
pub(crate) struct SpreadsheetPrintCheck {
    words: HashMap<String, usize>,
    numbers: HashMap<String, usize>,
    hash_labels: usize,
    overflow: bool,
}

impl SpreadsheetPrintCheck {
    pub(crate) fn from_cells(
        doc: &Document,
        calculated: Option<&Document>,
        limits: &SecurityLimits,
    ) -> Result<Self> {
        let mut check = Self::default();
        let recalculated: HashMap<_, _> = calculated.into_iter().flat_map(cells).collect();
        for (position, cell) in cells(doc) {
            for block in &cell.blocks {
                let Block::Paragraph(p) = block else { continue };
                if p.inlines
                    .iter()
                    .any(|i| matches!(i, Inline::Unsupported(u) if u.source_tag == "f"))
                {
                    // The stored workbook has no result. Check the same cell in the
                    // independently exported calculation, never the placeholder.
                    let Some([Block::Paragraph(value)]) =
                        recalculated.get(&position).map(|c| c.blocks.as_slice())
                    else {
                        return Err(unverified());
                    };
                    let text = value.plain_text();
                    if text.trim().is_empty()
                        || value
                            .inlines
                            .iter()
                            .any(|i| matches!(i, Inline::Unsupported(_)))
                    {
                        return Err(unverified());
                    }
                    check.expect(&text, limits)?;
                } else if !p
                    .inlines
                    .iter()
                    .any(|i| matches!(i, Inline::Unsupported(_)))
                {
                    check.expect(&p.plain_text(), limits)?;
                }
            }
        }
        Ok(check)
    }

    fn expect(&mut self, text: &str, limits: &SecurityLimits) -> Result<()> {
        for token in text.split_whitespace() {
            if hash_label(token) {
                self.hash_labels += 1;
            } else if let Some(key) = numeric_key(token) {
                *self.numbers.entry(key).or_default() += 1;
            } else {
                for word in words(token) {
                    *self.words.entry(word.to_owned()).or_default() += 1;
                }
            }
            if self.words.len() + self.numbers.len() > limits.max_table_cells.saturating_mul(4) {
                return Err(CoreError::SecurityLimitExceeded(
                    "too many distinct spreadsheet values".into(),
                )
                .into());
            }
        }
        Ok(())
    }

    pub(crate) fn observe(&mut self, line: &str) {
        for token in line.split_whitespace() {
            if hash_label(token) {
                self.overflow |= self.hash_labels == 0;
                self.hash_labels = self.hash_labels.saturating_sub(1);
            } else if let Some(key) = numeric_key(token) {
                if let Some(count) = self.numbers.get_mut(&key) {
                    *count = count.saturating_sub(1);
                }
            } else {
                for word in words(token) {
                    if let Some(count) = self.words.get_mut(word) {
                        *count = count.saturating_sub(1);
                    }
                }
            }
        }
    }

    pub(crate) fn report(self, diagnostics: &mut DiagnosticCollector) {
        if self.words.values().any(|&count| count > 0) || self.hash_labels > 0 {
            diagnostics.push(Diagnostic::new(
                "spreadsheet.print_clipped",
                DiagnosticSeverity::Error,
                DiagnosticCategory::Fidelity,
                "document",
                "Some cell text could not be verified in the printout. Widen the cells or adjust the print area and try again.",
                "Bazı hücrelerdeki metin baskıda doğrulanamadı. Hücreleri genişletin veya yazdırma alanını ayarlayıp yeniden deneyin.",
            ));
        }
        if self.overflow || self.numbers.values().any(|&count| count > 0) {
            diagnostics.push(Diagnostic::new(
                "spreadsheet.print_number_unverified",
                DiagnosticSeverity::Error,
                DiagnosticCategory::Fidelity,
                "document",
                "A number is missing, rounded or unreadable in the printout. Widen the columns and check the values in print preview.",
                "Baskıda bir sayı eksik, yuvarlanmış veya okunamıyor. Sütunları genişletin ve baskı önizlemesinde değerleri kontrol edin.",
            ));
        }
    }
}

fn unverified() -> crate::ConvertError {
    crate::ConvertError::ValidationFailed("spreadsheet.print_unverified".into())
}

fn cells(
    doc: &Document,
) -> impl Iterator<Item = ((usize, usize, usize), &udfora_document::TableCell)> {
    doc.body
        .iter()
        .filter_map(|block| match block {
            Block::Table(table) => Some(table),
            _ => None,
        })
        .enumerate()
        .flat_map(|(table, contents)| {
            contents
                .rows
                .iter()
                .flat_map(|row| &row.cells)
                .map(move |cell| ((table, cell.grid_row, cell.grid_col), cell))
        })
}

fn hash_label(token: &str) -> bool {
    token.len() >= 3 && token.bytes().all(|c| c == b'#')
}

fn words(token: &str) -> impl Iterator<Item = &str> {
    token
        .split(|c: char| !c.is_alphanumeric())
        .filter(|word| word.chars().any(char::is_alphabetic))
}

// Keep digits, signs and separator positions. Decimal punctuation can differ
// between the workbook locale and the local rendering process. Never round.
fn numeric_key(token: &str) -> Option<String> {
    let n = token.trim_matches(['₺', '$', '€', '£']);
    (n.bytes().any(|b| b.is_ascii_digit())
        && n.chars().all(|c| {
            c.is_ascii_digit()
                || matches!(c, '.' | ',' | '+' | '-' | '−' | '%' | '(' | ')' | 'e' | 'E')
        }))
    .then(|| n.replace(',', ".").replace('−', "-"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn print_counts_include_repeats_decimals_signs_and_literal_hash_labels() {
        let safe = |printed: &str| {
            let mut check = SpreadsheetPrintCheck::default();
            check
                .expect("### Pay Pay 2534,91 −12 12 12", &SecurityLimits::default())
                .unwrap();
            check.observe(printed);
            let mut diagnostics = DiagnosticCollector::default();
            check.report(&mut diagnostics);
            !diagnostics.has_fidelity_error()
        };
        assert!(safe("### Pay Pay 2534.91 -12 12 12"));
        assert!(!safe("### Pay Pay 2535 -12 12 12"));
        assert!(!safe("### Pay Pay 2534.91 12 12 12"));
        assert!(!safe("### Pay Pay 2534.91 -12 12"));
        assert!(!safe("### Pay Pay 2534.91 -12 12 12 ###"));
        assert!(!safe("### Pa Pay 2534.91 -12 12 12"));
    }
}
