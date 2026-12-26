//! A spreadsheet's text may extend across empty cells without merging them.

use super::{Book, assert_reported, data, grid, sheet, tables, text_cell};
use udfora_core::{DiagnosticSeverity, SecurityLimits};
use udfora_udf::read_udf_bytes;

#[test]
fn audit_overflow_in_one_row_never_removes_an_editable_cell() {
    let rows = format!(
        r#"<row r="1">{}{}</row>
           <row r="2"><c r="A2" t="str"><f>CONCAT("A","B")</f><v>ESKIMETIN UZUN</v></c></row>"#,
        text_cell("A1", "Ad"),
        text_cell("B1", "Sıra")
    );
    let result = Book::new(vec![sheet(data(&rows))]).convert();
    assert!(result.is_acceptable());
    let udf = read_udf_bytes(&result.udf_bytes, &SecurityLimits::default()).unwrap();
    for doc in [&result.intermediate_document, &udf.document] {
        assert_eq!(grid(doc), [["Ad", "Sıra"], ["ESKIMETIN UZUN", ""]]);
        let last = &tables(doc)[0].rows[1];
        assert!(last.cells.iter().all(|cell| cell.col_span == 1));
    }
    assert_reported(&result, "xlsx.text_may_wrap", DiagnosticSeverity::Info);
}

#[test]
fn audit_a_single_long_label_does_not_invent_new_columns() {
    let label = "Tek sütunda gösterilecek uzun açıklama";
    let row = format!(r#"<row r="1">{}</row>"#, text_cell("A1", label));
    let result = Book::new(vec![sheet(data(&row))]).convert();
    let udf = read_udf_bytes(&result.udf_bytes, &SecurityLimits::default()).unwrap();
    assert_eq!(grid(&udf.document), [[label]]);
    let table = tables(&udf.document)[0];
    assert_eq!(table.column_count, 1);
    assert_eq!(table.rows[0].cells[0].col_span, 1);
}

#[test]
fn audit_center_across_selection_does_not_consume_the_neighbour() {
    let rows = r#"<row r="1"><c r="A1" s="1" t="inlineStr"><is><t>Başlık</t></is></c><c r="B1" s="1"/></row>
        <row r="2"><c r="A2"><v>10</v></c><c r="B2"><v>20</v></c></row>"#;
    let mut book = Book::new(vec![sheet(data(rows))]);
    book.styles = r#"<cellXfs><xf/><xf applyAlignment="1"><alignment horizontal="centerContinuous"/></xf></cellXfs>"#.into();
    let result = book.convert();
    let udf = read_udf_bytes(&result.udf_bytes, &SecurityLimits::default()).unwrap();
    assert_eq!(grid(&udf.document), [["Başlık", ""], ["10", "20"]]);
    assert_reported(
        &result,
        "xlsx.center_across_selection",
        DiagnosticSeverity::Warning,
    );
}

fn check_auto_refusal(bytes: &[u8], reason: &str) {
    let dir = tempfile::tempdir().unwrap();
    let input = dir.path().join("input.xlsx");
    let output = dir.path().join("output.udf");
    std::fs::write(&input, bytes).unwrap();
    let options = udfora_convert::ConversionOptions {
        allow_degraded: true,
        ..Default::default()
    };
    let result = udfora_convert::convert_file_auto(&input, Some(&output), &options);
    assert!(
        matches!(result, Err(udfora_convert::ConvertError::ValidationFailed(code)) if code.starts_with(reason))
    );
    assert!(!output.exists());
    assert_eq!(std::fs::read(input).unwrap(), bytes);
}

#[test]
fn audit_missing_spreadsheet_pictures_are_not_recoverable_by_changing_mode() {
    for (attr, target, external) in [
        ("embed", "../media/missing.png", ""),
        (
            "link",
            "https://example.invalid/i.png",
            r#" TargetMode="External""#,
        ),
    ] {
        let bytes = super::with_drawing(
            &super::picture(&format!(r#"r:{attr}="rI""#)),
            &format!(
                r#"<Relationship Id="rI" Type="{}/image" Target="{target}"{external}/>"#,
                super::REL
            ),
        )
        .zip();
        let advice = udfora_convert::recommend_conversion(&bytes, None, &Default::default());
        if attr == "link" {
            assert!(
                matches!(advice, Err(udfora_convert::ConvertError::ValidationFailed(code)) if code.starts_with("xlsx.external_picture_blocked"))
            );
            check_auto_refusal(&bytes, "xlsx.external_picture_blocked");
        } else {
            let advice = advice.unwrap();
            assert!(!advice.visual_supported && !advice.editable_supported);
            check_auto_refusal(&bytes, "auto.incomplete_source");
        }
    }
}

#[test]
fn audit_no_automatic_print_when_an_uncached_formula_and_a_long_label_conflict() {
    use udfora_convert::{RecommendationConfidence, recommend_conversion};
    let input = |title: &str, cached: &str| {
        let rows = format!(
            r#"<row r="1">{}<c r="B1"><v>321</v></c></row>
               <row r="2"><c r="A2"><f>25+10</f>{cached}</c></row>"#,
            text_cell("A1", title)
        );
        Book::new(vec![sheet(data(&rows))]).zip()
    };
    let long = "Account Payables";
    let both = input(long, "");
    let advice = recommend_conversion(&both, None, &Default::default());
    assert!(
        matches!(advice, Err(udfora_convert::ConvertError::ValidationFailed(code)) if code == "spreadsheet.print_unverified")
    );
    check_auto_refusal(&both, "spreadsheet.print_unverified");

    let editable =
        recommend_conversion(&input(long, "<v>35</v>"), None, &Default::default()).unwrap();
    assert_eq!(
        editable.recommended_mode,
        udfora_core::ConversionMode::Editable
    );
    assert_ne!(editable.confidence, RecommendationConfidence::Low);
    let visual = recommend_conversion(&input("Pay", ""), None, &Default::default()).unwrap();
    if visual.visual_supported {
        assert_eq!(
            visual.recommended_mode,
            udfora_core::ConversionMode::VisualPreservation,
            "{visual:?}"
        );
        assert_ne!(visual.confidence, RecommendationConfidence::Low);
    }
}

#[test]
fn audit_numbers_wider_than_the_print_column_need_an_explicit_fix_or_saved_result() {
    use udfora_convert::{ConvertError, recommend_conversion};
    use udfora_core::ConversionMode;
    for width in [4, 6, 24] {
        let workbook = |stored: &str| {
            let rows = format!(
                r#"<row r="1"><c r="A1"><v>2534478</v></c>{}</row>
                   <row r="2"><c r="A2"><f>25+10</f>{stored}</c></row>"#,
                text_cell("B1", "Pay")
            );
            Book::new(vec![sheet(format!(
                r#"<cols><col min="1" max="1" width="{width}" customWidth="1"/></cols>{}"#,
                data(&rows)
            ))])
        };
        let cached = workbook("<v>35</v>");
        let edited = cached.convert();
        let reread = read_udf_bytes(&edited.udf_bytes, &SecurityLimits::default()).unwrap();
        assert_eq!(grid(&reread.document), [["2534478", "Pay"], ["35", ""]]);
        let rec = recommend_conversion(&cached.zip(), None, &Default::default()).unwrap();
        assert_eq!(rec.recommended_mode, ConversionMode::Editable);
        let fresh = workbook("").zip();
        let rec = recommend_conversion(&fresh, None, &Default::default());
        if width < 24 {
            assert!(
                matches!(rec, Err(ConvertError::ValidationFailed(code)) if code == "spreadsheet.print_unverified")
            );
            check_auto_refusal(&fresh, "spreadsheet.print_unverified");
        } else {
            let rec = rec.unwrap();
            if rec.visual_supported {
                assert_eq!(rec.recommended_mode, ConversionMode::VisualPreservation);
            }
        }
    }
}
