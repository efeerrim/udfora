use crate::common;
use udfora_convert::{ConversionOptions, convert_bytes};
use udfora_core::{ConversionMode, DiagnosticCollector, SecurityLimits};
use udfora_document::Block;
use udfora_udf::read_udf_bytes;
use udfora_validate::compare_document_fidelity;

#[test]
fn unchanged_image_bytes_do_not_excuse_losing_footer_spacing() {
    let source = common::build_synthetic_pdf(&[&["Result 13.25 mg/L"]], false);
    let visual = ConversionOptions {
        mode: ConversionMode::VisualPreservation,
        ..Default::default()
    };
    let result = convert_bytes(&source, &visual).unwrap();
    result.ensure_writable(false).unwrap();
    assert_eq!(result.rendered_dpi, Some(visual.visual_dpi));
    let mut doc = result.intermediate_document;
    let mut footer = doc.body[0].clone();
    let Block::Paragraph(p) = &mut footer else {
        panic!("no page image")
    };
    p.style.space_before_pt = Some(322.0);
    doc.body.push(footer);
    let mut shifted = doc.clone();
    let Block::Paragraph(p) = &mut shifted.body[1] else {
        panic!("no footer")
    };
    p.style.space_before_pt = None;
    let mut findings = DiagnosticCollector::default();
    let report = compare_document_fidelity(&doc, &shifted, &mut findings);
    assert!(!report.acceptable);
    assert_eq!(report.source_images, report.output_images);
    assert!(
        findings
            .items()
            .iter()
            .any(|d| d.code == "fidelity.visual_page_layout")
    );
}

#[test]
fn exact_pdf_resolution_skips_the_adaptive_palette() {
    let pdf = common::build_synthetic_pdf(&[&["Decimal 8.13"], &["Decimal 8.18"]], false);
    for dpi in [72, 96, 120, 150, 200, 300] {
        let options = ConversionOptions {
            mode: ConversionMode::VisualPreservation,
            visual_dpi: dpi,
            adaptive_visual_dpi: false,
            ..Default::default()
        };
        let result = convert_bytes(&pdf, &options).unwrap();
        result.ensure_writable(false).unwrap();
        assert_eq!(result.rendered_dpi, Some(dpi));
        let out = read_udf_bytes(&result.udf_bytes, &SecurityLimits::default())
            .unwrap()
            .document;
        assert_eq!(out.resources.len(), 2);
        for image in &out.resources {
            assert_eq!(image.bytes[25], 2, "exact request unexpectedly indexed");
            let expected = 595.0 * f64::from(dpi) / 72.0;
            assert!((f64::from(image.pixel_width) - expected).abs() <= 2.0);
        }
    }
}
