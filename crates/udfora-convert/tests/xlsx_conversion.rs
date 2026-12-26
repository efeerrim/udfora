mod common;

#[path = "../../../tests/regression/spreadsheet.rs"]
mod spreadsheet;

use std::time::{Duration, Instant};

use common::{build_zip, make_synthetic_png, read_content_xml};
use udfora_convert::{ConversionOptions, ConversionResult, ConvertError, convert_bytes};
use udfora_core::{DiagnosticSeverity, SourceFormat};
use udfora_document::{
    Block, Color, ColumnWidth, Document, Inline, PageOrientation, Paragraph, Table, TableCell,
    TextAlignment,
};

const MAIN: &str = "http://schemas.openxmlformats.org/spreadsheetml/2006/main";
const REL: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
const PKG: &str = "http://schemas.openxmlformats.org/package/2006/relationships";
const DRAWING_NS: &str = r#"xmlns:xdr="http://schemas.openxmlformats.org/drawingml/2006/spreadsheetDrawing" xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main" xmlns:c="http://schemas.openxmlformats.org/drawingml/2006/chart" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships""#;

/// A sheet given by its `<worksheet>` children, with optional relationships.
#[derive(Default, Clone)]
struct Sheet {
    xml: String,
    state: &'static str,
    rels: String,
}

fn sheet(xml: impl Into<String>) -> Sheet {
    Sheet {
        xml: xml.into(),
        ..Sheet::default()
    }
}

/// `<sheetData>` around the given rows.
fn data(rows: &str) -> String {
    format!("<sheetData>{rows}</sheetData>")
}

/// Rows in columns that are wide enough for their text.
fn wide_columns(rows: &str) -> String {
    format!(
        r#"<cols><col min="1" max="2" width="36" customWidth="1"/></cols>{}"#,
        data(rows)
    )
}

fn text_cell(reference: &str, text: &str) -> String {
    format!(r#"<c r="{reference}" t="inlineStr"><is><t xml:space="preserve">{text}</t></is></c>"#)
}

#[derive(Clone)]
struct Book {
    sheets: Vec<Sheet>,
    language: &'static str,
    styles: String,
    shared: String,
    names: String,
    parts: Vec<(String, Vec<u8>)>,
}

impl Book {
    /// A workbook that states a Turkish region, as Turkish Excel and LibreOffice files do.
    fn new(sheets: Vec<Sheet>) -> Self {
        Self {
            sheets,
            language: "tr-TR",
            styles: String::new(),
            shared: String::new(),
            names: String::new(),
            parts: Vec::new(),
        }
    }

    fn part(mut self, name: &str, bytes: impl Into<Vec<u8>>) -> Self {
        self.parts.push((name.to_string(), bytes.into()));
        self
    }

    fn zip(&self) -> Vec<u8> {
        let header = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>"#;
        let mut parts: Vec<(String, Vec<u8>)> = vec![
            (
                "[Content_Types].xml".into(),
                format!(r#"{header}<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Default Extension="xml" ContentType="application/xml"/><Override PartName="/xl/workbook.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.sheet.main+xml"/></Types>"#).into(),
            ),
            (
                "_rels/.rels".into(),
                format!(r#"{header}<Relationships xmlns="{PKG}"><Relationship Id="rId1" Type="{REL}/officeDocument" Target="xl/workbook.xml"/></Relationships>"#).into(),
            ),
            (
                "docProps/core.xml".into(),
                format!(r#"{header}<cp:coreProperties xmlns:cp="http://schemas.openxmlformats.org/package/2006/metadata/core-properties" xmlns:dc="http://purl.org/dc/elements/1.1/"><dc:language>{}</dc:language></cp:coreProperties>"#, self.language).into(),
            ),
            (
                "xl/styles.xml".into(),
                format!(r#"{header}<styleSheet xmlns="{MAIN}">{}</styleSheet>"#, self.styles).into(),
            ),
            (
                "xl/sharedStrings.xml".into(),
                format!(r#"{header}<sst xmlns="{MAIN}">{}</sst>"#, self.shared).into(),
            ),
        ];
        let mut list = String::new();
        let mut rels = format!(
            r#"<Relationship Id="rS" Type="{REL}/styles" Target="styles.xml"/><Relationship Id="rT" Type="{REL}/sharedStrings" Target="sharedStrings.xml"/>"#
        );
        for (index, sheet) in self.sheets.iter().enumerate() {
            let n = index + 1;
            let state = match sheet.state {
                "" => String::new(),
                other => format!(r#" state="{other}""#),
            };
            list.push_str(&format!(
                r#"<sheet name="Sayfa{n}" sheetId="{n}"{state} r:id="rId{n}"/>"#
            ));
            rels.push_str(&format!(
                r#"<Relationship Id="rId{n}" Type="{REL}/worksheet" Target="worksheets/sheet{n}.xml"/>"#
            ));
            parts.push((
                format!("xl/worksheets/sheet{n}.xml"),
                format!(
                    r#"{header}<worksheet xmlns="{MAIN}" xmlns:r="{REL}">{}</worksheet>"#,
                    sheet.xml
                )
                .into(),
            ));
            if !sheet.rels.is_empty() {
                parts.push((
                    format!("xl/worksheets/_rels/sheet{n}.xml.rels"),
                    format!(
                        r#"{header}<Relationships xmlns="{PKG}">{}</Relationships>"#,
                        sheet.rels
                    )
                    .into(),
                ));
            }
        }
        parts.push((
            "xl/workbook.xml".into(),
            format!(
                r#"{header}<workbook xmlns="{MAIN}" xmlns:r="{REL}"><sheets>{list}</sheets><definedNames>{}</definedNames></workbook>"#,
                self.names
            )
            .into(),
        ));
        parts.push((
            "xl/_rels/workbook.xml.rels".into(),
            format!(r#"{header}<Relationships xmlns="{PKG}">{rels}</Relationships>"#).into(),
        ));
        for (name, bytes) in &self.parts {
            parts.retain(|(existing, _)| existing != name);
            parts.push((name.clone(), bytes.clone()));
        }
        let entries: Vec<(&str, &[u8])> = parts
            .iter()
            .map(|(name, bytes)| (name.as_str(), bytes.as_slice()))
            .collect();
        build_zip(&entries)
    }

    fn convert(&self) -> ConversionResult {
        self.try_convert().expect("workbook converts")
    }

    fn try_convert(&self) -> Result<ConversionResult, ConvertError> {
        convert_bytes(&self.zip(), &ConversionOptions::default())
    }
}

fn severity(result: &ConversionResult, code: &str) -> Option<DiagnosticSeverity> {
    let found = result.diagnostics.iter().find(|d| d.code == code)?;
    assert!(!found.message_en.is_empty() && !found.message_tr.is_empty());
    Some(found.severity)
}

#[track_caller]
fn assert_reported(result: &ConversionResult, code: &str, expected: DiagnosticSeverity) {
    let codes: Vec<&str> = result.diagnostics.iter().map(|d| d.code.as_str()).collect();
    assert_eq!(
        severity(result, code),
        Some(expected),
        "{code} in {codes:?}"
    );
}

fn tables(document: &Document) -> Vec<&Table> {
    document
        .body
        .iter()
        .filter_map(|block| match block {
            Block::Table(table) => Some(table),
            _ => None,
        })
        .collect()
}

fn cell_text(cell: &TableCell) -> String {
    let lines: Vec<String> = cell
        .blocks
        .iter()
        .filter_map(|block| match block {
            Block::Paragraph(p) => Some(p.plain_text()),
            _ => None,
        })
        .collect();
    lines.join("\n")
}

/// Cell texts of every table, row by row.
fn grid(document: &Document) -> Vec<Vec<String>> {
    tables(document)
        .iter()
        .flat_map(|t| &t.rows)
        .map(|row| row.cells.iter().map(cell_text).collect())
        .collect()
}

fn paragraph(cell: &TableCell) -> &Paragraph {
    match &cell.blocks[0] {
        Block::Paragraph(p) => p,
        other => panic!("expected a paragraph, got {other:?}"),
    }
}

fn images(blocks: &[Block]) -> usize {
    blocks
        .iter()
        .map(|block| match block {
            Block::Paragraph(p) => p
                .inlines
                .iter()
                .filter(|i| matches!(i, Inline::Image(_)))
                .count(),
            Block::Table(t) => t
                .rows
                .iter()
                .flat_map(|r| &r.cells)
                .map(|c| images(&c.blocks))
                .sum(),
            _ => 0,
        })
        .sum()
}

#[test]
fn turkish_text_rich_runs_and_formatted_values_reach_the_udf_unchanged() {
    let mut book = Book::new(vec![
        sheet(wide_columns(
            r#"<row r="1"><c r="A1" t="s"><v>0</v></c><c r="B1" t="s"><v>1</v></c></row>
               <row r="2"><c r="A2" s="1"><v>1234567.891</v></c><c r="B2" s="2"><v>45520</v></c></row>
               <row r="3"><c r="A3" t="b"><v>1</v></c><c r="B3" t="e"><v>#N/A</v></c></row>
               <row r="4"><c r="A4" t="str"><f>A1</f><v>satır bir_x000D_
satır iki</v></c><c r="B4"><v>0.30000000000000004</v></c></row>"#,
        )),
        sheet(data(&format!(
            r#"<row r="1">{}</row>"#,
            text_cell("A1", "İkinci sayfa: ığüşöç İĞÜŞÖÇ")
        ))),
    ]);
    book.shared = r#"<si><t>Şikâyetçi ĞÜŞİÖÇ ğüşıöç &amp; &lt;ek&gt;</t></si>
        <si><r><t xml:space="preserve">Toplam </t></r><r><rPr><b/><color rgb="FFFF0000"/><sz val="14"/><rFont val="Arial"/></rPr><t>tutar</t></r></si>"#
        .into();
    book.styles =
        r##"<numFmts><numFmt numFmtId="170" formatCode="#,##0.00\ &quot;₺&quot;"/></numFmts>
        <fonts><font><sz val="11"/><name val="Calibri"/></font></fonts>
        <cellXfs><xf/><xf numFmtId="170"/><xf numFmtId="14"/></cellXfs>"##
            .into();
    let result = book.convert();

    assert_eq!(result.source_format, SourceFormat::Xlsx);
    assert!(result.is_acceptable(), "{:?}", result.diagnostics);
    assert_eq!(
        grid(&result.intermediate_document),
        [
            vec!["Şikâyetçi ĞÜŞİÖÇ ğüşıöç & <ek>", "Toplam tutar"],
            vec!["1.234.567,89 ₺", "16.08.2024"],
            vec!["DOĞRU", "#YOK"],
            vec!["satır bir\nsatır iki", "0,3"],
            vec!["İkinci sayfa: ığüşöç İĞÜŞÖÇ"],
        ]
    );

    let first = tables(&result.intermediate_document)[0];
    let runs: Vec<(String, bool)> = paragraph(&first.rows[0].cells[1])
        .inlines
        .iter()
        .filter_map(|i| match i {
            Inline::TextRun(run) => Some((run.text.clone(), run.style.bold.unwrap_or(false))),
            _ => None,
        })
        .collect();
    assert_eq!(runs, [("Toplam ".into(), false), ("tutar".into(), true)]);

    let content = read_content_xml(&result.udf_bytes);
    for text in [
        "Şikâyetçi ĞÜŞİÖÇ ğüşıöç & <ek>",
        "1.234.567,89 ₺",
        "16.08.2024",
        "İkinci sayfa: ığüşöç İĞÜŞÖÇ",
    ] {
        assert!(content.contains(text), "{text:?} is missing from the UDF");
    }
}

#[test]
fn a_formula_shows_its_stored_result_and_a_missing_result_blocks_the_output() {
    let stored = Book::new(vec![sheet(data(
        r#"<row r="1"><c r="A1"><f>SUM(B1:B9)*2</f><v>84</v></c></row>"#,
    ))])
    .convert();
    assert_eq!(grid(&stored.intermediate_document), [["84"]]);
    assert!(stored.is_acceptable());

    let missing = Book::new(vec![sheet(data(
        r#"<row r="1"><c r="A1"><f>SUM(B1:B9)*2</f></c><c r="B1"><v>7</v></c></row>"#,
    ))])
    .convert();
    assert_reported(
        &missing,
        "xlsx.formula_without_value",
        DiagnosticSeverity::Error,
    );
    assert!(missing.ensure_writable(false).is_err());
    let text = missing.intermediate_document.plain_text();
    assert!(
        !text.contains("SUM"),
        "the formula itself must not be shown"
    );
}

#[test]
fn a_format_that_cannot_be_rendered_blocks_the_output_instead_of_guessing() {
    let mut book = Book::new(vec![sheet(data(
        r#"<row r="1"><c r="A1" s="1"><v>45520</v></c></row>"#,
    ))]);
    book.styles = r#"<numFmts><numFmt numFmtId="170" formatCode="[$-1070000]d/mm/yyyy"/></numFmts><cellXfs><xf/><xf numFmtId="170"/></cellXfs>"#.into();
    let result = book.convert();
    assert_reported(
        &result,
        "xlsx.number_format_unsupported",
        DiagnosticSeverity::Error,
    );
    assert_eq!(grid(&result.intermediate_document), [["45520"]]);
}

#[test]
fn an_unstated_region_uses_dates_that_cannot_be_misread_and_says_so() {
    let mut book = Book::new(vec![sheet(data(
        r#"<row r="1"><c r="A1" s="1"><v>45296</v></c><c r="B1"><v>1.5</v></c><c r="C1" t="b"><v>0</v></c></row>"#,
    ))]);
    book.styles = r#"<cellXfs><xf/><xf numFmtId="14"/></cellXfs>"#.into();
    for (language, expected) in [
        ("", ["2024-01-05", "1.5", "FALSE"]),
        ("en-GB", ["1/5/2024", "1.5", "FALSE"]),
        ("tr-TR", ["05.01.2024", "1,5", "YANLIŞ"]),
    ] {
        book.language = language;
        let result = book.convert();
        assert_eq!(grid(&result.intermediate_document), [expected]);
        let reported = severity(&result, "xlsx.region_unstated").is_some();
        assert_eq!(reported, language.is_empty(), "{language:?}");
    }
}

#[test]
fn hidden_sheets_rows_and_columns_stay_out_and_are_reported() {
    let mut hidden = sheet(data(&format!(
        r#"<row r="1">{}</row>"#,
        text_cell("A1", "GİZLİ SAYFA")
    )));
    hidden.state = "veryHidden";
    let visible = sheet(format!(
        r#"<cols><col min="2" max="2" width="10" hidden="1"/></cols>{}"#,
        data(&format!(
            r#"<row r="1">{}{}{}</row><row r="2" hidden="1">{}</row><row r="3">{}</row>"#,
            text_cell("A1", "açık"),
            text_cell("B1", "GİZLİ SÜTUN"),
            text_cell("C1", "açık 2"),
            text_cell("A2", "GİZLİ SATIR"),
            text_cell("A3", "son"),
        ))
    ));
    let result = Book::new(vec![hidden, visible]).convert();
    assert_eq!(
        grid(&result.intermediate_document),
        [["açık", "açık 2"], ["son", ""]]
    );
    assert_reported(
        &result,
        "xlsx.hidden_sheet_excluded",
        DiagnosticSeverity::Warning,
    );
    assert_reported(
        &result,
        "xlsx.hidden_cells_excluded",
        DiagnosticSeverity::Warning,
    );
    assert!(!read_content_xml(&result.udf_bytes).contains("GİZLİ"));
}

const BORDER_STYLES: &str = r#"<fonts><font><sz val="11"/></font></fonts>
    <borders><border/>
      <border><left style="thin"><color rgb="FF0000FF"/></left><top style="thick"/></border>
      <border><right style="medium"/><bottom style="double"/></border></borders>
    <cellXfs><xf/><xf borderId="1" applyAlignment="1"><alignment horizontal="center" vertical="top"/></xf><xf borderId="2"/></cellXfs>"#;

#[test]
fn a_merged_region_keeps_its_span_and_the_outline_stored_in_its_edge_cells() {
    let mut book = Book::new(vec![sheet(format!(
        r#"{}<mergeCells><mergeCell ref="A1:B2"/></mergeCells>"#,
        data(
            r#"<row r="1"><c r="A1" s="1"><v>5</v></c><c r="B1" s="2"/><c r="C1"><v>1</v></c></row>
               <row r="2"><c r="A2" s="1"/><c r="B2" s="2"/><c r="C2"><v>2</v></c></row>"#
        )
    ))]);
    book.styles = BORDER_STYLES.into();
    let result = book.convert();
    assert!(result.is_acceptable(), "{:?}", result.diagnostics);
    let table = tables(&result.intermediate_document)[0];
    let merged = &table.rows[0].cells[0];
    assert_eq!((merged.row_span, merged.col_span), (2, 2));
    assert_eq!(
        paragraph(merged).style.alignment,
        Some(TextAlignment::Center)
    );
    let width = |edge: Option<udfora_document::BorderEdge>| edge.map(|e| e.width_pt);
    let borders = merged.borders;
    assert!(width(borders.top) > width(borders.left), "thick above thin");
    assert!(width(borders.right).is_some() && width(borders.bottom).is_some());
    assert_eq!(borders.left.map(|e| e.color), Color::from_hex("0000FF"));
    assert_eq!(cell_text(&table.rows[0].cells[1]), "1");
    assert_eq!(cell_text(&table.rows[1].cells[0]), "2");
}

#[test]
fn text_goes_left_numbers_right_and_errors_to_the_centre_unless_the_cell_says_otherwise() {
    let mut book = Book::new(vec![sheet(data(&format!(
        r#"<row r="1">{}<c r="B1"><v>1</v></c><c r="C1" t="e"><v>#DIV/0!</v></c><c r="D1" s="1"><v>1</v></c></row>"#,
        text_cell("A1", "ad")
    )))]);
    book.styles =
        r#"<cellXfs><xf/><xf applyAlignment="1"><alignment horizontal="left"/></xf></cellXfs>"#
            .into();
    let result = book.convert();
    let table = tables(&result.intermediate_document)[0];
    let alignments: Vec<TextAlignment> = table.rows[0]
        .cells
        .iter()
        .map(|c| paragraph(c).style.alignment.unwrap_or(TextAlignment::Left))
        .collect();
    assert_eq!(
        alignments,
        [
            TextAlignment::Left,
            TextAlignment::Right,
            TextAlignment::Center,
            TextAlignment::Left
        ]
    );
    assert_eq!(cell_text(&table.rows[0].cells[2]), "#SAYI/0!");
}

fn numbered_rows(rows: usize, columns: usize) -> String {
    let mut out = String::new();
    for r in 1..=rows {
        out.push_str(&format!(r#"<row r="{r}">"#));
        for c in 0..columns {
            let name = char::from(b'A' + u8::try_from(c).expect("few columns"));
            out.push_str(&text_cell(&format!("{name}{r}"), &format!("{name}{r}")));
        }
        out.push_str("</row>");
    }
    data(&out)
}

#[test]
fn print_area_titles_breaks_and_page_setup_are_honoured() {
    let mut book = Book::new(vec![sheet(format!(
        r#"{}<pageMargins left="1" right="0.5" top="0.75" bottom="0.75" header="0.3" footer="0.3"/><pageSetup paperSize="9" orientation="landscape"/><headerFooter><oddHeader>&amp;C&amp;"Arial,Bold"Bilirkişi Raporu</oddHeader><oddFooter>&amp;RSayfa &amp;P / &amp;N</oddFooter></headerFooter><rowBreaks count="1"><brk id="3" max="16383" man="1"/></rowBreaks>"#,
        numbered_rows(6, 4)
    ))]);
    book.names = r#"<definedName name="_xlnm.Print_Area" localSheetId="0">Sayfa1!$A$1:$C$5</definedName><definedName name="_xlnm.Print_Titles" localSheetId="0">Sayfa1!$1:$1</definedName>"#.into();
    let result = book.convert();
    let document = &result.intermediate_document;

    assert_eq!(
        grid(document),
        [
            ["A1", "B1", "C1"],
            ["A2", "B2", "C2"],
            ["A3", "B3", "C3"],
            ["A1", "B1", "C1"],
            ["A4", "B4", "C4"],
            ["A5", "B5", "C5"],
        ]
    );
    assert_eq!(
        document
            .body
            .iter()
            .filter(|b| matches!(b, Block::PageBreak))
            .count(),
        1
    );
    assert_reported(
        &result,
        "xlsx.outside_print_area",
        DiagnosticSeverity::Warning,
    );

    let page = &document.page_layout;
    assert_eq!(page.orientation, PageOrientation::Landscape);
    assert!(
        (page.margins.left_pt - 72.0).abs() < 0.1 && (page.margins.right_pt - 36.0).abs() < 0.1
    );
    assert!(
        document.headers[0].blocks.iter().any(
            |b| matches!(b, Block::Paragraph(p) if p.plain_text().contains("Bilirkişi Raporu"))
        )
    );
    let content = read_content_xml(&result.udf_bytes);
    assert!(content.contains("Bilirkişi Raporu"));
    assert!(
        document.footers[0]
            .blocks
            .iter()
            .any(|b| matches!(b, Block::Paragraph(p)
        if p.inlines.iter().any(|i| matches!(i, Inline::Field(f) if f.name.contains("PAGE")))))
    );
}

fn total_width(table: &Table) -> f64 {
    let points = |w: &ColumnWidth| match w {
        ColumnWidth::Points(points) => *points,
        other => panic!("column width is not in points: {other:?}"),
    };
    table.column_widths.iter().map(points).sum()
}

#[test]
fn a_wide_sheet_is_scaled_or_continued_but_never_cut_off() {
    for (width, code) in [
        (12, "xlsx.sheet_scaled_to_page"),
        (40, "xlsx.columns_split_across_pages"),
    ] {
        let result = Book::new(vec![sheet(format!(
            r#"<cols><col min="1" max="8" width="{width}" customWidth="1"/></cols>{}"#,
            numbered_rows(2, 8)
        ))])
        .convert();
        assert_reported(&result, code, DiagnosticSeverity::Warning);
        let document = &result.intermediate_document;
        for table in tables(document) {
            assert!(total_width(table) <= document.page_layout.printable_width_pt() + 0.5);
        }
        let mut cells: Vec<String> = grid(document).concat();
        cells.sort();
        let mut expected: Vec<String> = (0..8_u8)
            .flat_map(|c| (1..=2).map(move |r| format!("{}{r}", char::from(b'A' + c))))
            .collect();
        expected.sort();
        assert_eq!(cells, expected, "column width {width}");
        assert!(result.is_acceptable());
    }
}

/// A drawing part with one anchor per given object.
fn with_drawing(objects: &str, rels: &str) -> Book {
    let mut first = sheet(format!(
        r#"{}<drawing r:id="rD"/>"#,
        data(&format!(r#"<row r="1">{}</row>"#, text_cell("A1", "Ek 1")))
    ));
    first.rels = format!(
        r#"<Relationship Id="rD" Type="{REL}/drawing" Target="../drawings/drawing1.xml"/>"#
    );
    Book::new(vec![first])
        .part(
            "xl/drawings/drawing1.xml",
            format!(
                r#"<xdr:wsDr {DRAWING_NS}><xdr:oneCellAnchor><xdr:from><xdr:col>1</xdr:col><xdr:colOff>0</xdr:colOff><xdr:row>2</xdr:row><xdr:rowOff>0</xdr:rowOff></xdr:from><xdr:ext cx="635000" cy="317500"/>{objects}<xdr:clientData/></xdr:oneCellAnchor></xdr:wsDr>"#
            ),
        )
        .part(
            "xl/drawings/_rels/drawing1.xml.rels",
            format!(r#"<Relationships xmlns="{PKG}">{rels}</Relationships>"#),
        )
}

fn picture(blip: &str) -> String {
    format!(
        r#"<xdr:pic><xdr:nvPicPr><xdr:cNvPr id="2" name="Resim" descr="İmza örneği"/><xdr:cNvPicPr/></xdr:nvPicPr><xdr:blipFill><a:blip {blip}/><a:stretch><a:fillRect/></a:stretch></xdr:blipFill><xdr:spPr><a:prstGeom prst="rect"/></xdr:spPr></xdr:pic>"#
    )
}

#[test]
fn pictures_keep_their_size_and_a_lost_picture_blocks_the_output() {
    let image_rel = |target: &str, mode: &str| {
        format!(r#"<Relationship Id="rI" Type="{REL}/image" Target="{target}"{mode}/>"#)
    };
    let png = make_synthetic_png(40, 20, 10, 120, 40);
    let good = with_drawing(
        &picture(r#"r:embed="rI""#),
        &image_rel("../media/i.png", ""),
    )
    .part("xl/media/i.png", png.clone())
    .convert();
    assert!(good.is_acceptable(), "{:?}", good.diagnostics);
    assert_eq!(images(&good.intermediate_document.body), 1);
    assert_eq!(good.intermediate_document.resources.len(), 1);
    assert!(read_content_xml(&good.udf_bytes).contains("imageData"));

    let mut corrupt = png.clone();
    corrupt.truncate(png.len() / 2);
    let cases = [
        (
            with_drawing(
                &picture(r#"r:embed="rI""#),
                &image_rel("../media/i.png", ""),
            )
            .part("xl/media/i.png", corrupt),
            "xlsx.picture_format_unsupported",
        ),
        (
            with_drawing(
                &picture(r#"r:embed="rI""#),
                &image_rel("../media/yok.png", ""),
            ),
            "xlsx.picture_missing",
        ),
        (
            with_drawing(
                &picture(r#"r:link="rI""#),
                &image_rel("http://example.invalid/i.png", r#" TargetMode="External""#),
            ),
            "xlsx.external_picture_blocked",
        ),
        (
            with_drawing(
                &picture(r#"r:embed="rI""#),
                &image_rel("../media/i.emf", ""),
            )
            .part("xl/media/i.emf", b"\x01\0\0\0emf".to_vec()),
            "xlsx.picture_format_unsupported",
        ),
    ];
    for (book, code) in cases {
        let result = book.convert();
        assert_reported(&result, code, DiagnosticSeverity::Error);
        assert!(result.ensure_writable(false).is_err(), "{code}");
        assert_eq!(images(&result.intermediate_document.body), 0);
    }
}

#[test]
fn charts_and_diagrams_are_reported_as_lost_while_text_boxes_keep_their_text() {
    let frame = |uri: &str| {
        format!(
            r#"<xdr:graphicFrame><xdr:nvGraphicFramePr><xdr:cNvPr id="3" name="x"/><xdr:cNvGraphicFramePr/></xdr:nvGraphicFramePr><xdr:xfrm/><a:graphic><a:graphicData uri="{uri}"/></a:graphic></xdr:graphicFrame>"#
        )
    };
    for (uri, code) in [
        (
            "http://schemas.openxmlformats.org/drawingml/2006/chart",
            "xlsx.chart_dropped",
        ),
        (
            "http://schemas.openxmlformats.org/drawingml/2006/diagram",
            "xlsx.diagram_dropped",
        ),
    ] {
        let result = with_drawing(&frame(uri), "").convert();
        assert_reported(&result, code, DiagnosticSeverity::Error);
        assert!(result.ensure_writable(false).is_err());
    }

    let shape = r#"<xdr:sp><xdr:nvSpPr><xdr:cNvPr id="4" name="t"/><xdr:cNvSpPr/></xdr:nvSpPr><xdr:spPr/><xdr:txBody><a:bodyPr/><a:p><a:r><a:t>Şerh: ödenmiştir</a:t></a:r></a:p></xdr:txBody></xdr:sp>"#;
    let result = with_drawing(shape, "").convert();
    assert!(read_content_xml(&result.udf_bytes).contains("Şerh: ödenmiştir"));
    assert_reported(&result, "xlsx.text_box_moved", DiagnosticSeverity::Warning);
}

#[test]
fn links_comments_pivots_and_macros_are_kept_or_reported() {
    let mut first = sheet(format!(
        r#"{}<hyperlinks><hyperlink ref="A1" r:id="rH"/><hyperlink ref="A2" location="Sayfa1!A1"/></hyperlinks>"#,
        numbered_rows(2, 1)
    ));
    first.rels = format!(
        r#"<Relationship Id="rH" Type="{REL}/hyperlink" Target="https://example.invalid/karar" TargetMode="External"/>
           <Relationship Id="rC" Type="{REL}/comments" Target="../comments1.xml"/>
           <Relationship Id="rP" Type="{REL}/pivotTable" Target="../pivotTables/pivotTable1.xml"/>"#
    );
    let result = Book::new(vec![first])
        .part(
            "xl/comments1.xml",
            format!(r#"<comments xmlns="{MAIN}"><authors><author>x</author></authors><commentList><comment ref="A1" authorId="0"><text><t>not</t></text></comment></commentList></comments>"#),
        )
        .part("xl/pivotTables/pivotTable1.xml", format!(r#"<pivotTableDefinition xmlns="{MAIN}"/>"#))
        .part("xl/vbaProject.bin", b"\xD0\xCF\x11\xE0".to_vec())
        .convert();
    let table = tables(&result.intermediate_document)[0];
    assert!(
        paragraph(&table.rows[0].cells[0]).inlines.iter().any(
            |i| matches!(i, Inline::Hyperlink(h) if h.target == "https://example.invalid/karar")
        )
    );
    for code in [
        "xlsx.link_target_dropped",
        "xlsx.comments_not_included",
        "xlsx.pivot_table_flattened",
        "security.macros_ignored",
    ] {
        assert_reported(&result, code, DiagnosticSeverity::Warning);
    }
    assert!(result.is_acceptable());
}

#[test]
fn sparse_and_huge_references_cost_nothing() {
    let cases = [
        format!(
            r#"<dimension ref="A1:XFD1048576"/>{}"#,
            data(&format!(
                r#"<row r="1">{}</row><row r="1048576">{}</row>"#,
                text_cell("A1", "ilk"),
                text_cell("XFD1048576", "son"),
            ))
        ),
        format!(
            r#"<cols><col min="1" max="16384" width="9" style="1"/></cols>{}<mergeCells><mergeCell ref="A1:XFD1048576"/></mergeCells>"#,
            data(&format!(
                r#"<row r="1">{}</row>"#,
                text_cell("A1", "ilk son")
            ))
        ),
    ];
    for xml in cases {
        let mut book = Book::new(vec![sheet(xml)]);
        book.styles = BORDER_STYLES.into();
        let start = Instant::now();
        let result = book.convert();
        assert!(start.elapsed() < Duration::from_secs(5));
        let text = result.intermediate_document.plain_text();
        assert!(text.contains("ilk") && text.contains("son"), "{text:?}");
        assert!(result.intermediate_document.stats().table_cells < 5_000);
    }
}

#[test]
fn hostile_workbooks_are_refused() {
    let one = || Book::new(vec![sheet(numbered_rows(1, 1))]);
    let entity = r#"<!DOCTYPE worksheet [<!ENTITY x SYSTEM "file:///nonexistent">]>"#;
    let deep = format!("{}{}", "<a>".repeat(5_000), "</a>".repeat(5_000));
    let breaks: String = (1..5_000)
        .map(|i| format!(r#"<brk id="{i}" man="1"/>"#))
        .collect();
    let overlaps: String = (1..40)
        .map(|i| format!(r#"<mergeCell ref="A{i}:B{}"/>"#, i + 1))
        .collect();
    let cases: Vec<(&str, Book)> = vec![
        (
            "external entity",
            one().part(
                "xl/worksheets/sheet1.xml",
                format!(r#"{entity}<worksheet xmlns="{MAIN}"><sheetData><row r="1"><c r="A1" t="inlineStr"><is><t>&x;</t></is></c></row></sheetData></worksheet>"#),
            ),
        ),
        (
            "document type in a drawing",
            with_drawing("", "").part(
                "xl/drawings/drawing1.xml",
                format!("{entity}<xdr:wsDr {DRAWING_NS}/>"),
            ),
        ),
        (
            "target outside the package",
            one().part(
                "xl/_rels/workbook.xml.rels",
                format!(r#"<Relationships xmlns="{PKG}"><Relationship Id="rId1" Type="{REL}/worksheet" Target="../../../../outside.xml"/></Relationships>"#),
            ),
        ),
        ("deep nesting", Book::new(vec![sheet(deep)])),
        (
            "thousands of page breaks",
            Book::new(vec![sheet(format!(
                "{}<rowBreaks>{breaks}</rowBreaks>",
                numbered_rows(1, 1)
            ))]),
        ),
        (
            "overlapping merges",
            Book::new(vec![sheet(format!(
                "{}<mergeCells>{overlaps}</mergeCells>",
                numbered_rows(1, 1)
            ))]),
        ),
        (
            "empty sheet part",
            one().part("xl/worksheets/sheet1.xml", Vec::new()),
        ),
    ];
    for (name, book) in cases {
        assert!(book.try_convert().is_err(), "{name} was accepted");
    }
}

/// One shared string used by many cells must not multiply into gigabytes of output.
#[test]
fn shared_string_amplification_is_stopped_by_the_text_budget() {
    let mut rows = String::new();
    for r in 1..=3_000 {
        rows.push_str(&format!(r#"<row r="{r}">"#));
        for c in b'A'..=b'Z' {
            rows.push_str(&format!(
                r#"<c r="{}{r}" t="s"><v>0</v></c>"#,
                char::from(c)
            ));
        }
        rows.push_str("</row>");
    }
    let mut book = Book::new(vec![sheet(data(&rows))]);
    book.shared = format!("<si><t>{}</t></si>", "çok uzun ".repeat(4_000));
    let start = Instant::now();
    assert!(book.try_convert().is_err());
    assert!(start.elapsed() < Duration::from_secs(20));
}

#[test]
fn damaged_files_never_panic_and_never_lose_content_quietly() {
    let mut book = Book::new(vec![sheet(format!(
        r#"{}<mergeCells><mergeCell ref="A1:B1"/></mergeCells>"#,
        numbered_rows(3, 3)
    ))]);
    book.styles = BORDER_STYLES.into();
    let zip = book.zip();
    for cut in (0..zip.len()).step_by(61) {
        let result = convert_bytes(&zip[..cut], &ConversionOptions::default());
        assert!(result.is_err(), "a file cut at byte {cut} was accepted");
    }

    let odd = [
        r#"<row r="1"><c r="A1"><v>on iki</v></c></row>"#,
        r#"<row r="1"><c r="A1" t="s"><v>99</v></c></row>"#,
        r#"<row r="1"><c r="A1" t="yeni"><v>5</v></c></row>"#,
        r#"<row r="1"><c r="A1"><v>NaN</v></c></row>"#,
    ];
    for row in odd {
        let result = Book::new(vec![sheet(data(row))]).convert();
        assert_reported(&result, "xlsx.unreadable_value", DiagnosticSeverity::Error);
    }
}

#[test]
fn audit_auto_preserves_cell_text_when_print_layout_can_clip_a_column() {
    let mut rows = String::new();
    for row in 1..=60 {
        rows.push_str(&format!(r#"<row r="{row}"><c r="A{row}" t="inlineStr"><is><t>Şüpheli İĞÜÖÇ ığüşöç {row}</t></is></c><c r="B{row}"><v>{row}</v></c></row>"#));
    }
    let body = format!(
        r#"<cols><col min="1" max="1" width="7" customWidth="1"/></cols>{}<headerFooter><oddFooter>&amp;CSayfa &amp;P</oddFooter></headerFooter>"#,
        data(&rows)
    );
    let bytes = Book::new(vec![sheet(body)]).zip();
    let rec =
        udfora_convert::recommend_conversion(&bytes, None, &udfora_core::SecurityLimits::default())
            .unwrap();
    assert_eq!(rec.recommended_mode, udfora_core::ConversionMode::Editable);
    assert!(!rec.warnings_tr.is_empty());
    assert_eq!(
        rec.confidence,
        udfora_convert::RecommendationConfidence::Medium
    );
    let result = convert_bytes(&bytes, &ConversionOptions::default()).unwrap();
    result.ensure_writable(false).unwrap();
    let written = read_content_xml(&result.udf_bytes);
    assert_eq!(written.matches("Şüpheli İĞÜÖÇ ığüşöç").count(), 60);
}
