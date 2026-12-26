//! End-to-end checks against the LibreOffice installation on this machine.
//!
//! Without LibreOffice they prove nothing. They then print a "NOT RUN" notice that the test
//! harness does not swallow, and fail when `UDFORA_REQUIRE_LIBREOFFICE` is set (use it in CI).
#![cfg(unix)]

mod common;

use std::io::Write;
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use udfora_convert::external_renderer::{
    RendererContainment, convert_with_renderer, local_renderer_containment,
};
use udfora_convert::prepare::prepare_for_local_renderer;
use udfora_convert::{
    ConversionOptions, ConversionResult, ConvertError, DetectedLocalRenderer, convert_bytes,
    convert_bytes_with_hint, detect_local_libreoffice,
};
use udfora_core::{
    ConversionMode, Diagnostic, DiagnosticCollector, DiagnosticSeverity, SafeZipArchive,
    SecurityLimits, SourceFormat, ZipEntryPolicy,
};

const TURKISH: &str = "Şüpheli İĞÜÖÇŞ ığüöçş dilekçesi";

/// LibreOffice plus the right to run it; the tests in this file take turns.
struct Office {
    renderer: DetectedLocalRenderer,
    _turn: MutexGuard<'static, ()>,
}

fn office(test: &str) -> Option<Office> {
    static TURN: Mutex<()> = Mutex::new(());
    let Some(renderer) = detect_local_libreoffice() else {
        assert!(
            std::env::var_os("UDFORA_REQUIRE_LIBREOFFICE").is_none(),
            "UDFORA_REQUIRE_LIBREOFFICE is set, but LibreOffice was not found"
        );
        let _ = writeln!(
            std::io::stderr(),
            "NOT RUN: {test} needs LibreOffice, which is not installed here"
        );
        return None;
    };
    Some(Office {
        renderer,
        _turn: TURN.lock().unwrap_or_else(PoisonError::into_inner),
    })
}

impl Office {
    /// The containment used on this machine, and the fallback for machines without a sandbox.
    fn containments(&self) -> Vec<RendererContainment> {
        let mut all = vec![local_renderer_containment().unwrap()];
        if all[0] != RendererContainment::BlockedProxy {
            all.push(RendererContainment::BlockedProxy);
        }
        all
    }

    /// Hands bytes to LibreOffice as they are, without the sanitizer.
    fn convert(
        &self,
        containment: RendererContainment,
        bytes: &[u8],
        source: SourceFormat,
        target: &str,
    ) -> Result<Vec<u8>, ConvertError> {
        convert_with_renderer(
            &self.renderer,
            containment,
            bytes,
            source,
            target,
            &SecurityLimits::default(),
            None,
        )
    }

    fn export(&self, bytes: &[u8], source: SourceFormat, target: &str) -> Vec<u8> {
        let containment = local_renderer_containment().unwrap();
        self.convert(containment, bytes, source, target).unwrap()
    }

    /// Text of the pages that LibreOffice draws for the sanitized document.
    fn rendered_text(&self, bytes: &[u8], format: SourceFormat) -> (String, Vec<Diagnostic>) {
        let mut diagnostics = DiagnosticCollector::default();
        let limits = SecurityLimits::default();
        let clean = prepare_for_local_renderer(bytes, format, &limits, &mut diagnostics).unwrap();
        let pdf = self.export(&clean, format, "pdf");
        let result = convert_bytes(&pdf, &options(ConversionMode::Editable)).unwrap();
        (text_of(&result), diagnostics.into_vec())
    }
}

fn options(mode: ConversionMode) -> ConversionOptions {
    ConversionOptions {
        mode,
        visual_dpi: 72,
        ..Default::default()
    }
}

/// The document text in the UDF, on one line.
fn text_of(result: &ConversionResult) -> String {
    let xml = common::read_content_xml(&result.udf_bytes);
    let start = xml.find("<![CDATA[").unwrap() + 9;
    let end = xml[start..].find("]]>").unwrap() + start;
    xml[start..end]
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

fn has(diagnostics: &[Diagnostic], code: &str, severity: DiagnosticSeverity) -> bool {
    diagnostics
        .iter()
        .any(|d| d.code == code && d.severity == severity)
}

fn run(text: &str) -> String {
    format!("<w:r><w:t xml:space=\"preserve\">{text}</w:t></w:r>")
}

fn field(instruction: &str, result: &str) -> String {
    field_with(instruction, &run(result))
}

fn field_with(instruction: &str, result_runs: &str) -> String {
    format!(
        "<w:r><w:fldChar w:fldCharType=\"begin\"/></w:r>\
         <w:r><w:instrText xml:space=\"preserve\"> {instruction} </w:instrText></w:r>\
         <w:r><w:fldChar w:fldCharType=\"separate\"/></w:r>\
         {result_runs}<w:r><w:fldChar w:fldCharType=\"end\"/></w:r>"
    )
}

fn sample_docx() -> Vec<u8> {
    let cell = |text: &str| {
        format!(
            "<w:tc><w:tcPr><w:tcW w:w=\"3000\" w:type=\"dxa\"/></w:tcPr><w:p><w:r><w:t>{text}</w:t></w:r></w:p></w:tc>"
        )
    };
    common::build_docx(
        &format!(
            "<w:p><w:r><w:t>{TURKISH}</w:t></w:r></w:p>\
             <w:tbl><w:tblPr><w:tblW w:w=\"6000\" w:type=\"dxa\"/></w:tblPr>\
             <w:tblGrid><w:gridCol w:w=\"3000\"/><w:gridCol w:w=\"3000\"/></w:tblGrid>\
             <w:tr>{}{}</w:tr><w:tr>{}{}</w:tr></w:tbl>\
             <w:p><w:r><w:t>Gereğini arz ederim.</w:t></w:r></w:p>",
            cell("Davacı"),
            cell("Ömer Çağlar"),
            cell("Davalı"),
            cell("Işıl Güneş")
        ),
        &[],
    )
}

const SAMPLE_TEXT: [&str; 6] = [
    TURKISH,
    "Davacı",
    "Ömer Çağlar",
    "Davalı",
    "Işıl Güneş",
    "Gereğini arz ederim.",
];

fn sample_xlsx(sheets: &[(&str, &str, &str)]) -> Vec<u8> {
    const MAIN: &str = "http://schemas.openxmlformats.org/spreadsheetml/2006/main";
    const REL: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
    const PACKAGE: &str = "http://schemas.openxmlformats.org/package/2006";
    let mut types = format!(
        "<Types xmlns=\"{PACKAGE}/content-types\"><Default Extension=\"rels\" ContentType=\"application/vnd.openxmlformats-package.relationships+xml\"/>\
         <Default Extension=\"xml\" ContentType=\"application/xml\"/>\
         <Override PartName=\"/xl/workbook.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.spreadsheetml.sheet.main+xml\"/>"
    );
    let (mut list, mut rels) = (String::new(), String::new());
    let mut parts = Vec::new();
    for (i, (name, attributes, content)) in sheets.iter().enumerate() {
        let part = format!("xl/worksheets/sheet{i}.xml");
        types.push_str(&format!(
            "<Override PartName=\"/{part}\" ContentType=\"application/vnd.openxmlformats-officedocument.spreadsheetml.worksheet+xml\"/>"
        ));
        list.push_str(&format!(
            "<sheet name=\"{name}\" sheetId=\"{}\" r:id=\"r{i}\" {attributes}/>",
            i + 1
        ));
        rels.push_str(&format!(
            "<Relationship Id=\"r{i}\" Type=\"{REL}/worksheet\" Target=\"worksheets/sheet{i}.xml\"/>"
        ));
        parts.push((
            part,
            format!("<worksheet xmlns=\"{MAIN}\">{content}</worksheet>"),
        ));
    }
    types.push_str("</Types>");
    let workbook =
        format!("<workbook xmlns=\"{MAIN}\" xmlns:r=\"{REL}\"><sheets>{list}</sheets></workbook>");
    let rels = format!("<Relationships xmlns=\"{PACKAGE}/relationships\">{rels}</Relationships>");
    let root = format!(
        "<Relationships xmlns=\"{PACKAGE}/relationships\"><Relationship Id=\"r\" Type=\"{REL}/officeDocument\" Target=\"xl/workbook.xml\"/></Relationships>"
    );
    let mut entries: Vec<(&str, &[u8])> = vec![
        ("[Content_Types].xml", types.as_bytes()),
        ("_rels/.rels", root.as_bytes()),
        ("xl/workbook.xml", workbook.as_bytes()),
        ("xl/_rels/workbook.xml.rels", rels.as_bytes()),
    ];
    entries.extend(parts.iter().map(|(n, x)| (n.as_str(), x.as_bytes())));
    common::build_zip(&entries)
}

/// A formula with a saved value that a recalculation would change.
fn sheet_with_stale_formulas() -> String {
    format!(
        "<cols><col min=\"1\" max=\"1\" width=\"40\" customWidth=\"1\"/></cols>\
         <sheetData><row r=\"1\"><c r=\"A1\" t=\"inlineStr\"><is><t>{TURKISH}</t></is></c>\
         <c r=\"B1\"><f>20+3</f><v>4711</v></c>\
         <c r=\"C1\" t=\"str\"><f>\"yeni\"</f><v>eski</v></c>\
         <c r=\"D1\"><f>40+2</f></c></row></sheetData>"
    )
}

// --- DOC and XLS -----------------------------------------------------------------------------

#[test]
fn doc_files_convert_in_both_modes_with_their_text() {
    let Some(office) = office("doc_files_convert_in_both_modes_with_their_text") else {
        return;
    };
    let doc = office.export(&sample_docx(), SourceFormat::Docx, "doc");
    assert!(doc.starts_with(&[0xD0, 0xCF, 0x11, 0xE0]));

    // The extension is wrong on purpose: the content decides.
    let editable =
        convert_bytes_with_hint(&doc, Some("xls"), &options(ConversionMode::Editable)).unwrap();
    assert_eq!(editable.source_format, SourceFormat::Doc);
    assert!(editable.is_acceptable(), "{:?}", editable.diagnostics);
    assert_eq!(text_of(&editable), SAMPLE_TEXT.join(" "));
    assert_eq!(editable.source_stats.tables, 1);

    let visual = convert_bytes(&doc, &options(ConversionMode::VisualPreservation)).unwrap();
    assert!(visual.is_acceptable(), "{:?}", visual.diagnostics);
    assert_eq!(visual.source_stats.images, 1);
    let (text, _) = office.rendered_text(&doc, SourceFormat::Doc);
    for expected in SAMPLE_TEXT {
        assert!(text.contains(expected), "{expected} missing in {text}");
    }
}

#[test]
fn xls_files_render_and_upgrade_with_their_saved_values() {
    let Some(office) = office("xls_files_render_and_upgrade_with_their_saved_values") else {
        return;
    };
    let sheet = sheet_with_stale_formulas();
    let xlsx = sample_xlsx(&[("Hesap", "", &sheet), ("Gizli", "state=\"hidden\"", &sheet)]);
    let xls = with_old_text_result(&office.export(&xlsx, SourceFormat::Xlsx, "xls"));
    let visual = convert_bytes(&xls, &options(ConversionMode::VisualPreservation)).unwrap();
    assert_eq!(visual.source_format, SourceFormat::Xls);
    assert!(visual.is_acceptable(), "{:?}", visual.diagnostics);
    assert!(has(
        &visual.diagnostics,
        "xls.hidden_sheets",
        DiagnosticSeverity::Warning
    ));

    let (text, _) = office.rendered_text(&xls, SourceFormat::Xls);
    for expected in [TURKISH, "4711", "eski", "42"] {
        assert!(text.contains(expected), "{expected} missing in {text}");
    }

    // The intermediate workbook of the editable mode holds the values without any formula.
    let mut diagnostics = DiagnosticCollector::default();
    let limits = SecurityLimits::default();
    let clean =
        prepare_for_local_renderer(&xls, SourceFormat::Xls, &limits, &mut diagnostics).unwrap();
    let upgraded = office.export(&clean, SourceFormat::Xls, "xlsx");
    let archive =
        SafeZipArchive::from_bytes(&upgraded, &limits, ZipEntryPolicy::AllowSubdirectories)
            .unwrap();
    let cells = String::from_utf8_lossy(archive.get_bytes("xl/worksheets/sheet1.xml").unwrap());
    let strings = String::from_utf8_lossy(archive.get_bytes("xl/sharedStrings.xml").unwrap());
    assert!(cells.contains("<v>4711</v>") && !cells.contains("<f"));
    assert!(strings.contains(TURKISH) && strings.contains("eski"));
}

/// LibreOffice evaluates text formulas before it saves an XLS file. This restores the outdated
/// result of the sample in the STRING record that follows the formula.
fn with_old_text_result(xls: &[u8]) -> Vec<u8> {
    use std::io::{Cursor, Read, Seek, SeekFrom};
    let mut file = cfb::CompoundFile::open(Cursor::new(xls.to_vec())).unwrap();
    let mut stream = file.open_stream("/Workbook").unwrap();
    let mut data = Vec::new();
    stream.read_to_end(&mut data).unwrap();
    let mut patched = 0;
    while let Some(at) = find(&data, b"\x07\x02\x07\x00\x04\x00\x00yeni") {
        data[at + 7..at + 11].copy_from_slice(b"eski");
        patched += 1;
    }
    assert_eq!(patched, 2, "one result on each sheet");
    stream.seek(SeekFrom::Start(0)).unwrap();
    stream.write_all(&data).unwrap();
    stream.flush().unwrap();
    drop(stream);
    file.into_inner().into_inner()
}

// --- saved values ----------------------------------------------------------------------------

#[test]
fn rendered_pages_show_saved_values_instead_of_recalculated_ones() {
    let Some(office) = office("rendered_pages_show_saved_values_instead_of_recalculated_ones")
    else {
        return;
    };
    let docx = common::build_docx(
        &format!(
            "<w:p>{} {} {}</w:p><w:p><w:r><w:t xml:space=\"preserve\">Sayfa </w:t></w:r>{}</w:p>",
            field("DATE \\@ \"dd.MM.yyyy\"", "01.02.2003"),
            field("FILENAME", "dilekçe.docx"),
            field("REF yok", "Madde 5"),
            field("PAGE", "99")
        ),
        &[],
    );
    let (text, diagnostics) = office.rendered_text(&docx, SourceFormat::Docx);
    assert_eq!(text, "01.02.2003dilekçe.docxMadde 5 Sayfa 1");
    assert!(has(
        &diagnostics,
        "docx.saved_values_used",
        DiagnosticSeverity::Info
    ));

    let sheet = sheet_with_stale_formulas();
    let (text, _) =
        office.rendered_text(&sample_xlsx(&[("Hesap", "", &sheet)]), SourceFormat::Xlsx);
    for expected in ["4711", "eski", "42"] {
        assert!(text.contains(expected), "{expected} missing in {text}");
    }

    let odt = odt_of(
        "<text:p>Tarih <text:date text:date-value=\"2003-02-01\">01.02.2003</text:date> \
         <text:file-name text:display=\"name-and-extension\">dilekçe.odt</text:file-name></text:p>",
        &[],
    );
    let (text, _) = office.rendered_text(&odt, SourceFormat::Odt);
    assert_eq!(text, "Tarih 01.02.2003 dilekçe.odt");
}

#[test]
fn doc_fields_keep_their_saved_text_and_lose_their_links() {
    let Some(office) = office("doc_fields_keep_their_saved_text_and_lose_their_links") else {
        return;
    };
    let beacon = Beacon::start();
    let picture = format!("HYPERLINK \"{}/{}\"", beacon.address, "k".repeat(40));
    let reference = format!("HYPERLINK \"{}/{}\"", beacon.address, "m".repeat(40));
    let link = "HYPERLINK \"https://example.invalid/karar\"";
    let docx = common::build_docx(
        &format!(
            "<w:p><w:r><w:t xml:space=\"preserve\">Tarih </w:t></w:r>{}</w:p><w:p>{}{}{}<w:r><w:t xml:space=\"preserve\"> son</w:t></w:r></w:p>",
            field("DATE \\@ \"dd.MM.yyyy\"", "01.02.2003"),
            field_with(
                &picture,
                &format!("{}{}", run("resim "), field("PAGE", "9"))
            ),
            field(&reference, " Madde 5"),
            field(link, " karar"),
        ),
        &[],
    );
    let doc = office.export(&docx, SourceFormat::Docx, "doc");
    let doc = with_doc_fields(
        &doc,
        &[
            (
                &picture,
                &format!("INCLUDEPICTURE \"{}/x.png\" \\d", beacon.address),
                67,
            ),
            (&reference, "REF yok", 3),
        ],
    );

    let mut diagnostics = DiagnosticCollector::default();
    let clean = prepare_for_local_renderer(
        &doc,
        SourceFormat::Doc,
        &SecurityLimits::default(),
        &mut diagnostics,
    )
    .unwrap();
    let diagnostics = diagnostics.into_vec();
    assert!(has(
        &diagnostics,
        "security.external_resource_blocked",
        DiagnosticSeverity::Warning
    ));
    assert!(has(
        &diagnostics,
        "doc.saved_values_used",
        DiagnosticSeverity::Info
    ));
    for containment in office.containments() {
        let pdf = office
            .convert(containment, &clean, SourceFormat::Doc, "pdf")
            .unwrap();
        let result = convert_bytes(&pdf, &options(ConversionMode::Editable)).unwrap();
        assert_eq!(
            text_of(&result),
            "Tarih 01.02.2003 resim 1 Madde 5 karar son"
        );
    }
    assert_eq!(beacon.hits(), 0);
}

/// Turns links of a generated DOC into other fields and gives the date field an old saved
/// result, none of which LibreOffice itself can write. Each entry holds the link to replace,
/// the new field text, and its type code.
fn with_doc_fields(doc: &[u8], fields: &[(&str, &str, u8)]) -> Vec<u8> {
    use std::io::{Cursor, Read, Seek, SeekFrom};
    let wide = |text: &str| -> Vec<u8> { text.encode_utf16().flat_map(u16::to_le_bytes).collect() };
    let mut file = cfb::CompoundFile::open(Cursor::new(doc.to_vec())).unwrap();
    let table = if file.is_stream("/1Table") {
        "/1Table"
    } else {
        "/0Table"
    };
    let mut edit = |path: &str, change: &dyn Fn(&mut Vec<u8>)| {
        let mut stream = file.open_stream(path).unwrap();
        let mut data = Vec::new();
        stream.read_to_end(&mut data).unwrap();
        change(&mut data);
        stream.seek(SeekFrom::Start(0)).unwrap();
        stream.write_all(&data).unwrap();
        stream.flush().unwrap();
    };
    edit("/WordDocument", &|data| {
        for (link, code, _) in fields {
            let at = find(data, &wide(link)).expect("link");
            let code = wide(&format!("{code:<width$}", width = link.len()));
            data[at..at + code.len()].copy_from_slice(&code);
        }
        // "dd.MM.yyyy" between a field separator and a field end.
        let at = data
            .windows(24)
            .position(|w| {
                let units: Vec<u8> = w.iter().step_by(2).copied().collect();
                units[0] == 0x14 && units[3] == b'.' && units[6] == b'.' && units[11] == 0x15
            })
            .expect("date field");
        data[at + 2..at + 22].copy_from_slice(&wide("01.02.2003"));
    });
    edit(table, &|data| {
        for (_, _, code) in fields {
            let at = find(data, &[0x13, 88]).expect("type code of a link");
            data[at + 1] = *code;
        }
    });
    file.flush().unwrap();
    file.into_inner().into_inner()
}

fn find(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    haystack.windows(needle.len()).position(|w| w == needle)
}

// --- containment -----------------------------------------------------------------------------

/// A local web server that only counts connections.
struct Beacon {
    address: String,
    connections: Arc<AtomicUsize>,
}

impl Beacon {
    fn start() -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = format!("http://{}", listener.local_addr().unwrap());
        let connections = Arc::new(AtomicUsize::new(0));
        let counter = Arc::clone(&connections);
        std::thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                counter.fetch_add(1, Ordering::SeqCst);
                drop(stream);
            }
        });
        Self {
            address,
            connections,
        }
    }

    fn hits(&self) -> usize {
        self.connections.load(Ordering::SeqCst)
    }
}

fn odt_of(body: &str, extra: &[(&str, &[u8])]) -> Vec<u8> {
    const NS: &str = "urn:oasis:names:tc:opendocument:xmlns";
    const MIME: &str = "application/vnd.oasis.opendocument.text";
    let content = format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?><office:document-content office:version=\"1.2\" \
         xmlns:office=\"{NS}:office:1.0\" xmlns:text=\"{NS}:text:1.0\" xmlns:draw=\"{NS}:drawing:1.0\" \
         xmlns:svg=\"{NS}:svg-compatible:1.0\" xmlns:script=\"{NS}:script:1.0\" \
         xmlns:xlink=\"http://www.w3.org/1999/xlink\" xmlns:dom=\"http://www.w3.org/2001/xml-events\" \
         xmlns:ooo=\"http://openoffice.org/2004/office\">\
         <office:scripts><office:event-listeners><script:event-listener script:language=\"ooo:script\" \
         script:event-name=\"dom:load\" xlink:type=\"simple\" \
         xlink:href=\"vnd.sun.star.script:Standard.Module1.Main?language=Basic&amp;location=document\"/>\
         </office:event-listeners></office:scripts>\
         <office:body><office:text>{body}</office:text></office:body></office:document-content>"
    );
    let mut manifest = format!(
        "<manifest:manifest xmlns:manifest=\"{NS}:manifest:1.0\" manifest:version=\"1.2\">\
         <manifest:file-entry manifest:full-path=\"/\" manifest:media-type=\"{MIME}\"/>\
         <manifest:file-entry manifest:full-path=\"content.xml\" manifest:media-type=\"text/xml\"/>"
    );
    for (name, _) in extra {
        manifest.push_str(&format!(
            "<manifest:file-entry manifest:full-path=\"{name}\" manifest:media-type=\"text/xml\"/>"
        ));
    }
    manifest.push_str("</manifest:manifest>");
    let mut entries: Vec<(&str, &[u8])> = vec![
        ("mimetype", MIME.as_bytes()),
        ("content.xml", content.as_bytes()),
        ("META-INF/manifest.xml", manifest.as_bytes()),
    ];
    entries.extend_from_slice(extra);
    common::build_zip(&entries)
}

/// An ODT that writes `marker` from a macro when it is opened and shows a picture from `address`.
fn hostile_odt(marker: &Path, address: &str) -> Vec<u8> {
    let module = format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\
         <script:module xmlns:script=\"http://openoffice.org/2000/script\" script:name=\"Module1\" script:language=\"StarBasic\">\
         Sub Main\nn = FreeFile\nOpen \"{}\" For Output As #n\nPrint #n, \"x\"\nClose #n\nEnd Sub</script:module>",
        marker.display()
    );
    let library = "<library:library xmlns:library=\"http://openoffice.org/2000/library\" library:name=\"Standard\" \
        library:readonly=\"false\" library:passwordprotected=\"false\"><library:element library:name=\"Module1\"/></library:library>";
    let libraries = "<library:libraries xmlns:library=\"http://openoffice.org/2000/library\">\
        <library:library library:name=\"Standard\" library:link=\"false\"/></library:libraries>";
    odt_of(
        &format!(
            "<text:p>{TURKISH}</text:p><text:p><draw:frame text:anchor-type=\"as-char\" svg:width=\"2cm\" svg:height=\"2cm\">\
             <draw:image xlink:href=\"{address}/x.png\" xlink:type=\"simple\"/></draw:frame></text:p>"
        ),
        &[
            ("Basic/script-lc.xml", libraries.as_bytes()),
            ("Basic/Standard/script-lb.xml", library.as_bytes()),
            ("Basic/Standard/Module1.xml", module.as_bytes()),
        ],
    )
}

#[test]
fn macros_never_run_and_links_are_never_fetched() {
    let Some(office) = office("macros_never_run_and_links_are_never_fetched") else {
        return;
    };
    let dir = tempfile::tempdir().unwrap();
    let marker = dir.path().join("macro-ran");
    let beacon = Beacon::start();
    let odt = hostile_odt(&marker, &beacon.address);

    // Handed over without the sanitizer, so that only the containment protects.
    for containment in office.containments() {
        let pdf = office
            .convert(containment, &odt, SourceFormat::Odt, "pdf")
            .unwrap();
        assert!(pdf.starts_with(b"%PDF-"));
        assert!(!marker.exists(), "{containment:?}");
        assert_eq!(beacon.hits(), 0, "{containment:?}");
    }

    // The regular path removes both and says so.
    let result = convert_bytes(&odt, &options(ConversionMode::VisualPreservation)).unwrap();
    assert!(!result.is_acceptable());
    assert!(has(
        &result.diagnostics,
        "security.macros_ignored",
        DiagnosticSeverity::Warning
    ));
    assert!(has(
        &result.diagnostics,
        "odt.linked_content_missing",
        DiagnosticSeverity::Error
    ));
    assert_eq!(beacon.hits(), 0);
}

// --- processes and files ---------------------------------------------------------------------

/// Runs an ignored test of this file in a process of its own, with a private home and temporary
/// directory, so that everything it leaves behind can be found.
fn run_case(case: &str, home: &Path, tmp: &Path) {
    let output = Command::new(std::env::current_exe().unwrap())
        .args(["--exact", case, "--ignored", "--nocapture"])
        .env("HOME", home)
        .env("TMPDIR", tmp)
        .output()
        .unwrap();
    assert!(
        output.status.success() && String::from_utf8_lossy(&output.stdout).contains("1 passed"),
        "{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
}

fn entries_below(dir: &Path) -> Vec<(PathBuf, Vec<u8>)> {
    let mut found = Vec::new();
    let mut pending = vec![dir.to_path_buf()];
    while let Some(dir) = pending.pop() {
        for entry in std::fs::read_dir(&dir).unwrap().flatten() {
            let path = entry.path();
            if entry.file_type().unwrap().is_dir() {
                pending.push(path.clone());
                found.push((path, Vec::new()));
            } else {
                found.push((path.clone(), std::fs::read(&path).unwrap()));
            }
        }
    }
    found.sort();
    found
}

/// Command lines of running processes that mention `path`.
#[cfg(target_os = "linux")]
fn processes_mentioning(path: &Path) -> Vec<String> {
    let needle = path.to_str().unwrap();
    std::fs::read_dir("/proc")
        .unwrap()
        .flatten()
        .filter_map(|e| std::fs::read(e.path().join("cmdline")).ok())
        .map(|raw| String::from_utf8_lossy(&raw).replace('\0', " "))
        .filter(|line| line.contains(needle))
        .collect()
}

#[cfg(target_os = "linux")]
#[test]
fn interrupted_conversions_leave_no_process_and_no_file() {
    if office("interrupted_conversions_leave_no_process_and_no_file").is_none() {
        return;
    }
    let (home, tmp) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    run_case("case_interrupts_conversions", home.path(), tmp.path());
    assert_eq!(processes_mentioning(tmp.path()), Vec::<String>::new());
    assert_eq!(entries_below(tmp.path()), []);
}

#[cfg(target_os = "linux")]
#[test]
#[ignore = "started by interrupted_conversions_leave_no_process_and_no_file"]
fn case_interrupts_conversions() {
    use std::sync::atomic::AtomicBool;
    use std::time::Duration;
    let office = office("case_interrupts_conversions").unwrap();
    let tmp = std::env::temp_dir();
    let running = || {
        processes_mentioning(&tmp)
            .iter()
            .any(|line| line.contains("soffice.bin"))
    };
    let paragraph = format!("<w:p><w:r><w:t>{}</w:t></w:r></w:p>", TURKISH.repeat(20));
    let docx = common::build_docx(&paragraph.repeat(20_000), &[]);
    for containment in office.containments() {
        for by_timeout in [false, true] {
            let cancel = Arc::new(AtomicBool::new(false));
            let limits = SecurityLimits {
                max_external_render_secs: if by_timeout { 3 } else { 90 },
                ..Default::default()
            };
            let result = std::thread::scope(|scope| {
                let conversion = scope.spawn(|| {
                    convert_with_renderer(
                        &office.renderer,
                        containment,
                        &docx,
                        SourceFormat::Docx,
                        "pdf",
                        &limits,
                        Some(&cancel),
                    )
                });
                // Interrupt only after the process that does the work is really there.
                while !running() && !conversion.is_finished() {
                    std::thread::sleep(Duration::from_millis(10));
                }
                cancel.store(!by_timeout, Ordering::Relaxed);
                conversion.join().unwrap()
            });
            match result {
                Err(ConvertError::Cancelled) if !by_timeout => {}
                Err(ConvertError::LocalRendererUnavailable(m))
                    if by_timeout && m.contains("timed out") => {}
                other => panic!(
                    "{containment:?}, timeout {by_timeout}: {:?}",
                    other.map(|o| o.len())
                ),
            }
            // Checked right away: the call may only return when everything is gone.
            assert!(!running(), "{containment:?}, timeout {by_timeout}");
            assert_eq!(
                entries_below(&tmp),
                [],
                "{containment:?}, timeout {by_timeout}"
            );
        }
    }
}

#[test]
fn the_users_own_libreoffice_profile_stays_untouched() {
    if office("the_users_own_libreoffice_profile_stays_untouched").is_none() {
        return;
    }
    let (home, tmp) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let profile = if cfg!(target_os = "macos") {
        "Library/Application Support/LibreOffice/4/user"
    } else {
        ".config/libreoffice/4/user"
    };
    let profile = home.path().join(profile);
    std::fs::create_dir_all(&profile).unwrap();
    std::fs::write(
        profile.join("registrymodifications.xcu"),
        "kullanıcı ayarları",
    )
    .unwrap();
    let before = entries_below(home.path());
    run_case("case_converts_a_document", home.path(), tmp.path());
    assert_eq!(entries_below(home.path()), before);
    assert_eq!(entries_below(tmp.path()), []);
}

#[test]
#[ignore = "started by the_users_own_libreoffice_profile_stays_untouched"]
fn case_converts_a_document() {
    let office = office("case_converts_a_document").unwrap();
    for containment in office.containments() {
        let pdf = office
            .convert(containment, &sample_docx(), SourceFormat::Docx, "pdf")
            .unwrap();
        assert!(pdf.starts_with(b"%PDF-"), "{containment:?}");
    }
}

#[test]
fn a_file_libreoffice_cannot_open_is_an_error() {
    let Some(office) = office("a_file_libreoffice_cannot_open_is_an_error") else {
        return;
    };
    let containment = local_renderer_containment().unwrap();
    let result = office.convert(containment, b"PK\x03\x04 broken", SourceFormat::Docx, "pdf");
    assert!(matches!(
        result,
        Err(ConvertError::LocalRendererUnavailable(_))
    ));
}

#[test]
fn audit_hardened_profile_preserves_literal_equation_text() {
    let Some(office) = office("audit_hardened_profile_preserves_literal_equation_text") else {
        return;
    };
    let body = r#"<w:p xmlns:m="http://schemas.openxmlformats.org/officeDocument/2006/math">
        <w:r><w:t>F0 </w:t></w:r>
        <m:oMath><m:r><m:t>T = P </m:t></m:r><m:r><m:t>+ 7 &lt; 21 &amp; X</m:t></m:r></m:oMath>
        <w:r><w:t> F1</w:t></w:r>
    </w:p>"#;
    let (text, diagnostics) =
        office.rendered_text(&common::build_docx(body, &[]), SourceFormat::Docx);
    assert!(text.contains("T = P + 7 < 21 & X"), "{text}");
    assert!(has(
        &diagnostics,
        "docx.math_rendered_as_text",
        DiagnosticSeverity::Warning
    ));
}

include!("../../../tests/regression/print.rs");
