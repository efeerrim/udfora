use std::io::Cursor;
use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::diagnostics::sanitize_text_for_log;
use crate::error::{CoreError, Result};
use crate::io_safe::read_file_bounded;
use crate::limits::SecurityLimits;
use crate::zip_safe::inspect_zip_entry_names;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SourceFormat {
    Docx,
    Pdf,
    Udf,
    Odt,
    Doc,
    Rtf,
    Txt,
    Png,
    Jpeg,
    Tiff,
    Html,
    Xlsx,
    Xls,
    Ods,
    Bmp,
    Webp,
    Heic,
    Pages,
}

impl SourceFormat {
    pub fn display_name(self) -> &'static str {
        match self {
            Self::Docx => "DOCX",
            Self::Pdf => "PDF",
            Self::Udf => "UDF",
            Self::Odt => "ODT",
            Self::Doc => "DOC",
            Self::Rtf => "RTF",
            Self::Txt => "TXT",
            Self::Png => "PNG",
            Self::Jpeg => "JPEG",
            Self::Tiff => "TIFF",
            Self::Html => "HTML",
            Self::Xlsx => "XLSX",
            Self::Xls => "XLS",
            Self::Ods => "ODS",
            Self::Bmp => "BMP",
            Self::Webp => "WEBP",
            Self::Heic => "HEIC/HEIF",
            Self::Pages => "Apple Pages",
        }
    }

    pub fn default_extension(self) -> &'static str {
        match self {
            Self::Docx => "docx",
            Self::Pdf => "pdf",
            Self::Udf => "udf",
            Self::Odt => "odt",
            Self::Doc => "doc",
            Self::Rtf => "rtf",
            Self::Txt => "txt",
            Self::Png => "png",
            Self::Jpeg => "jpg",
            Self::Tiff => "tiff",
            Self::Html => "html",
            Self::Xlsx => "xlsx",
            Self::Xls => "xls",
            Self::Ods => "ods",
            Self::Bmp => "bmp",
            Self::Webp => "webp",
            Self::Heic => "heic",
            Self::Pages => "pages",
        }
    }

    pub fn is_raster_image(self) -> bool {
        matches!(
            self,
            Self::Png | Self::Jpeg | Self::Tiff | Self::Bmp | Self::Webp | Self::Heic
        )
    }

    pub fn is_spreadsheet(self) -> bool {
        matches!(self, Self::Xlsx | Self::Xls | Self::Ods)
    }
}

/// Detects format from actual file bytes (magic numbers and ZIP entry inspection),
/// never trusting the filename extension alone.
pub fn detect_format_from_bytes(bytes: &[u8], limits: &SecurityLimits) -> Result<SourceFormat> {
    detect_format_from_bytes_with_hint(bytes, None, limits)
}

/// Detects format from actual file bytes. The filename extension is consulted ONLY for formats
/// that carry no signature of their own (plain `.txt`, `.html` fragments, some Pages packages);
/// it never overrides what the bytes say.
pub fn detect_format_from_bytes_with_hint(
    bytes: &[u8],
    extension_hint: Option<&str>,
    limits: &SecurityLimits,
) -> Result<SourceFormat> {
    if bytes.is_empty() {
        return Err(CoreError::InvalidInput(
            "input document is empty".to_string(),
        ));
    }

    let ext_lower = extension_hint.map(|e| e.trim_start_matches('.').to_ascii_lowercase());

    // 1. Signatures at offset 0 win over a "%PDF-" marker further in, so neither a container
    //    with that marker inside its first entry nor a text mentioning it is mistaken for a PDF.
    if skip_utf8_bom_and_ws(bytes).starts_with(b"%PDF-") {
        return Ok(SourceFormat::Pdf);
    }

    // 2. Raster image magic numbers
    if bytes.starts_with(&[0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A]) {
        return Ok(SourceFormat::Png);
    }
    if bytes.starts_with(&[0xFF, 0xD8, 0xFF]) {
        return Ok(SourceFormat::Jpeg);
    }
    if bytes.starts_with(b"II*\x00")
        || bytes.starts_with(b"MM\x00*")
        || bytes.starts_with(b"II+\x00")
        || bytes.starts_with(b"MM\x00+")
    {
        return Ok(SourceFormat::Tiff);
    }
    if bytes.len() >= 12 && bytes.starts_with(b"RIFF") && &bytes[8..12] == b"WEBP" {
        return Ok(SourceFormat::Webp);
    }
    if is_bmp(bytes) {
        return Ok(SourceFormat::Bmp);
    }

    // 3. A HEIF container can carry other codecs and even timed sequences.
    if let Some(result) = detect_heif(bytes) {
        return result;
    }

    // 4. ZIP-based containers: DOCX, UDF, ODT, ODS, XLSX, Apple Pages
    if bytes.len() >= 4
        && (bytes.starts_with(b"PK\x03\x04")
            || bytes.starts_with(b"PK\x05\x06")
            || bytes.starts_with(b"PK\x07\x08"))
    {
        return classify_zip(bytes, ext_lower.as_deref(), limits);
    }

    // 5. OLE2 compound file: legacy .doc/.xls, but also .msg, .ppt, .msi, and encrypted OOXML
    if bytes.starts_with(&[0xD0, 0xCF, 0x11, 0xE0, 0xA1, 0xB1, 0x1A, 0xE1]) {
        return classify_ole2(bytes, limits);
    }

    // 6. RTF
    let trimmed_start = skip_utf8_bom_and_ws(bytes);
    if trimmed_start.starts_with(b"{\\rtf") {
        return Ok(SourceFormat::Rtf);
    }

    // 7. PDF behind leading junk, which PDF readers accept within the first 1024 bytes
    if has_displaced_pdf_header(bytes) {
        return Ok(SourceFormat::Pdf);
    }

    // 8. HTML (magic tags or explicit .html/.htm hint with valid text content)
    if looks_like_html(trimmed_start)
        || (matches!(
            ext_lower.as_deref(),
            Some("html") | Some("htm") | Some("xhtml")
        ) && looks_like_text(bytes))
    {
        return Ok(SourceFormat::Html);
    }

    // 9. Plain text (.txt) — NEVER classify arbitrary unknown binary blobs as TXT!
    if matches!(
        ext_lower.as_deref(),
        Some("txt") | Some("text") | Some("log")
    ) && looks_like_text(bytes)
    {
        return Ok(SourceFormat::Txt);
    }

    Err(CoreError::UnsupportedFormat(
        "unrecognized or unsupported document format".to_string(),
    ))
}

pub fn detect_format_from_path(path: &Path, limits: &SecurityLimits) -> Result<SourceFormat> {
    let bytes = read_file_bounded(path, limits.max_compressed_bytes)?;
    let ext = path.extension().and_then(|e| e.to_str());
    detect_format_from_bytes_with_hint(&bytes, ext, limits)
}

fn detect_heif(bytes: &[u8]) -> Option<Result<SourceFormat>> {
    if bytes.get(4..8)? != b"ftyp" {
        return None;
    }
    let brand = bytes.get(8..12)?;
    if !matches!(
        brand,
        b"heic"
            | b"heix"
            | b"hevc"
            | b"hevx"
            | b"heim"
            | b"heis"
            | b"hevm"
            | b"hevs"
            | b"mif1"
            | b"msf1"
    ) {
        return None;
    }
    let end = u32::from_be_bytes(bytes[..4].try_into().ok()?) as usize;
    let Some(compat) = bytes.get(16..end).filter(|b| b.len() % 4 == 0) else {
        return Some(Err(CoreError::InvalidInput(
            "Invalid HEIF file type box".into(),
        )));
    };
    let mut brands =
        std::iter::once(brand).chain(compat.as_chunks::<4>().0.iter().map(|b| b.as_slice()));
    if brands.any(|b| {
        matches!(
            b,
            b"msf1" | b"hevc" | b"hevx" | b"hevm" | b"hevs" | b"avis" | b"avif"
        )
    }) {
        return Some(Err(CoreError::UnsupportedFormat(
            "HEIC/HEIF sequence or unsupported codec".into(),
        )));
    }
    Some(Ok(SourceFormat::Heic))
}

/// "BM" also starts ordinary words, so the DIB header size must match a known BMP variant too.
fn is_bmp(bytes: &[u8]) -> bool {
    bytes.starts_with(b"BM")
        && bytes.get(14..18).is_some_and(|h| {
            matches!(
                u32::from_le_bytes([h[0], h[1], h[2], h[3]]),
                12 | 16 | 40 | 52 | 56 | 64 | 108 | 124
            )
        })
}

/// Finds "%PDF-" after leading binary junk or at a line start. A marker in the middle of a line
/// is prose about PDF files, not a header.
fn has_displaced_pdf_header(bytes: &[u8]) -> bool {
    bytes[..bytes.len().min(1024)]
        .windows(6)
        .any(|w| &w[1..] == b"%PDF-" && !(0x20..0x7F).contains(&w[0]))
}

/// Classifies a ZIP package by its entries. A package that is several document types at once
/// is refused: the application that opens it decides which content the user sees, so any pick
/// could convert a different document than the one that was reviewed.
fn classify_zip(
    bytes: &[u8],
    ext_lower: Option<&str>,
    limits: &SecurityLimits,
) -> Result<SourceFormat> {
    let (names, mimetype) = inspect_zip_entry_names(bytes, limits)?;
    let has = |name: &str| names.iter().any(|n| n == name);
    let mimetype = mimetype.map(|m| String::from_utf8_lossy(&m).trim().to_string());

    let mut found = Vec::new();
    // DOCM/DOTX/DOTM and XLSM/XLTX/XLTM share these parts; their macros are ignored and reported.
    if has("word/document.xml") {
        found.push(SourceFormat::Docx);
    }
    if has("xl/workbook.xml") {
        found.push(SourceFormat::Xlsx);
    }
    match mimetype.as_deref() {
        Some("application/vnd.oasis.opendocument.text") => found.push(SourceFormat::Odt),
        Some("application/vnd.oasis.opendocument.spreadsheet") => found.push(SourceFormat::Ods),
        Some(other) if other.starts_with("application/vnd.oasis.opendocument") => {
            return Err(CoreError::UnsupportedFormat(format!(
                "OpenDocument subtype '{}' is not supported (ODT and ODS are supported)",
                sanitize_text_for_log(other, 96)
            )));
        }
        Some(_) => {}
        None if has("content.xml") && !has("META-INF/manifest.xml") => {
            found.push(SourceFormat::Udf);
        }
        None => {}
    }

    match found.as_slice() {
        [single] => return Ok(*single),
        [first, second, ..] => {
            return Err(CoreError::UnsupportedFormat(format!(
                "the package is a {} and a {} document at the same time",
                first.display_name(),
                second.display_name()
            )));
        }
        [] => {}
    }

    // Modern iWork packages contain Index/Document.iwa or QuickLook/Preview.pdf.
    if has("Index/Document.iwa") || has("QuickLook/Preview.pdf") || ext_lower == Some("pages") {
        return Ok(SourceFormat::Pages);
    }
    Err(CoreError::UnsupportedFormat(
        if has("xl/workbook.bin") {
            "XLSB stores cells in a binary layout that cannot be read safely; save the workbook as XLSX first"
        } else if has("ppt/presentation.xml") {
            "PowerPoint presentations are not supported; export the slides as PDF first"
        } else {
            "unrecognized ZIP-based container"
        }
        .to_string(),
    ))
}

/// Classifies an OLE2 compound file by the streams in its root directory. Outlook .msg,
/// PowerPoint .ppt, and Windows .msi files share the same container and must not pass as DOC.
fn classify_ole2(bytes: &[u8], limits: &SecurityLimits) -> Result<SourceFormat> {
    const HEADER_LEN: usize = 512;
    if bytes.len() < HEADER_LEN {
        return Err(CoreError::UnsupportedFormat(
            "OLE2 header without any document content".to_string(),
        ));
    }
    if bytes.len() as u64 > limits.max_compressed_bytes {
        return Err(CoreError::SecurityLimitExceeded(format!(
            "OLE2 container size {} exceeds limit {}",
            bytes.len(),
            limits.max_compressed_bytes
        )));
    }
    let container = cfb::CompoundFile::open(Cursor::new(bytes)).map_err(|_| {
        CoreError::MalformedArchive(
            "the OLE2 container is damaged or incomplete (corrupted .doc/.xls file)".to_string(),
        )
    })?;

    if container.exists("/EncryptedPackage") || container.exists("/EncryptionInfo") {
        return Err(CoreError::UnsupportedFormat(
            "the document is encrypted or password-protected; open it in Office, save a copy without a password, and convert that copy"
                .to_string(),
        ));
    }
    let word = container.is_stream("/WordDocument");
    // "Book" is the Excel 5.0/95 name of the same stream.
    let excel = container.is_stream("/Workbook") || container.is_stream("/Book");
    match (word, excel) {
        (true, false) => Ok(SourceFormat::Doc),
        (false, true) => Ok(SourceFormat::Xls),
        (true, true) => Err(CoreError::UnsupportedFormat(
            "the OLE2 container is a Word and an Excel document at the same time".to_string(),
        )),
        (false, false) => Err(CoreError::UnsupportedFormat(
            "the OLE2 container holds neither a Word nor an Excel document (Outlook .msg and PowerPoint .ppt files use the same container)"
                .to_string(),
        )),
    }
}

fn skip_utf8_bom_and_ws(bytes: &[u8]) -> &[u8] {
    let mut s = bytes.strip_prefix(&[0xEF, 0xBB, 0xBF]).unwrap_or(bytes);
    while let Some((&first, rest)) = s.split_first() {
        if first.is_ascii_whitespace() {
            s = rest;
        } else {
            break;
        }
    }
    s
}

fn looks_like_html(trimmed: &[u8]) -> bool {
    let head_len = trimmed.len().min(256);
    let head = String::from_utf8_lossy(&trimmed[..head_len]).to_ascii_lowercase();
    head.starts_with("<!doctype html")
        || head.starts_with("<html")
        || head.starts_with("<head")
        || head.starts_with("<body")
        || (head.starts_with("<?xml") && head.contains("<html"))
}

fn looks_like_text(bytes: &[u8]) -> bool {
    // UTF-16 BOM is valid text.
    if bytes.starts_with(&[0xFF, 0xFE]) || bytes.starts_with(&[0xFE, 0xFF]) {
        return true;
    }
    let sample = &bytes[..bytes.len().min(8192)];
    if sample.contains(&0) {
        return false;
    }
    let bad_ctrl = sample
        .iter()
        .filter(|&&b| b < 0x20 && !matches!(b, b'\t' | b'\n' | b'\r' | 0x0C))
        .count();
    bad_ctrl * 20 <= sample.len()
}

#[cfg(test)]
mod tests {
    use std::io::Write;

    use super::*;

    fn zip_of(entries: &[(&str, &[u8])]) -> Vec<u8> {
        let mut writer = zip::ZipWriter::new(Cursor::new(Vec::new()));
        for (name, data) in entries {
            let options = zip::write::SimpleFileOptions::default()
                .compression_method(zip::CompressionMethod::Stored);
            writer.start_file(*name, options).unwrap();
            writer.write_all(data).unwrap();
        }
        writer.finish().unwrap().into_inner()
    }

    fn ole2_of(streams: &[&str]) -> Vec<u8> {
        let mut container = cfb::CompoundFile::create(Cursor::new(Vec::new())).unwrap();
        for path in streams {
            if let Some((storage, _)) = path.rsplit_once('/') {
                container.create_storage_all(format!("/{storage}")).unwrap();
            }
            let mut stream = container.create_stream(format!("/{path}")).unwrap();
            stream.write_all(&[0x5A; 5000]).unwrap();
        }
        container.flush().unwrap();
        container.into_inner().into_inner()
    }

    fn detect(bytes: &[u8], extension: Option<&str>) -> Result<SourceFormat> {
        detect_format_from_bytes_with_hint(bytes, extension, &SecurityLimits::default())
    }

    fn unsupported_reason(bytes: &[u8], extension: Option<&str>) -> String {
        match detect(bytes, extension) {
            Err(CoreError::UnsupportedFormat(reason)) => reason,
            other => panic!("expected UnsupportedFormat, got {other:?}"),
        }
    }

    #[test]
    fn ole2_is_classified_by_its_root_streams_not_by_the_extension() {
        let doc = ole2_of(&["WordDocument", "1Table"]);
        let xls = ole2_of(&["Workbook"]);
        assert_eq!(detect(&doc, Some("xls")).unwrap(), SourceFormat::Doc);
        assert_eq!(detect(&xls, Some("doc")).unwrap(), SourceFormat::Xls);
        assert_eq!(
            detect(&ole2_of(&["Book"]), None).unwrap(),
            SourceFormat::Xls
        );
        // A Word document with an embedded workbook is still a Word document.
        let nested = ole2_of(&["WordDocument", "ObjectPool/_1/Workbook"]);
        assert_eq!(detect(&nested, None).unwrap(), SourceFormat::Doc);
    }

    #[test]
    fn other_ole2_files_are_refused_even_with_a_doc_extension() {
        let msg = ole2_of(&["__properties_version1.0", "__substg1.0_0037001F"]);
        let ppt = ole2_of(&["PowerPoint Document", "Current User"]);
        // The name appears only inside a nested storage, where the old byte scan found it.
        let msg_with_doc = ole2_of(&["__properties_version1.0", "__attach/WordDocument"]);
        for bytes in [msg, ppt, msg_with_doc] {
            assert!(
                unsupported_reason(&bytes, Some("doc")).contains("neither a Word nor an Excel")
            );
        }
        assert!(
            unsupported_reason(&ole2_of(&["WordDocument", "Workbook"]), None).contains("same time")
        );
    }

    #[test]
    fn encrypted_office_packages_say_so() {
        let bytes = ole2_of(&["EncryptionInfo", "EncryptedPackage"]);
        assert!(unsupported_reason(&bytes, Some("docx")).contains("password-protected"));
    }

    #[test]
    fn damaged_ole2_containers_fail_without_panicking() {
        let doc = ole2_of(&["WordDocument", "1Table"]);
        for cut in [8, 511] {
            assert!(matches!(
                detect(&doc[..cut], Some("doc")),
                Err(CoreError::UnsupportedFormat(_))
            ));
        }
        assert!(matches!(
            detect(&doc[..1024], Some("doc")),
            Err(CoreError::MalformedArchive(_))
        ));
        // Every single-byte corruption of the header and first sectors must return, not hang.
        for at in 8..1536 {
            for value in [0x00, 0xFF] {
                let mut mutated = doc.clone();
                mutated[at] = value;
                let _ = detect(&mutated, Some("doc"));
            }
        }
    }

    #[test]
    fn macro_and_template_variants_convert_as_their_base_format() {
        let docm = zip_of(&[
            ("word/document.xml", b"<d/>"),
            ("word/vbaProject.bin", b"x"),
        ]);
        let xlsm = zip_of(&[("xl/workbook.xml", b"<w/>"), ("xl/vbaProject.bin", b"x")]);
        assert_eq!(detect(&docm, Some("docm")).unwrap(), SourceFormat::Docx);
        assert_eq!(detect(&docm, Some("dotm")).unwrap(), SourceFormat::Docx);
        assert_eq!(detect(&xlsm, Some("xlsm")).unwrap(), SourceFormat::Xlsx);
        let xlsb = zip_of(&[("xl/workbook.bin", b"x")]);
        assert!(unsupported_reason(&xlsb, Some("xlsb")).contains("XLSX"));
        let pptx = zip_of(&[("ppt/presentation.xml", b"<p/>")]);
        assert!(unsupported_reason(&pptx, Some("docx")).contains("PowerPoint"));
    }

    #[test]
    fn packages_with_two_identities_are_refused() {
        let odt_mime: &[u8] = b"application/vnd.oasis.opendocument.text";
        let docx: (&str, &[u8]) = ("word/document.xml", b"<d/>");
        let polyglots = [
            zip_of(&[docx, ("xl/workbook.xml", b"<w/>")]),
            zip_of(&[("mimetype", odt_mime), docx, ("content.xml", b"<c/>")]),
            zip_of(&[docx, ("content.xml", b"<template/>")]),
        ];
        for bytes in polyglots {
            assert!(unsupported_reason(&bytes, Some("docx")).contains("at the same time"));
        }
        // An OpenDocument package that lost its mimetype entry is not a UDF.
        let odf = zip_of(&[("content.xml", b"<c/>"), ("META-INF/manifest.xml", b"<m/>")]);
        assert!(detect(&odf, Some("odt")).is_err());
    }

    #[test]
    fn a_pdf_marker_inside_another_document_does_not_make_it_a_pdf() {
        let docx = zip_of(&[("note.txt", b"\n%PDF-1.7"), ("word/document.xml", b"<d/>")]);
        assert_eq!(detect(&docx, None).unwrap(), SourceFormat::Docx);
        let text = "Dilekçe ekinde %PDF-1.7 biçiminde dosya vardır.".as_bytes();
        assert_eq!(detect(text, Some("txt")).unwrap(), SourceFormat::Txt);
        let rtf = b"{\\rtf1 a\n%PDF-1.7}";
        assert_eq!(detect(rtf, None).unwrap(), SourceFormat::Rtf);

        assert_eq!(
            detect(b"\xEF\xBB\xBF%PDF-1.4\n", None).unwrap(),
            SourceFormat::Pdf
        );
        assert_eq!(
            detect(b"HTTP/1.1 200\r\n%PDF-1.4\n", None).unwrap(),
            SourceFormat::Pdf
        );
        assert_eq!(
            detect(b"\x00\x01mac\x00%PDF-1.4\n", None).unwrap(),
            SourceFormat::Pdf
        );
    }

    #[test]
    fn text_starting_with_bm_is_not_a_bitmap() {
        let text = "BM Genel Kurulu kararı uyarınca başvuru yapılmıştır.".as_bytes();
        assert_eq!(detect(text, Some("txt")).unwrap(), SourceFormat::Txt);
        let mut bmp = b"BM".to_vec();
        bmp.extend_from_slice(&[0x46, 0, 0, 0, 0, 0, 0, 0, 0x36, 0, 0, 0, 40, 0, 0, 0]);
        assert_eq!(detect(&bmp, Some("txt")).unwrap(), SourceFormat::Bmp);
    }
}
