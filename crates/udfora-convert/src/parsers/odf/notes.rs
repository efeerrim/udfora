//! User-facing findings of the OpenDocument parsers.
//!
//! The same finding often repeats hundreds of times in one file. It is counted and reported once,
//! so that the diagnostic limit can never push a distinct finding out of the report.

use udfora_core::{Diagnostic, DiagnosticCategory, DiagnosticCollector, DiagnosticSeverity};

pub(super) struct Note {
    /// A key without a dot is prefixed with the source format (`odt.` or `ods.`).
    key: &'static str,
    severity: DiagnosticSeverity,
    category: DiagnosticCategory,
    en: &'static str,
    tr: &'static str,
}

struct Counted {
    note: &'static Note,
    count: usize,
    location: String,
}

pub(super) struct Notes {
    prefix: &'static str,
    items: Vec<Counted>,
}

impl Notes {
    pub(super) fn new(prefix: &'static str) -> Self {
        Self {
            prefix,
            items: Vec::new(),
        }
    }

    pub(super) fn add(&mut self, note: &'static Note, location: &str) {
        self.add_many(note, 1, location);
    }

    pub(super) fn add_many(&mut self, note: &'static Note, count: usize, location: &str) {
        if count == 0 {
            return;
        }
        if let Some(item) = self.items.iter_mut().find(|i| i.note.key == note.key) {
            item.count = item.count.saturating_add(count);
            return;
        }
        self.items.push(Counted {
            note,
            count,
            location: location.to_string(),
        });
    }

    pub(super) fn report(self, diagnostics: &mut DiagnosticCollector) {
        for item in self.items {
            let note = item.note;
            let code = if note.key.contains('.') {
                note.key.to_string()
            } else {
                format!("{}.{}", self.prefix, note.key)
            };
            let count = item.count.to_string();
            diagnostics.push(Diagnostic::new(
                code,
                note.severity,
                note.category,
                item.location,
                note.en.replace("{n}", &count),
                note.tr.replace("{n}", &count),
            ));
        }
    }
}

macro_rules! notes {
    ($($name:ident: $key:literal, $severity:ident, $category:ident, $en:literal, $tr:literal;)*) => {
        $(pub(super) static $name: Note = Note {
            key: $key,
            severity: DiagnosticSeverity::$severity,
            category: DiagnosticCategory::$category,
            en: $en,
            tr: $tr,
        };)*
    };
}

notes! {
    MACROS_IGNORED: "security.macros_ignored", Warning, Security,
        "The document contains macros or scripts. They were ignored and never run.",
        "Belge makro veya betik içeriyor. Bunlar yok sayıldı ve çalıştırılmadı.";
    EXTERNAL_BLOCKED: "security.external_resource_blocked", Warning, Security,
        "The document points to {n} resource(s) outside the file. They were not opened or downloaded.",
        "Belge, dosyanın dışındaki {n} kaynağa başvuruyor. Bunlar açılmadı ve indirilmedi.";

    COMMENTS_OMITTED: "comments_omitted", Warning, Fidelity,
        "{n} comment(s) were left out of the converted document.",
        "{n} açıklama dönüştürülen belgeye alınmadı.";
    INSERTIONS_KEPT: "tracked_insertions_kept", Warning, Fidelity,
        "The document has unresolved tracked changes. {n} inserted passage(s) were kept as normal text.",
        "Belgede sonuçlandırılmamış değişiklik izleme kayıtları var. Eklenen {n} bölüm normal metin olarak korundu.";
    DELETIONS_OMITTED: "tracked_deletions_omitted", Warning, Fidelity,
        "The document has unresolved tracked changes. {n} deleted passage(s) were left out.",
        "Belgede sonuçlandırılmamış değişiklik izleme kayıtları var. Silinen {n} bölüm çıktıya alınmadı.";
    HIDDEN_TEXT_OMITTED: "hidden_text_omitted", Warning, Fidelity,
        "{n} hidden passage(s) that are not visible in the source were left out.",
        "Kaynakta görünmeyen {n} gizli bölüm çıktıya alınmadı.";
    COVERED_TEXT_OMITTED: "covered_cell_text_omitted", Warning, Fidelity,
        "{n} cell(s) hidden behind a merged cell contain text that is not visible in the source. It was left out.",
        "Birleştirilmiş hücrelerin arkasında kalan {n} hücrede, kaynakta görünmeyen metin var. Bu metin çıktıya alınmadı.";

    FOOTNOTES_APPENDED: "footnotes_appended", Warning, Fidelity,
        "UDF has no footnotes. {n} footnote(s) were moved to the end of the document and are marked as [1] in the text.",
        "UDF dipnot desteklemiyor. {n} dipnot belgenin sonuna taşındı ve metinde [1] biçiminde işaretlendi.";
    ENDNOTES_APPENDED: "endnotes_appended", Warning, Fidelity,
        "UDF has no endnotes. {n} endnote(s) were written at the end of the document and are marked as [i] in the text.",
        "UDF sonnot desteklemiyor. {n} sonnot belgenin sonuna yazıldı ve metinde [i] biçiminde işaretlendi.";
    VOLATILE_FIELDS: "fields_fixed_as_text", Warning, Fidelity,
        "{n} automatic field(s), such as a date or page count, were written as fixed text and will no longer update.",
        "Tarih veya sayfa sayısı gibi {n} otomatik alan sabit metin olarak yazıldı; artık kendiliğinden güncellenmez.";
    INDEX_STATIC: "index_fixed_as_text", Warning, Fidelity,
        "{n} table(s) of contents or index(es) were written as fixed text. Page numbers may differ in the converted document.",
        "{n} içindekiler tablosu veya dizin sabit metin olarak yazıldı. Sayfa numaraları dönüştürülen belgede farklı olabilir.";
    LIST_LABELS_AS_TEXT: "list_numbers_as_text", Info, Compatibility,
        "{n} list or heading number(s) were written as text so that they match the source exactly. They will not renumber automatically.",
        "{n} liste veya başlık numarası, kaynakla birebir aynı kalması için metin olarak yazıldı. Bu numaralar kendiliğinden yenilenmez.";
    LIST_FORMAT_UNKNOWN: "list_number_format_unknown", Warning, Fidelity,
        "{n} list number(s) use a numbering style Udfora does not know and were written as 1, 2, 3.",
        "{n} liste numarası Udfora'nın tanımadığı bir biçim kullanıyor; 1, 2, 3 olarak yazıldı.";
    INTERNAL_LINKS: "internal_links_flattened", Info, Compatibility,
        "{n} link(s) to a place inside the document were kept as plain text.",
        "Belge içi {n} bağlantı düz metin olarak korundu.";
    LINK_TARGET_DROPPED: "link_target_dropped", Warning, Fidelity,
        "{n} link(s) point to a local file or an unsupported address. The text was kept, the link was removed.",
        "{n} bağlantı yerel bir dosyaya veya desteklenmeyen bir adrese gidiyor. Metin korundu, bağlantı kaldırıldı.";
    IMAGE_LINK_DROPPED: "image_link_dropped", Warning, Fidelity,
        "{n} image(s) were links. The image was kept, the link was removed.",
        "{n} görsel bağlantı içeriyordu. Görsel korundu, bağlantı kaldırıldı.";

    SCRIPT_FLATTENED: "superscript_flattened", Warning, Fidelity,
        "{n} superscript or subscript passage(s) were written at normal height.",
        "{n} üst simge veya alt simge normal satır yüksekliğinde yazıldı.";
    TEXT_EFFECTS_DROPPED: "text_effects_dropped", Info, Fidelity,
        "Small capitals, letter spacing, shadow or outline effects were not carried over in {n} passage(s). The text is complete.",
        "{n} bölümde küçük büyük harf, harf aralığı, gölge veya kontur efekti aktarılmadı. Metin eksiksizdir.";
    PARAGRAPH_BORDER_DROPPED: "paragraph_border_dropped", Warning, Fidelity,
        "{n} paragraph(s) have a border or rule that UDF cannot draw.",
        "{n} paragrafta UDF'nin çizemediği bir kenarlık veya çizgi var.";
    PAGE_NUMBER_RESTART: "page_number_restart_dropped", Warning, Fidelity,
        "Page numbering restarts at {n} place(s) in the source. UDF numbers the whole document continuously.",
        "Kaynakta sayfa numarası {n} yerde yeniden başlıyor. UDF belgenin tamamını kesintisiz numaralandırır.";
    COLUMNS_FLATTENED: "columns_flattened", Warning, Fidelity,
        "{n} multi-column section(s) were converted to a single column. All text was kept in reading order.",
        "Birden çok sütunlu {n} bölüm tek sütuna dönüştürüldü. Metnin tamamı okuma sırasıyla korundu.";
    TABLE_ALIGNMENT_DROPPED: "table_position_dropped", Info, Compatibility,
        "{n} table(s) are centered, right-aligned or indented in the source. UDF places them at the left margin.",
        "Kaynakta ortalanmış, sağa yaslanmış veya girintili {n} tablo var. UDF bunları sol kenara yerleştirir.";
    TABLE_GRID_REPAIRED: "table_grid_repaired", Warning, Fidelity,
        "{n} table cell(s) overlap a merged cell in the source. All text was kept, but the merge or the column was adjusted. Please check the table.",
        "Kaynakta {n} tablo hücresi birleştirilmiş bir hücreyle çakışıyor. Metnin tamamı korundu, ancak birleştirme veya sütun düzeltildi. Lütfen tabloyu kontrol edin.";
    CELL_EFFECT_DROPPED: "cell_effect_dropped", Warning, Fidelity,
        "{n} cell(s) use rotated text or diagonal lines. The text was kept, the effect was not.",
        "{n} hücrede döndürülmüş metin veya çapraz çizgi var. Metin korundu, efekt aktarılmadı.";

    TEXT_BOX_FLATTENED: "text_box_flattened", Warning, Fidelity,
        "{n} text box(es) were placed in the normal text flow, after the paragraph they belong to.",
        "{n} metin kutusu, bağlı olduğu paragrafın ardından normal metin akışına yerleştirildi.";
    SHAPE_TEXT_KEPT: "shape_outline_dropped", Warning, Fidelity,
        "The text of {n} drawn shape(s) was kept, but the shape itself cannot be drawn in UDF.",
        "Çizilmiş {n} şeklin metni korundu; şeklin kendisi UDF'de çizilemiyor.";
    LINE_DROPPED: "line_dropped", Warning, Fidelity,
        "{n} drawn line(s) cannot be represented in UDF.",
        "Çizilmiş {n} çizgi UDF'de gösterilemiyor.";
    DRAWING_LOST: "drawing_not_converted", Error, Fidelity,
        "{n} drawing(s) cannot be converted. Export them as an image, or use visual preservation mode.",
        "{n} çizim dönüştürülemiyor. Çizimleri görsel olarak dışa aktarın ya da görünümü koruma kipini kullanın.";
    OBJECT_LOST: "object_not_converted", Error, Fidelity,
        "{n} embedded object(s), such as a chart, have no preview Udfora can read and are missing from the output.",
        "Grafik gibi gömülü {n} nesnenin Udfora'nın okuyabildiği bir önizlemesi yok; bunlar çıktıda eksik.";
    OBJECT_AS_IMAGE: "object_as_image", Warning, Fidelity,
        "{n} embedded object(s) were converted to a fixed image.",
        "Gömülü {n} nesne sabit bir görsele dönüştürüldü.";
    FORMULA_AS_TEXT: "formula_as_text", Warning, Fidelity,
        "{n} formula(s) were written on one line as plain text. Please check them.",
        "{n} formül tek satırda düz metin olarak yazıldı. Lütfen kontrol edin.";
    FORM_CONTROL_AS_TEXT: "form_control_as_text", Warning, Fidelity,
        "{n} form field(s) were converted to plain text with their current value.",
        "{n} form alanı, geçerli değeriyle düz metne dönüştürüldü.";
    IMAGE_LOST: "image_not_converted", Error, Fidelity,
        "{n} image(s) are damaged or use a format Udfora cannot read (for example SVG, EMF or WMF). They are missing from the output.",
        "{n} görsel bozuk ya da Udfora'nın okuyamadığı bir biçimde (örneğin SVG, EMF veya WMF). Bunlar çıktıda eksik.";
    IMAGE_MISSING: "image_missing", Error, Fidelity,
        "{n} image(s) are not stored inside the document and are missing from the output.",
        "{n} görsel belgenin içinde bulunmuyor ve çıktıda eksik.";
    IMAGE_TRANSFORM_DROPPED: "image_transform_dropped", Warning, Fidelity,
        "{n} image(s) are rotated or cropped in a way UDF cannot show. The full, upright image was used.",
        "{n} görsel, UDF'nin gösteremediği biçimde döndürülmüş veya kırpılmış. Görselin tamamı düz olarak kullanıldı.";
    UNSUPPORTED_ELEMENT: "unsupported_element", Warning, Fidelity,
        "{n} unknown element(s) were kept as plain text.",
        "Tanınmayan {n} öğe düz metin olarak korundu.";
    UNSUPPORTED_ELEMENT_EMPTY: "unsupported_element_without_text", Warning, Fidelity,
        "{n} unknown element(s) without any text were left out.",
        "Metin içermeyen, tanınmayan {n} öğe çıktıya alınmadı.";

    SECTION_LAYOUTS_UNIFIED: "page_layouts_unified", Warning, Fidelity,
        "The document uses different page sizes or margins. UDF has one page setup, so {n} other page style(s) were not applied.",
        "Belgede farklı sayfa boyutları veya kenar boşlukları var. UDF tek bir sayfa düzeni kullandığı için diğer {n} sayfa stili uygulanmadı.";
    PAGE_LAYOUT_INVALID: "page_layout_invalid", Warning, Fidelity,
        "The page size or margins in the document are not usable. A4 with default margins was used.",
        "Belgedeki sayfa boyutu veya kenar boşlukları kullanılamıyor. Varsayılan kenar boşluklarıyla A4 kullanıldı.";
    FIRST_HEADER_IN_BODY: "first_page_header_in_body", Warning, Fidelity,
        "The first page has its own header. It was placed at the top of the text; the other header starts on page 2.",
        "İlk sayfanın ayrı bir üstbilgisi var. Bu üstbilgi metnin başına yerleştirildi; diğer üstbilgi 2. sayfadan başlar.";
    HEADER_VARIANTS_APPENDED: "header_footer_variants_appended", Warning, Fidelity,
        "UDF has one header and one footer. {n} different header(s) or footer(s) were written at the end of the document.",
        "UDF tek üstbilgi ve tek altbilgi kullanır. Farklı olan {n} üstbilgi veya altbilgi belgenin sonuna yazıldı.";
    HEADER_SHOWN_EVERYWHERE: "header_footer_shown_on_all_pages", Warning, Fidelity,
        "Some pages have no header or footer in the source. In UDF it appears on every page.",
        "Kaynakta bazı sayfalarda üstbilgi veya altbilgi yok. UDF'de bunlar her sayfada görünür.";
    PAGE_NUMBER_MOVED: "page_number_moved_to_footer", Warning, Fidelity,
        "The page number is in the header or in a table in the source. UDF can only show it in the footer, so it was moved there.",
        "Kaynakta sayfa numarası üstbilgide veya bir tablonun içinde. UDF bunu yalnızca altbilgide gösterebildiği için numara oraya taşındı.";
    PAGE_NUMBER_SPLIT: "page_number_text_separated", Warning, Fidelity,
        "UDF draws the page number apart from the footer text. Text such as 'Page' or 'of 12' stays where it was.",
        "UDF sayfa numarasını altbilgi metninden ayrı çizer. 'Sayfa' veya '/ 12' gibi metinler yerinde kalır.";

    SHEETS_HIDDEN: "hidden_sheets_omitted", Warning, Fidelity,
        "{n} hidden sheet(s) were left out.",
        "Gizli {n} sayfa çıktıya alınmadı.";
    SHEET_EMPTY: "empty_sheets_skipped", Info, Fidelity,
        "{n} empty sheet(s) were skipped.",
        "Boş olan {n} sayfa atlandı.";
    SHEETS_NOT_PRINTED: "unprinted_sheets_omitted", Warning, Fidelity,
        "{n} sheet(s) are excluded from printing in the source and were left out.",
        "Kaynakta yazdırma dışında bırakılan {n} sayfa çıktıya alınmadı.";
    ROWS_HIDDEN: "hidden_rows_omitted", Warning, Fidelity,
        "{n} hidden or filtered row(s) with content were left out.",
        "Gizlenmiş veya filtrelenmiş, içeriği olan {n} satır çıktıya alınmadı.";
    COLUMNS_HIDDEN: "hidden_columns_omitted", Warning, Fidelity,
        "{n} hidden column(s) were left out.",
        "Gizli {n} sütun çıktıya alınmadı.";
    OUTSIDE_PRINT_RANGE: "outside_print_range_omitted", Warning, Fidelity,
        "Only the print range was converted. Content outside it was left out in {n} sheet(s).",
        "Yalnızca yazdırma alanı dönüştürüldü. {n} sayfada bu alanın dışındaki içerik çıktıya alınmadı.";
    EMPTY_AREA_COLLAPSED: "empty_area_collapsed", Info, Compatibility,
        "{n} long run(s) of empty rows or columns were shortened. No content was removed.",
        "Uzun {n} boş satır veya sütun aralığı kısaltıldı. Hiçbir içerik çıkarılmadı.";
    SHEET_SCALED: "sheet_scaled_to_page", Warning, Fidelity,
        "{n} table(s) are wider than the page. Column widths and text size were reduced to fit.",
        "{n} tablo sayfadan geniş. Sığması için sütun genişlikleri ve yazı boyutu küçültüldü.";
    SHEET_TOO_WIDE: "sheet_too_wide", Error, Fidelity,
        "{n} table(s) have too many columns to be readable on one page. Set a print range or a larger page in the source.",
        "{n} tablo, tek sayfada okunamayacak kadar çok sütun içeriyor. Kaynakta yazdırma alanı veya daha büyük bir sayfa boyutu belirleyin.";
    FLOATING_MOVED: "floating_objects_moved", Warning, Fidelity,
        "{n} image(s) or object(s) float over the cells in the source. They were placed below the table.",
        "Kaynakta hücrelerin üzerinde duran {n} görsel veya nesne tablonun altına yerleştirildi.";
    CONDITIONAL_FORMAT: "conditional_format_dropped", Warning, Fidelity,
        "Conditional formatting was not applied. Values are complete, but colors may differ.",
        "Koşullu biçimlendirme uygulanmadı. Değerler eksiksizdir, renkler farklı olabilir.";
    FORMULA_WITHOUT_VALUE: "formula_without_value", Error, Fidelity,
        "{n} formula(s) have no stored result. Recalculate and save the workbook before conversion.",
        "{n} formülün kayıtlı sonucu yok. Dönüştürmeden önce tabloyu yeniden hesaplatıp kaydedin.";
    OVERFLOW_AS_SPAN: "overflow_as_span", Warning, Compatibility,
        "A long label spans adjacent empty cells in the editable table. Check the original grid before entering new data.",
        "Düzenlenebilir tabloda uzun bir başlık komşu boş hücreleri kaplıyor. Yeni veri girmeden önce kaynak tabloyu kontrol edin.";
    DISPLAY_TEXT_MISSING: "display_text_missing", Warning, Fidelity,
        "{n} cell(s) store a value but not the text shown on screen. The raw value was used.",
        "{n} hücrede ekranda gösterilen metin yok, yalnızca değer var. Ham değer kullanıldı.";
    MANUAL_BREAKS_DROPPED: "manual_page_breaks_dropped", Info, Compatibility,
        "{n} manual page break(s) inside a sheet were not applied.",
        "Sayfa içindeki elle eklenmiş {n} sayfa sonu uygulanmadı.";
}
