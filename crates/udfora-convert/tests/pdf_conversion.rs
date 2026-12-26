mod common;

use udfora_convert::{ConversionOptions, ConvertError, convert_bytes};
use udfora_core::{ConversionMode, SecurityLimits, SourceFormat};
use udfora_document::PageOrientation;
use udfora_udf::read_udf_bytes;
use udfora_validate::VisualVerificationStatus;

#[test]
fn pdf_editable_mode_extracts_text_and_reports_layout_limitations() {
    let pdf = common::build_synthetic_pdf(
        &[
            &[
                "T.C. SYNTHETIC COURT PETITION",
                "Case No: 2026/101",
                "Line 3 on page 1",
            ],
            &["Page 2 Continuation", "Final request summary"],
        ],
        false,
    );

    let opts = ConversionOptions {
        mode: ConversionMode::Editable,
        ..Default::default()
    };
    let res = convert_bytes(&pdf, &opts).unwrap();
    assert_eq!(res.source_format, SourceFormat::Pdf);
    assert!(res.validation.is_structurally_valid());
    assert!(res.validation.is_fidelity_acceptable());
    assert!(
        res.diagnostics
            .iter()
            .any(|d| d.code == "pdf.editable_best_effort_text")
    );
    assert!(matches!(
        res.validation.visual.outcome,
        VisualVerificationStatus::Unavailable { .. }
    ));

    let parsed = read_udf_bytes(&res.udf_bytes, &SecurityLimits::default()).unwrap();
    let text = parsed.document.plain_text();
    assert!(text.contains("SYNTHETIC COURT PETITION"));
    assert!(text.contains("Page 2 Continuation"));
    assert_eq!(parsed.inspection.stats.page_breaks, 1);
}

#[test]
fn scanned_image_only_pdf_refuses_editable_mode_and_succeeds_in_explicit_visual_mode() {
    // 2-page PDF with vector graphics and ZERO text layer (simulating scanned medical/legal exhibit)
    let scanned_pdf = common::build_synthetic_pdf(&[&[], &[]], false);

    // Editable mode MUST fail explicitly — never silently switch to visual image embedding!
    let editable_err = convert_bytes(
        &scanned_pdf,
        &ConversionOptions {
            mode: ConversionMode::Editable,
            ..Default::default()
        },
    )
    .unwrap_err();
    assert!(matches!(
        editable_err,
        ConvertError::EditableModeRequiresTextLayer
    ));

    // Explicit Visual Preservation mode rasterizes both pages to lossless PNG via hayro.
    let visual_res = convert_bytes(
        &scanned_pdf,
        &ConversionOptions {
            mode: ConversionMode::VisualPreservation,
            visual_dpi: 120,
            ..Default::default()
        },
    )
    .unwrap();
    assert!(visual_res.validation.is_structurally_valid());
    assert!(visual_res.validation.is_fidelity_acceptable());
    assert_eq!(visual_res.source_stats.images, 2);
    assert_eq!(visual_res.source_stats.page_breaks, 1);

    // Mandatory honest disclosures in Visual Preservation mode:
    assert!(
        visual_res
            .diagnostics
            .iter()
            .any(|d| d.code == "visual_mode.editability_lost")
    );
    assert!(
        visual_res
            .diagnostics
            .iter()
            .any(|d| d.code == "visual_mode.uyap_unverified")
    );

    let parsed = read_udf_bytes(&visual_res.udf_bytes, &SecurityLimits::default()).unwrap();
    assert_eq!(parsed.document.resources.len(), 1); // Identical pages deduplicated by SHA-256!
    assert_eq!(parsed.document.resources[0].media_type, "image/png");
    assert!(parsed.document.resources[0].pixel_width > 500);
}

#[test]
fn pdf_visual_mode_preserves_landscape_orientation_without_clipping() {
    let landscape_pdf = common::build_synthetic_pdf(&[&["Landscape Table Exhibit"]], true);
    let res = convert_bytes(
        &landscape_pdf,
        &ConversionOptions {
            mode: ConversionMode::VisualPreservation,
            visual_dpi: 100,
            ..Default::default()
        },
    )
    .unwrap();
    assert!(res.validation.is_structurally_valid());
    let parsed = read_udf_bytes(&res.udf_bytes, &SecurityLimits::default()).unwrap();
    assert_eq!(
        parsed.document.page_layout.orientation,
        PageOrientation::Landscape
    );
    assert!(
        !res.validation
            .fidelity
            .as_ref()
            .unwrap()
            .potential_overflow_detected
    );
}
