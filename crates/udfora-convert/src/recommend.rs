//! Deterministic, offline choice between Editable and Visual Preservation.
//!
//! The editable pipeline runs in memory. Its diagnostics guide the decision, and the
//! chosen mode still has to pass the output checks before writing a file.

use crate::parsers::pdf::adaptive_pdf_dpi;
use serde::{Deserialize, Serialize};
use udfora_core::{
    ConversionMode, Diagnostic, DiagnosticCategory, DiagnosticSeverity, Locale, SecurityLimits,
    SourceFormat, detect_format_from_bytes_with_hint,
};

use crate::error::{ConvertError, Result};
use crate::external_renderer::detect_local_libreoffice;
use crate::pipeline::{ConversionOptions, ConversionResult, convert_bytes_with_hint};

/// How many diagnostics are quoted as reasons before the list is summarized.
const MAX_QUOTED_FINDINGS: usize = 4;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ModeSupport {
    /// Built into Udfora.
    Native,
    /// Works when LibreOffice is installed on this computer.
    NeedsLibreOffice,
    Unsupported,
}

impl ModeSupport {
    pub fn is_available(self, has_libreoffice: bool) -> bool {
        match self {
            Self::Native => true,
            Self::NeedsLibreOffice => has_libreoffice,
            Self::Unsupported => false,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct FormatCapabilities {
    pub format: SourceFormat,
    pub editable: ModeSupport,
    pub visual: ModeSupport,
}

/// Every source format the pipeline accepts, in the order it is shown to users.
pub const SOURCE_FORMATS: &[SourceFormat] = &[
    SourceFormat::Docx,
    SourceFormat::Doc,
    SourceFormat::Odt,
    SourceFormat::Rtf,
    SourceFormat::Pdf,
    SourceFormat::Txt,
    SourceFormat::Html,
    SourceFormat::Xlsx,
    SourceFormat::Xls,
    SourceFormat::Ods,
    SourceFormat::Png,
    SourceFormat::Jpeg,
    SourceFormat::Tiff,
    SourceFormat::Bmp,
    SourceFormat::Webp,
    #[cfg(feature = "heic")]
    SourceFormat::Heic,
    SourceFormat::Pages,
];

pub fn format_capabilities(format: SourceFormat) -> FormatCapabilities {
    use ModeSupport::{Native, NeedsLibreOffice, Unsupported};
    let (editable, visual) = match format {
        SourceFormat::Pdf => (Native, Native),
        SourceFormat::Docx
        | SourceFormat::Odt
        | SourceFormat::Rtf
        | SourceFormat::Html
        | SourceFormat::Xlsx
        | SourceFormat::Ods => (Native, NeedsLibreOffice),
        SourceFormat::Doc | SourceFormat::Xls => (NeedsLibreOffice, NeedsLibreOffice),
        SourceFormat::Txt => (Native, Unsupported),
        SourceFormat::Heic if !cfg!(feature = "heic") => (Unsupported, Unsupported),
        SourceFormat::Png
        | SourceFormat::Jpeg
        | SourceFormat::Tiff
        | SourceFormat::Bmp
        | SourceFormat::Webp
        | SourceFormat::Heic
        | SourceFormat::Pages => (Unsupported, Native),
        SourceFormat::Udf => (Unsupported, Unsupported),
    };
    FormatCapabilities {
        format,
        editable,
        visual,
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RecommendationConfidence {
    High,
    Medium,
    Low,
}

/// Recommended mode for one document, with the reasons in both interface languages.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ConversionRecommendation {
    pub format: SourceFormat,
    pub recommended_mode: ConversionMode,
    pub editable_supported: bool,
    pub visual_supported: bool,
    pub confidence: RecommendationConfidence,
    pub suggested_visual_dpi: u16,
    pub reasons_en: Vec<String>,
    pub reasons_tr: Vec<String>,
    pub warnings_en: Vec<String>,
    pub warnings_tr: Vec<String>,
}

impl ConversionRecommendation {
    pub fn reasons(&self, locale: Locale) -> &[String] {
        match locale {
            Locale::Tr => &self.reasons_tr,
            Locale::En => &self.reasons_en,
        }
    }

    pub fn warnings(&self, locale: Locale) -> &[String] {
        match locale {
            Locale::Tr => &self.warnings_tr,
            Locale::En => &self.warnings_en,
        }
    }

    fn reason(&mut self, en: impl Into<String>, tr: impl Into<String>) {
        self.reasons_en.push(en.into());
        self.reasons_tr.push(tr.into());
    }

    fn warn(&mut self, en: impl Into<String>, tr: impl Into<String>) {
        self.warnings_en.push(en.into());
        self.warnings_tr.push(tr.into());
    }

    fn quote(&mut self, findings: &[&Diagnostic]) {
        for d in findings.iter().take(MAX_QUOTED_FINDINGS) {
            self.reason(d.message_en.clone(), d.message_tr.clone());
        }
        if let Some(rest) = findings.len().checked_sub(MAX_QUOTED_FINDINGS)
            && rest > 0
        {
            self.reason(
                format!("The editable trial found {rest} additional changes."),
                format!("Düzenlenebilir mod denemesinde {rest} ek fark bulundu."),
            );
        }
    }
}

/// Recommends a mode without writing anything and without changing an explicit user choice.
///
/// Legacy Office files and print checks for uncached spreadsheet formulas can invoke the
/// local LibreOffice installation. Call this off the UI thread.
pub fn recommend_conversion(
    bytes: &[u8],
    extension_hint: Option<&str>,
    limits: &SecurityLimits,
) -> Result<ConversionRecommendation> {
    let options = ConversionOptions {
        limits: limits.clone(),
        ..ConversionOptions::default()
    };
    recommend_conversion_with_options(bytes, extension_hint, &options)
}

/// Run the same in-memory recommendation as Auto with the caller's quality,
/// cancellation and resource limits. A recommendation never writes an output.
pub fn recommend_conversion_with_options(
    bytes: &[u8],
    extension_hint: Option<&str>,
    options: &ConversionOptions,
) -> Result<ConversionRecommendation> {
    recommend_with_probe(bytes, extension_hint, options).map(|(rec, _)| rec)
}

/// Return the checked candidate so that automatic mode can reuse it.
pub(crate) fn recommend_with_probe(
    bytes: &[u8],
    extension_hint: Option<&str>,
    options: &ConversionOptions,
) -> Result<(ConversionRecommendation, Option<ConversionResult>)> {
    options.ensure_not_cancelled()?;
    let format = detect_format_from_bytes_with_hint(bytes, extension_hint, &options.limits)?;
    if format == SourceFormat::Udf {
        return Err(ConvertError::InputAlreadyUdf);
    }
    if format == SourceFormat::Heic && !cfg!(feature = "heic") {
        return Err(
            udfora_core::CoreError::UnsupportedFormat("HEIC/HEIF decoder disabled".into()).into(),
        );
    }
    let caps = format_capabilities(format);
    let has_libreoffice = detect_local_libreoffice().is_some();
    let mut rec = ConversionRecommendation {
        format,
        recommended_mode: ConversionMode::Editable,
        editable_supported: caps.editable.is_available(has_libreoffice),
        visual_supported: caps.visual.is_available(has_libreoffice),
        confidence: RecommendationConfidence::High,
        suggested_visual_dpi: options.visual_dpi,
        reasons_en: Vec::new(),
        reasons_tr: Vec::new(),
        warnings_en: Vec::new(),
        warnings_tr: Vec::new(),
    };
    if format == SourceFormat::Pdf && options.adaptive_visual_dpi {
        suggest_pdf_dpi(bytes, options, &mut rec);
    }

    if !has_libreoffice && [caps.editable, caps.visual].contains(&ModeSupport::NeedsLibreOffice) {
        let name = format.display_name();
        if rec.editable_supported {
            rec.warn(
                format!("Visual Preservation for {name} needs LibreOffice on this computer."),
                format!("{name} için Görsel Koruma, bu bilgisayarda LibreOffice kurulu olmasını gerektirir."),
            );
        } else {
            rec.confidence = RecommendationConfidence::Low;
            rec.warn(
                format!("{name} files can only be read with LibreOffice installed on this computer. Alternatively, save the file as DOCX, XLSX or PDF."),
                format!("{name} dosyaları yalnız bu bilgisayarda LibreOffice kuruluysa okunabilir. Dilerseniz dosyayı DOCX, XLSX veya PDF olarak kaydedin."),
            );
            return Ok((rec, None));
        }
    }

    if !rec.editable_supported {
        if matches!(
            format,
            SourceFormat::Png | SourceFormat::Jpeg | SourceFormat::Bmp | SourceFormat::Webp
        ) {
            crate::parsers::raster::check_still_image(bytes, format, &options.limits)?;
        }
        recommend_visual_only(&mut rec);
        return Ok((rec, None));
    }

    let probe_options = ConversionOptions {
        mode: ConversionMode::Editable,
        ..options.clone()
    };
    let probe = match convert_bytes_with_hint(bytes, extension_hint, &probe_options) {
        Ok(result) => result,
        Err(ConvertError::EditableModeRequiresTextLayer) => {
            rec.editable_supported = false;
            rec.recommended_mode = ConversionMode::VisualPreservation;
            rec.reason(
                "The pages are scans without a text layer, so there is no text to edit. Visual Preservation keeps each page as an image.",
                "Sayfalar metin katmanı olmayan taramalardan oluşuyor; düzenlenecek metin yok. Görsel Koruma her sayfayı görüntü olarak korur.",
            );
            return Ok((rec, None));
        }
        Err(e) => return Err(e),
    };

    // A different renderer can recover a layout loss. It must not bypass a security
    // or structure failure, or a comparison that never ran.
    probe.ensure_writable(true)?;
    // A renderer cannot restore absent source parts. Recommending it here would
    // either contradict the visual gate or silently bless an incomplete document.
    if let Some(problem) = probe.diagnostics.iter().find(|d| {
        d.severity == DiagnosticSeverity::Error
            && matches!(
                d.code.as_str(),
                "pdf.appearance_unverified"
                    | "pdf.xfa_form"
                    | "pdf.pages_missing"
                    | "pdf.page_content_unreadable"
                    | "pdf.structure_repaired"
                    | "docx.note_text_missing"
                    | "docx.header_part_missing"
                    | "docx.linked_image_missing"
                    | "docx.image_missing_relationship"
                    | "docx.missing_media_part"
                    | "docx.image_decode_failed"
                    | "rtf.image_decode_failed"
                    | "xlsx.picture_missing"
                    | "ods.image_missing"
                    | "odt.image_missing"
            )
    }) {
        if format == SourceFormat::Pdf {
            return Err(ConvertError::ValidationFailed(problem.code.clone()));
        }
        rec.editable_supported = false;
        rec.visual_supported = false;
        rec.confidence = RecommendationConfidence::Low;
        rec.warn(problem.message_en.clone(), problem.message_tr.clone());
        return Ok((rec, Some(probe)));
    }
    // Neither mode transfers PDF actions. Warn before conversion even if the
    // visible page can be kept and no layout change affects the choice.
    if let Some(link) = probe
        .diagnostics
        .iter()
        .find(|d| d.code == "pdf.link_action_omitted")
    {
        rec.warn(link.message_en.clone(), link.message_tr.clone());
    }
    if probe
        .diagnostics
        .iter()
        .any(|d| d.code == "analyze.image_requires_scaling")
    {
        rec.warn(
            "An image exceeds the printable area. Check its edges against a print preview of the source.",
            "Bir görsel yazdırılabilir alandan büyük. Kenarlarını kaynak belgenin baskı önizlemesiyle karşılaştırın.",
        );
    }
    // Neither candidate is safe: editing would lose a formula result, while
    // printing may truncate or round a value or its label.
    let has = |code: &str| probe.diagnostics.iter().any(|d| d.code == code);
    if has("ods.formula_without_value")
        || matches!(format, SourceFormat::Xlsx | SourceFormat::Xls)
            && has("xlsx.formula_without_value")
            && (has("xlsx.text_may_wrap") || has("xlsx.number_may_overflow"))
    {
        return Err(ConvertError::ValidationFailed(
            "spreadsheet.print_unverified".into(),
        ));
    }
    judge_editable_result(&probe, &mut rec);
    let check_formula = has("xlsx.formula_without_value");
    let check_image = format == SourceFormat::Docx
        && rec.recommended_mode == ConversionMode::VisualPreservation
        && (probe.source_stats.images != 0
            || has("analyze.image_requires_scaling")
            || has("diagnostics.truncated"));
    if rec.visual_supported && (check_formula || check_image) {
        // Check the actual printout for clipped photos or rounded amounts
        // before recommending a visual conversion. Auto reuses this candidate.
        drop(probe);
        let visual = convert_bytes_with_hint(
            bytes,
            extension_hint,
            &ConversionOptions {
                mode: ConversionMode::VisualPreservation,
                ..options.clone()
            },
        )?;
        visual.ensure_writable(false)?;
        rec.recommended_mode = ConversionMode::VisualPreservation;
        rec.confidence = RecommendationConfidence::Medium;
        if check_formula {
            rec.warn(
                "Some formulas lack stored results. Check the locally calculated values against the original workbook.",
                "Bazı formüllerin kayıtlı sonucu yok. Bu bilgisayarda hesaplanan değerleri özgün tabloyla karşılaştırın.",
            );
        }
        return Ok((rec, Some(visual)));
    }
    Ok((rec, Some(probe)))
}

fn recommend_visual_only(rec: &mut ConversionRecommendation) {
    rec.recommended_mode = ConversionMode::VisualPreservation;
    if rec.format == SourceFormat::Pages {
        rec.confidence = RecommendationConfidence::Low;
        rec.reason(
            "Pages files can only be converted from the preview Apple stores inside them.",
            "Pages dosyaları yalnız Apple'ın içine kaydettiği önizlemeden dönüştürülebilir.",
        );
        rec.warn(
            "The preview can be missing or incomplete. For a dependable result, export DOCX or PDF from Pages.",
            "Önizleme bulunmayabilir veya eksik olabilir. Güvenilir sonuç için Pages'ten DOCX veya PDF dışa aktarın.",
        );
    } else {
        let name = rec.format.display_name();
        rec.reason(
            format!("{name} is an image without a text layer, so it is embedded as a page image."),
            format!("{name} metin katmanı olmayan bir görseldir; sayfa görüntüsü olarak gömülür."),
        );
    }
}

fn judge_editable_result(probe: &ConversionResult, rec: &mut ConversionRecommendation) {
    let mut lost: Vec<&Diagnostic> = Vec::new();
    let mut changed: Vec<&Diagnostic> = Vec::new();
    for d in &probe.diagnostics {
        let bucket = match d.severity {
            DiagnosticSeverity::Error => &mut lost,
            _ if changes_appearance(d) => &mut changed,
            _ => continue,
        };
        if !bucket.iter().any(|seen| seen.code == d.code) {
            bucket.push(d);
        }
    }

    if !probe.is_acceptable() {
        if rec.visual_supported {
            rec.recommended_mode = ConversionMode::VisualPreservation;
            rec.reason(
                "The editable trial lost content. The findings below describe that trial.",
                "Düzenlenebilir mod denemesinde içerik kayboldu. Aşağıdaki bulgular bu denemeye ait.",
            );
        } else {
            rec.confidence = RecommendationConfidence::Low;
            rec.warn(
                "This document cannot be rebuilt reliably here. Editable mode loses content and Visual Preservation is not available.",
                "Bu belge burada güvenilir biçimde yeniden oluşturulamıyor. Düzenlenebilir mod içerik kaybediyor, Görsel Koruma ise kullanılamıyor.",
            );
        }
        rec.quote(&lost);
        return;
    }

    // Calc can clip a populated cell when the next column is occupied. Prefer the
    // verified cell contents if the only differences concern print pagination.
    if matches!(
        rec.format,
        SourceFormat::Xlsx | SourceFormat::Xls | SourceFormat::Ods
    ) && !changed.is_empty()
        && changed.iter().all(|d| {
            matches!(
                d.code.as_str(),
                "analyze.multipage_table"
                    | "xlsx.page_label_dropped"
                    | "xlsx.header_moved_to_body"
                    | "xlsx.text_may_wrap"
                    | "xlsx.number_may_overflow"
                    | "xlsx.center_across_selection"
                    | "udf.page_number_centred"
                    | "udf.table_header_repeat_unverified"
            )
        })
    {
        rec.confidence = RecommendationConfidence::Medium;
        rec.reason(
            "Editable cells keep their text even when the spreadsheet print area would cut it off.",
            "Hücrelerdeki metin yazdırma alanına sığmasa bile düzenlenebilir tabloda korunur.",
        );
        rec.warn(
            "Check the page breaks and headings against the workbook.",
            "Sayfa sonlarını ve başlıkları çalışma kitabıyla karşılaştırın.",
        );
        rec.quote(&changed);
        return;
    }

    let needs_visual = changed.len() > 1
        || changed
            .iter()
            .any(|d| rec.format == SourceFormat::Pdf || affects_layout(&d.code));
    if needs_visual && !rec.visual_supported {
        rec.confidence = RecommendationConfidence::Low;
        rec.warn(
            "The layout cannot be preserved here. Export a PDF or review the document in Editable mode.",
            "Bu bilgisayarda sayfa düzeni korunamıyor. PDF dışa aktarın veya belgeyi düzenlenebilir modda inceleyin.",
        );
        rec.quote(&changed);
        return;
    }
    if needs_visual {
        rec.recommended_mode = ConversionMode::VisualPreservation;
        rec.confidence = RecommendationConfidence::Medium;
        rec.reason(
            "The editable trial showed the following differences.",
            "Düzenlenebilir mod denemesinde şu farklar görüldü.",
        );
        rec.quote(&changed);
        return;
    }

    if changed.is_empty() && rec.format != SourceFormat::Pdf {
        rec.reason(
            "Text, tables and images carry over without a known loss, and the text stays editable.",
            "Metin, tablo ve görseller bilinen bir kayıp olmadan aktarılır; metin düzenlenebilir kalır.",
        );
        return;
    }
    rec.confidence = RecommendationConfidence::Medium;
    if rec.format == SourceFormat::Pdf {
        rec.reason(
            "The PDF contains readable text. No tables or columns were detected. Line breaks may change.",
            "PDF metni okunabildi. Tablo veya sütun algılanmadı. Satır sonları değişebilir.",
        );
    } else {
        rec.reason(
            "Text stays editable. Review the following changes.",
            "Metni düzenleyebilirsiniz. Aşağıdaki değişiklikleri kontrol edin.",
        );
    }
    rec.quote(&changed);
}

fn affects_layout(code: &str) -> bool {
    matches!(
        code,
        "analyze.multipage_table"
            | "analyze.image_requires_scaling"
            | "docx.columns_flattened"
            | "docx.floating_image_inlined"
            | "docx.section_layout_unified"
            | "docx.header_variants_dropped"
            | "docx.section_headers_differ"
            | "docx.textbox_flattened"
            | "docx.page_borders_dropped"
            | "docx.footnotes_appended"
            | "docx.math_equation_flattened"
            | "rtf.columns_flattened"
            | "rtf.section_margins_ignored"
            | "rtf.textbox_flattened"
            | "html.page_layout_unified"
            | "html.layout_simplified"
            | "html.table_position_lost"
            | "udf.mixed_section_layout_unsupported"
            | "udf.table_width_scaled_to_page"
            | "udf.image_anchor_inlined"
            | "udf.inline_image_row_wrapped"
            | "ods.overflow_as_span"
            | "udf.vertical_merge_split"
            | "udf.cell_shading_unverified"
            | "udf.page_break_in_cell_ignored"
            | "udf.mixed_cell_border_styles_collapsed"
    )
}

/// Accepted findings that make the page look different, as opposed to notes about provenance.
fn changes_appearance(d: &Diagnostic) -> bool {
    const NOT_VISIBLE: &[&str] = &[
        "docx.tracked_insertion_accepted",
        "pdf.editable_best_effort_text",
        "pdf.link_action_omitted",
        "validate.unicode_non_nfc",
        "validate.text_pool_missing_trailing_lf",
    ];
    if affects_layout(&d.code)
        || matches!(
            d.code.as_str(),
            "xlsx.text_may_wrap" | "xlsx.number_may_overflow"
        )
    {
        return true;
    }
    d.severity == DiagnosticSeverity::Warning
        && matches!(
            d.category,
            DiagnosticCategory::Fidelity | DiagnosticCategory::Compatibility
        )
        && !NOT_VISIBLE.contains(&d.code.as_str())
}

fn suggest_pdf_dpi(bytes: &[u8], options: &ConversionOptions, rec: &mut ConversionRecommendation) {
    let load_opts = lopdf::LoadOptions {
        max_decompressed_size: Some(options.limits.max_entry_bytes as usize),
        ..Default::default()
    };
    let Ok(pdf) = lopdf::Document::load_mem_with_options(bytes, load_opts) else {
        return;
    };
    let (page_count, dpi) = adaptive_pdf_dpi(&pdf, options.visual_dpi);
    rec.suggested_visual_dpi = dpi;
    if dpi < options.visual_dpi {
        rec.warn(
            format!("For {page_count} pages the full RGB estimate is {dpi} DPI. Lossless compression may allow a higher resolution. Check small print in UYAP Editor."),
            format!("{page_count} sayfa için tam renkli sayfa tahmini {dpi} DPI. Kayıpsız sıkıştırma daha yüksek çözünürlük sağlayabilir. Küçük yazıları UYAP Editörü’nde kontrol edin."),
        );
    }
}
