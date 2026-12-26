//! Aggregated, bilingual notices raised while reading an HTML source.
//!
//! One HTML page can contain thousands of identical defects, so each kind is reported once with
//! its first line and an occurrence count. Notices never contain text from the document.

use std::collections::BTreeMap;

use udfora_core::{Diagnostic, DiagnosticCategory, DiagnosticCollector, DiagnosticSeverity};

use DiagnosticCategory::{Compatibility, Fidelity, Security, Structure};
use DiagnosticSeverity::{Error, Info, Warning};

pub(super) struct Notice {
    code: &'static str,
    severity: DiagnosticSeverity,
    category: DiagnosticCategory,
    en: &'static str,
    tr: &'static str,
}

macro_rules! notices {
    ($($name:ident = $code:literal, $severity:ident, $category:ident, $en:literal, $tr:literal;)*) => {
        $(pub(super) const $name: Notice = Notice {
            code: $code,
            severity: $severity,
            category: $category,
            en: $en,
            tr: $tr,
        };)*
    };
}

notices! {
    // Character encoding and file integrity
    ENCODING_GUESSED = "html.encoding_guessed", Warning, Compatibility,
        "The file does not say which character encoding it uses and is not UTF-8. It was read as Turkish (Windows-1254); check the accented letters.",
        "Dosyada karakter kodlaması belirtilmemiş ve içerik UTF-8 değil. Türkçe (Windows-1254) olarak okundu; Türkçe harfleri kontrol edin.";
    ENCODING_LABEL_WRONG = "html.encoding_label_wrong", Warning, Compatibility,
        "The character encoding named in the file does not match its bytes. The encoding that fits was used; check the accented letters.",
        "Dosyada yazan karakter kodlaması içerikle uyuşmuyor. İçeriğe uyan kodlama kullanıldı; Türkçe harfleri kontrol edin.";
    ENCODING_SUSPICIOUS = "html.encoding_suspicious", Warning, Compatibility,
        "The file says it is Western European but contains letters that often stand for Turkish ğ, ş, ı and İ. Compare the text with the original.",
        "Dosya Batı Avrupa kodlaması belirtiyor ancak çoğu zaman ğ, ş, ı ve İ yerine çıkan harfler içeriyor. Metni aslıyla karşılaştırın.";
    ENCODING_ERRORS = "html.encoding_errors", Error, Fidelity,
        "Some bytes could not be read as text, so characters are missing from the document.",
        "Bazı baytlar metin olarak okunamadı; belgede eksik karakterler var.";
    INPUT_TRUNCATED = "html.input_truncated", Error, Fidelity,
        "The file ends in the middle of a tag, comment or script. It is probably incomplete, and the text after that point is missing.",
        "Dosya bir etiketin, açıklamanın veya betiğin ortasında bitiyor. Büyük olasılıkla eksik; o noktadan sonraki metin yok.";
    MISSING_END_TAG = "html.missing_end_tag", Warning, Structure,
        "The page or a table in it is never closed. Check that the document is complete.",
        "Sayfa veya içindeki bir tablo kapatılmamış. Belgenin eksiksiz olduğunu kontrol edin.";
    NO_VISIBLE_CONTENT = "html.no_visible_content", Error, Fidelity,
        "The page has no visible text, table or image without running its scripts.",
        "Sayfada, betikler çalıştırılmadan görünen bir metin, tablo veya görsel yok.";
    WEB_ARCHIVE = "html.web_archive_opened", Info, Compatibility,
        "The file is a web archive (MHTML). The page and the images stored in it were used.",
        "Dosya bir web arşivi (MHTML). İçindeki sayfa ve görseller kullanıldı.";

    // Active content and external references
    SCRIPT_IGNORED = "html.script_ignored", Warning, Security,
        "Scripts are never run. Anything a script would add to the page is missing.",
        "Betikler hiçbir zaman çalıştırılmaz. Betiğin sayfaya ekleyeceği içerik belgede yer almaz.";
    EVENT_HANDLER_IGNORED = "html.event_handler_ignored", Info, Security,
        "Event handlers (onclick and similar) were removed.",
        "Olay işleyicileri (onclick vb.) çıkarıldı.";
    SCRIPT_LINK_REMOVED = "html.script_link_removed", Warning, Security,
        "A link that would run code was removed; its text was kept.",
        "Kod çalıştıracak bir bağlantı çıkarıldı; metni korundu.";
    BASE_OR_REFRESH_IGNORED = "html.navigation_ignored", Info, Security,
        "The page's base address or automatic redirect was ignored.",
        "Sayfanın temel adresi veya otomatik yönlendirmesi yok sayıldı.";
    EXTERNAL_STYLE_IGNORED = "html.external_style_ignored", Warning, Security,
        "A style sheet or font stored outside the file was not loaded, so the formatting may differ.",
        "Dosyanın dışındaki bir stil dosyası veya yazı tipi yüklenmedi; biçimlendirme farklı olabilir.";
    TRACKER_IGNORED = "html.tracker_ignored", Info, Security,
        "An invisible external item (at most 1 x 1 pixel, often used for tracking) was not loaded.",
        "Görünmeyen bir dış öğe (en fazla 1 x 1 piksel, çoğu zaman izleme amaçlı) yüklenmedi.";
    IMAGE_NOT_EMBEDDED = "html.image_not_embedded", Error, Fidelity,
        "An image is stored outside the file and is never loaded for safety. Its description, if any, takes its place. Save the page with embedded images and try again.",
        "Bir görsel dosyanın dışında tutuluyor ve güvenlik nedeniyle yüklenmiyor. Varsa açıklaması yerine yazıldı. Sayfayı görseller gömülü olarak kaydedip yeniden deneyin.";
    IMAGE_UNREADABLE = "html.image_unreadable", Error, Fidelity,
        "An embedded image is damaged and could not be read.",
        "Gömülü bir görsel bozuk olduğu için okunamadı.";
    IMAGE_FORMAT_UNSUPPORTED = "html.image_format_unsupported", Error, Fidelity,
        "An embedded image uses a format that cannot be converted (for example SVG).",
        "Gömülü bir görsel dönüştürülemeyen bir biçimde (örneğin SVG).";
    EMBEDDED_CONTENT_IGNORED = "html.embedded_content_unsupported", Error, Fidelity,
        "Content embedded in the page (a frame, object or plug-in) could not be converted.",
        "Sayfaya gömülü içerik (çerçeve, nesne veya eklenti) dönüştürülemedi.";
    GRAPHIC_UNSUPPORTED = "html.graphic_unsupported", Error, Fidelity,
        "A drawing, formula, video or sound in the page could not be converted. Only its text was kept.",
        "Sayfadaki bir çizim, formül, video veya ses dönüştürülemedi. Yalnızca metni korundu.";
    BACKGROUND_IMAGE_IGNORED = "html.background_image_ignored", Warning, Fidelity,
        "A background image was left out.",
        "Bir arka plan görseli aktarılmadı.";

    // Content decisions
    HIDDEN_CONTENT_OMITTED = "html.hidden_content_omitted", Warning, Fidelity,
        "Content that the page hides from the reader was left out.",
        "Sayfanın okuyucudan gizlediği içerik aktarılmadı.";
    GENERATED_CONTENT_IGNORED = "html.generated_content_ignored", Error, Fidelity,
        "Text or symbols that the style sheet adds to the page could not be converted.",
        "Stil dosyasının sayfaya eklediği metin veya simgeler dönüştürülemedi.";
    SCRIPT_POSITION_CONVERTED = "html.superscript_converted", Info, Compatibility,
        "Superscript or subscript numbers were written with the matching Unicode characters (for example m² and H₂O).",
        "Üst ve alt simge rakamlar karşılık gelen Unicode karakterleriyle yazıldı (örneğin m² ve H₂O).";
    SCRIPT_POSITION_FLATTENED = "html.superscript_flattened", Warning, Fidelity,
        "Superscript or subscript text is now on the normal line in smaller type.",
        "Üst veya alt simge metin, daha küçük punto ile normal satıra yazıldı.";
    FORM_CONTROL_FLATTENED = "html.form_control_flattened", Info, Compatibility,
        "Form fields were replaced by the value they show.",
        "Form alanlarının yerine gösterdikleri değer yazıldı.";
    SELECT_OPTIONS_OMITTED = "html.select_options_omitted", Info, Compatibility,
        "Only the selected choice of a list box was kept.",
        "Seçim listelerinin yalnızca seçili değeri korundu.";
    LIST_NUMBER_AS_TEXT = "html.list_number_as_text", Info, Compatibility,
        "List numbers that do not run 1, 2, 3 were written as plain text so they stay correct.",
        "1, 2, 3 biçiminde ilerlemeyen liste numaraları doğru kalmaları için düz metin olarak yazıldı.";

    // Formatting loss
    CSS_RULE_IGNORED = "html.css_rule_ignored", Warning, Fidelity,
        "Some style rules are not supported and were ignored, so the formatting may differ.",
        "Bazı stil kuralları desteklenmediği için uygulanmadı; biçimlendirme farklı olabilir.";
    SYMBOL_UNKNOWN = "html.symbol_unknown", Error, Fidelity,
        "A picture character of a symbol font has no text equivalent and would appear as a wrong letter.",
        "Bir sembol yazı tipindeki resim karakterinin metin karşılığı yok; yanlış bir harf olarak görünür.";
    PAGE_LAYOUT_UNIFIED = "html.page_layout_unified", Warning, Fidelity,
        "The page size or margins change inside the document. All pages were given the first layout.",
        "Belge içinde sayfa boyutu veya kenar boşlukları değişiyor. Tüm sayfalara ilk düzen uygulandı.";
    LAYOUT_SIMPLIFIED = "html.layout_simplified", Warning, Fidelity,
        "Floating, positioned or side-by-side parts were placed one after the other in reading order.",
        "Kayan, konumlandırılmış veya yan yana duran bölümler okuma sırasına göre art arda yerleştirildi.";
    TEXT_EFFECT_IGNORED = "html.text_effect_ignored", Warning, Fidelity,
        "A text effect such as small capitals was not kept.",
        "Küçük büyük harf gibi bir metin efekti korunmadı.";
    BOX_DECORATION_IGNORED = "html.box_decoration_ignored", Warning, Fidelity,
        "Borders or background colours around paragraphs were left out.",
        "Paragrafların çevresindeki kenarlık veya arka plan rengi aktarılmadı.";
    LINK_TARGET_DROPPED = "html.link_target_dropped", Warning, Fidelity,
        "A link to a place in the page, a local file or a relative address was kept as text only.",
        "Sayfa içine, yerel bir dosyaya veya göreli bir adrese giden bağlantının yalnızca metni korundu.";
    TABLE_SPAN_ADJUSTED = "html.table_span_adjusted", Warning, Fidelity,
        "Merged cells that overlap or run past the table were trimmed; all cell text was kept.",
        "Çakışan veya tablonun dışına taşan birleştirilmiş hücreler kırpıldı; hücrelerdeki metnin tümü korundu.";
    TABLE_POSITION_LOST = "html.table_position_lost", Info, Compatibility,
        "A centred, right-aligned or indented table starts at the left margin.",
        "Ortalanmış, sağa yaslı veya girintili bir tablo sol kenardan başlıyor.";
    LOW_CONTRAST_TEXT = "html.low_contrast_text", Warning, Fidelity,
        "Some text is white or nearly white and may be invisible on paper.",
        "Bazı metinler beyaz veya beyaza çok yakın; kâğıtta görünmeyebilir.";
    PAGE_HEADER_IGNORED = "html.page_header_ignored", Warning, Fidelity,
        "The style sheet defines a page header, footer or first-page layout that was left out.",
        "Stil dosyasındaki sayfa üst bilgisi, alt bilgisi veya ilk sayfa düzeni aktarılmadı.";
}

struct Entry {
    notice: Notice,
    first_line: u32,
    count: u32,
}

/// Collects notices in a stable order (by code) until they are handed to the pipeline.
#[derive(Default)]
pub(super) struct Report {
    entries: BTreeMap<&'static str, Entry>,
}

impl Report {
    pub(super) fn add(&mut self, notice: Notice, line: u32) {
        self.entries
            .entry(notice.code)
            .and_modify(|e| e.count = e.count.saturating_add(1))
            .or_insert(Entry {
                notice,
                first_line: line,
                count: 1,
            });
    }

    pub(super) fn flush(self, diagnostics: &mut DiagnosticCollector) {
        for entry in self.entries.into_values() {
            let Notice {
                code,
                severity,
                category,
                en,
                tr,
            } = entry.notice;
            let (mut message_en, mut message_tr) = (en.to_string(), tr.to_string());
            if entry.count > 1 {
                message_en.push_str(&format!(" ({} times)", entry.count));
                message_tr.push_str(&format!(" ({} kez)", entry.count));
            }
            diagnostics.push(Diagnostic::new(
                code,
                severity,
                category,
                format!("html:line {}", entry.first_line.max(1)),
                message_en,
                message_tr,
            ));
        }
    }
}
