//! Defects reproduced during the independent Phase 03 conversion audit.

use super::{codes, convert, p, read_content_xml, severity, t, text, word_part};
use udfora_core::DiagnosticSeverity;

fn notes(kind: &str, ids: &[u32], refs: &[u32]) -> udfora_convert::ConversionResult {
    let markers = refs
        .iter()
        .map(|id| format!(r#"<w:r><w:{kind}Reference w:id="{id}"/></w:r>"#))
        .collect::<String>();
    let entries = ids
        .iter()
        .map(|id| {
            format!(
                r#"<w:{kind} w:id="{id}"><w:p>{}</w:p></w:{kind}>"#,
                t(&format!("Not-{id}"))
            )
        })
        .collect::<String>();
    let part = word_part(&format!("{kind}s"), &entries);
    convert(
        &p(&(t("Karar") + &markers)),
        &[(&format!("word/{kind}s.xml"), part.as_bytes())],
    )
}

#[test]
fn audit_unreferenced_footnotes_and_endnotes_never_enter_the_output() {
    for kind in ["footnote", "endnote"] {
        let unused = notes(kind, &[1, 2], &[]);
        assert_eq!(text(&unused).trim(), "Karar");
        assert!(!read_content_xml(&unused.udf_bytes).contains("Not-"));
        assert!(unused.is_acceptable());
        assert!(!codes(&unused).iter().any(|c| c.contains("notes_appended")));
    }
}

#[test]
fn audit_only_referenced_notes_are_included_once_in_reference_order() {
    for kind in ["footnote", "endnote"] {
        let selected = notes(kind, &[1, 2, 3], &[3, 1, 3]);
        assert!(selected.is_acceptable());
        let visible = text(&selected);
        assert!(visible.find("Not-3").unwrap() < visible.find("Not-1").unwrap());
        assert_eq!(visible.matches("Not-3").count(), 1);
        assert!(!read_content_xml(&selected.udf_bytes).contains("Not-2"));
    }
}

#[test]
fn audit_missing_or_ambiguous_note_id_blocks_conversion_without_substitution() {
    for kind in ["footnote", "endnote"] {
        for ids in [&[2][..], &[1, 1, 2]] {
            let damaged = notes(kind, ids, &[1]);
            assert_eq!(
                severity(&damaged, "docx.note_text_missing"),
                Some(DiagnosticSeverity::Error)
            );
            assert!(damaged.ensure_writable(false).is_err());
            assert!(!read_content_xml(&damaged.udf_bytes).contains("Not-"));
        }
    }
}

#[test]
fn audit_unstyled_literal_math_keeps_its_own_line_height() {
    use udfora_core::{
        DiagnosticCollector, SafeZipArchive, SecurityLimits, SourceFormat, ZipEntryPolicy,
    };

    // Both Writer controls (with and without a linked table style) moved the
    // first row of the next page into the preceding page at the body size.
    let body = r#"<w:p xmlns:m="http://schemas.openxmlformats.org/officeDocument/2006/math">
        <w:r><w:rPr><w:sz w:val="22"/></w:rPr><w:t>Formül</w:t></w:r>
        <m:oMath><m:r><m:t>T = P × (1 + r/n)</m:t></m:r></m:oMath>
        </w:p><w:p><w:r><w:t>Tablo</w:t></w:r></w:p>"#;
    let source = super::build_docx(body, &[]);
    let limits = SecurityLimits::default();
    let copy = udfora_convert::prepare::prepare_for_local_renderer(
        &source,
        SourceFormat::Docx,
        &limits,
        &mut DiagnosticCollector::default(),
    )
    .unwrap();
    let archive =
        SafeZipArchive::from_bytes(&copy, &limits, ZipEntryPolicy::AllowSubdirectories).unwrap();
    let xml = std::str::from_utf8(archive.get_bytes("word/document.xml").unwrap()).unwrap();
    let formula = xml
        .split_once("Formül")
        .unwrap()
        .1
        .split_once("Tablo")
        .unwrap()
        .0;
    assert!(formula.contains(r#"<w:sz w:val="25"/>"#));
    assert!(formula.contains("T = P × (1 + r/n)"));
    assert_eq!(xml.matches("<w:sz ").count(), 2);
    assert!(xml.contains(r#"<w:sz w:val="22"/>"#));
    assert!(!xml.contains("<m:oMath"));
}

#[test]
fn audit_unverifiable_structured_equation_stops_before_office() {
    let body = r#"<w:p xmlns:m="http://schemas.openxmlformats.org/officeDocument/2006/math">
        <m:oMath><m:f><m:num><m:r><m:t>11</m:t></m:r></m:num>
        <m:den><m:r><m:t>7</m:t></m:r></m:den></m:f></m:oMath></w:p>"#;
    let result = udfora_convert::prepare::prepare_for_local_renderer(
        &super::build_docx(body, &[]),
        udfora_core::SourceFormat::Docx,
        &udfora_core::SecurityLimits::default(),
        &mut udfora_core::DiagnosticCollector::default(),
    );
    assert!(matches!(
        result,
        Err(udfora_convert::ConvertError::UnsupportedModeForFormat { .. })
    ));
}

#[test]
fn audit_a_single_layout_loss_is_enough_to_change_the_recommendation() {
    use udfora_core::{ConversionMode, SecurityLimits};
    let text = p(&t("İşlem"));
    let columns = format!(r#"{text}<w:sectPr><w:cols w:num="2"/></w:sectPr>"#);
    let rows = format!("<w:tr>{}</w:tr>", super::cell("", "Satır")).repeat(55);
    let table = format!(r#"<w:tbl><w:tblGrid><w:gridCol w:w="4000"/></w:tblGrid>{rows}</w:tbl>"#);
    for (body, code) in [
        (columns, "docx.columns_flattened"),
        (table, "analyze.multipage_table"),
    ] {
        let explicit = convert(&body, &[]);
        assert_eq!(explicit.mode, ConversionMode::Editable);
        assert!(codes(&explicit).contains(&code));
        let rec = udfora_convert::recommend_conversion(
            &super::build_docx(&body, &[]),
            None,
            &SecurityLimits::default(),
        )
        .unwrap();
        if rec.visual_supported {
            assert_eq!(
                rec.recommended_mode,
                ConversionMode::VisualPreservation,
                "{code}"
            );
            assert!(rec.reasons_tr[0].contains("Düzenlenebilir mod denemesinde"));
            assert!(rec.reasons_en[0].contains("editable trial"));
        } else {
            assert_eq!(
                rec.confidence,
                udfora_convert::RecommendationConfidence::Low
            );
            assert!(!rec.warnings_tr.is_empty());
        }
    }
}

#[test]
fn audit_tight_cells_keep_explicit_zero_padding_small_type_and_header_role() {
    let body = r#"<w:tbl><w:tblPr><w:tblCellMar>
        <w:top w:w="0" w:type="dxa"/><w:left w:w="0" w:type="dxa"/>
        <w:bottom w:w="0" w:type="dxa"/><w:right w:w="0" w:type="dxa"/>
        </w:tblCellMar></w:tblPr><w:tblGrid><w:gridCol w:w="4200"/></w:tblGrid>
        <w:tr><w:trPr><w:tblHeader/></w:trPr><w:tc><w:p><w:r><w:rPr><w:sz w:val="16"/></w:rPr>
        <w:t>Kontrol 001</w:t></w:r></w:p></w:tc></w:tr>
        <w:tr><w:tc><w:p><w:r><w:t>Veri</w:t></w:r></w:p></w:tc></w:tr></w:tbl>"#;
    let result = convert(body, &[]);
    result.ensure_writable(false).unwrap();
    let xml = read_content_xml(&result.udf_bytes);
    let first = xml
        .split_once("<cell ")
        .unwrap()
        .1
        .split_once("</cell>")
        .unwrap()
        .0;
    for attr in ["LeftIndent", "RightIndent", "SpaceAbove", "SpaceBelow"] {
        assert!(
            !first.contains(attr),
            "{attr} increased the size of a tight cell"
        );
    }
    assert_eq!(first.matches(r#"size="8""#).count(), 2, "{first}");
    let doc = super::read(&result);
    let table = super::tables(&doc.body)[0];
    assert!(table.rows[0].is_header);
    assert!(!table.rows[1].is_header);
}

fn checklist(commands: &str) -> Vec<u8> {
    let source = super::build_synthetic_pdf(&[&["Decision"]], false);
    let mut pdf = lopdf::Document::load_mem(&source).unwrap();
    let page = pdf.get_pages()[&1];
    let content = format!("BT /F1 14 Tf 84 680 Td (Decision) Tj ET\n{commands}\n");
    let stream = pdf.add_object(lopdf::Stream::new(
        lopdf::Dictionary::new(),
        content.into_bytes(),
    ));
    pdf.get_object_mut(page)
        .unwrap()
        .as_dict_mut()
        .unwrap()
        .set("Contents", lopdf::Object::Reference(stream));
    let mut bytes = Vec::new();
    pdf.save_to(&mut bytes).unwrap();
    bytes
}

#[test]
fn audit_painted_decision_marks_never_collapse_into_the_same_editable_document() {
    use udfora_convert::{ConversionOptions, convert_bytes, recommend_conversion};
    use udfora_core::{ConversionMode, SecurityLimits};
    let mut images = Vec::new();
    for ink in [
        "0 0.6 0 RG 4 w 200 625 m 212 613 l 232 645 l S",
        "1 0 0 RG 4 w 200 613 m 232 645 l 232 613 m 200 645 l S",
        "0 g 210 613 9 9 re f",
        "210 610 m 225 601 201 635 231 640 c S",
    ] {
        let pdf = checklist(ink);
        let explicit = convert_bytes(&pdf, &ConversionOptions::default()).unwrap();
        assert_eq!(explicit.mode, ConversionMode::Editable);
        assert!(explicit.ensure_writable(false).is_err(), "{ink}");
        assert!(codes(&explicit).contains(&"pdf.vector_graphics_omitted"));
        let rec = recommend_conversion(&pdf, None, &SecurityLimits::default()).unwrap();
        assert_eq!(rec.recommended_mode, ConversionMode::VisualPreservation);
        assert!(rec.reasons_tr[0].contains("Düzenlenebilir mod denemesinde"));
        assert!(rec.reasons_en[0].contains("editable trial"));
        let result = convert_bytes(
            &pdf,
            &ConversionOptions {
                mode: rec.recommended_mode,
                visual_dpi: 72,
                ..Default::default()
            },
        )
        .unwrap();
        result.ensure_writable(false).unwrap();
        images.push(super::read(&result).resources[0].bytes.clone());
    }
    assert_ne!(images[0], images[1]);
}

#[test]
fn audit_invisible_text_is_never_disclosed_as_visible_editable_text() {
    use udfora_convert::{ConversionOptions, convert_bytes, recommend_conversion};
    use udfora_core::{ConversionMode, SecurityLimits};
    for command in [
        "BT /F1 14 Tf 84 560 Td 3 Tr (HIDDEN) Tj ET",
        "BT /F1 14 Tf 84 560 Td 7 Tr (HIDDEN) Tj ET",
        "1 g BT /F1 14 Tf 84 560 Td (HIDDEN) Tj ET",
        "1 1 1 rg BT /F1 14 Tf 84 560 Td (HIDDEN) Tj ET",
        "0 0 0 0 k BT /F1 14 Tf 84 560 Td (HIDDEN) Tj ET",
        "/DeviceRGB cs 1 1 1 scn BT /F1 14 Tf 84 560 Td (HIDDEN) Tj ET",
        "/DeviceRGB cs 1 1 1 sc BT /F1 14 Tf 84 560 Td (HIDDEN) Tj ET",
        "/DeviceCMYK cs 0 0 0 0 scn BT /F1 14 Tf 84 560 Td (HIDDEN) Tj ET",
        "/DeviceGray CS 1 SCN BT /F1 14 Tf 1 Tr 84 560 Td (HIDDEN) Tj ET",
        "BT /F1 14 Tf 684 560 Td (HIDDEN) Tj ET",
        "BT /F1 14 Tf 140 -70 Td (HIDDEN) Tj ET",
        "BT /F1 0 Tf 84 560 Td (HIDDEN) Tj ET",
        "q 0 0 100 80 re W n BT /F1 14 Tf 84 560 Td (HIDDEN) Tj ET Q",
    ] {
        let pdf = checklist(command);
        let explicit = convert_bytes(&pdf, &ConversionOptions::default()).unwrap();
        assert_eq!(explicit.mode, ConversionMode::Editable);
        assert!(explicit.ensure_writable(false).is_err(), "{command}");
        assert!(
            !read_content_xml(&explicit.udf_bytes).contains("HIDDEN"),
            "{command}"
        );
        assert!(
            !explicit
                .intermediate_document
                .full_plain_text()
                .contains("HIDDEN")
        );
        let rec = recommend_conversion(&pdf, None, &SecurityLimits::default()).unwrap();
        assert_eq!(rec.recommended_mode, ConversionMode::VisualPreservation);
    }
}

#[test]
fn audit_visible_pdf_text_stays_editable_after_state_restore_and_unpainted_paths() {
    let bytes = checklist(
        "q 1 g 30 30 100 80 re W n Q 210 613 m 228 629 l n BT /F1 14 Tf 84 560 Td (VISIBLE) Tj ET",
    );
    let rec =
        udfora_convert::recommend_conversion(&bytes, None, &udfora_core::SecurityLimits::default())
            .unwrap();
    assert_eq!(rec.recommended_mode, udfora_core::ConversionMode::Editable);
    let result =
        udfora_convert::convert_bytes(&bytes, &udfora_convert::ConversionOptions::default())
            .unwrap();
    result.ensure_writable(false).unwrap();
    assert!(text(&result).contains("VISIBLE"));
}

#[test]
fn audit_auto_rejects_unverifiable_pages_preview_and_does_not_write_it() {
    let source = super::build_zip(&[
        ("Index/Document.iwa", &b"synthetic"[..]),
        ("QuickLook/Preview.pdf", &checklist("")),
    ]);
    let dir = tempfile::tempdir().unwrap();
    let input = dir.path().join("input.pages");
    std::fs::write(&input, &source).unwrap();
    let error = udfora_convert::convert_file_auto(
        &input,
        None,
        &udfora_convert::ConversionOptions::default(),
    )
    .unwrap_err();
    assert!(matches!(
        error,
        udfora_convert::ConvertError::ValidationFailed(_)
    ));
    assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 1);
    assert_eq!(std::fs::read(input).unwrap(), source);
}

fn annotated(subtype: &str, appearance: bool, stale: bool, xfa: bool) -> Vec<u8> {
    use lopdf::{Object, Stream, dictionary};
    let mut pdf = lopdf::Document::load_mem(&checklist("")).unwrap();
    let page = pdf.get_pages()[&1];
    let mut annotation = dictionary! {
        "Type"=>"Annot", "Subtype"=>subtype, "F"=>4,
        "Rect"=>vec![200.into(),600.into(),236.into(),636.into()],
    };
    if subtype == "Widget" {
        annotation.set("FT", "Tx");
        annotation.set("V", Object::string_literal("42"));
    }
    if appearance {
        let form = pdf.add_object(Stream::new(
            dictionary! {
                "Type"=>"XObject", "Subtype"=>"Form",
                "BBox"=>vec![0.into(),0.into(),36.into(),36.into()],
            },
            b"1 0 0 rg 0 0 36 36 re f".to_vec(),
        ));
        annotation.set("AP", dictionary! {"N"=>form});
    }
    let id = pdf.add_object(annotation);
    let list = vec![Object::Reference(id)];
    pdf.get_object_mut(page)
        .unwrap()
        .as_dict_mut()
        .unwrap()
        .set("Annots", list.clone());
    if subtype == "Widget" {
        let mut acro = dictionary! {"Fields"=>list, "NeedAppearances"=>stale};
        if xfa {
            acro.set("XFA", Object::string_literal("synthetic"));
        }
        let catalog = pdf.trailer.get(b"Root").unwrap().as_reference().unwrap();
        pdf.get_object_mut(catalog)
            .unwrap()
            .as_dict_mut()
            .unwrap()
            .set("AcroForm", acro);
    }
    let mut bytes = Vec::new();
    pdf.save_to(&mut bytes).unwrap();
    bytes
}

#[test]
fn audit_visual_rejects_missing_or_stale_pdf_appearances_and_xfa() {
    use udfora_convert::{ConversionOptions, convert_bytes};
    let options = ConversionOptions {
        mode: udfora_core::ConversionMode::VisualPreservation,
        visual_dpi: 72,
        ..Default::default()
    };
    for subtype in ["Widget", "Stamp", "Highlight", "Square", "Line", "Ink"] {
        let degraded = convert_bytes(&annotated(subtype, false, false, false), &options).unwrap();
        assert!(degraded.ensure_writable(false).is_err(), "{subtype}");
        assert!(codes(&degraded).contains(&"pdf.appearance_unverified"));
    }
    for (stale, xfa) in [(true, false), (false, true)] {
        let degraded = convert_bytes(&annotated("Widget", true, stale, xfa), &options).unwrap();
        assert!(degraded.ensure_writable(false).is_err());
    }
}

#[test]
fn audit_valid_pdf_appearance_reaches_actual_page_pixels() {
    use udfora_convert::{ConversionOptions, convert_bytes};
    let options = ConversionOptions {
        mode: udfora_core::ConversionMode::VisualPreservation,
        visual_dpi: 72,
        ..Default::default()
    };
    for subtype in ["Widget", "Stamp"] {
        let visual = convert_bytes(&annotated(subtype, true, false, false), &options).unwrap();
        visual.ensure_writable(false).unwrap();
        let pixels = image::load_from_memory(&super::read(&visual).resources[0].bytes)
            .unwrap()
            .to_rgb8();
        let red = pixels
            .pixels()
            .filter(|p| p[0] > 220 && p[1] < 40 && p[2] < 40)
            .count();
        assert!(red > 1000, "{subtype} has only {red} red pixels");
    }
}

#[test]
fn audit_white_heading_on_dark_table_background_stays_in_review_text() {
    let source = checklist(
        "0.1 0.3 0.47 rg 80 555 200 22 re f* 1 1 1 rg BT /F1 14 Tf 84 560 Td (HEADING) Tj ET",
    );
    let explicit = udfora_convert::convert_bytes(&source, &Default::default()).unwrap();
    // Geometry is still lost, so saving requires manual review.
    assert!(!explicit.is_acceptable());
    assert!(text(&explicit).contains("HEADING"));
    assert!(!codes(&explicit).contains(&"pdf.text_visibility_unverified"));
}

#[test]
fn audit_page_breaks_must_separate_the_same_content() {
    use udfora_document::{Block, Document, Paragraph};
    let p = |s| Block::Paragraph(Paragraph::from_text(s));
    let source = Document {
        body: vec![p("Sayı 7"), Block::PageBreak, p("Tutar 42"), p("İmza")],
        ..Default::default()
    };
    for body in [
        vec![p("Sayı 7"), p("Tutar 42"), p("İmza")],
        vec![p("Sayı 7"), p("Tutar 42"), Block::PageBreak, p("İmza")],
        vec![
            p("Sayı 7"),
            Block::PageBreak,
            Block::PageBreak,
            p("Tutar 42"),
            p("İmza"),
        ],
    ] {
        let mut output = source.clone();
        output.body = body;
        let mut diagnostics = udfora_core::DiagnosticCollector::default();
        let report = udfora_validate::compare_document_fidelity(&source, &output, &mut diagnostics);
        assert!(!report.acceptable);
        assert!(
            diagnostics
                .items()
                .iter()
                .any(|d| d.code == "fidelity.page_break_mismatch"
                    && d.severity == DiagnosticSeverity::Error)
        );
    }
}

#[test]
fn audit_equal_image_counts_do_not_hide_a_repeated_or_swapped_page() {
    use udfora_document::{
        Block, Document, ImageAnchor, ImageElement, ImageResource, Inline, Paragraph,
    };
    let mut source = Document::default();
    for (index, red) in [5, 230].into_iter().enumerate() {
        let id = format!("page-{index}");
        source.resources.push(ImageResource {
            id: id.clone(),
            media_type: "image/png".into(),
            bytes: super::make_synthetic_png(12, 12, red, 33, 81),
            pixel_width: 12,
            pixel_height: 12,
            sha256_hex: String::new(),
        });
        if index > 0 {
            source.body.push(Block::PageBreak);
        }
        source.body.push(Block::Paragraph(Paragraph {
            inlines: vec![Inline::Image(ImageElement {
                resource_id: id,
                width_pt: 16.0,
                height_pt: 16.0,
                anchor: ImageAnchor::Inline,
                alt_text: None,
            })],
            ..Default::default()
        }));
    }
    for replace in [false, true] {
        let mut output = source.clone();
        if replace {
            output.body[2] = output.body[0].clone();
        } else {
            output.body.swap(0, 2);
        }
        let report =
            udfora_validate::compare_document_fidelity(&source, &output, &mut Default::default());
        assert_eq!(report.source_images, report.output_images);
        assert!(!report.acceptable);
    }
}

fn pdf_with_object(commands: &str, object: lopdf::Stream) -> Vec<u8> {
    use lopdf::{Object, dictionary};
    let mut pdf = lopdf::Document::load_mem(&checklist(commands)).unwrap();
    let x = pdf.add_object(object);
    let id = pdf.get_pages()[&1];
    let page = pdf.get_object_mut(id).unwrap().as_dict_mut().unwrap();
    page.get_mut(b"Resources")
        .unwrap()
        .as_dict_mut()
        .unwrap()
        .set("XObject", dictionary! {"X1"=>Object::Reference(x)});
    let mut bytes = Vec::new();
    pdf.save_to(&mut bytes).unwrap();
    bytes
}

fn assert_pdf_needs_visual(input: &[u8]) -> udfora_convert::ConversionResult {
    use udfora_convert::{convert_bytes, recommend_conversion};
    use udfora_core::ConversionMode;
    let result = convert_bytes(input, &Default::default()).unwrap();
    assert_eq!(result.mode, ConversionMode::Editable);
    assert!(result.ensure_writable(false).is_err());
    let rec = recommend_conversion(input, None, &Default::default()).unwrap();
    assert_eq!(rec.recommended_mode, ConversionMode::VisualPreservation);
    result
}

#[test]
fn audit_actual_text_cannot_change_visible_amounts_or_supply_phantom_text() {
    for shown in ["Amount 100", " "] {
        let pdf = checklist(&format!(
            "/Span << /ActualText (Amount 1000) >> BDC BT /F1 14 Tf 84 560 Td ({shown}) Tj ET EMC"
        ));
        let explicit = assert_pdf_needs_visual(&pdf);
        assert!(!read_content_xml(&explicit.udf_bytes).contains("1000"));
        if !shown.trim().is_empty() {
            assert!(text(&explicit).contains(shown));
        }
    }
    let pdf = checklist(
        "/Span << /ActualText (Amount 100) >> BDC BT /F1 14 Tf 84 560 Td (Amount ) Tj (100) Tj ET EMC",
    );
    let explicit = udfora_convert::convert_bytes(&pdf, &Default::default()).unwrap();
    explicit.ensure_writable(false).unwrap();
    assert_eq!(text(&explicit).matches("Amount 100").count(), 1);
}

#[test]
fn audit_pdf_form_bounds_are_applied_after_its_own_matrix() {
    use lopdf::{Stream, dictionary};
    let form = |x: i64| {
        pdf_with_object(
            "/X1 Do",
            Stream::new(
                dictionary! {"Type"=>"XObject","Subtype"=>"Form",
                "BBox"=>vec![10.into(),10.into(),60.into(),60.into()],
                "Matrix"=>vec![1.into(),0.into(),0.into(),1.into(),200.into(),300.into()]},
                format!("BT /F1 12 Tf {x} 30 Td (XYZ) Tj ET").into_bytes(),
            ),
        )
    };
    let explicit = assert_pdf_needs_visual(&form(84));
    assert!(!text(&explicit).contains("XYZ"));
    let positive = udfora_convert::convert_bytes(&form(20), &Default::default()).unwrap();
    positive.ensure_writable(false).unwrap();
    assert!(text(&positive).contains("XYZ"));
}

#[test]
fn audit_optional_pdf_content_cannot_disclose_a_switched_off_layer() {
    use lopdf::{Object, dictionary};
    let mut pdf = lopdf::Document::load_mem(&checklist(
        "/OC /Sample BDC BT /F1 14 Tf 84 560 Td (PRIVATE) Tj ET EMC",
    ))
    .unwrap();
    let layer =
        pdf.add_object(dictionary! {"Type"=>"OCG","Name"=>Object::string_literal("Sample")});
    let ids = vec![Object::Reference(layer)];
    let root = pdf.trailer.get(b"Root").unwrap().as_reference().unwrap();
    pdf.get_object_mut(root)
        .unwrap()
        .as_dict_mut()
        .unwrap()
        .set(
            "OCProperties",
            dictionary! {"OCGs"=>ids.clone(),"D"=>dictionary!{"BaseState"=>"ON","OFF"=>ids}},
        );
    let id = pdf.get_pages()[&1];
    pdf.get_object_mut(id)
        .unwrap()
        .as_dict_mut()
        .unwrap()
        .get_mut(b"Resources")
        .unwrap()
        .as_dict_mut()
        .unwrap()
        .set("Properties", dictionary! {"Sample"=>layer});
    let mut bytes = Vec::new();
    pdf.save_to(&mut bytes).unwrap();
    let explicit = assert_pdf_needs_visual(&bytes);
    assert!(!read_content_xml(&explicit.udf_bytes).contains("PRIVATE"));
    let visual = udfora_convert::ConversionOptions {
        mode: udfora_core::ConversionMode::VisualPreservation,
        visual_dpi: 72,
        ..Default::default()
    };
    let rendered = |input: &[u8]| {
        super::read(&udfora_convert::convert_bytes(input, &visual).unwrap()).resources[0]
            .bytes
            .clone()
    };
    assert_eq!(rendered(&bytes), rendered(&checklist("")));
}

#[test]
fn audit_strike_through_and_stretched_barcodes_are_content() {
    use lopdf::{Stream, dictionary};
    let ink = checklist("1 0 0 rg 82 684 130 1.5 re f");
    assert_pdf_needs_visual(&ink);
    for width in [1, 64] {
        let pdf = pdf_with_object(
            "q 220 0 0 42 100 465 cm /X1 Do Q",
            Stream::new(
                dictionary! {"Type"=>"XObject","Subtype"=>"Image","Width"=>width,"Height"=>1,
                "ColorSpace"=>"DeviceGray","BitsPerComponent"=>8},
                (0..width)
                    .map(|p| if p % 2 == 0 { 0 } else { 255 })
                    .collect(),
            ),
        );
        let explicit = assert_pdf_needs_visual(&pdf);
        assert!(codes(&explicit).contains(&"pdf.embedded_images_omitted"));
    }
}

#[test]
fn audit_unreliable_pdf_annotations_block_recommendation_too() {
    use lopdf::{Object, dictionary};
    for subtype in ["Widget", "Link", "Stamp"] {
        let mut pdf = lopdf::Document::load_mem(&annotated(subtype, false, false, false)).unwrap();
        let page = pdf.get_pages()[&1];
        let id = pdf
            .get_dictionary(page)
            .unwrap()
            .get(b"Annots")
            .unwrap()
            .as_array()
            .unwrap()[0]
            .as_reference()
            .unwrap();
        let annotation = pdf.get_object_mut(id).unwrap().as_dict_mut().unwrap();
        if subtype == "Widget" {
            annotation.remove(b"V");
            annotation.set("FT", "Btn");
            annotation.set("Ff", 65536);
            annotation.set("MK", dictionary! {"CA"=>Object::string_literal("Approve")});
        } else if subtype == "Link" {
            annotation.set("Border", vec![0.into(), 0.into(), 3.into()]);
            annotation.set("C", vec![1.into(), 0.into(), 0.into()]);
        }
        let mut bytes = Vec::new();
        pdf.save_to(&mut bytes).unwrap();
        for mode in [
            udfora_core::ConversionMode::Editable,
            udfora_core::ConversionMode::VisualPreservation,
        ] {
            let result = udfora_convert::convert_bytes(
                &bytes,
                &udfora_convert::ConversionOptions {
                    mode,
                    visual_dpi: 72,
                    ..Default::default()
                },
            )
            .unwrap();
            assert!(result.ensure_writable(false).is_err(), "{subtype}");
            assert!(codes(&result).contains(&"pdf.appearance_unverified"));
        }
        assert!(
            matches!(udfora_convert::recommend_conversion(&bytes,None,&Default::default()), Err(udfora_convert::ConvertError::ValidationFailed(detail)) if detail.contains("pdf.appearance_unverified"))
        );
    }
}

#[test]
fn audit_docx_resolved_style_defaults_and_row_padding_match_the_source() {
    // All four sides inherit separately. A row override must not disappear when
    // the cell overrides only one other side.
    let styles = word_part(
        "styles",
        r#"<w:style w:type="table" w:styleId="Grid"><w:tblPr/></w:style>"#,
    );
    for style in ["", r#"<w:tblStyle w:val="Grid"/>"#] {
        let body = format!(
            r#"<w:tbl><w:tblPr>{style}</w:tblPr><w:tblGrid><w:gridCol w:w="4000"/></w:tblGrid>
        <w:tr>{}</w:tr>
        <w:tr><w:tblPrEx><w:tblCellMar><w:top w:w="60" w:type="dxa"/><w:left w:w="120" w:type="dxa"/></w:tblCellMar></w:tblPrEx>{}</w:tr></w:tbl>"#,
            super::cell("", "Veri 1"),
            super::cell(
                r#"<w:tcMar><w:bottom w:w="90" w:type="dxa"/><w:left w:w="20" w:type="dxa"/></w:tcMar>"#,
                "Veri 2"
            )
        );
        let result = super::with_styles(&body, &styles);
        let doc = super::read(&result);
        let rows = &super::tables(&doc.body)[0].rows;
        let spacing = |i: usize| {
            let udfora_document::Block::Paragraph(p) = &rows[i].cells[0].blocks[0] else {
                panic!("missing cell paragraph")
            };
            let s = &p.style;
            [
                s.left_indent_pt,
                s.right_indent_pt,
                s.space_before_pt,
                s.space_after_pt,
            ]
            .map(Option::unwrap_or_default)
        };
        assert_eq!(spacing(0), [5.75, 5.75, 0.0, 0.0]);
        assert_eq!(spacing(1), [1.0, 5.75, 3.0, 4.5]);
    }
}

#[test]
fn audit_auto_stops_at_missing_docx_sources_without_writing_a_review_copy() {
    for body in [
        r#"<w:p><w:r><w:t>Decision</w:t><w:footnoteReference w:id="100"/></w:r></w:p>"#,
        r#"<w:p><w:r><w:t>Decision</w:t><w:drawing><wp:inline><a:graphic><a:graphicData><pic:pic><pic:blipFill><a:blip r:embed="gone"/></pic:blipFill></pic:pic></a:graphicData></a:graphic></wp:inline></w:drawing></w:r></w:p>"#,
    ] {
        let bytes = super::build_docx(body, &[]);
        let rec = udfora_convert::recommend_conversion(&bytes, None, &Default::default()).unwrap();
        assert!(!rec.editable_supported && !rec.visual_supported);
        assert!(!rec.warnings_tr.is_empty() && !rec.warnings_en.is_empty());
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("document.docx");
        std::fs::write(&file, &bytes).unwrap();
        let opts = udfora_convert::ConversionOptions {
            allow_degraded: true,
            ..Default::default()
        };
        assert!(
            matches!(udfora_convert::convert_file_auto(&file,None,&opts),Err(udfora_convert::ConvertError::ValidationFailed(code)) if code=="auto.incomplete_source")
        );
        assert!(!file.with_extension("udf").exists());
    }
}

#[test]
fn audit_pdf_visually_ambiguous_values_cannot_be_approved_as_ordered_text() {
    for intent in [
        "BT /F1 14 Tf 84 560 Td (100) Tj ET BT /F1 14 Tf 84 560 Td (1000) Tj ET",
        "BT /F1 14 Tf 0 1 -1 0 84 560 Tm (Note) Tj ET",
        "BT /F1 14 Tf 84 560 Td (Account A) Tj 0 -18 Td (Account B) Tj 240 18 Td (100) Tj 0 -18 Td (200) Tj ET",
    ] {
        let result = assert_pdf_needs_visual(&checklist(intent));
        assert!(codes(&result).contains(&"pdf.text_order_unverified"));
    }
}

#[test]
fn audit_text_hidden_by_color_or_a_later_cover_must_not_enter_review_copies() {
    let hidden = "BT /F1 14 Tf 84 560 Td (PRIVATE) Tj ET";
    for command in [
        format!("0 g 74 554 128 24 re f {hidden}"),
        format!("0 0 1 rg 74 554 128 24 re f {hidden}"),
        format!("{hidden} 0 g 74 554 128 24 re f"),
        format!("{hidden} 1 g 74 554 128 24 re f"),
        format!("{hidden} BT /F1 14 Tf 84 520 Td (Next) Tj ET 0 g 74 554 128 24 re f"),
    ] {
        let result = assert_pdf_needs_visual(&checklist(&command));
        assert!(
            codes(&result).contains(&"pdf.text_visibility_unverified"),
            "{command}"
        );
        assert!(!read_content_xml(&result.udf_bytes).contains("PRIVATE"));
        assert!(!text(&result).contains("PRIVATE"));
        assert!(text(&result).contains("Decision"));
        if command.contains("Next") {
            assert!(text(&result).contains("Next"));
        }
    }
    let different = assert_pdf_needs_visual(&checklist(
        "0.5 g 74 554 128 24 re f 0 g BT /F1 14 Tf 84 560 Td (VISIBLE) Tj ET",
    ));
    assert!(text(&different).contains("VISIBLE"));
}

#[test]
fn audit_rotation_is_relative_to_the_displayed_pdf_page() {
    // A tall PDF with /Rotate=90 and a vertical baseline reads left to right.
    let mut pdf = lopdf::Document::load_mem(&checklist("")).unwrap();
    let page = pdf.get_pages()[&1];
    let stream = pdf.add_object(lopdf::Stream::new(
        lopdf::Dictionary::new(),
        b"BT /F1 14 Tf 0 1 -1 0 84 560 Tm (Upright) Tj ET".to_vec(),
    ));
    let p = pdf.get_object_mut(page).unwrap().as_dict_mut().unwrap();
    p.set("Contents", stream);
    p.set("Rotate", 90);
    let mut bytes = Vec::new();
    pdf.save_to(&mut bytes).unwrap();
    let result = udfora_convert::convert_bytes(&bytes, &Default::default()).unwrap();
    result.ensure_writable(false).unwrap();
    assert!(text(&result).contains("Upright"));
}

#[test]
fn audit_only_the_bottom_text_line_gets_clearance_from_a_visible_border() {
    let source = |edge: &str| {
        format!(
            r#"<w:tbl><w:tblPr><w:tblBorders><w:bottom w:val="{edge}" w:sz="6"/></w:tblBorders>
        <w:tblCellMar><w:top w:w="60" w:type="dxa"/><w:bottom w:w="0" w:type="dxa"/></w:tblCellMar>
        </w:tblPr><w:tblGrid><w:gridCol w:w="4000"/></w:tblGrid><w:tr><w:tc>
        <w:p><w:r><w:t>İlk satır</w:t></w:r></w:p><w:p><w:r><w:t>Orta</w:t></w:r></w:p>
        <w:p><w:r><w:rPr><w:sz w:val="16"/></w:rPr><w:t>Sonuç mg/dL</w:t></w:r></w:p>
        </w:tc></w:tr></w:tbl>"#
        )
    };
    for edge in ["single", "nil"] {
        let result = convert(&source(edge), &[]);
        let doc = super::read(&result);
        let cell = &super::tables(&doc.body)[0].rows[0].cells[0];
        let spaces = cell
            .blocks
            .iter()
            .map(|b| {
                let udfora_document::Block::Paragraph(p) = b else {
                    panic!("missing cell paragraph")
                };
                (
                    p.style.space_before_pt.unwrap_or_default(),
                    p.style.space_after_pt.unwrap_or_default(),
                )
            })
            .collect::<Vec<_>>();
        let clearance = if edge == "single" { 2.0 } else { 0.0 };
        assert_eq!(spaces, vec![(3.0, 0.0), (0.0, 0.0), (0.0, clearance)]);
        assert_eq!(
            codes(&result).contains(&"udf.cell_border_clearance"),
            edge == "single"
        );
    }
}

#[test]
fn audit_only_linked_table_styles_can_add_grid_lines() {
    // The two 16-page controls differ only in the package metadata. The
    // unlinked styles part is inert in Writer, even for the name TableGrid.
    let borders = ["top", "bottom", "left", "right"]
        .map(|edge| format!(r#"<w:{edge} w:val="single" w:sz="8"/>"#))
        .join("");
    let styles = word_part(
        "styles",
        &format!(
            r#"<w:style w:type="table" w:styleId="TableGrid"><w:tblPr>
        <w:tblBorders>{borders}</w:tblBorders></w:tblPr></w:style>"#
        ),
    );
    let body = format!(
        r#"<w:tbl><w:tblPr><w:tblStyle w:val="TableGrid"/></w:tblPr>
        <w:tblGrid><w:gridCol w:w="4600"/></w:tblGrid><w:tr>{}</w:tr></w:tbl>"#,
        super::cell("", "KLM-001")
    );
    let orphan = convert(&body, &[("word/styles.xml", styles.as_bytes())]);
    let linked = super::with_styles(&body, &styles);
    assert_eq!(text(&orphan), text(&linked));
    assert!(text(&orphan).contains("KLM-001"));
    assert!(read_content_xml(&orphan.udf_bytes).contains(r#"borderSpec="1""#));
    assert!(read_content_xml(&linked.udf_bytes).contains(r#"borderSpec="31""#));
    assert!(codes(&orphan).contains(&"docx.unlinked_styles"));
    assert!(!codes(&linked).contains(&"docx.unlinked_styles"));
    assert!(orphan.is_acceptable() && linked.is_acceptable());
}

#[test]
fn audit_orphan_style_sheet_cannot_hide_a_visible_name() {
    let styles = word_part(
        "styles",
        r#"<w:style w:type="paragraph" w:styleId="Stale"><w:rPr><w:vanish/></w:rPr></w:style>"#,
    );
    let body =
        r#"<w:p><w:pPr><w:pStyle w:val="Stale"/></w:pPr><w:r><w:t>Tanık 12</w:t></w:r></w:p>"#;
    let orphan = convert(body, &[("word/styles.xml", styles.as_bytes())]);
    assert!(text(&orphan).contains("Tanık 12"));
    let linked = super::with_styles(body, &styles);
    assert!(!text(&linked).contains("Tanık 12"));
    assert!(codes(&linked).contains(&"docx.hidden_text_omitted"));
}

#[test]
fn audit_dangling_style_reference_is_not_a_valid_layout() {
    let body = p(&t("Örnek"));
    for target in ["missing.xml", "https://example.invalid/styles.xml"] {
        let rels = super::rels(&[("s", "styles", target)]);
        let doc = super::build_docx(&body, &[("word/_rels/document.xml.rels", rels.as_bytes())]);
        assert!(
            udfora_convert::recommend_conversion(&doc, Some("docx"), &Default::default()).is_err()
        );
    }
}

const AMOUNT: &str = "BT /F1 14 Tf 84 560 Td (Amount 100) Tj ET";

fn amount_with_opacity(value: f32, stroke: bool) -> Vec<u8> {
    use lopdf::dictionary;
    let mode = if stroke { 1 } else { 0 };
    let bytes = checklist(&format!(
        "{AMOUNT} q /GS1 gs BT /F1 14 Tf {mode} Tr 159.488 560 Td (0) Tj ET Q"
    ));
    let mut pdf = lopdf::Document::load_mem(&bytes).unwrap();
    let mut gs = dictionary! { "Type" => "ExtGState" };
    gs.set(if stroke { "CA" } else { "ca" }, value);
    let id = pdf.get_pages()[&1];
    pdf.get_object_mut(id)
        .unwrap()
        .as_dict_mut()
        .unwrap()
        .get_mut(b"Resources")
        .unwrap()
        .as_dict_mut()
        .unwrap()
        .set("ExtGState", dictionary! {"GS1" => gs});
    let mut output = Vec::new();
    pdf.save_to(&mut output).unwrap();
    output
}

fn assert_no_extra_zero(input: &[u8]) {
    let candidate = assert_pdf_needs_visual(input);
    assert!(codes(&candidate).contains(&"pdf.text_visibility_unverified"));
    assert!(
        !text(&candidate)
            .replace(char::is_whitespace, "")
            .contains("1000")
    );
}

#[test]
fn audit_clipped_last_digit_cannot_multiply_a_pdf_amount_by_ten() {
    for width in ["75.5", "75.8", "76"] {
        let pdf = checklist(&format!(
            "q 84 550 {width} 25 re W n BT /F1 14 Tf 84 560 Td (Amount 1000) Tj ET Q"
        ));
        assert_no_extra_zero(&pdf);
    }
    let pdf = checklist("q 82 550 150 11 re W n BT /F1 14 Tf 84 560 Td (Amount 1000) Tj ET Q");
    assert_no_extra_zero(&pdf);
}

#[test]
fn audit_effectively_transparent_digit_is_not_approved_as_visible_text() {
    for stroke in [false, true] {
        for opacity in [0.0001, 0.003, 0.01] {
            assert_no_extra_zero(&amount_with_opacity(opacity, stroke));
        }
    }
}

#[test]
fn audit_tiny_digit_is_judged_in_display_units_after_all_transforms() {
    for pen in [
        "/F1 0.0001 Tf 159.488 560 Td",
        "/F1 14 Tf 0.001 Tz 159.488 560 Td",
        "/F1 14 Tf 1 0 0 0.00001 159.488 560 Tm",
        "/F1 14 Tf 0.00001 0 0 1 159.488 560 Tm",
        "/F1 14 Tf 1 0 1 0.00001 159.488 560 Tm",
    ] {
        assert_no_extra_zero(&checklist(&format!("{AMOUNT} BT {pen} (0) Tj ET")));
    }
}

#[test]
fn audit_legible_amounts_with_scaling_opacity_and_clipping_stay_editable() {
    for input in [
        checklist("q 80 546 180 38 re W n BT /F1 14 Tf 84 560 Td (Amount 1000) Tj ET Q"),
        checklist("BT /F1 0.014 Tf 1000 0 0 1000 84 560 Tm (Amount 1000) Tj ET"),
        amount_with_opacity(0.9, false),
    ] {
        let result = udfora_convert::convert_bytes(&input, &Default::default()).unwrap();
        assert!(
            result.ensure_writable(false).is_ok(),
            "{:?}",
            codes(&result)
        );
        assert!(
            text(&result)
                .replace(char::is_whitespace, "")
                .contains("1000")
        );
        let rec = udfora_convert::recommend_conversion(&input, None, &Default::default()).unwrap();
        assert_eq!(rec.recommended_mode, udfora_core::ConversionMode::Editable);
    }
}

#[test]
fn audit_a_link_without_a_border_entry_is_not_a_zero_width_link() {
    use lopdf::Object;
    for width in [None, Some(1), Some(0)] {
        let mut pdf = lopdf::Document::load_mem(&annotated("Link", false, false, false)).unwrap();
        let page = pdf.get_pages()[&1];
        let id = pdf
            .get_dictionary(page)
            .unwrap()
            .get(b"Annots")
            .unwrap()
            .as_array()
            .unwrap()[0]
            .as_reference()
            .unwrap();
        let item = pdf.get_object_mut(id).unwrap().as_dict_mut().unwrap();
        item.set(
            "Dest",
            vec![Object::Reference(page), Object::Name(b"Fit".to_vec())],
        );
        item.set("C", vec![1.into(), 0.into(), 0.into()]);
        if let Some(width) = width {
            item.set("Border", vec![0.into(), 0.into(), Object::Integer(width)]);
        }
        let mut bytes = Vec::new();
        pdf.save_to(&mut bytes).unwrap();
        let safe = width == Some(0);
        let rec = udfora_convert::recommend_conversion(&bytes, None, &Default::default());
        assert_eq!(rec.is_ok(), safe, "{width:?}");
        for mode in [
            udfora_core::ConversionMode::Editable,
            udfora_core::ConversionMode::VisualPreservation,
        ] {
            let result = udfora_convert::convert_bytes(
                &bytes,
                &udfora_convert::ConversionOptions {
                    mode,
                    visual_dpi: 72,
                    ..Default::default()
                },
            )
            .unwrap();
            assert_eq!(
                result.ensure_writable(false).is_ok(),
                safe,
                "{width:?}/{mode:?}"
            );
            assert_eq!(codes(&result).contains(&"pdf.appearance_unverified"), !safe);
            assert!(codes(&result).contains(&"pdf.link_action_omitted"));
            if let Ok(advice) = &rec {
                let link = result
                    .diagnostics
                    .iter()
                    .find(|d| d.code == "pdf.link_action_omitted")
                    .unwrap();
                assert!(advice.warnings_en.contains(&link.message_en));
                assert!(advice.warnings_tr.contains(&link.message_tr));
            }
        }
    }
}
