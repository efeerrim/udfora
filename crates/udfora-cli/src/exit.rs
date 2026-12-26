//! Exit codes. They are part of the command-line contract and are listed in `udfora --help`.

use udfora_convert::{ConvertError, SOURCE_FORMATS};
use udfora_core::{CoreError, Locale};
use udfora_render::RenderError;
use udfora_udf::UdfError;

use crate::formats::libreoffice_would_help;

pub const OK: u8 = 0;
pub const ERROR: u8 = 1;
pub const USAGE: u8 = 2;
pub const VALIDATION: u8 = 3;
pub const OUTPUT_EXISTS: u8 = 4;
pub const UNSUPPORTED: u8 = 5;
pub const ENCRYPTED: u8 = 6;
pub const RENDERER: u8 = 7;
pub const SECURITY: u8 = 8;
pub const DAMAGED: u8 = 9;
pub const BATCH_FAILURES: u8 = 10;
/// The value shells use for a program stopped with Ctrl+C.
pub const CANCELLED: u8 = 130;

/// `(code, Turkish, English)`, shown in the help text.
const DOCUMENTED: [(u8, &str, &str); 12] = [
    (OK, "başarılı", "success"),
    (
        ERROR,
        "dosya okuma/yazma hatası veya beklenmeyen hata",
        "file read/write error or unexpected error",
    ),
    (USAGE, "komut satırı hatalı", "wrong command line"),
    (
        VALIDATION,
        "doğrulama başarısız. Otomatik modda dosya yazılmadı",
        "validation failed. Auto mode saved no file",
    ),
    (
        OUTPUT_EXISTS,
        "çıktı dosyası zaten var",
        "the output file already exists",
    ),
    (
        UNSUPPORTED,
        "dosya türü veya mod desteklenmiyor",
        "unsupported file type or mode",
    ),
    (
        ENCRYPTED,
        "belge parola korumalı",
        "the document is password-protected",
    ),
    (
        RENDERER,
        "LibreOffice gerekli ama yok ya da çalışmadı",
        "LibreOffice is needed but missing, or it failed",
    ),
    (
        SECURITY,
        "belge güvenlik sınırlarını aştı",
        "the document exceeded a security limit",
    ),
    (
        DAMAGED,
        "belge bozuk veya okunamıyor",
        "the document is damaged or unreadable",
    ),
    (
        BATCH_FAILURES,
        "toplu dönüştürmede en az bir dosya başarısız",
        "at least one file of a batch failed",
    ),
    (CANCELLED, "iptal edildi (Ctrl+C)", "cancelled (Ctrl+C)"),
];

pub fn help_section(locale: Locale) -> String {
    let mut out = match locale {
        Locale::Tr => String::from("Çıkış kodları:"),
        Locale::En => String::from("Exit codes:"),
    };
    for (code, tr, en) in DOCUMENTED {
        let text = match locale {
            Locale::Tr => tr,
            Locale::En => en,
        };
        out.push_str(&format!("\n  {code:>3}  {text}"));
    }
    out
}

pub fn for_convert_error(err: &ConvertError) -> u8 {
    match err {
        ConvertError::Core(inner) => for_core_error(inner),
        ConvertError::Udf(inner) => for_udf_error(inner),
        ConvertError::Render(RenderError::LimitExceeded(_)) => SECURITY,
        ConvertError::Render(RenderError::InvalidPdf(_))
        | ConvertError::Model(_)
        | ConvertError::InvalidDocx(_)
        | ConvertError::InvalidPdf(_)
        | ConvertError::InvalidDocument(_) => DAMAGED,
        ConvertError::Render(_) => ERROR,
        ConvertError::EncryptedDocument => ENCRYPTED,
        ConvertError::UnsupportedModeForFormat { format, mode, .. } => {
            let known = SOURCE_FORMATS.iter().find(|f| f.display_name() == format);
            if mode == "auto" && known.is_some_and(|f| libreoffice_would_help(*f)) {
                RENDERER
            } else {
                UNSUPPORTED
            }
        }
        ConvertError::EditableModeRequiresTextLayer | ConvertError::InputAlreadyUdf => UNSUPPORTED,
        ConvertError::LocalRendererUnavailable(_) => RENDERER,
        ConvertError::ValidationFailed(_) => VALIDATION,
        ConvertError::Cancelled => CANCELLED,
    }
}

pub fn for_udf_error(err: &UdfError) -> u8 {
    match err {
        UdfError::Core(inner) => for_core_error(inner),
        UdfError::Serialization(_) | UdfError::ArchiveWrite(_) => ERROR,
        _ => DAMAGED,
    }
}

fn for_core_error(err: &CoreError) -> u8 {
    match err {
        CoreError::Io(_) => ERROR,
        CoreError::SecurityLimitExceeded(_) | CoreError::UnsafeArchiveEntry(_) => SECURITY,
        CoreError::OutputAlreadyExists | CoreError::OutputMatchesInput => OUTPUT_EXISTS,
        CoreError::UnsupportedFormat(_) => UNSUPPORTED,
        CoreError::MalformedArchive(_) | CoreError::InvalidInput(_) => DAMAGED,
    }
}
