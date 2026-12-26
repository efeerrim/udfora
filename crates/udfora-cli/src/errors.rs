//! Plain-language explanations of engine errors.

use std::io;

use udfora_convert::{ConvertError, SOURCE_FORMATS, detect_local_libreoffice};
use udfora_core::{CoreError, Locale, SourceFormat};
use udfora_platform::heic_message;
use udfora_render::RenderError;
use udfora_udf::UdfError;

use crate::formats::libreoffice_would_help;
use crate::output::{pick, printable};

/// What happened and what to do about it, plus the engine's own wording for support requests.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Explanation {
    /// Never contains text or names taken from the document.
    pub summary: String,
    /// English, because it comes from the engine and its libraries.
    pub detail: Option<String>,
}

impl Explanation {
    fn new(summary: impl Into<String>) -> Self {
        Self {
            summary: summary.into(),
            detail: None,
        }
    }

    fn with_detail(summary: impl Into<String>, detail: &str) -> Self {
        Self {
            summary: summary.into(),
            detail: Some(printable(detail)),
        }
    }

    pub fn text(&self, locale: Locale) -> String {
        match &self.detail {
            Some(detail) => format!(
                "{} ({}: {detail})",
                self.summary,
                pick(locale, "teknik ayrıntı", "technical detail")
            ),
            None => self.summary.clone(),
        }
    }
}

pub fn explain(err: &ConvertError, locale: Locale) -> Explanation {
    let say = |tr: &str, en: &str| Explanation::new(pick(locale, tr, en));
    let say_with =
        |tr: &str, en: &str, detail: &str| Explanation::with_detail(pick(locale, tr, en), detail);
    match err {
        ConvertError::Core(inner) => explain_core(inner, locale),
        ConvertError::Udf(inner) => explain_udf(inner, locale),
        ConvertError::Model(inner) => say_with(
            "Belgenin yapısı UDF'ye aktarılamadı.",
            "The structure of the document could not be carried over to UDF.",
            &inner.to_string(),
        ),
        ConvertError::Render(RenderError::LimitExceeded(detail)) => security(locale, detail),
        ConvertError::Render(RenderError::InvalidPdf(detail))
        | ConvertError::InvalidPdf(detail)
        | ConvertError::InvalidDocx(detail)
        | ConvertError::InvalidDocument(detail) => damaged(locale, detail),
        ConvertError::Render(inner) => say_with(
            "Sayfa görüntüsü oluşturulamadı.",
            "The page image could not be created.",
            &inner.to_string(),
        ),
        ConvertError::EncryptedDocument => say(
            "Belge parola korumalı. Parolasız bir kopyasını kaydedip yeniden deneyin.",
            "The document is password-protected. Save a copy without the password and try again.",
        ),
        ConvertError::UnsupportedModeForFormat {
            format,
            mode,
            reason,
        } => explain_mode(format, mode, reason, locale),
        ConvertError::LocalRendererUnavailable(detail) => {
            if detect_local_libreoffice().is_none() {
                libreoffice_missing(locale)
            } else {
                say_with(
                    "LibreOffice bu belgeyi işleyemedi.",
                    "LibreOffice could not process this document.",
                    detail,
                )
            }
        }
        ConvertError::EditableModeRequiresTextLayer => say(
            "PDF'de metin yok, büyük olasılıkla taranmış bir belge. Sayfaları görüntü olarak aktarmak için --mode visual kullanın.",
            "The PDF contains no text and is probably a scan. Use --mode visual to carry the pages over as images.",
        ),
        ConvertError::InputAlreadyUdf => say(
            "Dosya zaten UDF biçiminde. Denetlemek için 'udfora validate' kullanın.",
            "The file is already in UDF format. Use 'udfora validate' to check it.",
        ),
        ConvertError::ValidationFailed(detail) => {
            if detail == "office.print_glyph_unverified" {
                return say(
                    "Baskıda bir karakter eksik görünebilir. Kaynak uygulamadan PDF dışa aktarın. Tüm karakterleri kontrol ettikten sonra bu PDF’yi dönüştürün.",
                    "A character may be missing in print. Export a PDF from the original application. Check all characters before converting that PDF.",
                );
            }
            if detail.contains("docx.print_image_clipped")
                || detail == "docx.print_image_unverified"
            {
                return say(
                    "Görselin tamamı doğrulanamadı. Belgenin bir kopyasında görselin kenarlarını, üstbilgiyi ve altbilgiyi kontrol edin. Düzenlenebilir modu seçerseniz sayfa düzenini gözden geçirin.",
                    "The full image could not be verified. Check the image edges, header and footer in a copy of the document. If you choose Editable, review the page layout.",
                );
            }
            if detail == "pages.preview_unverified" {
                return say(
                    "Pages önizlemesinin tüm sayfaları içerdiği doğrulanamadı. Pages’ten PDF veya DOCX dışa aktarın.",
                    "The Pages preview may omit pages. Export a PDF or DOCX from Pages.",
                );
            }
            if detail == "auto.incomplete_source" || detail == "spreadsheet.source_unverified" {
                return say(
                    "Kaynak belgedeki bir bölüm eksik veya okunamıyor. Eksik görselleri, üstbilgileri ve notları denetleyin.",
                    "Part of the source is missing or unreadable. Check the images, headers and notes.",
                );
            }
            if matches!(
                detail.as_str(),
                "pdf.pages_missing" | "pdf.page_content_unreadable" | "pdf.structure_repaired"
            ) {
                return say(
                    "PDF’nin bütün sayfaları doğrulanamadı. Kaynak uygulamadan yeni bir PDF dışa aktarın.",
                    "Some PDF pages could not be verified. Export a new PDF from the source application.",
                );
            }
            if detail == "spreadsheet.print_unverified"
                || detail.contains("spreadsheet.print_clipped")
                || detail.contains("spreadsheet.print_number_unverified")
            {
                return say(
                    "Baskıda metin kesilebilir veya sayılar değişebilir. Sütunları genişletin, formülleri yeniden hesaplatıp dosyayı kaydedin ve baskı önizlemesini kontrol edin.",
                    "Printing may truncate text or change numbers. Widen the columns, recalculate and save the workbook, then check the print preview.",
                );
            }
            if detail == "auto.layout_unverified" {
                return say(
                    "Sayfa düzeni güvenle korunamadı. Belgeyi PDF olarak dışa aktarın veya düzenlenebilir modu elle seçip sonucu kontrol edin.",
                    "The page layout could not be preserved reliably. Export a PDF or select Editable mode and review the result.",
                );
            }
            if detail.contains("pdf.appearance_unverified") || detail.contains("pdf.xfa_form") {
                return say(
                    "PDF’deki form veya işaretlemeler korunamadı. Tüm işaretler görünürken yeni bir PDF’ye yazdırın ve kontrol edin.",
                    "A PDF form or annotation could be lost. Print a new PDF with all marks visible and verify it.",
                );
            }
            // Only a deliberate, explicit conversion can produce a review copy.
            if detail.contains("--allow-degraded") {
                say_with(
                    "Belgenin bir bölümü UDF'ye aktarılamadı. Dosya yazılmadı. Yalnızca inceleme için modu elle seçip --allow-degraded kullanabilirsiniz.",
                    "Some content could not be transferred. No file was written. For a review copy only, select an explicit mode and use --allow-degraded.",
                    codes(detail),
                )
            } else {
                say_with(
                    "Oluşan UDF yapı veya güvenlik denetiminden geçmedi ve yazılmadı. Bu durum hiçbir seçenekle atlanamaz.",
                    "The resulting UDF failed a structure or security check and was not written. No option can override this.",
                    codes(detail),
                )
            }
        }
        ConvertError::Cancelled => say("İptal edildi.", "Cancelled."),
    }
}

/// The engine appends an English hint in parentheses after the diagnostic codes.
fn codes(detail: &str) -> &str {
    detail.split(" (").next().unwrap_or(detail)
}

pub fn explain_udf(err: &UdfError, locale: Locale) -> Explanation {
    match err {
        UdfError::Core(inner) => explain_core(inner, locale),
        UdfError::Serialization(detail) | UdfError::ArchiveWrite(detail) => {
            Explanation::with_detail(
                pick(
                    locale,
                    "UDF dosyası oluşturulamadı.",
                    "The UDF file could not be created.",
                ),
                detail,
            )
        }
        other => Explanation::with_detail(
            pick(
                locale,
                "Dosya geçerli bir UDF belgesi değil.",
                "The file is not a valid UDF document.",
            ),
            &other.to_string(),
        ),
    }
}

pub fn explain_core(err: &CoreError, locale: Locale) -> Explanation {
    let say = |tr: &str, en: &str| Explanation::new(pick(locale, tr, en));
    match err {
        CoreError::Io(inner) => explain_io(inner, locale),
        CoreError::SecurityLimitExceeded(detail) | CoreError::UnsafeArchiveEntry(detail) => {
            security(locale, detail)
        }
        CoreError::MalformedArchive(detail) => damaged(locale, detail),
        CoreError::OutputAlreadyExists => say(
            "Aynı adda bir çıktı dosyası zaten var. Üzerine yazılmadı. Yeni kopya için farklı bir çıktı klasörü seçin.",
            "An output file with this name already exists and was not replaced. Choose a different output folder for the new copy.",
        ),
        CoreError::OutputMatchesInput => say(
            "Çıktı yolu kaynak belgeyle aynı; kaynak belgenin üzerine yazılmaz.",
            "The output path is the source document itself, which is never overwritten.",
        ),
        CoreError::UnsupportedFormat(detail) => {
            if detail.starts_with("HEIC") {
                Explanation::new(heic_message(locale))
            } else {
                Explanation::with_detail(
                    pick(
                        locale,
                        "Bu dosya türü tanınmadı veya desteklenmiyor. Desteklenen türler için 'udfora formats' komutunu çalıştırın.",
                        "This file type was not recognised or is not supported. Run 'udfora formats' for the supported types.",
                    ),
                    detail,
                )
            }
        }
        CoreError::InvalidInput(detail) => Explanation::with_detail(
            pick(
                locale,
                "Dosya boş ya da normal bir dosya değil.",
                "The file is empty or is not a regular file.",
            ),
            detail,
        ),
    }
}

pub fn explain_io(err: &io::Error, locale: Locale) -> Explanation {
    let say = |tr: &str, en: &str| Explanation::new(pick(locale, tr, en));
    match err.kind() {
        io::ErrorKind::NotFound => say("Dosya bulunamadı.", "The file was not found."),
        io::ErrorKind::PermissionDenied => say(
            "Dosyaya veya klasöre erişim izni yok.",
            "Access to the file or folder was denied.",
        ),
        io::ErrorKind::StorageFull => say("Diskte yer kalmadı.", "The disk is full."),
        _ => Explanation::with_detail(
            pick(
                locale,
                "Dosya okunamadı veya yazılamadı.",
                "The file could not be read or written.",
            ),
            &err.to_string(),
        ),
    }
}

fn security(locale: Locale, detail: &str) -> Explanation {
    Explanation::with_detail(
        pick(
            locale,
            "Belge bir güvenlik sınırını aştığı için işlenmedi.",
            "The document was not processed because it exceeds a security limit.",
        ),
        detail,
    )
}

fn damaged(locale: Locale, detail: &str) -> Explanation {
    Explanation::with_detail(
        pick(
            locale,
            "Belge bozuk ya da eksik; okunamadı.",
            "The document is damaged or incomplete and could not be read.",
        ),
        detail,
    )
}

fn libreoffice_missing(locale: Locale) -> Explanation {
    Explanation::new(pick(
        locale,
        "Bu dönüştürme için bilgisayarda LibreOffice kurulu olmalı. LibreOffice ücretsizdir; dönüştürme internete bağlanmaz.",
        "This conversion needs LibreOffice on this computer. LibreOffice is free, and the conversion does not use the internet.",
    ))
}

fn explain_mode(format: &str, mode: &str, reason: &str, locale: Locale) -> Explanation {
    let known = SOURCE_FORMATS
        .iter()
        .copied()
        .find(|f| f.display_name() == format);
    match (known, mode) {
        (Some(SourceFormat::Png | SourceFormat::Webp), "visual") => Explanation::new(pick(
            locale,
            "Hareketli görselin tüm kareleri korunamıyor. Kareleri ayrı görseller olarak dışa aktarın.",
            "An animated image cannot be preserved on a UDF page. Export the frames as separate images.",
        )),
        (Some(SourceFormat::Docx), "visual") => Explanation::new(pick(
            locale,
            "Denklemin görünümü korunamıyor. Belgeyi PDF olarak dışa aktarın ve denklemi kontrol edin.",
            "The equation cannot be preserved reliably. Export a PDF and check the equation.",
        )),
        (Some(f), "auto") if libreoffice_would_help(f) => libreoffice_missing(locale),
        (Some(f), "editable") if f.is_raster_image() => Explanation::new(match locale {
            Locale::Tr => format!(
                "{format} bir görüntü dosyasıdır; düzenlenebilir metin içermez. --mode visual veya --mode auto kullanın."
            ),
            Locale::En => format!(
                "{format} is an image and has no editable text. Use --mode visual or --mode auto."
            ),
        }),
        (Some(SourceFormat::Pages), "editable") => Explanation::new(pick(
            locale,
            "Pages belgeleri düzenlenebilir modda açılamaz. --mode visual kullanın ya da belgeyi Pages'ten Word (DOCX) olarak dışa aktarın.",
            "Pages documents cannot be opened in editable mode. Use --mode visual, or export the document from Pages as Word (DOCX).",
        )),
        (Some(SourceFormat::Pages), _) => Explanation::new(pick(
            locale,
            "Bu Pages belgesinde önizleme yok. Belgeyi Pages'ten Word (DOCX) veya PDF olarak dışa aktarın.",
            "This Pages document has no embedded preview. Export it from Pages as Word (DOCX) or PDF.",
        )),
        (Some(SourceFormat::Txt), "visual") => Explanation::new(pick(
            locale,
            "Düz metnin korunacak bir sayfa görünümü yoktur. --mode editable kullanın.",
            "Plain text has no page appearance to preserve. Use --mode editable.",
        )),
        _ => Explanation::with_detail(
            pick(
                locale,
                "Bu mod bu belge için kullanılamıyor.",
                "This mode is not available for this document.",
            ),
            reason,
        ),
    }
}
