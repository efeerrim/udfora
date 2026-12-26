#[test]
fn audit_calc_output_must_not_approve_an_actually_clipped_label() {
    let Some(_office) = office("audit_calc_output_must_not_approve_an_actually_clipped_label")
    else {
        return;
    };
    // Calc can omit the end of the label from the stream or also cut
    // an emitted glyph in half, depending on where the cell ends.
    for (width, clipped) in [(7, true), (9, true), (50, false)] {
        let sheet = format!(
            r#"<cols><col min="1" max="1" width="{width}" customWidth="1"/></cols>
          <sheetData><row r="1"><c r="A1" t="inlineStr"><is><t>Account Payables</t></is></c>
            <c r="B1"><v>321</v></c></row><row r="2"><c r="A2"><f>25+10</f></c></row></sheetData>"#
        );
        let bytes = sample_xlsx(&[("Hesap", "", &sheet)]);
        let result = convert_bytes(&bytes, &options(ConversionMode::VisualPreservation)).unwrap();
        assert_eq!(
            has(
                &result.diagnostics,
                "spreadsheet.print_clipped",
                DiagnosticSeverity::Error
            ),
            clipped,
            "{:?}",
            result.diagnostics
        );
        assert_eq!(result.ensure_writable(false).is_err(), clipped);
    }
}

#[test]
fn audit_calc_overflow_and_rounded_scientific_notation_must_not_hide_the_amount() {
    let Some(_office) =
        office("audit_calc_overflow_and_rounded_scientific_notation_must_not_hide_the_amount")
    else {
        return;
    };
    for width in [4, 6, 24] {
        let sheet = format!(
            r#"<cols><col min="1" max="1" width="{width}" customWidth="1"/></cols>
          <sheetData><row r="1"><c r="A1"><v>2534478</v></c><c r="B1" t="inlineStr"><is><t>Pay</t></is></c></row>
          <row r="2"><c r="A2"><f>25+10</f></c></row></sheetData>"#
        );
        let bytes = sample_xlsx(&[("Hesap", "", &sheet)]);
        let result = convert_bytes(&bytes, &options(ConversionMode::VisualPreservation)).unwrap();
        assert_eq!(
            has(
                &result.diagnostics,
                "spreadsheet.print_number_unverified",
                DiagnosticSeverity::Error
            ),
            width < 24,
            "width {width}"
        );
        assert_eq!(result.ensure_writable(false).is_err(), width < 24);
    }
}

fn wide_formula_sample(width: u32) -> Vec<u8> {
    let sheet = format!(
        r#"<cols><col min="1" max="1" width="{width}" customWidth="1"/></cols>
          <sheetData><row r="1"><c r="A1"><v>12</v></c><c r="B1" t="inlineStr"><is><t>Pay</t></is></c></row>
          <row r="2"><c r="A2"><f>2534478+0</f></c></row></sheetData>"#
    );
    sample_xlsx(&[("Hesap", "", &sheet)])
}

#[test]
fn audit_calc_checks_printed_digits_even_if_the_formula_result_was_not_stored() {
    let Some(_office) =
        office("audit_calc_checks_printed_digits_even_if_the_formula_result_was_not_stored")
    else {
        return;
    };
    for width in [6, 24] {
        let bytes = wide_formula_sample(width);
        let result = convert_bytes(&bytes, &options(ConversionMode::VisualPreservation)).unwrap();
        assert_eq!(
            result.ensure_writable(false).is_err(),
            width == 6,
            "width {width}"
        );
        assert!(has(
            &result.diagnostics,
            "spreadsheet.formulas_calculated",
            DiagnosticSeverity::Warning
        ));
    }
}

#[test]
fn audit_recommendation_checks_the_calculated_print_before_suggesting_it() {
    let Some(_office) =
        office("audit_recommendation_checks_the_calculated_print_before_suggesting_it")
    else {
        return;
    };
    for width in [6, 24] {
        let bytes = wide_formula_sample(width);
        let rec = udfora_convert::recommend_conversion(&bytes, None, &SecurityLimits::default());
        if width == 6 {
            assert!(
                matches!(rec, Err(ConvertError::ValidationFailed(code)) if code.contains("spreadsheet.print_number_unverified"))
            );
        } else {
            let rec = rec.unwrap();
            assert_eq!(rec.recommended_mode, ConversionMode::VisualPreservation);
            assert_eq!(
                rec.confidence,
                udfora_convert::RecommendationConfidence::Medium
            );
        }
    }
}

#[test]
fn writer_must_not_approve_a_photo_cut_by_the_print_frame() {
    let Some(_office) = office("writer_must_not_approve_a_photo_cut_by_the_print_frame") else {
        return;
    };
    let rels = br#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="photo" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/image" Target="media/photo.png"/></Relationships>"#;
    let photo = common::make_synthetic_png(240, 160, 14, 30, 102);
    for (width, height, clipped) in [(780, 520, true), (660, 440, false)] {
        let image = word_photo(width, height);
        let body = format!(
            r#"{image}
                <w:sectPr><w:pgSz w:w="16838" w:h="11906" w:orient="landscape"/>
                <w:pgMar w:left="850" w:right="850" w:top="850" w:bottom="850"/></w:sectPr>"#
        );
        let bytes = common::build_docx(
            &body,
            &[
                ("word/_rels/document.xml.rels", rels),
                ("word/media/photo.png", &photo),
            ],
        );
        let result = convert_bytes(&bytes, &options(ConversionMode::VisualPreservation)).unwrap();
        assert_eq!(
            has(
                &result.diagnostics,
                "docx.print_image_clipped",
                DiagnosticSeverity::Error
            ),
            clipped,
            "{:?}",
            result.diagnostics
        );
        assert_eq!(result.ensure_writable(false).is_err(), clipped);
        if clipped {
            let folder = tempfile::tempdir().unwrap();
            let input = folder.path().join("photo.docx");
            std::fs::write(&input, &bytes).unwrap();
            let mut opts = options(ConversionMode::Editable);
            opts.allow_degraded = true;
            let decision = udfora_convert::convert_file_auto(&input, None, &opts);
            assert!(
                matches!(decision, Err(ConvertError::ValidationFailed(ref msg)) if msg.contains("docx.print_image_clipped"))
            );
            assert!(!input.with_extension("udf").exists());
            assert_eq!(std::fs::read(&input).unwrap(), bytes);
            let editable = convert_bytes(&bytes, &options(ConversionMode::Editable)).unwrap();
            assert_eq!(editable.mode, ConversionMode::Editable);
            editable.ensure_writable(false).unwrap();
            let mut quiet = options(ConversionMode::VisualPreservation);
            quiet.limits.max_diagnostics = 0;
            let truncated = convert_bytes(&bytes, &quiet).unwrap();
            assert!(truncated.validation.has_fidelity_error);
            assert!(truncated.ensure_writable(false).is_err());
        }
    }
}
fn word_photo(width: u32, height: u32) -> String {
    let (cx, cy) = (width * 12_700, height * 12_700);
    format!(
        r#"<w:p><w:r><w:drawing><wp:inline><wp:extent cx="{cx}" cy="{cy}"/>
                <wp:docPr id="1" name="Photo"/>
                <a:graphic><a:graphicData uri="http://schemas.openxmlformats.org/drawingml/2006/picture">
                <pic:pic><pic:nvPicPr><pic:cNvPr id="1" name="photo.png"/><pic:cNvPicPr/></pic:nvPicPr>
                <pic:blipFill><a:blip r:embed="photo"/><a:stretch><a:fillRect/></a:stretch></pic:blipFill>
                <pic:spPr><a:xfrm><a:off x="0" y="0"/><a:ext cx="{cx}" cy="{cy}"/></a:xfrm>
                <a:prstGeom prst="rect"><a:avLst/></a:prstGeom></pic:spPr></pic:pic></a:graphicData></a:graphic>
                </wp:inline></w:drawing></w:r></w:p>"#
    )
}

#[test]
fn writer_checks_the_actual_footer_clip_even_when_the_photo_fits_the_margins() {
    let Some(_office) = office("writer_checks_the_actual_footer_clip") else {
        return;
    };
    // A 756 x 504 pt frame fits a nominal 756.9 x 510.3 pt section.
    // Two footer lines consume body space. The page border requests a visual
    // trial independently of the size of the photo.
    let rels = br#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
        <Relationship Id="photo" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/image" Target="media/photo.png"/>
        <Relationship Id="footer" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/footer" Target="footer1.xml"/>
        </Relationships>"#;
    let footer = br#"<w:ftr xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main">
        <w:p><w:r><w:t>Report</w:t><w:br/><w:t>Appendix</w:t></w:r></w:p></w:ftr>"#;
    let photo = common::make_synthetic_png(240, 160, 14, 30, 102);
    for (width, height, clipped) in [(756, 504, true), (600, 400, false)] {
        let image = word_photo(width, height);
        let body = format!(
            r#"{image}<w:sectPr>
            <w:footerReference w:type="default" r:id="footer"/>
            <w:pgSz w:w="16838" w:h="11906" w:orient="landscape"/>
            <w:pgMar w:left="850" w:right="850" w:top="850" w:bottom="850" w:footer="700"/>
            <w:pgBorders><w:top w:val="single" w:sz="8" w:space="10" w:color="333333"/></w:pgBorders>
            </w:sectPr>"#
        );
        let input = common::build_docx(
            &body,
            &[
                ("word/_rels/document.xml.rels", rels),
                ("word/media/photo.png", &photo),
                ("word/footer1.xml", footer),
            ],
        );
        let visual = convert_bytes(&input, &options(ConversionMode::VisualPreservation)).unwrap();
        assert!(
            !visual
                .diagnostics
                .iter()
                .any(|d| d.code == "docx.inline_outside_print_area")
        );
        assert_eq!(
            has(
                &visual.diagnostics,
                "docx.print_image_clipped",
                DiagnosticSeverity::Error
            ),
            clipped,
            "{width}: {:?}",
            visual.diagnostics
        );
        assert_eq!(visual.ensure_writable(false).is_err(), clipped);
        let rec = udfora_convert::recommend_conversion(&input, None, &SecurityLimits::default());
        if clipped {
            assert!(
                matches!(rec, Err(ConvertError::ValidationFailed(ref reason)) if reason.contains("docx.print_image_clipped")),
                "{rec:?}"
            );
            let tmp = tempfile::tempdir().unwrap();
            let src = tmp.path().join("photo.docx");
            std::fs::write(&src, &input).unwrap();
            let mut opts = options(ConversionMode::Editable);
            opts.allow_degraded = true;
            let decision = udfora_convert::convert_file_auto(&src, None, &opts);
            assert!(
                matches!(decision, Err(ConvertError::ValidationFailed(ref reason)) if reason.contains("docx.print_image_clipped"))
            );
            assert!(!src.with_extension("udf").exists());
            assert_eq!(std::fs::read(src).unwrap(), input);
        } else {
            assert_eq!(
                rec.unwrap().recommended_mode,
                ConversionMode::VisualPreservation
            );
        }
    }
}
