//! Regression tests for the DOCX parser, the UDF writer and reader, and the validator.
//! `tests/regression/README.md` lists which defect each of them guards against.

mod common;

use common::{build_docx, build_synthetic_pdf, build_zip, make_synthetic_png, read_content_xml};
use udfora_convert::{ConversionOptions, ConversionResult, ConvertError, convert_bytes};
use udfora_core::{
    CoreError, Diagnostic, DiagnosticCategory, DiagnosticCollector, DiagnosticSeverity,
    SecurityLimits,
};
use udfora_document::{
    Block, Document, ImageAnchor, ImageElement, ImageResource, Inline, ListKind, Paragraph, Table,
};
use udfora_udf::{UdfWriteOptions, read_udf_bytes, write_udf_bytes};
use udfora_validate::{compare_document_fidelity, validate_udf_bytes};

const NAMESPACES: &str = r#"xmlns:mc="http://schemas.openxmlformats.org/markup-compatibility/2006" xmlns:m="http://schemas.openxmlformats.org/officeDocument/2006/math" xmlns:c="http://schemas.openxmlformats.org/drawingml/2006/chart" xmlns:dgm="http://schemas.openxmlformats.org/drawingml/2006/diagram" xmlns:wps="http://schemas.microsoft.com/office/word/2010/wordprocessingShape" xmlns:v="urn:schemas-microsoft-com:vml" xmlns:o="urn:schemas-microsoft-com:office:office""#;

fn p(content: &str) -> String {
    format!("<w:p {NAMESPACES}>{content}</w:p>")
}

fn t(text: &str) -> String {
    format!(r#"<w:r><w:t xml:space="preserve">{text}</w:t></w:r>"#)
}

fn cell(props: &str, text: &str) -> String {
    format!("<w:tc><w:tcPr>{props}</w:tcPr>{}</w:tc>", p(&t(text)))
}

fn rels(entries: &[(&str, &str, &str)]) -> String {
    let entries: String = entries
        .iter()
        .map(|(id, kind, target)| {
            let mode = if target.contains("://") {
                r#" TargetMode="External""#
            } else {
                ""
            };
            format!(
                r#"<Relationship Id="{id}" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/{kind}" Target="{target}"{mode}/>"#
            )
        })
        .collect();
    format!(
        r#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">{entries}</Relationships>"#
    )
}

fn word_part(root: &str, content: &str) -> String {
    format!(
        r#"<w:{root} xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships">{content}</w:{root}>"#
    )
}

fn convert(body: &str, parts: &[(&str, &[u8])]) -> ConversionResult {
    convert_bytes(&build_docx(body, parts), &ConversionOptions::default()).unwrap()
}

fn with_styles(body: &str, styles: &str) -> ConversionResult {
    let style_link = rels(&[("rStyles", "styles", "styles.xml")]);
    convert(
        body,
        &[
            ("word/_rels/document.xml.rels", style_link.as_bytes()),
            ("word/styles.xml", styles.as_bytes()),
        ],
    )
}

fn convert_error(body: &str, parts: &[(&str, &[u8])]) -> ConvertError {
    convert_bytes(&build_docx(body, parts), &ConversionOptions::default()).unwrap_err()
}

fn read(result: &ConversionResult) -> Document {
    read_udf_bytes(&result.udf_bytes, &SecurityLimits::default())
        .unwrap()
        .document
}

fn text(result: &ConversionResult) -> String {
    read(result).full_plain_text()
}

fn severity(result: &ConversionResult, code: &str) -> Option<DiagnosticSeverity> {
    result
        .diagnostics
        .iter()
        .find(|d| d.code == code)
        .map(|d| d.severity)
}

fn codes(result: &ConversionResult) -> Vec<&str> {
    result.diagnostics.iter().map(|d| d.code.as_str()).collect()
}

fn tables(blocks: &[Block]) -> Vec<&Table> {
    blocks
        .iter()
        .filter_map(|b| match b {
            Block::Table(t) => Some(t),
            _ => None,
        })
        .collect()
}

fn cell_text(table: &Table, row: usize, column: usize) -> String {
    table.rows[row]
        .cells
        .iter()
        .find(|c| c.grid_col == column)
        .map(|c| {
            c.blocks
                .iter()
                .filter_map(|b| match b {
                    Block::Paragraph(p) => Some(p.plain_text()),
                    _ => None,
                })
                .collect::<Vec<_>>()
                .join(" ")
                .trim()
                .to_string()
        })
        .unwrap_or_else(|| panic!("no cell at row {row}, column {column}"))
}

fn picture(rel: &str, width_pt: u32, height_pt: u32) -> String {
    let (cx, cy) = (width_pt * 12_700, height_pt * 12_700);
    format!(
        r#"<w:r><w:drawing><wp:inline><wp:extent cx="{cx}" cy="{cy}"/><a:graphic><a:graphicData uri="http://schemas.openxmlformats.org/drawingml/2006/picture"><pic:pic><pic:blipFill><a:blip r:embed="{rel}"/></pic:blipFill></pic:pic></a:graphicData></a:graphic></wp:inline></w:drawing></w:r>"#
    )
}

fn attribute(tag: &str, name: &str) -> Option<String> {
    let start = tag.find(&format!(r#" {name}=""#))? + name.len() + 3;
    let end = tag[start..].find('"')? + start;
    Some(tag[start..end].to_string())
}

/// All start tags with this name in `content.xml`.
fn tags<'x>(xml: &'x str, name: &str) -> Vec<&'x str> {
    xml.split('<')
        .filter(|tag| {
            tag.strip_prefix(name)
                .is_some_and(|rest| rest.starts_with([' ', '>', '/']))
        })
        .collect()
}

// ---------------------------------------------------------------------------------------------
// Writer
// ---------------------------------------------------------------------------------------------

#[test]
fn rounded_column_widths_stay_inside_the_page() {
    // 38 columns of 12.5 pt fill the page; rounding each of them up made the table 19 pt too wide.
    let grid = r#"<w:gridCol w:w="250"/>"#.repeat(38);
    let row = cell("", "x").repeat(38);
    let body = format!(
        r#"<w:tbl><w:tblGrid>{grid}</w:tblGrid><w:tr>{row}</w:tr></w:tbl>{}<w:sectPr><w:pgSz w:w="11906" w:h="16838"/><w:pgMar w:top="1000" w:right="1203" w:bottom="1000" w:left="1203"/></w:sectPr>"#,
        p("")
    );
    let result = convert(&body, &[]);
    let xml = read_content_xml(&result.udf_bytes);
    let spans = attribute(tags(&xml, "table")[0], "columnSpans").unwrap();
    let total: f64 = spans.split(',').map(|v| v.parse::<f64>().unwrap()).sum();
    assert!(total <= 475.0, "columns add up to {total} pt on 475 pt");
    assert!(!codes(&result).contains(&"validate.table_exceeds_page_width"));
}

#[test]
fn inline_pictures_wrap_before_the_right_margin() {
    let png = make_synthetic_png(40, 30, 10, 120, 200);
    let body = p(&picture("rImg", 200, 60).repeat(5));
    let result = convert(
        &body,
        &[
            (
                "word/_rels/document.xml.rels",
                rels(&[("rImg", "image", "media/a.png")]).as_bytes(),
            ),
            ("word/media/a.png", &png),
        ],
    );
    let doc = read(&result);
    let width = doc.page_layout.printable_width_pt();
    let mut pictures = 0;
    for block in &doc.body {
        let Block::Paragraph(p) = block else { continue };
        let line: f64 = p
            .inlines
            .iter()
            .filter_map(|i| match i {
                Inline::Image(image) => Some(image.width_pt),
                _ => None,
            })
            .inspect(|_| pictures += 1)
            .sum();
        assert!(line <= width + 0.5, "{line} pt of pictures on {width} pt");
    }
    assert_eq!(pictures, 5);
    assert!(result.validation.is_conversion_acceptable());
}

#[test]
fn light_text_in_dark_cells_stays_readable() {
    let white = |text: &str, extra: &str| {
        p(&format!(
            r#"<w:r><w:rPr><w:color w:val="FFFFFF"/>{extra}</w:rPr><w:t>{text}</w:t></w:r>"#
        ))
    };
    let body = format!(
        r#"<w:tbl><w:tblGrid><w:gridCol w:w="4000"/><w:gridCol w:w="4000"/></w:tblGrid><w:tr><w:tc><w:tcPr><w:shd w:val="clear" w:fill="1F3864"/></w:tcPr>{}</w:tc><w:tc><w:tcPr/>{}</w:tc></w:tr></w:tbl>"#,
        white("Başlık", ""),
        white("Vurgulu", r#"<w:highlight w:val="darkBlue"/>"#),
    );
    let result = convert(&body, &[]);
    let doc = read(&result);
    let table = tables(&doc.body)[0];
    let colours: Vec<_> = table.rows[0]
        .cells
        .iter()
        .flat_map(|c| &c.blocks)
        .filter_map(|b| match b {
            Block::Paragraph(p) => p.inlines.iter().find_map(|i| match i {
                Inline::TextRun(run) if !run.text.trim().is_empty() => {
                    Some((run.text.trim().to_string(), run.style.foreground))
                }
                _ => None,
            }),
            _ => None,
        })
        .collect();
    let white = Some(udfora_document::Color::WHITE);
    // UYAP Editor does not draw the cell colour, so white text on it would be invisible.
    assert_eq!(colours[0].0, "Başlık");
    assert_ne!(colours[0].1, white);
    // A highlight is drawn; white text on it must stay white.
    assert_eq!(colours[1], ("Vurgulu".to_string(), white));
    assert!(codes(&result).contains(&"udf.light_text_on_unshaded_cell_remapped"));
}

#[test]
fn middle_column_merge_keeps_every_cell_in_its_column() {
    let start = r#"<w:vMerge w:val="restart"/>"#;
    let body = format!(
        r#"<w:tbl><w:tblPr><w:tblStyle w:val="TableGrid"/></w:tblPr><w:tblGrid><w:gridCol w:w="3000"/><w:gridCol w:w="3000"/><w:gridCol w:w="3000"/></w:tblGrid><w:tr>{}{}{}</w:tr><w:tr>{}{}{}</w:tr><w:tr>{}{}{}</w:tr></w:tbl>"#,
        cell("", "sol 1"),
        cell(start, "orta"),
        cell("", "sağ 1"),
        cell("", "sol 2"),
        cell("<w:vMerge/>", ""),
        cell("", "sağ 2"),
        cell("", "sol 3"),
        cell("", "ayrı"),
        cell("", "sağ 3"),
    );
    let result = convert(&body, &[]);
    assert!(
        result.validation.is_conversion_acceptable(),
        "{:?}",
        codes(&result)
    );
    let doc = read(&result);
    let table = tables(&doc.body)[0];
    let rows: Vec<Vec<String>> = (0..3)
        .map(|r| (0..3).map(|c| cell_text(table, r, c)).collect())
        .collect();
    assert_eq!(
        rows,
        [
            ["sol 1", "orta", "sağ 1"],
            ["sol 2", "", "sağ 2"],
            ["sol 3", "ayrı", "sağ 3"]
        ]
    );
    // The two halves of the merged cell have no line between them, but keep the outer lines.
    let visible = |edge: Option<udfora_document::BorderEdge>| edge.is_some_and(|e| e.is_visible());
    let middle = |row: usize| table.rows[row].cells[1].borders;
    assert!(!visible(middle(0).bottom));
    assert!(!visible(middle(1).top));
    assert!(visible(middle(1).bottom));
}

#[test]
fn every_page_size_of_the_editor_has_its_own_code() {
    for (name, w, h, code) in [
        ("A4", 11906, 16838, "1"),
        ("A5", 8391, 11906, "2"),
        ("Letter", 12240, 15840, "3"),
        ("JIS B5", 10319, 14571, "4"),
        ("Legal", 12240, 20160, "5"),
    ] {
        let body = format!(
            r#"{}<w:sectPr><w:pgSz w:w="{w}" w:h="{h}"/><w:pgMar w:top="1000" w:right="1000" w:bottom="1000" w:left="1000"/></w:sectPr>"#,
            p(&t(name))
        );
        let result = convert(&body, &[]);
        let xml = read_content_xml(&result.udf_bytes);
        assert_eq!(
            attribute(tags(&xml, "pageFormat")[0], "mediaSizeName").as_deref(),
            Some(code),
            "{name}"
        );
        assert!(
            !codes(&result).contains(&"udf.non_a4_page_size_coerced"),
            "{name}"
        );
    }
}

#[test]
fn only_web_and_mail_links_become_links() {
    let link =
        |id: &str, text: &str| format!(r#"<w:hyperlink r:id="{id}">{}</w:hyperlink>"#, t(text));
    let body = p(&[
        link("rWeb", "web"),
        link("rMail", "posta"),
        link("rScript", "betik"),
        link("rFile", "dosya"),
        link("rData", "veri"),
    ]
    .join(" "));
    let relationships = format!(
        r#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">{}</Relationships>"#,
        [
            ("rWeb", "https://example.org/?a=1&amp;b=2"),
            ("rMail", "mailto:ornek@example.org"),
            ("rScript", "javascript:alert(1)"),
            ("rFile", "file:///etc/passwd"),
            ("rData", "data:text/html,x"),
        ]
        .map(|(id, target)| format!(
            r#"<Relationship Id="{id}" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/hyperlink" Target="{target}" TargetMode="External"/>"#
        ))
        .join("")
    );
    let result = convert(
        &body,
        &[("word/_rels/document.xml.rels", relationships.as_bytes())],
    );
    let xml = read_content_xml(&result.udf_bytes);
    for forbidden in ["javascript:", "file:", "data:text"] {
        assert!(!xml.contains(forbidden), "{forbidden} reached the output");
    }
    let doc = read(&result);
    let Block::Paragraph(p) = &doc.body[0] else {
        panic!("expected a paragraph")
    };
    let links: Vec<(&str, String)> = p
        .inlines
        .iter()
        .filter_map(|i| match i {
            Inline::Hyperlink(h) => Some((
                h.target.as_str(),
                h.runs.iter().map(|r| r.text.as_str()).collect(),
            )),
            _ => None,
        })
        .collect();
    assert_eq!(
        links,
        [
            ("https://example.org/?a=1&b=2", "web".to_string()),
            ("mailto:ornek@example.org", "posta".to_string()),
        ]
    );
    assert_eq!(p.plain_text().trim(), "webpostabetikdosyaveri");
    assert_eq!(
        severity(&result, "udf.hyperlink_flattened"),
        Some(DiagnosticSeverity::Warning)
    );
}

#[test]
fn characters_the_editor_cannot_store_stay_readable() {
    let body = p(&t("Tetkik 📋, 𝟗𝟓 mg, 𝐑𝐱, 🇹🇷 ve ş ğ İ ı"));
    let result = convert(&body, &[]);
    assert_eq!(
        text(&result).trim(),
        "Tetkik [pano], 95 mg, Rx, [bayrak: TR] ve ş ğ İ ı"
    );
    assert_eq!(
        severity(&result, "udf.non_bmp_chars_transcribed"),
        Some(DiagnosticSeverity::Warning)
    );
    assert!(result.validation.is_conversion_acceptable());

    // A rare ideograph has no readable replacement: the output must not pass as complete.
    let result = convert(&p(&t("Ad: 𠮷")), &[]);
    assert_eq!(text(&result).trim(), "Ad: [U+20BB7]");
    assert_eq!(
        severity(&result, "udf.non_bmp_chars_replaced"),
        Some(DiagnosticSeverity::Error)
    );
    assert!(!result.validation.is_conversion_acceptable());
    assert!(result.ensure_writable(false).is_err());
    assert!(result.ensure_writable(true).is_ok());
}

// ---------------------------------------------------------------------------------------------
// Validator and diagnostics
// ---------------------------------------------------------------------------------------------

fn raw_udf(pool: &str, spans: &str) -> Vec<u8> {
    let xml = format!(
        r#"<?xml version="1.0" encoding="UTF-8"?><template format_id="1.8"><content><![CDATA[{pool}]]></content><properties><pageFormat mediaSizeName="1" leftMargin="42.5" rightMargin="42.5" topMargin="42.5" bottomMargin="42.5" paperOrientation="1" headerFOffset="20.0" footerFOffset="20.0"/></properties><elements resolver="hvl-default">{spans}</elements><styles/></template>"#
    );
    build_zip(&[("content.xml", xml.as_bytes())])
}

#[test]
fn wrong_text_spans_are_found_in_the_file_itself() {
    let check = |spans: &str| {
        let report = validate_udf_bytes(
            &raw_udf("Birinci\nİkinci\n", spans),
            &SecurityLimits::default(),
        );
        let codes: Vec<String> = report.diagnostics.iter().map(|d| d.code.clone()).collect();
        (report.is_structurally_valid(), codes)
    };
    let span = |start: &str, length: &str| {
        format!(r#"<paragraph><content startOffset="{start}" length="{length}"/></paragraph>"#)
    };
    assert!(check(&(span("0", "8") + &span("8", "7"))).0);

    for (spans, code) in [
        (
            span("0", "8") + &span("4", "7"),
            "validate.span_overlap_or_disorder",
        ),
        (
            span("8", "7") + &span("0", "8"),
            "validate.span_overlap_or_disorder",
        ),
        (
            span("0", "8") + &span("8", "70"),
            "validate.span_out_of_bounds",
        ),
        (
            span("0", "8") + &span("18446744073709551615", "7"),
            "validate.span_overflow",
        ),
        (
            span("0", "8") + &span("-8", "7"),
            "validate.span_not_a_number",
        ),
    ] {
        let (valid, codes) = check(&spans);
        assert!(!valid, "{spans} was accepted");
        assert!(codes.iter().any(|c| c == code), "{spans}: {codes:?}");
    }
}

#[test]
fn repeated_and_added_text_is_a_fidelity_error() {
    let mut source = Document::default();
    for line in ["Davacı vekili", "Davalı kurum", "Karar tarihi"] {
        source
            .body
            .push(Block::Paragraph(Paragraph::from_text(line)));
    }
    let out = write_udf_bytes(&source, &UdfWriteOptions::default()).unwrap();
    let output = read_udf_bytes(&out.archive_bytes, &SecurityLimits::default())
        .unwrap()
        .document;
    let mut diagnostics = DiagnosticCollector::new(50);
    assert!(compare_document_fidelity(&source, &output, &mut diagnostics).acceptable);

    let mut repeated = output.clone();
    repeated.body.push(repeated.body[1].clone());
    let mut diagnostics = DiagnosticCollector::new(50);
    let report = compare_document_fidelity(&source, &repeated, &mut diagnostics);
    assert!(!report.acceptable);
    assert!(diagnostics.has_fidelity_error());
}

#[test]
fn pictures_beyond_the_memory_of_the_editor_block_the_output() {
    let document = |copies: usize| {
        let png = make_synthetic_png(2400, 2400, 200, 200, 200);
        let mut doc = Document::default();
        doc.resources.push(ImageResource {
            id: "scan".to_string(),
            sha256_hex: "0".repeat(64),
            media_type: "image/png".to_string(),
            bytes: png,
            pixel_width: 2400,
            pixel_height: 2400,
        });
        for _ in 0..copies {
            doc.body.push(Block::Paragraph(Paragraph {
                inlines: vec![Inline::Image(ImageElement {
                    resource_id: "scan".to_string(),
                    width_pt: 200.0,
                    height_pt: 200.0,
                    anchor: ImageAnchor::Inline,
                    alt_text: None,
                })],
                ..Paragraph::default()
            }));
        }
        let out = write_udf_bytes(&doc, &UdfWriteOptions::default()).unwrap();
        validate_udf_bytes(&out.archive_bytes, &SecurityLimits::default())
    };
    let has_code = |report: &udfora_validate::ValidationReport| {
        report
            .diagnostics
            .iter()
            .any(|d| d.code == "validate.uyap_jvm_heap_exceeded")
    };
    // Udfora reserves part of the editor's heap for other data and the GUI.
    let small = document(4);
    assert!(!has_code(&small));
    let large = document(12);
    let warning = large
        .diagnostics
        .iter()
        .find(|d| d.code == "validate.uyap_jvm_heap_exceeded")
        .expect("excessive decoded images should block normal output");
    for message in [&warning.message_en, &warning.message_tr] {
        assert!(message.contains("Udfora") && message.contains("96 MiB"));
    }
    assert!(!large.is_conversion_acceptable());
}

#[test]
fn a_full_diagnostics_list_never_hides_a_security_or_structure_error() {
    let note =
        |code: &str, severity, category| Diagnostic::new(code, severity, category, "x", "x", "x");
    for category in [DiagnosticCategory::Security, DiagnosticCategory::Structure] {
        let mut list = DiagnosticCollector::new(8);
        for _ in 0..50 {
            list.push(note(
                "many",
                DiagnosticSeverity::Error,
                DiagnosticCategory::Fidelity,
            ));
        }
        list.push(note("critical", DiagnosticSeverity::Error, category));
        assert!(list.has_unbypassable_error());
        assert!(list.items().iter().any(|d| d.code == "critical"));
        assert_eq!(list.items().len(), 8);
    }
    // The notice about left out entries is not pushed out by later errors.
    let mut list = DiagnosticCollector::new(8);
    for _ in 0..20 {
        list.push(note(
            "info",
            DiagnosticSeverity::Info,
            DiagnosticCategory::Compatibility,
        ));
    }
    for _ in 0..3 {
        list.push(note(
            "error",
            DiagnosticSeverity::Error,
            DiagnosticCategory::Fidelity,
        ));
    }
    assert!(
        list.items()
            .iter()
            .any(|d| d.code == "diagnostics.truncated")
    );
}

// ---------------------------------------------------------------------------------------------
// DOCX: hostile and damaged packages
// ---------------------------------------------------------------------------------------------

#[test]
fn a_relationship_that_leaves_the_package_stops_the_conversion() {
    let drawing = p(&picture("rImg", 100, 100));
    let vml = p(
        r#"<w:r><w:pict><v:shape style="width:10pt;height:10pt"><v:imagedata r:id="rImg"/></v:shape></w:pict></w:r>"#,
    );
    for body in [&drawing, &vml] {
        for target in ["../../etc/passwd", "/../secret.png", "..\\..\\x.png"] {
            let error = convert_error(
                body,
                &[(
                    "word/_rels/document.xml.rels",
                    rels(&[("rImg", "image", target)]).as_bytes(),
                )],
            );
            assert!(
                matches!(error, ConvertError::Core(CoreError::UnsafeArchiveEntry(_))),
                "{target}: {error}"
            );
        }
    }
}

#[test]
fn exceeded_limits_stop_the_conversion() {
    let limited = |body: &str, parts: &[(&str, &[u8])], change: fn(&mut SecurityLimits)| {
        let mut options = ConversionOptions::default();
        change(&mut options.limits);
        convert_bytes(&build_docx(body, parts), &options).unwrap_err()
    };
    let is_limit =
        |e: &ConvertError| matches!(e, ConvertError::Core(CoreError::SecurityLimitExceeded(_)));

    let text = p(&t("a")).repeat(400);
    let error = limited(&text, &[], |l| l.max_xml_nodes = 500);
    assert!(is_limit(&error), "nodes: {error}");

    let png = make_synthetic_png(300, 300, 1, 2, 3);
    let relationships = rels(&[("rImg", "image", "media/a.png")]);
    let parts: [(&str, &[u8]); 2] = [
        ("word/_rels/document.xml.rels", relationships.as_bytes()),
        ("word/media/a.png", &png),
    ];
    let body = p(&picture("rImg", 100, 100));
    let error = limited(&body, &parts, |l| l.max_image_bytes = 10);
    assert!(is_limit(&error), "image bytes: {error}");
    let error = limited(&body, &parts, |l| l.max_image_dimension = 299);
    assert!(is_limit(&error), "image size: {error}");

    let wide = format!(
        "<w:tbl><w:tr>{}</w:tr></w:tbl>",
        cell(r#"<w:gridSpan w:val="4000000000"/>"#, "x")
    );
    assert!(is_limit(&convert_error(&wide, &[])), "columns");

    let nested = (0..40).fold(p(&t("iç")), |inner, _| {
        format!("<w:sdt><w:sdtContent>{inner}</w:sdtContent></w:sdt>")
    });
    assert!(is_limit(&convert_error(&nested, &[])), "nesting");
}

#[test]
fn missing_and_damaged_pictures_are_errors() {
    let vml = |id: &str| {
        format!(
            r#"<w:r><w:pict><v:shape style="width:10pt;height:10pt"><v:imagedata {id}/></v:shape></w:pict></w:r>"#
        )
    };
    let relationships = rels(&[
        ("rGone", "image", "media/gone.png"),
        ("rBad", "image", "media/bad.png"),
        ("rEmf", "image", "media/a.emf"),
        ("rWeb", "image", "https://example.org/a.png"),
    ]);
    let mut damaged = make_synthetic_png(64, 64, 9, 9, 9);
    damaged.truncate(damaged.len() / 2);
    let parts: [(&str, &[u8]); 3] = [
        ("word/_rels/document.xml.rels", relationships.as_bytes()),
        ("word/media/bad.png", &damaged),
        ("word/media/a.emf", &[1, 0, 0, 0, 108, 0, 0, 0]),
    ];
    for (content, code) in [
        (picture("rGone", 10, 10), "docx.missing_media_part"),
        (vml(r#"r:id="rGone""#), "docx.missing_media_part"),
        (picture("rNone", 10, 10), "docx.image_missing_relationship"),
        (vml(r#"r:id="rNone""#), "docx.image_missing_relationship"),
        (vml(""), "docx.image_missing_relationship"),
        (picture("rBad", 10, 10), "docx.image_decode_failed"),
        (picture("rEmf", 10, 10), "docx.unsupported_image_format"),
        (vml(r#"r:id="rWeb""#), "docx.linked_image_missing"),
    ] {
        let result = convert(&p(&format!("{}{content}", t("Metin"))), &parts);
        assert_eq!(
            severity(&result, code),
            Some(DiagnosticSeverity::Error),
            "{code}: {:?}",
            codes(&result)
        );
        assert!(!result.is_acceptable(), "{code}");
        assert!(text(&result).contains("Metin"));
        assert_eq!(result.source_stats.unsupported_elements, 1, "{code}");
    }
}

// ---------------------------------------------------------------------------------------------
// DOCX: drawings
// ---------------------------------------------------------------------------------------------

#[test]
fn text_boxes_keep_their_paragraphs_and_tables() {
    let inner = format!(
        r#"{}{}<w:tbl><w:tblGrid><w:gridCol w:w="2000"/><w:gridCol w:w="2000"/></w:tblGrid><w:tr>{}{}</w:tr></w:tbl>{}"#,
        p(&t("Birinci paragraf")),
        p(&t("İkinci paragraf")),
        cell("", "Tutar"),
        cell("", "1.250,00"),
        p(&t("Son paragraf")),
    );
    let shape = format!(
        r#"<w:r><mc:AlternateContent><mc:Choice Requires="wps"><w:drawing><wp:anchor><wp:extent cx="1000000" cy="1000000"/><a:graphic><a:graphicData><wps:wsp><wps:txbx><w:txbxContent>{inner}</w:txbxContent></wps:txbx></wps:wsp></a:graphicData></a:graphic></wp:anchor></w:drawing></mc:Choice><mc:Fallback><w:pict><v:shape><v:textbox><w:txbxContent>{inner}</w:txbxContent></v:textbox></v:shape></w:pict></mc:Fallback></mc:AlternateContent></w:r>"#
    );
    let result = convert(&p(&format!("{}{shape}{}", t("Önce "), t("sonra"))), &[]);
    let doc = read(&result);
    let paragraphs: Vec<String> = doc
        .body
        .iter()
        .filter_map(|b| match b {
            Block::Paragraph(p) => Some(p.plain_text().trim().to_string()),
            _ => None,
        })
        .filter(|t| !t.is_empty())
        .collect();
    assert_eq!(
        paragraphs,
        [
            "Önce sonra",
            "Birinci paragraf",
            "İkinci paragraf",
            "Son paragraf"
        ]
    );
    let found = tables(&doc.body);
    assert_eq!(found.len(), 1);
    assert_eq!(cell_text(found[0], 0, 1), "1.250,00");
    assert_eq!(
        severity(&result, "docx.textbox_flattened"),
        Some(DiagnosticSeverity::Warning)
    );
    assert!(result.is_acceptable(), "{:?}", codes(&result));
}

const CHART: &str = r#"<c:chartSpace xmlns:c="http://schemas.openxmlformats.org/drawingml/2006/chart" xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main"><c:chart><c:title><c:tx><c:rich><a:p><a:r><a:t>Yıllık gelir</a:t></a:r></a:p></c:rich></c:tx></c:title><c:plotArea><c:barChart><c:ser><c:tx><c:strRef><c:strCache><c:pt idx="0"><c:v>Gelir</c:v></c:pt></c:strCache></c:strRef></c:tx><c:cat><c:strRef><c:strCache><c:pt idx="0"><c:v>2024</c:v></c:pt><c:pt idx="1"><c:v>2025</c:v></c:pt></c:strCache></c:strRef></c:cat><c:val><c:numRef><c:numCache><c:pt idx="0"><c:v>10.5</c:v></c:pt><c:pt idx="1"><c:v>0.30000000000000004</c:v></c:pt></c:numCache></c:numRef></c:val></c:ser></c:barChart></c:plotArea></c:chart></c:chartSpace>"#;

fn chart_drawing() -> String {
    r#"<w:drawing><wp:inline><wp:extent cx="1000000" cy="1000000"/><a:graphic><a:graphicData uri="http://schemas.openxmlformats.org/drawingml/2006/chart"><c:chart r:id="rChart"/></a:graphicData></a:graphic></wp:inline></w:drawing>"#.to_string()
}

#[test]
fn a_chart_is_an_error_but_its_values_stay_readable() {
    let relationships = rels(&[("rChart", "chart", "charts/chart1.xml")]);
    let result = convert(
        &p(&format!("<w:r>{}</w:r>", chart_drawing())),
        &[
            ("word/_rels/document.xml.rels", relationships.as_bytes()),
            ("word/charts/chart1.xml", CHART.as_bytes()),
        ],
    );
    assert_eq!(
        severity(&result, "docx.chart_unsupported"),
        Some(DiagnosticSeverity::Error)
    );
    assert!(!result.is_acceptable());
    assert_eq!(result.source_stats.unsupported_elements, 1);
    let text = text(&result);
    assert!(
        text.contains("[Grafik] Yıllık gelir") && text.contains("Gelir: 2024 = 10.5; 2025 = 0.3"),
        "{text}"
    );
}

#[test]
fn a_chart_with_a_picture_of_itself_uses_the_picture() {
    let relationships = rels(&[
        ("rChart", "chart", "charts/chart1.xml"),
        ("rImg", "image", "media/chart.png"),
    ]);
    let body = p(&format!(
        r#"<w:r><mc:AlternateContent><mc:Choice Requires="c">{}</mc:Choice><mc:Fallback><w:pict><v:shape style="width:120pt;height:80pt"><v:imagedata r:id="rImg"/></v:shape></w:pict></mc:Fallback></mc:AlternateContent></w:r>"#,
        chart_drawing()
    ));
    let png = make_synthetic_png(120, 80, 0, 90, 180);
    let result = convert(
        &body,
        &[
            ("word/_rels/document.xml.rels", relationships.as_bytes()),
            ("word/charts/chart1.xml", CHART.as_bytes()),
            ("word/media/chart.png", &png),
        ],
    );
    assert!(result.is_acceptable(), "{:?}", codes(&result));
    assert_eq!(result.source_stats.images, 1);
    assert_eq!(read(&result).resources[0].bytes, png);
}

#[test]
fn smart_art_and_freehand_drawings_are_errors_and_a_plain_line_is_a_warning() {
    let drawing = |data: &str| {
        p(&format!(
            r#"{}<w:r><w:drawing><wp:inline><wp:extent cx="10000" cy="10000"/><a:graphic><a:graphicData>{data}</a:graphicData></a:graphic></wp:inline></w:drawing></w:r>"#,
            t("Metin")
        ))
    };
    let relationships = rels(&[("rData", "diagramData", "diagrams/data1.xml")]);
    let data = r#"<dgm:dataModel xmlns:dgm="http://schemas.openxmlformats.org/drawingml/2006/diagram" xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main"><dgm:ptLst><dgm:pt modelId="1"><dgm:t><a:p><a:r><a:t>Başvuru</a:t></a:r></a:p></dgm:t></dgm:pt><dgm:pt modelId="2" type="pres"><dgm:t><a:p><a:r><a:t>GİZLİ</a:t></a:r></a:p></dgm:t></dgm:pt><dgm:pt modelId="3"><dgm:t><a:p><a:r><a:t>Karar</a:t></a:r></a:p></dgm:t></dgm:pt></dgm:ptLst></dgm:dataModel>"#;
    let parts: [(&str, &[u8]); 2] = [
        ("word/_rels/document.xml.rels", relationships.as_bytes()),
        ("word/diagrams/data1.xml", data.as_bytes()),
    ];
    let shape = |geometry: &str| format!("<wps:wsp><wps:spPr>{geometry}</wps:spPr></wps:wsp>");

    let result = convert(&drawing(r#"<dgm:relIds r:dm="rData"/>"#), &parts);
    assert_eq!(
        severity(&result, "docx.smartart_unsupported"),
        Some(DiagnosticSeverity::Error)
    );
    let found = text(&result);
    assert!(found.contains("Başvuru") && found.contains("Karar") && !found.contains("GİZLİ"));

    let result = convert(&drawing(&shape("<a:custGeom/>")), &parts);
    assert_eq!(
        severity(&result, "docx.drawing_unsupported"),
        Some(DiagnosticSeverity::Error)
    );

    let result = convert(&drawing(&shape(r#"<a:prstGeom prst="line"/>"#)), &parts);
    assert_eq!(
        severity(&result, "docx.shape_dropped"),
        Some(DiagnosticSeverity::Warning)
    );
    assert_eq!(result.source_stats.unsupported_elements, 1);
    assert!(result.is_acceptable(), "{:?}", codes(&result));
}

#[test]
fn a_pdf_inserted_as_a_picture_is_rasterized() {
    let pdf = build_synthetic_pdf(&[&["Ekli belge"]], false);
    let relationships = rels(&[("rPdf", "image", "media/image1.pdf")]);
    let result = convert(
        &p(&picture("rPdf", 200, 280)),
        &[
            ("word/_rels/document.xml.rels", relationships.as_bytes()),
            ("word/media/image1.pdf", &pdf),
        ],
    );
    assert!(result.is_acceptable(), "{:?}", codes(&result));
    assert_eq!(
        severity(&result, "docx.pdf_picture_rasterized"),
        Some(DiagnosticSeverity::Warning)
    );
    let doc = read(&result);
    assert_eq!(doc.resources.len(), 1);
    assert!(doc.resources[0].bytes.starts_with(b"\x89PNG"));

    let result = convert(
        &p(&picture("rPdf", 200, 280)),
        &[
            ("word/_rels/document.xml.rels", relationships.as_bytes()),
            ("word/media/image1.pdf", b"%PDF-1.4 damaged"),
        ],
    );
    assert_eq!(
        severity(&result, "docx.image_decode_failed"),
        Some(DiagnosticSeverity::Error)
    );
}

#[test]
fn every_picture_of_a_group_is_kept() {
    let relationships = rels(&[
        ("rA", "image", "media/a.png"),
        ("rB", "image", "/word/media/b.png"),
    ]);
    let one = |id: &str| {
        format!(
            r#"<pic:pic><pic:blipFill><a:blip r:embed="{id}"/></pic:blipFill><pic:spPr><a:xfrm><a:ext cx="635000" cy="635000"/></a:xfrm></pic:spPr></pic:pic>"#
        )
    };
    let body = p(&format!(
        r#"<w:r><w:drawing><wp:inline><wp:extent cx="1270000" cy="635000"/><a:graphic><a:graphicData>{}{}</a:graphicData></a:graphic></wp:inline></w:drawing></w:r>"#,
        one("rA"),
        one("rB")
    ));
    let result = convert(
        &body,
        &[
            ("word/_rels/document.xml.rels", relationships.as_bytes()),
            ("word/media/a.png", &make_synthetic_png(20, 20, 250, 0, 0)),
            ("word/media/b.png", &make_synthetic_png(20, 20, 0, 0, 250)),
        ],
    );
    assert!(result.is_acceptable(), "{:?}", codes(&result));
    assert_eq!(result.source_stats.images, 2);
    assert_eq!(read(&result).resources.len(), 2);
}

// ---------------------------------------------------------------------------------------------
// DOCX: text
// ---------------------------------------------------------------------------------------------

fn field(kind: &str) -> String {
    format!(r#"<w:r><w:fldChar w:fldCharType="{kind}"/></w:r>"#)
}

fn instruction(text: &str) -> String {
    format!(r#"<w:r><w:instrText xml:space="preserve">{text}</w:instrText></w:r>"#)
}

#[test]
fn a_damaged_field_never_swallows_text() {
    let body = [
        // No separator and no end: the text after it is ordinary text.
        p(&format!(
            "{}{}{}",
            field("begin"),
            instruction(" REF a "),
            t("birinci")
        )),
        p(&t("ikinci")),
        // A result that ends in another paragraph, as in a table of contents.
        p(&format!(
            "{}{}{}{}",
            field("begin"),
            instruction(" TOC "),
            field("separate"),
            t("üçüncü")
        )),
        p(&format!("{}{}", t("dördüncü"), field("end"))),
        // A nested field inside of an instruction.
        p(&format!(
            "{}{}{}{}{}{}{}{}{}{}{}",
            field("begin"),
            instruction(" IF "),
            field("begin"),
            instruction(" MERGEFIELD x "),
            field("separate"),
            t("GİZLİ"),
            field("end"),
            instruction(" = 1 "),
            field("separate"),
            t("beşinci"),
            field("end"),
        )),
        p(&t("altıncı")),
    ]
    .concat();
    let result = convert(&body, &[]);
    let words: Vec<String> = text(&result)
        .split_whitespace()
        .map(str::to_string)
        .collect();
    assert_eq!(
        words,
        [
            "birinci",
            "ikinci",
            "üçüncü",
            "dördüncü",
            "beşinci",
            "altıncı"
        ]
    );
    assert_eq!(
        severity(&result, "docx.field_unclosed"),
        Some(DiagnosticSeverity::Warning)
    );
}

fn with_footer(footer: &str, body: &str) -> ConversionResult {
    let relationships = rels(&[("rFooter", "footer", "footer1.xml")]);
    let footer = word_part("ftr", footer);
    let body = format!(
        r#"{body}<w:sectPr><w:footerReference w:type="default" r:id="rFooter"/></w:sectPr>"#
    );
    convert(
        &body,
        &[
            ("word/_rels/document.xml.rels", relationships.as_bytes()),
            ("word/footer1.xml", footer.as_bytes()),
        ],
    )
}

#[test]
fn page_number_and_page_count_are_told_apart() {
    let shown = |name: &str, value: &str| {
        [
            field("begin"),
            // Word often splits an instruction over several runs.
            instruction(&name[..2]),
            instruction(&name[2..]),
            field("separate"),
            t(value),
            field("end"),
        ]
        .concat()
    };
    let result = with_footer(
        &p(&format!(
            "{}{}",
            t("Toplam sayfa: "),
            shown("NUMPAGES", "12")
        )),
        &p(&t("Gövde")),
    );
    let xml = read_content_xml(&result.udf_bytes);
    assert!(!xml.contains("pageNumber-spec"), "NUMPAGES is not PAGE");
    assert!(text(&result).contains("Toplam sayfa: 12"));

    let result = with_footer(
        &p(&format!(
            "{}{}{}{}",
            t("Sayfa "),
            shown("PAGE", "7"),
            t(" / "),
            shown("NUMPAGES", "12")
        )),
        &p(&t("Gövde")),
    );
    let xml = read_content_xml(&result.udf_bytes);
    let footer = tags(&xml, "footer")[0];
    assert_eq!(
        attribute(footer, "pageNumber-foreStr").as_deref(),
        Some("Sayfa ")
    );
    assert!(
        !text(&result).contains('7'),
        "the saved number is out of date"
    );
    assert_eq!(
        severity(&result, "udf.page_total_not_supported"),
        Some(DiagnosticSeverity::Warning)
    );
    assert!(result.is_acceptable(), "{:?}", codes(&result));
}

#[test]
fn form_fields_and_symbols_show_what_word_shows() {
    let check_box = |on: &str| {
        format!(
            r#"<w:r><w:fldChar w:fldCharType="begin"><w:ffData><w:checkBox><w:default w:val="0"/>{on}</w:checkBox></w:ffData></w:fldChar></w:r>{}{}"#,
            instruction(" FORMCHECKBOX "),
            field("end")
        )
    };
    let list = format!(
        r#"<w:r><w:fldChar w:fldCharType="begin"><w:ffData><w:ddList><w:result w:val="1"/><w:listEntry w:val="Ret"/><w:listEntry w:val="Kabul"/></w:ddList></w:ffData></w:fldChar></w:r>{}{}"#,
        instruction(" FORMDROPDOWN "),
        field("end")
    );
    let symbol =
        |font: &str, code: &str| format!(r#"<w:r><w:sym w:font="{font}" w:char="{code}"/></w:r>"#);
    let body = [
        p(&format!("{}{}", check_box("<w:checked/>"), t(" evli"))),
        p(&format!("{}{}", check_box(""), t(" bekâr"))),
        p(&list),
        p(&format!(
            "{} {} {}",
            symbol("Wingdings", "F0FE"),
            symbol("Wingdings", "F0A8"),
            symbol("Symbol", "F061")
        )),
        p(r#"<w:r><w:rPr><w:rFonts w:ascii="Symbol" w:hAnsi="Symbol"/></w:rPr><w:t>mg</w:t></w:r>"#),
        p(r#"<w:r><w:t>çok</w:t><w:softHyphen/><w:t>yönlü</w:t><w:noBreakHyphen/><w:t>1</w:t></w:r>"#),
    ]
    .concat();
    let result = convert(&body, &[]);
    let lines: Vec<String> = text(&result).lines().map(str::to_string).collect();
    assert_eq!(
        lines,
        [
            "☒ evli",
            "☐ bekâr",
            "Kabul",
            "☑◻α",
            "μγ",
            "çokyönlü\u{2011}1"
        ]
    );
    assert!(result.is_acceptable(), "{:?}", codes(&result));

    let result = convert(&p(&symbol("Ozel Sembol", "F041")), &[]);
    assert_eq!(text(&result).trim(), "Α", "falls back to the Symbol font");
    let result = convert(&p(&symbol("Wingdings", "E123")), &[]);
    assert_eq!(text(&result).trim(), "[U+E123]");
    assert_eq!(
        severity(&result, "docx.symbol_unmapped"),
        Some(DiagnosticSeverity::Error)
    );
}

#[test]
fn hidden_text_capitals_and_raised_text() {
    let styled = |props: &str, text: &str| {
        format!(r#"<w:r><w:rPr>{props}</w:rPr><w:t xml:space="preserve">{text}</w:t></w:r>"#)
    };
    let styles = word_part(
        "styles",
        r#"<w:docDefaults><w:rPrDefault><w:rPr><w:lang w:val="tr-TR"/></w:rPr></w:rPrDefault></w:docDefaults><w:style w:type="character" w:styleId="Gizli"><w:rPr><w:vanish/></w:rPr></w:style><w:style w:type="paragraph" w:styleId="Baslik"><w:rPr><w:caps/></w:rPr></w:style>"#,
    );
    let body = [
        p(&format!(
            "{}{}",
            styled(r#"<w:rStyle w:val="Gizli"/>"#, "iç not"),
            t("görünen")
        )),
        format!(
            r#"<w:p><w:pPr><w:pStyle w:val="Baslik"/></w:pPr>{}{}</w:p>"#,
            t("istinaf ılıca "),
            styled(r#"<w:lang w:val="en-US"/>"#, "title")
        ),
        p(&format!(
            "{}{}{}{}{}{}",
            t("9 m"),
            styled(r#"<w:vertAlign w:val="superscript"/>"#, "2"),
            t(", H"),
            styled(r#"<w:vertAlign w:val="subscript"/>"#, "2"),
            t("O, 10"),
            styled(r#"<w:vertAlign w:val="superscript"/>"#, "3/a"),
        )),
    ]
    .concat();
    let result = with_styles(&body, &styles);
    let lines: Vec<String> = text(&result).lines().map(str::to_string).collect();
    assert_eq!(
        lines,
        ["görünen", "İSTİNAF ILICA TITLE", "9 m², H₂O, 10^(3/a)"]
    );
    assert!(codes(&result).contains(&"docx.hidden_text_omitted"));
}

#[test]
fn tracked_changes_comments_and_wrappers() {
    let deleted = r#"<w:del w:id="1"><w:r><w:delText>SİLİNDİ</w:delText></w:r></w:del>"#;
    let row = |props: &str, text: &str| {
        format!("<w:tr><w:trPr>{props}</w:trPr>{}</w:tr>", cell("", text))
    };
    let body = [
        p(&format!(
            "{}{deleted}<w:ins w:id=\"2\">{}</w:ins><w:moveFrom w:id=\"3\">{}</w:moveFrom><w:moveTo w:id=\"4\">{}</w:moveTo><w:r><w:commentReference w:id=\"0\"/></w:r>",
            t("asıl "),
            t("eklendi "),
            t("ESKİ YER"),
            t("yeni yer")
        )),
        p(&format!(
            "<w:smartTag>{}</w:smartTag><w:customXml>{}</w:customXml><w:sdt><w:sdtContent>{}</w:sdtContent></w:sdt><w:bdo>{}</w:bdo>",
            t("bir "),
            t("iki "),
            t("üç "),
            t("dört")
        )),
        format!(
            "<w:tbl><w:tblGrid><w:gridCol w:w=\"5000\"/></w:tblGrid>{}{}<w:sdt><w:sdtContent>{}</w:sdtContent></w:sdt></w:tbl>",
            row("", "kalan satır"),
            row("<w:del w:id=\"5\"/>", "SİLİNEN SATIR"),
            row("", "denetim içindeki satır")
        ),
    ]
    .concat();
    let result = convert(&body, &[]);
    let found = text(&result);
    assert!(found.contains("asıl eklendi yeni yer"), "{found}");
    assert!(found.contains("bir iki üç dört"), "{found}");
    assert!(found.contains("kalan satır") && found.contains("denetim içindeki satır"));
    for gone in ["SİLİNDİ", "ESKİ YER", "SİLİNEN SATIR"] {
        assert!(!found.contains(gone), "{gone}");
    }
    for code in [
        "docx.tracked_insertion_accepted",
        "docx.tracked_deletion_omitted",
        "docx.comments_omitted",
    ] {
        assert_eq!(
            severity(&result, code),
            Some(DiagnosticSeverity::Warning),
            "{code}"
        );
    }
    assert!(!codes(&result).contains(&"docx.text_not_converted"));
}

#[test]
fn equations_and_ruby_are_written_once_and_in_reading_order() {
    let r = |text: &str| format!("<m:r><m:t>{text}</m:t></m:r>");
    let body = [
        p(&format!(
            "<m:oMath>{}<m:f><m:num>{}</m:num><m:den>{}</m:den></m:f><m:sSup><m:e>{}</m:e><m:sup>{}</m:sup></m:sSup><m:rad><m:deg/><m:e>{}</m:e></m:rad></m:oMath>",
            r("x="),
            r("a+b"),
            r("2"),
            r("c"),
            r("2"),
            r("d")
        )),
        p(&format!(
            "<w:r><w:ruby><w:rubyBase>{}</w:rubyBase><w:rt>{}</w:rt></w:ruby></w:r>",
            t("漢字"),
            t("kanji")
        )),
    ]
    .concat();
    let result = convert(&body, &[]);
    let lines: Vec<String> = text(&result).lines().map(str::to_string).collect();
    assert_eq!(lines[0], "x=(a+b)/2c²√(d)");
    assert!(
        lines[1].starts_with("漢字") && lines[1].ends_with("(kanji)"),
        "{lines:?}"
    );
    assert!(codes(&result).contains(&"docx.math_equation_flattened"));
    assert!(codes(&result).contains(&"docx.ruby_flattened"));
}

#[test]
fn unknown_elements_are_reported_and_keep_their_text() {
    let body = [
        p(&format!("<w:yeniOge>{}</w:yeniOge>", t("satır içi"))),
        format!("<w:bilinmeyen>{}</w:bilinmeyen>", p(&t("blok içi"))),
    ]
    .concat();
    let result = convert(&body, &[]);
    let found = text(&result);
    // Once, not twice: an earlier version repeated the text of such elements.
    assert_eq!(found.matches("satır içi").count(), 1);
    assert_eq!(found.matches("blok içi").count(), 1);
    assert!(codes(&result).contains(&"docx.unsupported_inline"));
    assert!(codes(&result).contains(&"docx.unsupported_block"));

    let result = convert(
        &format!(r#"{}<w:altChunk r:id="rX"/>"#, p(&t("Metin"))),
        &[],
    );
    assert_eq!(
        severity(&result, "docx.embedded_document_omitted"),
        Some(DiagnosticSeverity::Error)
    );
    assert!(!result.is_acceptable());
}

// ---------------------------------------------------------------------------------------------
// DOCX: lists, notes, sections, tables
// ---------------------------------------------------------------------------------------------

fn item(num: &str, level: usize, text: &str) -> String {
    format!(
        r#"<w:p><w:pPr><w:numPr><w:ilvl w:val="{level}"/><w:numId w:val="{num}"/></w:numPr></w:pPr>{}</w:p>"#,
        t(text)
    )
}

#[test]
fn list_numbers_match_word() {
    let level = |index: usize, format: &str, text: &str, more: &str| {
        format!(
            r#"<w:lvl w:ilvl="{index}"><w:start w:val="1"/><w:numFmt w:val="{format}"/>{more}<w:lvlText w:val="{text}"/><w:pPr><w:ind w:left="{}" w:hanging="360"/></w:pPr></w:lvl>"#,
            720 * (index + 1)
        )
    };
    let numbering = word_part(
        "numbering",
        &format!(
            r#"<w:abstractNum w:abstractNumId="1">{}{}</w:abstractNum><w:abstractNum w:abstractNumId="2">{}</w:abstractNum><w:abstractNum w:abstractNumId="3">{}</w:abstractNum><w:num w:numId="1"><w:abstractNumId w:val="1"/></w:num><w:num w:numId="2"><w:abstractNumId w:val="2"/></w:num><w:num w:numId="3"><w:abstractNumId w:val="1"/><w:lvlOverride w:ilvl="0"><w:startOverride w:val="1"/></w:lvlOverride></w:num><w:num w:numId="4"><w:abstractNumId w:val="3"/></w:num>"#,
            level(0, "decimal", "%1.", ""),
            level(1, "decimal", "%1.%2.", ""),
            level(0, "lowerLetter", "%1)", ""),
            level(0, "upperRoman", "MADDE %1 -", r#"<w:suff w:val="space"/>"#),
        ),
    );
    let body = [
        item("1", 0, "bir"),
        item("1", 1, "bir bir"),
        item("1", 1, "bir iki"),
        item("1", 0, "iki"),
        item("1", 1, "iki bir"),
        item("2", 0, "a şıkkı"),
        item("2", 0, "b şıkkı"),
        item("3", 0, "yeniden bir"),
        item("4", 0, "Konu"),
        item("4", 0, "Kapsam"),
    ]
    .concat();
    let result = convert(&body, &[("word/numbering.xml", numbering.as_bytes())]);
    let doc = read(&result);
    let mut lines = Vec::new();
    let mut lists: Vec<(String, u32)> = Vec::new();
    for block in &doc.body {
        let Block::Paragraph(p) = block else { continue };
        let text = p.plain_text().replace('\t', " ").trim().to_string();
        match &p.style.list {
            // Numbered by the editor, which counts per list id.
            Some(list) if list.kind == ListKind::Numbered => {
                let count = match lists.iter_mut().find(|(id, _)| *id == list.list_id) {
                    Some((_, count)) => {
                        *count += 1;
                        *count
                    }
                    None => {
                        lists.push((list.list_id.clone(), 1));
                        1
                    }
                };
                lines.push(format!("{count}. {text}"));
            }
            _ => lines.push(text),
        }
    }
    assert_eq!(
        lines,
        [
            "1. bir",
            "1.1. bir bir",
            "1.2. bir iki",
            "2. iki",
            "2.1. iki bir",
            "a) a şıkkı",
            "b) b şıkkı",
            "1. yeniden bir",
            "MADDE I - Konu",
            "MADDE II - Kapsam",
        ]
    );
    assert!(result.is_acceptable(), "{:?}", codes(&result));
}

#[test]
fn notes_keep_their_number_in_the_text_and_at_the_end() {
    let reference = |id: u32| format!(r#"<w:r><w:footnoteReference w:id="{id}"/></w:r>"#);
    let note = |id: u32, text: &str| {
        format!(
            r#"<w:footnote w:id="{id}"><w:p><w:r><w:footnoteRef/></w:r>{}</w:p></w:footnote>"#,
            t(text)
        )
    };
    let notes = word_part(
        "footnotes",
        &format!(
            r#"<w:footnote w:type="separator" w:id="-1"><w:p/></w:footnote>{}{}"#,
            note(5, " ikinci dipnot"),
            note(9, " ilk dipnot")
        ),
    );
    let body = [
        p(&format!("{}{}", t("Karar"), reference(9))),
        p(&format!("{}{}", t("Gerekçe"), reference(5))),
    ]
    .concat();
    let result = convert(&body, &[("word/footnotes.xml", notes.as_bytes())]);
    let lines: Vec<String> = text(&result).lines().map(str::to_string).collect();
    assert_eq!(
        lines,
        [
            "Karar¹",
            "Gerekçe²",
            "Dipnotlar",
            "¹ ilk dipnot",
            "² ikinci dipnot"
        ]
    );
    let result = convert(&p(&reference(1)), &[]);
    assert_eq!(
        severity(&result, "docx.note_text_missing"),
        Some(DiagnosticSeverity::Error)
    );
}

#[test]
fn section_changes_are_reported_and_continuous_sections_stay_on_the_page() {
    let section = |kind: &str, header: &str, more: &str| {
        format!(
            r#"<w:sectPr><w:headerReference w:type="default" r:id="{header}"/><w:type w:val="{kind}"/><w:pgSz w:w="11906" w:h="16838"/>{more}</w:sectPr>"#
        )
    };
    let ends =
        |section: &str, text: &str| format!("<w:p><w:pPr>{section}</w:pPr>{}</w:p>", t(text));
    let relationships = rels(&[
        ("rOne", "header", "header1.xml"),
        ("rTwo", "header", "header2.xml"),
        ("rGone", "header", "header3.xml"),
    ]);
    let one = word_part("hdr", &p(&t("BİRİNCİ BÖLÜM")));
    let two = word_part("hdr", &p(&t("İKİNCİ BÖLÜM")));
    let parts: [(&str, &[u8]); 3] = [
        ("word/_rels/document.xml.rels", relationships.as_bytes()),
        ("word/header1.xml", one.as_bytes()),
        ("word/header2.xml", two.as_bytes()),
    ];

    let body = format!(
        "{}{}{}",
        ends(&section("nextPage", "rOne", ""), "a"),
        p(&t("b")),
        section("continuous", "rTwo", r#"<w:cols w:num="2"/>"#)
    );
    let result = convert(&body, &parts);
    assert_eq!(result.source_stats.page_breaks, 0);
    let found = text(&result);
    assert!(found.contains("BİRİNCİ BÖLÜM") && found.contains("İKİNCİ BÖLÜM"));
    for code in ["docx.section_headers_differ", "docx.columns_flattened"] {
        assert_eq!(
            severity(&result, code),
            Some(DiagnosticSeverity::Warning),
            "{code}"
        );
    }

    let body = format!(
        "{}{}{}",
        ends(&section("nextPage", "rOne", ""), "a"),
        p(&t("b")),
        section("nextPage", "rOne", "")
    );
    let result = convert(&body, &parts);
    assert_eq!(result.source_stats.page_breaks, 1);
    assert!(!codes(&result).contains(&"docx.section_headers_differ"));

    let result = convert(
        &format!("{}{}", p(&t("a")), section("nextPage", "rGone", "")),
        &parts,
    );
    assert_eq!(
        severity(&result, "docx.header_part_missing"),
        Some(DiagnosticSeverity::Error)
    );
}

#[test]
fn more_headers_than_can_be_carried_over_are_an_error() {
    let mut entries = Vec::new();
    let mut parts: Vec<(String, String)> = Vec::new();
    let mut body = String::new();
    for index in 0..20 {
        entries.push((format!("r{index}"), format!("header{index}.xml")));
        parts.push((
            format!("word/header{index}.xml"),
            word_part("hdr", &p(&t(&format!("Üst bilgi {index}")))),
        ));
        body += &format!(
            r#"<w:p><w:pPr><w:sectPr><w:headerReference w:type="default" r:id="r{index}"/></w:sectPr></w:pPr>{}</w:p>"#,
            t("x")
        );
    }
    let relationships = rels(
        &entries
            .iter()
            .map(|(id, target)| (id.as_str(), "header", target.as_str()))
            .collect::<Vec<_>>(),
    );
    let mut all: Vec<(&str, &[u8])> =
        vec![("word/_rels/document.xml.rels", relationships.as_bytes())];
    all.extend(
        parts
            .iter()
            .map(|(name, xml)| (name.as_str(), xml.as_bytes())),
    );
    let result = convert(&body, &all);
    assert_eq!(
        severity(&result, "docx.header_variants_dropped"),
        Some(DiagnosticSeverity::Error)
    );
    assert!(!result.is_acceptable());
}

#[test]
fn the_page_setup_of_the_larger_part_wins() {
    let landscape =
        r#"<w:sectPr><w:pgSz w:w="16838" w:h="11906" w:orient="landscape"/></w:sectPr>"#;
    let portrait = r#"<w:sectPr><w:pgSz w:w="11906" w:h="16838"/></w:sectPr>"#;
    let body = format!(
        "{}<w:p><w:pPr>{portrait}</w:pPr></w:p>{}{landscape}",
        p(&t("ana metin")).repeat(10),
        p(&t("yatay ek"))
    );
    let result = convert(&body, &[]);
    let layout = read(&result).page_layout;
    assert!(layout.width_pt < layout.height_pt);
    assert_eq!(
        severity(&result, "docx.section_layout_unified"),
        Some(DiagnosticSeverity::Warning)
    );
}

#[test]
fn tables_have_only_the_lines_they_have_in_word() {
    let outer = r#"<w:tblPr><w:tblBorders><w:top w:val="single" w:sz="8"/><w:left w:val="single" w:sz="8"/><w:bottom w:val="single" w:sz="8"/><w:right w:val="single" w:sz="8"/></w:tblBorders></w:tblPr>"#;
    let body = format!(
        r#"<w:tbl>{outer}<w:tblGrid><w:gridCol w:w="3000"/><w:gridCol w:w="3000"/></w:tblGrid><w:tr>{}{}</w:tr><w:tr>{}{}</w:tr></w:tbl>"#,
        cell("", "a"),
        cell("", "b"),
        cell("", "c"),
        cell("", "d")
    );
    let result = convert(&body, &[]);
    let doc = read(&result);
    let first = &tables(&doc.body)[0].rows[0].cells[0].borders;
    let visible = |edge: Option<udfora_document::BorderEdge>| edge.is_some_and(|e| e.is_visible());
    assert!(visible(first.top) && visible(first.left));
    assert!(!visible(first.bottom) && !visible(first.right), "{first:?}");
    assert!(result.is_acceptable(), "{:?}", codes(&result));
}

#[test]
fn table_styles_format_the_header_row() {
    let styles = word_part(
        "styles",
        r#"<w:style w:type="table" w:styleId="Koyu"><w:tblPr/><w:tblStylePr w:type="firstRow"><w:rPr><w:b/><w:color w:val="FFFFFF"/></w:rPr><w:tcPr><w:shd w:val="clear" w:fill="1F3864"/></w:tcPr></w:tblStylePr></w:style>"#,
    );
    let body = format!(
        r#"<w:tbl><w:tblPr><w:tblStyle w:val="Koyu"/><w:tblLook w:firstRow="1"/></w:tblPr><w:tblGrid><w:gridCol w:w="3000"/></w:tblGrid><w:tr>{}</w:tr><w:tr>{}</w:tr></w:tbl>"#,
        cell("", "Başlık"),
        cell("", "Değer")
    );
    let result = with_styles(&body, &styles);
    let doc = read(&result);
    let bold: Vec<Option<bool>> = tables(&doc.body)[0]
        .rows
        .iter()
        .map(|row| match &row.cells[0].blocks[0] {
            Block::Paragraph(p) => p.inlines.iter().find_map(|i| match i {
                Inline::TextRun(run) => run.style.bold,
                _ => None,
            }),
            _ => None,
        })
        .collect();
    assert_eq!(bold[0], Some(true));
    assert_ne!(bold[1], Some(true));
    // The white text of the header row stays visible without the dark cell colour.
    assert!(codes(&result).contains(&"udf.light_text_on_unshaded_cell_remapped"));
}

#[path = "../../../tests/regression/audit.rs"]
mod audit;

#[path = "../../../tests/regression/docx04.rs"]
mod docx04;
