//! User-visible wording in Turkish and English, including every failure the engine can report.

use std::io::ErrorKind;

use udfora_convert::{ConvertError, detect_local_libreoffice};
use udfora_core::{ConversionMode, CoreError, Locale};
use udfora_render::RenderError;
use udfora_udf::UdfError;

pub fn tr<'a>(locale: Locale, turkish: &'a str, english: &'a str) -> &'a str {
    match locale {
        Locale::Tr => turkish,
        Locale::En => english,
    }
}

/// Turkish writes the sign in front of the number.
pub fn percent(locale: Locale, value: f64, decimals: usize) -> String {
    match locale {
        Locale::Tr => format!("%{value:.decimals$}").replace('.', ","),
        Locale::En => format!("{value:.decimals$}%"),
    }
}

pub fn file_size(locale: Locale, bytes: u64) -> String {
    const KB: f64 = 1024.0;
    let bytes = bytes as f64;
    let size = if bytes < KB {
        format!("{bytes} B")
    } else if bytes < 10.0 * KB * KB {
        format!("{:.0} KB", bytes / KB)
    } else {
        format!("{:.1} MB", bytes / KB / KB)
    };
    match locale {
        Locale::Tr => size.replace('.', ","),
        Locale::En => size,
    }
}

pub fn unsafe_for_display(c: char) -> bool {
    c.is_control() || matches!(c, '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
}

/// Shortens a long file name in the middle, so its start and its extension stay readable.
pub fn elide_middle(name: &str, max_chars: usize) -> String {
    let safe: String = name
        .chars()
        .map(|c| if unsafe_for_display(c) { '�' } else { c })
        .collect();
    let name = safe.as_str();
    let count = name.chars().count();
    if count <= max_chars || max_chars < 8 {
        return name.to_string();
    }
    let tail = max_chars / 3;
    let head = max_chars - tail - 1;
    let start: String = name.chars().take(head).collect();
    let end: String = name.chars().skip(count - tail).collect();
    format!("{}…{}", start.trim_end(), end.trim_start())
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ModeChoice {
    #[default]
    Automatic,
    Editable,
    Visual,
}

impl ModeChoice {
    pub const ALL: [Self; 3] = [Self::Automatic, Self::Editable, Self::Visual];

    /// `None` leaves the decision to the local recommender.
    pub fn explicit(self) -> Option<ConversionMode> {
        match self {
            Self::Automatic => None,
            Self::Editable => Some(ConversionMode::Editable),
            Self::Visual => Some(ConversionMode::VisualPreservation),
        }
    }

    pub fn label(self, locale: Locale) -> &'static str {
        match self.explicit() {
            None => tr(locale, "Otomatik", "Automatic"),
            Some(mode) => mode.label(locale),
        }
    }

    pub fn description(self, locale: Locale) -> &'static str {
        match self {
            Self::Automatic => tr(
                locale,
                "Belgeyi bu bilgisayarda inceler, uygun biçimi seçer ve nedenini gösterir.",
                "Inspects the document on this computer, picks the fitting mode and shows why.",
            ),
            Self::Editable => tr(
                locale,
                "Metni UYAP Editörü’nde düzenleyebilirsiniz. Sayfa düzeni değişebilir.",
                "Edit the text in UYAP Editor. Page layout may change.",
            ),
            Self::Visual => tr(
                locale,
                "Sayfaları görüntü olarak saklar. Metin aranamaz ve düzenlenemez.",
                "Stores the pages as images. Text can be neither searched nor edited.",
            ),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FailureKind {
    OutputExists,
    NameExhausted,
    Unverified,
    OutputIsSource,
    Missing,
    ReadDenied,
    WriteDenied,
    DiskFull,
    NotAFile,
    Empty,
    LimitExceeded,
    Unsafe,
    Damaged,
    Encrypted,
    Heic,
    Unsupported,
    ModeUnavailable,
    Animation,
    Equation,
    PreviewUnverified,
    LayoutUnverified,
    ImagePrint,
    GlyphPrint,
    SpreadsheetPrint,
    PdfAppearance,
    OfficeMissing,
    OfficeFailed,
    NeedsTextLayer,
    AlreadyUdf,
    NoViewer,
    OpenFailed,
    OutputChanged,
    OutputFolder,
    FolderOpenFailed,
    Io,
    Internal,
}

/// Only local status codes belong in the detail field. A parser error can quote
/// arbitrary text, paths or private names from the document.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Failure {
    pub kind: FailureKind,
    pub technical: Option<String>,
}

impl Failure {
    pub fn new(kind: FailureKind) -> Self {
        Self {
            kind,
            technical: None,
        }
    }

    pub fn with_detail(kind: FailureKind, technical: impl Into<String>) -> Self {
        Self {
            kind,
            technical: Some(technical.into()),
        }
    }

    pub fn title(&self, locale: Locale) -> &'static str {
        let (turkish, english) = match self.kind {
            FailureKind::OutputExists => {
                ("Çıktı dosyası zaten var", "The output file already exists")
            }
            FailureKind::NameExhausted => (
                "Numaralı bir dosya adı bulunamadı",
                "No numbered file name was available",
            ),
            FailureKind::Unverified => {
                ("Belge doğrulanamadı", "The document could not be verified")
            }
            FailureKind::OutputIsSource => (
                "Çıktı, kaynak belgenin üzerine yazılamaz",
                "The output cannot replace the source document",
            ),
            FailureKind::Missing => ("Dosya bulunamadı", "The file was not found"),
            FailureKind::ReadDenied => (
                "Dosyayı okuma izniniz yok",
                "You do not have permission to read this file",
            ),
            FailureKind::WriteDenied => (
                "Bu klasöre yazma izniniz yok",
                "You do not have permission to write to this folder",
            ),
            FailureKind::DiskFull => ("Diskte yer kalmadı", "The disk is full"),
            FailureKind::NotAFile => ("Bu bir dosya değil", "This is not a file"),
            FailureKind::Empty => ("Dosya boş", "The file is empty"),
            FailureKind::LimitExceeded => (
                "Belge güvenlik sınırını aşıyor",
                "The document exceeds a safety limit",
            ),
            FailureKind::Unsafe => (
                "Belgede güvenli olmayan içerik var",
                "The document contains unsafe content",
            ),
            FailureKind::Damaged => (
                "Belge bozuk ya da eksik",
                "The document is damaged or incomplete",
            ),
            FailureKind::Encrypted => (
                "Belge parola korumalı",
                "The document is password-protected",
            ),
            FailureKind::Heic => (
                "Bu HEIC/HEIF dosyası desteklenmiyor",
                "Unsupported HEIC/HEIF file",
            ),
            FailureKind::Unsupported => (
                "Bu dosya türü desteklenmiyor",
                "This file type is not supported",
            ),
            FailureKind::ModeUnavailable => (
                "Seçtiğiniz biçim bu belgede kullanılamıyor",
                "The mode you chose is not available for this document",
            ),
            FailureKind::Animation => (
                "Görsel birden çok kare içeriyor",
                "The image contains multiple frames",
            ),
            FailureKind::Equation => (
                "Denklemin görünümü korunamıyor",
                "The equation cannot be preserved reliably",
            ),
            FailureKind::PreviewUnverified => (
                "Pages önizlemesi eksik olabilir",
                "The Pages preview may be incomplete",
            ),
            FailureKind::PdfAppearance => (
                "PDF’deki işaretler doğrulanamadı",
                "PDF annotations could not be verified",
            ),
            FailureKind::LayoutUnverified => (
                "Sayfa düzeni korunamıyor",
                "The page layout cannot be preserved reliably",
            ),
            FailureKind::ImagePrint => (
                "Görselin tamamı doğrulanamadı",
                "The full image could not be verified",
            ),
            FailureKind::GlyphPrint => (
                "Baskıda bir karakter eksik görünebilir",
                "A character may be missing in print",
            ),
            FailureKind::SpreadsheetPrint => (
                "Baskıda metin kesilebilir veya sayılar değişebilir",
                "Printing may truncate text or change numbers",
            ),
            FailureKind::OfficeMissing => ("LibreOffice gerekiyor", "LibreOffice is required"),
            FailureKind::OfficeFailed => (
                "LibreOffice belgeyi işleyemedi",
                "LibreOffice could not process the document",
            ),
            FailureKind::NeedsTextLayer => (
                "Belgede düzenlenebilir metin yok",
                "The document has no editable text",
            ),
            FailureKind::AlreadyUdf => (
                "Bu dosya zaten UDF biçiminde",
                "This file is already in UDF format",
            ),
            FailureKind::NoViewer => ("UDF dosyası açılamadı", "The UDF file could not be opened"),
            FailureKind::OpenFailed => {
                ("UDF uygulaması açılamadı", "Could not start the UDF viewer")
            }
            FailureKind::OutputChanged => (
                "Kaydedilen UDF doğrulanamadı",
                "Could not verify the saved UDF",
            ),
            FailureKind::OutputFolder => (
                "Çıktı klasörüne erişilemiyor",
                "The output folder is unavailable",
            ),
            FailureKind::FolderOpenFailed => ("Klasör açılamadı", "Could not open the folder"),
            FailureKind::Io => (
                "Dosya işlemi tamamlanamadı",
                "The file operation did not finish",
            ),
            FailureKind::Internal => (
                "Beklenmeyen bir hata oluştu",
                "An unexpected error occurred",
            ),
        };
        tr(locale, turkish, english)
    }

    pub fn advice(&self, locale: Locale) -> &'static str {
        let (turkish, english) = match self.kind {
            FailureKind::OutputExists => (
                "Var olan UDF korundu. Yeni bir adla dönüştürün veya Ayarlar’dan başka bir klasör seçin.",
                "The existing UDF was kept. Use a new name or choose another folder in Settings.",
            ),
            FailureKind::NameExhausted => (
                "Ayarlar’dan başka bir çıktı klasörü seçin ve yeniden deneyin.",
                "Choose another output folder in Settings and try again.",
            ),
            FailureKind::Unverified => (
                "Udfora dosya yazmadı. Kaynak belgeyi kendi uygulamasında kontrol edin ve yeni bir kopyasını deneyin.",
                "Udfora did not write a file. Check the original in its application and try a fresh copy.",
            ),
            FailureKind::OutputIsSource => (
                "Kaynak belgeler hiçbir zaman değiştirilmez. Belgeyi başka bir klasöre kopyalayıp yeniden deneyin.",
                "Source documents are never changed. Copy the document to another folder and try again.",
            ),
            FailureKind::Missing => (
                "Dosya taşınmış, silinmiş ya da bulunduğu sürücü çıkarılmış olabilir.",
                "The file may have been moved or deleted, or its drive may be disconnected.",
            ),
            FailureKind::ReadDenied => (
                "Dosyanın izinlerini denetleyin ya da dosyayı okuyabildiğiniz bir klasöre kopyalayın.",
                "Check the permissions of the file, or copy it to a folder you can read.",
            ),
            FailureKind::WriteDenied => (
                "Ayarlar’dan yazma izniniz olan bir çıktı klasörü seçin ve yeniden deneyin.",
                "Choose a writable output folder in Settings and try again.",
            ),
            FailureKind::DiskFull => (
                "Yer açıp yeniden deneyin. Yarım kalan bir dosya bırakılmadı.",
                "Free some space and try again. No partial file was left behind.",
            ),
            FailureKind::NotAFile => (
                "Klasörler eklenemez. İçindeki belgeleri seçin.",
                "Folders cannot be added. Select the documents inside.",
            ),
            FailureKind::Empty => (
                "Belgenin yeni bir kopyasını edinip yeniden deneyin.",
                "Get a new copy of the document and try again.",
            ),
            FailureKind::LimitExceeded => (
                "Dosya boyutu, sayfa sayısı ya da içerik, bilgisayarınızı korumak için konan sınırın üzerinde. Belgeyi bölüp yeniden deneyin.",
                "Its size, page count or content is above the limit that protects your computer. Split the document and try again.",
            ),
            FailureKind::Unsafe => (
                "Dosya bu nedenle açılmadı. Belgeyi gönderenden yeni bir kopya isteyin.",
                "The file was not opened for that reason. Ask the sender for a new copy.",
            ),
            FailureKind::Damaged => (
                "Belgeyi oluşturulduğu uygulamada açıp yeniden kaydedin, sonra tekrar deneyin.",
                "Open the document in the application that created it, save it again and retry.",
            ),
            FailureKind::Encrypted => (
                "Parolayı, belgenin oluşturulduğu uygulamada kaldırıp yeniden deneyin.",
                "Remove the password in the application that created the document and try again.",
            ),
            FailureKind::Heic => (
                udfora_platform::heic_message(Locale::Tr),
                udfora_platform::heic_message(Locale::En),
            ),
            FailureKind::Unsupported => (
                "Belgeyi kendi uygulamasında PDF olarak dışa aktarın. Fotoğraflar için PNG veya JPEG kullanın.",
                "Export the document as a PDF in its original application. For photos, use PNG or JPEG.",
            ),
            FailureKind::ModeUnavailable => (
                "Seçiminiz değiştirilmedi. Otomatik biçimi seçerek ya da diğer biçimle yeniden deneyin.",
                "Your choice was not changed. Try again with Automatic or with the other mode.",
            ),
            FailureKind::Animation => (
                "Kareleri ayrı görseller olarak dışa aktarın.",
                "Export the frames as separate still images.",
            ),
            FailureKind::Equation => (
                "Belgeyi PDF olarak dışa aktarın ve denklemi kontrol edin.",
                "Export the document as a PDF and check the equation.",
            ),
            FailureKind::PreviewUnverified => (
                "Tüm sayfaları dönüştürmek için Pages’ten PDF veya DOCX dışa aktarın.",
                "Export the document as a PDF or DOCX from Pages to include every page.",
            ),
            FailureKind::LayoutUnverified => (
                "Belgeyi PDF olarak dışa aktarın veya düzenlenebilir modu elle seçip sonucu kontrol edin.",
                "Export a PDF or select Editable mode and review the result.",
            ),
            FailureKind::ImagePrint => (
                "Belgenin bir kopyasında görselin kenarlarını, üstbilgiyi ve altbilgiyi kontrol edin. Düzenlenebilir modu seçerseniz sayfa düzenini gözden geçirin.",
                "Check the image edges, header and footer in a copy of the document. If you choose Editable, review the page layout.",
            ),
            FailureKind::GlyphPrint => (
                "Kaynak uygulamadan PDF dışa aktarın. Tüm karakterleri kontrol ettikten sonra bu PDF’yi dönüştürün.",
                "Export a PDF from the original application. Check all characters before converting that PDF.",
            ),
            FailureKind::SpreadsheetPrint => (
                "Sütunları genişletin, formülleri yeniden hesaplatıp dosyayı kaydedin ve baskı önizlemesini kontrol edin.",
                "Widen the columns, recalculate and save the workbook, then check the print preview.",
            ),
            FailureKind::OfficeMissing => (
                "Bu işlem için bilgisayarda LibreOffice kurulu olmalı. Kurduktan sonra yeniden deneyin ya da belgeyi PDF olarak kaydedip ekleyin.",
                "This needs LibreOffice installed on this computer. Install it and try again, or save the document as PDF and add that file.",
            ),
            FailureKind::OfficeFailed => (
                "Belgeyi kendi uygulamasında PDF olarak kaydedip o dosyayı ekleyin.",
                "Save the document as PDF in its own application and add that file.",
            ),
            FailureKind::NeedsTextLayer => (
                "Taranmış sayfalarda metin bulunmaz. Görsel Koruma ile yeniden deneyin.",
                "Scanned pages contain no text. Try again with Visual Preservation.",
            ),
            FailureKind::PdfAppearance => (
                "Form ve işaretleri görünür halde yeni bir PDF’ye yazdırın. Dönüştürmeden önce sayfaları kontrol edin.",
                "Print to a new PDF with all fields and marks visible. Check it before converting.",
            ),
            FailureKind::AlreadyUdf => (
                "Bu dosyayı doğrudan UYAP Editörü’nde açabilirsiniz.",
                "You can open this file directly in UYAP Editor.",
            ),
            FailureKind::NoViewer => (
                "Dönüştürme tamamlandı. Çıktı klasöründe dosyaya sağ tıklayıp Birlikte Aç menüsünden UYAP Editörü’nü veya uygun bir uygulamayı seçin.",
                "Conversion succeeded. In the output folder, right-click the file and use Open With to select UYAP Editor or another UDF viewer.",
            ),
            FailureKind::OpenFailed => (
                "UDF kaydedildi. Dosyayı UYAP Editörü içinden açmayı deneyin.",
                "The UDF was saved. Try opening the file from UYAP Editor.",
            ),
            FailureKind::OutputChanged => (
                "Dosya değişmiş, taşınmış veya silinmiş olabilir. Çıktı klasörünü kontrol edin. Gerekirse kaynak belgeyi yeniden dönüştürün.",
                "The file may have changed, moved or been deleted. Check the output folder and convert the source again if needed.",
            ),
            FailureKind::OutputFolder => (
                "Ayarlar’dan erişebildiğiniz bir klasör seçin veya kaynak belgenin yanına kaydedin.",
                "Choose an available folder in Settings or save beside the source document.",
            ),
            FailureKind::FolderOpenFailed => (
                "Çıktı klasörünün yerinde olduğunu ve dosya yöneticisinde açılabildiğini kontrol edin.",
                "Check that the folder exists and can be opened in your file manager.",
            ),
            FailureKind::Io => (
                "Sürücünün bağlı olduğunu denetleyip yeniden deneyin.",
                "Check that the drive is connected and try again.",
            ),
            FailureKind::Internal => (
                "Kaynak belge değişmedi. Yeniden deneyin. Hata sürerse kişisel bilgi paylaşmadan bildirin.",
                "The source was unchanged. Try again. If the error persists, report it without sharing private information.",
            ),
        };
        tr(locale, turkish, english)
    }

    fn from_io(error: &std::io::Error) -> Self {
        let kind = match error.kind() {
            ErrorKind::NotFound => FailureKind::Missing,
            ErrorKind::PermissionDenied => FailureKind::ReadDenied,
            ErrorKind::ReadOnlyFilesystem => FailureKind::WriteDenied,
            ErrorKind::StorageFull | ErrorKind::QuotaExceeded => FailureKind::DiskFull,
            _ => FailureKind::Io,
        };
        Self::with_detail(kind, format!("io.{:?}", error.kind()))
    }
}

impl From<&CoreError> for Failure {
    fn from(error: &CoreError) -> Self {
        let kind = match error {
            CoreError::Io(e) => return Self::from_io(e),
            CoreError::OutputAlreadyExists => return Self::new(FailureKind::OutputExists),
            CoreError::OutputMatchesInput => return Self::new(FailureKind::OutputIsSource),
            CoreError::SecurityLimitExceeded(_) => FailureKind::LimitExceeded,
            CoreError::UnsafeArchiveEntry(_) => FailureKind::Unsafe,
            CoreError::MalformedArchive(_) => FailureKind::Damaged,
            CoreError::UnsupportedFormat(detail) if detail.starts_with("HEIC") => {
                return Self::new(FailureKind::Heic);
            }
            CoreError::UnsupportedFormat(_) => FailureKind::Unsupported,
            CoreError::InvalidInput(detail) if detail.contains("empty") => {
                return Self::new(FailureKind::Empty);
            }
            CoreError::InvalidInput(detail) if detail.contains("not a regular file") => {
                return Self::new(FailureKind::NotAFile);
            }
            CoreError::InvalidInput(_) => FailureKind::Damaged,
        };
        Self::new(kind)
    }
}

impl From<&RenderError> for Failure {
    fn from(error: &RenderError) -> Self {
        let kind = match error {
            RenderError::LimitExceeded(_) => FailureKind::LimitExceeded,
            RenderError::InvalidPdf(_) | RenderError::CompareFailed(_) => FailureKind::Damaged,
            RenderError::Cancelled | RenderError::EncodeFailed(_) => FailureKind::Internal,
        };
        Self::new(kind)
    }
}

impl From<&UdfError> for Failure {
    fn from(error: &UdfError) -> Self {
        match error {
            UdfError::Core(e) => Self::from(e),
            UdfError::ArchiveWrite(_) | UdfError::Serialization(_) => {
                Self::new(FailureKind::Internal)
            }
            _ => Self::new(FailureKind::Damaged),
        }
    }
}

impl From<&ConvertError> for Failure {
    fn from(error: &ConvertError) -> Self {
        let kind = match error {
            ConvertError::Core(e) => return Self::from(e),
            ConvertError::Udf(e) => return Self::from(e),
            ConvertError::Render(e) => return Self::from(e),
            ConvertError::EncryptedDocument => return Self::new(FailureKind::Encrypted),
            ConvertError::EditableModeRequiresTextLayer => {
                return Self::new(FailureKind::NeedsTextLayer);
            }
            ConvertError::InputAlreadyUdf => return Self::new(FailureKind::AlreadyUdf),
            ConvertError::Model(_)
            | ConvertError::InvalidDocx(_)
            | ConvertError::InvalidPdf(_)
            | ConvertError::InvalidDocument(_) => FailureKind::Damaged,
            ConvertError::UnsupportedModeForFormat { format, mode, .. } if mode == "visual" => {
                match format.as_str() {
                    "PNG" | "WEBP" => FailureKind::Animation,
                    "DOCX" => FailureKind::Equation,
                    _ => FailureKind::ModeUnavailable,
                }
            }
            ConvertError::UnsupportedModeForFormat { .. } => FailureKind::ModeUnavailable,
            ConvertError::ValidationFailed(code) if code == "pages.preview_unverified" => {
                return Self::new(FailureKind::PreviewUnverified);
            }
            ConvertError::ValidationFailed(code)
                if code.contains("pdf.appearance_unverified") || code.contains("pdf.xfa_form") =>
            {
                return Self::new(FailureKind::PdfAppearance);
            }
            ConvertError::ValidationFailed(code)
                if matches!(
                    code.as_str(),
                    "auto.incomplete_source"
                        | "spreadsheet.source_unverified"
                        | "pdf.pages_missing"
                        | "pdf.structure_repaired"
                        | "pdf.page_content_unreadable"
                ) =>
            {
                return Self::new(FailureKind::Damaged);
            }
            ConvertError::ValidationFailed(code)
                if code.contains("office.print_glyph_unverified") =>
            {
                return Self::new(FailureKind::GlyphPrint);
            }
            ConvertError::ValidationFailed(code)
                if code.contains("docx.print_image_clipped")
                    || code.contains("docx.print_image_unverified") =>
            {
                return Self::new(FailureKind::ImagePrint);
            }
            ConvertError::ValidationFailed(code)
                if code == "spreadsheet.print_unverified"
                    || code.contains("spreadsheet.print_clipped")
                    || code.contains("spreadsheet.print_number_unverified") =>
            {
                return Self::new(FailureKind::SpreadsheetPrint);
            }
            ConvertError::ValidationFailed(code) if code == "auto.layout_unverified" => {
                return Self::new(FailureKind::LayoutUnverified);
            }
            ConvertError::LocalRendererUnavailable(_) if detect_local_libreoffice().is_none() => {
                return Self::new(FailureKind::OfficeMissing);
            }
            ConvertError::LocalRendererUnavailable(_) => FailureKind::OfficeFailed,
            ConvertError::ValidationFailed(_) => return Self::new(FailureKind::Unverified),
            ConvertError::Cancelled => FailureKind::Internal,
        };
        Self::new(kind)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn file_sizes_read_naturally_in_both_languages() {
        assert_eq!(file_size(Locale::Tr, 12), "12 B");
        assert_eq!(file_size(Locale::Tr, 24 * 1024), "24 KB");
        assert_eq!(file_size(Locale::Tr, 13_000_000), "12,4 MB");
        assert_eq!(file_size(Locale::En, 13_000_000), "12.4 MB");
    }

    #[test]
    fn long_names_keep_their_start_and_extension() {
        let name = format!("{}.docx", "Bilirkişi raporu ".repeat(20));
        let short = elide_middle(&name, 32);
        assert!(short.chars().count() <= 32);
        assert!(short.starts_with("Bilirkişi raporu"));
        assert!(short.ends_with(".docx"));
        assert_eq!(elide_middle("kısa.pdf", 32), "kısa.pdf");
        assert_eq!(elide_middle("a\nb\u{202e}.txt", 32), "a�b�.txt");
    }

    #[test]
    fn percent_signs_follow_the_language() {
        assert_eq!(percent(Locale::Tr, 87.5, 1), "%87,5");
        assert_eq!(percent(Locale::En, 87.5, 1), "87.5%");
    }

    #[test]
    fn verification_failures_do_not_offer_an_unavailable_cli_override() {
        for (code, kind) in [
            (
                "spreadsheet.print_number_unverified",
                FailureKind::SpreadsheetPrint,
            ),
            ("spreadsheet.print_clipped", FailureKind::SpreadsheetPrint),
            ("docx.print_image_clipped", FailureKind::ImagePrint),
            ("office.print_glyph_unverified", FailureKind::GlyphPrint),
            ("docx.print_image_unverified", FailureKind::ImagePrint),
            ("pdf.appearance_unverified", FailureKind::PdfAppearance),
            ("other.check", FailureKind::Unverified),
        ] {
            for message in [
                code.to_string(),
                format!(
                    "{code} (output not written; retry with --allow-degraded only after manual review)"
                ),
            ] {
                let failure = Failure::from(&ConvertError::ValidationFailed(message));
                assert_eq!(failure.kind, kind, "{code}");
                assert_eq!(failure.technical, None);
                assert_ne!(failure.advice(Locale::Tr), failure.advice(Locale::En));
            }
        }
    }

    #[test]
    fn engine_errors_become_the_matching_explanation() {
        for error in [
            ConvertError::InvalidDocument("özel kayıt".into()),
            ConvertError::from(CoreError::UnsafeArchiveEntry("../ad-soyad".into())),
        ] {
            assert_eq!(Failure::from(&error).technical, None);
        }
        let core = |e: CoreError| Failure::from(&ConvertError::from(e)).kind;
        let io = |kind| core(CoreError::Io(std::io::Error::from(kind)));
        assert_eq!(io(ErrorKind::PermissionDenied), FailureKind::ReadDenied);
        assert_eq!(io(ErrorKind::NotFound), FailureKind::Missing);
        assert_eq!(io(ErrorKind::StorageFull), FailureKind::DiskFull);
        assert_eq!(
            core(CoreError::OutputAlreadyExists),
            FailureKind::OutputExists
        );
        assert_eq!(
            core(CoreError::UnsupportedFormat("HEIC/HEIF sequence".into())),
            FailureKind::Heic
        );
        assert_eq!(
            core(CoreError::SecurityLimitExceeded("x".into())),
            FailureKind::LimitExceeded
        );
        assert_eq!(
            Failure::from(&ConvertError::EditableModeRequiresTextLayer).kind,
            FailureKind::NeedsTextLayer
        );
    }

    #[test]
    fn the_real_engine_messages_for_heic_empty_and_folder_are_recognized() {
        use udfora_core::SecurityLimits;
        use udfora_core::io_safe::read_file_bounded;

        let limits = SecurityLimits::default();
        let mut heic = vec![0, 0, 0, 24];
        heic.extend_from_slice(b"ftyphevc\0\0\0\0mif1heic");
        let error = udfora_core::detect_format_from_bytes(&heic, &limits).unwrap_err();
        assert_eq!(Failure::from(&error).kind, FailureKind::Heic);

        let error = udfora_core::detect_format_from_bytes(&[], &limits).unwrap_err();
        assert_eq!(Failure::from(&error).kind, FailureKind::Empty);

        let dir = tempfile::tempdir().unwrap();
        let error = read_file_bounded(dir.path(), 1024).unwrap_err();
        assert_eq!(Failure::from(&error).kind, FailureKind::NotAFile);
    }
}
