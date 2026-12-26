//! OS integration for Udfora: opening `.udf` files, file-manager menus and result notifications.
//!
//! Everything runs on demand and exits; nothing in this crate starts a background service.

mod escape;
mod formats;
mod install;
mod linux;
mod macos;
mod notify;
mod open_udf;
mod windows;

use serde::{Deserialize, Serialize};
use thiserror::Error;
use udfora_core::Locale;

pub use formats::{
    FormatAssociation, all_extensions, association, format_for_extension, heic_message,
    source_formats,
};
pub use install::{
    MenuFile, MenuSystem, RemovedMenu, install_menu, uninstall_menu, write_menu_files,
};
pub use linux::{generate_kde_servicemenu, generate_nautilus_scripts, generate_nemo_actions};
pub use macos::generate_quick_action;
pub use notify::{notify, notify_result};
pub use open_udf::{open_output_folder, open_udf_in_default_app, open_verified_udf, udf_digest};
pub use windows::{encode_reg_utf16le_bom, generate_windows_classic_reg};

/// Why a program path cannot be written into a menu entry.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PathProblem {
    NotFound,
    NotUnicode,
    ControlCharacter,
    /// A quote, a percent sign or a trailing backslash in a Windows path.
    WindowsCharacter,
}

impl PathProblem {
    pub fn text(self, locale: Locale) -> &'static str {
        match (self, locale) {
            (Self::NotFound, Locale::Tr) => "program bulunamadı",
            (Self::NotFound, Locale::En) => "the program was not found",
            (Self::NotUnicode, Locale::Tr) => "yol geçerli Unicode değil",
            (Self::NotUnicode, Locale::En) => "the path is not valid Unicode",
            (Self::ControlCharacter, Locale::Tr) => "yolda denetim karakteri var",
            (Self::ControlCharacter, Locale::En) => "the path contains a control character",
            (Self::WindowsCharacter, Locale::Tr) => {
                "yolda \" veya % işareti olamaz ve yol \\ ile bitemez"
            }
            (Self::WindowsCharacter, Locale::En) => {
                "the path must not contain \" or % or end with \\"
            }
        }
    }
}

#[derive(Debug, Error)]
pub enum PlatformError {
    #[error("The saved UDF has changed since conversion. It was not opened.")]
    OutputChanged,
    #[error(
        "No UDF application is configured. Use Open With and choose UYAP Editor or another UDF application."
    )]
    NoUdfAssociation,
    #[cfg(target_os = "linux")]
    #[error(
        "The default UDF application could not be verified. The file was saved. Try Open With."
    )]
    AssociationUnverified,
    #[error("Could not open the output folder.")]
    FolderOpenFailed,
    #[error(
        "could not open the UDF file with the default application (is UYAP Editor or another .udf program installed?): {0}"
    )]
    OpenFailed(String),

    #[error("file does not exist or is not a regular file: {0}")]
    MissingFile(String),

    #[error("the file is not a real UDF document, so it was not opened: {0}")]
    NotUdfFile(String),

    #[error("this program path cannot be used in a menu entry: {}", .0.text(Locale::En))]
    InvalidProgramPath(PathProblem),

    #[error("a file that Udfora did not create is in the way and was left untouched: {0}")]
    ForeignFile(String),

    #[error("menu integration is not available on this system")]
    UnsupportedSystem,

    #[error("no desktop notification service is available")]
    NotificationUnavailable,

    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),

    #[error(transparent)]
    Core(#[from] udfora_core::CoreError),
}

pub type Result<T> = std::result::Result<T, PlatformError>;

impl PlatformError {
    pub fn message(&self, locale: Locale) -> String {
        if locale == Locale::En {
            return self.to_string();
        }
        match self {
            Self::OutputChanged => "Kaydedilen UDF dönüşümden sonra değişti. Dosya açılmadı.".to_string(),
            Self::NoUdfAssociation => "UDF uygulaması bulunamadı. Birlikte Aç menüsünden UYAP Editörü’nü veya uygun bir uygulamayı seçin.".to_string(),
            #[cfg(target_os = "linux")]
            Self::AssociationUnverified => "Varsayılan UDF uygulaması doğrulanamadı. Dosya kaydedildi. Birlikte Aç seçeneğini deneyin.".to_string(),
            Self::FolderOpenFailed => "Çıktı klasörü açılamadı.".to_string(),
            Self::OpenFailed(detail) => format!(
                "UDF dosyası varsayılan uygulamayla açılamadı (UYAP Editör veya başka bir .udf programı kurulu mu?): {detail}"
            ),
            Self::MissingFile(path) => format!("dosya yok ya da normal bir dosya değil: {path}"),
            Self::NotUdfFile(path) => {
                format!("dosya gerçek bir UDF belgesi olmadığı için açılmadı: {path}")
            }
            Self::InvalidProgramPath(problem) => format!(
                "bu program yolu menü kaydında kullanılamaz: {}",
                problem.text(locale)
            ),
            Self::ForeignFile(path) => {
                format!("aynı adda, Udfora'nın oluşturmadığı bir dosya var; dokunulmadı: {path}")
            }
            Self::UnsupportedSystem => "bu sistemde menü entegrasyonu yok".to_string(),
            Self::NotificationUnavailable => "masaüstü bildirim hizmeti bulunamadı".to_string(),
            Self::Io(err) => format!("dosya okuma/yazma hatası: {err}"),
            Self::Core(err) => format!("dosya işlenemedi: {err}"),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ContextMenuAction {
    ConvertToUdf,
    ConvertToUdfAndOpen,
}

impl ContextMenuAction {
    pub const ALL: [Self; 2] = [Self::ConvertToUdf, Self::ConvertToUdfAndOpen];

    pub fn label(self, locale: Locale) -> &'static str {
        match (self, locale) {
            (Self::ConvertToUdf, Locale::En) => "Convert to UDF",
            (Self::ConvertToUdf, Locale::Tr) => "UDF'ye dönüştür",
            (Self::ConvertToUdfAndOpen, Locale::En) => "Convert to UDF and Open",
            (Self::ConvertToUdfAndOpen, Locale::Tr) => "UDF'ye dönüştür ve aç",
        }
    }

    /// Fixed CLI arguments placed before the selected files.
    ///
    /// The menu asks for `auto` because one entry serves images and scans as well as text
    /// documents. `--notify` reports the chosen mode and any failure: a file manager has no
    /// terminal, so without it a refused conversion would look like nothing happened.
    pub(crate) fn cli_arguments(self, locale: Locale) -> String {
        let open = match self {
            Self::ConvertToUdf => "",
            Self::ConvertToUdfAndOpen => " --open",
        };
        format!(
            "convert --mode auto --lang {}{open} --notify --",
            locale.code()
        )
    }
}
