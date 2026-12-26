//! File extensions, MIME types and Apple type identifiers of every convertible source format.

use udfora_core::{Locale, SourceFormat};

/// How an operating system recognises one source format.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FormatAssociation {
    /// Lowercase, without the dot; the usual extension comes first.
    pub extensions: &'static [&'static str],
    /// Names used by shared-mime-info, including older aliases still shipped by distributions.
    pub mime_types: &'static [&'static str],
    pub apple_types: &'static [&'static str],
}

/// Every format Udfora can convert to UDF, in the order it is shown to users.
pub fn source_formats() -> impl Iterator<Item = SourceFormat> {
    std::iter::successors(Some(SourceFormat::Docx), |format| next_format(*format))
}

/// Has no wildcard arm on purpose: a format added to the engine does not compile until it is
/// placed in the list and gets an entry in [`association`].
fn next_format(format: SourceFormat) -> Option<SourceFormat> {
    match format {
        SourceFormat::Docx => Some(SourceFormat::Doc),
        SourceFormat::Doc => Some(SourceFormat::Odt),
        SourceFormat::Odt => Some(SourceFormat::Rtf),
        SourceFormat::Rtf => Some(SourceFormat::Txt),
        SourceFormat::Txt => Some(SourceFormat::Html),
        SourceFormat::Html => Some(SourceFormat::Pages),
        SourceFormat::Pages => Some(SourceFormat::Pdf),
        SourceFormat::Pdf => Some(SourceFormat::Xlsx),
        SourceFormat::Xlsx => Some(SourceFormat::Xls),
        SourceFormat::Xls => Some(SourceFormat::Ods),
        SourceFormat::Ods => Some(SourceFormat::Png),
        SourceFormat::Png => Some(SourceFormat::Jpeg),
        SourceFormat::Jpeg => Some(SourceFormat::Tiff),
        SourceFormat::Tiff => Some(SourceFormat::Bmp),
        SourceFormat::Bmp => Some(SourceFormat::Webp),
        SourceFormat::Webp => cfg!(feature = "heic").then_some(SourceFormat::Heic),
        SourceFormat::Heic | SourceFormat::Udf => None,
    }
}

/// Returns `None` for UDF itself and inputs disabled in this build.
pub fn association(format: SourceFormat) -> Option<FormatAssociation> {
    let (extensions, mime_types, apple_types): (
        &'static [&'static str],
        &'static [&'static str],
        &'static [&'static str],
    ) = match format {
        SourceFormat::Udf => return None,
        SourceFormat::Heic if !cfg!(feature = "heic") => return None,
        SourceFormat::Docx => (
            &["docx"],
            &["application/vnd.openxmlformats-officedocument.wordprocessingml.document"],
            &["org.openxmlformats.wordprocessingml.document"],
        ),
        SourceFormat::Doc => (
            &["doc"],
            &["application/msword"],
            &["com.microsoft.word.doc"],
        ),
        SourceFormat::Odt => (
            &["odt"],
            &["application/vnd.oasis.opendocument.text"],
            &["org.oasis-open.opendocument.text"],
        ),
        SourceFormat::Rtf => (&["rtf"], &["application/rtf", "text/rtf"], &["public.rtf"]),
        SourceFormat::Txt => (&["txt"], &["text/plain"], &["public.plain-text"]),
        SourceFormat::Html => (
            &["html", "htm", "xhtml"],
            &["text/html", "application/xhtml+xml"],
            &["public.html", "public.xhtml"],
        ),
        SourceFormat::Pages => (
            &["pages"],
            &[
                "application/vnd.apple.pages",
                "application/x-iwork-pages-sffpages",
            ],
            &["com.apple.iwork.pages.sffpages"],
        ),
        SourceFormat::Pdf => (&["pdf"], &["application/pdf"], &["com.adobe.pdf"]),
        SourceFormat::Xlsx => (
            &["xlsx"],
            &["application/vnd.openxmlformats-officedocument.spreadsheetml.sheet"],
            &["org.openxmlformats.spreadsheetml.sheet"],
        ),
        SourceFormat::Xls => (
            &["xls"],
            &["application/vnd.ms-excel"],
            &["com.microsoft.excel.xls"],
        ),
        SourceFormat::Ods => (
            &["ods"],
            &["application/vnd.oasis.opendocument.spreadsheet"],
            &["org.oasis-open.opendocument.spreadsheet"],
        ),
        SourceFormat::Png => (&["png"], &["image/png"], &["public.png"]),
        SourceFormat::Jpeg => (&["jpg", "jpeg"], &["image/jpeg"], &["public.jpeg"]),
        SourceFormat::Tiff => (&["tiff", "tif"], &["image/tiff"], &["public.tiff"]),
        SourceFormat::Bmp => (
            &["bmp"],
            &["image/bmp", "image/x-ms-bmp"],
            &["com.microsoft.bmp"],
        ),
        SourceFormat::Webp => (&["webp"], &["image/webp"], &["org.webmproject.webp"]),
        SourceFormat::Heic => (
            &["heic", "heif"],
            &["image/heic", "image/heif"],
            &["public.heic", "public.heif"],
        ),
    };
    Some(FormatAssociation {
        extensions,
        mime_types,
        apple_types,
    })
}

/// Extension hints for file pickers and discovery. Input bytes decide the actual format.
pub fn format_for_extension(extension: &str) -> Option<SourceFormat> {
    source_formats().find(|&format| {
        association(format).is_some_and(|a| {
            a.extensions
                .iter()
                .any(|e| e.eq_ignore_ascii_case(extension))
        })
    })
}

pub fn all_extensions() -> Vec<&'static str> {
    collect(|a| a.extensions)
}

pub(crate) fn all_mime_types() -> Vec<&'static str> {
    collect(|a| a.mime_types)
}

pub(crate) fn all_apple_types() -> Vec<&'static str> {
    collect(|a| a.apple_types)
}

fn collect(field: impl Fn(&FormatAssociation) -> &'static [&'static str]) -> Vec<&'static str> {
    source_formats()
        .filter_map(association)
        .flat_map(|a| field(&a).iter().copied())
        .collect()
}

/// Explains the subset handled by the single-page HEIF decoder.
pub fn heic_message(locale: Locale) -> &'static str {
    if !cfg!(feature = "heic") {
        return match locale {
            Locale::Tr => "Bu sürümde HEIC/HEIF çözücüsü yok. Fotoğrafı PNG olarak dışa aktarın.",
            Locale::En => "This build omits the HEIC/HEIF decoder. Export the photo as a PNG.",
        };
    }
    match locale {
        Locale::Tr => {
            "HEIC/HEIF için yalnızca tek bir durağan HEVC fotoğrafı desteklenir. Diğer dosyalardaki her fotoğrafı ayrı bir PNG olarak dışa aktarın."
        }
        Locale::En => {
            "HEIC/HEIF support covers one still HEVC photo. For other files, export each photo as a separate PNG."
        }
    }
}
