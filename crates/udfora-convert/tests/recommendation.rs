//! The recommender must never contradict what the conversion itself would do.

mod common;

use std::sync::Arc;
use std::sync::atomic::AtomicBool;

use lopdf::{Object, Stream, dictionary};
use udfora_convert::{
    ConversionOptions, ConvertError, ModeSupport, RecommendationConfidence, SOURCE_FORMATS,
    convert_file, convert_file_auto, detect_local_libreoffice, format_capabilities,
    recommend_conversion,
};
use udfora_core::{ConversionMode, SecurityLimits, SourceFormat};

const PARAGRAPH: &str =
    "<w:p><w:r><w:t>Sayın Mahkemeye, dilekçemizin gereğini arz ederiz.</w:t></w:r></w:p>";

fn recommend(bytes: &[u8]) -> udfora_convert::ConversionRecommendation {
    let rec = recommend_conversion(bytes, None, &SecurityLimits::default()).unwrap();
    assert_eq!(rec.reasons_en.len(), rec.reasons_tr.len());
    assert_eq!(rec.warnings_en.len(), rec.warnings_tr.len());
    assert!(!rec.reasons_en.is_empty() || !rec.warnings_en.is_empty());
    rec
}

/// Text pages followed by one page that is only a scanned image.
fn pdf_with_scan_on_last_page(text_pages: usize) -> Vec<u8> {
    let line: &[&str] = &["Dosya 2026/101", "Dijital metin"];
    let mut pages = vec![line; text_pages];
    pages.push(&[]);
    let mut pdf = lopdf::Document::load_mem(&common::build_synthetic_pdf(&pages, false)).unwrap();

    let image = pdf.add_object(Stream::new(
        dictionary! {
            "Type" => "XObject", "Subtype" => "Image", "Width" => 64, "Height" => 64,
            "ColorSpace" => "DeviceGray", "BitsPerComponent" => 8,
        },
        vec![0x55; 64 * 64],
    ));
    let content = pdf.add_object(Stream::new(
        dictionary! {},
        b"q 595 0 0 842 0 0 cm /Im0 Do Q".to_vec(),
    ));
    let last = *pdf.get_pages().values().last().unwrap();
    let page = pdf.get_object_mut(last).unwrap().as_dict_mut().unwrap();
    page.set("Contents", Object::Reference(content));
    page.set(
        "Resources",
        dictionary! { "XObject" => dictionary! { "Im0" => Object::Reference(image) } },
    );
    let mut out = Vec::new();
    pdf.save_to(&mut out).unwrap();
    out
}

#[test]
fn plain_word_document_stays_editable() {
    let rec = recommend(&common::build_docx(PARAGRAPH, &[]));
    assert_eq!(rec.format, SourceFormat::Docx);
    assert_eq!(rec.recommended_mode, ConversionMode::Editable);
    assert_eq!(rec.confidence, RecommendationConfidence::High);
}

#[test]
fn a_scan_after_page_twenty_is_not_overlooked() {
    let rec = recommend(&pdf_with_scan_on_last_page(25));
    assert_eq!(rec.recommended_mode, ConversionMode::VisualPreservation);
    assert!(rec.visual_supported);
}

#[test]
fn fully_scanned_pdf_offers_only_visual_preservation() {
    let rec = recommend(&pdf_with_scan_on_last_page(0));
    assert_eq!(rec.recommended_mode, ConversionMode::VisualPreservation);
    assert!(!rec.editable_supported);
}

#[test]
fn a_document_that_would_lose_an_image_is_never_called_safe_to_edit() {
    let body = r#"<w:p><w:r><w:drawing><wp:inline><wp:extent cx="952500" cy="952500"/><a:graphic><a:graphicData><pic:pic><pic:blipFill><a:blip r:embed="rIdGone"/></pic:blipFill></pic:pic></a:graphicData></a:graphic></wp:inline></w:drawing></w:r></w:p>"#;
    let rec = recommend(&common::build_docx(&format!("{PARAGRAPH}{body}"), &[]));
    if rec.visual_supported {
        assert_eq!(rec.recommended_mode, ConversionMode::VisualPreservation);
    } else {
        assert_eq!(rec.confidence, RecommendationConfidence::Low);
        assert!(!rec.warnings_en.is_empty());
    }
}

#[test]
fn auto_mode_reports_the_mode_it_used_and_leaves_the_source_untouched() {
    let dir = tempfile::tempdir().unwrap();
    let docx = common::build_docx(PARAGRAPH, &[]);
    let input = dir.path().join("dilekçe.docx");
    std::fs::write(&input, &docx).unwrap();

    let outcome = convert_file_auto(&input, None, &ConversionOptions::default()).unwrap();
    assert_eq!(outcome.result.mode, outcome.recommendation.recommended_mode);
    let written = std::fs::read(outcome.result.output_path.as_ref().unwrap()).unwrap();
    assert_eq!(written, outcome.result.udf_bytes);
    assert_eq!(std::fs::read(&input).unwrap(), docx);
}

#[test]
fn a_cancelled_conversion_writes_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let input = dir.path().join("a.docx");
    std::fs::write(&input, common::build_docx(PARAGRAPH, &[])).unwrap();
    let options = ConversionOptions {
        cancel: Some(Arc::new(AtomicBool::new(true))),
        ..Default::default()
    };
    for result in [
        convert_file(&input, None, &options).map(|_| ()),
        convert_file_auto(&input, None, &options).map(|_| ()),
    ] {
        assert!(matches!(result, Err(ConvertError::Cancelled)));
    }
    assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 1);
}

#[test]
fn allow_degraded_cannot_waive_a_structurally_invalid_result() {
    let dir = tempfile::tempdir().unwrap();
    let input = dir.path().join("bozuk.docx");
    let body = "<w:p><w:r><w:t>Karar \u{FFFD} metni</w:t></w:r></w:p>";
    std::fs::write(&input, common::build_docx(body, &[])).unwrap();
    let options = ConversionOptions {
        allow_degraded: true,
        ..Default::default()
    };
    let err = convert_file(&input, None, &options).unwrap_err();
    assert!(matches!(err, ConvertError::ValidationFailed(_)), "{err}");
    assert!(err.to_string().contains("cannot be overridden"));
    assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 1);
}

#[test]
fn every_listed_format_has_a_mode_and_libreoffice_gates_the_rest() {
    for &format in SOURCE_FORMATS {
        let caps = format_capabilities(format);
        assert_ne!(
            (caps.editable, caps.visual),
            (ModeSupport::Unsupported, ModeSupport::Unsupported),
            "{format:?} is listed but cannot be converted"
        );
    }
    assert!(!SOURCE_FORMATS.contains(&SourceFormat::Udf));
    assert!(!ModeSupport::NeedsLibreOffice.is_available(false));

    let rec = recommend(&common::build_docx(PARAGRAPH, &[]));
    assert_eq!(rec.visual_supported, detect_local_libreoffice().is_some());
}
