//! `udfora validate` and `udfora inspect`.

use std::path::Path;

use serde_json::json;
use udfora_core::{DiagnosticSeverity, Locale, SecurityLimits};
use udfora_udf::inspect_udf_file;
use udfora_validate::{VisualVerificationStatus, validate_udf_file};

use crate::errors::explain_udf;
use crate::exit;
use crate::output::{Output, diagnostic_lines, pick, printable};

pub fn run_validate(input: &Path, out: Output) -> u8 {
    let locale = out.locale;
    let report = validate_udf_file(input, &SecurityLimits::default());
    let code = if report.structural.valid {
        exit::OK
    } else {
        exit::VALIDATION
    };
    if out.json {
        return out.json(&json!(report), code);
    }

    let mut lines = vec![match (report.structural.valid, locale) {
        (true, Locale::Tr) => "Yapı denetimi: GEÇERLİ".to_string(),
        (false, Locale::Tr) => "Yapı denetimi: GEÇERSİZ".to_string(),
        (true, Locale::En) => "Structure check: VALID".to_string(),
        (false, Locale::En) => "Structure check: INVALID".to_string(),
    }];
    let checks = &report.structural.checks;
    let named = [
        ("Arşiv", "Archive", checks.archive_valid),
        ("XML", "XML", checks.xml_well_formed),
        ("Şema", "Schema", checks.udf_schema_valid),
        ("Metin konumları", "Text offsets", checks.offsets_valid),
        ("Unicode", "Unicode", checks.unicode_valid),
        ("Tablolar", "Tables", checks.tables_valid),
        ("Görseller", "Images", checks.images_valid),
        ("Sayfa sınırları", "Page limits", checks.page_bounds_valid),
    ];
    for (tr, en, passed) in named {
        let state = if passed {
            pick(locale, "tamam", "ok")
        } else {
            pick(locale, "HATALI", "FAILED")
        };
        lines.push(format!("  {}: {state}", pick(locale, tr, en)));
    }
    if report.structural.signed {
        lines.push(
            pick(
                locale,
                "  Elektronik imza: var (sign.sgn); imzanın geçerliliği denetlenmedi",
                "  Electronic signature: present (sign.sgn); its validity was not checked",
            )
            .to_string(),
        );
    }
    lines.push(visual_line(&report.visual.outcome, locale));
    lines.extend(diagnostic_lines(
        &report.diagnostics,
        DiagnosticSeverity::Info,
        locale,
    ));
    out.result(&lines.join("\n"), code)
}

pub fn run_inspect(input: &Path, show_xml: bool, out: Output) -> u8 {
    let locale = out.locale;
    let mut inspection = match inspect_udf_file(input, &SecurityLimits::default(), show_xml) {
        Ok(inspection) => inspection,
        Err(err) => {
            return out.error(
                &explain_udf(&err, locale).text(locale),
                exit::for_udf_error(&err),
            );
        }
    };
    if !show_xml {
        for value in inspection.document_properties.values_mut() {
            *value = "<redacted; pass --show-xml to view>".to_string();
        }
    }
    if out.json {
        return out.json(&json!(inspection), exit::OK);
    }

    let missing = pick(locale, "yok", "missing");
    let layout = &inspection.page_layout;
    let margins = &layout.margins;
    let stats = &inspection.stats;
    let signature = match (inspection.signature.present, locale) {
        (true, Locale::Tr) => format!("var ({} bayt)", inspection.signature.size_bytes),
        (true, Locale::En) => format!("present ({} bytes)", inspection.signature.size_bytes),
        (false, _) => pick(locale, "yok", "none").to_string(),
    };
    let row = |tr: &str, en: &str, value: String| format!("  {}: {value}", pick(locale, tr, en));
    let mut lines = vec![
        pick(locale, "UDF özeti", "UDF summary").to_string(),
        row(
            "Biçim sürümü",
            "Format version",
            printable(inspection.format_id.as_deref().unwrap_or(missing)),
        ),
        row(
            "XML kodlaması",
            "XML encoding",
            printable(&inspection.xml_encoding),
        ),
        row("Elektronik imza", "Electronic signature", signature),
        row(
            "Sayfa",
            "Page",
            format!("{:.1} x {:.1} pt", layout.width_pt, layout.height_pt),
        ),
        row(
            "Kenar boşlukları (sol, sağ, üst, alt)",
            "Margins (left, right, top, bottom)",
            format!(
                "{:.1}, {:.1}, {:.1}, {:.1} pt",
                margins.left_pt, margins.right_pt, margins.top_pt, margins.bottom_pt
            ),
        ),
        row(
            "Metin",
            "Text",
            match locale {
                Locale::Tr => format!(
                    "{} karakter ({} UTF-16 birimi)",
                    inspection.text_pool_chars, inspection.text_pool_utf16_units
                ),
                Locale::En => format!(
                    "{} characters ({} UTF-16 units)",
                    inspection.text_pool_chars, inspection.text_pool_utf16_units
                ),
            },
        ),
        row(
            "İçerik",
            "Contents",
            match locale {
                Locale::Tr => format!(
                    "{} paragraf, {} tablo ({} birleştirilmiş hücre), {} görsel, {} üst/alt bilgi, {} sayfa sonu",
                    stats.paragraphs,
                    stats.tables,
                    stats.merged_cells,
                    stats.images,
                    stats.headers + stats.footers,
                    stats.page_breaks
                ),
                Locale::En => format!(
                    "{} paragraphs, {} tables ({} merged cells), {} images, {} headers/footers, {} page breaks",
                    stats.paragraphs,
                    stats.tables,
                    stats.merged_cells,
                    stats.images,
                    stats.headers + stats.footers,
                    stats.page_breaks
                ),
            },
        ),
        pick(locale, "  Arşivdeki dosyalar:", "  Files in the archive:").to_string(),
    ];
    for entry in &inspection.entries {
        lines.push(format!(
            "    {} ({} -> {} {})",
            printable(&entry.name),
            entry.compressed_bytes,
            entry.uncompressed_bytes,
            pick(locale, "bayt", "bytes")
        ));
    }
    lines.extend(diagnostic_lines(
        &inspection.diagnostics,
        DiagnosticSeverity::Info,
        locale,
    ));
    if let Some(xml) = &inspection.content_xml {
        lines.push(format!("\n--- content.xml ---\n{xml}"));
    }
    out.result(&lines.join("\n"), exit::OK)
}

pub fn visual_line(status: &VisualVerificationStatus, locale: Locale) -> String {
    match (status, locale) {
        (VisualVerificationStatus::Unavailable { reason_tr, .. }, Locale::Tr) => {
            format!("  Görünüm denetimi: yapılmadı ({reason_tr})")
        }
        (VisualVerificationStatus::Unavailable { reason_en, .. }, Locale::En) => {
            format!("  Appearance check: not done ({reason_en})")
        }
        (
            VisualVerificationStatus::Compared {
                pages_compared,
                mean_diff_ratio,
                passed,
                ..
            },
            _,
        ) => {
            let percent = format!("{:.2}", mean_diff_ratio * 100.0);
            match (locale, passed) {
                (Locale::Tr, true) => format!(
                    "  Görünüm denetimi: geçti ({pages_compared} sayfa, ortalama fark %{})",
                    percent.replace('.', ",")
                ),
                (Locale::Tr, false) => format!(
                    "  Görünüm denetimi: FARKLI ({pages_compared} sayfa, ortalama fark %{})",
                    percent.replace('.', ",")
                ),
                (Locale::En, true) => format!(
                    "  Appearance check: passed ({pages_compared} pages, mean difference {percent}%)"
                ),
                (Locale::En, false) => format!(
                    "  Appearance check: DIFFERENT ({pages_compared} pages, mean difference {percent}%)"
                ),
            }
        }
    }
}
