mod common;

use udfora_convert::{ConversionOptions, convert_bytes};
use udfora_core::{ConversionMode, SecurityLimits, SourceFormat};
use udfora_document::{Block, Inline, PageOrientation};
use udfora_udf::read_udf_bytes;

#[test]
fn converts_turkish_characters_multiple_fonts_lists_hyperlinks_and_long_paragraphs() {
    let long_turkish = "İstanbul Anadolu Nöbetçi Asliye Hukuk Mahkemesi nezdinde açılan bu sentetik test dilekçesi, \
        Türkçe karakterlerin tamamını (ç, ğ, ı, İ, ö, ş, ü, Ç, Ğ, I, Ö, Ş, Ü) eksiksiz koruma zorunluluğunu doğrular. "
        .repeat(18);

    let numbering_xml = r#"<?xml version="1.0" encoding="UTF-8"?>
<w:numbering xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main">
  <w:abstractNum w:abstractNumId="0">
    <w:lvl w:ilvl="0"><w:numFmt w:val="bullet"/></w:lvl>
  </w:abstractNum>
  <w:abstractNum w:abstractNumId="1">
    <w:lvl w:ilvl="0"><w:numFmt w:val="decimal"/></w:lvl>
  </w:abstractNum>
  <w:num w:numId="1"><w:abstractNumId w:val="0"/></w:num>
  <w:num w:numId="2"><w:abstractNumId w:val="1"/></w:num>
</w:numbering>"#;

    let doc_rels = r#"<?xml version="1.0" encoding="UTF-8"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
  <Relationship Id="rIdLink1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/hyperlink" Target="https://example.invalid/kanun" TargetMode="External"/>
</Relationships>"#;

    let body = format!(
        r#"
    <w:p>
      <w:pPr><w:jc w:val="center"/><w:spacing w:after="240"/></w:pPr>
      <w:r>
        <w:rPr><w:rFonts w:ascii="Times New Roman"/><w:sz w:val="28"/><w:b/><w:color w:val="1E4E79"/></w:rPr>
        <w:t>T.C. SENTETİK MAHKEMESİ BAŞKANLIĞINA</w:t>
      </w:r>
    </w:p>
    <w:p>
      <w:pPr><w:jc w:val="both"/><w:ind w:firstLine="720"/><w:spacing w:line="360" w:lineRule="auto"/></w:pPr>
      <w:r>
        <w:rPr><w:rFonts w:ascii="Arial"/><w:sz w:val="22"/></w:rPr>
        <w:t>{long_turkish}</w:t>
      </w:r>
    </w:p>
    <w:p>
      <w:pPr><w:numPr><w:ilvl w:val="0"/><w:numId w:val="1"/></w:numPr></w:pPr>
      <w:r><w:rPr><w:rFonts w:ascii="Tahoma"/><w:i/></w:rPr><w:t>Madde işareti: Şikâyetçi beyanı</w:t></w:r>
    </w:p>
    <w:p>
      <w:pPr><w:numPr><w:ilvl w:val="0"/><w:numId w:val="2"/></w:numPr></w:pPr>
      <w:r><w:rPr><w:rFonts w:ascii="Courier New"/><w:u w:val="single"/></w:rPr><w:t>Numaralı madde: Öğrenim belgesi</w:t></w:r>
    </w:p>
    <w:p>
      <w:r><w:t xml:space="preserve">Referans bağlantı: </w:t></w:r>
      <w:hyperlink r:id="rIdLink1"><w:r><w:t>Mevzuat Kaydı</w:t></w:r></w:hyperlink>
    </w:p>
    <w:sectPr>
      <w:pgSz w:w="11906" w:h="16838"/>
      <w:pgMar w:top="1440" w:right="1134" w:bottom="1440" w:left="1701" w:header="567" w:footer="567"/>
    </w:sectPr>
    "#
    );

    let docx = common::build_docx(
        &body,
        &[
            ("word/numbering.xml", numbering_xml.as_bytes()),
            ("word/_rels/document.xml.rels", doc_rels.as_bytes()),
        ],
    );

    let res = convert_bytes(&docx, &ConversionOptions::default()).unwrap();
    assert_eq!(res.source_format, SourceFormat::Docx);
    assert!(res.validation.is_structurally_valid());
    let fid = res.validation.fidelity.as_ref().unwrap();
    assert!(fid.acceptable);
    assert!(fid.turkish_chars_preserved);
    assert!(fid.turkish_chars_source > 200);
    assert!(fid.margins_preserved);
    assert!(fid.orientation_preserved);
    // Safe web links are native in UYAP v5.4.20 (`urlLinkData`), so nothing is flattened.
    assert!(
        !res.diagnostics
            .iter()
            .any(|d| d.code == "udf.hyperlink_flattened")
    );
    assert!(
        common::read_content_xml(&res.udf_bytes)
            .contains(r#"urlLinkData="https://example.invalid/kanun""#)
    );

    let roundtrip = read_udf_bytes(&res.udf_bytes, &SecurityLimits::default()).unwrap();
    let text = roundtrip.document.plain_text();
    assert!(text.contains("T.C. SENTETİK MAHKEMESİ BAŞKANLIĞINA"));
    assert!(text.contains("ç, ğ, ı, İ, ö, ş, ü, Ç, Ğ, I, Ö, Ş, Ü"));
    assert!(text.contains("Mevzuat Kaydı"));
    assert!((roundtrip.document.page_layout.margins.left_pt - 85.05).abs() < 0.2);
}

#[test]
fn converts_complex_tables_merged_cells_borders_padding_and_nested_table() {
    let body = r#"
    <w:tbl>
      <w:tblPr>
        <w:tblBorders>
          <w:top w:val="single" w:sz="8" w:color="000000"/>
          <w:left w:val="double" w:sz="6" w:color="1E4E79"/>
          <w:bottom w:val="single" w:sz="8" w:color="000000"/>
          <w:right w:val="dashed" w:sz="6" w:color="000000"/>
          <w:insideH w:val="dotted" w:sz="4" w:color="333333"/>
          <w:insideV w:val="single" w:sz="4" w:color="333333"/>
        </w:tblBorders>
        <w:tblCellMar>
          <w:top w:w="100" w:type="dxa"/>
          <w:left w:w="120" w:type="dxa"/>
          <w:bottom w:w="100" w:type="dxa"/>
          <w:right w:w="120" w:type="dxa"/>
        </w:tblCellMar>
      </w:tblPr>
      <w:tblGrid>
        <w:gridCol w:w="2800"/>
        <w:gridCol w:w="3200"/>
        <w:gridCol w:w="3200"/>
      </w:tblGrid>
      <w:tr>
        <w:trPr><w:tblHeader/></w:trPr>
        <w:tc>
          <w:tcPr><w:gridSpan w:val="3"/><w:shd w:fill="EFECE6"/><w:vAlign w:val="center"/></w:tcPr>
          <w:p><w:r><w:rPr><w:b/></w:rPr><w:t>BİRLEŞTİRİLMİŞ BAŞLIK SATIRI</w:t></w:r></w:p>
        </w:tc>
      </w:tr>
      <w:tr>
        <w:tc>
          <w:tcPr><w:vMerge w:val="restart"/></w:tcPr>
          <w:p><w:r><w:t>Dikey Birleşik</w:t></w:r></w:p>
        </w:tc>
        <w:tc>
          <w:tcPr>
            <w:tcBorders>
              <w:top w:val="thick" w:sz="12" w:color="991B1B"/>
              <w:left w:val="none"/>
              <w:bottom w:val="single" w:sz="4" w:color="000000"/>
              <w:right w:val="none"/>
            </w:tcBorders>
          </w:tcPr>
          <w:p><w:r><w:t>Asimetrik Kenarlık</w:t></w:r></w:p>
        </w:tc>
        <w:tc>
          <w:p><w:r><w:t>İç Tablo:</w:t></w:r></w:p>
          <w:tbl>
            <w:tblPr>
              <w:tblBorders>
                <w:top w:val="single" w:sz="4" w:color="000000"/>
                <w:left w:val="single" w:sz="4" w:color="000000"/>
                <w:bottom w:val="single" w:sz="4" w:color="000000"/>
                <w:right w:val="single" w:sz="4" w:color="000000"/>
              </w:tblBorders>
            </w:tblPr>
            <w:tblGrid><w:gridCol w:w="1400"/><w:gridCol w:w="1400"/></w:tblGrid>
            <w:tr>
              <w:tc><w:p><w:r><w:t>Alt-1</w:t></w:r></w:p></w:tc>
              <w:tc><w:p><w:r><w:t>Alt-2</w:t></w:r></w:p></w:tc>
            </w:tr>
          </w:tbl>
        </w:tc>
      </w:tr>
      <w:tr>
        <w:tc>
          <w:tcPr><w:vMerge/></w:tcPr>
          <w:p/>
        </w:tc>
        <w:tc><w:p><w:r><w:t>Satır 3 Sütun 2</w:t></w:r></w:p></w:tc>
        <w:tc><w:p><w:r><w:t>Satır 3 Sütun 3</w:t></w:r></w:p></w:tc>
      </w:tr>
    </w:tbl>
    <w:sectPr><w:pgSz w:w="11906" w:h="16838"/><w:pgMar w:top="1000" w:right="1000" w:bottom="1000" w:left="1000"/></w:sectPr>
    "#;

    let docx = common::build_docx(body, &[]);
    let res = convert_bytes(&docx, &ConversionOptions::default()).unwrap();
    assert!(res.validation.is_structurally_valid());

    let fid = res.validation.fidelity.as_ref().unwrap();
    assert!(fid.acceptable);
    assert_eq!(fid.source_tables, 2); // outer + nested
    assert_eq!(fid.output_tables, 2); // a vertical merge must not add or remove a table
    assert!(fid.vertical_merges_split);
    assert!(fid.table_borders_preserved);

    // Must explicitly report split vertical merges, cell-padding emulation, asymmetric border, and nested table notices.
    assert!(
        res.diagnostics
            .iter()
            .any(|d| d.code == "udf.vertical_merge_split")
    );
    assert!(
        res.diagnostics
            .iter()
            .any(|d| d.code == "udf.cell_padding_emulated")
    );
    assert!(
        res.diagnostics
            .iter()
            .any(|d| d.code == "udf.nested_table_used")
    );
    assert!(
        res.diagnostics
            .iter()
            .any(|d| d.code == "udf.asymmetric_cell_border_verified")
    );

    let parsed = read_udf_bytes(&res.udf_bytes, &SecurityLimits::default()).unwrap();
    assert!(
        parsed.raw_content_xml.contains(r#"borderSpec="31""#)
            || parsed.raw_content_xml.contains(r#"borderSpec="11""#),
        "expected verified UYAP v5.4.20 borderSpec bits"
    );
    let Block::Table(outer) = &parsed.document.body[0] else {
        panic!("expected outer table");
    };
    assert_eq!(outer.rows[0].cells[0].col_span, 3);
    assert!(outer.has_nested_tables());
}

#[test]
fn converts_small_and_large_images_with_automatic_proportional_fitting() {
    let small_png = common::make_synthetic_png(64, 32, 30, 78, 121);
    let large_jpg = common::make_synthetic_jpeg(1200, 900);

    let rels = r#"<?xml version="1.0" encoding="UTF-8"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
  <Relationship Id="rIdSmall" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/image" Target="media/small.png"/>
  <Relationship Id="rIdLarge" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/image" Target="media/large.jpg"/>
</Relationships>"#;

    // 1 pt = 12700 EMU.
    // Small: 64x32 pt (812800 x 406400 EMU)
    // Large: 900x675 pt (11430000 x 8572500 EMU) — intentionally wider than A4 printable width (~495 pt)!
    let body = r#"
    <w:p>
      <w:r><w:t>Küçük görsel:</w:t></w:r>
      <w:r>
        <w:drawing>
          <wp:inline>
            <wp:extent cx="812800" cy="406400"/>
            <wp:docPr id="1" name="small"/>
            <a:graphic><a:graphicData><pic:pic><pic:blipFill><a:blip r:embed="rIdSmall"/></pic:blipFill></pic:pic></a:graphicData></a:graphic>
          </wp:inline>
        </w:drawing>
      </w:r>
    </w:p>
    <w:p>
      <w:r><w:t>Büyük görsel:</w:t></w:r>
      <w:r>
        <w:drawing>
          <wp:inline>
            <wp:extent cx="11430000" cy="8572500"/>
            <wp:docPr id="2" name="large"/>
            <a:graphic><a:graphicData><pic:pic><pic:blipFill><a:blip r:embed="rIdLarge"/></pic:blipFill></pic:pic></a:graphicData></a:graphic>
          </wp:inline>
        </w:drawing>
      </w:r>
    </w:p>
    <w:sectPr><w:pgSz w:w="11906" w:h="16838"/><w:pgMar w:top="1000" w:right="1000" w:bottom="1000" w:left="1000"/></w:sectPr>
    "#;

    let docx = common::build_docx(
        body,
        &[
            ("word/_rels/document.xml.rels", rels.as_bytes()),
            ("word/media/small.png", &small_png),
            ("word/media/large.jpg", &large_jpg),
        ],
    );

    let res = convert_bytes(&docx, &ConversionOptions::default()).unwrap();
    assert!(res.validation.is_structurally_valid());
    let fid = res.validation.fidelity.as_ref().unwrap();
    assert_eq!(fid.source_images, 2);
    assert_eq!(fid.output_images, 2);
    assert!(!fid.potential_overflow_detected);
    assert!(
        res.diagnostics
            .iter()
            .any(|d| d.code == "udf.image_scaled_to_page")
    );

    let parsed = read_udf_bytes(&res.udf_bytes, &SecurityLimits::default()).unwrap();
    let printable_w = parsed.document.page_layout.printable_width_pt();

    // Small image preserved at exact 64x32 pt; large image proportionally scaled to fit printable width!
    let Block::Paragraph(p0) = &parsed.document.body[0] else {
        panic!("expected paragraph 0");
    };
    let Some(Inline::Image(img_small)) = p0.inlines.iter().find(|i| matches!(i, Inline::Image(_)))
    else {
        panic!("missing small image");
    };
    assert!((img_small.width_pt - 64.0).abs() < 0.5);
    assert!((img_small.height_pt - 32.0).abs() < 0.5);

    let Block::Paragraph(p1) = &parsed.document.body[1] else {
        panic!("expected paragraph 1");
    };
    let Some(Inline::Image(img_large)) = p1.inlines.iter().find(|i| matches!(i, Inline::Image(_)))
    else {
        panic!("missing large image");
    };
    assert!(img_large.width_pt <= printable_w + 0.5);
    let aspect = img_large.width_pt / img_large.height_pt;
    assert!((aspect - (900.0 / 675.0)).abs() < 0.02);
}

#[test]
fn converts_headers_footers_landscape_margins_multipage_table_and_explicit_page_breaks() {
    let header_xml = r#"<?xml version="1.0" encoding="UTF-8"?>
<w:hdr xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main">
  <w:p><w:r><w:t>ÜST BİLGİ — SENTETİK DOSYA NO: 2026/001</w:t></w:r></w:p>
</w:hdr>"#;

    let footer_xml = r#"<?xml version="1.0" encoding="UTF-8"?>
<w:ftr xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main">
  <w:p><w:r><w:t>ALT BİLGİ — GİZLİ SENTETİK ÖRNEK</w:t></w:r></w:p>
</w:ftr>"#;

    let rels = r#"<?xml version="1.0" encoding="UTF-8"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
  <Relationship Id="rIdHdr" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/header" Target="header1.xml"/>
  <Relationship Id="rIdFtr" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/footer" Target="footer1.xml"/>
</Relationships>"#;

    // 55-row multi-page table + explicit page breaks + Landscape A4
    let mut rows_xml = String::new();
    for i in 1..=55 {
        rows_xml.push_str(&format!(
            "<w:tr><w:tc><w:p><w:r><w:t>Satır {i}</w:t></w:r></w:p></w:tc>\
             <w:tc><w:p><w:r><w:t>Açıklama öğesi #{i}</w:t></w:r></w:p></w:tc></w:tr>"
        ));
    }

    let body = format!(
        r#"
    <w:p><w:r><w:t>Sayfa 1 başlangıcı</w:t></w:r><w:r><w:br w:type="page"/></w:r></w:p>
    <w:p><w:pPr><w:pageBreakBefore/></w:pPr><w:r><w:t>Sayfa 3 — Çok sayfalı tablo</w:t></w:r></w:p>
    <w:tbl>
      <w:tblPr>
        <w:tblBorders>
          <w:top w:val="single" w:sz="4" w:color="000000"/>
          <w:left w:val="single" w:sz="4" w:color="000000"/>
          <w:bottom w:val="single" w:sz="4" w:color="000000"/>
          <w:right w:val="single" w:sz="4" w:color="000000"/>
          <w:insideH w:val="single" w:sz="4" w:color="000000"/>
          <w:insideV w:val="single" w:sz="4" w:color="000000"/>
        </w:tblBorders>
      </w:tblPr>
      <w:tblGrid><w:gridCol w:w="3000"/><w:gridCol w:w="9000"/></w:tblGrid>
      {rows_xml}
    </w:tbl>
    <w:sectPr>
      <w:headerReference w:type="default" r:id="rIdHdr"/>
      <w:footerReference w:type="default" r:id="rIdFtr"/>
      <w:pgSz w:w="16838" w:h="11906" w:orient="landscape"/>
      <w:pgMar w:top="720" w:right="840" w:bottom="720" w:left="960" w:header="400" w:footer="400"/>
    </w:sectPr>
    "#
    );

    let docx = common::build_docx(
        &body,
        &[
            ("word/_rels/document.xml.rels", rels.as_bytes()),
            ("word/header1.xml", header_xml.as_bytes()),
            ("word/footer1.xml", footer_xml.as_bytes()),
        ],
    );

    let res = convert_bytes(&docx, &ConversionOptions::default()).unwrap();
    assert!(res.validation.is_structurally_valid());
    let fid = res.validation.fidelity.as_ref().unwrap();
    assert!(fid.acceptable);
    assert_eq!(fid.output_table_rows, 55);
    assert!(fid.orientation_preserved);
    assert!(fid.margins_preserved);
    assert!(
        res.diagnostics
            .iter()
            .any(|d| d.code == "analyze.multipage_table")
    );

    let parsed = read_udf_bytes(&res.udf_bytes, &SecurityLimits::default()).unwrap();
    assert_eq!(
        parsed.document.page_layout.orientation,
        PageOrientation::Landscape
    );
    assert_eq!(parsed.document.headers.len(), 1);
    assert_eq!(parsed.document.footers.len(), 1);
    assert!(parsed.inspection.stats.page_breaks >= 2);
    assert!(parsed.document.full_plain_text().contains("ÜST BİLGİ"));
    assert!(parsed.document.full_plain_text().contains("ALT BİLGİ"));
    assert!(parsed.document.plain_text().contains("Satır 55"));
}

#[test]
fn docx_visual_mode_renders_via_libreoffice_or_fails_explicitly() {
    let docx = common::build_docx(
        "<w:p><w:r><w:t>Görsel koruma sentetik testi — İSTANBUL</w:t></w:r></w:p>",
        &[],
    );
    let opts = ConversionOptions {
        mode: ConversionMode::VisualPreservation,
        visual_dpi: 120,
        ..Default::default()
    };
    match convert_bytes(&docx, &opts) {
        Ok(res) => {
            assert_eq!(res.source_format, SourceFormat::Docx);
            assert!(res.validation.is_conversion_acceptable());
            assert_eq!(res.source_stats.images, 1);
            assert!(
                res.diagnostics
                    .iter()
                    .any(|d| d.code == "docx.visual_via_libreoffice")
            );
            assert!(
                res.diagnostics
                    .iter()
                    .any(|d| d.code == "visual_mode.editability_lost")
            );
            assert!(
                res.diagnostics
                    .iter()
                    .any(|d| d.code == "visual_mode.uyap_unverified")
            );
        }
        Err(udfora_convert::ConvertError::LocalRendererUnavailable(_)) => {
            // Host lacks LibreOffice; explicit failure (no silent fallback to editable mode).
        }
        Err(other) => panic!("unexpected error for DOCX visual mode: {other:?}"),
    }
}
