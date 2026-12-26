//! D16 page flow. The real editor silently substituted 12 pt for decimal sizes
//! and expanded a narrow grid across the printable area. A read-back alone
//! faithfully returned those attributes and missed both changes.

use super::{attribute, codes, convert, read, read_content_xml, tags, text};
use udfora_core::{ConversionMode, DiagnosticSeverity};
use udfora_document::{Block, Document, Inline};

#[test]
fn zip_attributes_are_platform_independent_even_when_the_xml_is_identical() {
    let result = convert("<w:p><w:r><w:t>İş 12,40</w:t></w:r></w:p>", &[]);
    result.ensure_writable(false).unwrap();
    let bytes = &result.udf_bytes;
    // The writer uses standard, comment-free, non-ZIP64 archives for this case.
    let eocd = &bytes[bytes.len() - 22..];
    assert_eq!(&eocd[..4], b"PK\x05\x06");
    let central = u32::from_le_bytes(eocd[16..20].try_into().unwrap()) as usize;
    assert_eq!(&bytes[central..central + 4], b"PK\x01\x02");
    assert_eq!(
        bytes[central + 5],
        3,
        "same file attribute convention on Windows, Linux and macOS"
    );
}

fn sizes(doc: &Document) -> Vec<f64> {
    let Block::Paragraph(para) = &doc.body[0] else {
        panic!("missing paragraph");
    };
    para.inlines
        .iter()
        .filter_map(|inline| match inline {
            Inline::TextRun(run) if !run.text.trim().is_empty() => run.style.font_size_pt,
            _ => None,
        })
        .collect()
}

#[test]
fn half_points_keep_source_sizes_in_the_model_and_round_up_only_in_udf() {
    let body = r#"<w:p>
        <w:r><w:rPr><w:sz w:val="15"/></w:rPr><w:t>0,75</w:t></w:r>
        <w:r><w:rPr><w:sz w:val="17"/></w:rPr><w:t> mg</w:t></w:r>
        <w:r><w:rPr><w:sz w:val="21"/></w:rPr><w:t> / </w:t></w:r>
        <w:r><w:rPr><w:sz w:val="27"/></w:rPr><w:t>100</w:t></w:r>
        <w:r><w:rPr><w:sz w:val="24"/></w:rPr><w:t> mL</w:t></w:r>
    </w:p>"#;
    let result = convert(body, &[]);
    result.ensure_writable(false).unwrap();
    assert_eq!(result.mode, ConversionMode::Editable);
    assert_eq!(text(&result).trim(), "0,75 mg / 100 mL");
    assert_eq!(
        sizes(&result.intermediate_document),
        [7.5, 8.5, 10.5, 13.5, 12.0]
    );
    assert_eq!(sizes(&read(&result)), [8.0, 9.0, 11.0, 14.0, 12.0]);
    let xml = read_content_xml(&result.udf_bytes);
    assert!(
        tags(&xml, "content")
            .iter()
            .filter_map(|tag| attribute(tag, "size"))
            .all(|s| s.parse::<u32>().is_ok())
    );
    let warnings: Vec<_> = result
        .diagnostics
        .iter()
        .filter(|d| d.code == "udf.font_size_rounded_up")
        .collect();
    assert_eq!(warnings.len(), 1);
    assert_eq!(warnings[0].severity, DiagnosticSeverity::Warning);
    assert!(!warnings[0].message_tr.is_empty() && !warnings[0].message_en.is_empty());
}

#[test]
fn a_long_word_grid_retains_its_line_width_in_a_stretched_editor_table() {
    let body = |rows: usize, last_width: u32| {
        let data = (1..=rows).map(|i| format!(r#"
            <w:tr>
                <w:tc><w:p><w:r><w:t>İşlem {i}</w:t></w:r></w:p></w:tc>
                <w:tc><w:p><w:pPr><w:jc w:val="right"/></w:pPr><w:r><w:t>1.200,50</w:t></w:r></w:p></w:tc>
            </w:tr>"#)).collect::<String>();
        format!(
            r#"<w:tbl><w:tblPr><w:tblCellMar>
          <w:left w:w="100" w:type="dxa"/><w:right w:w="100" w:type="dxa"/>
          </w:tblCellMar></w:tblPr>
          <w:tblGrid><w:gridCol w:w="3600"/><w:gridCol w:w="{last_width}"/></w:tblGrid>
          <w:tr><w:trPr><w:tblHeader/></w:trPr>
            <w:tc><w:p><w:r><w:t>Açıklama</w:t></w:r></w:p></w:tc>
            <w:tc><w:p><w:r><w:t>TL</w:t></w:r></w:p></w:tc></w:tr>
          {data}</w:tbl>
          <w:sectPr><w:pgSz w:w="11906" w:h="16838"/><w:pgMar w:left="1134" w:right="850"/></w:sectPr>"#
        )
    };
    for (rows, width, stretched) in [
        (45, 5500, true),
        (12, 5500, false),
        (45, 7600, false),
        (45, 1200, false), // No room if an editor does honor the narrow grid.
    ] {
        let result = convert(&body(rows, width), &[]);
        result.ensure_writable(false).unwrap();
        assert_eq!(text(&result).matches("1.200,50").count(), rows);
        assert!(!codes(&result).contains(&"udf.font_size_rounded_up"));
        let xml = read_content_xml(&result.udf_bytes);
        let paragraphs = tags(&xml, "paragraph");
        let right = |i: usize| {
            attribute(paragraphs[i], "RightIndent")
                .unwrap()
                .parse::<f64>()
                .unwrap()
        };
        assert_eq!(right(3), 5.0, "amounts must remain flush to the right");
        if stretched {
            let actual = 180.0 * (595.28 - 56.7 - 42.5) / 455.0;
            assert!((actual - right(2) - 5.0 - 170.0).abs() < 0.02);
        } else {
            assert_eq!(right(2), 5.0);
        }
        assert_eq!(
            codes(&result).contains(&"udf.table_text_width_emulated"),
            stretched
        );
    }
}

#[test]
fn the_print_warning_checks_each_sections_own_usable_size_without_resizing_the_source() {
    use udfora_convert::prepare::prepare_for_local_renderer;
    use udfora_core::{DiagnosticCollector, SecurityLimits, SourceFormat};
    let section = |w, h| {
        format!(
            r#"<w:sectPr><w:pgSz w:w="{w}" w:h="{h}"/><w:pgMar w:left="850" w:right="850" w:top="850" w:bottom="850"/></w:sectPr>"#
        )
    };
    let rels = super::rels(&[("rPic", "image", "media/photo.png")]);
    let photo = super::make_synthetic_png(48, 32, 14, 30, 102);
    for (width, height, expected) in [
        (780, 520, true),
        (700, 511, true),
        // 15,138 twips = 756.9 pt, so rounding that width up loses the boundary.
        (757, 500, true),
        (756, 500, false),
        (400, 500, false),
    ] {
        let body = format!(
            "<w:p><w:pPr>{}</w:pPr>{}</w:p><w:p>{}</w:p>{}",
            section(11906, 16838),
            super::picture("rPic", 400, 710),
            super::picture("rPic", width, height),
            section(16838, 11906)
        );
        let input = super::build_docx(
            &body,
            &[
                ("word/_rels/document.xml.rels", rels.as_bytes()),
                ("word/media/photo.png", &photo),
            ],
        );
        let before = input.clone();
        let mut findings = DiagnosticCollector::new(8);
        let prepared = prepare_for_local_renderer(
            &input,
            SourceFormat::Docx,
            &SecurityLimits::default(),
            &mut findings,
        )
        .unwrap();
        assert_eq!(input, before);
        let issues = findings.into_vec();
        assert_eq!(
            issues
                .iter()
                .any(|d| d.code == "docx.inline_outside_print_area"
                    && d.severity == DiagnosticSeverity::Warning),
            expected,
            "{width} x {height}: {issues:?}"
        );
        let archive = udfora_core::SafeZipArchive::from_bytes(
            &prepared,
            &SecurityLimits::default(),
            udfora_core::ZipEntryPolicy::AllowSubdirectories,
        )
        .unwrap();
        let xml = std::str::from_utf8(archive.get_bytes("word/document.xml").unwrap()).unwrap();
        assert_eq!(archive.get_bytes("word/media/photo.png").unwrap(), photo);
        assert!(xml.contains(&format!("cx=\"{}\"", width * 12700)));
        assert!(xml.contains(&format!("cy=\"{}\"", height * 12700)));
    }
}
