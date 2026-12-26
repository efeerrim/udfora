//! `udfora formats` and `udfora recommend`.

use std::path::Path;

use serde_json::{Value, json};
use udfora_convert::{
    ConversionRecommendation, ConvertError, FormatCapabilities, ModeSupport, SOURCE_FORMATS,
    detect_local_libreoffice,
    external_renderer::{ExternalRendererKind, local_renderer_status},
    format_capabilities, recommend_conversion,
};
use udfora_core::io_safe::read_file_bounded;
use udfora_core::{ConversionMode, Locale, SecurityLimits, SourceFormat};
use udfora_platform::{association, heic_message};

use crate::errors::explain;
use crate::exit;
use crate::output::{Output, file_label, pick};

pub fn run_formats(out: Output) -> u8 {
    let status = local_renderer_status();
    let libreoffice = status.map(|component| component.containment);
    let has_libreoffice = libreoffice.is_some();
    let formats = SOURCE_FORMATS.iter().copied().map(format_capabilities);

    if out.json {
        let formats: Vec<Value> = formats.map(|f| format_json(f, has_libreoffice)).collect();
        let heic = json!({"extensions": ["heic", "heif"], "reason": heic_message(out.locale)});
        let value = json!({
            "libreoffice": {
                "found": has_libreoffice,
                "installation": status.map(|s| match s.kind {
                    ExternalRendererKind::NativeBinary => "native",
                    ExternalRendererKind::SnapPackage => "snap",
                    ExternalRendererKind::FlatpakApp => "flatpak",
                }),
                "kernel_isolation": libreoffice.map(|mode| mode.is_kernel_enforced()),
                "containment": libreoffice.map(|mode| mode.description(out.locale)),
            },
            "formats": formats,
            "not_supported": (!cfg!(feature = "heic")).then_some(&heic).as_slice(),
            "limitations": cfg!(feature = "heic").then_some(&heic).as_slice(),
        });
        return out.json(&value, exit::OK);
    }

    let locale = out.locale;
    let mut lines = vec![table_row(
        pick(locale, "Biçim", "Format"),
        pick(locale, "Uzantı", "Extension"),
        ConversionMode::Editable.label(locale),
        ConversionMode::VisualPreservation.label(locale),
    )];
    lines.extend(formats.map(|f| {
        table_row(
            f.format.display_name(),
            &dotted_extensions(f.format),
            cell(f.editable, has_libreoffice, locale),
            cell(f.visual, has_libreoffice, locale),
        )
    }));
    lines.push(String::new());
    lines.push(match (&libreoffice, locale) {
        (Some(mode), _) => mode.description(locale).to_string(),
        (None, Locale::Tr) => {
            "LibreOffice bulunamadı. Kurarsanız 'LibreOffice gerekli' yazan satırlar da kullanılabilir."
                .to_string()
        }
        (None, Locale::En) => {
            "LibreOffice was not found. Installing it enables the entries marked 'needs LibreOffice'."
                .to_string()
        }
    });
    let notes = [
        (
            "PDF: düzenlenebilir mod için dosyada metin olmalıdır; taranmış sayfalar yalnızca görsel modda aktarılır.",
            "PDF: editable mode needs text in the file; scanned pages can only be carried over in visual mode.",
        ),
        (
            "Apple Pages: yalnızca gömülü PDF önizlemesi aktarılır.",
            "Apple Pages: only the embedded PDF preview is converted.",
        ),
        (heic_message(Locale::Tr), heic_message(Locale::En)),
    ];
    lines.extend(notes.map(|(tr, en)| pick(locale, tr, en).to_string()));
    out.result(&lines.join("\n"), exit::OK)
}

fn format_json(capabilities: FormatCapabilities, has_libreoffice: bool) -> Value {
    let known = association(capabilities.format);
    let mode = |support: ModeSupport| {
        json!({
            "available": support.is_available(has_libreoffice),
            "supported": support != ModeSupport::Unsupported,
            "requires_libreoffice": support == ModeSupport::NeedsLibreOffice,
        })
    };
    json!({
        "format": capabilities.format,
        "name": capabilities.format.display_name(),
        "extensions": known.map(|a| a.extensions),
        "mime_types": known.map(|a| a.mime_types),
        "editable": mode(capabilities.editable),
        "visual": mode(capabilities.visual),
    })
}

fn dotted_extensions(format: SourceFormat) -> String {
    let extensions = association(format).map_or(&[][..], |a| a.extensions);
    let dotted: Vec<String> = extensions.iter().map(|e| format!(".{e}")).collect();
    dotted.join(" ")
}

fn cell(support: ModeSupport, has_libreoffice: bool, locale: Locale) -> &'static str {
    match support {
        ModeSupport::Native => pick(locale, "var", "yes"),
        ModeSupport::NeedsLibreOffice if has_libreoffice => {
            pick(locale, "var (LibreOffice ile)", "yes (with LibreOffice)")
        }
        ModeSupport::NeedsLibreOffice => pick(locale, "LibreOffice gerekli", "needs LibreOffice"),
        ModeSupport::Unsupported => pick(locale, "yok", "no"),
    }
}

fn table_row(format: &str, extensions: &str, editable: &str, visual: &str) -> String {
    format!("{format:<13}{extensions:<20}{editable:<24}{visual}")
}

/// `true` when a format has no usable mode here only because LibreOffice is not installed.
pub fn libreoffice_would_help(format: SourceFormat) -> bool {
    let capabilities = format_capabilities(format);
    let modes = [capabilities.editable, capabilities.visual];
    let has_libreoffice = detect_local_libreoffice().is_some();
    !modes.iter().any(|m| m.is_available(has_libreoffice))
        && modes.contains(&ModeSupport::NeedsLibreOffice)
}

pub fn run_recommend(input: &Path, out: Output) -> u8 {
    let recommendation = match recommend(input) {
        Ok(recommendation) => recommendation,
        Err(err) => {
            return out.error(
                &explain(&err, out.locale).text(out.locale),
                exit::for_convert_error(&err),
            );
        }
    };
    let code = if recommendation.editable_supported || recommendation.visual_supported {
        exit::OK
    } else if format_capabilities(recommendation.format).editable == ModeSupport::Native {
        exit::VALIDATION
    } else if libreoffice_would_help(recommendation.format) {
        exit::RENDERER
    } else {
        exit::UNSUPPORTED
    };

    if out.json {
        let mut value = json!(recommendation);
        if code != exit::OK {
            // The engine's default enum value is not a usable recommendation.
            value["recommended_mode"] = serde_json::Value::Null;
        }
        value["input"] = json!(input.to_string_lossy());
        value["exit_code"] = json!(code);
        return out.json(&value, code);
    }
    let mut lines = vec![format!(
        "{} ({})",
        file_label(input),
        recommendation.format.display_name()
    )];
    if code == exit::OK {
        lines.push(format!(
            "{}: {}",
            pick(out.locale, "Önerilen mod", "Recommended mode"),
            recommendation.recommended_mode.label(out.locale)
        ));
        lines.push(format!(
            "  {}",
            recommendation.recommended_mode.description(out.locale)
        ));
    } else {
        lines.push(
            pick(
                out.locale,
                "Bu belge bu bilgisayarda dönüştürülemiyor.",
                "This document cannot be converted on this computer.",
            )
            .to_string(),
        );
    }
    lines.extend(recommendation_lines(&recommendation, out.locale));
    out.result(&lines.join("\n"), code)
}

fn recommend(input: &Path) -> Result<ConversionRecommendation, ConvertError> {
    let limits = SecurityLimits::default();
    let bytes = read_file_bounded(input, limits.max_compressed_bytes)?;
    let extension = input.extension().and_then(|e| e.to_str());
    recommend_conversion(&bytes, extension, &limits)
}

pub fn recommendation_lines(
    recommendation: &ConversionRecommendation,
    locale: Locale,
) -> Vec<String> {
    let labelled = |label: &str, texts: &[String]| -> Vec<String> {
        texts
            .iter()
            .map(|text| format!("  {label}: {}", crate::output::printable(text)))
            .collect()
    };
    let mut lines = labelled(pick(locale, "Neden", "Why"), recommendation.reasons(locale));
    lines.extend(labelled(
        pick(locale, "Dikkat", "Note"),
        recommendation.warnings(locale),
    ));
    lines
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use udfora_platform::source_formats;

    use super::*;

    #[test]
    fn menus_folder_search_and_engine_know_the_same_formats() {
        let names = |formats: Vec<SourceFormat>| -> BTreeSet<&str> {
            formats.iter().map(|f| f.display_name()).collect()
        };
        assert_eq!(
            names(source_formats().collect()),
            names(SOURCE_FORMATS.to_vec())
        );
        for format in SOURCE_FORMATS {
            assert!(!dotted_extensions(*format).is_empty(), "{format:?}");
        }
    }
}
