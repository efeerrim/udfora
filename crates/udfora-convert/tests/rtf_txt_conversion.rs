mod common;

use std::time::Instant;

use udfora_convert::parsers::rtf::{parse_rtf_bytes, sanitize_rtf_for_rendering};
use udfora_convert::parsers::txt::parse_txt_bytes;
use udfora_convert::{ConversionOptions, ConvertError, convert_bytes_with_hint};
use udfora_core::{
    CoreError, Diagnostic, DiagnosticCategory, DiagnosticCollector, DiagnosticSeverity,
    SecurityLimits,
};
use udfora_document::{
    Block, BorderStyle, Color, Document, HeaderFooterKind, ImageAnchor, Inline, LineSpacing,
    ListKind, PageOrientation, Paragraph, TabAlignment, TabLeader, Table, TableCell, TextAlignment,
    TextRun, validate_document_invariants,
};

// ----- Helpers -------------------------------------------------------------------------------------

const HEADER: &str = concat!(
    r"{\rtf1\ansi\ansicpg1254\deff0",
    r"{\fonttbl{\f0\fnil\fcharset162 Arial;}{\f1\froman\fcharset0 Times New Roman;}",
    r"{\f2\ftech\fcharset2 Symbol;}{\f3\fnil\fcharset2 Wingdings;}",
    r"{\f4\fnil\fcharset128 MS Mincho;}{\f5\fnil\fcharset204 Arial Cyr;}",
    r"{\f6\fnil\fcharset161 Arial Greek;}{\f7\fnil\fcharset254 Terminal;}}",
    r"{\colortbl;\red255\green0\blue0;\red0\green0\blue255;}",
    r"\paperw11906\paperh16838\margl1440\margr1134\margt1440\margb1440 ",
);

/// Wraps an RTF body in a complete document. Bytes above 0x7F are written as they are.
fn rtf_bytes(body: &[u8]) -> Vec<u8> {
    let mut out = HEADER.as_bytes().to_vec();
    out.extend_from_slice(body);
    out.push(b'}');
    out
}

fn rtf(body: &str) -> Vec<u8> {
    assert!(body.is_ascii(), "non-ASCII letters must be escaped in RTF");
    rtf_bytes(body.as_bytes())
}

type Parsed = (Document, Vec<Diagnostic>);
type Parser =
    fn(&[u8], &SecurityLimits, &mut DiagnosticCollector) -> udfora_convert::Result<Document>;

fn run(parser: Parser, bytes: &[u8], limits: &SecurityLimits) -> udfora_convert::Result<Parsed> {
    let mut diagnostics = DiagnosticCollector::default();
    let document = parser(bytes, limits, &mut diagnostics)?;
    validate_document_invariants(&document, limits).expect("the parser built an invalid document");
    let diagnostics = diagnostics.into_vec();
    for diagnostic in &diagnostics {
        assert!(!diagnostic.message_en.is_empty() && !diagnostic.message_tr.is_empty());
        assert_ne!(diagnostic.message_en, diagnostic.message_tr);
    }
    Ok((document, diagnostics))
}

fn parse_source(bytes: &[u8]) -> Parsed {
    run(parse_rtf_bytes, bytes, &SecurityLimits::default()).unwrap()
}

fn parse(body: &str) -> Parsed {
    parse_source(&rtf(body))
}

/// Parses a body that must convert without any warning or error.
fn parse_clean(body: &str) -> Document {
    let (document, diagnostics) = parse(body);
    let problems: Vec<_> = diagnostics
        .iter()
        .filter(|d| d.severity != DiagnosticSeverity::Info)
        .map(|d| d.code.as_str())
        .collect();
    assert!(problems.is_empty(), "unexpected diagnostics: {problems:?}");
    document
}

fn txt(bytes: &[u8]) -> Parsed {
    run(parse_txt_bytes, bytes, &SecurityLimits::default()).unwrap()
}

fn severity(diagnostics: &[Diagnostic], code: &str) -> Option<DiagnosticSeverity> {
    diagnostics
        .iter()
        .find(|d| d.code == code)
        .map(|d| d.severity)
}

#[track_caller]
fn assert_reported(diagnostics: &[Diagnostic], code: &str, expected: DiagnosticSeverity) {
    let codes: Vec<_> = diagnostics.iter().map(|d| d.code.as_str()).collect();
    assert_eq!(
        severity(diagnostics, code),
        Some(expected),
        "{code} in {codes:?}"
    );
}

#[track_caller]
fn assert_blocks_output(diagnostics: &[Diagnostic], code: &str) {
    assert_reported(diagnostics, code, DiagnosticSeverity::Error);
    let diagnostic = diagnostics.iter().find(|d| d.code == code).unwrap();
    assert_eq!(diagnostic.category, DiagnosticCategory::Fidelity);
}

fn paragraphs(document: &Document) -> Vec<&Paragraph> {
    document
        .body
        .iter()
        .filter_map(|block| match block {
            Block::Paragraph(paragraph) => Some(paragraph),
            _ => None,
        })
        .collect()
}

fn lines(document: &Document) -> Vec<String> {
    paragraphs(document)
        .iter()
        .map(|p| p.plain_text())
        .collect()
}

fn runs(paragraph: &Paragraph) -> Vec<&TextRun> {
    paragraph
        .inlines
        .iter()
        .filter_map(|inline| match inline {
            Inline::TextRun(run) => Some(run),
            _ => None,
        })
        .collect()
}

#[track_caller]
fn run_with<'a>(document: &'a Document, text: &str) -> &'a TextRun {
    paragraphs(document)
        .into_iter()
        .flat_map(runs)
        .find(|run| run.text == text)
        .unwrap_or_else(|| panic!("no run {text:?} in {:?}", lines(document)))
}

fn tables(document: &Document) -> Vec<&Table> {
    tables_in(&document.body)
}

fn tables_in(blocks: &[Block]) -> Vec<&Table> {
    blocks
        .iter()
        .filter_map(|block| match block {
            Block::Table(table) => Some(table),
            _ => None,
        })
        .collect()
}

fn cell_text(cell: &TableCell) -> String {
    cell.blocks
        .iter()
        .filter_map(|block| match block {
            Block::Paragraph(paragraph) => Some(paragraph.plain_text()),
            _ => None,
        })
        .collect::<Vec<_>>()
        .join("|")
}

fn table_texts(table: &Table) -> Vec<Vec<String>> {
    table
        .rows
        .iter()
        .map(|row| row.cells.iter().map(cell_text).collect())
        .collect()
}

fn hex(data: &[u8]) -> String {
    data.iter().map(|byte| format!("{byte:02x}")).collect()
}

fn is_limit_error<T>(result: &udfora_convert::Result<T>) -> bool {
    matches!(
        result,
        Err(ConvertError::Core(CoreError::SecurityLimitExceeded(_)))
    )
}

// ----- RTF: text integrity -------------------------------------------------------------------------

#[test]
fn turkish_letters_survive_every_escape_form() {
    let document = parse_clean(concat!(
        r"\'dd\'fe\'e7i \'c7a\'f0r\'fd \'d6\'fc\'de\'d0\par ",
        r"\uc1\u304?\u351\'fe\u231? \u199 ?a\u287{}?\u305\'fd\par ",
        r"\uc2\u287??\u350\'de\'de!\par ",
        r"{\uc0\u287 \u252 }\u305?\par ",
        r"{\upr{ansi}{\*\ud{\uc0\u350 \u252 kr\u252 }}}\par",
    ));
    assert_eq!(
        lines(&document),
        ["İşçi Çağrı ÖüŞĞ", "İşç Çağ?ı", "ğŞ!", "ğüı", "Şükrü"]
    );

    // Some old programs write the letters as raw bytes.
    let raw = parse_source(&rtf_bytes(b"\xDD\xFE\xE7i \xC7a\xF0r\xFD\\par"));
    assert_eq!(lines(&raw.0), ["İşçi Çağrı"]);
}

#[test]
fn unicode_escapes_accept_negative_values_and_split_surrogate_pairs() {
    // LibreOffice changes \uc between the two halves of a pair.
    let document = parse_clean(concat!(
        r"\uc1\u-1234 ?|\u-10179?\u-8704?|\u55357?\u56832?|",
        r"\uc0 \u55349\uc1 \u56420\'3f\par",
    ));
    assert_eq!(lines(&document), ["\u{FB2E}|😀|😀|\u{1D464}"]);

    let (document, diagnostics) = parse(r"a\u-10179?b\par");
    assert_eq!(lines(&document), ["a\u{FFFD}b"]);
    assert_blocks_output(&diagnostics, "rtf.undecodable_text");
}

#[test]
fn each_font_charset_selects_its_own_code_page() {
    let document = parse_clean(concat!(
        r"{\f5 \'cf\'f0\'e0\'e2\'e4\'e0} {\f6 \'c1\'e8\'de\'ed\'e1} ",
        r"{\f4 \'93\'fa\'96\'7b\'83\'5c} \'fe\par",
    ));
    assert_eq!(lines(&document), ["Правда Αθήνα 日本ソ ş"]);

    let (document, diagnostics) = parse(r"{\f7 a\'81}\par");
    assert_eq!(lines(&document), ["a\u{FFFD}"]);
    assert_blocks_output(&diagnostics, "rtf.unsupported_codepage");

    let (document, diagnostics) = parse(r"a\'81b\par");
    assert_eq!(lines(&document), ["a\u{FFFD}b"]);
    assert_blocks_output(&diagnostics, "rtf.undecodable_text");
}

#[test]
fn doubtful_code_pages_are_reported_instead_of_guessed_silently() {
    // The font claims Western European text inside a Turkish document.
    let (document, diagnostics) = parse(r"{\f1 \'dd\'fe\'f0\'fd}\par");
    assert_eq!(lines(&document), ["İşğı"]);
    assert_reported(
        &diagnostics,
        "rtf.turkish_codepage_assumed",
        DiagnosticSeverity::Warning,
    );

    let (document, diagnostics) =
        parse_source(br"{\rtf1\ansi\ansicpg1252{\fonttbl{\f0\fcharset0 Arial;}}\f0 ba\'fe\par}");
    assert_eq!(lines(&document), ["baþ"]);
    assert_reported(
        &diagnostics,
        "rtf.western_letters_suspicious",
        DiagnosticSeverity::Warning,
    );

    let (document, diagnostics) = parse_source(br"{\rtf1\ansi\deflang1055 ba\'fe\par}");
    assert_eq!(lines(&document), ["baş"]);
    assert_reported(
        &diagnostics,
        "rtf.turkish_codepage_assumed",
        DiagnosticSeverity::Warning,
    );
}

#[test]
fn symbol_font_characters_become_unicode_or_block_the_output() {
    // Characters from both ends and the middle of the table: a shifted table would show here.
    let document = parse_clean(concat!(
        r#"{\f2 !"Aaz~\'a5\'b0\'b3\'b7\'d6\'e5\'f2} "#,
        r"{\field{\*\fldinst SYMBOL 177 \\f ",
        r#""Symbol" \\s 12}{\fldrslt}}\par"#,
    ));
    assert_eq!(lines(&document), ["!∀Ααζ∼∞°≥•√∑∫ ±"]);

    let document = parse_clean(r"{\f3 \'fc\'a8\'fe\'e0}\par");
    assert_eq!(lines(&document), ["✓☐☑→"]);

    let (_, diagnostics) = parse(r"{\f3 \'31}\par");
    assert_blocks_output(&diagnostics, "rtf.symbol_unmapped");
}

#[test]
fn hidden_and_deleted_text_is_left_out_and_reported() {
    let (document, diagnostics) = parse(concat!(
        r"A{\v parola123}B{\deleted silinen}C{\revised eklenen}D{\*\annotation yorum}",
        r"{\*\bilinmeyen x{y}}{\bilinmeyen E}\par",
    ));
    assert_eq!(lines(&document), ["ABCeklenenDE"]);
    for code in [
        "rtf.hidden_text_omitted",
        "rtf.tracked_deletion_omitted",
        "rtf.tracked_insertion_accepted",
        "rtf.comments_omitted",
    ] {
        assert_reported(&diagnostics, code, DiagnosticSeverity::Warning);
    }
    let report = format!("{diagnostics:?}");
    assert!(!report.contains("parola123") && !report.contains("silinen"));
}

#[test]
fn text_skipped_in_the_middle_of_a_group_blocks_the_output() {
    // Readers skip an unknown `\*` group. Here the marker comes after the text has started.
    for body in [
        r"{once \*\bilinmeyen sonra}\par",
        r"once\par\*\bilinmeyen{\b sonra\par}",
        r"once\*\bilinmeyen\u351?\par",
    ] {
        let (document, diagnostics) = parse(body);
        assert_eq!(lines(&document)[0].trim(), "once");
        assert_blocks_output(&diagnostics, "rtf.skipped_text");
        let (copy, diagnostics) = sanitize(body);
        assert_blocks_output(&diagnostics, "rtf.skipped_text");
        assert!(parse_source(&copy).0.full_plain_text().contains("once"));
    }
}

#[test]
fn special_symbols_and_breaks_keep_their_meaning() {
    let document = parse_clean(concat!(
        r"\{a\}\\b\~c\_d\emdash\endash\lquote x\rquote\ldblquote y\rdblquote\bullet\tab z\line w",
        "\\\nyeni\\\r\nson\\par\r\n",
    ));
    assert_eq!(
        lines(&document),
        ["{a}\\b\u{A0}c\u{2011}d—–‘x’“y”•\tz\nw", "yeni", "son"]
    );
}

// ----- RTF: formatting -----------------------------------------------------------------------------

#[test]
fn character_formatting_follows_groups_and_plain() {
    let document = parse_clean(concat!(
        r"\pard\plain\f0\fs24 duz {\b kalin}{\i egik}{\ul alti}{\strike ustu}{\cf1 kirmizi}",
        r"{\highlight2 boyali}{\f1\fs28 buyuk}{\b\i\fs40\plain temiz}{\ul\b1\b0 kapali}\par",
    ));
    let style = |text: &str| &run_with(&document, text).style;
    assert_eq!(style("kalin").bold, Some(true));
    assert_ne!(style("kalin").italic, Some(true));
    assert_eq!(style("egik").italic, Some(true));
    assert_eq!(style("alti").underline, Some(true));
    assert_eq!(style("ustu").strikethrough, Some(true));
    assert_eq!(style("kirmizi").foreground, Some(Color::rgb(255, 0, 0)));
    assert_eq!(style("boyali").background, Some(Color::rgb(0, 0, 255)));
    assert_eq!(
        style("buyuk").font_family.as_deref(),
        Some("Times New Roman")
    );
    assert_eq!(style("buyuk").font_size_pt, Some(14.0));
    assert_eq!(style("temiz").font_size_pt, Some(12.0));
    assert_ne!(style("temiz").bold, Some(true));
    assert_ne!(style("temiz").italic, Some(true));
    assert_ne!(style("kapali").bold, Some(true));
}

#[test]
fn capitals_use_turkish_rules_and_raised_text_is_never_silently_flattened() {
    let document =
        parse_clean(r"{\lang1055\caps istanbul \'fd\'fe\'fdk}{\lang1033\caps  file}\par");
    assert_eq!(lines(&document), ["İSTANBUL IŞIK FILE"]);

    let (document, diagnostics) = parse(r"10{\super 3} m{\super 2} H{\sub 2}O\par");
    assert_eq!(lines(&document), ["10³ m² H₂O"]);
    assert_reported(
        &diagnostics,
        "rtf.superscript_as_unicode",
        DiagnosticSeverity::Info,
    );

    let (document, diagnostics) = parse(r"1{\super inci} madde\par");
    assert_eq!(lines(&document), ["1inci madde"]);
    assert_reported(
        &diagnostics,
        "rtf.superscript_flattened",
        DiagnosticSeverity::Warning,
    );
}

#[test]
fn paragraph_formatting_is_converted_from_twips() {
    let document = parse_clean(concat!(
        r"\pard\qc\li720\ri360\fi-360\sb120\sa240\sl360\slmult1\keepn",
        r"\tqr\tldot\tx9000\tqdec\tx9500 a\par",
        r"\pard\qj\fi567\sl-400 b\par\pard\qr\sl400\slmult0\pagebb c\par\pard d\par",
    ));
    let styles: Vec<_> = paragraphs(&document).iter().map(|p| &p.style).collect();
    let first = styles[0];
    assert_eq!(first.alignment, Some(TextAlignment::Center));
    assert_eq!(first.left_indent_pt, Some(36.0));
    assert_eq!(first.right_indent_pt, Some(18.0));
    assert_eq!(first.hanging_indent_pt, Some(18.0));
    assert_eq!(first.first_line_indent_pt, None);
    assert_eq!(first.space_before_pt, Some(6.0));
    assert_eq!(first.space_after_pt, Some(12.0));
    assert_eq!(first.line_spacing, Some(LineSpacing::Multiplier(1.5)));
    assert!(first.keep_with_next);
    let tabs: Vec<_> = first
        .tabs
        .iter()
        .map(|t| (t.position_pt, t.alignment, t.leader))
        .collect();
    assert_eq!(
        tabs,
        [
            (450.0, TabAlignment::Right, TabLeader::Dot),
            (475.0, TabAlignment::Decimal, TabLeader::None),
        ]
    );
    assert_eq!(styles[1].alignment, Some(TextAlignment::Justify));
    assert_eq!(styles[1].first_line_indent_pt, Some(28.35));
    assert_eq!(styles[1].line_spacing, Some(LineSpacing::ExactPt(20.0)));
    assert_eq!(styles[2].alignment, Some(TextAlignment::Right));
    assert_eq!(styles[2].line_spacing, Some(LineSpacing::AtLeastPt(20.0)));
    assert!(styles[2].page_break_before);
    assert!(!styles[3].page_break_before);
    assert_eq!(styles[3].left_indent_pt, None);
    assert!(styles[3].tabs.is_empty());
}

// ----- RTF: lists ----------------------------------------------------------------------------------

const LIST_TABLES: &str = concat!(
    r"{\*\listtable{\list\listtemplateid1{\listlevel\levelnfc0\levelstartat1",
    r"{\leveltext\'02\'00.;}{\levelnumbers\'01;}\fi-360\li720}\listid5}}",
    r"{\*\listoverridetable{\listoverride\listid5\listoverridecount0\ls1}}",
);

#[test]
fn list_numbers_are_native_only_when_uyap_would_show_the_same_number() {
    let (document, diagnostics) = parse(&format!(
        "{LIST_TABLES}{}",
        concat!(
            r"\pard\ls1{\listtext 1.\tab}bir\par{\listtext 2.\tab}iki\par",
            r"\pard ara\par\ls1{\listtext 5.\tab}bes\par",
            r"\pard{\pntext\f2\'b7\tab}{\*\pn\pnlvlblt\pnf2{\pntxtb\'b7}}madde\par",
        )
    ));
    assert_eq!(lines(&document), ["bir", "iki", "ara", "5.\tbes", "madde"]);
    let kinds: Vec<_> = paragraphs(&document)
        .iter()
        .map(|p| p.style.list.as_ref().map(|list| list.kind))
        .collect();
    assert_eq!(
        kinds,
        [
            Some(ListKind::Numbered),
            Some(ListKind::Numbered),
            None,
            None,
            Some(ListKind::Bulleted),
        ]
    );
    assert_reported(
        &diagnostics,
        "rtf.list_numbers_as_text",
        DiagnosticSeverity::Info,
    );
    assert!(severity(&diagnostics, "rtf.list_number_missing").is_none());
}

#[test]
fn a_list_paragraph_without_its_stored_number_blocks_the_output() {
    let (_, diagnostics) = parse(&format!(r"{LIST_TABLES}\pard\ls1\ilvl0 madde\par"));
    assert_blocks_output(&diagnostics, "rtf.list_number_missing");
}

// ----- RTF: tables ---------------------------------------------------------------------------------

#[test]
fn cell_borders_padding_and_shading_stay_on_their_own_side() {
    // Word stores the left cell padding in \clpadt and the top one in \clpadl.
    let document = parse_clean(concat!(
        r"\trowd\trgaph70\trhdr\clbrdrt\brdrs\brdrw10\clbrdrl\brdrdb\brdrw30\brdrcf1\clbrdrb\brdrnone",
        r"\clbrdrr\brdrdash\brdrw15\clcbpat2\clvertalc\clpadt200\clpadft3\clpadl60\clpadfl3\cellx2000",
        r"\clvertalb\cellx5000\intbl \'dd\'fe\cell B\par C\cell\row\pard son\par",
    ));
    let table = tables(&document)[0];
    assert_eq!(table_texts(table), [["İş", "B|C"]]);
    assert!(table.rows[0].is_header);
    assert_eq!(lines(&document), ["son"]);
    let widths = serde_json::to_string(&table.column_widths).unwrap();
    assert_eq!(widths, r#"[{"points":100.0},{"points":150.0}]"#);

    let [first, second] = &table.rows[0].cells[..] else {
        panic!("two cells expected");
    };
    let edge = |edge: &Option<udfora_document::BorderEdge>| {
        edge.as_ref().map(|e| (e.style, e.width_pt, e.color))
    };
    let black = Color::rgb(0, 0, 0);
    assert_eq!(
        edge(&first.borders.top),
        Some((BorderStyle::Single, 0.5, black))
    );
    assert_eq!(
        edge(&first.borders.left),
        Some((BorderStyle::Double, 1.5, Color::rgb(255, 0, 0)))
    );
    assert_eq!(
        edge(&first.borders.right),
        Some((BorderStyle::Dashed, 0.75, black))
    );
    assert_eq!(
        first.borders.bottom.as_ref().unwrap().style,
        BorderStyle::None
    );
    assert_eq!(first.padding.left_pt, Some(10.0));
    assert_eq!(first.padding.top_pt, Some(3.0));
    assert_eq!(first.background, Some(Color::rgb(0, 0, 255)));
    assert_eq!(first.vertical_align, udfora_document::VerticalAlign::Center);
    assert_eq!(
        second.vertical_align,
        udfora_document::VerticalAlign::Bottom
    );
    assert_eq!(second.background, None);
}

#[test]
fn merged_cells_become_spans_without_losing_the_neighbours() {
    let document = parse_clean(concat!(
        r"\trowd\clvmgf\cellx2000\clmgf\cellx4000\clmrg\cellx6000",
        r"\intbl V\cell H\cell\cell\row",
        r"\trowd\clvmrg\cellx2000\cellx4000\cellx6000\intbl\cell x\cell y\cell\row",
        r"\trowd\cellx2000\cellx6000\intbl p\cell q\cell\row\pard",
    ));
    let table = tables(&document)[0];
    let layout: Vec<_> = table
        .rows
        .iter()
        .flat_map(|row| &row.cells)
        .map(|c| (cell_text(c), c.grid_row, c.grid_col, c.row_span, c.col_span))
        .collect();
    let cell = |text: &str, r, c, rs, cs| (text.to_string(), r, c, rs, cs);
    assert_eq!(
        layout,
        [
            cell("V", 0, 0, 2, 1),
            cell("H", 0, 1, 1, 2),
            cell("x", 1, 1, 1, 1),
            cell("y", 1, 2, 1, 1),
            cell("p", 2, 0, 1, 1),
            cell("q", 2, 1, 1, 2),
        ]
    );
}

#[test]
fn text_inside_a_merged_away_cell_is_kept() {
    let (document, _) = parse(concat!(
        r"\trowd\clmgf\cellx2000\clmrg\cellx4000\intbl a\cell gizlenen\cell\row",
        r"\trowd\clvmgf\cellx2000\cellx4000\intbl b\cell c\cell\row",
        r"\trowd\clvmrg\cellx2000\cellx4000\intbl altta\cell d\cell\row\pard",
    ));
    let text = document.full_plain_text();
    for word in ["a", "gizlenen", "b", "c", "altta", "d"] {
        assert!(text.contains(word), "{word} missing in {text:?}");
    }
}

#[test]
fn nested_tables_stay_inside_their_cell() {
    let document = parse_clean(concat!(
        r"\pard\intbl\itap2 ic1\nestcell ic2\nestcell",
        r"{\*\nesttableprops\trowd\cellx1000\cellx2000\nestrow}{\nonesttables\par yedek}",
        r"\pard\intbl\itap1 dis\cell yan\cell\trowd\cellx5000\cellx9000\row\pard son\par",
    ));
    let outer = tables(&document)[0];
    assert_eq!(table_texts(outer), [["dis", "yan"]]);
    let inner = tables_in(&outer.rows[0].cells[0].blocks);
    assert_eq!(table_texts(inner[0]), [["ic1", "ic2"]]);
    assert!(!document.full_plain_text().contains("yedek"));
}

#[test]
fn damaged_tables_keep_every_cell_text() {
    let (document, diagnostics) = parse(concat!(
        r"\trowd\cellx2000\cellx4000\intbl bir\cell iki\cell uc\cell\row",
        r"\trowd\cellx2000\cellx4000\intbl tek\cell\row\pard ",
        r"\trowd\cellx3000\cellx1000\cellx99999999\intbl a\cell b\cell c\cell\row",
        r"\trowd\cellx2000\intbl satiri yok\cell kuyruk",
    ));
    let text = document.full_plain_text();
    for word in [
        "bir",
        "iki",
        "uc",
        "tek",
        "a",
        "b",
        "c",
        "satiri yok",
        "kuyruk",
    ] {
        assert!(text.contains(word), "{word} missing in {text:?}");
    }
    assert_reported(
        &diagnostics,
        "rtf.table_repaired",
        DiagnosticSeverity::Warning,
    );
}

// ----- RTF: images, objects and drawings -----------------------------------------------------------

fn png_pict(extra: &str) -> String {
    let png = common::make_synthetic_png(20, 10, 10, 120, 200);
    format!(
        r"{{\pict\pngblip\picw20\pich10\picwgoal1440\pichgoal720{extra} {}}}",
        hex(&png)
    )
}

fn images(document: &Document) -> Vec<&udfora_document::ImageElement> {
    paragraphs(document)
        .iter()
        .flat_map(|p| &p.inlines)
        .filter_map(|inline| match inline {
            Inline::Image(image) => Some(image),
            _ => None,
        })
        .collect()
}

#[test]
fn pictures_keep_their_bytes_and_display_size() {
    let png = common::make_synthetic_png(20, 10, 10, 120, 200);
    let jpeg = common::make_synthetic_jpeg(32, 16);
    let mut body = format!(
        r"{}\par {{\pict\jpegblip\picwgoal2880\pichgoal1440 {}}}\par {{\pict\pngblip\picwgoal1440\pichgoal720\bin{} ",
        png_pict(r"\picscalex50\picscaley200"),
        hex(&jpeg),
        png.len(),
    )
    .into_bytes();
    body.extend_from_slice(&png);
    body.extend_from_slice(br"}\par");
    let (document, diagnostics) = parse_source(&rtf_bytes(&body));
    assert!(diagnostics.is_empty(), "{diagnostics:?}");

    let sizes: Vec<_> = images(&document)
        .iter()
        .map(|i| (i.width_pt, i.height_pt, &i.anchor))
        .collect();
    assert_eq!(
        sizes,
        [
            (36.0, 72.0, &ImageAnchor::Inline),
            (144.0, 72.0, &ImageAnchor::Inline),
            (72.0, 36.0, &ImageAnchor::Inline),
        ]
    );
    // The hex and the binary PNG are the same picture, stored once.
    assert_eq!(document.resources.len(), 2);
    assert_eq!(document.resources[0].bytes, png);
    assert_eq!(document.resources[1].bytes, jpeg);
}

#[test]
fn a_cropped_picture_does_not_show_the_hidden_part() {
    let (document, _) = parse(&format!(r"{}\par", png_pict(r"\piccropl720")));
    assert_eq!(images(&document)[0].width_pt, 36.0);
    let resource = &document.resources[0];
    assert_eq!((resource.pixel_width, resource.pixel_height), (10, 10));
}

#[test]
fn unreadable_pictures_block_the_output() {
    let png = hex(&common::make_synthetic_png(20, 10, 1, 2, 3));
    let jpeg = hex(&common::make_synthetic_jpeg(32, 16));
    for (body, code) in [
        (
            r"{\pict\wmetafile8\picwgoal1440\pichgoal720 0102}\par".to_string(),
            "rtf.image_format_unsupported",
        ),
        (
            r"{\pict\emfblip\picwgoal1440\pichgoal720 0102}\par".to_string(),
            "rtf.image_format_unsupported",
        ),
        (
            format!(r"{{\pict\pngblip {}}}\par", &png[..png.len() / 2]),
            "rtf.image_decode_failed",
        ),
        (
            format!(r"{{\pict\jpegblip {}}}\par", &jpeg[..jpeg.len() * 3 / 4]),
            "rtf.image_decode_failed",
        ),
        (
            r"{\pict\pngblip zz}\par".to_string(),
            "rtf.image_decode_failed",
        ),
    ] {
        let (document, diagnostics) = parse(&body);
        assert_blocks_output(&diagnostics, code);
        assert_eq!(document.stats().unsupported_elements, 1);
        assert!(document.resources.is_empty());
    }
}

#[test]
fn a_picture_and_its_fallback_are_read_once() {
    let pict = png_pict("");
    let document = parse_clean(&format!(
        r"{{\*\shppict{pict}}}{{\nonshppict{{\pict\wmetafile8 0102}}}}\par"
    ));
    assert_eq!(images(&document).len(), 1);

    // When the first copy is unreadable, the second one is used.
    let (document, diagnostics) = parse(&format!(
        r"{{\*\shppict{{\pict\emfblip 0102}}}}{{\nonshppict{pict}}}\par"
    ));
    assert_eq!(images(&document).len(), 1);
    assert!(
        diagnostics
            .iter()
            .all(|d| d.severity != DiagnosticSeverity::Error)
    );
}

#[test]
fn embedded_objects_are_never_opened_and_their_preview_is_used() {
    let (document, diagnostics) = parse(&format!(
        r"{{\object\objemb{{\*\objclass Excel.Sheet.8}}{{\*\objdata 0105deadbeef}}{{\result{}}}}}\par",
        png_pict("")
    ));
    assert_eq!(images(&document).len(), 1);
    assert_reported(
        &diagnostics,
        "rtf.embedded_object_not_opened",
        DiagnosticSeverity::Warning,
    );
    assert!(severity(&diagnostics, "rtf.object_without_preview").is_none());

    for body in [
        r"a{\object\objemb{\*\objdata 0105}}b\par",
        r"a{\object\objocx{\*\objdata 0105}{\result }}b\par",
    ] {
        let (document, diagnostics) = parse(body);
        assert_eq!(lines(&document), ["ab"]);
        assert_eq!(document.stats().unsupported_elements, 1);
        assert_blocks_output(&diagnostics, "rtf.object_without_preview");
    }
}

#[test]
fn equations_and_drawings_without_a_picture_block_the_output() {
    let (document, diagnostics) = parse(concat!(
        r"{\mmath{\*\moMath{\mr x}}}",
        r"{\shp{\*\shpinst{\sp{\sn shapeType}{\sv 5}}}{\shprslt eski}}\par",
    ));
    assert_blocks_output(&diagnostics, "rtf.equation_unsupported");
    assert_blocks_output(&diagnostics, "rtf.drawing_unsupported");
    assert_eq!(document.stats().unsupported_elements, 2);

    let (document, diagnostics) = parse(concat!(
        r"{\shp{\*\shpinst{\sp{\sn shapeType}{\sv 202}}{\shptxt\pard kutu metni\par}}}",
        r"{\shp{\*\shpinst{\sp{\sn shapeType}{\sv 20}}}}govde\par",
    ));
    assert_eq!(lines(&document), ["govde", "kutu metni"]);
    assert!(
        diagnostics
            .iter()
            .all(|d| d.severity == DiagnosticSeverity::Warning)
    );
    assert_reported(
        &diagnostics,
        "rtf.textbox_flattened",
        DiagnosticSeverity::Warning,
    );
}

// ----- RTF: fields, pages and notes ----------------------------------------------------------------

#[test]
fn fields_use_their_stored_result_and_never_read_outside_files() {
    let document = parse_clean(concat!(
        r#"{\field{\*\fldinst HYPERLINK "https://example.org/a?b=1"}{\fldrslt ba\'f0}} "#,
        r"{\field{\*\fldinst FORMCHECKBOX {\*\formfield{\fftype1\ffres1}}}{\fldrslt}}",
        r"{\field{\*\fldinst FORMCHECKBOX {\*\formfield{\fftype1\ffres0}}}{\fldrslt}}",
        r#"{\field{\*\fldinst DATE \\@ "dd.MM"}{\fldrslt  01.02.2026}}\par"#,
    ));
    assert_eq!(lines(&document), ["bağ ☒☐ 01.02.2026"]);
    let Inline::Hyperlink(link) = &paragraphs(&document)[0].inlines[0] else {
        panic!("hyperlink expected");
    };
    assert_eq!(link.target, "https://example.org/a?b=1");
    assert_eq!(link.runs[0].text, "bağ");

    let (_, diagnostics) = parse(r"{\field{\*\fldinst AUTHOR}{\fldrslt}}\par");
    assert_blocks_output(&diagnostics, "rtf.field_without_result");

    let (_, diagnostics) =
        parse(r#"{\field{\*\fldinst INCLUDEPICTURE "file:///etc/passwd"}{\fldrslt}}\par"#);
    assert_reported(
        &diagnostics,
        "security.external_resource_blocked",
        DiagnosticSeverity::Warning,
    );
    assert_blocks_output(&diagnostics, "rtf.field_without_result");
}

#[test]
fn headers_footers_and_page_numbers_are_kept_apart_from_the_body() {
    let (document, diagnostics) = parse(concat!(
        r"{\header Ba\'felik\par}{\footer\qc Sayfa {\field{\*\fldinst PAGE}{\fldrslt 3}}\par}",
        r"{\headerf Kullanilmayan\par}{\headerl Kullanilmayan\par}Metin\par",
    ));
    assert_eq!(lines(&document), ["Metin"]);
    assert_eq!((document.headers.len(), document.footers.len()), (1, 1));
    assert_eq!(document.headers[0].kind, HeaderFooterKind::Header);
    let Block::Paragraph(footer) = &document.footers[0].blocks[0] else {
        panic!("footer paragraph expected");
    };
    assert_eq!(footer.style.alignment, Some(TextAlignment::Center));
    assert!(matches!(&footer.inlines[1], Inline::Field(field) if field.name == "PAGE"));
    // Without \titlepg and \facingp Word does not print these two headers either.
    assert_reported(
        &diagnostics,
        "rtf.header_inactive_omitted",
        DiagnosticSeverity::Info,
    );

    let (document, diagnostics) =
        parse(r"\sectd\titlepg{\headerf Ilk\par}{\header Diger\par}Metin\par");
    let headers: Vec<_> = document.headers.iter().map(|h| h.start_page).collect();
    assert_eq!(headers.len(), 2);
    assert!(headers.contains(&1) && headers.contains(&2));
    assert_reported(
        &diagnostics,
        "rtf.header_variants",
        DiagnosticSeverity::Warning,
    );
}

#[test]
fn page_geometry_and_section_changes_reach_the_model() {
    let (document, _) = parse(concat!(
        r"\sectd bir\par iki\page uc\par\sect",
        r"\sectd\lndscpsxn\pgwsxn16838\pghsxn11906\marglsxn720 yan\par",
    ));
    let layout = &document.page_layout;
    assert_eq!((layout.width_pt, layout.height_pt), (595.3, 841.9));
    assert_eq!(layout.orientation, PageOrientation::Portrait);
    assert_eq!(
        (layout.margins.left_pt, layout.margins.right_pt),
        (72.0, 56.7)
    );
    assert!(document.body.iter().any(|b| matches!(b, Block::PageBreak)));
    let section = document
        .body
        .iter()
        .find_map(|block| match block {
            Block::SectionBreak(layout) => Some(layout),
            _ => None,
        })
        .unwrap();
    assert_eq!(section.orientation, PageOrientation::Landscape);
    assert_eq!((section.width_pt, section.margins.left_pt), (841.9, 36.0));

    // A file without a paper size gets A4 and says so.
    let (document, diagnostics) = parse_source(br"{\rtf1\ansi x\par}");
    assert!((document.page_layout.width_pt - 595.3).abs() < 1.0);
    assert_reported(
        &diagnostics,
        "rtf.page_size_assumed",
        DiagnosticSeverity::Info,
    );
}

#[test]
fn footnotes_and_endnotes_keep_their_text_and_numbers() {
    let (document, diagnostics) = parse(concat!(
        r"Birinci{\super\chftn{\footnote\pard\plain{\super\chftn} dipnot \'fe\par}} ",
        r"ikinci{\super\chftn{\footnote\pard\plain{\super\chftn} sonraki\par}} ",
        r"son{\super\chftn{\footnote\ftnalt\pard\plain{\super\chftn} sonnot\par}}.\par",
    ));
    let text = document.full_plain_text();
    let body = lines(&document);
    assert!(body[0].starts_with("Birinci¹ ikinci² son"), "{text:?}");
    let place = |needle: &str| {
        text.find(needle)
            .unwrap_or_else(|| panic!("{needle} in {text:?}"))
    };
    assert!(place("¹ dipnot ş") < place("² sonraki"));
    assert!(place("² sonraki") < place(" sonnot"));
    assert_reported(
        &diagnostics,
        "rtf.notes_appended",
        DiagnosticSeverity::Warning,
    );
}

// ----- RTF: damaged and hostile input --------------------------------------------------------------

#[test]
fn incomplete_files_never_pass_as_complete() {
    let whole = rtf(r"bir\par{\b iki}\par uc\par");
    let (document, diagnostics) = parse_source(&whole[..whole.len() - 1]);
    assert_eq!(lines(&document), ["bir", "iki", "uc"]);
    assert_blocks_output(&diagnostics, "rtf.truncated");

    // An extra brace ends the document early; what follows must not disappear unnoticed.
    let (_, diagnostics) = parse_source(&rtf(r"bir\par} iki\par"));
    assert_blocks_output(&diagnostics, "rtf.content_after_end");

    // Padding after the end is normal in files copied from old systems.
    let mut padded = whole;
    padded.extend_from_slice(b"\r\n\0\0\0");
    let (_, diagnostics) = parse_source(&padded);
    assert!(diagnostics.is_empty(), "{diagnostics:?}");
}

#[test]
fn rejects_input_that_is_not_rtf_or_lies_about_its_size() {
    let limits = SecurityLimits::default();
    for bytes in [
        &b""[..],
        b"{\\rt",
        b"plain text",
        b"PK\x03\x04",
        b"\xEF\xBB\xBF",
    ] {
        assert!(run(parse_rtf_bytes, bytes, &limits).is_err());
    }
    let lying = rtf(r"{\pict\pngblip\bin2000000000 abc}\par");
    assert!(run(parse_rtf_bytes, &lying, &limits).is_err());
    assert!(
        sanitize_rtf_for_rendering(&lying, &limits, &mut DiagnosticCollector::default()).is_err()
    );
}

#[test]
fn limits_stop_hostile_documents() {
    let limits = SecurityLimits::default();
    let deep = rtf(&"{".repeat(100_000));
    assert!(is_limit_error(&run(parse_rtf_bytes, &deep, &limits)));

    let nested_cells = rtf(r"\pard\intbl\itap2000000000 a\nestcell\par");
    assert!(
        !run(parse_rtf_bytes, &nested_cells, &limits)
            .is_ok_and(|(doc, _)| { !doc.full_plain_text().contains('a') })
    );

    let small = SecurityLimits {
        max_xml_nodes: 1_000,
        max_table_cells: 50,
        max_image_dimension: 8,
        max_compressed_bytes: 200_000,
        ..SecurityLimits::default()
    };
    for body in [
        r"\par".repeat(5_000),
        r"\tab ".repeat(5_000),
        format!(
            r"{}\pard",
            r"\trowd\cellx500\cellx900\intbl a\cell b\cell\row".repeat(60)
        ),
        format!(
            r"\trowd{}\intbl a\cell\row\pard",
            r"\cellx500".repeat(20_000)
        ),
        png_pict(""),
        "a".repeat(200_001),
    ] {
        let result = run(parse_rtf_bytes, &rtf(&body), &small);
        assert!(is_limit_error(&result), "not stopped: {:.40}", body);
    }
}

#[test]
fn parsing_time_grows_with_the_input_and_not_faster() {
    // Each body makes one structure very large. Quadratic handling would take minutes here.
    let started = Instant::now();
    for body in [
        "{}".repeat(300_000),
        r"{\field{\*\fldinst PAGE}}".repeat(20_000),
        r"\'fe".repeat(300_000),
        format!(r"\pard{}x\par", r"\tx1".repeat(100_000)),
        r"{\b\i x}".repeat(50_000),
        r"\trowd\cellx500\intbl a\cell\row".repeat(10_000),
        r"{\*\shppict{\pict}}".repeat(20_000),
    ] {
        let _ = run(parse_rtf_bytes, &rtf(&body), &SecurityLimits::default());
    }
    assert!(started.elapsed().as_secs() < 60, "{:?}", started.elapsed());
}

/// Small deterministic generator, so a failure can be repeated.
struct Random(u64);

impl Random {
    fn below(&mut self, limit: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 % limit as u64) as usize
    }
}

#[test]
fn damaged_files_never_panic_and_sanitized_copies_stay_readable() {
    let seed = rtf(&format!(
        r"{LIST_TABLES}{}{}{}",
        concat!(
            r"\trowd\clvmgf\clbrdrt\brdrs\brdrw10\cellx2000\clmgf\cellx4000\clmrg\cellx6000\intbl V\cell",
            r" H\cell\cell\row\trowd\clvmrg\cellx2000\cellx4000\cellx6000\intbl\cell x\cell y\cell\row",
            r"\pard\intbl\itap2 ic\nestcell{\*\nesttableprops\trowd\cellx1000\nestrow}\itap1\cell\row\pard",
            r"\ls1{\listtext 1.\tab}bir{\super\chftn{\footnote not}}\par\sect\sectd\titlepg{\headerf h\par}",
        ),
        png_pict(r"\piccropl100"),
        r"{\field{\*\fldinst HYPERLINK http://a.example}{\fldrslt b\u351?}}{\object{\result r}}\par",
    ));
    let pieces: [&[u8]; 12] = [
        b"{",
        b"}",
        b"\\",
        b"\\par",
        b"\\cell",
        b"\\row",
        b"\\trowd",
        b"\\bin9 ",
        b"\\u-9 ",
        b"{\\*",
        b"\\itap3",
        b"\\cellx-5",
    ];
    let limits = SecurityLimits::default();
    let mut random = Random(0x5DEE_CE66_D1CE_4E5B);
    for _ in 0..1_500 {
        let mut bytes = seed.clone();
        for _ in 0..=random.below(4) {
            let at = random.below(bytes.len());
            match random.below(4) {
                0 => bytes[at] = random.below(256) as u8,
                1 => {
                    let end = (at + random.below(40)).min(bytes.len());
                    bytes.drain(at..end);
                }
                2 => bytes.truncate(at.max(1)),
                _ => {
                    let piece = pieces[random.below(pieces.len())];
                    bytes.splice(at..at, piece.iter().copied());
                }
            }
        }
        let _ = run(parse_rtf_bytes, &bytes, &limits);
        let mut diagnostics = DiagnosticCollector::default();
        if let Ok(copy) = sanitize_rtf_for_rendering(&bytes, &limits, &mut diagnostics) {
            let again = sanitize_rtf_for_rendering(&copy, &limits, &mut diagnostics).unwrap();
            let same = copy.iter().zip(&again).take_while(|(a, b)| a == b).count();
            assert!(
                copy == again,
                "a clean copy must not change again: {} -> {}",
                copy[same.saturating_sub(60)..].escape_ascii(),
                again[same.saturating_sub(60)..].escape_ascii()
            );
        }
    }
}

// ----- RTF: inert copy for the local renderer ------------------------------------------------------

fn sanitize(body: &str) -> (Vec<u8>, Vec<Diagnostic>) {
    let mut diagnostics = DiagnosticCollector::default();
    let copy = sanitize_rtf_for_rendering(&rtf(body), &SecurityLimits::default(), &mut diagnostics)
        .unwrap();
    (copy, diagnostics.into_vec())
}

#[test]
fn the_inert_copy_has_no_active_content_or_outside_reference() {
    // Every entry carries the word SECRET in the part that must not reach the renderer.
    for body in [
        r"{\object\objemb{\*\objclass SECRET}{\*\objdata SECRET}{\result on}}",
        r"{\object\objautlink\objupdate{\*\objname SECRET}{\objdata 0105}{\result on}}",
        r"{\*\template file://SECRET/a.dot}on",
        r"{\template SECRET}on",
        r"{\*\template{\uc0 \u83}SECRET}on",
        r"{\field{\*\fldinst INCLUDEPICTURE \\d {\cf1 http://SECRET/a.png}}{\fldrslt on}}",
        r"{\field{\*\fldinst {IN}{CLUDE}TEXT SECRET}{\fldrslt on}}",
        r"{\field{\*\fldinst \'44\'44EAUTO SECRET}{\fldrslt on}}",
        r"{\field{\*\fldinst \u68?DE SECRET}{\fldrslt on}}",
        r"{\field{\*\fldinst LINK SECRET}{\fldrslt on}}",
        r#"{\field{\*\fldinst HYPERLINK "http://SECRET"}{\fldrslt on}}"#,
        r"{\field{\*\fldinst QUOTE {\field{\*\fldinst DDE SECRET}{\fldrslt x}}}{\fldrslt on}}",
        r"{\field{\*\fldinst PAGE {\field{\*\fldinst DDE SECRET}}}{\fldrslt on}}",
        r"{\field\fldedit{\fldinst\pard DDE SECRET}{\fldrslt on}}",
        r"{\shp{\*\shpinst{\sp{\sn pibName}{\sv \\\\SECRET\\a.png}}{\sp{\sn pibFlags}{\sv 10}}}}on",
        r"{\shp{\*\shpinst{\sp{\sn pib\'4eame}{\sv SECRET}}}}on",
        r"{\shp{\*\shpinst{\sp{\sn unknownThing}{\sv http://SECRET}}}}on",
        r"{\shp{\*\shpinst{\sp{\sn pihlShape}{\sv {\*\hl{\hlsrc SECRET}}}}}}on",
        r"{\shp{\*\shpinst{\sp{\sn \u112?ibName}{\sv SECRET}}}}on",
        r"{\shp{\*\shpinst{\sp{\sn \uc0\u-65424 ibName}{\sv SECRET}}}}on",
        r"{\shp{\*\shpinst{\sp{\sn unknownThing}{\sv f\u105?le:SECRET}}}}on",
        r"{\field{\*\fldinst {\upr{PAGE }{\*\ud{INCLUDEPICTURE SECRET}}}}{\fldrslt on}}",
        r"{\field{\*\fldinst \uc0\u-65463\u65614 CLUDETEXT SECRET PAGE}{\fldrslt on}}",
        r"{\*\filetbl{\file\fid1 SECRET}}on",
        r"{\*\datastore SECRET}{\*\mailmerge{\mmdatasource SECRET}}on",
        r"{\*\linkval SECRET}{\info{\hlinkbase SECRET}}on",
        r"{\*\unknownthing{\pict SECRET}}on",
    ] {
        let (copy, _) = sanitize(body);
        let text = String::from_utf8(copy.clone()).unwrap();
        assert!(!text.contains("SECRET"), "{body} -> {text}");
        for word in [
            "\\obj",
            "\\template",
            "DDE",
            "LINK",
            "INCLUDE",
            "\\filetbl",
            "pibName",
        ] {
            assert!(!text.contains(word), "{word} kept from {body}");
        }
        let (document, _) = parse_source(&copy);
        assert!(
            document.full_plain_text().contains("on"),
            "{body} -> {text}"
        );
    }
}

#[test]
fn the_inert_copy_shows_the_same_document() {
    let body = format!(
        "{}{}{}",
        concat!(
            r"{\*\generator Msftedit 5.41;}\qc\b \'dd\'fe\'e7i\b0\u351?\~\{x\}\par\uc2\u287??y",
            r"\trowd\clbrdrt\brdrs\cellx2000\intbl h\cell\row\pard ",
            r"{\field{\*\fldinst HYPERLINK http://a.example}{\fldrslt ba\'f0}}",
            r"{\footer\qc{\field{\*\fldinst PAGE}{\fldrslt 1}}\par}",
        ),
        png_pict(r"{\*\picprop{\sp{\sn wzDescription}{\sv see http://a.example}}}"),
        r"\par",
    );
    let (copy, diagnostics) = sanitize(&body);
    assert!(diagnostics.is_empty(), "{diagnostics:?}");
    let (original, _) = parse(&body);
    let (copied, _) = parse_source(&copy);
    assert_eq!(original.full_plain_text(), copied.full_plain_text());
    assert_eq!(original.resources, copied.resources);
    assert_eq!(tables(&original), tables(&copied));
    assert_eq!(original.footers, copied.footers);
    // The renderer chooses its spacing rules by the program that wrote the file.
    assert!(
        String::from_utf8(copy)
            .unwrap()
            .contains(r"{\*\generator Msftedit 5.41;}")
    );
}

#[test]
fn the_inert_copy_reports_what_the_reader_would_miss() {
    let (_, diagnostics) =
        sanitize(r#"{\field{\*\fldinst INCLUDEPICTURE "http://a.example/x.png"}{\fldrslt}}\par"#);
    assert_reported(
        &diagnostics,
        "security.external_resource_blocked",
        DiagnosticSeverity::Warning,
    );
    assert_blocks_output(&diagnostics, "rtf.field_without_result");

    let (_, diagnostics) = sanitize(r"{\object\objemb{\*\objdata 01}}\par");
    assert_blocks_output(&diagnostics, "rtf.object_without_preview");

    let whole = rtf(r"a\par");
    let limits = SecurityLimits::default();
    let mut diagnostics = DiagnosticCollector::default();
    let copy =
        sanitize_rtf_for_rendering(&whole[..whole.len() - 1], &limits, &mut diagnostics).unwrap();
    assert!(copy.ends_with(b"}"));
    assert_blocks_output(diagnostics.items(), "rtf.truncated");
}

// ----- Plain text ----------------------------------------------------------------------------------

const PETITION: &str = "Şikâyetçi: Ömer Işık\nÇağrı üzerine ğüşıöç İĞÜŞÖÇ\n";

#[test]
fn every_supported_encoding_gives_the_same_text() {
    let utf16 = |big_endian: bool| -> Vec<u8> {
        PETITION
            .encode_utf16()
            .flat_map(|unit| {
                if big_endian {
                    unit.to_be_bytes()
                } else {
                    unit.to_le_bytes()
                }
            })
            .collect()
    };
    let with_mark = |mark: &[u8], text: &[u8]| [mark, text].concat();
    let (windows, _, unmappable) = encoding_rs::WINDOWS_1254.encode(PETITION);
    assert!(!unmappable);
    let quoted = [&b"\x93"[..], &windows, b"\x94"].concat();

    for (bytes, encoding, is_guess) in [
        (PETITION.as_bytes().to_vec(), "UTF-8", false),
        (
            with_mark(b"\xEF\xBB\xBF", PETITION.as_bytes()),
            "UTF-8",
            false,
        ),
        (with_mark(b"\xFF\xFE", &utf16(false)), "UTF-16", false),
        (with_mark(b"\xFE\xFF", &utf16(true)), "UTF-16", false),
        (utf16(false), "UTF-16", true),
        (utf16(true), "UTF-16", true),
        (windows.to_vec(), "ISO-8859-9", true),
        (quoted, "windows-1254", true),
    ] {
        let (document, diagnostics) = txt(&bytes);
        let text = lines(&document).join("\n");
        assert_eq!(
            text.trim_matches(['“', '”', '\n']),
            PETITION.trim_end(),
            "{encoding}"
        );
        assert!(!text.contains('\u{FEFF}'));
        // The decision is always stated; only a guess asks the user to check the letters.
        let code = if is_guess {
            "txt.encoding_guessed"
        } else {
            "txt.encoding"
        };
        let expected = if is_guess {
            DiagnosticSeverity::Warning
        } else {
            DiagnosticSeverity::Info
        };
        assert_reported(&diagnostics, code, expected);
        let stated = diagnostics.iter().find(|d| d.code == code).unwrap();
        assert!(
            stated.message_en.contains(encoding),
            "{}",
            stated.message_en
        );
        assert!(
            stated.message_tr.contains(encoding),
            "{}",
            stated.message_tr
        );
    }
}

#[test]
fn blank_lines_spaces_and_tabs_are_kept_exactly() {
    let source = "bir\r\n\r\n  iki   bosluk \r\tsekme\t\n\n\nson";
    let (document, diagnostics) = txt(source.as_bytes());
    assert_eq!(
        lines(&document),
        ["bir", "", "  iki   bosluk ", "\tsekme\t", "", "", "son"]
    );
    assert_eq!(diagnostics.len(), 1, "{diagnostics:?}");

    // The last line ending closes a line; it does not start another one.
    assert_eq!(lines(&txt(b"a\nb\n").0), ["a", "b"]);
    assert_eq!(lines(&txt(b"a\nb\n\n").0), ["a", "b", ""]);
    let non_break = "Madde\u{A0}1";
    assert_eq!(lines(&txt(non_break.as_bytes()).0), [non_break]);
}

#[test]
fn a_form_feed_starts_a_new_page() {
    let (document, _) = txt(b"bir\n\x0Ciki\x0Cuc");
    let shape: Vec<_> = document
        .body
        .iter()
        .map(|block| match block {
            Block::Paragraph(p) => p.plain_text(),
            Block::PageBreak => "<page>".to_string(),
            other => panic!("unexpected block {other:?}"),
        })
        .collect();
    assert_eq!(shape, ["bir", "<page>", "iki", "<page>", "uc"]);
}

#[test]
fn space_aligned_columns_get_a_fixed_width_font() {
    let (document, diagnostics) = txt(b"Ad        Tutar\nKira      1500\nAidat     300\n");
    let run = runs(paragraphs(&document)[0])[0];
    assert_eq!(run.style.font_family.as_deref(), Some("Courier New"));
    assert_reported(
        &diagnostics,
        "txt.fixed_width_font",
        DiagnosticSeverity::Info,
    );
    let (document, _) = txt(b"Duz bir metin.\nIkinci satir.\n");
    assert_eq!(runs(paragraphs(&document)[0])[0].style.font_family, None);
}

#[test]
fn damaged_bytes_block_the_output_and_binary_files_are_rejected() {
    // 0x81 and 0x8D have no meaning in either Turkish code page (a DOS code page 857 file).
    let (document, diagnostics) = txt(b"\x9Eikayet dilek\x87esi \x81st\x8Dne\n");
    assert!(document.full_plain_text().contains('\u{FFFD}'));
    assert_blocks_output(&diagnostics, "txt.undecodable_bytes");

    let (_, diagnostics) = txt(b"\xEF\xBB\xBFdogru ama \xC5 kesik\n");
    assert_blocks_output(&diagnostics, "txt.undecodable_bytes");
    let (_, diagnostics) = txt(b"\xFF\xFEa\0b\0c\0\x00\xD8d\0e\0f\0");
    assert_blocks_output(&diagnostics, "txt.undecodable_bytes");
    let (_, diagnostics) = txt(b"\xFF\xFEa\0b\0c\0d\0e\0f");
    assert_blocks_output(&diagnostics, "txt.undecodable_bytes");

    let (document, diagnostics) = txt(b"a\x07 uzun bir satir metin, yeterince uzun\x1A");
    assert_eq!(lines(&document), ["a uzun bir satir metin, yeterince uzun"]);
    assert_reported(
        &diagnostics,
        "txt.control_characters_removed",
        DiagnosticSeverity::Warning,
    );

    let limits = SecurityLimits::default();
    for binary in [
        &b"\x7FELF\x02\x01\x01\0\0\0\0\0\x03\0>\0"[..],
        b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR",
        b"\x01\x02\x03\x04\x05\x06",
    ] {
        assert!(matches!(
            run(parse_txt_bytes, binary, &limits),
            Err(ConvertError::InvalidDocument(_))
        ));
    }
}

#[test]
fn large_text_files_stay_linear_and_bounded() {
    let started = Instant::now();
    let long_line = "şu uzun satır ".repeat(400_000);
    let (document, _) = txt(long_line.as_bytes());
    assert_eq!(lines(&document), [long_line]);
    let (document, _) = txt("satır\r\n".repeat(200_000).as_bytes());
    assert_eq!(document.body.len(), 200_000);
    assert!(started.elapsed().as_secs() < 30, "{:?}", started.elapsed());

    let small = SecurityLimits {
        max_xml_nodes: 1_000,
        max_compressed_bytes: 10_000,
        ..SecurityLimits::default()
    };
    for bytes in ["\n".repeat(5_000), "\t".repeat(5_000), "a".repeat(10_001)] {
        assert!(is_limit_error(&run(
            parse_txt_bytes,
            bytes.as_bytes(),
            &small
        )));
    }
}

// ----- Both formats, up to the finished UDF --------------------------------------------------------

#[test]
fn converted_files_pass_validation_with_their_text_intact() {
    let options = ConversionOptions::default();
    let body = format!(
        r"\'dd\'fe\'e7i \'c7a\'f0r\'fd\par\trowd\clbrdrt\brdrs\brdrw10\cellx2000\cellx5000\intbl h1\cell h2\cell\row\pard {}\par",
        png_pict("")
    );
    let result = convert_bytes_with_hint(&rtf(&body), Some("rtf"), &options).unwrap();
    assert!(result.is_acceptable(), "{:?}", result.diagnostics);
    let content = common::read_content_xml(&result.udf_bytes);
    for expected in ["İşçi Çağrı", "h1", "h2", "<table", "<image"] {
        assert!(content.contains(expected), "{expected} missing");
    }

    let (windows, _, _) = encoding_rs::WINDOWS_1254.encode(PETITION);
    let result = convert_bytes_with_hint(&windows, Some("txt"), &options).unwrap();
    assert!(result.is_acceptable(), "{:?}", result.diagnostics);
    let content = common::read_content_xml(&result.udf_bytes);
    for line in PETITION.lines() {
        assert!(content.contains(line), "{line} missing");
    }
}

#[test]
fn a_file_with_lost_content_is_not_accepted() {
    let options = ConversionOptions::default();
    for bytes in [
        rtf(r"metin{\pict\wmetafile8 0102}\par"),
        rtf(r"metin{\object\objemb{\*\objdata 01}}\par"),
        rtf(r"metin\par")[..HEADER.len() + 9].to_vec(),
    ] {
        let result = convert_bytes_with_hint(&bytes, Some("rtf"), &options);
        assert!(!result.is_ok_and(|result| result.is_acceptable()));
    }
}
