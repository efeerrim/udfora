//! Validation and sanitization applied before any bytes reach the local LibreOffice renderer.
//!
//! LibreOffice follows links, runs scripts, and recalculates fields while it loads a document.
//! None of that may happen for an untrusted file, and recalculated values would silently differ
//! from what the author saved. The renderer therefore never sees the original package:
//!
//! - **DOCX, XLSX, ODT, ODS** are rebuilt from the parts that can be reached through allowed
//!   references. Everything else (macros, OLE objects, ActiveX, external links) is left behind.
//! - **DOC, XLS** keep their binary layout; dangerous fields, formulas, and link targets are
//!   overwritten in place with inert data of the same length.
//! - **RTF, HTML** are rewritten by the sanitizers next to their parsers.
//!
//! Every removal is reported. Removals that make visible content disappear are fidelity errors
//! and block the output.

use std::borrow::Cow;
use std::collections::{BTreeMap, HashMap, HashSet, VecDeque};
use std::io::{Cursor, Read, Seek, SeekFrom, Write};
use std::ops::Range;

use base64::Engine as _;
use roxmltree::{Document as XmlDoc, Node, ParsingOptions};
use udfora_core::{
    CoreError, Diagnostic, DiagnosticCategory, DiagnosticCollector, DiagnosticSeverity,
    SafeZipArchive, SecurityLimits, SourceFormat, ZipEntryPolicy, sanitize_text_for_log,
};

use crate::error::{ConvertError, Result};
use crate::parsers::html::sanitize_html_for_rendering;
use crate::parsers::rtf::sanitize_rtf_for_rendering;

const MAX_FIELD_NESTING: usize = 64;

/// Returns a copy of the document that LibreOffice can open without touching anything outside
/// of it, or an error when the file is encrypted, damaged, or violates a safety limit.
pub fn prepare_for_local_renderer(
    bytes: &[u8],
    format: SourceFormat,
    limits: &SecurityLimits,
    diagnostics: &mut DiagnosticCollector,
) -> Result<Vec<u8>> {
    Ok(prepare_for_print(bytes, format, limits, diagnostics)?.bytes)
}

pub(crate) struct PreparedPrint {
    pub bytes: Vec<u8>,
    pub check_word_images: bool,
}

/// This bit must survive truncation of the diagnostic list.
pub(crate) fn prepare_for_print(
    bytes: &[u8],
    format: SourceFormat,
    limits: &SecurityLimits,
    diagnostics: &mut DiagnosticCollector,
) -> Result<PreparedPrint> {
    let mut report = Report::default();
    let prepared = match format {
        SourceFormat::Docx | SourceFormat::Xlsx => {
            OoxmlCleaner::new(bytes, format, limits, &mut report)?.rebuild()
        }
        SourceFormat::Odt | SourceFormat::Ods => {
            OdfCleaner::new(bytes, format, limits, &mut report)?.rebuild()
        }
        SourceFormat::Doc => clean_doc(bytes, &mut report),
        SourceFormat::Xls => clean_xls(bytes, &mut report),
        SourceFormat::Rtf => sanitize_rtf_for_rendering(bytes, limits, diagnostics),
        SourceFormat::Html => sanitize_html_for_rendering(bytes, limits, diagnostics),
        other => {
            return Err(ConvertError::UnsupportedModeForFormat {
                format: other.display_name().to_string(),
                mode: "visual".to_string(),
                reason: "this format is not rendered with LibreOffice".to_string(),
            });
        }
    }?;
    let check_word_images = report.embedded_inline
        || report
            .findings
            .contains_key(&Finding::InlineOutsidePrintArea);
    report.emit(format, diagnostics);
    Ok(PreparedPrint {
        bytes: prepared,
        check_word_images,
    })
}

// ---------------------------------------------------------------------------------------------
// Findings
// ---------------------------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Finding {
    Macros,
    ActiveContent,
    EmbeddedObject,
    ExternalReference,
    LinkedContentMissing,
    EmbeddedObjectMissing,
    EmbeddedDocumentMissing,
    ImageUnsupported,
    ImageMissing,
    PartMissing,
    FieldResultMissing,
    FormulaValueMissing,
    HiddenSheets,
    PrintArea,
    Comments,
    FileNameField,
    SavedValues,
    LiteralMath,
    InlineOutsidePrintArea,
}

/// Collects findings per kind, so that a document with a thousand links yields one diagnostic
/// instead of pushing other findings out of the bounded diagnostic list.
#[derive(Default)]
struct Report {
    findings: BTreeMap<Finding, (usize, String)>,
    embedded_inline: bool,
}

impl Report {
    fn add(&mut self, finding: Finding, location: &str) {
        self.findings
            .entry(finding)
            .or_insert_with(|| (0, sanitize_text_for_log(location, 96)))
            .0 += 1;
    }

    fn emit(self, format: SourceFormat, diagnostics: &mut DiagnosticCollector) {
        use DiagnosticCategory::{Fidelity, Security};
        use DiagnosticSeverity::{Error, Info, Warning};
        for (finding, (count, location)) in self.findings {
            let (code, severity, category, en, tr) = match finding {
                Finding::Macros => (
                    "security.macros_ignored",
                    Warning,
                    Security,
                    "Macros in the document were ignored. They were never run.".to_string(),
                    "Belgedeki makrolar yok sayıldı; hiçbiri çalıştırılmadı.".to_string(),
                ),
                Finding::ActiveContent => (
                    "security.active_content_removed",
                    Warning,
                    Security,
                    format!("Active content (controls, scripts, media) was removed before the document was opened: {count}."),
                    format!("Belge açılmadan önce etkin içerik (denetim, betik, medya) çıkarıldı: {count}."),
                ),
                Finding::EmbeddedObject => (
                    "security.embedded_object_removed",
                    Warning,
                    Security,
                    format!("Embedded files were removed before the document was opened: {count}. The preview images saved in the document are used instead."),
                    format!("Belge açılmadan önce gömülü dosyalar çıkarıldı: {count}. Yerlerine belgede kayıtlı önizleme görselleri kullanıldı."),
                ),
                Finding::ExternalReference => (
                    "security.external_resource_blocked",
                    Warning,
                    Security,
                    format!("References to files or addresses outside the document were removed and never opened: {count}. The content saved in the document is used."),
                    format!("Belge dışındaki dosya ve adreslere yapılan başvurular çıkarıldı, hiçbiri açılmadı: {count}. Belgede kayıtlı içerik kullanıldı."),
                ),
                Finding::LinkedContentMissing => (
                    "linked_content_missing",
                    Error,
                    Fidelity,
                    format!("The document only links to content that is stored elsewhere: {count}. It was not fetched and is missing from the result. Embed it in the document and convert again."),
                    format!("Belgede yalnızca bağlantısı bulunan, kendisi başka yerde duran içerik var: {count}. Bu içerik alınmadı ve sonuçta eksik. İçeriği belgeye gömüp yeniden dönüştürün."),
                ),
                Finding::EmbeddedObjectMissing => (
                    "embedded_object_missing",
                    Error,
                    Fidelity,
                    format!("Embedded objects without a usable preview image cannot be shown: {count}."),
                    format!("Kullanılabilir önizleme görseli olmayan gömülü nesneler gösterilemiyor: {count}."),
                ),
                Finding::EmbeddedDocumentMissing => (
                    "embedded_document_missing",
                    Error,
                    Fidelity,
                    format!("Other documents inserted into this one are not included: {count}. Open the file, save it as a single document, and convert again."),
                    format!("Bu belgenin içine eklenmiş başka belgeler sonuca alınamadı: {count}. Dosyayı açıp tek belge olarak kaydedin ve yeniden dönüştürün."),
                ),
                Finding::ImageUnsupported => (
                    "image_unsupported",
                    Error,
                    Fidelity,
                    format!("Images in a format that cannot be opened safely are missing: {count}."),
                    format!("Güvenle açılamayan biçimdeki görseller eksik: {count}."),
                ),
                Finding::ImageMissing => (
                    "image_missing",
                    Error,
                    Fidelity,
                    format!("The document refers to images it does not contain: {count}."),
                    format!("Belge, içinde bulunmayan görsellere başvuruyor: {count}."),
                ),
                Finding::PartMissing => (
                    "part_missing",
                    Error,
                    Fidelity,
                    format!("The file is incomplete; parts such as a header or a sheet are missing: {count}."),
                    format!("Dosya eksik; üst bilgi veya sayfa gibi bölümleri bulunamadı: {count}."),
                ),
                Finding::FieldResultMissing => (
                    "field_result_missing",
                    Error,
                    Fidelity,
                    format!("Fields without a saved result cannot be shown: {count}. Update the fields in the original application and save the document again."),
                    format!("Kayıtlı sonucu olmayan alanlar gösterilemiyor: {count}. Belgeyi özgün uygulamasında açıp alanları güncelleyin ve yeniden kaydedin."),
                ),
                Finding::FormulaValueMissing => (
                    "formula_value_missing",
                    Error,
                    Fidelity,
                    format!("Formulas without a saved result cannot be shown: {count}. Open the workbook in a spreadsheet application, save it, and convert again."),
                    format!("Kayıtlı sonucu olmayan formüller gösterilemiyor: {count}. Çalışma kitabını bir tablo uygulamasında açıp kaydedin ve yeniden dönüştürün."),
                ),
                Finding::HiddenSheets => (
                    "hidden_sheets",
                    Warning,
                    Fidelity,
                    format!("The workbook has hidden sheets: {count}. They do not appear on the rendered pages."),
                    format!("Çalışma kitabında gizli sayfa var: {count}. Oluşturulan sayfalarda yer almazlar."),
                ),
                Finding::PrintArea => (
                    "print_area",
                    Warning,
                    Fidelity,
                    "The workbook defines a print area. Cells outside of it do not appear on the rendered pages.".to_string(),
                    "Çalışma kitabında yazdırma alanı tanımlı. Bu alanın dışındaki hücreler oluşturulan sayfalarda yer almaz.".to_string(),
                ),
                Finding::Comments => (
                    "comments_omitted",
                    Warning,
                    Fidelity,
                    "Comments in the document are not part of the result.".to_string(),
                    "Belgedeki açıklamalar (yorumlar) sonuca dahil edilmez.".to_string(),
                ),
                Finding::FileNameField => (
                    "file_name_omitted",
                    Warning,
                    Fidelity,
                    "The page header or footer prints the file name. It was left out because the document is rendered from a temporary copy.".to_string(),
                    "Üst veya alt bilgi dosya adını yazdırıyor. Belge geçici bir kopyadan oluşturulduğu için dosya adı çıkarıldı.".to_string(),
                ),
                Finding::LiteralMath => (
                    "math_rendered_as_text",
                    Warning,
                    Fidelity,
                    format!("Equations with literal text were laid out as ordinary text ({count}). Check the symbols and page breaks."),
                    format!("Düz yazıyla kaydedilmiş {count} denklem normal metin olarak dizildi. Simgeleri ve sayfa sonlarını kontrol edin."),
                ),
                Finding::InlineOutsidePrintArea => (
                    "inline_outside_print_area",
                    Warning,
                    Fidelity,
                    "An inline image exceeds the source section's print area. Visual mode follows the local printout, which may clip it. Check the edges before using the UDF.".to_string(),
                    "Satır içi görsel, kaynak belgedeki bölümün baskı alanını aşıyor. Görsel koruma yerel baskıyı izlediğinden resmin kenarları kesilebilir. UDF’yi kullanmadan önce kontrol edin.".to_string(),
                ),
                Finding::SavedValues => (
                    "saved_values_used",
                    Info,
                    Fidelity,
                    format!("Dates, references, and calculated values are shown as they were last saved, not recalculated: {count}."),
                    format!("Tarihler, başvurular ve hesaplanan değerler yeniden hesaplanmadı; son kaydedildikleri hâliyle gösterildi: {count}."),
                ),
            };
            let code = if code.starts_with("security.") {
                code.to_string()
            } else {
                format!("{}.{code}", format.default_extension())
            };
            diagnostics.push(Diagnostic::new(code, severity, category, location, en, tr));
        }
    }
}

// ---------------------------------------------------------------------------------------------
// XML editing
// ---------------------------------------------------------------------------------------------

fn invalid(part: &str, reason: impl std::fmt::Display) -> ConvertError {
    ConvertError::InvalidDocument(format!("{}: {reason}", sanitize_text_for_log(part, 96)))
}

/// Decodes an XML part to UTF-8 text without its byte order mark and XML declaration. The
/// output always declares UTF-8, so LibreOffice cannot read the bytes in another encoding than
/// the one that was checked here.
fn decode_xml(raw: &[u8], part: &str, limits: &SecurityLimits) -> Result<String> {
    if raw.len() > limits.max_xml_bytes {
        return Err(CoreError::SecurityLimitExceeded(format!(
            "XML part size {} exceeds limit {}",
            raw.len(),
            limits.max_xml_bytes
        ))
        .into());
    }
    let encoding = match raw {
        [0xEF, 0xBB, 0xBF, ..] => encoding_rs::UTF_8,
        [0xFF, 0xFE, ..] | [b'<', 0, ..] => encoding_rs::UTF_16LE,
        [0xFE, 0xFF, ..] | [0, b'<', ..] => encoding_rs::UTF_16BE,
        _ => declared_encoding(raw).ok_or_else(|| invalid(part, "unknown XML encoding"))?,
    };
    let (text, had_errors) = encoding.decode_with_bom_removal(raw);
    if had_errors {
        return Err(invalid(part, "text does not match its declared encoding"));
    }
    let text = text.trim_start();
    let body = match text.strip_prefix("<?xml") {
        Some(rest) if rest.starts_with(|c: char| c.is_whitespace()) => rest
            .split_once("?>")
            .map(|(_, body)| body)
            .ok_or_else(|| invalid(part, "unterminated XML declaration"))?,
        _ => text,
    };
    Ok(body.trim_start().to_string())
}

fn declared_encoding(raw: &[u8]) -> Option<&'static encoding_rs::Encoding> {
    let head = &raw[..raw.len().min(256)];
    let declaration = match head.windows(2).position(|w| w == b"?>") {
        Some(end) if head.starts_with(b"<?xml") => String::from_utf8_lossy(&head[..end]),
        _ => return Some(encoding_rs::UTF_8),
    };
    let Some((_, value)) = declaration.split_once("encoding") else {
        return Some(encoding_rs::UTF_8);
    };
    let label = value.trim_start().strip_prefix('=')?.trim_start();
    let quote = label.chars().next().filter(|c| matches!(c, '"' | '\''))?;
    encoding_rs::Encoding::for_label(label[1..].split(quote).next()?.as_bytes())
        // A UTF-16 label on text that was readable as ASCII so far is wrong by definition.
        .filter(|e| e.is_ascii_compatible())
}

fn parse_xml<'a>(text: &'a str, part: &str, limits: &SecurityLimits) -> Result<XmlDoc<'a>> {
    let options = ParsingOptions {
        allow_dtd: false,
        nodes_limit: u32::try_from(limits.max_xml_nodes).unwrap_or(u32::MAX),
        ..Default::default()
    };
    let doc = XmlDoc::parse_with_options(text, options).map_err(|e| match e {
        roxmltree::Error::NodesLimitReached => CoreError::SecurityLimitExceeded(format!(
            "XML node count exceeds limit {}",
            limits.max_xml_nodes
        ))
        .into(),
        roxmltree::Error::DtdDetected => {
            CoreError::UnsafeArchiveEntry("XML part contains a DTD".to_string()).into()
        }
        other => invalid(part, format!("XML error: {other}")),
    })?;
    check_depth(doc.root(), limits.max_xml_depth)?;
    Ok(doc)
}

fn check_depth(node: Node<'_, '_>, remaining: usize) -> Result<()> {
    for child in node.children().filter(Node::is_element) {
        let Some(remaining) = remaining.checked_sub(1) else {
            return Err(
                CoreError::SecurityLimitExceeded("XML nesting is too deep".to_string()).into(),
            );
        };
        check_depth(child, remaining)?;
    }
    Ok(())
}

/// Text edits against one XML part. Everything outside the edited ranges is copied verbatim, so
/// sanitizing cannot disturb content it does not know about.
struct XmlEdits<'a> {
    text: &'a str,
    edits: Vec<(Range<usize>, Cow<'static, str>)>,
}

impl<'a> XmlEdits<'a> {
    fn new(text: &'a str) -> Self {
        Self {
            text,
            edits: Vec::new(),
        }
    }

    fn remove(&mut self, range: Range<usize>) {
        self.edits.push((range, Cow::Borrowed("")));
    }

    fn replace(&mut self, range: Range<usize>, text: String) {
        self.edits.push((range, Cow::Owned(text)));
    }

    /// Removes the tags of an element but keeps its content.
    fn unwrap(&mut self, node: Node<'_, '_>) {
        let range = node.range();
        let start_tag_end = range.start + start_tag_len(&self.text[range.clone()]);
        if start_tag_end >= range.end {
            self.remove(range);
            return;
        }
        let end_tag_start = self.text[..range.end]
            .rfind("</")
            .unwrap_or(range.end)
            .max(start_tag_end);
        self.remove(range.start..start_tag_end);
        self.remove(end_tag_start..range.end);
    }

    /// Applies all edits. A range inside an already removed one is part of it and skipped.
    fn apply(mut self) -> String {
        self.edits
            .sort_by(|(a, _), (b, _)| a.start.cmp(&b.start).then(b.end.cmp(&a.end)));
        let mut out = String::with_capacity(self.text.len());
        let mut at = 0;
        for (range, replacement) in self.edits {
            if range.start < at {
                continue;
            }
            out.push_str(&self.text[at..range.start]);
            out.push_str(&replacement);
            at = range.end;
        }
        out.push_str(&self.text[at..]);
        out
    }
}

/// Length of the start tag at the beginning of `element`; `>` may occur inside quoted values.
fn start_tag_len(element: &str) -> usize {
    let mut quote = None;
    for (at, b) in element.bytes().enumerate() {
        match quote {
            Some(q) if b == q => quote = None,
            Some(_) => {}
            None if b == b'"' || b == b'\'' => quote = Some(b),
            None if b == b'>' => return at + 1,
            None => {}
        }
    }
    element.len()
}

fn with_declaration(body: &str) -> Vec<u8> {
    format!("<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n{body}").into_bytes()
}

fn escape_attribute(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    for c in value.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            c if c.is_control() => out.push_str(&format!("&#{};", u32::from(c))),
            c => out.push(c),
        }
    }
    out
}

fn element_child<'a, 'i>(node: Node<'a, 'i>, local: &str) -> Option<Node<'a, 'i>> {
    node.children()
        .find(|c| c.is_element() && c.tag_name().name() == local)
}

fn has_text(node: Node<'_, '_>) -> bool {
    node.descendants()
        .any(|n| n.is_text() && n.text().is_some_and(|t| !t.trim().is_empty()))
}

/// Resolves a package reference against the directory of the referring part. `None` means the
/// reference leaves the package.
fn resolve_reference(base: &str, target: &str) -> Option<String> {
    let has_scheme = target
        .split(['/', '?', '#'])
        .next()
        .is_some_and(|first| first.contains(':'));
    if has_scheme || target.contains('\\') || target.starts_with("//") {
        return None;
    }
    let mut segments: Vec<&str> = if target.starts_with('/') {
        Vec::new()
    } else {
        base.split('/').filter(|s| !s.is_empty()).collect()
    };
    for segment in target.split('/') {
        match segment {
            "" | "." => {}
            ".." => {
                segments.pop()?;
            }
            other => segments.push(other),
        }
    }
    Some(segments.join("/"))
}

/// Link targets that LibreOffice only prints or stores and never opens while converting.
fn is_plain_hyperlink(target: &str) -> bool {
    let target = target.trim();
    target.starts_with('#')
        || ["http://", "https://", "mailto:", "tel:"]
            .iter()
            .any(|scheme| {
                target
                    .get(..scheme.len())
                    .is_some_and(|head| head.eq_ignore_ascii_case(scheme))
            })
}

fn zip_error(e: impl std::fmt::Display) -> ConvertError {
    ConvertError::InvalidDocument(format!("could not rebuild the document package: {e}"))
}

// ---------------------------------------------------------------------------------------------
// Images
// ---------------------------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ImageKind {
    Raster(&'static str),
    Metafile(&'static str),
    Svg,
}

impl ImageKind {
    fn media_type(self) -> &'static str {
        match self {
            Self::Raster(media_type) | Self::Metafile(media_type) => media_type,
            Self::Svg => "image/svg+xml",
        }
    }
}

/// Identifies an image by its content, as LibreOffice does. Formats that would start an external
/// interpreter (EPS and PostScript through Ghostscript) or that cannot be checked are refused.
fn sniff_image(bytes: &[u8]) -> Option<ImageKind> {
    let is_emf = bytes.starts_with(&[1, 0, 0, 0]) && bytes.get(40..44) == Some(b" EMF");
    let is_wmf = bytes.starts_with(&[0xD7, 0xCD, 0xC6, 0x9A])
        || matches!(bytes, [1 | 2, 0, 9, 0, 0, 1 | 3, ..]);
    let head = &bytes[..bytes.len().min(1024)];
    Some(match bytes {
        [0x89, b'P', b'N', b'G', ..] => ImageKind::Raster("image/png"),
        [0xFF, 0xD8, 0xFF, ..] => ImageKind::Raster("image/jpeg"),
        [b'G', b'I', b'F', b'8', ..] => ImageKind::Raster("image/gif"),
        [b'B', b'M', ..] => ImageKind::Raster("image/bmp"),
        [b'I', b'I', b'*', 0, ..] | [b'M', b'M', 0, b'*', ..] => ImageKind::Raster("image/tiff"),
        _ if bytes.starts_with(b"RIFF") && bytes.get(8..12) == Some(b"WEBP") => {
            ImageKind::Raster("image/webp")
        }
        _ if is_emf => ImageKind::Metafile("image/x-emf"),
        _ if is_wmf => ImageKind::Metafile("image/x-wmf"),
        _ if head.windows(4).any(|w| w == b"<svg") => ImageKind::Svg,
        _ => return None,
    })
}

/// Checks an image and returns the bytes to hand over, or `None` when it must be left out.
fn clean_image(bytes: &[u8], limits: &SecurityLimits) -> Result<Option<(ImageKind, Vec<u8>)>> {
    let Some(kind) = sniff_image(bytes) else {
        return Ok(None);
    };
    match kind {
        ImageKind::Svg => Ok(clean_svg(bytes, limits)?.map(|svg| (kind, svg))),
        ImageKind::Raster(media_type) => {
            if media_type != "image/tiff" {
                let dimensions = image::ImageReader::new(Cursor::new(bytes))
                    .with_guessed_format()
                    .ok()
                    .and_then(|reader| reader.into_dimensions().ok());
                let Some((width, height)) = dimensions else {
                    return Ok(None);
                };
                if u64::from(width) * u64::from(height) > limits.max_image_pixels
                    || width.max(height) > limits.max_image_dimension
                {
                    return Err(CoreError::SecurityLimitExceeded(format!(
                        "image of {width}x{height} pixels exceeds the size limit"
                    ))
                    .into());
                }
            }
            Ok(Some((kind, bytes.to_vec())))
        }
        ImageKind::Metafile(_) => Ok(Some((kind, bytes.to_vec()))),
    }
}

/// Makes an SVG self-contained: no scripts, no style imports, no references to other files.
fn clean_svg(bytes: &[u8], limits: &SecurityLimits) -> Result<Option<Vec<u8>>> {
    let text = match decode_xml(bytes, "image.svg", limits) {
        Ok(text) => text,
        Err(ConvertError::Core(e)) => return Err(e.into()),
        Err(_) => return Ok(None),
    };
    let doc = match parse_xml(&text, "image.svg", limits) {
        Ok(doc) => doc,
        Err(ConvertError::Core(e @ CoreError::SecurityLimitExceeded(_))) => return Err(e.into()),
        Err(_) => return Ok(None),
    };
    let leaves_file = |value: &str| {
        let value = value.to_ascii_lowercase();
        value.contains("@import")
            || value.match_indices("url(").any(|(at, _)| {
                let target = value[at + 4..].trim_start_matches([' ', '"', '\'']);
                !target.starts_with('#') && !target.starts_with("data:image/")
            })
    };
    let mut edits = XmlEdits::new(&text);
    for node in doc.descendants().filter(Node::is_element) {
        let name = node.tag_name().name();
        if matches!(name, "script" | "foreignObject" | "handler" | "listener")
            || (name == "style" && node.text().is_some_and(leaves_file))
        {
            edits.remove(node.range());
            continue;
        }
        for attribute in node.attributes() {
            let value = attribute.value().trim_start();
            let is_reference = attribute.name() == "href";
            let is_embedded = ["data:image/png", "data:image/jpeg", "data:image/gif"]
                .iter()
                .any(|p| value.starts_with(p));
            if is_reference && name != "a" && !value.starts_with('#') && !is_embedded {
                // Without the referenced picture the drawing would be silently incomplete.
                return Ok(None);
            }
            if attribute.name().starts_with("on") || (!is_reference && leaves_file(value)) {
                edits.remove(attribute.range());
            }
        }
    }
    Ok(Some(with_declaration(&edits.apply())))
}

// ---------------------------------------------------------------------------------------------
// Word fields
// ---------------------------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum FieldKind {
    /// Depends on the page it is on, or draws something itself: LibreOffice has to evaluate it.
    Layout,
    /// Reads a file, an address, another program, or a template.
    External,
    /// Shows the clock, the file name, or the current user. LibreOffice replaces the saved text.
    Volatile,
    /// Has a saved result that needs no evaluation.
    Stored,
}

fn classify_field(instruction: &str) -> FieldKind {
    let keyword = instruction
        .split_whitespace()
        .next()
        .unwrap_or_default()
        .to_ascii_uppercase();
    match keyword.as_str() {
        "PAGE" | "NUMPAGES" | "SECTIONPAGES" | "STYLEREF" | "FORMTEXT" | "FORMCHECKBOX"
        | "FORMDROPDOWN" | "SYMBOL" | "MACROBUTTON" | "GOTOBUTTON" | "ADVANCE" => FieldKind::Layout,
        "INCLUDEPICTURE" | "INCLUDETEXT" | "INCLUDE" | "IMPORT" | "LINK" | "DDE" | "DDEAUTO"
        | "DATABASE" | "RD" | "AUTOTEXT" | "AUTOTEXTLIST" | "GLOSSARY" => FieldKind::External,
        "DATE" | "TIME" | "FILENAME" | "FILESIZE" | "TEMPLATE" | "SAVEDATE" | "PRINTDATE"
        | "CREATEDATE" | "EDITTIME" | "REVNUM" | "LASTSAVEDBY" | "USERNAME" | "USERINITIALS"
        | "USERADDRESS" | "NUMWORDS" | "NUMCHARS" | "INFO" => FieldKind::Volatile,
        _ => FieldKind::Stored,
    }
}

/// Fields that never display anything, so a missing result is not a loss.
fn is_invisible_field(instruction: &str) -> bool {
    let keyword = instruction.split_whitespace().next().unwrap_or_default();
    [
        "XE", "TC", "TA", "RD", "SET", "ASK", "PRIVATE", "NEXT", "NEXTIF", "SKIPIF",
    ]
    .iter()
    .any(|k| keyword.eq_ignore_ascii_case(k))
}

/// A field between its begin and end markers while a document is being walked.
/// `M` locates a marker or an instruction character in the source.
struct OpenField<M> {
    instruction: String,
    markers: Vec<M>,
    /// Content between the begin and separator markers, including nested fields and their results.
    hidden: Vec<M>,
    in_result: bool,
    has_result: bool,
}

impl<M> OpenField<M> {
    fn starting_at(marker: M) -> Self {
        Self {
            instruction: String::new(),
            markers: vec![marker],
            hidden: Vec::new(),
            in_result: false,
            has_result: false,
        }
    }
}

fn field_nesting_error() -> ConvertError {
    CoreError::SecurityLimitExceeded("fields are nested too deeply".to_string()).into()
}

/// Decides whether a field has to be replaced by its saved result, and reports what that means.
/// `STYLEREF` shows a different heading on each page of a running header; elsewhere its saved
/// text is final.
fn should_freeze(
    instruction: &str,
    has_result: bool,
    is_running_header: bool,
    part: &str,
    report: &mut Report,
) -> bool {
    let starts_with = |keyword: &str| {
        instruction
            .trim_start()
            .to_ascii_uppercase()
            .starts_with(keyword)
    };
    match classify_field(instruction) {
        FieldKind::Layout => {
            let is_static = !is_running_header && has_result && starts_with("STYLEREF");
            if is_static {
                report.add(Finding::SavedValues, part);
            }
            is_static
        }
        FieldKind::External => {
            report.add(Finding::ExternalReference, part);
            if !has_result && !is_invisible_field(instruction) {
                report.add(Finding::FieldResultMissing, part);
            }
            true
        }
        FieldKind::Volatile | FieldKind::Stored if has_result => {
            report.add(Finding::SavedValues, part);
            true
        }
        // LibreOffice computes dates and document properties, but it has no equivalent for
        // an equation field and would leave an unnoticed gap.
        FieldKind::Volatile => false,
        FieldKind::Stored => {
            if starts_with("EQ") {
                report.add(Finding::FieldResultMissing, part);
            }
            false
        }
    }
}

/// Turns fields into their saved results inside one WordprocessingML part.
struct FieldFreezer<'r> {
    part: &'r str,
    is_running_header: bool,
    open: Vec<OpenField<Range<usize>>>,
}

impl FieldFreezer<'_> {
    fn visit(
        &mut self,
        node: Node<'_, '_>,
        edits: &mut XmlEdits<'_>,
        report: &mut Report,
    ) -> Result<()> {
        match node.tag_name().name() {
            "fldChar" => {
                let kind = node
                    .attributes()
                    .find(|a| a.name() == "fldCharType")
                    .map_or("", |a| a.value());
                self.hide(node);
                match kind {
                    "begin" => {
                        if self.open.len() >= MAX_FIELD_NESTING {
                            return Err(field_nesting_error());
                        }
                        self.open.push(OpenField::starting_at(node.range()));
                    }
                    "separate" => {
                        if let Some(field) = self.open.last_mut() {
                            field.markers.push(node.range());
                            field.in_result = true;
                        }
                    }
                    "end" => {
                        if let Some(mut field) = self.open.pop() {
                            field.markers.push(node.range());
                            let hidden = std::mem::take(&mut field.hidden);
                            self.finish(field, hidden, edits, report);
                        }
                    }
                    _ => {}
                }
            }
            "instrText" | "delInstrText" => {
                self.hide(node);
                if let Some(field) = self.open.last_mut().filter(|f| !f.in_result) {
                    field.instruction.push_str(node.text().unwrap_or_default());
                }
            }
            "fldSimple" => self.simple(node, edits, report),
            "t" | "tab" | "br" | "cr" | "sym" | "drawing" | "pict" | "object" | "ptab"
            | "noBreakHyphen" | "oMath" => {
                self.hide(node);
                let is_visible = self.open.iter().all(|f| f.in_result)
                    && !matches!(node.tag_name().name(), "tab" | "br" | "cr" | "ptab")
                    && (node.tag_name().name() != "t"
                        || node.text().is_some_and(|t| !t.is_empty()));
                if is_visible {
                    self.open.iter_mut().for_each(|f| f.has_result = true);
                }
            }
            _ => {}
        }
        Ok(())
    }

    /// Notes content that Word does not display because an enclosing field has not reached its
    /// result yet. It must not surface when that field is removed.
    fn hide(&mut self, node: Node<'_, '_>) {
        for field in self.open.iter_mut().filter(|f| !f.in_result) {
            field.hidden.push(node.range());
        }
    }

    fn finish(
        &self,
        field: OpenField<Range<usize>>,
        hidden: Vec<Range<usize>>,
        edits: &mut XmlEdits<'_>,
        report: &mut Report,
    ) {
        if self.should_freeze(&field.instruction, field.has_result, report) {
            for range in field.markers.into_iter().chain(hidden) {
                edits.remove(range);
            }
        }
    }

    fn simple(&self, node: Node<'_, '_>, edits: &mut XmlEdits<'_>, report: &mut Report) {
        let instruction = node
            .attributes()
            .find(|a| a.name() == "instr")
            .map_or("", |a| a.value());
        let has_result = node.descendants().any(|n| {
            matches!(n.tag_name().name(), "drawing" | "pict" | "object" | "sym")
                || (n.tag_name().name() == "t" && n.text().is_some_and(|t| !t.is_empty()))
        });
        if self.should_freeze(instruction, has_result, report) {
            edits.unwrap(node);
        }
    }

    fn should_freeze(&self, instruction: &str, has_result: bool, report: &mut Report) -> bool {
        should_freeze(
            instruction,
            has_result,
            self.is_running_header,
            self.part,
            report,
        )
    }

    /// Handles fields that never end. Their text stays visible, but nothing may evaluate them.
    fn close(self, edits: &mut XmlEdits<'_>) {
        for field in self.open {
            for range in field.markers {
                edits.remove(range);
            }
        }
    }
}

// ---------------------------------------------------------------------------------------------
// DOCX and XLSX
// ---------------------------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum OoxmlNs {
    Word,
    Math,
    Sheet,
    Relationship,
    Drawing,
    Chart,
    Vml,
    Office,
    Other,
}

fn ooxml_ns(uri: Option<&str>) -> OoxmlNs {
    match uri.unwrap_or_default() {
        "http://schemas.openxmlformats.org/wordprocessingml/2006/main"
        | "http://purl.oclc.org/ooxml/wordprocessingml/main" => OoxmlNs::Word,
        "http://schemas.openxmlformats.org/officeDocument/2006/math"
        | "http://purl.oclc.org/ooxml/officeDocument/math" => OoxmlNs::Math,
        "http://schemas.openxmlformats.org/spreadsheetml/2006/main"
        | "http://purl.oclc.org/ooxml/spreadsheetml/main" => OoxmlNs::Sheet,
        "http://schemas.openxmlformats.org/officeDocument/2006/relationships"
        | "http://purl.oclc.org/ooxml/officeDocument/relationships" => OoxmlNs::Relationship,
        "http://schemas.openxmlformats.org/drawingml/2006/main"
        | "http://purl.oclc.org/ooxml/drawingml/main" => OoxmlNs::Drawing,
        "http://schemas.openxmlformats.org/drawingml/2006/chart"
        | "http://purl.oclc.org/ooxml/drawingml/chart" => OoxmlNs::Chart,
        "urn:schemas-microsoft-com:vml" => OoxmlNs::Vml,
        "urn:schemas-microsoft-com:office:office" => OoxmlNs::Office,
        _ => OoxmlNs::Other,
    }
}

fn word_inline(n: &Node<'_, '_>) -> bool {
    n.is_element()
        && n.tag_name().name() == "inline"
        && matches!(
            n.tag_name().namespace(),
            Some(
                "http://schemas.openxmlformats.org/drawingml/2006/wordprocessingDrawing"
                    | "http://purl.oclc.org/ooxml/drawingml/wordprocessingDrawing"
            )
        )
}

/// A Word section ends at its properties, not at the preceding section's
/// properties. D16 has a landscape photograph that extends past both margins.
/// Do not expose hidden pixels or rewrite the drawing to manufacture a fit.
fn inline_outside_print_area(doc: &XmlDoc<'_>) -> bool {
    let Some(body) = element_child(doc.root_element(), "body") else {
        return false;
    };
    let mut largest = [0_u64; 2];
    for block in body.children().filter(Node::is_element) {
        for inline in block.descendants().filter(word_inline) {
            if let Some(extent) = element_child(inline, "extent") {
                for (i, key) in ["cx", "cy"].iter().enumerate() {
                    if let Some(emu) = extent.attribute(*key).and_then(|v| v.parse::<u64>().ok()) {
                        largest[i] = largest[i].max(emu);
                    }
                }
            }
        }
        let section = if block.tag_name().name() == "sectPr" {
            Some(block)
        } else {
            element_child(block, "pPr").and_then(|p| element_child(p, "sectPr"))
        };
        let Some(section) = section else { continue };
        if let (Some(size), Some(margin)) = (
            element_child(section, "pgSz"),
            element_child(section, "pgMar"),
        ) {
            let twips = |n: Node<'_, '_>, key: &str| {
                n.attributes()
                    .find(|a| a.name() == key && ooxml_ns(a.namespace()) == OoxmlNs::Word)
                    .and_then(|a| a.value().parse::<u64>().ok())
            };
            for (i, (axis, a, b)) in [("w", "left", "right"), ("h", "top", "bottom")]
                .iter()
                .enumerate()
            {
                if let (Some(page), Some(first), Some(last)) =
                    (twips(size, axis), twips(margin, a), twips(margin, b))
                    && let Some(usable) = page.checked_sub(first).and_then(|v| v.checked_sub(last))
                    && largest[i] > usable.saturating_mul(635)
                {
                    return true;
                }
            }
        }
        largest = [0; 2];
    }
    false
}

/// With active content disabled, Writer can leave an empty space for OMML.
/// Only a literal sequence of text runs can safely become passive Word text.
fn literal_math_run(node: Node<'_, '_>) -> Option<String> {
    let parent = node.parent_element()?;
    let ns = parent.tag_name().namespace()?;
    if ooxml_ns(Some(ns)) != OoxmlNs::Word || parent.tag_name().name() != "p" {
        return None;
    }
    let mut text = String::new();
    for run in node.children().filter(Node::is_element) {
        if ooxml_ns(run.tag_name().namespace()) != OoxmlNs::Math || run.tag_name().name() != "r" {
            return None;
        }
        for token in run.children().filter(Node::is_element) {
            if ooxml_ns(token.tag_name().namespace()) != OoxmlNs::Math
                || token.tag_name().name() != "t"
                || token.children().any(|child| child.is_element())
            {
                return None;
            }
            for fragment in token.children().filter(Node::is_text) {
                text.push_str(fragment.text()?);
            }
        }
    }
    if text.trim().is_empty() {
        return None;
    }
    // A standalone Math object reserves more space than ordinary body text.
    // In both Writer controls, 12.5 pt restored the next table's baseline.
    // This approximation is only for unstyled, literal runs in the export copy.
    const INLINE_MATH_HALF_POINTS: u8 = 25;
    Some(format!(
        r#"<w:r xmlns:w="{ns}"><w:rPr><w:sz w:val="{INLINE_MATH_HALF_POINTS}"/></w:rPr><w:t xml:space="preserve">{}</w:t></w:r>"#,
        escape_attribute(&text)
    ))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum RelationshipKind {
    Hyperlink,
    Image,
    Font,
    Embedded,
    ActiveContent,
    Macro,
    InsertedDocument,
    DataSource,
    /// Has no effect on the rendered pages.
    Irrelevant,
    /// A part whose absence loses content.
    Content,
    Other,
}

fn relationship_kind(type_uri: &str) -> RelationshipKind {
    let name = type_uri.rsplit('/').next().unwrap_or_default();
    match name.to_ascii_lowercase().as_str() {
        "hyperlink" => RelationshipKind::Hyperlink,
        "image" => RelationshipKind::Image,
        "font" => RelationshipKind::Font,
        "oleobject" | "package" => RelationshipKind::Embedded,
        "control"
        | "activexcontrolbinary"
        | "audio"
        | "video"
        | "media"
        | "webextension"
        | "webextensiontaskpanes" => RelationshipKind::ActiveContent,
        "vbaproject"
        | "vbaprojectsignature"
        | "wordvbadata"
        | "xlmacrosheet"
        | "xlintlmacrosheet"
        | "dialogsheet"
        | "attachedtoolbars"
        | "keymapcustomizations"
        | "extensibility" => RelationshipKind::Macro,
        "afchunk" | "subdocument" => RelationshipKind::InsertedDocument,
        "attachedtemplate"
        | "externallink"
        | "externallinkpath"
        | "connections"
        | "querytable"
        | "mailmergesource"
        | "mailmergeheadersource"
        | "recipientdata"
        | "frame" => RelationshipKind::DataSource,
        "websettings"
        | "glossarydocument"
        | "printersettings"
        | "thumbnail"
        | "origin"
        | "signature"
        | "calcchain"
        | "pivottable"
        | "pivotcachedefinition"
        | "pivotcacherecords"
        | "powerpivotdata"
        | "volatiledependencies"
        | "usernames"
        | "revisionheaders" => RelationshipKind::Irrelevant,
        "header" | "footer" | "footnotes" | "endnotes" | "worksheet" | "chartsheet"
        | "sharedstrings" | "styles" | "numbering" | "drawing" | "vmldrawing" | "chart"
        | "diagramdata" | "diagramdrawing" => RelationshipKind::Content,
        _ => RelationshipKind::Other,
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Fate {
    Kept,
    /// Points outside the package.
    External,
    /// Points to a part the package does not contain.
    Missing,
    /// Points to a part that was left out on purpose.
    Refused,
}

type Relationships = HashMap<String, (RelationshipKind, Fate)>;

struct OoxmlCleaner<'a> {
    archive: SafeZipArchive,
    format: SourceFormat,
    limits: &'a SecurityLimits,
    report: &'a mut Report,
    content_types: HashMap<String, String>,
    default_types: HashMap<String, String>,
    pending: VecDeque<(String, RelationshipKind)>,
    /// Parts of the rebuilt package with their content type.
    parts: BTreeMap<String, (String, Vec<u8>)>,
    relationship_parts: BTreeMap<String, Vec<u8>>,
}

impl<'a> OoxmlCleaner<'a> {
    fn new(
        bytes: &[u8],
        format: SourceFormat,
        limits: &'a SecurityLimits,
        report: &'a mut Report,
    ) -> Result<Self> {
        let archive =
            SafeZipArchive::from_bytes(bytes, limits, ZipEntryPolicy::AllowSubdirectories)?;
        let mut cleaner = Self {
            archive,
            format,
            limits,
            report,
            content_types: HashMap::new(),
            default_types: HashMap::new(),
            pending: VecDeque::new(),
            parts: BTreeMap::new(),
            relationship_parts: BTreeMap::new(),
        };
        cleaner.read_content_types()?;
        Ok(cleaner)
    }

    fn main_part(&self) -> &'static str {
        if self.format == SourceFormat::Xlsx {
            "xl/workbook.xml"
        } else {
            "word/document.xml"
        }
    }

    fn read_content_types(&mut self) -> Result<()> {
        const PART: &str = "[Content_Types].xml";
        let raw = self
            .archive
            .get_bytes(PART)
            .ok_or_else(|| invalid(PART, "part is missing"))?;
        let text = decode_xml(raw, PART, self.limits)?;
        let doc = parse_xml(&text, PART, self.limits)?;
        for node in doc.descendants().filter(Node::is_element) {
            let Some(content_type) = node.attribute("ContentType") else {
                continue;
            };
            if let Some(name) = node.attribute("PartName") {
                self.content_types.insert(
                    name.trim_start_matches('/').to_ascii_lowercase(),
                    content_type.to_string(),
                );
            } else if let Some(extension) = node.attribute("Extension") {
                self.default_types
                    .insert(extension.to_ascii_lowercase(), content_type.to_string());
            }
        }
        Ok(())
    }

    /// Copies every part that is reachable through allowed relationships into a new package.
    fn rebuild(mut self) -> Result<Vec<u8>> {
        let main = self.main_part();
        self.clean_relationships("")?;
        if !self.pending.iter().any(|(part, _)| part == main) {
            return Err(invalid(
                main,
                "the package does not declare this part as its document",
            ));
        }
        while let Some((part, kind)) = self.pending.pop_front() {
            if !self.parts.contains_key(&part) {
                self.clean_part(&part, kind)?;
            }
        }
        self.write()
    }

    fn write(self) -> Result<Vec<u8>> {
        let mut types = String::from(
            "<Types xmlns=\"http://schemas.openxmlformats.org/package/2006/content-types\">\
             <Default Extension=\"rels\" ContentType=\"application/vnd.openxmlformats-package.relationships+xml\"/>\
             <Default Extension=\"xml\" ContentType=\"application/xml\"/>",
        );
        for (name, (content_type, _)) in &self.parts {
            types.push_str(&format!(
                "<Override PartName=\"/{}\" ContentType=\"{}\"/>",
                escape_attribute(name),
                escape_attribute(content_type)
            ));
        }
        types.push_str("</Types>");

        let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
        let options = zip::write::SimpleFileOptions::default();
        let types = with_declaration(&types);
        let entries = std::iter::once(("[Content_Types].xml", types.as_slice()))
            .chain(
                self.relationship_parts
                    .iter()
                    .map(|(n, b)| (n.as_str(), b.as_slice())),
            )
            .chain(
                self.parts
                    .iter()
                    .map(|(n, (_, b))| (n.as_str(), b.as_slice())),
            );
        for (name, bytes) in entries {
            zip.start_file(name, options).map_err(zip_error)?;
            zip.write_all(bytes).map_err(zip_error)?;
        }
        Ok(zip.finish().map_err(zip_error)?.into_inner())
    }

    /// Finds the package entry for a resolved target. Part names compare case-insensitively.
    fn find_entry(&self, target: &str) -> Option<String> {
        if self.archive.contains(target) {
            return Some(target.to_string());
        }
        self.archive
            .entry_names()
            .iter()
            .find(|name| name.eq_ignore_ascii_case(target))
            .cloned()
    }

    /// Rewrites the relationships of `part` (the package root for `""`), queues the parts that
    /// stay, and returns what happened to each relationship.
    fn clean_relationships(&mut self, part: &str) -> Result<Relationships> {
        let (dir, file) = part.rsplit_once('/').unwrap_or(("", part));
        let rels_name = if dir.is_empty() {
            format!("_rels/{file}.rels")
        } else {
            format!("{dir}/_rels/{file}.rels")
        };
        let mut result = Relationships::new();
        let Some(raw) = self.archive.get_bytes(&rels_name) else {
            return Ok(result);
        };
        let text = decode_xml(raw, &rels_name, self.limits)?;
        let doc = parse_xml(&text, &rels_name, self.limits)?;
        let mut kept = String::new();
        for node in doc
            .descendants()
            .filter(|n| n.tag_name().name() == "Relationship")
        {
            let (Some(id), Some(type_uri), Some(target)) = (
                node.attribute("Id"),
                node.attribute("Type"),
                node.attribute("Target"),
            ) else {
                continue;
            };
            let kind = relationship_kind(type_uri);
            let is_external = node
                .attribute("TargetMode")
                .is_some_and(|mode| mode.trim().eq_ignore_ascii_case("External"));
            let (fate, new_target) = self.decide(kind, dir, target, is_external)?;
            if fate == Fate::Kept {
                kept.push_str(&format!(
                    "<Relationship Id=\"{}\" Type=\"{}\" Target=\"{}\"{}/>",
                    escape_attribute(id),
                    escape_attribute(type_uri),
                    escape_attribute(&new_target),
                    if is_external {
                        " TargetMode=\"External\""
                    } else {
                        ""
                    }
                ));
            }
            self.report_relationship(kind, fate, &rels_name);
            if result.insert(id.to_string(), (kind, fate)).is_some() {
                return Err(invalid(&rels_name, "duplicate relationship ID"));
            }
        }
        if !kept.is_empty() {
            let body = format!(
                "<Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\">{kept}</Relationships>"
            );
            self.relationship_parts
                .insert(rels_name, with_declaration(&body));
        }
        Ok(result)
    }

    fn decide(
        &mut self,
        kind: RelationshipKind,
        dir: &str,
        target: &str,
        is_external: bool,
    ) -> Result<(Fate, String)> {
        if is_external || kind == RelationshipKind::Hyperlink {
            let is_allowed = kind == RelationshipKind::Hyperlink && is_plain_hyperlink(target);
            let fate = if is_allowed {
                Fate::Kept
            } else {
                Fate::External
            };
            return Ok((fate, target.to_string()));
        }
        if !matches!(
            kind,
            RelationshipKind::Image
                | RelationshipKind::Font
                | RelationshipKind::Content
                | RelationshipKind::Other
        ) {
            return Ok((Fate::Refused, String::new()));
        }
        let Some(resolved) = resolve_reference(dir, target) else {
            return Ok((Fate::External, String::new()));
        };
        let entry = self.find_entry(&resolved).or_else(|| {
            let decoded = percent_decode(&resolved)?;
            self.find_entry(&decoded)
        });
        let Some(entry) = entry else {
            return Ok((Fate::Missing, String::new()));
        };
        let new_target = format!("/{entry}");
        if kind == RelationshipKind::Image {
            if !self.parts.contains_key(&entry) {
                let raw = self.archive.get_bytes(&entry).unwrap_or_default();
                let Some((image, bytes)) = clean_image(raw, self.limits)? else {
                    return Ok((Fate::Refused, String::new()));
                };
                self.parts
                    .insert(entry, (image.media_type().to_string(), bytes));
            }
        } else {
            // Office attaches some binary extras (such as HD Photo layers) that only refine a
            // picture stored elsewhere. They cannot be checked, and nothing visible needs them.
            let raw = self.archive.get_bytes(&entry).unwrap_or_default();
            if kind == RelationshipKind::Other && !looks_like_xml(raw) {
                return Ok((Fate::Refused, String::new()));
            }
            self.pending.push_back((entry, kind));
        }
        Ok((Fate::Kept, new_target))
    }

    /// Reports removed relationships whose loss is not already visible at the element that uses
    /// them (images and embedded objects are judged there).
    fn report_relationship(&mut self, kind: RelationshipKind, fate: Fate, location: &str) {
        let finding = match (kind, fate) {
            (_, Fate::Kept) | (RelationshipKind::Irrelevant, _) => return,
            (RelationshipKind::Macro, _) => Finding::Macros,
            (RelationshipKind::ActiveContent, _) => Finding::ActiveContent,
            (RelationshipKind::DataSource, _) => Finding::ExternalReference,
            (RelationshipKind::Content, Fate::Missing) => Finding::PartMissing,
            (RelationshipKind::Content, Fate::External) => Finding::LinkedContentMissing,
            (RelationshipKind::Hyperlink | RelationshipKind::Other, Fate::External) => {
                Finding::ExternalReference
            }
            _ => return,
        };
        self.report.add(finding, location);
    }

    fn content_type_of(&self, part: &str) -> String {
        if part == self.main_part() {
            // Templates and macro-enabled documents open as an ordinary document.
            return if self.format == SourceFormat::Xlsx {
                "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet.main+xml"
            } else {
                "application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml"
            }
            .to_string();
        }
        let lower = part.to_ascii_lowercase();
        let extension = lower.rsplit_once('.').map_or("", |(_, e)| e);
        self.content_types
            .get(&lower)
            .or_else(|| self.default_types.get(extension))
            .cloned()
            .unwrap_or_else(|| "application/xml".to_string())
    }

    fn clean_part(&mut self, part: &str, kind: RelationshipKind) -> Result<()> {
        let content_type = self.content_type_of(part);
        let raw = self.archive.get_bytes(part).unwrap_or_default().to_vec();
        if kind == RelationshipKind::Font {
            self.parts.insert(part.to_string(), (content_type, raw));
            return Ok(());
        }
        let mut text = decode_xml(&raw, part, self.limits)?;
        if part.to_ascii_lowercase().ends_with(".vml") {
            // Excel writes unclosed <br> tags into the comment boxes of legacy drawings.
            text = text.replace("<br>", "<br/>");
        }
        let relationships = self.clean_relationships(part)?;
        let doc = parse_xml(&text, part, self.limits)?;
        let cleaned = self.clean_xml(part, &text, &doc, &relationships)?;
        self.parts
            .insert(part.to_string(), (content_type, with_declaration(&cleaned)));
        Ok(())
    }

    fn clean_xml(
        &mut self,
        part: &str,
        text: &str,
        doc: &XmlDoc<'_>,
        relationships: &Relationships,
    ) -> Result<String> {
        let mut edits = XmlEdits::new(text);
        let root = doc.root_element().tag_name().name();
        if part == "word/document.xml" && inline_outside_print_area(doc) {
            self.report.add(Finding::InlineOutsidePrintArea, part);
        }
        let mut fields = FieldFreezer {
            part,
            is_running_header: matches!(root, "hdr" | "ftr"),
            open: Vec::new(),
        };
        for node in doc.descendants().filter(Node::is_element) {
            let ns = ooxml_ns(node.tag_name().namespace());
            match ns {
                OoxmlNs::Word => {
                    fields.visit(node, &mut edits, self.report)?;
                    self.clean_word_element(part, node, relationships, &mut edits);
                }
                OoxmlNs::Math if matches!(node.tag_name().name(), "oMath" | "oMathPara") => {
                    let passive = literal_math_run(node).ok_or_else(|| {
                        ConvertError::UnsupportedModeForFormat {
                            format: "DOCX".to_string(),
                            mode: "visual".to_string(),
                            reason: "Cannot preserve a structured equation safely. Export a PDF with the equation visible. / Yapılandırılmış denklem güvenle korunamıyor. Denklemin göründüğü bir PDF dışa aktarın.".to_string(),
                        }
                    })?;
                    edits.replace(node.range(), passive);
                    self.report.add(Finding::LiteralMath, part);
                }
                OoxmlNs::Sheet => self.clean_sheet_element(part, node, relationships, &mut edits),
                OoxmlNs::Chart => {
                    let is_foreign_range = node.tag_name().name() == "f"
                        && node.text().is_some_and(|f| !is_self_contained_formula(f));
                    if is_foreign_range {
                        // The chart then draws the values cached next to the reference.
                        self.report.add(Finding::ExternalReference, part);
                        edits.remove(node.range());
                    } else if node.tag_name().name() == "externalData" {
                        edits.remove(node.range());
                    }
                }
                OoxmlNs::Drawing => {
                    self.clean_drawing_element(part, node, relationships, &mut edits)
                }
                OoxmlNs::Vml => self.clean_vml_element(part, node, relationships, &mut edits),
                OoxmlNs::Office if node.tag_name().name() == "OLEObject" => {
                    self.judge_embedded_object(part, node.parent_element(), relationships);
                    edits.remove(node.range());
                }
                _ if node.tag_name().name() == "webVideoPr" => {
                    self.report.add(Finding::ActiveContent, part);
                    edits.remove(node.range());
                }
                _ => {}
            }
            for attribute in node.attributes() {
                let is_reference = ooxml_ns(attribute.namespace()) == OoxmlNs::Relationship
                    || attribute.name() == "relid";
                if is_reference && !is_kept(relationships, Some(attribute.value())) {
                    edits.remove(attribute.range());
                }
            }
        }
        fields.close(&mut edits);
        Ok(edits.apply())
    }

    fn clean_word_element(
        &mut self,
        part: &str,
        node: Node<'_, '_>,
        relationships: &Relationships,
        edits: &mut XmlEdits<'_>,
    ) {
        match node.tag_name().name() {
            "altChunk" | "subDoc" => {
                self.report.add(Finding::EmbeddedDocumentMissing, part);
                edits.remove(node.range());
            }
            "control" | "objectEmbed" | "objectLink" => {
                self.judge_embedded_object(part, node.parent_element(), relationships);
                edits.remove(node.range());
            }
            "attachedTemplate" | "mailMerge" | "linkStyles" | "updateFields" => {
                edits.remove(node.range());
            }
            "comment" => self.report.add(Finding::Comments, part),
            _ => {}
        }
    }

    /// An embedded object is represented on the page by a preview picture next to it.
    fn judge_embedded_object(
        &mut self,
        part: &str,
        container: Option<Node<'_, '_>>,
        relationships: &Relationships,
    ) {
        let has_preview = container.is_some_and(|c| {
            c.descendants().any(|n| {
                matches!(n.tag_name().name(), "imagedata" | "blip")
                    && n.attributes()
                        .any(|a| is_kept(relationships, Some(a.value())))
            })
        });
        self.report.add(
            if has_preview {
                Finding::EmbeddedObject
            } else {
                Finding::EmbeddedObjectMissing
            },
            part,
        );
    }

    fn clean_drawing_element(
        &mut self,
        part: &str,
        node: Node<'_, '_>,
        relationships: &Relationships,
        edits: &mut XmlEdits<'_>,
    ) {
        match node.tag_name().name() {
            "blip" => {
                let reference = |name: &str| {
                    node.attributes()
                        .find(|a| {
                            a.name() == name
                                && ooxml_ns(a.namespace()) == OoxmlNs::Relationship
                                && !a.value().is_empty()
                        })
                        .map(|a| a.value())
                };
                self.judge_picture(
                    part,
                    node,
                    reference("embed"),
                    reference("link"),
                    relationships,
                    edits,
                );
            }
            "videoFile" | "audioFile" | "wavAudioFile" | "quickTimeFile" | "audioCd" => {
                edits.remove(node.range());
            }
            _ => {}
        }
    }

    fn clean_vml_element(
        &mut self,
        part: &str,
        node: Node<'_, '_>,
        relationships: &Relationships,
        edits: &mut XmlEdits<'_>,
    ) {
        let mut embedded = None;
        let mut linked = None;
        let is_picture = matches!(node.tag_name().name(), "imagedata" | "fill" | "stroke");
        for attribute in node.attributes() {
            let value = Some(attribute.value()).filter(|v| !v.is_empty());
            match (ooxml_ns(attribute.namespace()), attribute.name()) {
                (OoxmlNs::Relationship, "id") | (OoxmlNs::Office, "relid") => {
                    embedded = embedded.or(value);
                }
                (_, "src" | "href" | "althref" | "pict") => {
                    linked = linked.or(value);
                    edits.remove(attribute.range());
                }
                _ => {}
            }
        }
        if is_picture {
            self.judge_picture(part, node, embedded, linked, relationships, edits);
        }
    }

    fn judge_picture(
        &mut self,
        part: &str,
        node: Node<'_, '_>,
        embedded: Option<&str>,
        linked: Option<&str>,
        relationships: &Relationships,
        edits: &mut XmlEdits<'_>,
    ) {
        let finding = if is_kept(relationships, embedded) {
            // Margins describe only nominal body space. Writer can reserve more
            // for headers or footers, even if the source picture fits on paper.
            if !self.report.embedded_inline
                && part == "word/document.xml"
                && node.ancestors().any(|ancestor| word_inline(&ancestor))
            {
                self.report.embedded_inline = true;
            }
            match linked {
                Some(_) => Finding::ExternalReference,
                None => return,
            }
        } else {
            let fate = embedded
                .and_then(|id| relationships.get(id))
                .map(|(_, f)| *f);
            match fate {
                Some(Fate::Refused) => Finding::ImageUnsupported,
                Some(Fate::External) => Finding::LinkedContentMissing,
                _ if linked.is_some() => Finding::LinkedContentMissing,
                _ if embedded.is_some() => Finding::ImageMissing,
                _ => return,
            }
        };
        if finding != Finding::ExternalReference
            && let Some(choice) = replaceable_choice(node, relationships)
        {
            // Word for Mac stores pictures as PDF next to a PNG for other applications.
            edits.remove(choice.range());
            return;
        }
        self.report.add(finding, part);
    }

    fn clean_sheet_element(
        &mut self,
        part: &str,
        node: Node<'_, '_>,
        relationships: &Relationships,
        edits: &mut XmlEdits<'_>,
    ) {
        match node.tag_name().name() {
            "c" => {
                if let Some(formula) = element_child(node, "f") {
                    self.freeze_cell(part, node, formula, edits);
                }
            }
            "externalReferences" | "webPublishing" | "webPublishItems" | "pivotCaches"
            | "dataConsolidate" => edits.remove(node.range()),
            "sheet" => {
                let id = node
                    .attributes()
                    .find(|a| ooxml_ns(a.namespace()) == OoxmlNs::Relationship)
                    .map(|a| a.value());
                if !is_kept(relationships, id) {
                    edits.remove(node.range());
                } else if node.attribute("state").is_some_and(|s| s != "visible") {
                    self.report.add(Finding::HiddenSheets, part);
                }
            }
            "definedName" => {
                if !is_self_contained_formula(node.text().unwrap_or_default()) {
                    edits.remove(node.range());
                } else if node.attribute("name") == Some("_xlnm.Print_Area") {
                    self.report.add(Finding::PrintArea, part);
                }
            }
            "cfRule" | "dataValidation" => {
                let is_foreign = node
                    .descendants()
                    .filter_map(|n| n.text())
                    .any(|f| !is_self_contained_formula(f));
                if is_foreign {
                    self.report.add(Finding::ExternalReference, part);
                    edits.remove(node.range());
                }
            }
            "oleObjects" => {
                self.report.add(Finding::EmbeddedObjectMissing, part);
                edits.remove(node.range());
            }
            "control" => {
                let id = node
                    .attributes()
                    .find(|a| ooxml_ns(a.namespace()) == OoxmlNs::Relationship)
                    .map(|a| a.value());
                if !is_kept(relationships, id) {
                    self.report.add(Finding::EmbeddedObjectMissing, part);
                    edits.remove(node.range());
                }
            }
            "comment" => self.report.add(Finding::Comments, part),
            "oddHeader" | "oddFooter" | "evenHeader" | "evenFooter" | "firstHeader"
            | "firstFooter" => {
                if let Some(code) = node.text().and_then(without_file_name_codes) {
                    self.report.add(Finding::FileNameField, part);
                    edits.replace(node.range(), rebuilt_text_element(node, &code));
                }
            }
            _ => {}
        }
    }

    /// Replaces a formula with the result saved in the cell. LibreOffice would recalculate
    /// volatile functions, and external references could not be resolved anyway.
    fn freeze_cell(
        &mut self,
        part: &str,
        cell: Node<'_, '_>,
        formula: Node<'_, '_>,
        edits: &mut XmlEdits<'_>,
    ) {
        let value = element_child(cell, "v");
        let is_empty_text = matches!(cell.attribute("t"), Some("str"));
        if value.is_some_and(|v| is_empty_text || has_text(v)) {
            self.report.add(Finding::SavedValues, part);
            edits.remove(formula.range());
            return;
        }
        // Generators such as openpyxl leave the calculation to the application that opens the
        // file. That is safe for a formula that only uses this workbook.
        let is_plain = matches!(formula.attribute("t"), None | Some("normal"));
        if !is_plain || !is_self_contained_formula(formula.text().unwrap_or_default()) {
            self.report.add(Finding::FormulaValueMissing, part);
            edits.remove(formula.range());
        }
    }
}

/// Finds the preferred branch of the `mc:AlternateContent` around a lost picture when its
/// fallback branch still has a usable one.
fn replaceable_choice<'a, 'i>(
    node: Node<'a, 'i>,
    relationships: &Relationships,
) -> Option<Node<'a, 'i>> {
    let choice = node.ancestors().find(|n| n.tag_name().name() == "Choice")?;
    let fallback = element_child(choice.parent_element()?, "Fallback")?;
    fallback
        .descendants()
        .filter(|n| matches!(n.tag_name().name(), "blip" | "imagedata"))
        .any(|n| {
            n.attributes()
                .any(|a| is_kept(relationships, Some(a.value())))
        })
        .then_some(choice)
}

fn is_kept(relationships: &Relationships, id: Option<&str>) -> bool {
    id.and_then(|id| relationships.get(id))
        .is_some_and(|(_, fate)| *fate == Fate::Kept)
}

fn looks_like_xml(raw: &[u8]) -> bool {
    raw.iter()
        .find(|b| !matches!(b, 0 | 0xEF | 0xBB | 0xBF | 0xFE | 0xFF) && !b.is_ascii_whitespace())
        == Some(&b'<')
}

/// `true` when a formula can be evaluated without another file, program, or address. Unusual
/// but harmless formulas may be refused; the reverse must not happen.
fn is_self_contained_formula(formula: &str) -> bool {
    const REFUSED: [&str; 11] = [
        "WEBSERVICE",
        "RTD(",
        "DDE(",
        "CALL(",
        "REGISTER",
        "SQL.REQUEST",
        "IMAGE(",
        "CUBE",
        "INFO(",
        "CELL(",
        "://",
    ];
    if formula.contains(['[', '|', '\\']) {
        return false;
    }
    let upper = formula.to_uppercase();
    REFUSED.iter().all(|name| !upper.contains(name))
}

/// Removes the `&F` (file name) and `&Z` (path) codes from a page header; `None` if it has none.
fn without_file_name_codes(code: &str) -> Option<String> {
    let mut out = String::with_capacity(code.len());
    let mut chars = code.chars();
    let mut changed = false;
    while let Some(c) = chars.next() {
        if c != '&' {
            out.push(c);
            continue;
        }
        match chars.next() {
            Some('F' | 'f' | 'Z' | 'z') => changed = true,
            Some(next) => out.extend(['&', next]),
            None => out.push('&'),
        }
    }
    changed.then_some(out)
}

fn rebuilt_text_element(node: Node<'_, '_>, text: &str) -> String {
    let name = node.tag_name().name();
    let prefix = node
        .tag_name()
        .namespace()
        .and_then(|uri| node.lookup_prefix(uri))
        .filter(|p| !p.is_empty())
        .map_or(String::new(), |p| format!("{p}:"));
    format!(
        "<{prefix}{name}>{}</{prefix}{name}>",
        escape_attribute(text)
    )
}

fn percent_decode(value: &str) -> Option<String> {
    let bytes = value.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut at = 0;
    while at < bytes.len() {
        if bytes[at] == b'%' {
            let hex = value.get(at + 1..at + 3)?;
            out.push(u8::from_str_radix(hex, 16).ok()?);
            at += 3;
        } else {
            out.push(bytes[at]);
            at += 1;
        }
    }
    String::from_utf8(out).ok()
}

// ---------------------------------------------------------------------------------------------
// ODT and ODS
// ---------------------------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum OdfNs {
    Office,
    Text,
    Table,
    Draw,
    Script,
    Form,
    Style,
    Svg,
    Config,
    Meta,
    Xlink,
    XForms,
    Other,
}

fn odf_ns(uri: Option<&str>) -> OdfNs {
    match uri.unwrap_or_default() {
        "urn:oasis:names:tc:opendocument:xmlns:office:1.0" => OdfNs::Office,
        "urn:oasis:names:tc:opendocument:xmlns:text:1.0" => OdfNs::Text,
        "urn:oasis:names:tc:opendocument:xmlns:table:1.0" => OdfNs::Table,
        "urn:oasis:names:tc:opendocument:xmlns:drawing:1.0" => OdfNs::Draw,
        "urn:oasis:names:tc:opendocument:xmlns:script:1.0" => OdfNs::Script,
        "urn:oasis:names:tc:opendocument:xmlns:form:1.0" => OdfNs::Form,
        "urn:oasis:names:tc:opendocument:xmlns:style:1.0" => OdfNs::Style,
        "urn:oasis:names:tc:opendocument:xmlns:svg-compatible:1.0" => OdfNs::Svg,
        "urn:oasis:names:tc:opendocument:xmlns:config:1.0" => OdfNs::Config,
        "urn:oasis:names:tc:opendocument:xmlns:meta:1.0" => OdfNs::Meta,
        "http://www.w3.org/1999/xlink" => OdfNs::Xlink,
        "http://www.w3.org/2002/xforms" => OdfNs::XForms,
        _ => OdfNs::Other,
    }
}

fn odf_attribute<'a>(node: Node<'a, '_>, ns: OdfNs, name: &str) -> Option<&'a str> {
    node.attributes()
        .find(|a| a.name() == name && odf_ns(a.namespace()) == ns)
        .map(|a| a.value())
}

/// Where an `xlink:href` in an OpenDocument part leads.
enum OdfTarget {
    /// Kept in the rebuilt package, or an anchor inside the document.
    Inside,
    /// An image or object that is in the package but was refused.
    Refused,
    Missing,
    Outside,
}

struct OdfCleaner<'a> {
    archive: SafeZipArchive,
    format: SourceFormat,
    limits: &'a SecurityLimits,
    report: &'a mut Report,
    /// Directories of the document and its embedded sub-documents (`""`, `"Object 1/"`, ...).
    pending: VecDeque<String>,
    visited: HashSet<String>,
    /// Package entries with their media type.
    entries: BTreeMap<String, (String, Vec<u8>)>,
    version: String,
}

impl<'a> OdfCleaner<'a> {
    fn new(
        bytes: &[u8],
        format: SourceFormat,
        limits: &'a SecurityLimits,
        report: &'a mut Report,
    ) -> Result<Self> {
        let archive =
            SafeZipArchive::from_bytes(bytes, limits, ZipEntryPolicy::AllowSubdirectories)?;
        let is_encrypted = archive
            .get_bytes("META-INF/manifest.xml")
            .is_some_and(|m| m.windows(15).any(|w| w == b"encryption-data"));
        if is_encrypted {
            return Err(ConvertError::EncryptedDocument);
        }
        let has_macros = archive.entry_names().iter().any(|name| {
            (name.starts_with("Basic/") && !name.ends_with("-lc.xml") && !name.ends_with("-lb.xml"))
                || name.starts_with("Scripts/")
        });
        if has_macros {
            report.add(Finding::Macros, "Basic");
        }
        Ok(Self {
            archive,
            format,
            limits,
            report,
            pending: VecDeque::from([String::new()]),
            visited: HashSet::from([String::new()]),
            entries: BTreeMap::new(),
            version: "1.2".to_string(),
        })
    }

    fn rebuild(mut self) -> Result<Vec<u8>> {
        while let Some(dir) = self.pending.pop_front() {
            let mut media_type = None;
            for name in ["content.xml", "styles.xml", "meta.xml", "settings.xml"] {
                let part = format!("{dir}{name}");
                let Some(raw) = self.archive.get_bytes(&part) else {
                    if name == "content.xml" {
                        return Err(invalid(&part, "part is missing"));
                    }
                    continue;
                };
                let text = decode_xml(raw, &part, self.limits)?;
                let doc = parse_xml(&text, &part, self.limits)?;
                if name == "content.xml" {
                    media_type = Some(odf_media_type(&doc));
                    if dir.is_empty() {
                        self.read_version(&doc);
                    }
                }
                let cleaned = self.clean_xml(&dir, &part, &text, &doc)?;
                self.entries
                    .insert(part, ("text/xml".to_string(), with_declaration(&cleaned)));
            }
            if let Some(media_type) = media_type
                && !dir.is_empty()
            {
                self.entries
                    .insert(dir, (media_type.to_string(), Vec::new()));
            }
        }
        self.write()
    }

    fn read_version(&mut self, doc: &XmlDoc<'_>) {
        let version = odf_attribute(doc.root_element(), OdfNs::Office, "version")
            .filter(|v| v.len() <= 8 && v.bytes().all(|b| b.is_ascii_digit() || b == b'.'));
        if let Some(version) = version {
            self.version = version.to_string();
        }
    }

    fn write(self) -> Result<Vec<u8>> {
        let media_type = if self.format == SourceFormat::Ods {
            "application/vnd.oasis.opendocument.spreadsheet"
        } else {
            "application/vnd.oasis.opendocument.text"
        };
        let mut manifest = format!(
            "<manifest:manifest xmlns:manifest=\"urn:oasis:names:tc:opendocument:xmlns:manifest:1.0\" manifest:version=\"{0}\">\
             <manifest:file-entry manifest:full-path=\"/\" manifest:version=\"{0}\" manifest:media-type=\"{media_type}\"/>",
            self.version
        );
        for (name, (media_type, _)) in &self.entries {
            manifest.push_str(&format!(
                "<manifest:file-entry manifest:full-path=\"{}\" manifest:media-type=\"{}\"/>",
                escape_attribute(name),
                escape_attribute(media_type)
            ));
        }
        manifest.push_str("</manifest:manifest>");

        let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
        let compressed = zip::write::SimpleFileOptions::default();
        // The specification requires this entry to be first and uncompressed.
        let stored = compressed.compression_method(zip::CompressionMethod::Stored);
        zip.start_file("mimetype", stored).map_err(zip_error)?;
        zip.write_all(media_type.as_bytes()).map_err(zip_error)?;
        let manifest = with_declaration(&manifest);
        let entries = self
            .entries
            .iter()
            .filter(|(name, _)| !name.ends_with('/'))
            .map(|(name, (_, bytes))| (name.as_str(), bytes.as_slice()))
            .chain(std::iter::once((
                "META-INF/manifest.xml",
                manifest.as_slice(),
            )));
        for (name, bytes) in entries {
            zip.start_file(name, compressed).map_err(zip_error)?;
            zip.write_all(bytes).map_err(zip_error)?;
        }
        Ok(zip.finish().map_err(zip_error)?.into_inner())
    }

    /// Decides whether a reference may stay and pulls its target into the rebuilt package.
    fn follow(&mut self, dir: &str, href: &str) -> Result<OdfTarget> {
        let href = href.trim();
        if href.is_empty() || href.starts_with('#') {
            return Ok(OdfTarget::Inside);
        }
        let Some(target) = resolve_reference(dir, href.split('#').next().unwrap_or_default())
        else {
            return Ok(OdfTarget::Outside);
        };
        let target = if self.archive.contains(&target) {
            target
        } else {
            percent_decode(&target).unwrap_or(target)
        };
        let as_dir = if target.is_empty() {
            String::new()
        } else {
            format!("{target}/")
        };
        // Charts refer to the document that contains them as "..".
        if self.archive.contains(&format!("{as_dir}content.xml")) {
            if self.visited.insert(as_dir.clone()) {
                self.pending.push_back(as_dir);
            }
            return Ok(OdfTarget::Inside);
        }
        if self.entries.contains_key(&target) {
            return Ok(OdfTarget::Inside);
        }
        let Some(raw) = self.archive.get_bytes(&target) else {
            return Ok(OdfTarget::Missing);
        };
        if target.starts_with("Fonts/") {
            let entry = ("application/x-font-ttf".to_string(), raw.to_vec());
            self.entries.insert(target, entry);
            return Ok(OdfTarget::Inside);
        }
        match clean_image(raw, self.limits)? {
            Some((kind, bytes)) => {
                self.entries
                    .insert(target, (kind.media_type().to_string(), bytes));
                Ok(OdfTarget::Inside)
            }
            None => Ok(OdfTarget::Refused),
        }
    }

    fn clean_xml(&mut self, dir: &str, part: &str, text: &str, doc: &XmlDoc<'_>) -> Result<String> {
        let mut edits = XmlEdits::new(text);
        let hidden_styles = hidden_table_styles(doc);
        for node in doc.descendants().filter(Node::is_element) {
            let name = node.tag_name().name();
            let ns = odf_ns(node.tag_name().namespace());
            match (ns, name) {
                (OdfNs::Office, "scripts" | "event-listeners" | "script") | (OdfNs::Script, _) => {
                    if ns == OdfNs::Script || node.has_children() {
                        self.report.add(Finding::ActiveContent, part);
                    }
                    edits.remove(node.range());
                    continue;
                }
                (_, "event-listener") | (OdfNs::XForms, "model") | (OdfNs::Text, "script") => {
                    self.report.add(Finding::ActiveContent, part);
                    edits.remove(node.range());
                    continue;
                }
                (OdfNs::Text, "dde-connection-decls")
                | (OdfNs::Table, "dde-links" | "cell-range-source")
                | (OdfNs::Office, "dde-source") => {
                    self.report.add(Finding::ExternalReference, part);
                    edits.remove(node.range());
                    continue;
                }
                (OdfNs::Text, "section-source") | (OdfNs::Table, "table-source") => {
                    let has_saved_copy = node.parent_element().is_some_and(|section| {
                        has_text(section)
                            || section
                                .descendants()
                                .any(|n| n.tag_name().name() == "image")
                    });
                    self.report.add(
                        if has_saved_copy {
                            Finding::ExternalReference
                        } else {
                            Finding::LinkedContentMissing
                        },
                        part,
                    );
                    edits.remove(node.range());
                    continue;
                }
                (
                    OdfNs::Table,
                    "database-source-query"
                    | "database-source-sql"
                    | "database-source-table"
                    | "data-pilot-tables"
                    | "consolidation",
                )
                | (OdfNs::Meta, "template" | "auto-reload" | "hyperlink-behaviour")
                | (OdfNs::Form, "connection-resource") => {
                    edits.remove(node.range());
                    continue;
                }
                (OdfNs::Text, field) if is_volatile_odf_field(node, field) => {
                    self.freeze_field(part, node, &mut edits);
                }
                (OdfNs::Draw, "object-ole" | "object" | "applet" | "plugin" | "floating-frame") => {
                    let is_document = name == "object" && self.is_safe_reference(dir, node)?;
                    if !is_document {
                        self.judge_object(dir, part, node)?;
                        edits.remove(node.range());
                        continue;
                    }
                }
                (OdfNs::Draw, "image" | "fill-image")
                | (OdfNs::Style, "background-image")
                | (OdfNs::Text, "list-level-style-image") => {
                    if !self.keep_image(dir, part, node)? {
                        edits.remove(node.range());
                        continue;
                    }
                }
                (OdfNs::Svg, "font-face-uri") => {
                    if !self.is_safe_reference(dir, node)? {
                        self.report.add(Finding::ExternalReference, part);
                        // The surrounding `svg:font-face-src` must not be empty.
                        let source = node.parent_element().unwrap_or(node);
                        edits.remove(source.range());
                        continue;
                    }
                }
                (OdfNs::Config, "config-item") => {
                    let item = odf_attribute(node, OdfNs::Config, "name").unwrap_or_default();
                    if item.starts_with("Printer")
                        || item.starts_with("CurrentDatabase")
                        || item == "LinkUpdateMode"
                    {
                        edits.remove(node.range());
                    }
                }
                (OdfNs::Table, "table") => {
                    let is_hidden = odf_attribute(node, OdfNs::Table, "display") == Some("false")
                        || odf_attribute(node, OdfNs::Table, "style-name")
                            .is_some_and(|s| hidden_styles.contains(s));
                    if is_hidden && self.format == SourceFormat::Ods {
                        self.report.add(Finding::HiddenSheets, part);
                    }
                    if odf_attribute(node, OdfNs::Table, "print-ranges").is_some() {
                        self.report.add(Finding::PrintArea, part);
                    }
                }
                (OdfNs::Table, "table-cell" | "covered-table-cell") => {
                    self.freeze_cell(part, node, &mut edits);
                }
                (OdfNs::Office, "annotation") => self.report.add(Finding::Comments, part),
                _ => {}
            }
            self.clean_references(dir, part, node, &mut edits)?;
        }
        Ok(edits.apply())
    }

    /// Removes references that leave the package from elements without a rule of their own.
    fn clean_references(
        &mut self,
        dir: &str,
        part: &str,
        node: Node<'_, '_>,
        edits: &mut XmlEdits<'_>,
    ) -> Result<()> {
        for attribute in node.attributes() {
            let is_reference = attribute.name() == "href" || attribute.name() == "image-data";
            if !is_reference || attribute.value().is_empty() {
                continue;
            }
            let is_link = matches!(node.tag_name().name(), "a" | "area" | "button" | "form");
            let is_allowed = if is_link {
                is_plain_hyperlink(attribute.value())
            } else {
                matches!(self.follow(dir, attribute.value())?, OdfTarget::Inside)
            };
            if !is_allowed {
                self.report.add(Finding::ExternalReference, part);
                edits.remove(attribute.range());
            }
        }
        Ok(())
    }

    fn is_safe_reference(&mut self, dir: &str, node: Node<'_, '_>) -> Result<bool> {
        match odf_attribute(node, OdfNs::Xlink, "href") {
            Some(href) => Ok(matches!(self.follow(dir, href)?, OdfTarget::Inside)),
            // An object without a reference carries its content inline.
            None => Ok(node.has_children()),
        }
    }

    /// Decides about an image element and reports why it has to go.
    fn keep_image(&mut self, dir: &str, part: &str, node: Node<'_, '_>) -> Result<bool> {
        let target = match odf_attribute(node, OdfNs::Xlink, "href").filter(|h| !h.is_empty()) {
            Some(href) => self.follow(dir, href)?,
            None => match element_child(node, "binary-data") {
                Some(data) if is_safe_inline_image(data.text().unwrap_or_default()) => {
                    OdfTarget::Inside
                }
                Some(_) => OdfTarget::Refused,
                // `style:background-image` without a source means "no image".
                None => return Ok(true),
            },
        };
        let finding = match target {
            OdfTarget::Inside => return Ok(true),
            // Preview images of removed objects are judged with the object.
            _ if self.has_other_picture(dir, node)? => {
                if matches!(target, OdfTarget::Outside) {
                    self.report.add(Finding::ExternalReference, part);
                }
                return Ok(false);
            }
            OdfTarget::Refused => Finding::ImageUnsupported,
            OdfTarget::Missing => Finding::ImageMissing,
            OdfTarget::Outside => Finding::LinkedContentMissing,
        };
        self.report.add(finding, part);
        Ok(false)
    }

    /// A `draw:frame` lists alternative representations of the same content.
    fn has_other_picture(&mut self, dir: &str, node: Node<'_, '_>) -> Result<bool> {
        let Some(frame) = node
            .parent_element()
            .filter(|p| p.tag_name().name() == "frame")
        else {
            return Ok(false);
        };
        for other in frame.children().filter(|c| c.is_element() && *c != node) {
            if matches!(other.tag_name().name(), "image" | "object")
                && self.is_safe_reference(dir, other)?
            {
                return Ok(true);
            }
        }
        Ok(false)
    }

    fn judge_object(&mut self, dir: &str, part: &str, node: Node<'_, '_>) -> Result<()> {
        let has_preview = self.has_other_picture(dir, node)?;
        let finding = match node.tag_name().name() {
            "object" | "object-ole" if has_preview => Finding::EmbeddedObject,
            "object" | "object-ole" => Finding::EmbeddedObjectMissing,
            _ if has_preview => Finding::ActiveContent,
            _ => Finding::LinkedContentMissing,
        };
        self.report.add(finding, part);
        Ok(())
    }

    fn freeze_field(&mut self, part: &str, node: Node<'_, '_>, edits: &mut XmlEdits<'_>) {
        let name = node.tag_name().name();
        if matches!(name, "dde-connection" | "execute-macro") || name.starts_with("database-") {
            self.report.add(
                if name == "execute-macro" {
                    Finding::ActiveContent
                } else {
                    Finding::ExternalReference
                },
                part,
            );
        }
        // Calc never saves the file name into page headers and writes "???" instead.
        let is_placeholder = node
            .text()
            .is_none_or(|t| t.trim().is_empty() || t.trim() == "???");
        if name == "file-name" && is_placeholder {
            self.report.add(Finding::FileNameField, part);
            edits.remove(node.range());
        } else if has_text(node) {
            self.report.add(Finding::SavedValues, part);
            edits.unwrap(node);
        }
    }

    /// See [`OoxmlCleaner::freeze_cell`].
    fn freeze_cell(&mut self, part: &str, cell: Node<'_, '_>, edits: &mut XmlEdits<'_>) {
        let Some(formula) = cell
            .attributes()
            .find(|a| a.name() == "formula" && odf_ns(a.namespace()) == OdfNs::Table)
        else {
            return;
        };
        let has_value = [
            "value",
            "string-value",
            "boolean-value",
            "date-value",
            "time-value",
        ]
        .iter()
        .any(|name| odf_attribute(cell, OdfNs::Office, name).is_some())
            || has_text(cell);
        if has_value {
            self.report.add(Finding::SavedValues, part);
            edits.remove(formula.range());
        } else {
            // A type declaration alone is not a value. Do not recalculate an
            // unsaved OpenFormula expression without a verifiable cell result.
            self.report.add(Finding::FormulaValueMissing, part);
            edits.remove(formula.range());
        }
    }
}

fn odf_media_type(doc: &XmlDoc<'_>) -> &'static str {
    let root = doc.root_element();
    if root.tag_name().name() == "math" {
        return "application/vnd.oasis.opendocument.formula";
    }
    let body = element_child(root, "body").and_then(|b| b.first_element_child());
    match body.map(|b| b.tag_name().name()) {
        Some("chart") => "application/vnd.oasis.opendocument.chart",
        Some("spreadsheet") => "application/vnd.oasis.opendocument.spreadsheet",
        Some("drawing") => "application/vnd.oasis.opendocument.graphics",
        Some("presentation") => "application/vnd.oasis.opendocument.presentation",
        _ => "application/vnd.oasis.opendocument.text",
    }
}

fn hidden_table_styles<'a>(doc: &'a XmlDoc<'_>) -> HashSet<&'a str> {
    doc.descendants()
        .filter(|n| {
            n.tag_name().name() == "table-properties"
                && odf_attribute(*n, OdfNs::Table, "display") == Some("false")
        })
        .filter_map(|n| n.parent_element())
        .filter_map(|style| {
            style
                .attributes()
                .find(|a| a.name() == "name" && odf_ns(a.namespace()) == OdfNs::Style)
                .map(|a| a.value())
        })
        .collect()
}

/// Fields that LibreOffice refreshes from the clock, the staging file, or the (empty) user
/// profile when it opens the document, plus the ones that read other sources.
fn is_volatile_odf_field(node: Node<'_, '_>, name: &str) -> bool {
    let is_fixed = odf_attribute(node, OdfNs::Text, "fixed") == Some("true");
    match name {
        "date" | "time" | "author-name" | "author-initials" => !is_fixed,
        "file-name" | "template-name" | "dde-connection" | "execute-macro" | "editing-duration"
        | "editing-cycles" => true,
        _ => {
            name.starts_with("sender-")
                || name.starts_with("database-")
                || name.starts_with("print-")
                || name.starts_with("creation-")
                || name.starts_with("modification-")
        }
    }
}

fn is_safe_inline_image(base64: &str) -> bool {
    let compact: Vec<u8> = base64
        .bytes()
        .filter(|b| !b.is_ascii_whitespace())
        .take(1024)
        .collect();
    let whole = compact.len() / 4 * 4;
    base64::engine::general_purpose::STANDARD
        .decode(&compact[..whole])
        .ok()
        .and_then(|head| sniff_image(&head))
        .is_some_and(|kind| kind != ImageKind::Svg)
}

// ---------------------------------------------------------------------------------------------
// DOC and XLS
// ---------------------------------------------------------------------------------------------

type Ole2File = cfb::CompoundFile<Cursor<Vec<u8>>>;

fn open_ole2(bytes: &[u8]) -> Result<Ole2File> {
    cfb::CompoundFile::open(Cursor::new(bytes.to_vec())).map_err(|_| damaged("container"))
}

fn damaged(what: &str) -> ConvertError {
    ConvertError::InvalidDocument(format!("the file is damaged or incomplete ({what})"))
}

fn read_stream(file: &mut Ole2File, path: &str) -> Result<Option<Vec<u8>>> {
    if !file.is_stream(path) {
        return Ok(None);
    }
    let mut data = Vec::new();
    file.open_stream(path)
        .and_then(|mut stream| stream.read_to_end(&mut data))
        .map_err(|_| damaged("stream"))?;
    Ok(Some(data))
}

/// Writes back a stream whose length has not changed, so the container layout stays the same.
fn write_stream(file: &mut Ole2File, path: &str, data: &[u8]) -> Result<()> {
    file.open_stream(path)
        .and_then(|mut stream| {
            stream.seek(SeekFrom::Start(0))?;
            stream.write_all(data)?;
            stream.flush()
        })
        .map_err(|_| damaged("stream"))
}

fn finish_ole2(mut file: Ole2File) -> Result<Vec<u8>> {
    file.flush().map_err(|_| damaged("container"))?;
    Ok(file.into_inner().into_inner())
}

fn u16_at(data: &[u8], at: usize) -> Option<u16> {
    let bytes = data.get(at..at.checked_add(2)?)?;
    Some(u16::from_le_bytes([bytes[0], bytes[1]]))
}

fn u32_at(data: &[u8], at: usize) -> Option<u32> {
    let bytes = data.get(at..at.checked_add(4)?)?;
    Some(u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]))
}

fn remove_storages(file: &mut Ole2File, paths: &[&str]) -> Result<bool> {
    let mut removed = false;
    for path in paths {
        if file.is_storage(path) {
            file.remove_storage_all(path)
                .map_err(|_| damaged("storage"))?;
            removed = true;
        }
    }
    Ok(removed)
}

/// Clears the "link to file" flag of shape pictures. In an OfficeArt property table the picture
/// name (0x0105, with complex data) is directly followed by its flags (0x0106).
fn unlink_pictures(data: &mut [u8]) -> usize {
    const FROM_FILE_OR_URL: u8 = 0x01 | 0x02 | 0x08;
    let mut count = 0;
    let mut at = 0;
    while at + 12 <= data.len() {
        let is_name = data[at] == 0x05 && matches!(data[at + 1], 0x81 | 0xC1);
        let is_flags = data[at + 6] == 0x06 && matches!(data[at + 7], 0x01 | 0x41);
        let has_small_value = data[at + 9..at + 12] == [0, 0, 0];
        if is_name && is_flags && has_small_value && data[at + 8] & FROM_FILE_OR_URL != 0 {
            data[at + 8] &= !FROM_FILE_OR_URL;
            count += 1;
        }
        at += 1;
    }
    count
}

/// Position of one character of a Word document in the `WordDocument` stream.
#[derive(Debug, Clone, Copy)]
struct CharAt {
    cp: u32,
    offset: usize,
    is_wide: bool,
}

/// One run of text (`PlcPcd` entry): characters from `cp` on are stored at `offset`.
struct Piece {
    cp: u32,
    len: u32,
    offset: usize,
    is_wide: bool,
}

fn clean_doc(bytes: &[u8], report: &mut Report) -> Result<Vec<u8>> {
    const F_ENCRYPTED: u16 = 0x0100;
    const F_WHICH_TABLE: u16 = 0x0200;
    const F_OBFUSCATED: u16 = 0x8000;
    const F_COMPLEX: u16 = 0x0004;
    /// Word 97 writes 0x00C1; its bidirectional build writes 0x00C0.
    const WORD_97: u16 = 0x00C0;

    let mut file = open_ole2(bytes)?;
    let mut text = read_stream(&mut file, "/WordDocument")?.ok_or_else(|| damaged("text"))?;
    let (Some(ident), Some(version), Some(flags)) =
        (u16_at(&text, 0), u16_at(&text, 2), u16_at(&text, 10))
    else {
        return Err(damaged("header"));
    };
    if !matches!(ident, 0xA5EC | 0xA5DC) {
        return Err(damaged("header"));
    }
    if flags & (F_ENCRYPTED | F_OBFUSCATED) != 0 {
        return Err(ConvertError::EncryptedDocument);
    }

    let mut changed = false;
    if remove_storages(&mut file, &["/Macros", "/_VBA_PROJECT_CUR"])? {
        report.add(Finding::Macros, "Macros");
        changed = true;
    }
    changed |= remove_linked_objects(&mut file, report)?;

    if version < WORD_97 {
        // Word 6/95 files keep their field list at positions that are not verified here, so
        // only documents without fields that would change on opening are accepted.
        let range = (u32_at(&text, 0x18), u32_at(&text, 0x1C));
        let (Some(start), Some(end)) = range else {
            return Err(damaged("header"));
        };
        if flags & F_COMPLEX != 0 || start > end || end as usize > text.len() {
            return Err(ConvertError::InvalidDocument(
                "this Word 6/95 file cannot be checked safely; save it as DOCX in Word or LibreOffice first"
                    .to_string(),
            ));
        }
        let whole = [Piece {
            cp: 0,
            len: end - start,
            offset: start as usize,
            is_wide: false,
        }];
        if !fields_to_freeze(&text, &whole, &[], report)?.is_empty() {
            return Err(ConvertError::InvalidDocument(
                "this Word 6/95 file contains fields that change when it is opened; save it as DOCX in Word or LibreOffice first"
                    .to_string(),
            ));
        }
    } else {
        let table_name = if flags & F_WHICH_TABLE == 0 {
            "/0Table"
        } else {
            "/1Table"
        };
        let mut table = read_stream(&mut file, table_name)?.ok_or_else(|| damaged("tables"))?;
        let pieces = word_pieces(&text, &table)?;
        let running_headers = running_header_ranges(&text);
        let frozen = fields_to_freeze(&text, &pieces, &running_headers, report)?;
        let starts: HashSet<u32> = frozen.iter().map(|f| f.markers[0].cp).collect();
        let linked = unlink_pictures(&mut table);
        let retyped = retype_fields(&text, &mut table, &starts, report);
        if !frozen.is_empty() || linked > 0 || retyped {
            for character in frozen.iter().flat_map(|f| &f.hidden) {
                text[character.offset] = b' ';
                if character.is_wide {
                    text[character.offset + 1] = 0;
                }
            }
            write_stream(&mut file, table_name, &table)?;
            write_stream(&mut file, "/WordDocument", &text)?;
            changed = true;
        }
        for _ in 0..linked {
            report.add(Finding::ExternalReference, "document");
        }
    }
    if let Some(mut data) = read_stream(&mut file, "/Data")? {
        let linked = unlink_pictures(&mut data);
        if linked > 0 {
            for _ in 0..linked {
                report.add(Finding::ExternalReference, "document");
            }
            write_stream(&mut file, "/Data", &data)?;
            changed = true;
        }
    }
    if changed {
        finish_ole2(file)
    } else {
        Ok(bytes.to_vec())
    }
}

/// Removes OLE objects that are links to other files; the picture on the page stays.
fn remove_linked_objects(file: &mut Ole2File, report: &mut Report) -> Result<bool> {
    const LINKED: u32 = 0x01;
    if !file.is_storage("/ObjectPool") {
        return Ok(false);
    }
    let objects: Vec<String> = file
        .read_storage("/ObjectPool")
        .map_err(|_| damaged("objects"))?
        .filter(|e| e.is_storage())
        .map(|e| format!("/ObjectPool/{}", e.name()))
        .collect();
    let mut changed = false;
    for object in objects {
        let header = read_stream(file, &format!("{object}/\u{1}Ole"))?;
        let is_link = header.is_some_and(|h| u32_at(&h, 4).is_some_and(|f| f & LINKED != 0));
        if is_link {
            changed |= remove_storages(file, &[object.as_str()])?;
            report.add(Finding::ExternalReference, "ObjectPool");
        }
    }
    Ok(changed)
}

/// Reads the piece table that maps character positions to stream offsets (MS-DOC 2.9.38).
fn word_pieces(text: &[u8], table: &[u8]) -> Result<Vec<Piece>> {
    const FC_CLX: usize = 0x01A2;
    const COMPRESSED: u32 = 0x4000_0000;
    let error = || damaged("text layout");
    let clx = table_range(text, table, FC_CLX).ok_or_else(error)?;

    let mut at = 0;
    while clx.get(at) == Some(&0x01) {
        let skipped = u16_at(clx, at + 1).ok_or_else(error)?;
        at += 3 + usize::from(skipped);
    }
    if clx.get(at) != Some(&0x02) {
        return Err(error());
    }
    let size = u32_at(clx, at + 1).ok_or_else(error)? as usize;
    let plc = clx
        .get(at + 5..)
        .and_then(|p| p.get(..size))
        .ok_or_else(error)?;
    let count = plc.len().saturating_sub(4) / 12;

    let mut pieces = Vec::with_capacity(count);
    let mut total = 0u64;
    for i in 0..count {
        let cp = u32_at(plc, 4 * i).ok_or_else(error)?;
        let end = u32_at(plc, 4 * (i + 1)).ok_or_else(error)?;
        let location = u32_at(plc, 4 * (count + 1) + 8 * i + 2).ok_or_else(error)?;
        let is_wide = location & COMPRESSED == 0;
        let offset = if is_wide {
            location as usize
        } else {
            (location & !COMPRESSED) as usize / 2
        };
        let len = end.checked_sub(cp).ok_or_else(error)?;
        let width = if is_wide { 2 } else { 1 };
        let fits = (len as usize)
            .checked_mul(width)
            .and_then(|bytes| bytes.checked_add(offset))
            .is_some_and(|end| end <= text.len());
        if !fits {
            return Err(error());
        }
        // Overlapping pieces could otherwise make a small file describe an enormous text.
        total += u64::from(len);
        if total > text.len() as u64 {
            return Err(error());
        }
        pieces.push(Piece {
            cp,
            len,
            offset,
            is_wide,
        });
    }
    Ok(pieces)
}

/// Resolves an (offset, length) pair of the file information block into the table stream.
fn table_range<'t>(text: &[u8], table: &'t [u8], fib_offset: usize) -> Option<&'t [u8]> {
    let start = u32_at(text, fib_offset)? as usize;
    let len = u32_at(text, fib_offset + 4)? as usize;
    table.get(start..start.checked_add(len)?)
}

/// Finds fields whose saved result must survive opening the file. In the returned fields,
/// `hidden` holds the instruction characters and `markers[0]` is the begin marker.
fn fields_to_freeze(
    text: &[u8],
    pieces: &[Piece],
    running_headers: &[Range<u32>],
    report: &mut Report,
) -> Result<Vec<OpenField<CharAt>>> {
    const BEGIN: u16 = 0x13;
    const SEPARATOR: u16 = 0x14;
    const END: u16 = 0x15;
    let mut open: Vec<OpenField<CharAt>> = Vec::new();
    let mut frozen = Vec::new();
    for piece in pieces {
        for i in 0..piece.len {
            let width = if piece.is_wide { 2 } else { 1 };
            let at = CharAt {
                cp: piece.cp.saturating_add(i),
                offset: piece.offset + i as usize * width,
                is_wide: piece.is_wide,
            };
            let unit = if piece.is_wide {
                u16_at(text, at.offset).unwrap_or_default()
            } else {
                u16::from(text[at.offset])
            };
            match unit {
                BEGIN => {
                    if open.len() >= MAX_FIELD_NESTING {
                        return Err(field_nesting_error());
                    }
                    open.push(OpenField::starting_at(at));
                }
                SEPARATOR => {
                    if let Some(field) = open.last_mut() {
                        field.in_result = true;
                    }
                }
                END => {
                    let Some(field) = open.pop() else { continue };
                    let is_running_header =
                        running_headers.iter().any(|range| range.contains(&at.cp));
                    if !keeps_own_content(&field.instruction)
                        && should_freeze(
                            &field.instruction,
                            field.has_result,
                            is_running_header,
                            "document",
                            report,
                        )
                    {
                        frozen.push(field);
                    }
                }
                _ if open.is_empty() => {}
                _ => {
                    let is_shown = open.iter().all(|f| f.in_result);
                    let is_content = unit > 0x20 || matches!(unit, 0x01 | 0x08);
                    for field in &mut open {
                        if !field.in_result && unit >= 0x20 {
                            field.hidden.push(at);
                        }
                        field.has_result |= is_shown && is_content;
                    }
                    if let Some(field) = open.last_mut().filter(|f| !f.in_result) {
                        // Keywords are ASCII; other characters only need to separate words.
                        let c = u8::try_from(unit).ok().filter(u8::is_ascii).unwrap_or(b'?');
                        field.instruction.push(char::from(c));
                    }
                }
            }
        }
    }
    // A field that never ends has no result to keep, so its instruction must not take effect.
    frozen.extend(
        open.into_iter()
            .filter(|f| classify_field(&f.instruction) == FieldKind::External),
    );
    Ok(frozen)
}

/// Fields that LibreOffice opens with their saved content, as links, lists, or objects.
fn keeps_own_content(instruction: &str) -> bool {
    let keyword = instruction.split_whitespace().next().unwrap_or_default();
    [
        "HYPERLINK",
        "TOC",
        "TOA",
        "INDEX",
        "EMBED",
        "SHAPE",
        "CONTROL",
    ]
    .iter()
    .any(|k| keyword.eq_ignore_ascii_case(k))
}

/// (field table position, character count of the story) in the file information block, in the
/// order in which the stories follow each other in the text.
const DOC_STORIES: [(usize, usize); 7] = [
    (0x011A, 0x4C),
    (0x012A, 0x50),
    (0x0122, 0x54),
    (0x0132, 0x5C),
    (0x021A, 0x60),
    (0x0262, 0x64),
    (0x0272, 0x68),
];

/// Character ranges of the headers and footers and of the text boxes inside them.
fn running_header_ranges(text: &[u8]) -> [Range<u32>; 2] {
    let mut start = 0u32;
    let ranges = DOC_STORIES.map(|(_, count_offset)| {
        let end = start.saturating_add(u32_at(text, count_offset).unwrap_or_default());
        std::mem::replace(&mut start, end)..end
    });
    let [_, _, headers, _, _, _, header_boxes] = ranges;
    [headers, header_boxes]
}

/// LibreOffice picks the field handler by the type code in the field tables, not by the text.
/// Of the codes that make it show the saved result, only `AUTOTEXTLIST` also keeps results
/// that contain further fields; for unknown codes it drops the result without a trace.
/// Returns whether a table was changed.
fn retype_fields(
    text: &[u8],
    table: &mut [u8],
    frozen: &HashSet<u32>,
    report: &mut Report,
) -> bool {
    const SHOW_SAVED_RESULT: u8 = 89;
    let mut changed = false;
    let mut story_start = 0u32;
    for (fib_offset, count_offset) in DOC_STORIES {
        let start = u32_at(text, fib_offset).unwrap_or_default() as usize;
        let len = u32_at(text, fib_offset + 4).unwrap_or_default() as usize;
        let count = len.saturating_sub(4) / 6;
        let is_inside = start.checked_add(len).is_some_and(|end| end <= table.len());
        for i in 0..if is_inside { count } else { 0 } {
            let Some(cp) = u32_at(table, start + 4 * i) else {
                break;
            };
            let entry = start + 4 * (count + 1) + 2 * i;
            if table[entry] & 0x1F != 0x13 {
                continue;
            }
            let code = table[entry + 1];
            let is_unknown = matches!(code, 0 | 1 | 96..);
            // RD, INCLUDE, DDE, DDEAUTO, IMPORT, LINK, INCLUDEPICTURE, INCLUDETEXT, DATABASE,
            // AUTOTEXT: such a code contradicts the harmless text of a field that is not frozen.
            let is_external = matches!(code, 12 | 36 | 45 | 46 | 55 | 56 | 67 | 68 | 78 | 79);
            let is_frozen = frozen.contains(&story_start.saturating_add(cp));
            if is_external && !is_frozen {
                report.add(Finding::ExternalReference, "document");
            }
            if (is_frozen || is_unknown || is_external) && code != SHOW_SAVED_RESULT {
                table[entry + 1] = SHOW_SAVED_RESULT;
                changed = true;
            }
        }
        story_start = story_start.saturating_add(u32_at(text, count_offset).unwrap_or_default());
    }
    changed
}

fn clean_xls(bytes: &[u8], report: &mut Report) -> Result<Vec<u8>> {
    let mut file = open_ole2(bytes)?;
    let mut changed = false;
    if remove_storages(&mut file, &["/_VBA_PROJECT_CUR"])? {
        report.add(Finding::Macros, "_VBA_PROJECT_CUR");
        changed = true;
    }
    let mut found = false;
    for name in ["/Workbook", "/Book"] {
        let Some(mut stream) = read_stream(&mut file, name)? else {
            continue;
        };
        let original = stream.clone();
        clean_biff(&mut stream, report)?;
        if stream != original {
            write_stream(&mut file, name, &stream)?;
            changed = true;
        }
        found = true;
    }
    if !found {
        return Err(damaged("workbook"));
    }
    if changed {
        finish_ole2(file)
    } else {
        Ok(bytes.to_vec())
    }
}

/// Record types of the Excel binary format that need attention (MS-XLS 2.3).
mod biff {
    pub const FORMULA: u16 = 0x0006;
    pub const EOF: u16 = 0x000A;
    pub const EXTERN_SHEET: u16 = 0x0017;
    pub const NAME: u16 = 0x0018;
    pub const NOTE: u16 = 0x001C;
    pub const FILE_PASS: u16 = 0x002F;
    pub const CONTINUE: u16 = 0x003C;
    pub const TABLE: u16 = 0x0236;
    pub const BOUND_SHEET: u16 = 0x0085;
    pub const SUP_BOOK: u16 = 0x01AE;
    pub const BLANK: u16 = 0x0201;
    pub const NUMBER: u16 = 0x0203;
    pub const LABEL: u16 = 0x0204;
    pub const BOOL_ERR: u16 = 0x0205;
    pub const STRING: u16 = 0x0207;
    pub const ARRAY: u16 = 0x0221;
    pub const SHARED_FORMULA: u16 = 0x04BC;
    pub const BOF: u16 = 0x0809;
    /// Not assigned to anything; readers skip records they do not know.
    pub const FILLER: u16 = 0x0FFF;
    pub const VERSION_8: u16 = 0x0600;
}

fn clean_biff(stream: &mut [u8], report: &mut Report) -> Result<()> {
    let error = || damaged("workbook");
    if u16_at(stream, 0) != Some(biff::BOF) {
        return Err(error());
    }
    let is_biff8 = u16_at(stream, 4) == Some(biff::VERSION_8);
    let mut substreams = HashSet::new();
    let mut sheets = Vec::new();
    let mut ended = false;
    let mut at = 0;
    while let (Some(kind), Some(len)) = (u16_at(stream, at), u16_at(stream, at + 2)) {
        let data = at + 4;
        let next = data + usize::from(len);
        if next > stream.len() || (kind == 0 && len == 0) {
            // Unused space after the last sheet; anything earlier means the file was cut off.
            if ended {
                break;
            }
            return Err(error());
        }
        ended = kind == biff::EOF;
        let body = data..next;
        match kind {
            biff::BOF => {
                substreams.insert(at);
            }
            biff::FILE_PASS => return Err(ConvertError::EncryptedDocument),
            biff::BOUND_SHEET => {
                let position = u32_at(stream, data).ok_or_else(error)?;
                let state = stream.get(data + 4).copied().unwrap_or_default();
                let sheet_type = stream.get(data + 5).copied().unwrap_or_default();
                sheets.push(position as usize);
                if sheet_type == 1 || sheet_type == 6 {
                    report.add(Finding::Macros, "Workbook");
                }
                if state & 0x03 != 0 {
                    report.add(Finding::HiddenSheets, "Workbook");
                }
            }
            biff::NOTE => report.add(Finding::Comments, "Workbook"),
            biff::NAME => {
                const BUILT_IN: u16 = 0x0020;
                let name_at = data + if is_biff8 { 15 } else { 14 };
                let is_built_in = u16_at(stream, data).is_some_and(|f| f & BUILT_IN != 0);
                if is_built_in && stream.get(name_at) == Some(&0x06) {
                    report.add(Finding::PrintArea, "Workbook");
                }
            }
            biff::SUP_BOOK if is_biff8 => blank_link_target(&mut stream[body], report),
            biff::EXTERN_SHEET if !is_biff8 => blank_legacy_link(&mut stream[body], report),
            biff::FORMULA => {
                if let Some(end) = freeze_biff_formula(stream, at, next) {
                    report.add(Finding::SavedValues, "Workbook");
                    at = end;
                    continue;
                }
            }
            _ => {}
        }
        at = next;
    }
    // Readers jump to sheets by position. A sheet outside the chain walked above was not checked.
    if !ended && at < stream.len() || sheets.iter().any(|s| !substreams.contains(s)) {
        return Err(error());
    }
    let linked = unlink_pictures(stream);
    for _ in 0..linked {
        report.add(Finding::ExternalReference, "Workbook");
    }
    Ok(())
}

/// Overwrites the path of an external workbook or DDE source in a BIFF8 `SupBook` record.
fn blank_link_target(body: &mut [u8], report: &mut Report) {
    const OWN_WORKBOOK: u16 = 0x0401;
    const ADD_IN_FUNCTIONS: u16 = 0x3A01;
    let Some(count) = u16_at(body, 2) else { return };
    if body.len() <= 4 || matches!(count, OWN_WORKBOOK | ADD_IN_FUNCTIONS) {
        return;
    }
    let is_wide = body.get(4).is_some_and(|flags| flags & 0x01 != 0);
    let width = if is_wide { 2 } else { 1 };
    for unit in body[5..].chunks_mut(width).take(usize::from(count)) {
        unit[0] = b'x';
        if let Some(high) = unit.get_mut(1) {
            *high = 0;
        }
    }
    report.add(Finding::ExternalReference, "Workbook");
}

/// The same for the single `ExternSheet` string of Excel 5.0/95 files.
fn blank_legacy_link(body: &mut [u8], report: &mut Report) {
    let Some((&mut count, name)) = body.split_first_mut() else {
        return;
    };
    // 0x02 to 0x04 and ":" mark sheets of this workbook and add-in functions.
    if name.first().is_none_or(|b| matches!(b, 0x02..=0x04 | b':')) {
        return;
    }
    name.iter_mut()
        .take(usize::from(count))
        .for_each(|b| *b = b'x');
    report.add(Finding::ExternalReference, "Workbook");
}

/// Replaces a formula record with a constant holding its saved result, and pads the space it
/// occupied, so that all file positions stay valid. Returns where the replaced records end.
fn freeze_biff_formula(stream: &mut [u8], at: usize, next: usize) -> Option<usize> {
    let data = at + 4;
    let body = stream.get(data..next).filter(|b| b.len() >= 22)?;
    let cell: [u8; 6] = body[..6].try_into().ok()?;
    let result: [u8; 8] = body[6..14].try_into().ok()?;

    let mut end = next;
    let mut constant = cell.to_vec();
    let kind = if result[6..] != [0xFF, 0xFF] {
        constant.extend_from_slice(&result);
        biff::NUMBER
    } else {
        match result[0] {
            0 => {
                // The text follows in its own record, after an optional shared formula.
                loop {
                    let (kind, len) = (u16_at(stream, end)?, u16_at(stream, end + 2)?);
                    let text = end + 4..end + 4 + usize::from(len);
                    end = text.end;
                    match kind {
                        biff::STRING => {
                            constant.extend_from_slice(stream.get(text)?);
                            if u16_at(stream, end) == Some(biff::CONTINUE) {
                                return None;
                            }
                            break;
                        }
                        biff::SHARED_FORMULA | biff::ARRAY | biff::TABLE => {}
                        _ => return None,
                    }
                }
                biff::LABEL
            }
            1 => {
                constant.extend_from_slice(&[result[2], 0]);
                biff::BOOL_ERR
            }
            2 => {
                constant.extend_from_slice(&[result[2], 1]);
                biff::BOOL_ERR
            }
            _ => biff::BLANK,
        }
    };
    // The formula expression of a numeric or logical result may be shared by the next record.
    while let Some(biff::SHARED_FORMULA | biff::ARRAY | biff::TABLE) = u16_at(stream, end) {
        end += 4 + usize::from(u16_at(stream, end + 2)?);
    }
    let region = stream.get_mut(at..end)?;
    let used = 4 + constant.len();
    let mut rest = region.len().checked_sub(used)?;
    if (1..4).contains(&rest) {
        return None;
    }
    let len = u16::try_from(constant.len()).ok()?;
    region[..2].copy_from_slice(&kind.to_le_bytes());
    region[2..4].copy_from_slice(&len.to_le_bytes());
    region[4..used].copy_from_slice(&constant);
    let mut fill_at = used;
    while rest > 0 {
        // Records are limited to 8224 bytes; never leave a remainder too small for a header.
        const MAX_BODY: usize = 8224;
        let mut body = (rest - 4).min(MAX_BODY);
        if (1..4).contains(&(rest - 4 - body)) {
            body -= 4;
        }
        region[fill_at..fill_at + 2].copy_from_slice(&biff::FILLER.to_le_bytes());
        region[fill_at + 2..fill_at + 4].copy_from_slice(&u16::try_from(body).ok()?.to_le_bytes());
        region[fill_at + 4..fill_at + 4 + body].fill(0);
        fill_at += 4 + body;
        rest -= 4 + body;
    }
    Some(end)
}

#[cfg(test)]
mod tests {
    use super::*;

    const W: &str = "xmlns:w=\"http://schemas.openxmlformats.org/wordprocessingml/2006/main\" \
        xmlns:r=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships\" \
        xmlns:a=\"http://schemas.openxmlformats.org/drawingml/2006/main\" \
        xmlns:v=\"urn:schemas-microsoft-com:vml\" \
        xmlns:o=\"urn:schemas-microsoft-com:office:office\" \
        xmlns:mc=\"http://schemas.openxmlformats.org/markup-compatibility/2006\"";
    const REL: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";

    fn zip_of(entries: &[(&str, &[u8])]) -> Vec<u8> {
        let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
        for (name, bytes) in entries {
            zip.start_file(*name, zip::write::SimpleFileOptions::default())
                .unwrap();
            zip.write_all(bytes).unwrap();
        }
        zip.finish().unwrap().into_inner()
    }

    fn png() -> Vec<u8> {
        let mut out = Cursor::new(Vec::new());
        image::RgbaImage::new(2, 2)
            .write_to(&mut out, image::ImageFormat::Png)
            .unwrap();
        out.into_inner()
    }

    fn rels(entries: &[(&str, &str, &str, bool)]) -> String {
        let items: String = entries
            .iter()
            .map(|(id, kind, target, external)| {
                format!(
                    "<Relationship Id=\"{id}\" Type=\"{REL}/{kind}\" Target=\"{target}\"{}/>",
                    if *external {
                        " TargetMode=\"External\""
                    } else {
                        ""
                    }
                )
            })
            .collect();
        format!(
            "<Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\">{items}</Relationships>"
        )
    }

    fn docx_with(body: &str, document_rels: &str, extra: &[(&str, &[u8])]) -> Vec<u8> {
        let document = format!("<w:document {W}><w:body>{body}</w:body></w:document>");
        let root = rels(&[("rId1", "officeDocument", "word/document.xml", false)]);
        let types = "<Types xmlns=\"http://schemas.openxmlformats.org/package/2006/content-types\">\
            <Override PartName=\"/word/document.xml\" ContentType=\"application/vnd.ms-word.document.macroEnabled.main+xml\"/></Types>";
        let mut entries: Vec<(&str, &[u8])> = vec![
            ("[Content_Types].xml", types.as_bytes()),
            ("_rels/.rels", root.as_bytes()),
            ("word/document.xml", document.as_bytes()),
            ("word/_rels/document.xml.rels", document_rels.as_bytes()),
        ];
        entries.extend_from_slice(extra);
        zip_of(&entries)
    }

    fn xlsx_with(workbook: &str, sheet: &str) -> Vec<u8> {
        const S: &str = "http://schemas.openxmlformats.org/spreadsheetml/2006/main";
        let workbook = format!("<workbook xmlns=\"{S}\" xmlns:r=\"{REL}\">{workbook}</workbook>");
        let sheet = format!("<worksheet xmlns=\"{S}\" xmlns:r=\"{REL}\">{sheet}</worksheet>");
        zip_of(&[
            ("[Content_Types].xml", b"<Types/>"),
            (
                "_rels/.rels",
                rels(&[("r1", "officeDocument", "xl/workbook.xml", false)]).as_bytes(),
            ),
            ("xl/workbook.xml", workbook.as_bytes()),
            (
                "xl/_rels/workbook.xml.rels",
                rels(&[
                    ("s1", "worksheet", "worksheets/sheet1.xml", false),
                    ("s2", "xlMacrosheet", "macrosheets/sheet2.xml", false),
                ])
                .as_bytes(),
            ),
            ("xl/worksheets/sheet1.xml", sheet.as_bytes()),
            ("xl/macrosheets/sheet2.xml", b"<macrosheet/>"),
        ])
    }

    fn odt_with(body: &str, extra: &[(&str, &[u8])]) -> Vec<u8> {
        let content = odf_content(&format!("<office:text>{body}</office:text>"));
        let mut entries: Vec<(&str, &[u8])> = vec![
            ("mimetype", b"application/vnd.oasis.opendocument.text"),
            ("content.xml", content.as_bytes()),
        ];
        entries.extend_from_slice(extra);
        zip_of(&entries)
    }

    fn odf_content(body: &str) -> String {
        format!(
            "<office:document-content office:version=\"1.3\" \
             xmlns:office=\"urn:oasis:names:tc:opendocument:xmlns:office:1.0\" \
             xmlns:text=\"urn:oasis:names:tc:opendocument:xmlns:text:1.0\" \
             xmlns:table=\"urn:oasis:names:tc:opendocument:xmlns:table:1.0\" \
             xmlns:draw=\"urn:oasis:names:tc:opendocument:xmlns:drawing:1.0\" \
             xmlns:script=\"urn:oasis:names:tc:opendocument:xmlns:script:1.0\" \
             xmlns:xlink=\"http://www.w3.org/1999/xlink\">\
             <office:body>{body}</office:body></office:document-content>"
        )
    }

    struct Prepared {
        bytes: Vec<u8>,
        archive: SafeZipArchive,
        diagnostics: Vec<Diagnostic>,
    }

    impl Prepared {
        fn part(&self, name: &str) -> &str {
            std::str::from_utf8(self.archive.get_bytes(name).unwrap()).unwrap()
        }

        fn severity(&self, code: &str) -> Option<DiagnosticSeverity> {
            self.diagnostics
                .iter()
                .find(|d| d.code == code)
                .map(|d| d.severity)
        }

        fn errors(&self) -> Vec<&str> {
            self.diagnostics
                .iter()
                .filter(|d| d.severity == DiagnosticSeverity::Error)
                .map(|d| d.code.as_str())
                .collect()
        }
    }

    fn prepare(bytes: &[u8], format: SourceFormat) -> Result<Prepared> {
        let limits = SecurityLimits::default();
        let mut diagnostics = DiagnosticCollector::default();
        let bytes = prepare_for_local_renderer(bytes, format, &limits, &mut diagnostics)?;
        let archive =
            SafeZipArchive::from_bytes(&bytes, &limits, ZipEntryPolicy::AllowSubdirectories)?;
        Ok(Prepared {
            bytes,
            archive,
            diagnostics: diagnostics.into_vec(),
        })
    }

    fn field(instruction: &str, result: &str) -> String {
        format!(
            "<w:r><w:fldChar w:fldCharType=\"begin\"/></w:r>\
             <w:r><w:instrText>{instruction}</w:instrText></w:r>\
             <w:r><w:fldChar w:fldCharType=\"separate\"/></w:r>\
             <w:r><w:t>{result}</w:t></w:r><w:r><w:fldChar w:fldCharType=\"end\"/></w:r>"
        )
    }

    #[test]
    fn docx_keeps_text_and_pictures_and_loses_every_active_or_external_part() {
        let body = "<w:p><w:r><w:t>Şüpheli İĞÜÖÇ ığüşöç &amp; &lt;ek&gt;</w:t></w:r></w:p>\
            <w:p><w:hyperlink r:id=\"web\"><w:r><w:t>site</w:t></w:r></w:hyperlink>\
            <w:hyperlink r:id=\"file\"><w:r><w:t>dosya</w:t></w:r></w:hyperlink></w:p>\
            <w:p><w:r><w:object><v:shape><v:imagedata r:id=\"img\" o:href=\"file:///c:/x.emf\"/></v:shape>\
            <o:OLEObject r:id=\"ole\" ProgID=\"Excel.Sheet.12\"/></w:object></w:r></w:p>";
        let document_rels = rels(&[
            (
                "web",
                "hyperlink",
                "https://example.invalid/?a=1&amp;b=2",
                true,
            ),
            ("file", "hyperlink", "file:///C:/ozel/dosya.docx", true),
            ("img", "image", "MEDIA/image1.png", false),
            ("ole", "oleObject", "embeddings/oleObject1.bin", false),
            ("vba", "vbaProject", "vbaProject.bin", false),
            ("set", "settings", "settings.xml", false),
        ]);
        let settings = format!(
            "<w:settings {W}><w:attachedTemplate r:id=\"t\"/><w:zoom w:percent=\"100\"/></w:settings>"
        );
        let settings_rels = rels(&[("t", "attachedTemplate", "https://a.invalid/t.dotm", true)]);
        let image = png();
        let docm = docx_with(
            body,
            &document_rels,
            &[
                ("word/media/image1.png", &image),
                ("word/embeddings/oleObject1.bin", b"ole"),
                ("word/vbaProject.bin", b"vba"),
                ("word/settings.xml", settings.as_bytes()),
                ("word/_rels/settings.xml.rels", settings_rels.as_bytes()),
                ("evil/unreferenced.bin", b"x"),
            ],
        );
        let result = prepare(&docm, SourceFormat::Docx).unwrap();

        assert_eq!(
            result.archive.entry_names(),
            [
                "[Content_Types].xml",
                "_rels/.rels",
                "word/_rels/document.xml.rels",
                "word/document.xml",
                "word/media/image1.png",
                "word/settings.xml",
            ]
        );
        let document = result.part("word/document.xml");
        assert!(document.contains("Şüpheli İĞÜÖÇ ığüşöç &amp; &lt;ek&gt;"));
        assert!(document.contains(">dosya<") && document.contains("r:id=\"web\""));
        assert!(!document.contains("OLEObject") && !document.contains("file:"));
        assert!(result.part("word/settings.xml").contains("w:zoom"));
        assert!(
            !result
                .part("word/settings.xml")
                .contains("attachedTemplate")
        );
        let all_rels = result.part("word/_rels/document.xml.rels");
        assert!(all_rels.contains("https://example.invalid/?a=1&amp;b=2"));
        assert!(!all_rels.contains("file:") && !all_rels.contains("vba"));
        assert!(!result.part("[Content_Types].xml").contains("macroEnabled"));

        for code in [
            "security.macros_ignored",
            "security.embedded_object_removed",
            "security.external_resource_blocked",
        ] {
            assert_eq!(
                result.severity(code),
                Some(DiagnosticSeverity::Warning),
                "{code}"
            );
        }
        assert!(result.errors().is_empty());
        // Preparing the result again must find nothing left to change.
        let again = prepare(&result.bytes, SourceFormat::Docx).unwrap();
        assert_eq!(again.part("word/document.xml"), document);
        assert!(again.diagnostics.is_empty());
    }

    #[test]
    fn docx_losses_of_visible_content_are_errors() {
        let cases = [
            (
                "<w:p><w:r><a:blip r:link=\"out\"/></w:r></w:p>",
                "docx.linked_content_missing",
            ),
            (
                "<w:p><w:r><a:blip r:embed=\"eps\"/></w:r></w:p>",
                "docx.image_unsupported",
            ),
            (
                "<w:p><w:r><a:blip r:embed=\"gone\"/></w:r></w:p>",
                "docx.image_missing",
            ),
            (
                "<w:p><w:r><v:imagedata src=\"\\\\srv\\x.png\"/></w:r></w:p>",
                "docx.linked_content_missing",
            ),
            (
                "<w:altChunk r:id=\"chunk\"/>",
                "docx.embedded_document_missing",
            ),
            (
                "<w:p><w:r><w:object><o:OLEObject r:id=\"ole\"/></w:object></w:r></w:p>",
                "docx.embedded_object_missing",
            ),
        ];
        let document_rels = rels(&[
            ("out", "image", "http://127.0.0.1/x.png", true),
            ("eps", "image", "media/image1.png", false),
            ("gone", "image", "media/none.png", false),
            ("chunk", "aFChunk", "chunk.html", false),
            ("ole", "oleObject", "embeddings/o.bin", false),
        ]);
        for (body, code) in cases {
            let docx = docx_with(
                body,
                &document_rels,
                &[
                    // PostScript behind a PNG name: LibreOffice would pass it to Ghostscript.
                    ("word/media/image1.png", b"%!PS-Adobe-3.0 EPSF-3.0\n"),
                    ("word/chunk.html", b"<html/>"),
                    ("word/embeddings/o.bin", b"x"),
                ],
            );
            let result = prepare(&docx, SourceFormat::Docx).unwrap();
            assert_eq!(result.errors(), [code], "{body}");
            // Nothing but the document itself is left; its relationships are all gone.
            assert_eq!(
                result.archive.entry_names(),
                ["[Content_Types].xml", "_rels/.rels", "word/document.xml"],
                "{body}"
            );
        }
    }

    #[test]
    fn a_usable_fallback_picture_replaces_an_unusable_preferred_one() {
        let body = "<w:p><w:r><mc:AlternateContent>\
            <mc:Choice Requires=\"ma\"><a:blip r:embed=\"pdf\"/></mc:Choice>\
            <mc:Fallback><a:blip r:embed=\"png\"/></mc:Fallback></mc:AlternateContent></w:r></w:p>";
        let document_rels = rels(&[
            ("pdf", "image", "media/a.pdf", false),
            ("png", "image", "media/a.png", false),
        ]);
        let image = png();
        let docx = docx_with(
            body,
            &document_rels,
            &[
                ("word/media/a.pdf", b"%PDF-1.4"),
                ("word/media/a.png", &image),
            ],
        );
        let result = prepare(&docx, SourceFormat::Docx).unwrap();
        assert!(result.errors().is_empty());
        let document = result.part("word/document.xml");
        assert!(!document.contains("Choice") && document.contains("r:embed=\"png\""));
    }

    #[test]
    fn word_fields_show_their_saved_result_and_nothing_else() {
        let nested = "<w:r><w:fldChar w:fldCharType=\"begin\"/></w:r>\
            <w:r><w:instrText>INCL</w:instrText></w:r><w:r><w:instrText>UDETEXT \"</w:instrText></w:r>"
            .to_string()
            + &field("REF yol", "GIZLIYOL")
            + "<w:r><w:instrText>\"</w:instrText></w:r><w:r><w:fldChar w:fldCharType=\"separate\"/></w:r>\
               <w:r><w:t>eklenen metin</w:t></w:r><w:r><w:fldChar w:fldCharType=\"end\"/></w:r>";
        let body = format!(
            "<w:p>{}{nested}{}<w:fldSimple w:instr=\" FILENAME \"><w:r><w:t>asıl.docx</w:t></w:r></w:fldSimple></w:p>",
            field("DATE \\@ \"dd.MM.yyyy\"", "01.02.2003"),
            field("PAGE", "7")
        );
        let result = prepare(&docx_with(&body, &rels(&[]), &[]), SourceFormat::Docx).unwrap();
        let document = result.part("word/document.xml");
        for text in ["01.02.2003", "eklenen metin", "asıl.docx"] {
            assert!(document.contains(text), "{text}");
        }
        // Only the page number stays a field; the path inside the instruction never shows.
        assert_eq!(document.matches("instrText>").count(), 2);
        assert!(document.contains(">PAGE<"));
        for gone in ["DATE", "INCL", "GIZLIYOL", "FILENAME", "fldSimple"] {
            assert!(!document.contains(gone), "{gone}");
        }
        assert!(result.errors().is_empty());

        let unfinished = "<w:p><w:r><w:fldChar w:fldCharType=\"begin\"/></w:r>\
            <w:r><w:instrText>DDEAUTO cmd</w:instrText></w:r><w:r><w:t>kalan metin</w:t></w:r></w:p>";
        let result = prepare(&docx_with(unfinished, &rels(&[]), &[]), SourceFormat::Docx).unwrap();
        assert!(!result.part("word/document.xml").contains("fldChar"));
        assert!(result.part("word/document.xml").contains("kalan metin"));

        let without_result = "<w:p><w:r><w:fldChar w:fldCharType=\"begin\"/></w:r>\
            <w:r><w:instrText>INCLUDEPICTURE \"x.png\"</w:instrText></w:r>\
            <w:r><w:fldChar w:fldCharType=\"end\"/></w:r></w:p>";
        let result = prepare(
            &docx_with(without_result, &rels(&[]), &[]),
            SourceFormat::Docx,
        )
        .unwrap();
        assert_eq!(result.errors(), ["docx.field_result_missing"]);
    }

    #[test]
    fn xlsx_formulas_become_their_saved_values() {
        let workbook = "<sheets><sheet name=\"A\" r:id=\"s1\"/><sheet name=\"M\" r:id=\"s2\"/></sheets>\
            <externalReferences><externalReference r:id=\"x\"/></externalReferences>\
            <definedNames><definedName name=\"d\">[1]S!$A$1</definedName>\
            <definedName name=\"_xlnm.Print_Area\">A!$A$1:$B$2</definedName></definedNames>";
        let sheet = "<sheetData><row><c r=\"A1\"><f ca=\"1\">TODAY()</f><v>37653</v></c>\
            <c r=\"B1\" t=\"str\"><f>[1]S!A1</f><v>İcra</v></c>\
            <c r=\"C1\"><f>A1+1</f></c><c r=\"D1\"><f>WEBSERVICE(\"http://a\")</f></c></row></sheetData>\
            <headerFooter><oddFooter>&amp;L&amp;Z&amp;F&amp;RSayfa &amp;P</oddFooter></headerFooter>";
        let result = prepare(&xlsx_with(workbook, sheet), SourceFormat::Xlsx).unwrap();
        let cells = result.part("xl/worksheets/sheet1.xml");
        assert!(cells.contains("<c r=\"A1\"><v>37653</v></c>"));
        assert!(cells.contains("<c r=\"B1\" t=\"str\"><v>İcra</v></c>"));
        assert!(cells.contains("<f>A1+1</f>") && !cells.contains("WEBSERVICE"));
        assert!(cells.contains("<oddFooter>&amp;L&amp;RSayfa &amp;P</oddFooter>"));
        let book = result.part("xl/workbook.xml");
        assert!(
            !book.contains("[1]") && !book.contains("name=\"M\"") && book.contains("Print_Area")
        );
        assert!(!result.archive.contains("xl/macrosheets/sheet2.xml"));
        assert_eq!(result.errors(), ["xlsx.formula_value_missing"]);
        for code in [
            "security.macros_ignored",
            "xlsx.print_area",
            "xlsx.file_name_omitted",
        ] {
            assert_eq!(
                result.severity(code),
                Some(DiagnosticSeverity::Warning),
                "{code}"
            );
        }
    }

    #[test]
    fn odt_keeps_saved_content_and_drops_everything_that_reaches_out() {
        let image = png();
        let body = "<office:event-listeners><script:event-listener xlink:href=\"vnd.sun.star.script:x\"/></office:event-listeners>\
            <text:p>Tarih <text:date text:date-value=\"2003-02-01\">01.02.2003</text:date> \
            <text:file-name>dilekçe.odt</text:file-name> \
            <text:date text:fixed=\"true\">02.02.2003</text:date></text:p>\
            <text:p><text:a xlink:href=\"macro:///x\">bağ</text:a></text:p>\
            <text:section text:name=\"s\"><text:section-source xlink:href=\"../other.odt\"/><text:p>kayıtlı</text:p></text:section>\
            <draw:frame><draw:image xlink:href=\"Pictures/a.png\"/></draw:frame>\
            <draw:frame><draw:object xlink:href=\"./Object 1\"/><draw:image xlink:href=\"./ObjectReplacements/Object 1\"/></draw:frame>\
            <draw:frame><draw:object-ole xlink:href=\"./Object 2\"/><draw:image xlink:href=\"Pictures/a.png\"/></draw:frame>";
        let chart = odf_content("<office:chart xlink:href=\"..\"/>");
        let odt = odt_with(
            body,
            &[
                ("Pictures/a.png", &image),
                ("Object 1/content.xml", chart.as_bytes()),
                ("ObjectReplacements/Object 1", &image),
                ("Object 2", b"\xD0\xCF\x11\xE0"),
                ("Basic/Standard/Module1.xml", b"<!DOCTYPE x><x/>"),
            ],
        );
        let result = prepare(&odt, SourceFormat::Odt).unwrap();
        let content = result.part("content.xml");
        assert!(content.contains("Tarih 01.02.2003 dilekçe.odt <text:date text:fixed"));
        assert!(content.contains("<text:a >bağ</text:a>") && content.contains("kayıtlı"));
        for gone in [
            "script:",
            "section-source",
            "macro:",
            "Object 2",
            "other.odt",
        ] {
            assert!(
                !content.replace("xmlns:script", "").contains(gone),
                "{gone}"
            );
        }
        assert_eq!(result.archive.entry_names()[0], "mimetype");
        assert!(result.archive.contains("Object 1/content.xml"));
        assert!(!result.archive.contains("Basic/Standard/Module1.xml"));
        assert!(
            result
                .part("Object 1/content.xml")
                .contains("xlink:href=\"..\"")
        );
        assert!(result.part("META-INF/manifest.xml").contains(
            "full-path=\"Object 1/\" manifest:media-type=\"application/vnd.oasis.opendocument.chart\""
        ));
        assert!(result.errors().is_empty(), "{:?}", result.errors());
        for code in [
            "security.macros_ignored",
            "security.active_content_removed",
            "security.embedded_object_removed",
            "security.external_resource_blocked",
        ] {
            assert_eq!(
                result.severity(code),
                Some(DiagnosticSeverity::Warning),
                "{code}"
            );
        }
    }

    #[test]
    fn odf_losses_of_visible_content_are_errors() {
        let cases = [
            (
                "<draw:frame><draw:image xlink:href=\"http://127.0.0.1/x.png\"/></draw:frame>",
                "odt.linked_content_missing",
            ),
            (
                "<draw:frame><draw:image xlink:href=\"file:///etc/x.png\"/></draw:frame>",
                "odt.linked_content_missing",
            ),
            (
                "<draw:frame><draw:image xlink:href=\"../../etc/x.png\"/></draw:frame>",
                "odt.linked_content_missing",
            ),
            (
                "<draw:frame><draw:image xlink:href=\"Pictures/yok.png\"/></draw:frame>",
                "odt.image_missing",
            ),
            (
                "<draw:frame><draw:floating-frame xlink:href=\"http://a.invalid/\"/></draw:frame>",
                "odt.linked_content_missing",
            ),
            (
                "<draw:frame><draw:object-ole xlink:href=\"./Object 9\"/></draw:frame>",
                "odt.embedded_object_missing",
            ),
            (
                "<draw:frame><draw:image><office:binary-data>JSFQUy1BZG9iZQ==</office:binary-data></draw:image></draw:frame>",
                "odt.image_unsupported",
            ),
            (
                "<text:section><text:section-source xlink:href=\"b.odt\"/></text:section>",
                "odt.linked_content_missing",
            ),
        ];
        for (body, code) in cases {
            let result = prepare(&odt_with(body, &[]), SourceFormat::Odt).unwrap();
            assert_eq!(result.errors(), [code], "{body}");
            assert!(!result.part("content.xml").contains("127.0.0.1"));
        }
    }

    #[test]
    fn svg_images_may_not_refer_to_anything_outside() {
        let clean = |svg: &str| clean_image(svg.as_bytes(), &SecurityLimits::default()).unwrap();
        let ok = "<svg xmlns=\"http://www.w3.org/2000/svg\" onload=\"x()\"><script>x()</script>\
            <style>@import url(http://a/)</style><rect fill=\"url(#g)\" stroke=\"url('http://a/b')\"/></svg>";
        let (kind, bytes) = clean(ok).unwrap();
        assert_eq!(kind, ImageKind::Svg);
        let text = String::from_utf8(bytes).unwrap();
        assert!(text.contains("fill=\"url(#g)\""));
        assert!(!text.contains("script") && !text.contains("http://a") && !text.contains("onload"));
        let external = "<svg xmlns:x=\"http://www.w3.org/1999/xlink\"><image x:href=\"file:///etc/passwd\"/></svg>";
        assert!(clean(external).is_none());
    }

    #[test]
    fn hostile_packages_are_refused() {
        let empty = rels(&[]);
        let deep = format!("{}{}", "<w:p>".repeat(200), "</w:p>".repeat(200));
        let deep_fields = "<w:r><w:fldChar w:fldCharType=\"begin\"/></w:r>".repeat(100);
        for body in [deep, format!("<w:p>{deep_fields}</w:p>")] {
            assert!(matches!(
                prepare(&docx_with(&body, &empty, &[]), SourceFormat::Docx),
                Err(ConvertError::Core(CoreError::SecurityLimitExceeded(_)))
            ));
        }
        let dtd = b"<!DOCTYPE x [<!ENTITY e SYSTEM \"file:///etc/passwd\">]><w:styles/>";
        let document_rels = rels(&[("s", "styles", "styles.xml", false)]);
        assert!(matches!(
            prepare(
                &docx_with("", &document_rels, &[("word/styles.xml", dtd)]),
                SourceFormat::Docx
            ),
            Err(ConvertError::Core(CoreError::UnsafeArchiveEntry(_)))
        ));
        // The declared main document differs from the one other readers would convert.
        let decoy = zip_of(&[
            ("[Content_Types].xml", b"<Types/>"),
            (
                "_rels/.rels",
                rels(&[("r", "officeDocument", "word/other.xml", false)]).as_bytes(),
            ),
            ("word/document.xml", b"<a/>"),
            ("word/other.xml", b"<b/>"),
        ]);
        assert!(prepare(&decoy, SourceFormat::Docx).is_err());

        let encrypted = odt_with("", &[("META-INF/manifest.xml", b"<m:encryption-data/>")]);
        assert!(matches!(
            prepare(&encrypted, SourceFormat::Odt),
            Err(ConvertError::EncryptedDocument)
        ));
    }

    #[test]
    fn xml_is_read_in_the_encoding_that_is_handed_on() {
        let limits = SecurityLimits::default();
        let utf16: Vec<u8> = "\u{FEFF}<?xml version=\"1.0\" encoding=\"UTF-16\"?><a>ğ</a>"
            .encode_utf16()
            .flat_map(u16::to_le_bytes)
            .collect();
        assert_eq!(decode_xml(&utf16, "p", &limits).unwrap(), "<a>ğ</a>");
        let turkish = b"<?xml version='1.0' encoding='windows-1254'?>\n<a>\xF0</a>";
        assert_eq!(decode_xml(turkish, "p", &limits).unwrap(), "<a>ğ</a>");
        assert!(decode_xml(b"<?xml version='1.0' encoding='UTF-7'?><a/>", "p", &limits).is_err());
        assert!(decode_xml(b"<a>\xF0</a>", "p", &limits).is_err());
    }

    // --- binary formats ----------------------------------------------------------------------

    fn ole2_of(streams: &[(&str, &[u8])]) -> Vec<u8> {
        let mut file = cfb::CompoundFile::create(Cursor::new(Vec::new())).unwrap();
        for (path, data) in streams {
            if let Some((storage, _)) = path.rsplit_once('/').filter(|(s, _)| !s.is_empty()) {
                file.create_storage_all(storage).unwrap();
            }
            file.create_stream(path).unwrap().write_all(data).unwrap();
        }
        file.flush().unwrap();
        file.into_inner().into_inner()
    }

    fn stream_of(bytes: &[u8], path: &str) -> Vec<u8> {
        read_stream(&mut open_ole2(bytes).unwrap(), path)
            .unwrap()
            .unwrap()
    }

    fn put(data: &mut [u8], at: usize, value: u32) {
        data[at..at + 4].copy_from_slice(&value.to_le_bytes());
    }

    /// Minimal Word 97 file: `text` as one wide and one compressed piece split at `split`.
    fn doc_with(text: &str, split: usize, extra: &[(&str, &[u8])]) -> Vec<u8> {
        let units: Vec<u16> = text.encode_utf16().collect();
        let mut main = vec![0u8; 0x0600];
        main[..2].copy_from_slice(&0xA5ECu16.to_le_bytes());
        main[2..4].copy_from_slice(&0x00C1u16.to_le_bytes());
        put(&mut main, 0x4C, units.len() as u32);
        let wide_at = main.len();
        units[..split]
            .iter()
            .for_each(|u| main.extend_from_slice(&u.to_le_bytes()));
        let narrow_at = main.len();
        units[split..].iter().for_each(|u| main.push(*u as u8));

        let mut plc = Vec::new();
        for cp in [0, split as u32, units.len() as u32] {
            plc.extend_from_slice(&cp.to_le_bytes());
        }
        for location in [wide_at as u32, (narrow_at as u32 * 2) | 0x4000_0000] {
            plc.extend_from_slice(&[0, 0]);
            plc.extend_from_slice(&location.to_le_bytes());
            plc.extend_from_slice(&[0, 0]);
        }
        let mut table = vec![0x02];
        table.extend_from_slice(&(plc.len() as u32).to_le_bytes());
        table.extend_from_slice(&plc);
        put(&mut main, 0x01A2, 0);
        put(&mut main, 0x01A6, table.len() as u32);

        let fields: Vec<(u32, u16)> = units
            .iter()
            .enumerate()
            .filter(|(_, u)| matches!(**u, 0x13..=0x15))
            .map(|(cp, u)| (cp as u32, *u))
            .collect();
        put(&mut main, 0x011A, table.len() as u32);
        put(&mut main, 0x011E, fields.len() as u32 * 6 + 4);
        for (cp, _) in &fields {
            table.extend_from_slice(&cp.to_le_bytes());
        }
        table.extend_from_slice(&(units.len() as u32).to_le_bytes());
        for (_, mark) in &fields {
            table.extend_from_slice(&[*mark as u8, 67]);
        }
        let mut streams: Vec<(&str, &[u8])> = vec![("/WordDocument", &main), ("/0Table", &table)];
        streams.extend_from_slice(extra);
        ole2_of(&streams)
    }

    #[test]
    fn doc_fields_are_disarmed_in_place_across_pieces() {
        let text = "Ek: \u{13} INCLUDEPICTURE \"http://127.0.0.1/x\" \u{14}kayit\u{15} \u{13}DATE\u{14}01.02.2003\u{15} \u{13} PAGE \u{14}3\u{15}";
        // The keyword itself is split between a UTF-16 and an 8-bit piece.
        let split = text
            .encode_utf16()
            .position(|u| u == u16::from(b'D'))
            .unwrap();
        let linked = [0, 0x05, 0xC1, 9, 0, 0, 0, 0x06, 0x01, 0x0A, 0, 0, 0, 0];
        let doc = doc_with(
            text,
            split,
            &[
                ("/Data", &linked),
                ("/Macros/VBA/dir", b"vba"),
                ("/ObjectPool/_1/\u{1}Ole", &[1, 0, 0, 2, 1, 0, 0, 0]),
                ("/ObjectPool/_2/\u{1}Ole", &[1, 0, 0, 2, 0, 0, 0, 0]),
            ],
        );
        let mut report = Report::default();
        let clean = clean_doc(&doc, &mut report).unwrap();
        assert_eq!(report.findings[&Finding::ExternalReference].0, 4);
        assert_eq!(report.findings[&Finding::SavedValues].0, 1);
        assert!(report.findings.contains_key(&Finding::Macros));
        assert!(!report.findings.contains_key(&Finding::FieldResultMissing));

        let main = stream_of(&clean, "/WordDocument");
        assert_eq!(main.len(), stream_of(&doc, "/WordDocument").len());
        let tail = String::from_utf8_lossy(&main[0x0600 + 2 * split..]).to_string();
        assert!(tail.contains("\u{14}kayit\u{15}") && tail.contains("\u{14}01.02.2003\u{15}"));
        assert!(tail.contains("\u{13} PAGE \u{14}3"));
        assert!(!tail.contains("http") && !tail.contains("DATE"));
        let table = stream_of(&clean, "/0Table");
        let kinds: Vec<u8> = table[table.len() - 18..].chunks(2).map(|f| f[1]).collect();
        // The field table claims that every field, even PAGE, is an INCLUDEPICTURE (67).
        assert_eq!(kinds, [89, 67, 67, 89, 67, 67, 89, 67, 67]);
        assert_eq!(stream_of(&clean, "/Data")[9], 0);
        let file = open_ole2(&clean).unwrap();
        assert!(!file.exists("/Macros") && !file.exists("/ObjectPool/_1"));
        assert!(file.exists("/ObjectPool/_2"));
    }

    #[test]
    fn encrypted_and_damaged_doc_files_are_refused() {
        let doc = doc_with("Merhaba", 3, &[]);
        let patched = |at: usize, value: u8| {
            let mut main = stream_of(&doc, "/WordDocument");
            main[at] = value;
            let table = stream_of(&doc, "/0Table");
            let bytes = ole2_of(&[("/WordDocument", &main), ("/0Table", &table)]);
            clean_doc(&bytes, &mut Report::default())
        };
        assert!(matches!(
            patched(0x0B, 0x01),
            Err(ConvertError::EncryptedDocument)
        ));
        assert!(matches!(
            patched(0x0B, 0x80),
            Err(ConvertError::EncryptedDocument)
        ));
        // Table stream selected but absent, and a piece table that points past the end.
        assert!(matches!(
            patched(0x0B, 0x02),
            Err(ConvertError::InvalidDocument(_))
        ));
        assert!(matches!(
            patched(0x01A5, 0x7F),
            Err(ConvertError::InvalidDocument(_))
        ));
        for at in (0..0x0300).step_by(3) {
            for value in [0x00, 0x7F, 0xFF] {
                let _ = patched(at, value);
            }
        }
    }

    fn record(kind: u16, body: &[u8]) -> Vec<u8> {
        let mut out = kind.to_le_bytes().to_vec();
        out.extend_from_slice(&(body.len() as u16).to_le_bytes());
        out.extend_from_slice(body);
        out
    }

    fn formula(column: u8, result: [u8; 8]) -> Vec<u8> {
        let mut body = vec![0, 0, column, 0, 0x0F, 0];
        body.extend_from_slice(&result);
        body.extend_from_slice(&[0; 6]);
        body.extend_from_slice(&[3, 0, 0x42, 0x01, 0xDD]);
        record(biff::FORMULA, &body)
    }

    fn workbook_of(globals: &[Vec<u8>], sheet: &[Vec<u8>]) -> Vec<u8> {
        let bof = record(biff::BOF, &[0, 6, 5, 0, 0, 0, 0, 0]);
        let globals = globals.concat();
        let sheet_at = bof.len() + 4 + 7 + globals.len() + 4;
        let mut bound = (sheet_at as u32).to_le_bytes().to_vec();
        bound.extend_from_slice(&[1, 0, 0]);
        [
            bof.clone(),
            record(biff::BOUND_SHEET, &bound),
            globals,
            record(biff::EOF, &[]),
            bof,
            sheet.concat(),
            record(biff::EOF, &[]),
            vec![0; 40],
        ]
        .concat()
    }

    #[test]
    fn xls_formulas_become_constants_without_moving_a_byte() {
        let number = 37653.0f64.to_le_bytes();
        let text = [0, 0, 0, 0, 0, 0, 0xFF, 0xFF];
        let truth = [1, 0, 1, 0, 0, 0, 0xFF, 0xFF];
        let failure = [2, 0, 0x2A, 0, 0, 0, 0xFF, 0xFF];
        let string = record(biff::STRING, &[3, 0, 1, b'I', 0, 0x5F, 1, b'c', 0]);
        let shared = record(biff::SHARED_FORMULA, &[0; 30]);
        let link = record(
            biff::SUP_BOOK,
            &[1, 0, 6, 0, 0, 1, b'x', b'.', b'x', b'l', b's', 9],
        );
        let mut stream = workbook_of(
            &[link],
            &[
                formula(1, number),
                shared.clone(),
                formula(2, text),
                shared,
                string,
                formula(3, truth),
                formula(4, failure),
            ],
        );
        let before = stream.len();
        let mut report = Report::default();
        clean_biff(&mut stream, &mut report).unwrap();
        assert_eq!(stream.len(), before);
        assert_eq!(report.findings[&Finding::SavedValues].0, 4);
        assert_eq!(report.findings[&Finding::HiddenSheets].0, 1);
        assert_eq!(report.findings[&Finding::ExternalReference].0, 1);

        let mut cells = Vec::new();
        let mut at = 0;
        while let (Some(kind), Some(len)) = (u16_at(&stream, at), u16_at(&stream, at + 2)) {
            let body = &stream[at + 4..at + 4 + usize::from(len)];
            match kind {
                biff::NUMBER | biff::LABEL | biff::BOOL_ERR => cells.push((kind, body.to_vec())),
                biff::FORMULA | biff::STRING | biff::SHARED_FORMULA => panic!("left over"),
                biff::SUP_BOOK => {
                    assert_eq!(body, [1, 0, 6, 0, 0, b'x', b'x', b'x', b'x', b'x', b'x', 9])
                }
                _ => {}
            }
            at += 4 + usize::from(len);
        }
        assert_eq!(at, before);
        assert_eq!(cells.len(), 4);
        assert_eq!(cells[0].1[6..], number);
        assert_eq!(cells[1].0, biff::LABEL);
        assert_eq!(cells[1].1[6..], [3, 0, 1, b'I', 0, 0x5F, 1, b'c', 0]);
        assert_eq!(cells[2].1[6..], [1, 0]);
        assert_eq!(cells[3].1[6..], [0x2A, 1]);
    }

    #[test]
    fn protected_truncated_and_inconsistent_workbooks_are_refused() {
        let clean = |mut stream: Vec<u8>| clean_biff(&mut stream, &mut Report::default());
        let protected = workbook_of(&[record(biff::FILE_PASS, &[0; 6])], &[]);
        assert!(matches!(
            clean(protected),
            Err(ConvertError::EncryptedDocument)
        ));

        let good = workbook_of(&[], &[formula(0, [0; 8])]);
        assert!(clean(good.clone()).is_ok());
        assert!(clean(good[..good.len() - 60].to_vec()).is_err());
        // The sheet position leads to records that a linear reader never sees.
        let mut hidden = good.clone();
        hidden[16] = hidden[16].wrapping_add(3);
        assert!(clean(hidden).is_err());
        for at in 0..good.len() {
            for value in [0x00, 0x04, 0x06, 0x7F, 0xFF] {
                let mut mutated = good.clone();
                mutated[at] = value;
                let _ = clean(mutated);
            }
        }
    }
}
