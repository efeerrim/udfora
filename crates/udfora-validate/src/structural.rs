use std::path::Path;

use roxmltree::{Document as XmlDoc, Node, ParsingOptions};
use udfora_core::io_safe::read_file_bounded;
use udfora_core::{
    Diagnostic, DiagnosticCategory, DiagnosticCollector, DiagnosticSeverity, SecurityLimits,
};
use udfora_document::{Block, ColumnWidth, Document, Inline, Table, validate_document_invariants};
use udfora_udf::{UdfError, UdfReadOutput, read_udf_bytes};
use unicode_normalization::UnicodeNormalization;

use crate::fidelity::compare_document_fidelity;
use crate::report::{
    StructuralChecks, StructuralValidationReport, ValidationReport, VisualVerificationReport,
};

/// UYAP 5.4.20 failed at 114 MiB of decoded images with its default 200 MiB heap.
const UYAP_DEFAULT_JVM_SAFE_IMAGE_HEAP_BYTES: u64 = 96 * 1024 * 1024;

pub fn validate_udf_file(path: &Path, limits: &SecurityLimits) -> ValidationReport {
    match read_file_bounded(path, limits.max_compressed_bytes) {
        Ok(bytes) => validate_udf_bytes(&bytes, limits),
        Err(err) => failed_report(
            "validate.file_read_failed",
            &format!("Could not read input file safely: {err}"),
            &format!("Girdi dosyası güvenli biçimde okunamadı: {err}"),
            DiagnosticCategory::Structure,
        ),
    }
}

/// Validates a standalone `.udf` byte payload for archive, XML, schema, UTF-16 offset,
/// Unicode, table geometry, image payload, and page boundary integrity.
pub fn validate_udf_bytes(bytes: &[u8], limits: &SecurityLimits) -> ValidationReport {
    let (report, _) = validate_udf_bytes_inner(bytes, limits);
    report
}

fn validate_udf_bytes_inner(
    bytes: &[u8],
    limits: &SecurityLimits,
) -> (ValidationReport, Option<UdfReadOutput>) {
    let mut diagnostics = DiagnosticCollector::new(limits.max_diagnostics);

    let read_out = match read_udf_bytes(bytes, limits) {
        Ok(out) => out,
        Err(err) => {
            let (code, category) = match &err {
                UdfError::Core(_) => ("validate.archive_error", DiagnosticCategory::Security),
                UdfError::MissingContentXml => (
                    "validate.missing_content_xml",
                    DiagnosticCategory::Structure,
                ),
                UdfError::InvalidXml { .. } => {
                    ("validate.invalid_xml", DiagnosticCategory::Structure)
                }
                UdfError::NonNumericSpan => {
                    ("validate.span_not_a_number", DiagnosticCategory::Structure)
                }
                UdfError::InvalidOffset {
                    start,
                    length,
                    pool_len,
                } if start.saturating_add(*length) > *pool_len => (
                    if start.checked_add(*length).is_none() {
                        "validate.span_overflow"
                    } else {
                        "validate.span_out_of_bounds"
                    },
                    DiagnosticCategory::Structure,
                ),
                UdfError::InvalidOffset { .. } => (
                    "validate.invalid_utf16_offset",
                    DiagnosticCategory::Structure,
                ),
                UdfError::Encoding(_) => ("validate.encoding_error", DiagnosticCategory::Fidelity),
                _ => ("validate.parse_failed", DiagnosticCategory::Structure),
            };
            return (
                failed_report(
                    code,
                    &format!("UDF structural parsing failed: {err}"),
                    &format!("UDF yapısal çözümlemesi başarısız oldu: {err}"),
                    category,
                ),
                None,
            );
        }
    };

    diagnostics.extend(read_out.inspection.diagnostics.clone());

    let mut checks = StructuralChecks {
        archive_valid: read_out.inspection.has_content_xml,
        xml_well_formed: true,
        udf_schema_valid: matches!(
            read_out.inspection.format_id.as_deref(),
            Some("1.8") | Some("1.7")
        ),
        offsets_valid: true,
        unicode_valid: true,
        tables_valid: true,
        images_valid: true,
        page_bounds_valid: true,
    };

    if !checks.udf_schema_valid {
        diagnostics.push(Diagnostic::new(
            "validate.schema_version",
            DiagnosticSeverity::Error,
            DiagnosticCategory::Structure,
            "template.format_id",
            "UDF root <template> must declare format_id=\"1.8\" or \"1.7\".",
            "UDF kök <template> öğesi format_id=\"1.8\" veya \"1.7\" içermelidir.",
        ));
    }

    // Independent AST-based XML check for span monotonicity, non-overlap, resolver existence, and trailing LF.
    validate_raw_spans_and_resolvers(
        &read_out.raw_content_xml,
        read_out.inspection.text_pool_utf16_units,
        limits,
        &mut checks,
        &mut diagnostics,
    );

    // Validate model invariants (table grids, resource references, finite measurements).
    if let Err(err) = validate_document_invariants(&read_out.document, limits) {
        checks.tables_valid = false;
        diagnostics.push(Diagnostic::new(
            "validate.model_invariant_failed",
            DiagnosticSeverity::Error,
            DiagnosticCategory::Structure,
            "document",
            format!("Document structural invariant violated: {err}"),
            format!("Belge yapısal kuralı ihlal edildi: {err}"),
        ));
    }

    // Unicode integrity check: reject U+FFFD replacement chars and warn on non-NFC combining sequences.
    let full_text = read_out.document.full_plain_text();
    if full_text.contains('\u{FFFD}') {
        checks.unicode_valid = false;
        diagnostics.push(Diagnostic::new(
            "validate.unicode_replacement_char",
            DiagnosticSeverity::Error,
            DiagnosticCategory::Fidelity,
            "content",
            "Unicode replacement character (U+FFFD) found in document text; character encoding corruption detected.",
            "Belge metninde Unicode ikame karakteri (U+FFFD) tespit edildi; karakter kodlaması bozulmuş olabilir.",
        ));
    }
    let nfc_text: String = full_text.nfc().collect();
    if nfc_text != full_text {
        diagnostics.push(Diagnostic::new(
            "validate.unicode_non_nfc",
            DiagnosticSeverity::Warning,
            DiagnosticCategory::Compatibility,
            "content",
            "Document text contains decomposed (non-NFC) Unicode sequences which may render inconsistently in older JRE fonts.",
            "Belge metni ayrışık (NFC olmayan) Unicode dizileri içeriyor; eski JRE yazı tiplerinde tutarsız görünebilir.",
        ));
    }

    // Check image payloads and page boundary clipping across headers, body, and footers.
    check_blocks_bounds_and_images(
        &read_out.document,
        &read_out.document.body,
        "body",
        &mut checks,
        &mut diagnostics,
    );
    for (idx, h) in read_out.document.headers.iter().enumerate() {
        check_blocks_bounds_and_images(
            &read_out.document,
            &h.blocks,
            &format!("headers[{idx}]"),
            &mut checks,
            &mut diagnostics,
        );
    }
    for (idx, f) in read_out.document.footers.iter().enumerate() {
        check_blocks_bounds_and_images(
            &read_out.document,
            &f.blocks,
            &format!("footers[{idx}]"),
            &mut checks,
            &mut diagnostics,
        );
    }

    // Estimate official UYAP Editor v5.4.20 decoded BufferedImage heap usage across all image occurrences.
    let estimated_uyap_image_heap_bytes = estimate_uyap_decoded_image_heap(&read_out.document);
    if estimated_uyap_image_heap_bytes > UYAP_DEFAULT_JVM_SAFE_IMAGE_HEAP_BYTES {
        let est_mib = (estimated_uyap_image_heap_bytes as f64) / (1024.0 * 1024.0);
        let threshold_mib = UYAP_DEFAULT_JVM_SAFE_IMAGE_HEAP_BYTES / (1024 * 1024);
        let est_mib_tr = format!("{est_mib:.1}").replace('.', ",");
        diagnostics.push(Diagnostic::new(
            "validate.uyap_jvm_heap_exceeded",
            DiagnosticSeverity::Error,
            DiagnosticCategory::Fidelity,
            "document.images",
            format!(
                "The decoded images may need {est_mib:.1} MiB, above Udfora’s {threshold_mib} MiB limit. UYAP Editor 5.4.20 may run out of memory when opening this file. Let Udfora choose the resolution during conversion or reduce the image sizes in a copy of the source."
            ),
            format!(
                "Görseller açıldığında yaklaşık {est_mib_tr} MiB bellek gerektiriyor. Bu değer Udfora’nın {threshold_mib} MiB sınırını aşıyor. UYAP Editör 5.4.20 dosyayı açarken bellek yetersiz kalabilir. Dönüştürürken çözünürlüğü Udfora’nın seçmesine izin verin veya kaynak belgenin bir kopyasında görselleri küçültün."
            ),
        ));
    }

    // Use sticky collector flags so diagnostic truncation cannot mask security/structure/fidelity errors.
    let has_security_error = diagnostics.has_security_error();
    let has_structure_error = diagnostics.has_structure_error();
    let has_fidelity_error = diagnostics.has_fidelity_error();
    let has_unbypassable = diagnostics.has_unbypassable_error();
    if has_unbypassable {
        checks.tables_valid = checks.tables_valid
            && !diagnostics
                .items()
                .iter()
                .any(|d| d.code == "udf.overlapping_table_cells");
        checks.images_valid = checks.images_valid
            && !diagnostics
                .items()
                .iter()
                .any(|d| d.code.starts_with("udf.image_"));
    }

    // Structural validity gates on checks + unbypassable Security/Structure errors.
    // (Fidelity errors such as validate.uyap_jvm_heap_exceeded still fail is_conversion_acceptable().)
    let valid = checks.all_passed() && !has_unbypassable;
    let stats = read_out.inspection.stats.clone();

    let report = ValidationReport {
        structural: StructuralValidationReport {
            valid,
            checks,
            format_id: read_out.inspection.format_id.clone(),
            xml_encoding: Some(read_out.inspection.xml_encoding.clone()),
            unsupported_element_count: stats.unsupported_elements,
            stats: Some(stats),
            signed: read_out.inspection.signature.present,
            estimated_uyap_image_heap_bytes,
        },
        fidelity: None,
        visual: VisualVerificationReport::default(),
        diagnostics: diagnostics.into_vec(),
        has_security_error,
        has_structure_error,
        has_fidelity_error,
    };
    (report, Some(read_out))
}

/// Validates a converted `.udf` archive BOTH structurally and against the source intermediate `Document`,
/// reusing the single parsed `UdfReadOutput` without decoding the archive twice.
pub fn validate_conversion_output(
    source: &Document,
    udf_bytes: &[u8],
    limits: &SecurityLimits,
) -> ValidationReport {
    let (mut report, read_out_opt) = validate_udf_bytes_inner(udf_bytes, limits);

    if let Some(parsed) = read_out_opt {
        let mut fidelity_diags = DiagnosticCollector::new(limits.max_diagnostics);
        let fidelity = compare_document_fidelity(source, &parsed.document, &mut fidelity_diags);
        report.has_security_error |= fidelity_diags.has_security_error();
        report.has_structure_error |= fidelity_diags.has_structure_error();
        report.has_fidelity_error |= fidelity_diags.has_fidelity_error() || !fidelity.acceptable;
        report.fidelity = Some(fidelity);
        report.diagnostics.extend(fidelity_diags.into_vec());
    }

    report
}

/// Independently traverses `<template>` via `roxmltree` AST (never raw substring matching)
/// to check monotonic non-overlapping UTF-16 spans, resolver definitions, and trailing LF.
fn validate_raw_spans_and_resolvers(
    raw_xml: &str,
    pool_utf16_units: usize,
    limits: &SecurityLimits,
    checks: &mut StructuralChecks,
    diagnostics: &mut DiagnosticCollector,
) {
    let opts = ParsingOptions {
        allow_dtd: false,
        nodes_limit: limits.max_xml_nodes as u32,
        ..Default::default()
    };
    let Ok(xml) = XmlDoc::parse_with_options(raw_xml, opts) else {
        checks.xml_well_formed = false;
        return;
    };
    let root = xml.root_element();

    let mut defined_styles = std::collections::HashSet::<String>::new();
    defined_styles.insert("hvl-default".to_string());
    if let Some(styles_node) = root
        .children()
        .find(|n| n.is_element() && n.tag_name().name() == "styles")
    {
        for s in styles_node
            .children()
            .filter(|n| n.is_element() && n.tag_name().name() == "style")
        {
            if let Some(name) = s.attribute("name") {
                defined_styles.insert(name.to_string());
            }
        }
    }

    let Some(elements_node) = root
        .children()
        .find(|n| n.is_element() && n.tag_name().name() == "elements")
    else {
        checks.offsets_valid = false;
        diagnostics.push(Diagnostic::new(
            "validate.missing_elements_section",
            DiagnosticSeverity::Error,
            DiagnosticCategory::Structure,
            "template.elements",
            "UDF content.xml is missing required <elements> section.",
            "UDF content.xml dosyasında zorunlu <elements> bölümü eksik.",
        ));
        return;
    };

    if let Some(resolver) = elements_node.attribute("resolver")
        && !resolver.is_empty()
        && !defined_styles.contains(resolver)
    {
        checks.udf_schema_valid = false;
        diagnostics.push(Diagnostic::new(
            "validate.unknown_resolver",
            DiagnosticSeverity::Error,
            DiagnosticCategory::Structure,
            "elements.resolver",
            format!("Elements resolver style '{resolver}' is not defined in <styles>."),
            format!("Elements resolver stili '{resolver}' <styles> bölümünde tanımlı değil."),
        ));
    }

    let mut prev_end: usize = 0;
    let mut saw_any_span = false;
    check_spans_ast(
        elements_node,
        pool_utf16_units,
        &mut prev_end,
        &mut saw_any_span,
        checks,
        diagnostics,
    );

    if let Some(content_node) = root
        .children()
        .find(|n| n.is_element() && n.tag_name().name() == "content")
    {
        let mut last_char: Option<char> = None;
        for c in content_node.children() {
            if let Some(t) = c.text()
                && let Some(ch) = t.chars().last()
            {
                last_char = Some(ch);
            }
        }
        if let Some(ch) = last_char
            && ch != '\n'
        {
            diagnostics.push(Diagnostic::new(
                "validate.text_pool_missing_trailing_lf",
                DiagnosticSeverity::Warning,
                DiagnosticCategory::Compatibility,
                "template.content",
                "CDATA text pool does not end with a newline (\\n); official UYAP Editor expects paragraph termination.",
                "CDATA metin havuzu satır sonu (\\n) ile bitmiyor; resmi UYAP Editör paragraf sonlandırması bekler.",
            ));
        }
    }
}

fn check_spans_ast(
    node: Node<'_, '_>,
    pool_utf16_units: usize,
    prev_end: &mut usize,
    saw_any_span: &mut bool,
    checks: &mut StructuralChecks,
    diagnostics: &mut DiagnosticCollector,
) {
    for child in node.children().filter(|n| n.is_element()) {
        if let (Some(so_str), Some(len_str)) =
            (child.attribute("startOffset"), child.attribute("length"))
        {
            let (Ok(start), Ok(len)) = (so_str.parse::<usize>(), len_str.parse::<usize>()) else {
                checks.offsets_valid = false;
                diagnostics.push(Diagnostic::new(
                    "validate.span_not_a_number",
                    DiagnosticSeverity::Error,
                    DiagnosticCategory::Structure,
                    "elements.content",
                    "The position of a text span is not a whole number, or it is negative.",
                    "Bir metin aralığının konumu tam sayı değil veya negatif.",
                ));
                return;
            };
            let Some(end) = start.checked_add(len) else {
                checks.offsets_valid = false;
                diagnostics.push(Diagnostic::new(
                    "validate.span_overflow",
                    DiagnosticSeverity::Error,
                    DiagnosticCategory::Structure,
                    "elements.content",
                    "UTF-16 span startOffset + length overflowed integer bounds.",
                    "UTF-16 aralığında startOffset + length tamsayı sınırını aştı.",
                ));
                return;
            };
            if end > pool_utf16_units {
                checks.offsets_valid = false;
                diagnostics.push(Diagnostic::new(
                    "validate.span_out_of_bounds",
                    DiagnosticSeverity::Error,
                    DiagnosticCategory::Structure,
                    "elements.content",
                    format!(
                        "UTF-16 span ({start}..{end}) exceeds text pool length ({pool_utf16_units})."
                    ),
                    format!(
                        "UTF-16 aralığı ({start}..{end}) metin havuzu uzunluğunu ({pool_utf16_units}) aşıyor."
                    ),
                ));
                return;
            }
            if *saw_any_span && start < *prev_end {
                checks.offsets_valid = false;
                diagnostics.push(Diagnostic::new(
                    "validate.span_overlap_or_disorder",
                    DiagnosticSeverity::Error,
                    DiagnosticCategory::Structure,
                    "elements.content",
                    format!(
                        "UTF-16 span starting at {start} overlaps or precedes previous span end ({prev_end})."
                    ),
                    format!(
                        "{start} konumundan başlayan UTF-16 aralığı önceki aralık sonuyla ({prev_end}) çakışıyor veya sırası bozuk."
                    ),
                ));
                return;
            }
            *saw_any_span = true;
            *prev_end = end;
        }
        check_spans_ast(
            child,
            pool_utf16_units,
            prev_end,
            saw_any_span,
            checks,
            diagnostics,
        );
        if !checks.offsets_valid {
            return;
        }
    }
}

fn estimate_uyap_decoded_image_heap(doc: &Document) -> u64 {
    let mut total = estimate_blocks_image_heap(doc, &doc.body);
    for h in &doc.headers {
        total = total.saturating_add(estimate_blocks_image_heap(doc, &h.blocks));
    }
    for f in &doc.footers {
        total = total.saturating_add(estimate_blocks_image_heap(doc, &f.blocks));
    }
    total
}

fn estimate_blocks_image_heap(doc: &Document, blocks: &[Block]) -> u64 {
    let mut total = 0u64;
    for block in blocks {
        match block {
            Block::Paragraph(p) => {
                for inline in &p.inlines {
                    if let Inline::Image(img) = inline
                        && let Some(res) = doc.find_resource(&img.resource_id)
                    {
                        let bpp: u64 = if res.media_type == "image/png"
                            && res.bytes.get(24..26) == Some(&[8, 3])
                        {
                            1
                        } else if res.media_type == "image/jpeg" || png_is_opaque_rgb(&res.bytes) {
                            3
                        } else {
                            4
                        };
                        let px = (res.pixel_width as u64).saturating_mul(res.pixel_height as u64);
                        total = total.saturating_add(px.saturating_mul(bpp));
                    }
                }
            }
            Block::Table(t) => {
                for row in &t.rows {
                    for cell in &row.cells {
                        total = total.saturating_add(estimate_blocks_image_heap(doc, &cell.blocks));
                    }
                }
            }
            _ => {}
        }
    }
    total
}

fn png_is_opaque_rgb(bytes: &[u8]) -> bool {
    bytes.len() >= 26
        && bytes.starts_with(&[0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A])
        && matches!(bytes[25], 0 | 2 | 3)
}

fn check_blocks_bounds_and_images(
    doc: &Document,
    blocks: &[Block],
    loc: &str,
    checks: &mut StructuralChecks,
    diagnostics: &mut DiagnosticCollector,
) {
    let printable_w = doc.page_layout.printable_width_pt();
    let printable_h = doc.page_layout.printable_height_pt();

    for (idx, block) in blocks.iter().enumerate() {
        let bloc = format!("{loc}[{idx}]");
        match block {
            Block::Paragraph(p) => {
                for (ii, inline) in p.inlines.iter().enumerate() {
                    if let Inline::Image(img) = inline {
                        let iloc = format!("{bloc}.inlines[{ii}]");
                        match doc.find_resource(&img.resource_id) {
                            None => {
                                checks.images_valid = false;
                                diagnostics.push(Diagnostic::new(
                                    "validate.image_resource_missing",
                                    DiagnosticSeverity::Error,
                                    DiagnosticCategory::Structure,
                                    iloc.clone(),
                                    "Image element references a missing binary resource.",
                                    "Görsel öğesi eksik bir ikili kaynağa referans veriyor.",
                                ));
                            }
                            Some(res) => {
                                if res.pixel_width == 0 || res.pixel_height == 0 {
                                    checks.images_valid = false;
                                    diagnostics.push(Diagnostic::new(
                                        "validate.image_unreadable",
                                        DiagnosticSeverity::Error,
                                        DiagnosticCategory::Structure,
                                        iloc.clone(),
                                        "Embedded image bytes could not be decoded as a valid PNG/JPEG/GIF/BMP/WebP image.",
                                        "Gömülü görsel verisi geçerli bir resim biçimi olarak çözülemedi.",
                                    ));
                                }
                            }
                        }
                        if img.width_pt > printable_w + 1.0 || img.height_pt > printable_h + 1.0 {
                            checks.page_bounds_valid = false;
                            diagnostics.push(Diagnostic::new(
                                "validate.image_exceeds_page_bounds",
                                DiagnosticSeverity::Error,
                                DiagnosticCategory::Fidelity,
                                iloc,
                                format!(
                                    "Image dimensions ({:.1}x{:.1} pt) exceed printable page area ({:.1}x{:.1} pt); content may clip.",
                                    img.width_pt, img.height_pt, printable_w, printable_h
                                ),
                                format!(
                                    "Görsel boyutları ({:.1}x{:.1} pt) yazdırılabilir sayfa alanını ({:.1}x{:.1} pt) aşıyor; içerik kırpılabilir.",
                                    img.width_pt, img.height_pt, printable_w, printable_h
                                ),
                            ));
                        }
                    }
                }
            }
            Block::Table(table) => {
                check_table_bounds(doc, table, &bloc, printable_w, checks, diagnostics);
            }
            Block::PageBreak | Block::SectionBreak(_) | Block::Unsupported(_) => {}
        }
    }
}

fn check_table_bounds(
    doc: &Document,
    table: &Table,
    loc: &str,
    printable_w: f64,
    checks: &mut StructuralChecks,
    diagnostics: &mut DiagnosticCollector,
) {
    let total_pt: f64 = table
        .column_widths
        .iter()
        .filter_map(|cw| match cw {
            ColumnWidth::Points(pt) => Some(*pt),
            _ => None,
        })
        .sum();
    if total_pt > printable_w + 2.0 {
        checks.page_bounds_valid = false;
        diagnostics.push(Diagnostic::new(
            "validate.table_exceeds_page_width",
            DiagnosticSeverity::Error,
            DiagnosticCategory::Fidelity,
            loc.to_string(),
            format!(
                "Table column widths total {total_pt:.1} pt, exceeding printable page width ({printable_w:.1} pt)."
            ),
            format!(
                "Tablo sütun genişlikleri toplamı ({total_pt:.1} pt) yazdırılabilir sayfa genişliğini ({printable_w:.1} pt) aşıyor."
            ),
        ));
    }

    for (ri, row) in table.rows.iter().enumerate() {
        for (ci, cell) in row.cells.iter().enumerate() {
            check_blocks_bounds_and_images(
                doc,
                &cell.blocks,
                &format!("{loc}.rows[{ri}].cells[{ci}]"),
                checks,
                diagnostics,
            );
        }
    }
}

fn failed_report(
    code: &str,
    msg_en: &str,
    msg_tr: &str,
    category: DiagnosticCategory,
) -> ValidationReport {
    ValidationReport {
        structural: StructuralValidationReport {
            valid: false,
            checks: StructuralChecks::default(),
            format_id: None,
            xml_encoding: None,
            stats: None,
            signed: false,
            unsupported_element_count: 0,
            estimated_uyap_image_heap_bytes: 0,
        },
        fidelity: None,
        visual: VisualVerificationReport::default(),
        diagnostics: vec![Diagnostic::new(
            code,
            DiagnosticSeverity::Error,
            category,
            "document",
            msg_en,
            msg_tr,
        )],
        has_security_error: category == DiagnosticCategory::Security,
        has_structure_error: category == DiagnosticCategory::Structure,
        has_fidelity_error: category == DiagnosticCategory::Fidelity,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use udfora_document::{Block, Document, Paragraph};
    use udfora_udf::{UdfWriteOptions, write_udf_bytes};

    #[test]
    fn detects_unicode_replacement_character_corruption() {
        let mut doc = Document::default();
        doc.body.push(Block::Paragraph(Paragraph::from_text(
            "Bozuk metin: \u{FFFD}",
        )));
        let out = write_udf_bytes(&doc, &UdfWriteOptions::default()).unwrap();
        let report = validate_udf_bytes(&out.archive_bytes, &SecurityLimits::default());
        assert!(!report.is_structurally_valid());
        assert!(!report.structural.checks.unicode_valid);
        assert!(
            report
                .diagnostics
                .iter()
                .any(|d| d.code == "validate.unicode_replacement_char")
        );
    }

    #[test]
    fn reports_visual_verification_unavailable_honestly() {
        let mut doc = Document::default();
        doc.body
            .push(Block::Paragraph(Paragraph::from_text("Geçerli belge")));
        let out = write_udf_bytes(&doc, &UdfWriteOptions::default()).unwrap();
        let report =
            validate_conversion_output(&doc, &out.archive_bytes, &SecurityLimits::default());
        assert!(report.is_structurally_valid());
        assert!(report.is_fidelity_acceptable());
        assert!(report.is_conversion_acceptable());
        assert!(matches!(
            report.visual.outcome,
            crate::report::VisualVerificationStatus::Unavailable { .. }
        ));
    }

    #[test]
    fn missing_fidelity_report_fails_closed() {
        let mut doc = Document::default();
        doc.body
            .push(Block::Paragraph(Paragraph::from_text("Tek başına")));
        let out = write_udf_bytes(&doc, &UdfWriteOptions::default()).unwrap();
        let report = validate_udf_bytes(&out.archive_bytes, &SecurityLimits::default());
        assert!(report.is_structurally_valid());
        assert!(!report.is_fidelity_acceptable());
        assert!(!report.is_allow_degraded_safe());
        assert!(!report.is_conversion_acceptable());
    }
}
