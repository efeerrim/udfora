use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use serde::{Deserialize, Serialize};
use udfora_core::io_safe::read_file_bounded;
use udfora_core::{
    ConversionMode, Diagnostic, DiagnosticCategory, DiagnosticCollector, DiagnosticSeverity,
    OverwritePolicy, SecurityLimits, SourceFormat, default_output_path,
    detect_format_from_bytes_with_hint, write_atomic,
};
use udfora_document::{Document, DocumentStats};
use udfora_udf::{UdfWriteOptions, write_udf_bytes};
use udfora_validate::{ValidationReport, validate_conversion_output};

use crate::analyze::analyze_layout_and_compatibility;
use crate::error::{ConvertError, Result};
use crate::external_renderer::convert_via_isolated_libreoffice;
use crate::parsers::docx::parse_docx_bytes;
use crate::parsers::html::parse_html_bytes;
use crate::parsers::odf::{parse_ods_bytes, parse_odt_bytes};
use crate::parsers::pages::parse_pages_bytes;
use crate::parsers::pdf::parse_pdf_for_source;
use crate::parsers::raster::parse_raster_bytes;
use crate::parsers::rtf::parse_rtf_bytes;
use crate::parsers::txt::parse_txt_bytes;
use crate::parsers::xlsx::parse_xlsx_bytes;
use crate::prepare::{prepare_for_local_renderer, prepare_for_print};
use crate::print_check::{PrintCheck, SpreadsheetPrintCheck};
use crate::recommend::{ConversionRecommendation, RecommendationConfidence, recommend_with_probe};

#[derive(Debug, Clone)]
pub struct ConversionOptions {
    pub mode: ConversionMode,
    pub overwrite: OverwritePolicy,
    pub visual_dpi: u16,
    /// When `true` (default), `visual_dpi` is an upper bound. Long documents may
    /// use lossless strips or a lower reported resolution to fit the image budget.
    /// The budget is an estimate, never a guarantee about a particular editor session.
    /// Set to `false` when the user picked an exact DPI; oversized output then fails closed.
    pub adaptive_visual_dpi: bool,
    /// When `false` (default), any fidelity error blocks the output. Enabling it accepts
    /// `Fidelity` degradation only: structurally invalid output and `Security`/`Structure`
    /// errors are refused regardless of this flag.
    pub allow_degraded: bool,
    pub limits: SecurityLimits,
    /// Set to `true` from any thread to stop the conversion before the output is written.
    pub cancel: Option<Arc<AtomicBool>>,
}

impl Default for ConversionOptions {
    fn default() -> Self {
        Self {
            mode: ConversionMode::Editable,
            overwrite: OverwritePolicy::Forbid,
            visual_dpi: 150,
            adaptive_visual_dpi: true,
            allow_degraded: false,
            limits: SecurityLimits::default(),
            cancel: None,
        }
    }
}

impl ConversionOptions {
    pub(crate) fn ensure_not_cancelled(&self) -> Result<()> {
        match &self.cancel {
            Some(flag) if flag.load(Ordering::Relaxed) => Err(ConvertError::Cancelled),
            _ => Ok(()),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ConversionResult {
    pub source_format: SourceFormat,
    pub mode: ConversionMode,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub rendered_dpi: Option<u16>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub output_path: Option<PathBuf>,
    pub output_bytes_len: usize,
    pub source_stats: DocumentStats,
    pub validation: ValidationReport,
    pub diagnostics: Vec<Diagnostic>,
    /// Raw archive bytes. Call [`ConversionResult::ensure_writable`] before persisting them:
    /// they are populated even when the conversion is not acceptable, so callers can preview
    /// or report on a rejected result.
    #[serde(skip)]
    pub udf_bytes: Vec<u8>,
    #[serde(skip)]
    pub intermediate_document: Document,
}

impl ConversionResult {
    /// Returns `true` only when structural validation passed, model fidelity is acceptable,
    /// and NO blocking `Error` diagnostic occurred anywhere in parsing, serialization, or validation.
    pub fn is_acceptable(&self) -> bool {
        self.validation.is_conversion_acceptable()
            && !self.has_error_in(&[
                DiagnosticCategory::Structure,
                DiagnosticCategory::Security,
                DiagnosticCategory::Fidelity,
            ])
    }

    /// Applies the fail-closed gate. `allow_degraded` can only waive `Fidelity` errors.
    pub fn ensure_writable(&self, allow_degraded: bool) -> Result<()> {
        if self.is_acceptable() {
            return Ok(());
        }
        let waivable = self.validation.is_allow_degraded_safe()
            && !self.has_error_in(&[DiagnosticCategory::Structure, DiagnosticCategory::Security]);
        if waivable && allow_degraded {
            return Ok(());
        }

        let mut codes: Vec<&str> = Vec::new();
        for d in &self.diagnostics {
            if d.severity == DiagnosticSeverity::Error && !codes.contains(&d.code.as_str()) {
                codes.push(&d.code);
            }
        }
        codes.truncate(6);
        let summary = if codes.is_empty() {
            "structural or fidelity verification failed".to_string()
        } else {
            codes.join(", ")
        };
        let hint = if waivable {
            "output not written; retry with --allow-degraded only after manual review"
        } else {
            "output not written; structure and security failures cannot be overridden"
        };
        Err(ConvertError::ValidationFailed(format!(
            "{summary} ({hint})"
        )))
    }

    fn has_error_in(&self, categories: &[DiagnosticCategory]) -> bool {
        self.diagnostics
            .iter()
            .any(|d| d.severity == DiagnosticSeverity::Error && categories.contains(&d.category))
    }
}

/// A conversion whose mode was chosen by the deterministic local recommender, kept together
/// with the recommendation so callers always show which mode was used and why.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AutoConversionOutcome {
    pub recommendation: ConversionRecommendation,
    pub result: ConversionResult,
}

/// Runs the in-memory pipeline without a filename hint. See [`convert_bytes_with_hint`].
pub fn convert_bytes(bytes: &[u8], options: &ConversionOptions) -> Result<ConversionResult> {
    convert_bytes_with_hint(bytes, None, options)
}

/// Runs the complete in-memory conversion pipeline:
/// format detection -> source parser -> IR -> layout/compatibility analysis -> UDF serialization -> validation.
///
/// `extension_hint` only disambiguates formats without a unique signature (TXT, HTML fragments,
/// OLE2 `.doc` vs `.xls`); it never overrides what the bytes say.
///
/// Returns `Ok` for degraded results so they can be inspected. Use
/// [`ConversionResult::ensure_writable`] before persisting `udf_bytes`.
pub fn convert_bytes_with_hint(
    bytes: &[u8],
    extension_hint: Option<&str>,
    options: &ConversionOptions,
) -> Result<ConversionResult> {
    options.ensure_not_cancelled()?;
    let source_format = detect_format_from_bytes_with_hint(bytes, extension_hint, &options.limits)?;
    let mut diagnostics = DiagnosticCollector::new(options.limits.max_diagnostics);

    let document = parse_source(bytes, source_format, options, &mut diagnostics)?;
    options.ensure_not_cancelled()?;

    analyze_layout_and_compatibility(&document, &mut diagnostics);

    let write_opts = UdfWriteOptions {
        format_id: "1.8".to_string(),
        limits: options.limits.clone(),
    };
    let udf_out = write_udf_bytes(&document, &write_opts)?;
    diagnostics.extend(udf_out.diagnostics);
    options.ensure_not_cancelled()?;

    let mut validation =
        validate_conversion_output(&document, &udf_out.archive_bytes, &options.limits);
    diagnostics.extend(validation.diagnostics.clone());

    // Parser and serializer errors must also fail the validation report. The sticky flags are
    // carried separately because the diagnostic list itself is truncated at `max_diagnostics`.
    validation.has_security_error |= diagnostics.has_security_error();
    validation.has_structure_error |= diagnostics.has_structure_error();
    validation.has_fidelity_error |= diagnostics.has_fidelity_error();
    for d in diagnostics.items() {
        if d.severity == DiagnosticSeverity::Error
            && !validation
                .diagnostics
                .iter()
                .any(|vd| vd.code == d.code && vd.location == d.location)
        {
            validation.diagnostics.push(d.clone());
        }
    }

    Ok(ConversionResult {
        source_format,
        mode: options.mode,
        rendered_dpi: document.metadata.rendered_dpi,
        output_path: None,
        output_bytes_len: udf_out.archive_bytes.len(),
        source_stats: document.stats(),
        validation,
        diagnostics: diagnostics.into_vec(),
        udf_bytes: udf_out.archive_bytes,
        intermediate_document: document,
    })
}

/// Converts a document on disk and atomically writes the `.udf` result without ever modifying the source.
///
/// Fail-closed: see [`ConversionResult::ensure_writable`] for what `allow_degraded` can waive.
pub fn convert_file(
    input: &Path,
    output: Option<&Path>,
    options: &ConversionOptions,
) -> Result<ConversionResult> {
    let target_path = resolve_output_path(input, output, options)?;
    let input_bytes = read_file_bounded(input, options.limits.max_compressed_bytes)?;
    let result = convert_bytes_with_hint(&input_bytes, extension_of(input), options)?;
    persist(result, input, target_path, options)
}

/// Like [`convert_file`], but lets the deterministic local recommender choose the mode.
/// `options.mode` is ignored; the returned recommendation explains the choice.
pub fn convert_file_auto(
    input: &Path,
    output: Option<&Path>,
    options: &ConversionOptions,
) -> Result<AutoConversionOutcome> {
    let target_path = resolve_output_path(input, output, options)?;
    let input_bytes = read_file_bounded(input, options.limits.max_compressed_bytes)?;
    let hint = extension_of(input);

    let (mut recommendation, probe) = recommend_with_probe(&input_bytes, hint, options)?;
    if !recommendation.editable_supported && !recommendation.visual_supported {
        if probe.is_some() {
            return Err(ConvertError::ValidationFailed(
                "auto.incomplete_source".into(),
            ));
        }
        return Err(ConvertError::UnsupportedModeForFormat {
            format: recommendation.format.display_name().to_string(),
            mode: "auto".to_string(),
            reason: recommendation.warnings_en.join(" "),
        });
    }
    // A preview cannot establish the page count of the original Pages document.
    // A low-confidence editable fallback likewise needs a deliberate user choice.
    if recommendation.confidence == RecommendationConfidence::Low {
        return Err(ConvertError::ValidationFailed(
            if recommendation.format == SourceFormat::Pages {
                "pages.preview_unverified".into()
            } else {
                "auto.layout_unverified".into()
            },
        ));
    }

    let auto_options = ConversionOptions {
        mode: recommendation.recommended_mode,
        // A right-click conversion can never serve as a manual review copy.
        allow_degraded: false,
        ..options.clone()
    };
    let result = match probe {
        Some(checked) if checked.mode == auto_options.mode => checked,
        _ => convert_bytes_with_hint(&input_bytes, hint, &auto_options)?,
    };
    if let Some(dpi) = result.rendered_dpi {
        recommendation.suggested_visual_dpi = dpi;
    }
    let result = persist(result, input, target_path, &auto_options)?;
    Ok(AutoConversionOutcome {
        recommendation,
        result,
    })
}

fn extension_of(path: &Path) -> Option<&str> {
    path.extension().and_then(|e| e.to_str())
}

/// Resolves the target and refuses an existing output before any expensive work starts.
fn resolve_output_path(
    input: &Path,
    output: Option<&Path>,
    options: &ConversionOptions,
) -> Result<PathBuf> {
    let target_path = output
        .map(Path::to_path_buf)
        .unwrap_or_else(|| default_output_path(input));
    if options.overwrite == OverwritePolicy::Forbid
        && std::fs::symlink_metadata(&target_path).is_ok()
    {
        return Err(udfora_core::CoreError::OutputAlreadyExists.into());
    }
    Ok(target_path)
}

fn persist(
    mut result: ConversionResult,
    input: &Path,
    target_path: PathBuf,
    options: &ConversionOptions,
) -> Result<ConversionResult> {
    result.ensure_writable(options.allow_degraded)?;
    options.ensure_not_cancelled()?;
    write_atomic(
        &target_path,
        &result.udf_bytes,
        options.overwrite,
        Some(input),
    )?;
    result.output_path = Some(target_path);
    Ok(result)
}

fn parse_source(
    bytes: &[u8],
    format: SourceFormat,
    options: &ConversionOptions,
    diagnostics: &mut DiagnosticCollector,
) -> Result<Document> {
    let limits = &options.limits;
    match (format, options.mode) {
        (SourceFormat::Udf, _) => Err(ConvertError::InputAlreadyUdf),
        (SourceFormat::Pdf, _) => parse_pdf(bytes, options, diagnostics),

        (SourceFormat::Docx, ConversionMode::Editable) => {
            parse_docx_bytes(bytes, limits, diagnostics)
        }
        (SourceFormat::Odt, ConversionMode::Editable) => {
            parse_odt_bytes(bytes, limits, diagnostics)
        }
        (SourceFormat::Ods, ConversionMode::Editable) => {
            parse_ods_bytes(bytes, limits, diagnostics)
        }
        (SourceFormat::Xlsx, ConversionMode::Editable) => {
            parse_xlsx_bytes(bytes, limits, diagnostics)
        }
        (SourceFormat::Rtf, ConversionMode::Editable) => {
            parse_rtf_bytes(bytes, limits, diagnostics)
        }
        (SourceFormat::Html, ConversionMode::Editable) => {
            parse_html_bytes(bytes, limits, diagnostics)
        }
        (SourceFormat::Txt, ConversionMode::Editable) => {
            parse_txt_bytes(bytes, limits, diagnostics)
        }
        (SourceFormat::Doc | SourceFormat::Xls, ConversionMode::Editable) => {
            parse_legacy_office(bytes, format, options, diagnostics)
        }

        (
            SourceFormat::Png
            | SourceFormat::Jpeg
            | SourceFormat::Tiff
            | SourceFormat::Bmp
            | SourceFormat::Webp
            | SourceFormat::Heic,
            ConversionMode::VisualPreservation,
        ) => parse_raster_bytes(bytes, format, options, diagnostics),
        (SourceFormat::Pages, ConversionMode::VisualPreservation) => {
            parse_pages_bytes(bytes, options, diagnostics)
        }
        (
            SourceFormat::Docx
            | SourceFormat::Doc
            | SourceFormat::Odt
            | SourceFormat::Ods
            | SourceFormat::Xlsx
            | SourceFormat::Xls
            | SourceFormat::Rtf
            | SourceFormat::Html,
            ConversionMode::VisualPreservation,
        ) => render_via_libreoffice(bytes, format, options, diagnostics),

        (
            SourceFormat::Png
            | SourceFormat::Jpeg
            | SourceFormat::Tiff
            | SourceFormat::Bmp
            | SourceFormat::Webp
            | SourceFormat::Heic,
            ConversionMode::Editable,
        ) => Err(unsupported_mode(
            format,
            options.mode,
            "a raster image has no text layer to edit; retry explicitly with --mode visual",
        )),
        (SourceFormat::Pages, ConversionMode::Editable) => Err(unsupported_mode(
            format,
            options.mode,
            "the Pages format is proprietary; retry with --mode visual, or export DOCX from Pages",
        )),
        (SourceFormat::Txt, ConversionMode::VisualPreservation) => Err(unsupported_mode(
            format,
            options.mode,
            "plain text has no page appearance to preserve; retry with --mode editable",
        )),
    }
}

fn unsupported_mode(format: SourceFormat, mode: ConversionMode, reason: &str) -> ConvertError {
    ConvertError::UnsupportedModeForFormat {
        format: format.display_name().to_string(),
        mode: match mode {
            ConversionMode::Editable => "editable",
            ConversionMode::VisualPreservation => "visual",
        }
        .to_string(),
        reason: reason.to_string(),
    }
}

pub(crate) fn parse_pdf(
    bytes: &[u8],
    options: &ConversionOptions,
    diagnostics: &mut DiagnosticCollector,
) -> Result<Document> {
    parse_pdf_for_source(bytes, None, options, diagnostics)
}

/// Renders a sanitized copy of the document to PDF with an isolated local LibreOffice process,
/// then rasterizes the pages. The original bytes are never handed to LibreOffice unchecked.
fn render_via_libreoffice(
    bytes: &[u8],
    format: SourceFormat,
    options: &ConversionOptions,
    diagnostics: &mut DiagnosticCollector,
) -> Result<Document> {
    let prepared = prepare_for_print(bytes, format, &options.limits, diagnostics)?;
    let pdf_bytes = convert_via_isolated_libreoffice(
        &prepared.bytes,
        format,
        "pdf",
        &options.limits,
        options.cancel.as_ref(),
    )?;
    let check = if matches!(
        format,
        SourceFormat::Xlsx | SourceFormat::Xls | SourceFormat::Ods
    ) {
        let mut findings = DiagnosticCollector::new(options.limits.max_diagnostics);
        let editable = ConversionOptions {
            mode: ConversionMode::Editable,
            ..options.clone()
        };
        let source = parse_source(bytes, format, &editable, &mut findings)?;
        if findings.has_unbypassable_error() {
            return Err(ConvertError::ValidationFailed(
                "spreadsheet.source_unverified".into(),
            ));
        }
        let calculated = if format == SourceFormat::Xlsx
            && findings
                .items()
                .iter()
                .any(|d| d.code == "xlsx.formula_without_value")
            && !diagnostics.has_blocking_error()
        {
            // Calc can round a value while printing. Read its full result from
            // another isolated export of the same sanitized workbook.
            let workbook = convert_via_isolated_libreoffice(
                &prepared.bytes,
                format,
                "xlsx",
                &options.limits,
                options.cancel.as_ref(),
            )?;
            let mut calculated = DiagnosticCollector::new(options.limits.max_diagnostics);
            let doc = parse_xlsx_bytes(&workbook, &options.limits, &mut calculated)?;
            if calculated.has_blocking_error() {
                return Err(ConvertError::ValidationFailed(
                    "spreadsheet.print_unverified".into(),
                ));
            }
            diagnostics.push(Diagnostic::new(
                "spreadsheet.formulas_calculated",
                DiagnosticSeverity::Warning,
                DiagnosticCategory::Fidelity,
                "document",
                "LibreOffice calculated missing formula results locally. Check these values against the original workbook.",
                "Kayıtlı sonucu olmayan formülleri bu bilgisayarda LibreOffice hesapladı. Değerleri özgün tabloyla karşılaştırın.",
            ));
            Some(doc)
        } else {
            None
        };
        PrintCheck::Spreadsheet(SpreadsheetPrintCheck::from_cells(
            &source,
            calculated.as_ref(),
            &options.limits,
        )?)
    } else {
        PrintCheck::Office {
            require_images: prepared.check_word_images,
        }
    };
    let mut doc = parse_pdf_for_source(&pdf_bytes, Some(check), options, diagnostics)?;
    doc.metadata.source_format = Some(format);

    let name = format.display_name();
    diagnostics.push(Diagnostic::new(
        format!("{}.visual_via_libreoffice", format.default_extension()),
        DiagnosticSeverity::Info,
        DiagnosticCategory::Visual,
        "document",
        format!(
            "{name} pages were rendered offline with the local LibreOffice installation and embedded as PNGs. Line breaks and fonts can differ from the application that created the file."
        ),
        format!(
            "{name} sayfaları bu bilgisayardaki LibreOffice ile çevrimdışı oluşturuldu ve PNG olarak gömüldü. Satır sonları ve yazı tipleri, dosyayı oluşturan uygulamadan farklı olabilir."
        ),
    ));
    Ok(doc)
}

/// Upgrades legacy binary Office files to their OOXML counterpart with an isolated local
/// LibreOffice process, then parses the result with the native parser.
fn parse_legacy_office(
    bytes: &[u8],
    format: SourceFormat,
    options: &ConversionOptions,
    diagnostics: &mut DiagnosticCollector,
) -> Result<Document> {
    let limits = &options.limits;
    let prepared = prepare_for_local_renderer(bytes, format, limits, diagnostics)?;
    let target_ext = if format == SourceFormat::Xls {
        "xlsx"
    } else {
        "docx"
    };
    let upgraded = convert_via_isolated_libreoffice(
        &prepared,
        format,
        target_ext,
        limits,
        options.cancel.as_ref(),
    )?;
    let mut doc = if format == SourceFormat::Xls {
        parse_xlsx_bytes(&upgraded, limits, diagnostics)?
    } else {
        parse_docx_bytes(&upgraded, limits, diagnostics)?
    };
    doc.metadata.source_format = Some(format);

    let name = format.display_name();
    let target = target_ext.to_ascii_uppercase();
    diagnostics.push(Diagnostic::new(
        format!("{}.upgraded_via_libreoffice", format.default_extension()),
        DiagnosticSeverity::Info,
        DiagnosticCategory::Compatibility,
        "document",
        format!(
            "Legacy {name} content was read through the local LibreOffice installation ({name} to {target}). Compare the output with the original before filing it."
        ),
        format!(
            "Eski {name} içeriği bu bilgisayardaki LibreOffice üzerinden okundu ({name} → {target}). Sunmadan önce çıktıyı özgün belgeyle karşılaştırın."
        ),
    ));
    Ok(doc)
}
