mod common;

use std::io::Cursor;

use udfora_convert::{ConversionOptions, ConvertError, convert_bytes, convert_file};
use udfora_core::{ConversionMode, SecurityLimits};
use udfora_document::{Block, Inline};
use udfora_udf::read_udf_bytes;

fn make_rgba_png(w: u32, h: u32, rgba: [u8; 4]) -> Vec<u8> {
    let img = image::RgbaImage::from_pixel(w, h, image::Rgba(rgba));
    let mut buf = Cursor::new(Vec::new());
    img.write_to(&mut buf, image::ImageFormat::Png).unwrap();
    buf.into_inner()
}

fn make_quadrant_png(w: u32, h: u32) -> Vec<u8> {
    let mut img = image::RgbaImage::new(w, h);
    for (x, y, px) in img.enumerate_pixels_mut() {
        *px = match (x < w / 2, y < h / 2) {
            (true, true) => image::Rgba([255, 0, 0, 255]),
            (false, true) => image::Rgba([0, 255, 0, 255]),
            (true, false) => image::Rgba([0, 0, 255, 255]),
            (false, false) => image::Rgba([255, 255, 0, 128]),
        };
    }
    let mut buf = Cursor::new(Vec::new());
    img.write_to(&mut buf, image::ImageFormat::Png).unwrap();
    buf.into_inner()
}

#[test]
fn defect1_table_grid_style_and_border_spec_31_and_int_column_spans() {
    // Table relies on w:tblStyle="TableGrid" with NO direct w:tblBorders.
    // Phase 01 silently dropped all borders; Phase 02 resolves TableGrid -> borderSpec="31"
    // and emits strictly integer columnSpans (no floats that crash UYAP Editor v5.4.20).
    let body = r#"
    <w:tbl>
      <w:tblPr>
        <w:tblStyle w:val="TableGrid"/>
      </w:tblPr>
      <w:tblGrid><w:gridCol w:w="3000"/><w:gridCol w:w="5000"/></w:tblGrid>
      <w:tr>
        <w:tc><w:p><w:r><w:t>Başlık A</w:t></w:r></w:p></w:tc>
        <w:tc><w:p><w:r><w:t>Başlık B</w:t></w:r></w:p></w:tc>
      </w:tr>
      <w:tr>
        <w:tc>
          <w:tcPr>
            <w:tcBorders>
              <w:top w:val="double" w:sz="6" w:color="000000"/>
              <w:bottom w:val="single" w:sz="6" w:color="000000"/>
              <w:left w:val="none"/>
              <w:right w:val="none"/>
            </w:tcBorders>
          </w:tcPr>
          <w:p><w:r><w:t>Yalnız üst-alt</w:t></w:r></w:p>
        </w:tc>
        <w:tc><w:p><w:r><w:t>Tam çerçeve</w:t></w:r></w:p></w:tc>
      </w:tr>
    </w:tbl>
    "#;
    let docx = common::build_docx(body, &[]);
    let res = convert_bytes(&docx, &ConversionOptions::default()).unwrap();
    assert!(res.validation.is_conversion_acceptable());

    let parsed = read_udf_bytes(&res.udf_bytes, &SecurityLimits::default()).unwrap();
    let xml = &parsed.raw_content_xml;
    assert!(
        xml.contains(r#"borderSpec="31""#),
        "all-4-sides border must encode borderSpec=31 (not 15)"
    );
    assert!(
        xml.contains(r#"borderSpec="11""#),
        "top+bottom border must encode borderSpec=11 (1+2+8)"
    );
    assert!(
        !xml.contains("borderStyle-double"),
        "UYAP v5.4.20 has no borderStyle-double; must map to borderStyle-plain"
    );
    assert!(
        res.diagnostics
            .iter()
            .any(|d| d.code == "udf.double_border_mapped_to_plain")
    );
    // Verify columnSpans contains integer numbers only (no decimal point).
    let cs_pos = xml.find("columnSpans=\"").expect("columnSpans missing");
    let rest = &xml[cs_pos + 13..];
    let cs_val = &rest[..rest.find('"').unwrap()];
    assert!(
        !cs_val.contains('.'),
        "columnSpans must be integer-only to avoid UYAP v5.4.20 NPE, got '{cs_val}'"
    );
}

#[test]
fn defect2_rowspan_sdt_alternate_content_footnotes_and_textbox_preserved() {
    let footnotes = r#"<?xml version="1.0" encoding="UTF-8"?>
<w:footnotes xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main">
  <w:footnote w:type="separator" w:id="-1"><w:p/></w:footnote>
  <w:footnote w:id="1">
    <w:p><w:r><w:t>Yargıtay 3. HD, E. 2026/100 K. 2026/250 sayılı içtihadı.</w:t></w:r></w:p>
  </w:footnote>
</w:footnotes>"#;

    let body = r#"
    <mc:AlternateContent xmlns:mc="http://schemas.openxmlformats.org/markup-compatibility/2006">
      <mc:Choice Requires="wps"><w:p><w:r><w:t>SEÇİLEN-DAL</w:t></w:r></w:p></mc:Choice>
      <mc:Fallback><w:p><w:r><w:t>YEDEK-DAL-DUPLİKE-OLMAMALI</w:t></w:r></w:p></mc:Fallback>
    </mc:AlternateContent>
    <w:sdt>
      <w:sdtContent>
        <w:p><w:r><w:t>SDT-İÇERİK-KORUNDU</w:t></w:r><w:r><w:footnoteReference w:id="1"/></w:r></w:p>
        <w:tbl>
          <w:tblPr><w:tblStyle w:val="TableGrid"/></w:tblPr>
          <w:tblGrid><w:gridCol w:w="3000"/><w:gridCol w:w="3000"/></w:tblGrid>
          <w:tr>
            <w:tc><w:tcPr><w:vMerge w:val="restart"/></w:tcPr><w:p><w:r><w:t>Birleşik Başlık</w:t></w:r></w:p></w:tc>
            <w:tc><w:p><w:r><w:t>Alt-Üst</w:t></w:r></w:p></w:tc>
          </w:tr>
          <w:tr>
            <w:tc><w:tcPr><w:vMerge/></w:tcPr><w:p/></w:tc>
            <w:tc><w:p><w:r><w:t>Alt-Aşağı</w:t></w:r></w:p></w:tc>
          </w:tr>
        </w:tbl>
      </w:sdtContent>
    </w:sdt>
    <w:p>
      <w:r>
        <w:drawing>
          <wp:inline>
            <wp:extent cx="1000" cy="1000"/>
            <w:txbxContent><w:p><w:r><w:t>METİN-KUTUSU-İÇERİĞİ</w:t></w:r></w:p></w:txbxContent>
          </wp:inline>
        </w:drawing>
      </w:r>
    </w:p>
    "#;

    let docx = common::build_docx(body, &[("word/footnotes.xml", footnotes.as_bytes())]);
    let res = convert_bytes(&docx, &ConversionOptions::default()).unwrap();
    assert!(res.validation.is_conversion_acceptable());

    let parsed = read_udf_bytes(&res.udf_bytes, &SecurityLimits::default()).unwrap();
    let text = parsed.document.full_plain_text();
    assert!(text.contains("SEÇİLEN-DAL"));
    assert!(!text.contains("YEDEK-DAL-DUPLİKE-OLMAMALI"));
    assert!(text.contains("SDT-İÇERİK-KORUNDU"));
    assert!(text.contains("Birleşik Başlık"));
    assert!(text.contains("Alt-Üst"));
    assert!(text.contains("Alt-Aşağı"));
    assert!(text.contains("METİN-KUTUSU-İÇERİĞİ"));
    assert!(text.contains("Yargıtay 3. HD"));
    assert!(
        res.diagnostics
            .iter()
            .any(|d| d.code == "docx.footnotes_appended")
    );
    assert!(
        res.diagnostics
            .iter()
            .any(|d| d.code == "docx.textbox_flattened")
    );
    assert!(
        res.diagnostics
            .iter()
            .any(|d| d.code == "udf.vertical_merge_split")
    );
}

#[test]
fn defect3_table_cells_enforce_minimum_paragraph_indent_padding() {
    // Table with NO w:tblCellMar / w:tcMar: writer must still inject LeftIndent/RightIndent/SpaceAbove/SpaceBelow.
    let body = r#"
    <w:tbl>
      <w:tblPr><w:tblStyle w:val="TableGrid"/></w:tblPr>
      <w:tblGrid><w:gridCol w:w="4000"/><w:gridCol w:w="4000"/></w:tblGrid>
      <w:tr>
        <w:tc><w:p><w:r><w:t>Kenara yapışmaz</w:t></w:r></w:p></w:tc>
        <w:tc><w:p><w:r><w:t>Boşluklu hücre</w:t></w:r></w:p></w:tc>
      </w:tr>
    </w:tbl>
    "#;
    let docx = common::build_docx(body, &[]);
    let res = convert_bytes(&docx, &ConversionOptions::default()).unwrap();
    let parsed = read_udf_bytes(&res.udf_bytes, &SecurityLimits::default()).unwrap();
    let Block::Table(tbl) = &parsed.document.body[0] else {
        panic!("expected table");
    };
    let Block::Paragraph(p) = &tbl.rows[0].cells[0].blocks[0] else {
        panic!("expected cell paragraph");
    };
    assert!(p.style.left_indent_pt.unwrap_or(0.0) >= 3.0);
    assert!(p.style.right_indent_pt.unwrap_or(0.0) >= 2.0);
    assert!(p.style.space_above_or_before() >= 2.0);
    assert!(p.style.space_after_pt.unwrap_or(0.0) >= 2.0);
}

trait SpaceCompat {
    fn space_above_or_before(&self) -> f64;
}
impl SpaceCompat for udfora_document::ParagraphStyle {
    fn space_above_or_before(&self) -> f64 {
        self.space_before_pt.unwrap_or(0.0)
    }
}

#[test]
fn defect4_cropped_rotated_transparent_and_cell_images_fit_cleanly() {
    let quad_png = make_quadrant_png(80, 40);
    let alpha_png = make_rgba_png(32, 32, [30, 78, 121, 140]);
    let rels = r#"<?xml version="1.0" encoding="UTF-8"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
  <Relationship Id="rQuad" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/image" Target="media/quad.png"/>
  <Relationship Id="rAlpha" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/image" Target="media/alpha.png"/>
</Relationships>"#;

    // 1) Cropped 50% right + rotated 90° => swapped aspect ratio (width < height)
    // 2) Transparent PNG placed inside a narrow 100pt table cell (extent 240pt) => must scale down to cell width!
    let body = r#"
    <w:p>
      <w:r>
        <w:drawing>
          <wp:inline>
            <wp:extent cx="1016000" cy="508000"/>
            <a:graphic><a:graphicData><pic:pic>
              <pic:blipFill>
                <a:blip r:embed="rQuad"/>
                <a:srcRect l="0" t="0" r="50000" b="0"/>
              </pic:blipFill>
              <pic:spPr><a:xfrm rot="5400000"/></pic:spPr>
            </pic:pic></a:graphicData></a:graphic>
          </wp:inline>
        </w:drawing>
      </w:r>
    </w:p>
    <w:tbl>
      <w:tblPr><w:tblStyle w:val="TableGrid"/></w:tblPr>
      <w:tblGrid><w:gridCol w:w="2000"/><w:gridCol w:w="6000"/></w:tblGrid>
      <w:tr>
        <w:tc>
          <w:p><w:r>
            <w:drawing>
              <wp:inline>
                <wp:extent cx="3048000" cy="3048000"/>
                <a:graphic><a:graphicData><pic:pic>
                  <pic:blipFill><a:blip r:embed="rAlpha"/></pic:blipFill>
                </pic:pic></a:graphicData></a:graphic>
              </wp:inline>
            </w:drawing>
          </w:r></w:p>
        </w:tc>
        <w:tc><w:p><w:r><w:t>Hücre içi şeffaf PNG</w:t></w:r></w:p></w:tc>
      </w:tr>
    </w:tbl>
    "#;

    let docx = common::build_docx(
        body,
        &[
            ("word/_rels/document.xml.rels", rels.as_bytes()),
            ("word/media/quad.png", &quad_png),
            ("word/media/alpha.png", &alpha_png),
        ],
    );
    let res = convert_bytes(&docx, &ConversionOptions::default()).unwrap();
    assert!(res.validation.is_conversion_acceptable());

    let parsed = read_udf_bytes(&res.udf_bytes, &SecurityLimits::default()).unwrap();
    let Block::Paragraph(p0) = &parsed.document.body[0] else {
        panic!("expected p0");
    };
    let Some(Inline::Image(img0)) = p0.inlines.iter().find(|i| matches!(i, Inline::Image(_)))
    else {
        panic!("missing rotated image");
    };
    // 80x40 cropped 50% right -> 40x40, rotated 90 deg -> swapped display dimensions (40x80 pt)
    assert!(img0.height_pt > img0.width_pt);

    let Block::Table(tbl) = &parsed.document.body[1] else {
        panic!("expected table");
    };
    let Block::Paragraph(cp) = &tbl.rows[0].cells[0].blocks[0] else {
        panic!("expected cell para");
    };
    let Some(Inline::Image(cell_img)) = cp.inlines.iter().find(|i| matches!(i, Inline::Image(_)))
    else {
        panic!("missing cell image");
    };
    assert!(
        cell_img.width_pt <= 100.0,
        "cell image ({:.1} pt) must be scaled inside 100 pt column",
        cell_img.width_pt
    );
    assert!(
        res.diagnostics
            .iter()
            .any(|d| d.code == "udf.image_scaled_to_page")
    );
}

#[test]
fn fail_closed_blocks_missing_media_docx_unless_allow_degraded() {
    let rels = r#"<?xml version="1.0" encoding="UTF-8"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
  <Relationship Id="rMissing" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/image" Target="media/does_not_exist.png"/>
</Relationships>"#;
    let body = r#"
    <w:p>
      <w:r><w:t>Eksik görselli belge</w:t></w:r>
      <w:r><w:drawing><wp:inline><wp:extent cx="635000" cy="635000"/>
        <a:graphic><a:graphicData><pic:pic><pic:blipFill><a:blip r:embed="rMissing"/></pic:blipFill></pic:pic></a:graphicData></a:graphic>
      </wp:inline></w:drawing></w:r>
    </w:p>"#;
    let docx = common::build_docx(body, &[("word/_rels/document.xml.rels", rels.as_bytes())]);

    let dir = tempfile::tempdir().unwrap();
    let in_path = dir.path().join("broken_img.docx");
    let out_path = dir.path().join("broken_img.udf");
    std::fs::write(&in_path, &docx).unwrap();

    let err = convert_file(&in_path, Some(&out_path), &ConversionOptions::default()).unwrap_err();
    assert!(matches!(err, ConvertError::ValidationFailed(_)));
    assert!(
        !out_path.exists(),
        "fail-closed must NOT persist broken UDF archive"
    );
}

#[test]
fn synthetic_medical_report_sanitizes_non_bmp_emoji_and_preserves_page_number_footer() {
    let rels = r#"<?xml version="1.0" encoding="UTF-8"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
  <Relationship Id="rFtr" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/footer" Target="footer1.xml"/>
</Relationships>"#;
    let footer = r#"<?xml version="1.0" encoding="UTF-8"?>
<w:ftr xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main">
  <w:p>
    <w:r><w:t xml:space="preserve">Sayfa </w:t></w:r>
    <w:r><w:fldChar w:fldCharType="begin"/></w:r>
    <w:r><w:instrText xml:space="preserve"> PAGE </w:instrText></w:r>
    <w:r><w:fldChar w:fldCharType="separate"/></w:r>
    <w:r><w:t>1</w:t></w:r>
    <w:r><w:fldChar w:fldCharType="end"/></w:r>
  </w:p>
</w:ftr>"#;
    let body = r#"
    <w:p><w:r><w:t>T.C. SENTETİK HASTANESİ — Biyokimya Sonuç Raporu 📋</w:t></w:r></w:p>
    <w:tbl>
      <w:tblPr><w:tblStyle w:val="TableGrid"/></w:tblPr>
      <w:tblGrid><w:gridCol w:w="3000"/><w:gridCol w:w="2500"/><w:gridCol w:w="3000"/></w:tblGrid>
      <w:tr>
        <w:tc><w:p><w:r><w:t>Tetkik</w:t></w:r></w:p></w:tc>
        <w:tc><w:p><w:r><w:t>Sonuç</w:t></w:r></w:p></w:tc>
        <w:tc><w:p><w:r><w:t>Referans</w:t></w:r></w:p></w:tc>
      </w:tr>
      <w:tr>
        <w:tc><w:p><w:r><w:t>Glukoz (Açlık)</w:t></w:r></w:p></w:tc>
        <w:tc><w:p><w:r><w:t>92 mg/dL</w:t></w:r></w:p></w:tc>
        <w:tc><w:p><w:r><w:t>70–105 mg/dL</w:t></w:r></w:p></w:tc>
      </w:tr>
    </w:tbl>
    <w:sectPr>
      <w:footerReference w:type="default" r:id="rFtr"/>
      <w:pgSz w:w="11906" w:h="16838"/>
      <w:pgMar w:top="850" w:right="850" w:bottom="850" w:left="1134" w:header="400" w:footer="400"/>
    </w:sectPr>
    "#;
    let docx = common::build_docx(
        body,
        &[
            ("word/_rels/document.xml.rels", rels.as_bytes()),
            ("word/footer1.xml", footer.as_bytes()),
        ],
    );
    let res = convert_bytes(&docx, &ConversionOptions::default()).unwrap();
    let parsed = read_udf_bytes(&res.udf_bytes, &SecurityLimits::default()).unwrap();
    // UYAP v5.4.20 cannot open a file with this character: its Turkish name takes its place.
    assert!(!parsed.raw_content_xml.contains('📋'));
    assert!(parsed.raw_content_xml.contains("Sonuç Raporu [pano]"));
    assert!(
        res.diagnostics
            .iter()
            .any(|d| d.code == "udf.non_bmp_chars_transcribed")
    );
    assert!(res.validation.is_conversion_acceptable());
    // Footer page number field mapped to official UYAP pageNumber-spec attribute!
    assert!(
        parsed
            .raw_content_xml
            .contains(r#"pageNumber-spec="BSP32_40""#)
    );
    assert!(!parsed.document.full_plain_text().contains("PAGE"));
}

#[test]
fn pdf_tabular_heuristic_and_corrupted_pdf_diagnostics() {
    // Realistic multi-column / bordered PDF with two columns sharing Y baselines and table cell rects.
    let stream = "\
0 0 0 RG 0.5 w 50 750 200 20 re S\n\
50 730 200 20 re S\n\
BT /F1 11 Tf\n\
1 0 0 1 56 756 Tm (Kalem) Tj\n\
1 0 0 1 210 756 Tm (Tutar) Tj\n\
1 0 0 1 56 736 Tm (Bilirkisi) Tj\n\
1 0 0 1 210 736 Tm (1200 TL) Tj\n\
ET\n";
    let mut pdf = Vec::new();
    let mut offsets = vec![0usize];
    pdf.extend_from_slice(b"%PDF-1.4\n");
    offsets.push(pdf.len());
    pdf.extend_from_slice(b"1 0 obj\n<< /Type /Catalog /Pages 2 0 R >>\nendobj\n");
    offsets.push(pdf.len());
    pdf.extend_from_slice(b"2 0 obj\n<< /Type /Pages /Kids [4 0 R] /Count 1 >>\nendobj\n");
    offsets.push(pdf.len());
    pdf.extend_from_slice(b"3 0 obj\n<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica /Encoding /WinAnsiEncoding >>\nendobj\n");
    offsets.push(pdf.len());
    pdf.extend_from_slice(b"4 0 obj\n<< /Type /Page /Parent 2 0 R /MediaBox [0 0 595.28 841.89] /Resources << /Font << /F1 3 0 R >> >> /Contents 5 0 R >>\nendobj\n");
    offsets.push(pdf.len());
    pdf.extend_from_slice(
        format!(
            "5 0 obj\n<< /Length {} >>\nstream\n{stream}endstream\nendobj\n",
            stream.len()
        )
        .as_bytes(),
    );
    let xref_off = pdf.len();
    pdf.extend_from_slice(format!("xref\n0 {}\n0000000000 65535 f \n", offsets.len()).as_bytes());
    for off in &offsets[1..] {
        pdf.extend_from_slice(format!("{off:010} 00000 n \n").as_bytes());
    }
    pdf.extend_from_slice(
        format!(
            "trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{xref_off}\n%%EOF\n",
            offsets.len()
        )
        .as_bytes(),
    );

    let res = convert_bytes(
        &pdf,
        &ConversionOptions {
            mode: ConversionMode::Editable,
            ..Default::default()
        },
    )
    .unwrap();
    assert!(
        res.diagnostics
            .iter()
            .any(|d| d.code == "pdf.table_or_column_layout_unreconstructed"),
        "expected tabular heuristic diagnostic, got: {:?}",
        res.diagnostics
    );

    // Ensure truncated PDF fails cleanly.
    pdf.truncate(40);
    assert!(convert_bytes(&pdf, &ConversionOptions::default()).is_err());

    let corrupt = b"%PDF-1.4\n1 0 obj\n<< /broken";
    assert!(convert_bytes(corrupt, &ConversionOptions::default()).is_err());
}
