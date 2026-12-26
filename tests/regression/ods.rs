use super::{ODS, Package, cell, row, sheet};

#[test]
fn audit_ods_without_a_stored_formula_result_is_not_a_blank_cell() {
    for value in ["", r#"office:value-type="float""#] {
        let formula = format!(r#"<table:table-cell table:formula="of:=25+10" {value}/>"#);
        let sample = Package::body(sheet("Bir", "", &row(&[&cell("Toplam"), &formula])));
        let result = sample.convert(ODS);
        assert!(result.ensure_writable(false).is_err());
        assert!(
            result
                .diagnostics
                .iter()
                .any(|d| d.code == "ods.formula_without_value")
        );
        let rec =
            udfora_convert::recommend_conversion(&sample.build(ODS), None, &Default::default());
        assert!(
            matches!(rec, Err(udfora_convert::ConvertError::ValidationFailed(code)) if code == "spreadsheet.print_unverified")
        );
    }
    let stored = r#"<table:table-cell table:formula="of:=25+10" office:value-type="float" office:value="35"/>"#;
    let sample = Package::body(sheet("Bir", "", &row(&[&cell("Toplam"), stored])));
    let result = sample.convert(ODS);
    assert!(result.is_acceptable());
    assert!(result.intermediate_document.plain_text().contains("35"));
}

#[test]
fn audit_ods_discloses_spanning_an_empty_neighbour_to_fit_a_title() {
    let title = "T.C. SENTETİK İŞ MAHKEMESİ GİDER AVANSI HESAP TABLOSU";
    let sample = Package::body(sheet(
        "Bir",
        "",
        &row(&[&cell(title), "<table:table-cell/>", &cell("son")]),
    ));
    let result = sample.convert(ODS);
    assert!(
        result
            .diagnostics
            .iter()
            .any(|d| d.code == "ods.overflow_as_span")
    );
    assert!(result.intermediate_document.plain_text().contains(title));
    assert!(result.intermediate_document.plain_text().contains("son"));
}
