use serde::{Deserialize, Serialize};
use udfora_core::{Diagnostic, DiagnosticCategory, DiagnosticSeverity};
use udfora_document::DocumentStats;

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct StructuralChecks {
    pub archive_valid: bool,
    pub xml_well_formed: bool,
    pub udf_schema_valid: bool,
    pub offsets_valid: bool,
    pub unicode_valid: bool,
    pub tables_valid: bool,
    pub images_valid: bool,
    pub page_bounds_valid: bool,
}

impl StructuralChecks {
    pub fn all_passed(&self) -> bool {
        self.archive_valid
            && self.xml_well_formed
            && self.udf_schema_valid
            && self.offsets_valid
            && self.unicode_valid
            && self.tables_valid
            && self.images_valid
            && self.page_bounds_valid
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StructuralValidationReport {
    pub valid: bool,
    pub checks: StructuralChecks,
    pub format_id: Option<String>,
    pub xml_encoding: Option<String>,
    pub stats: Option<DocumentStats>,
    pub signed: bool,
    pub unsupported_element_count: usize,
    #[serde(default)]
    pub estimated_uyap_image_heap_bytes: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FidelityValidationReport {
    pub acceptable: bool,
    pub text_preservation_ratio: f64,
    pub text_order_preserved: bool,
    pub turkish_chars_source: usize,
    pub turkish_chars_output: usize,
    pub turkish_chars_preserved: bool,
    pub turkish_char_mismatches: Vec<String>,
    pub source_paragraphs: usize,
    pub output_paragraphs: usize,
    pub source_page_breaks: usize,
    pub output_page_breaks: usize,
    pub source_tables: usize,
    pub output_tables: usize,
    pub source_table_rows: usize,
    pub output_table_rows: usize,
    pub source_table_cells: usize,
    pub output_table_cells: usize,
    pub source_merged_cells: usize,
    pub output_merged_cells: usize,
    /// Vertically merged cells were written as open cells, because UYAP cannot merge rows.
    #[serde(default)]
    pub vertical_merges_split: bool,
    pub source_table_border_edges: usize,
    pub output_table_border_edges: usize,
    pub table_borders_preserved: bool,
    pub source_images: usize,
    pub output_images: usize,
    /// Web and e-mail links; other targets cannot be stored and are reported by the writer.
    #[serde(default)]
    pub source_hyperlinks: usize,
    #[serde(default)]
    pub output_hyperlinks: usize,
    #[serde(default)]
    pub hyperlinks_preserved: bool,
    pub margins_preserved: bool,
    pub dimensions_preserved: bool,
    pub orientation_preserved: bool,
    pub potential_overflow_detected: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "status", rename_all = "snake_case")]
pub enum VisualVerificationStatus {
    Unavailable {
        reason_en: String,
        reason_tr: String,
    },
    Compared {
        pages_compared: usize,
        mean_diff_ratio: f64,
        max_diff_ratio: f64,
        passed: bool,
    },
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct VisualVerificationReport {
    pub outcome: VisualVerificationStatus,
}

impl Default for VisualVerificationReport {
    fn default() -> Self {
        Self {
            outcome: VisualVerificationStatus::Unavailable {
                reason_en: "Official UYAP Editor rendering verification is unavailable on this host; structural validity and model fidelity were checked independently.".to_string(),
                reason_tr: "Bu sistemde resmi UYAP Editör görsel doğrulaması mevcut değil; yapısal geçerlilik ve model sadakati bağımsız olarak denetlendi.".to_string(),
            },
        }
    }
}

/// Complete validation result keeping structural validity, model fidelity, and visual verification distinct.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ValidationReport {
    pub structural: StructuralValidationReport,
    pub fidelity: Option<FidelityValidationReport>,
    pub visual: VisualVerificationReport,
    pub diagnostics: Vec<Diagnostic>,
    #[serde(default)]
    pub has_security_error: bool,
    #[serde(default)]
    pub has_structure_error: bool,
    #[serde(default)]
    pub has_fidelity_error: bool,
}

impl ValidationReport {
    pub fn is_structurally_valid(&self) -> bool {
        self.structural.valid
    }

    /// Fail-closed fidelity gate: returns `false` when fidelity report is missing or unacceptable.
    pub fn is_fidelity_acceptable(&self) -> bool {
        self.fidelity.as_ref().is_some_and(|f| f.acceptable)
    }

    /// Returns `true` if any `Security` or `Structure` error occurred anywhere in validation.
    /// These errors MUST NEVER be bypassed even when `--allow-degraded` is passed.
    pub fn has_unbypassable_error(&self) -> bool {
        self.has_security_error
            || self.has_structure_error
            || self.diagnostics.iter().any(|d| {
                d.severity == DiagnosticSeverity::Error
                    && matches!(
                        d.category,
                        DiagnosticCategory::Structure | DiagnosticCategory::Security
                    )
            })
    }

    pub fn has_blocking_error(&self) -> bool {
        self.has_unbypassable_error()
            || self.has_fidelity_error
            || self.diagnostics.iter().any(|d| {
                d.severity == DiagnosticSeverity::Error
                    && d.category == DiagnosticCategory::Fidelity
            })
    }

    /// A review copy may contain known losses. It still needs a completed comparison.
    pub fn is_allow_degraded_safe(&self) -> bool {
        self.fidelity.is_some() && self.is_structurally_valid() && !self.has_unbypassable_error()
    }

    /// Fail-closed conversion acceptance gate requiring valid structure, acceptable fidelity,
    /// and zero blocking errors.
    pub fn is_conversion_acceptable(&self) -> bool {
        self.is_structurally_valid() && self.is_fidelity_acceptable() && !self.has_blocking_error()
    }
}
