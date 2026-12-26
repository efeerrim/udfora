mod common;

use std::path::Path;

use udfora_convert::{ConversionOptions, convert_bytes};
use udfora_core::SecurityLimits;
use udfora_udf::read_udf_bytes;

#[test]
fn golden_turkish_legal_petition_is_deterministic_and_matches_snapshot() {
    let body = r#"
    <w:p>
      <w:pPr><w:jc w:val="center"/></w:pPr>
      <w:r><w:rPr><w:rFonts w:ascii="Times New Roman"/><w:sz w:val="24"/><w:b/></w:rPr><w:t>T.C. SENTETİK HUKUK MAHKEMESİ</w:t></w:r>
    </w:p>
    <w:p>
      <w:r><w:rPr><w:rFonts w:ascii="Times New Roman"/><w:sz w:val="24"/></w:rPr><w:t>Davacı: Örnek Şahıs (İğdır / Şanlıurfa / Çanakkale)</w:t></w:r>
    </w:p>
    <w:sectPr>
      <w:pgSz w:w="11906" w:h="16838"/>
      <w:pgMar w:top="850" w:right="850" w:bottom="850" w:left="1134" w:header="400" w:footer="400"/>
    </w:sectPr>
    "#;
    let docx = common::build_docx(body, &[]);

    let r1 = convert_bytes(&docx, &ConversionOptions::default()).unwrap();
    let r2 = convert_bytes(&docx, &ConversionOptions::default()).unwrap();
    assert_eq!(
        r1.udf_bytes, r2.udf_bytes,
        "UDF archive serialization must be byte-for-byte deterministic"
    );

    let parsed = read_udf_bytes(&r1.udf_bytes, &SecurityLimits::default()).unwrap();
    let golden_path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/golden/turkish_legal_petition.content.xml");
    let expected = std::fs::read_to_string(&golden_path).unwrap_or_else(|e| {
        panic!("missing golden snapshot at {}: {e}", golden_path.display());
    });
    assert_eq!(parsed.raw_content_xml.trim(), expected.trim());
}

#[test]
fn regression_cdata_closing_delimiter_and_vmerge_stray_text_preserved() {
    // Regression 1: literal `]]>` inside paragraph text must not corrupt XML CDATA.
    // Regression 2: stray text inside a vMerge continuation cell must not be silently dropped.
    let body = r#"
    <w:p><w:r><w:t>Özel ifade: a]]&gt;b ve İSTANBUL</w:t></w:r></w:p>
    <w:tbl>
      <w:tblGrid><w:gridCol w:w="4000"/><w:gridCol w:w="4000"/></w:tblGrid>
      <w:tr>
        <w:tc><w:tcPr><w:vMerge w:val="restart"/></w:tcPr><w:p><w:r><w:t>Üst</w:t></w:r></w:p></w:tc>
        <w:tc><w:p><w:r><w:t>Sağ-1</w:t></w:r></w:p></w:tc>
      </w:tr>
      <w:tr>
        <w:tc><w:tcPr><w:vMerge/></w:tcPr><w:p><w:r><w:t>Devam-Metni</w:t></w:r></w:p></w:tc>
        <w:tc><w:p><w:r><w:t>Sağ-2</w:t></w:r></w:p></w:tc>
      </w:tr>
    </w:tbl>
    "#;

    let docx = common::build_docx(body, &[]);
    let res = convert_bytes(&docx, &ConversionOptions::default()).unwrap();
    assert!(res.validation.is_structurally_valid());

    let parsed = read_udf_bytes(&res.udf_bytes, &SecurityLimits::default()).unwrap();
    let text = parsed.document.plain_text();
    assert!(text.contains("Özel ifade: a]]>b ve İSTANBUL"));
    assert!(text.contains("Devam-Metni"));
    // Regression 3: parsed <w:tcPr> inside table cells must never trigger false unsupported-block warnings.
    assert!(
        !res.diagnostics
            .iter()
            .any(|d| d.code == "docx.unsupported_block" && d.message_en.contains("<tcPr>")),
        "spurious <tcPr> unsupported_block warning emitted: {:?}",
        res.diagnostics
    );
}
