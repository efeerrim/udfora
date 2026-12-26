//! Behaviour and risk tests for the native OpenDocument parsers. All documents are synthetic.

mod common;

use common::{build_zip, make_synthetic_png, read_content_xml};
use udfora_convert::parsers::odf::{parse_ods_bytes, parse_odt_bytes};
use udfora_convert::{ConversionOptions, ConversionResult, ConvertError, convert_bytes};
use udfora_core::{
    CoreError, DiagnosticCollector, DiagnosticSeverity, SecurityLimits, SourceFormat,
};
use udfora_document::{
    Block, BorderStyle, Color, ColumnWidth, Document, HeaderFooterSection, ImageAnchor, Inline,
    LineSpacing, ListKind, PageOrientation, Paragraph, Table, TableCell, TextAlignment,
    VerticalAlign,
};

const NAMESPACES: &str = r#"
 xmlns:office="urn:oasis:names:tc:opendocument:xmlns:office:1.0"
 xmlns:style="urn:oasis:names:tc:opendocument:xmlns:style:1.0"
 xmlns:text="urn:oasis:names:tc:opendocument:xmlns:text:1.0"
 xmlns:table="urn:oasis:names:tc:opendocument:xmlns:table:1.0"
 xmlns:draw="urn:oasis:names:tc:opendocument:xmlns:drawing:1.0"
 xmlns:fo="urn:oasis:names:tc:opendocument:xmlns:xsl-fo-compatible:1.0"
 xmlns:svg="urn:oasis:names:tc:opendocument:xmlns:svg-compatible:1.0"
 xmlns:form="urn:oasis:names:tc:opendocument:xmlns:form:1.0"
 xmlns:meta="urn:oasis:names:tc:opendocument:xmlns:meta:1.0"
 xmlns:manifest="urn:oasis:names:tc:opendocument:xmlns:manifest:1.0"
 xmlns:loext="urn:org:documentfoundation:names:experimental:office:xmlns:loext:1.0"
 xmlns:dc="http://purl.org/dc/elements/1.1/"
 xmlns:xlink="http://www.w3.org/1999/xlink""#;

const ODT: &str = "application/vnd.oasis.opendocument.text";
const ODS: &str = "application/vnd.oasis.opendocument.spreadsheet";

/// A synthetic OpenDocument package assembled from XML fragments.
#[derive(Default)]
struct Package {
    body: String,
    automatic: String,
    styles: String,
    master_automatic: String,
    masters: String,
    extra: Vec<(&'static str, Vec<u8>)>,
}

impl Package {
    fn body(body: impl Into<String>) -> Self {
        Self {
            body: body.into(),
            ..Self::default()
        }
    }

    fn automatic(mut self, xml: &str) -> Self {
        self.automatic.push_str(xml);
        self
    }

    fn styles(mut self, xml: &str) -> Self {
        self.styles.push_str(xml);
        self
    }

    fn masters(mut self, automatic: &str, masters: &str) -> Self {
        self.master_automatic.push_str(automatic);
        self.masters.push_str(masters);
        self
    }

    fn part(mut self, name: &'static str, bytes: impl Into<Vec<u8>>) -> Self {
        self.extra.push((name, bytes.into()));
        self
    }

    fn build(&self, mime: &str) -> Vec<u8> {
        let tag = if mime == ODS { "spreadsheet" } else { "text" };
        let content = format!(
            "<?xml version=\"1.0\" encoding=\"UTF-8\"?><office:document-content{NAMESPACES}>\
             <office:automatic-styles>{}</office:automatic-styles>\
             <office:body><office:{tag}>{}</office:{tag}></office:body></office:document-content>",
            self.automatic, self.body
        );
        let styles = format!(
            "<?xml version=\"1.0\" encoding=\"UTF-8\"?><office:document-styles{NAMESPACES}>\
             <office:styles>{}</office:styles>\
             <office:automatic-styles>{}</office:automatic-styles>\
             <office:master-styles>{}</office:master-styles></office:document-styles>",
            self.styles, self.master_automatic, self.masters
        );
        let mut entries: Vec<(&str, &[u8])> = vec![
            ("mimetype", mime.as_bytes()),
            ("content.xml", content.as_bytes()),
            ("styles.xml", styles.as_bytes()),
        ];
        entries.extend(self.extra.iter().map(|(n, b)| (*n, b.as_slice())));
        build_zip(&entries)
    }

    fn odt(&self) -> Parsed {
        parsed(parse_odt_bytes, &self.build(ODT))
    }

    fn ods(&self) -> Parsed {
        parsed(parse_ods_bytes, &self.build(ODS))
    }

    fn odt_error(&self) -> ConvertError {
        self.error(parse_odt_bytes, ODT)
    }

    fn ods_error(&self) -> ConvertError {
        self.error(parse_ods_bytes, ODS)
    }

    fn error(&self, parse: ParseFn, mime: &str) -> ConvertError {
        let mut diagnostics = DiagnosticCollector::default();
        parse(
            &self.build(mime),
            &SecurityLimits::default(),
            &mut diagnostics,
        )
        .expect_err("the document must be rejected")
    }

    fn convert(&self, mime: &str) -> ConversionResult {
        convert_bytes(&self.build(mime), &ConversionOptions::default()).expect("conversion runs")
    }
}

type ParseFn =
    fn(&[u8], &SecurityLimits, &mut DiagnosticCollector) -> udfora_convert::error::Result<Document>;

struct Parsed {
    doc: Document,
    diagnostics: DiagnosticCollector,
}

fn parsed(parse: ParseFn, bytes: &[u8]) -> Parsed {
    let mut diagnostics = DiagnosticCollector::default();
    let doc = parse(bytes, &SecurityLimits::default(), &mut diagnostics).expect("document parses");
    Parsed { doc, diagnostics }
}

impl Parsed {
    fn severity(&self, code: &str) -> Option<DiagnosticSeverity> {
        self.diagnostics
            .items()
            .iter()
            .find(|d| d.code == code)
            .map(|d| d.severity)
    }

    fn has(&self, code: &str) -> bool {
        self.severity(code).is_some()
    }

    fn lines(&self) -> Vec<String> {
        self.doc.plain_text().lines().map(str::to_string).collect()
    }

    fn paragraph(&self, index: usize) -> &Paragraph {
        paragraphs(&self.doc.body)[index]
    }

    fn table(&self) -> &Table {
        self.doc
            .body
            .iter()
            .find_map(|b| match b {
                Block::Table(t) => Some(t),
                _ => None,
            })
            .expect("a table")
    }
}

fn paragraphs(blocks: &[Block]) -> Vec<&Paragraph> {
    blocks
        .iter()
        .filter_map(|b| match b {
            Block::Paragraph(p) => Some(p),
            _ => None,
        })
        .collect()
}

fn cell_text(cell: &TableCell) -> String {
    paragraphs(&cell.blocks)
        .iter()
        .map(|p| p.plain_text())
        .collect::<Vec<_>>()
        .join("|")
}

fn row_texts(table: &Table) -> Vec<Vec<String>> {
    table
        .rows
        .iter()
        .map(|r| r.cells.iter().map(cell_text).collect())
        .collect()
}

fn section_text(section: &HeaderFooterSection) -> String {
    paragraphs(&section.blocks)
        .iter()
        .map(|p| p.plain_text())
        .collect::<Vec<_>>()
        .join("|")
}

fn p(text: &str) -> String {
    format!("<text:p>{text}</text:p>")
}

fn items(contents: &[&str]) -> String {
    contents
        .iter()
        .map(|c| format!("<text:list-item>{c}</text:list-item>"))
        .collect()
}

fn is_limit_error(error: &ConvertError) -> bool {
    matches!(
        error,
        ConvertError::Core(CoreError::SecurityLimitExceeded(_))
    )
}

// ---------------------------------------------------------------------------------------------
// ODT: text and styles
// ---------------------------------------------------------------------------------------------

#[test]
fn odt_legal_text_reaches_the_udf_output_unchanged() {
    let result = Package::body(
        "<text:h text:style-name=\"Title\" text:outline-level=\"1\">T.C. ANKARA 5. İŞ MAHKEMESİ</text:h>\
         <text:p>Davacı   vekili,\n  müvekkilin ĞÜŞİÖÇ ğüşıöç<text:s text:c=\"3\"/>haklarını\
         <text:span> saklı</text:span> tutar.</text:p>\
         <text:p>Tarih:<text:tab/>01.02.2026<text:line-break/>İmza</text:p>",
    )
    .part(
        "meta.xml",
        format!(
            "<office:document-meta{NAMESPACES}><office:meta><dc:title>Dilekçe</dc:title>\
             <meta:initial-creator>Sentetik Yazar</meta:initial-creator>\
             <dc:creator>Son Kaydeden</dc:creator><dc:language>tr-TR</dc:language>\
             </office:meta></office:document-meta>"
        ),
    )
    .convert(ODT);

    assert!(result.is_acceptable(), "{:?}", result.diagnostics);
    let doc = &result.intermediate_document;
    assert_eq!(
        doc.plain_text(),
        "T.C. ANKARA 5. İŞ MAHKEMESİ\n\
         Davacı vekili, müvekkilin ĞÜŞİÖÇ ğüşıöç   haklarını saklı tutar.\n\
         Tarih:\t01.02.2026\nİmza"
    );
    assert_eq!(doc.metadata.source_format, Some(SourceFormat::Odt));
    assert_eq!(doc.metadata.title.as_deref(), Some("Dilekçe"));
    assert_eq!(doc.metadata.author.as_deref(), Some("Sentetik Yazar"));
    let xml = read_content_xml(&result.udf_bytes);
    assert!(xml.contains("müvekkilin ĞÜŞİÖÇ ğüşıöç   haklarını saklı tutar."));
}

#[test]
fn odt_styles_inherit_from_defaults_through_named_to_automatic_styles() {
    let parsed = Package::body(
        "<text:p text:style-name=\"P1\">a<text:span text:style-name=\"T1\">b</text:span></text:p>\
         <text:p text:style-name=\"Loop1\">c</text:p>",
    )
    .styles(
        "<style:default-style style:family=\"paragraph\"><style:paragraph-properties fo:line-height=\"150%\"/>\
           <style:text-properties style:font-name=\"Body1\" fo:font-size=\"10pt\"/></style:default-style>\
         <style:style style:name=\"Base\" style:family=\"paragraph\">\
           <style:paragraph-properties fo:text-align=\"justify\" fo:margin=\"1in\" fo:margin-left=\"0.5in\" fo:text-indent=\"-0.25in\"/>\
           <style:text-properties fo:font-weight=\"bold\" fo:color=\"#ff0000\"/></style:style>\
         <style:style style:name=\"Child\" style:family=\"paragraph\" style:parent-style-name=\"Base\">\
           <style:text-properties fo:font-size=\"200%\" fo:font-weight=\"normal\"/></style:style>\
         <style:style style:name=\"Loop1\" style:family=\"paragraph\" style:parent-style-name=\"Loop2\"/>\
         <style:style style:name=\"Loop2\" style:family=\"paragraph\" style:parent-style-name=\"Loop1\"/>",
    )
    .automatic(
        "<style:style style:name=\"P1\" style:family=\"paragraph\" style:parent-style-name=\"Child\">\
           <style:paragraph-properties fo:text-align=\"end\"/></style:style>\
         <style:style style:name=\"T1\" style:family=\"text\">\
           <style:text-properties style:use-window-font-color=\"true\" style:text-underline-style=\"solid\"/></style:style>",
    )
    .odt();

    let first = parsed.paragraph(0);
    assert_eq!(first.style.alignment, Some(TextAlignment::Right));
    assert_eq!(first.style.left_indent_pt, Some(36.0));
    assert_eq!(first.style.right_indent_pt, Some(72.0));
    assert_eq!(first.style.first_line_indent_pt, Some(-18.0));
    assert_eq!(first.style.line_spacing, Some(LineSpacing::Multiplier(1.5)));
    let text = &first.default_text_style;
    assert_eq!(text.font_size_pt, Some(20.0));
    assert_eq!(text.font_family.as_deref(), Some("Body1"));
    assert_eq!(text.bold, Some(false));
    assert_eq!(text.foreground, Some(Color::rgb(255, 0, 0)));
    let Inline::TextRun(span) = &first.inlines[1] else {
        panic!("a styled run");
    };
    // "Automatic" color has to undo the red it would otherwise inherit.
    assert_eq!(span.style.foreground, Some(Color::BLACK));
    assert_eq!(span.style.underline, Some(true));
    assert_eq!(parsed.paragraph(1).plain_text(), "c");
}

#[test]
fn odt_raised_digits_never_merge_with_the_number_before_them() {
    let parsed = Package::body(
        "<text:p>10<text:span text:style-name=\"Sup\">2</text:span> m\
         <text:span text:style-name=\"Sup\">2</text:span> 1<text:span text:style-name=\"Sup\">st</text:span></text:p>\
         <text:p>Madde 5<text:note text:note-class=\"footnote\"><text:note-citation>1</text:note-citation>\
         <text:note-body><text:p>Dipnot metni ğ.</text:p></text:note-body></text:note> uyarınca\
         <text:note text:note-class=\"endnote\"><text:note-citation>i</text:note-citation>\
         <text:note-body><text:p>Sonnot metni ş.</text:p></text:note-body></text:note></text:p>",
    )
    .automatic(
        "<style:style style:name=\"Sup\" style:family=\"text\"><style:text-properties style:text-position=\"super 58%\"/></style:style>",
    )
    .odt();
    let lines = parsed.lines();
    assert_eq!(lines[0], "10² m² 1st");
    assert_eq!(lines[1], "Madde 5[1] uyarınca[i]");
    assert!(lines.contains(&"[1] Dipnot metni ğ.".to_string()));
    assert!(lines.contains(&"[i] Sonnot metni ş.".to_string()));
    for code in [
        "odt.superscript_flattened",
        "odt.footnotes_appended",
        "odt.endnotes_appended",
    ] {
        assert_eq!(parsed.severity(code), Some(DiagnosticSeverity::Warning));
    }
}

#[test]
fn odt_keeps_out_what_the_source_does_not_show() {
    let parsed = Package::body(
        "<text:tracked-changes>\
           <text:changed-region text:id=\"c1\"><text:deletion><text:p>SILINEN</text:p></text:deletion></text:changed-region>\
           <text:changed-region text:id=\"c2\"><text:insertion/></text:changed-region></text:tracked-changes>\
         <text:p>Kalan <text:change text:change-id=\"c1\"/><text:change-start text:change-id=\"c2\"/>eklenen\
           <text:change-end text:change-id=\"c2\"/> metin\
           <office:annotation><dc:creator>X</dc:creator><text:p>IC YORUM</text:p></office:annotation></text:p>\
         <text:p>a<text:span text:style-name=\"Hidden\">GIZLI</text:span>b</text:p>\
         <text:section text:name=\"S\" text:display=\"none\"><text:p>GIZLI BOLUM</text:p></text:section>\
         <text:p><text:hidden-paragraph text:is-hidden=\"true\"/>GIZLI PARAGRAF</text:p>\
         <text:p>x<text:script script:language=\"js\" xmlns:script=\"urn:oasis:names:tc:opendocument:xmlns:script:1.0\">BETIK</text:script></text:p>",
    )
    .automatic(
        "<style:style style:name=\"Hidden\" style:family=\"text\"><style:text-properties text:display=\"none\"/></style:style>",
    )
    .odt();
    assert_eq!(parsed.lines(), ["Kalan eklenen metin", "ab", "x"]);
    for code in [
        "odt.tracked_insertions_kept",
        "odt.tracked_deletions_omitted",
        "odt.comments_omitted",
        "odt.hidden_text_omitted",
        "security.macros_ignored",
    ] {
        assert!(parsed.has(code), "{code}");
    }
}

#[test]
fn odt_unknown_elements_keep_their_text_and_are_reported() {
    let parsed = Package::body(
        "<x:block xmlns:x=\"urn:x\"><x:inner>blok metni</x:inner></x:block>\
         <text:p>önce <x:thing xmlns:x=\"urn:x\">ara metin</x:thing> sonra</text:p>",
    )
    .odt();
    let text = parsed.doc.plain_text();
    assert!(text.contains("blok metni"));
    assert!(text.contains("önce ara metin sonra"));
    assert_eq!(parsed.doc.stats().unsupported_elements, 2);
    assert!(parsed.has("odt.unsupported_element"));
}

#[test]
fn odt_links_keep_text_and_only_web_targets() {
    let parsed = Package::body(
        "<text:p><text:a xlink:href=\"https://example.com/a\">web<text:tab/>sayfa</text:a>\
         <text:a xlink:href=\"#bolum\">iç</text:a><text:a xlink:href=\"javascript:alert(1)\">kod</text:a></text:p>",
    )
    .odt();
    let paragraph = parsed.paragraph(0);
    assert_eq!(paragraph.plain_text(), "web\tsayfaiçkod");
    let targets: Vec<&str> = paragraph
        .inlines
        .iter()
        .filter_map(|i| match i {
            Inline::Hyperlink(link) => Some(link.target.as_str()),
            _ => None,
        })
        .collect();
    assert_eq!(targets, ["https://example.com/a"; 2]);
    assert!(parsed.has("odt.internal_links_flattened"));
    assert!(parsed.has("odt.link_target_dropped"));
}

// ---------------------------------------------------------------------------------------------
// ODT: lists
// ---------------------------------------------------------------------------------------------

const LIST_STYLES: &str = "<text:list-style style:name=\"L1\">\
     <text:list-level-style-number text:level=\"1\" style:num-suffix=\".\" style:num-format=\"1\">\
       <style:list-level-properties text:list-level-position-and-space-mode=\"label-alignment\">\
       <style:list-level-label-alignment text:label-followed-by=\"listtab\" fo:margin-left=\"0.5in\" fo:text-indent=\"-0.25in\"/>\
       </style:list-level-properties></text:list-level-style-number>\
     <text:list-level-style-number text:level=\"2\" style:num-suffix=\")\" style:num-format=\"a\" text:display-levels=\"2\"/></text:list-style>\
   <text:list-style style:name=\"L2\"><text:list-level-style-number text:level=\"1\" loext:num-list-format=\"Madde %1%-\" style:num-format=\"I\" text:start-value=\"4\"/></text:list-style>\
   <text:list-style style:name=\"B\"><text:list-level-style-bullet text:level=\"1\" text:bullet-char=\"•\"/>\
     <text:list-level-style-bullet text:level=\"2\" text:bullet-char=\"–\"/></text:list-style>";

#[test]
fn odt_list_numbers_match_the_source_exactly() {
    // The expected labels are what LibreOffice writes for the same document.
    let nested = format!(
        "{}<text:list>{}</text:list>{}<text:list>{}</text:list>",
        p("a2"),
        items(&[&p("a2a"), &p("a2b")]),
        p("ara"),
        items(&[&p("a2c")])
    );
    let body = [
        format!(
            "<text:list xml:id=\"a\" text:style-name=\"L1\">{}</text:list>",
            items(&[&(p("a1") + &p("devam")), &nested, &p("a3")])
        ),
        format!(
            "<text:list text:style-name=\"L2\">{}</text:list>",
            items(&[&p("m1"), &p("m2")])
        ),
        format!(
            "<text:list text:style-name=\"L1\" text:continue-list=\"a\">{}</text:list>",
            items(&[&p("a4")])
        ),
        format!(
            "<text:list text:style-name=\"L1\"><text:list-header>{}</text:list-header>\
             <text:list-item text:start-value=\"7\">{}</text:list-item>{}</text:list>",
            p("baslik"),
            p("b7"),
            items(&[&p("b8")])
        ),
    ]
    .concat();
    let parsed = Package::body(body).automatic(LIST_STYLES).odt();
    let expected = [
        "1.\ta1",
        "devam",
        "2.\ta2",
        "2.a) a2a",
        "2.b) a2b",
        "ara",
        "2.a) a2c",
        "3.\ta3",
        "Madde IV- m1",
        "Madde V- m2",
        "4.\ta4",
        "baslik",
        "7.\tb7",
        "8.\tb8",
    ];
    assert_eq!(parsed.lines(), expected);
    let first = &parsed.paragraph(0).style;
    assert_eq!(first.left_indent_pt, Some(36.0));
    assert_eq!(first.first_line_indent_pt, Some(-18.0));
    assert!(parsed.has("odt.list_numbers_as_text"));
}

#[test]
fn odt_flat_lists_stay_native_lists() {
    let body = format!(
        "<text:list text:style-name=\"L1\">{}</text:list><text:list text:style-name=\"B\">{}</text:list>",
        items(&[&p("bir"), &p("iki")]),
        items(&[&(p("madde") + &format!("<text:list>{}</text:list>", items(&[&p("alt")])))])
    );
    let parsed = Package::body(body).automatic(LIST_STYLES).odt();
    assert_eq!(parsed.lines(), ["bir", "iki", "madde", "– alt"]);
    let list = |i: usize| parsed.paragraph(i).style.list.as_ref();
    let (one, two) = (list(0).expect("native"), list(1).expect("native"));
    assert_eq!(one.kind, ListKind::Numbered);
    assert_eq!(one.list_id, two.list_id);
    let bullet = list(2).expect("native");
    assert_eq!((bullet.kind, bullet.level), (ListKind::Bulleted, 0));
    assert_ne!(bullet.list_id, one.list_id);
    // UYAP has no dash bullet, so the dash itself is kept.
    assert!(list(3).is_none());
}

#[test]
fn odt_numbered_headings_carry_their_chapter_number() {
    let heading = |level: u8, style: &str, text: &str| {
        format!(
            "<text:h text:style-name=\"{style}\" text:outline-level=\"{level}\">{text}</text:h>"
        )
    };
    let parsed = Package::body(
        heading(1, "H", "Giriş")
            + &heading(2, "H", "Olaylar")
            + &heading(1, "Plain", "Numarasız")
            + &heading(1, "H", "Sonuç")
            + &heading(2, "H", "Talep"),
    )
    .styles(
        "<style:style style:name=\"H\" style:family=\"paragraph\"/>\
         <style:style style:name=\"Plain\" style:family=\"paragraph\" style:list-style-name=\"\"/>\
         <text:outline-style style:name=\"Outline\">\
         <text:outline-level-style text:level=\"1\" style:num-format=\"1\" style:num-suffix=\".\"/>\
         <text:outline-level-style text:level=\"2\" style:num-format=\"1\" text:display-levels=\"2\"/></text:outline-style>",
    )
    .odt();
    assert_eq!(
        parsed.lines(),
        [
            "1. Giriş",
            "1.1 Olaylar",
            "Numarasız",
            "2. Sonuç",
            "2.1 Talep"
        ]
    );
}

// ---------------------------------------------------------------------------------------------
// ODT: tables
// ---------------------------------------------------------------------------------------------

#[test]
fn odt_table_keeps_merges_borders_widths_and_cell_layout() {
    let package = Package::body(
        "<table:table table:name=\"T\"><table:table-column table:style-name=\"C1\"/>\
         <table:table-column table:style-name=\"C2\" table:number-columns-repeated=\"2\"/>\
         <table:table-header-rows><table:table-row>\
           <table:table-cell table:style-name=\"Box\" table:number-columns-spanned=\"2\"><text:p>Başlık</text:p></table:table-cell>\
           <table:covered-table-cell/><table:table-cell><text:p>C</text:p></table:table-cell></table:table-row></table:table-header-rows>\
         <table:table-row><table:table-cell table:number-rows-spanned=\"2\"><text:p>Uzun</text:p></table:table-cell>\
           <table:table-cell><text:p>x</text:p></table:table-cell><table:table-cell><text:p>y</text:p></table:table-cell></table:table-row>\
         <table:table-row><table:covered-table-cell><text:p>GORUNMEZ</text:p></table:covered-table-cell>\
           <table:table-cell><table:table><table:table-column/><table:table-row><table:table-cell><text:p>iç tablo ğ</text:p></table:table-cell></table:table-row></table:table></table:table-cell>\
         </table:table-row></table:table>",
    )
    .automatic(
        "<style:style style:name=\"C1\" style:family=\"table-column\"><style:table-column-properties style:column-width=\"2in\"/></style:style>\
         <style:style style:name=\"C2\" style:family=\"table-column\"><style:table-column-properties style:column-width=\"1in\"/></style:style>\
         <style:style style:name=\"Box\" style:family=\"table-cell\"><style:table-cell-properties style:vertical-align=\"middle\" \
           fo:padding=\"3pt\" fo:padding-left=\"6pt\" fo:background-color=\"#eeeeee\" fo:border=\"none\" \
           fo:border-top=\"2pt double #ff0000\" fo:border-left=\"0.5pt dashed #000000\"/></style:style>",
    );
    let parsed = package.odt();
    let table = parsed.table();
    assert_eq!(
        table.column_widths,
        [144.0, 72.0, 72.0].map(ColumnWidth::Points)
    );
    assert!(table.rows[0].is_header && !table.rows[1].is_header);
    let title = &table.rows[0].cells[0];
    assert_eq!(
        (title.col_span, title.vertical_align),
        (2, VerticalAlign::Center)
    );
    let top = title.borders.top.expect("top border");
    assert_eq!(
        (top.style, top.width_pt, top.color),
        (BorderStyle::Double, 2.0, Color::rgb(255, 0, 0))
    );
    assert_eq!(title.borders.left.expect("left").style, BorderStyle::Dashed);
    assert!(!title.borders.right.expect("right").is_visible());
    assert_eq!(title.padding.left_pt, Some(6.0));
    assert_eq!(title.padding.top_pt, Some(3.0));
    assert_eq!(title.background, Some(Color::rgb(238, 238, 238)));

    // The last row lacks its third cell in the source; it must not shift the grid.
    let last: Vec<usize> = table.rows[2].cells.iter().map(|c| c.grid_col).collect();
    assert_eq!(last, [1, 2]);
    assert_eq!(table.rows[1].cells[0].row_span, 2);
    assert!(table.has_nested_tables());
    let text = parsed.doc.plain_text();
    assert!(text.contains("iç tablo ğ") && !text.contains("GORUNMEZ"));
    assert!(parsed.has("odt.covered_cell_text_omitted"));

    let result = package.convert(ODT);
    assert!(result.is_acceptable(), "{:?}", result.diagnostics);
    assert_eq!(result.source_stats.nested_tables, 1);
}

#[test]
fn odt_overlapping_merges_keep_every_cell_in_its_column() {
    // LibreOffice writes such rows for Word tables with uneven columns and loses "1.500 TL"
    // itself when it opens them again.
    let parsed = Package::body(
        "<table:table><table:table-column table:number-columns-repeated=\"3\"/>\
         <table:table-row><table:table-cell table:number-columns-spanned=\"2\" table:number-rows-spanned=\"2\"><text:p>Bölüm</text:p></table:table-cell>\
         <table:covered-table-cell/><table:table-cell><text:p>1.000 TL</text:p></table:table-cell></table:table-row>\
         <table:table-row><table:covered-table-cell/><table:table-cell><text:p>Kalem</text:p></table:table-cell>\
         <table:table-cell><text:p>1.500 TL</text:p></table:table-cell></table:table-row></table:table>",
    )
    .odt();
    let table = parsed.table();
    assert_eq!(table.column_count, 3);
    assert_eq!(
        row_texts(table),
        [vec!["Bölüm", "", "1.000 TL"], vec!["Kalem", "1.500 TL"]]
    );
    assert_eq!(table.rows[1].cells[1].grid_col, 2);
    assert_eq!(table.rows[0].cells[0].row_span, 2);
    assert!(parsed.has("odt.table_grid_repaired"));
}

#[test]
fn odt_merges_without_covered_cells_do_not_lose_or_overlap_text() {
    let parsed = Package::body(
        "<table:table><table:table-row><table:table-cell table:number-rows-spanned=\"9\" table:number-columns-spanned=\"2\"><text:p>A</text:p></table:table-cell>\
         <table:table-cell><text:p>B</text:p></table:table-cell></table:table-row>\
         <table:table-row><table:table-cell><text:p>C</text:p></table:table-cell></table:table-row></table:table>",
    )
    .odt();
    let table = parsed.table();
    assert_eq!(row_texts(table), [vec!["A", "B"], vec!["C"]]);
    assert_eq!(table.rows[1].cells[0].grid_col, 2);
    assert_eq!(table.rows[0].cells[0].row_span, 2, "cut to the table");
    assert!(parsed.has("odt.table_grid_repaired"));
}

// ---------------------------------------------------------------------------------------------
// ODT: pages
// ---------------------------------------------------------------------------------------------

const PAGE_LAYOUTS: &str = "<style:page-layout style:name=\"A4\"><style:page-layout-properties fo:page-width=\"210mm\" \
     fo:page-height=\"297mm\" fo:margin=\"0.5in\" fo:margin-left=\"1in\"/>\
     <style:header-style><style:header-footer-properties fo:min-height=\"0.5in\"/></style:header-style></style:page-layout>\
   <style:page-layout style:name=\"Wide\"><style:page-layout-properties fo:page-width=\"297mm\" fo:page-height=\"210mm\" fo:margin=\"1in\"/></style:page-layout>\
   <style:style style:name=\"P1\" style:family=\"paragraph\"><style:paragraph-properties fo:text-align=\"center\"/></style:style>";

#[test]
fn odt_page_setup_headers_and_page_numbers_reach_the_document() {
    let parsed = Package::body("<text:p text:style-name=\"P1\">metin</text:p>")
        .automatic(
            "<style:style style:name=\"P1\" style:family=\"paragraph\"><style:paragraph-properties fo:text-align=\"end\"/></style:style>",
        )
        .masters(
            PAGE_LAYOUTS,
            "<style:master-page style:name=\"Standard\" style:page-layout-name=\"A4\">\
             <style:header><text:p text:style-name=\"P1\">Üstbilgi</text:p></style:header>\
             <style:footer><text:p>Sayfa <text:page-number>3</text:page-number></text:p></style:footer></style:master-page>",
        )
        .odt();
    let page = &parsed.doc.page_layout;
    assert!((page.width_pt - 595.28).abs() < 0.1);
    // The text starts below the header, not at the page margin.
    assert_eq!((page.margins.top_pt, page.header_offset_pt), (72.0, 36.0));
    assert_eq!((page.margins.bottom_pt, page.margins.left_pt), (36.0, 72.0));

    let header = &parsed.doc.headers[0];
    assert_eq!(
        (section_text(header).as_str(), header.start_page),
        ("Üstbilgi", 1)
    );
    // "P1" exists in both files with different meanings.
    assert_eq!(
        paragraphs(&header.blocks)[0].style.alignment,
        Some(TextAlignment::Center)
    );
    assert_eq!(
        parsed.paragraph(0).style.alignment,
        Some(TextAlignment::Right)
    );
    let footer = paragraphs(&parsed.doc.footers[0].blocks)[0];
    assert!(
        footer.inlines.iter().any(
            |i| matches!(i, Inline::Field(f) if f.name == "PAGE" && f.display_text.is_empty())
        )
    );
}

#[test]
fn odt_letterhead_of_the_first_page_moves_into_the_text() {
    let parsed = Package::body(p("Sayın Hâkim"))
        .masters(
            PAGE_LAYOUTS,
            "<style:master-page style:name=\"Standard\" style:page-layout-name=\"A4\" style:next-style-name=\"Follow\">\
             <style:header><text:p>SENTETİK HUKUK BÜROSU</text:p></style:header>\
             <style:footer><text:p>İlk sayfa notu</text:p></style:footer></style:master-page>\
             <style:master-page style:name=\"Follow\" style:page-layout-name=\"A4\">\
             <style:header><text:p>Sayfa <text:page-number>2</text:page-number></text:p></style:header></style:master-page>",
        )
        .odt();
    let lines = parsed.lines();
    assert_eq!(lines[0], "SENTETİK HUKUK BÜROSU");
    assert_eq!(lines[1], "Sayın Hâkim");
    assert_eq!(lines.last().map(String::as_str), Some("İlk sayfa notu"));
    assert_eq!(parsed.doc.headers[0].start_page, 2);
    // UYAP cannot number pages in the header.
    assert_eq!(parsed.doc.footers.len(), 1);
    for code in [
        "odt.first_page_header_in_body",
        "odt.header_footer_variants_appended",
        "odt.page_number_moved_to_footer",
    ] {
        assert!(parsed.has(code), "{code}");
    }
}

#[test]
fn odt_page_breaks_are_neither_lost_nor_doubled() {
    let parsed = Package::body(
        "<text:p text:style-name=\"Before\">1</text:p><text:p text:style-name=\"After\">1b</text:p>\
         <text:p text:style-name=\"Before\">2</text:p>\
         <text:p text:style-name=\"Landscape\">3</text:p><text:p text:style-name=\"After\">son</text:p>",
    )
    .automatic(
        "<style:style style:name=\"Before\" style:family=\"paragraph\"><style:paragraph-properties fo:break-before=\"page\"/></style:style>\
         <style:style style:name=\"After\" style:family=\"paragraph\"><style:paragraph-properties fo:break-after=\"page\"/></style:style>\
         <style:style style:name=\"Landscape\" style:family=\"paragraph\" style:master-page-name=\"Yatay\"/>",
    )
    .masters(
        PAGE_LAYOUTS,
        "<style:master-page style:name=\"Standard\" style:page-layout-name=\"A4\"/>\
         <style:master-page style:name=\"Yatay\" style:page-layout-name=\"Wide\"/>",
    )
    .odt();
    let breaks: Vec<bool> = paragraphs(&parsed.doc.body)
        .iter()
        .map(|p| p.style.page_break_before)
        .collect();
    assert_eq!(breaks, [false, false, true, false, false]);
    assert_eq!(parsed.doc.stats().page_breaks, 1, "the change to landscape");
    assert!(parsed.doc.body.iter().any(|b| matches!(
        b,
        Block::SectionBreak(layout) if layout.orientation == PageOrientation::Landscape
    )));
    assert!(parsed.has("odt.page_layouts_unified"));
}

// ---------------------------------------------------------------------------------------------
// ODT: pictures and objects
// ---------------------------------------------------------------------------------------------

fn frame(attributes: &str, content: &str) -> String {
    format!("<text:p>şekil <draw:frame {attributes}>{content}</draw:frame></text:p>")
}

fn image(href: &str) -> String {
    format!("<draw:image xlink:href=\"{href}\"/>")
}

fn first_image(parsed: &Parsed) -> &udfora_document::ImageElement {
    paragraphs(&parsed.doc.body)
        .into_iter()
        .flat_map(|p| &p.inlines)
        .find_map(|i| match i {
            Inline::Image(image) => Some(image),
            _ => None,
        })
        .expect("an image")
}

#[test]
fn odt_images_keep_size_alt_text_anchor_and_transformations() {
    let png = make_synthetic_png(96, 48, 200, 10, 10);
    let body = frame(
        "text:anchor-type=\"as-char\" svg:width=\"1in\" svg:height=\"0.5in\"",
        &(image("Pictures/a.png") + "<svg:title>İmza örneği</svg:title>"),
    ) + &frame(
        "text:anchor-type=\"paragraph\" svg:x=\"10pt\" svg:y=\"20pt\" svg:width=\"1in\"",
        &image("./Pictures/a.png"),
    ) + &frame(
        "draw:style-name=\"Crop\" draw:transform=\"rotate (1.5707963) translate (1cm 1cm)\" svg:width=\"36pt\" svg:height=\"36pt\"",
        &image("Pictures/a.png"),
    );
    let package = Package::body(body)
        .automatic(
            "<style:style style:name=\"Crop\" style:family=\"graphic\"><style:graphic-properties fo:clip=\"rect(0pt, 36pt, 0pt, 0pt)\"/></style:style>",
        )
        .part("Pictures/a.png", png);
    let parsed = package.odt();
    let inline = first_image(&parsed);
    assert_eq!((inline.width_pt, inline.height_pt), (72.0, 36.0));
    assert_eq!(inline.alt_text.as_deref(), Some("İmza örneği"));
    assert_eq!(inline.anchor, ImageAnchor::Inline);
    let Inline::Image(floating) = &parsed.paragraph(1).inlines[1] else {
        panic!("a floating image");
    };
    assert!(matches!(
        floating.anchor,
        ImageAnchor::Floating { horizontal_pt, .. } if horizontal_pt == 10.0
    ));
    // The missing height follows the shape of the picture.
    assert_eq!(floating.height_pt, 36.0);
    assert_eq!(floating.resource_id, inline.resource_id);

    // 96x48 pixels at 96 DPI are 72x36 pt; cutting 36 pt leaves 48x48 pixels.
    let sizes: Vec<_> = parsed
        .doc
        .resources
        .iter()
        .map(|r| (r.pixel_width, r.pixel_height))
        .collect();
    assert_eq!(sizes, [(96, 48), (48, 48)]);
    let result = package.convert(ODT);
    assert!(result.is_acceptable(), "{:?}", result.diagnostics);
}

#[test]
fn odt_unreadable_pictures_block_the_output() {
    let png = make_synthetic_png(64, 64, 1, 2, 3);
    let half = png[..png.len() / 2].to_vec();
    let single = |href: &str| {
        Package::body(frame("svg:width=\"1in\"", &image(href)))
            .part("Pictures/half.png", half.clone())
            .part("Pictures/a.svg", "<svg/>")
    };
    for (href, code) in [
        ("Pictures/half.png", "odt.image_not_converted"),
        ("Pictures/a.svg", "odt.image_not_converted"),
        ("Pictures/yok.png", "odt.image_not_converted"),
        ("https://example.com/a.png", "odt.image_missing"),
        ("file:///etc/passwd", "odt.image_missing"),
    ] {
        let result = single(href).convert(ODT);
        assert!(!result.is_acceptable(), "{href}");
        assert!(
            result
                .diagnostics
                .iter()
                .any(|d| d.code == code && d.severity == DiagnosticSeverity::Error),
            "{href}"
        );
        assert!(result.intermediate_document.plain_text().contains("şekil"));
    }
    assert!(
        single("https://example.com/a.png")
            .odt()
            .has("security.external_resource_blocked")
    );
    assert!(matches!(
        single("../../etc/passwd").odt_error(),
        ConvertError::Core(CoreError::UnsafeArchiveEntry(_))
    ));
}

#[test]
fn odt_text_boxes_shapes_and_objects_keep_their_text() {
    let parsed = Package::body(
        "<text:p>ana<draw:frame draw:style-name=\"Framed\" svg:width=\"2in\"><draw:text-box><text:p>kutu ş</text:p></draw:text-box></draw:frame> metin</text:p>\
         <text:p><draw:custom-shape><text:p>şekil içi</text:p><draw:enhanced-geometry/></draw:custom-shape></text:p>\
         <text:p>Onay: <draw:control draw:control=\"c1\"/></text:p>\
         <text:p>Formül: <draw:frame><draw:object xlink:href=\"./Object 1\"/><draw:image xlink:href=\"./ObjectReplacements/Object 1\"/></draw:frame></text:p>\
         <office:forms><form:form><form:checkbox xml:id=\"c1\" form:label=\"Kabul\" form:current-state=\"checked\"/></form:form></office:forms>",
    )
    .automatic(
        "<style:style style:name=\"Framed\" style:family=\"graphic\"><style:graphic-properties fo:border=\"1pt solid #000000\"/></style:style>",
    )
    .part(
        "Object 1/content.xml",
        "<math xmlns=\"http://www.w3.org/1998/Math/MathML\"><semantics><mrow><mi>F</mi><mo>=</mo>\
         <mfrac><mrow><mi>A</mi><mo>+</mo><mn>1</mn></mrow><msup><mi>B</mi><mn>2</mn></msup></mfrac></mrow>\
         <annotation encoding=\"StarMath 5.0\">F = ...</annotation></semantics></math>",
    )
    .part("ObjectReplacements/Object 1", "VCLMTF-not-a-picture")
    .odt();
    let text = parsed.doc.plain_text();
    assert!(text.contains("ana metin\nkutu ş"));
    assert!(text.contains("şekil içi"));
    assert!(text.contains("Onay: [X] Kabul"));
    assert!(text.contains("Formül: F=(A+1)/(B^2)"), "{text}");
    assert!(parsed.table().rows[0].cells[0].borders.all_visible());
    for code in [
        "odt.text_box_flattened",
        "odt.shape_outline_dropped",
        "odt.form_control_as_text",
        "odt.formula_as_text",
    ] {
        assert_eq!(parsed.severity(code), Some(DiagnosticSeverity::Warning));
    }

    let lost = Package::body(
        "<text:p><draw:ellipse svg:width=\"1in\"/><draw:frame><draw:object xlink:href=\"./Object 9\"/></draw:frame></text:p>",
    )
    .odt();
    for code in ["odt.drawing_not_converted", "odt.object_not_converted"] {
        assert_eq!(lost.severity(code), Some(DiagnosticSeverity::Error));
    }
    assert_eq!(lost.doc.stats().unsupported_elements, 2);
}

// ---------------------------------------------------------------------------------------------
// Encrypted, macro-bearing, damaged and hostile packages
// ---------------------------------------------------------------------------------------------

#[test]
fn odf_encrypted_packages_are_named_as_such() {
    let entry = "<manifest:file-entry manifest:full-path=\"content.xml\"><manifest:encryption-data/></manifest:file-entry>";
    let manifest =
        format!("<manifest:manifest{NAMESPACES}>{entry}</manifest:manifest>").into_bytes();
    // OpenOffice 2 wrote a DOCTYPE, which is never parsed.
    let old = [b"<!DOCTYPE manifest:manifest>".as_slice(), &manifest].concat();
    for manifest in [manifest.clone(), old] {
        let package = Package::body(p("x")).part("META-INF/manifest.xml", manifest);
        assert!(matches!(
            package.odt_error(),
            ConvertError::EncryptedDocument
        ));
        assert!(matches!(
            package.ods_error(),
            ConvertError::EncryptedDocument
        ));
    }
}

#[test]
fn odf_macros_are_reported_and_ignored() {
    let parsed = Package::body(p("metin"))
        .part(
            "Basic/Standard/Module1.xml",
            "Sub Main: Shell(\"x\"): End Sub",
        )
        .part("META-INF/documentsignatures.xml", "<sig/>")
        .odt();
    assert_eq!(parsed.lines(), ["metin"]);
    assert!(parsed.has("security.macros_ignored"));
    assert!(parsed.doc.metadata.signature.present);
}

#[test]
fn odf_damaged_packages_fail_cleanly() {
    let good = Package::body(p("metin")).build(ODT);
    let mut diagnostics = DiagnosticCollector::default();
    let limits = SecurityLimits::default();
    for cut in [0, 10, good.len() / 2, good.len() - 5] {
        assert!(parse_odt_bytes(&good[..cut], &limits, &mut diagnostics).is_err());
    }
    for content in [
        "",
        "<a>",
        "<a/>",
        "\u{0}",
        "<!DOCTYPE a [<!ENTITY x SYSTEM \"file:///etc/passwd\">]><a>&x;</a>",
    ] {
        let zip = build_zip(&[
            ("mimetype", ODT.as_bytes()),
            ("content.xml", content.as_bytes()),
        ]);
        assert!(parse_odt_bytes(&zip, &limits, &mut diagnostics).is_err());
        assert!(parse_ods_bytes(&zip, &limits, &mut diagnostics).is_err());
    }
    // A spreadsheet with a text document's file type must not become an empty document.
    let spreadsheet = Package::body("<table:table/>").build(ODS);
    assert!(parse_odt_bytes(&spreadsheet, &limits, &mut diagnostics).is_err());
}

#[test]
fn odf_repeat_counts_and_nesting_cannot_exhaust_memory_or_stack() {
    let many = u32::MAX;
    let cell = "<table:table-cell><text:p>x</text:p></table:table-cell>";
    let nested_tables = "<table:table><table:table-row><table:table-cell>".repeat(20)
        + "<text:p>x</text:p>"
        + &"</table:table-cell></table:table-row></table:table>".repeat(20);
    let odt_bombs = [
        format!("<text:p><text:s text:c=\"{many}\"/></text:p>"),
        "<text:p><text:s text:c=\"9000000\"/></text:p>".repeat(20),
        format!(
            "<table:table><table:table-row table:number-rows-repeated=\"{many}\">{cell}</table:table-row></table:table>"
        ),
        format!(
            "<table:table><table:table-row><table:table-cell table:number-columns-repeated=\"{many}\"/></table:table-row></table:table>"
        ),
        format!(
            "<table:table><table:table-row><table:table-cell table:number-columns-spanned=\"{many}\"/></table:table-row></table:table>"
        ),
        nested_tables,
        "<text:section>".repeat(200) + &"</text:section>".repeat(200),
    ];
    for bomb in odt_bombs {
        let head: String = bomb.chars().take(90).collect();
        assert!(is_limit_error(&Package::body(bomb).odt_error()), "{head}");
    }

    let nodes = SecurityLimits {
        max_xml_nodes: 50,
        ..SecurityLimits::default()
    };
    let zip = Package::body(p("x").repeat(100)).build(ODT);
    let error = parse_odt_bytes(&zip, &nodes, &mut DiagnosticCollector::default())
        .expect_err("too many nodes");
    assert!(is_limit_error(&error));

    // The deepest nesting that is still allowed has to fit on a small thread stack.
    let deep = "<text:span>".repeat(115) + "derin" + &"</text:span>".repeat(115);
    let boxes = "<draw:frame><draw:text-box><text:p>".repeat(38)
        + "kutu"
        + &"</text:p></draw:text-box></draw:frame>".repeat(38);
    let text = Package::body(format!("<text:p>{deep}</text:p><text:p>{boxes}</text:p>"))
        .odt()
        .doc
        .plain_text();
    assert!(text.contains("derin") && text.contains("kutu"));
}

#[test]
fn odf_mutated_documents_never_panic() {
    let png = make_synthetic_png(8, 8, 9, 9, 9);
    let seeds = [
        Package::body(format!(
            "<text:list text:style-name=\"L1\">{}</text:list>{}\
             <table:table><table:table-column table:number-columns-repeated=\"3\"/><table:table-row>\
             <table:table-cell table:number-columns-spanned=\"2\" table:number-rows-spanned=\"2\"><text:p>ş</text:p></table:table-cell>\
             <table:covered-table-cell/><table:table-cell/></table:table-row><table:table-row/></table:table>",
            items(&[&p("a"), &p("b")]),
            frame("svg:width=\"1in\" svg:height=\"2in\"", &image("Pictures/a.png"))
        ))
        .automatic(LIST_STYLES)
        .masters(PAGE_LAYOUTS, "<style:master-page style:name=\"Standard\" style:page-layout-name=\"A4\"/>"),
        Package::body(
            "<table:table table:print-ranges=\"S.A1:S.C3\"><table:table-column table:number-columns-repeated=\"16384\"/>\
             <table:table-row table:number-rows-repeated=\"2\"><table:table-cell table:number-columns-spanned=\"2\"><text:p>ü</text:p></table:table-cell>\
             <table:covered-table-cell/><table:table-cell table:number-columns-repeated=\"5\" office:value-type=\"float\" office:value=\"1\"/></table:table-row></table:table>",
        ),
    ];
    // A small deterministic generator keeps failures reproducible.
    let mut state = 0x2545_F491_4F6C_DD1D_u64;
    let mut next = move |bound: usize| {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        (state % bound as u64) as usize
    };
    let tokens = [
        "0",
        "-1",
        "99999",
        "4294967296",
        "",
        "NaN",
        "%",
        "ğ",
        "1e9cm",
    ];
    for seed in &seeds {
        for _ in 0..60 {
            let mut body = seed.body.clone();
            for _ in 0..=next(3) {
                let quotes: Vec<usize> = body.match_indices("=\"").map(|(i, _)| i + 2).collect();
                let start = quotes[next(quotes.len())];
                let end = start + body[start..].find('"').expect("closing quote");
                body.replace_range(start..end, tokens[next(tokens.len())]);
            }
            let package = Package {
                body,
                automatic: seed.automatic.clone(),
                master_automatic: seed.master_automatic.clone(),
                masters: seed.masters.clone(),
                ..Package::default()
            }
            .part("Pictures/a.png", png.clone());
            for mime in [ODT, ODS] {
                let _ = convert_bytes(&package.build(mime), &ConversionOptions::default());
            }
        }
    }
}

// ---------------------------------------------------------------------------------------------
// ODS
// ---------------------------------------------------------------------------------------------

fn cell(text: &str) -> String {
    format!(
        "<table:table-cell office:value-type=\"string\"><text:p>{text}</text:p></table:table-cell>"
    )
}

fn row(cells: &[&str]) -> String {
    format!("<table:table-row>{}</table:table-row>", cells.concat())
}

fn sheet(name: &str, attributes: &str, content: &str) -> String {
    format!("<table:table table:name=\"{name}\" {attributes}>{content}</table:table>")
}

#[test]
fn ods_shows_displayed_text_instead_of_raw_values() {
    let package = Package::body(sheet(
        "Hesap Özeti",
        "",
        &(row(&[
            &cell("Açıklama ığüşöç"),
            "<table:table-cell office:value-type=\"currency\" office:value=\"1234.5\"><text:p>1.234,50 ₺</text:p></table:table-cell>",
            "<table:table-cell office:value-type=\"date\" office:date-value=\"2026-02-01\"><text:p>01.02.2026</text:p>\
             <office:annotation><text:p>IC NOT</text:p></office:annotation></table:table-cell>",
        ]) + &row(&[
            "<table:table-cell table:number-columns-spanned=\"2\" table:number-rows-spanned=\"1\" office:value-type=\"string\"><text:p>Toplam</text:p><text:p>ikinci satır</text:p></table:table-cell>",
            "<table:covered-table-cell/>",
            "<table:table-cell office:value-type=\"float\" office:value=\"7\"/>",
        ])),
    ));
    let parsed = package.ods();
    assert_eq!(parsed.lines()[0], "Hesap Özeti");
    let table = parsed.table();
    assert_eq!(
        row_texts(table),
        [
            vec!["Açıklama ığüşöç", "1.234,50 ₺", "01.02.2026"],
            vec!["Toplam|ikinci satır", "7"],
        ]
    );
    assert_eq!(table.rows[1].cells[0].col_span, 2);
    let alignment = |c: usize| {
        paragraphs(&table.rows[0].cells[c].blocks)[0]
            .style
            .alignment
    };
    assert_eq!(alignment(0), Some(TextAlignment::Left));
    assert_eq!(alignment(1), Some(TextAlignment::Right));
    assert!(parsed.has("ods.display_text_missing"));
    assert!(parsed.has("ods.comments_omitted"));
    let result = package.convert(ODS);
    assert!(result.is_acceptable(), "{:?}", result.diagnostics);
    assert!(read_content_xml(&result.udf_bytes).contains("1.234,50 ₺"));
}

#[test]
fn ods_endless_empty_areas_are_cut_and_endless_content_is_refused() {
    let padding = "<table:table-cell table:number-columns-repeated=\"16382\"/>";
    let content = "<table:table-column table:number-columns-repeated=\"16384\"/>".to_string()
        + &row(&[&cell("a"), &cell("b"), padding])
        + "<table:table-row table:number-rows-repeated=\"500000\"><table:table-cell table:number-columns-repeated=\"16384\"/></table:table-row>"
        + &row(&[&cell("c"), padding])
        + "<table:table-row table:number-rows-repeated=\"548574\"><table:table-cell table:style-name=\"Box\" table:number-columns-repeated=\"16384\"/></table:table-row>";
    let parsed = Package::body(sheet("S", "", &content))
        .automatic(
            "<style:style style:name=\"Box\" style:family=\"table-cell\"><style:table-cell-properties fo:border=\"1pt solid #000000\"/></style:style>",
        )
        .ods();
    let table = parsed.table();
    assert_eq!((table.rows.len(), table.column_count), (3, 2));
    assert!(parsed.has("ods.empty_area_collapsed"));

    for repeated in [
        format!(
            "<table:table-row table:number-rows-repeated=\"1048576\">{}</table:table-row>",
            cell("x")
        ),
        row(&[
            "<table:table-cell table:number-columns-repeated=\"16384\"><text:p>x</text:p></table:table-cell>",
        ]),
        String::from(
            "<table:table-row table:number-rows-repeated=\"5000\"><table:table-cell table:number-columns-repeated=\"200\"><text:p>x</text:p></table:table-cell></table:table-row>",
        ),
    ] {
        assert!(is_limit_error(
            &Package::body(sheet("S", "", &repeated)).ods_error()
        ));
    }
}

#[test]
fn ods_merges_survive_repeated_rows_and_whole_column_merges() {
    let merged = "<table:table-cell table:number-columns-spanned=\"2\" table:number-rows-spanned=\"1\"><text:p>Ara toplam</text:p></table:table-cell><table:covered-table-cell/>";
    let whole_column = "<table:table-cell table:number-columns-spanned=\"1\" table:number-rows-spanned=\"1048576\"><text:p>yan</text:p></table:table-cell>";
    let covered = "<table:covered-table-cell/>";
    let parsed = Package::body(sheet(
        "S",
        "",
        &(row(&[whole_column, &cell("a"), &cell("b")])
            + &format!(
                "<table:table-row table:number-rows-repeated=\"3\">{covered}{merged}</table:table-row>"
            )
            + &format!(
                "<table:table-row table:number-rows-repeated=\"1048572\">{covered}</table:table-row>"
            )),
    ))
    .ods();
    let table = parsed.table();
    assert_eq!(
        row_texts(table),
        [
            vec!["yan", "a", "b"],
            vec!["Ara toplam"],
            vec!["Ara toplam"],
            vec!["Ara toplam"],
        ]
    );
    assert_eq!(table.rows[0].cells[0].row_span, 4);
    assert_eq!(table.rows[3].cells[0].col_span, 2);
}

#[test]
fn ods_leaves_out_hidden_content_and_says_so() {
    let hidden = "table:visibility=\"collapse\"";
    let content = format!(
        "<table:table-column/><table:table-column {hidden}/><table:table-column/>{}\
         <table:table-row {hidden}>{}</table:table-row>\
         <table:table-row table:visibility=\"filter\">{}</table:table-row>{}",
        row(&[&cell("A1"), &cell("GIZLI"), &cell("C1")]),
        cell("GIZLI"),
        cell("GIZLI"),
        row(&[&cell("A4"), &cell("GIZLI"), &cell("C4")])
    );
    let parsed = Package::body(
        sheet("Görünen", "", &content)
            + &sheet("Gizli", "table:style-name=\"Off\"", &row(&[&cell("GIZLI")]))
            + &sheet("Boş", "", &row(&["<table:table-cell/>"])),
    )
    .automatic(
        "<style:style style:name=\"Off\" style:family=\"table\"><style:table-properties table:display=\"false\"/></style:style>",
    )
    .ods();
    assert_eq!(row_texts(parsed.table()), [["A1", "C1"], ["A4", "C4"]]);
    assert!(!parsed.doc.plain_text().contains("GIZLI"));
    for code in [
        "ods.hidden_sheets_omitted",
        "ods.hidden_rows_omitted",
        "ods.hidden_columns_omitted",
        "ods.empty_sheets_skipped",
    ] {
        assert!(parsed.has(code), "{code}");
    }
}

#[test]
fn ods_honours_print_ranges_and_page_style() {
    let grid = |tag: &str| -> String {
        (1..=4)
            .map(|r| {
                let cells: Vec<String> = (1..=4).map(|c| cell(&format!("{tag}{r}{c}"))).collect();
                row(&cells.iter().map(String::as_str).collect::<Vec<_>>())
            })
            .collect()
    };
    let parsed = Package::body(
        sheet(
            "Bir",
            "table:style-name=\"Wide\" table:print-ranges=\"Bir.B2:Bir.C3 $Bir.$D$4\"",
            &grid("a"),
        ) + &sheet("İki", "table:print=\"false\"", &grid("b")),
    )
    .automatic("<style:style style:name=\"Wide\" style:family=\"table\" style:master-page-name=\"Yatay\"/>")
    .masters(
        PAGE_LAYOUTS,
        "<style:master-page style:name=\"Default\" style:page-layout-name=\"A4\"/>\
         <style:master-page style:name=\"Yatay\" style:page-layout-name=\"Wide\">\
         <style:header><style:region-left><text:p><text:sheet-name>???</text:sheet-name></text:p></style:region-left>\
         <style:region-right><text:p>Dosya No: 2026/1</text:p></style:region-right></style:header></style:master-page>",
    )
    .ods();
    let tables: Vec<_> = parsed
        .doc
        .body
        .iter()
        .filter_map(|b| match b {
            Block::Table(t) => Some(row_texts(t)),
            _ => None,
        })
        .collect();
    assert_eq!(
        tables,
        [
            vec![vec!["a22", "a23"], vec!["a32", "a33"]],
            vec![vec!["a44"]]
        ]
    );
    assert_eq!(
        parsed.doc.page_layout.orientation,
        PageOrientation::Landscape
    );
    assert!(section_text(&parsed.doc.headers[0]).contains("Dosya No: 2026/1"));
    assert!(parsed.has("ods.outside_print_range_omitted"));
    assert!(parsed.has("ods.unprinted_sheets_omitted"));
}

#[test]
fn ods_wide_sheets_are_scaled_and_unreadable_ones_blocked() {
    let wide = |columns: usize| {
        let cells: Vec<String> = (0..columns).map(|c| cell(&format!("s{c}"))).collect();
        Package::body(sheet(
            "S",
            "",
            &(format!("<table:table-column table:style-name=\"C\" table:number-columns-repeated=\"{columns}\"/>")
                + &row(&cells.iter().map(String::as_str).collect::<Vec<_>>())),
        ))
        .automatic("<style:style style:name=\"C\" style:family=\"table-column\"><style:table-column-properties style:column-width=\"1in\"/></style:style>")
    };
    let package = wide(12);
    let parsed = package.ods();
    let total: f64 = parsed
        .table()
        .column_widths
        .iter()
        .map(|w| match w {
            ColumnWidth::Points(pt) => *pt,
            _ => panic!("absolute widths"),
        })
        .sum();
    assert!(total <= parsed.doc.page_layout.printable_width_pt() + 0.1);
    let size = paragraphs(&parsed.table().rows[0].cells[0].blocks)[0]
        .default_text_style
        .font_size_pt
        .expect("a size");
    assert!(size < 8.0, "text shrinks with the columns: {size}");
    assert_eq!(
        parsed.severity("ods.sheet_scaled_to_page"),
        Some(DiagnosticSeverity::Warning)
    );
    assert!(package.convert(ODS).is_acceptable());

    let result = wide(120).convert(ODS);
    assert!(!result.is_acceptable());
    assert!(
        result
            .diagnostics
            .iter()
            .any(|d| d.code == "ods.sheet_too_wide" && d.severity == DiagnosticSeverity::Error)
    );
}

#[test]
fn ods_long_titles_use_the_empty_cells_beside_them() {
    let title = "T.C. SENTETİK İŞ MAHKEMESİ GİDER AVANSI HESAP TABLOSU";
    let parsed = Package::body(
        sheet(
            "Bir",
            "",
            &(row(&[
                &cell(title),
                "<table:table-cell/>",
                "<table:table-cell/>",
                &cell("son"),
            ]) + &row(&[&cell(title), &cell("dolu"), &cell("x"), &cell("y")])),
        ) + &sheet("İki", "", &row(&[&cell("ikinci sayfa")])),
    )
    .ods();
    let table = parsed.table();
    assert_eq!(table.rows[0].cells[0].col_span, 3);
    assert_eq!(table.rows[1].cells[0].col_span, 1);
    assert_eq!(row_texts(table)[0], [title, "son"]);
    let text = parsed.doc.plain_text();
    assert!(text.contains("İki\nikinci sayfa"));
    assert_eq!(parsed.doc.stats().page_breaks, 1);
}

#[path = "../../../tests/regression/ods.rs"]
mod audit_sheet;
