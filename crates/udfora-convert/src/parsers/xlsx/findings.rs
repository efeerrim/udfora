//! Everything the XLSX parser can report, and a collector that groups repeated findings.
//!
//! A sheet can repeat one problem in thousands of cells. Each finding is therefore reported once
//! per sheet with the first location and the number of places. Locations use sheet numbers and
//! cell references only, because sheet names are document text.

use udfora_core::{Diagnostic, DiagnosticCategory, DiagnosticCollector, DiagnosticSeverity};

use super::refs::cell_name;

pub(super) struct Finding {
    code: &'static str,
    severity: DiagnosticSeverity,
    category: DiagnosticCategory,
    en: &'static str,
    tr: &'static str,
}

/// Content that is visible in Excel is missing from the output. Blocks writing it.
const fn loss(code: &'static str, en: &'static str, tr: &'static str) -> Finding {
    Finding {
        code,
        severity: DiagnosticSeverity::Error,
        category: DiagnosticCategory::Fidelity,
        en,
        tr,
    }
}

/// The content is there but looks different, or something was left out on purpose.
const fn warning(code: &'static str, en: &'static str, tr: &'static str) -> Finding {
    Finding {
        severity: DiagnosticSeverity::Warning,
        ..loss(code, en, tr)
    }
}

const fn info(code: &'static str, en: &'static str, tr: &'static str) -> Finding {
    Finding {
        severity: DiagnosticSeverity::Info,
        category: DiagnosticCategory::Compatibility,
        ..loss(code, en, tr)
    }
}

pub(super) const MACROS: Finding = Finding {
    category: DiagnosticCategory::Security,
    ..warning(
        "security.macros_ignored",
        "The workbook contains macros. They were ignored and never executed.",
        "Çalışma kitabı makro içeriyor. Makrolar yok sayıldı ve hiçbir şekilde çalıştırılmadı.",
    )
};

// Values.
pub(super) const FORMULA_WITHOUT_VALUE: Finding = loss(
    "xlsx.formula_without_value",
    "A formula has no stored result. Formulas are never calculated here; open the file in Excel, save it and convert it again.",
    "Bir formülün kayıtlı sonucu yok. Formüller burada hesaplanmaz; dosyayı Excel'de açıp kaydedin ve yeniden dönüştürün.",
);
pub(super) const UNREADABLE_VALUE: Finding = loss(
    "xlsx.unreadable_value",
    "A cell holds a value that does not match its declared type. The stored text is shown as is.",
    "Bir hücredeki değer, belirtilen türüyle uyuşmuyor. Kayıtlı metin olduğu gibi gösterildi.",
);
pub(super) const RICH_VALUE: Finding = loss(
    "xlsx.cell_picture_dropped",
    "A picture or data card placed inside a cell could not be converted.",
    "Hücre içine yerleştirilmiş bir resim veya veri kartı dönüştürülemedi.",
);
pub(super) const NUMBER_FORMAT_UNSUPPORTED: Finding = loss(
    "xlsx.number_format_unsupported",
    "A number uses a display format that cannot be reproduced reliably. The plain value is shown; check it against the original.",
    "Bir sayının görüntü biçimi güvenilir şekilde yeniden üretilemiyor. Yalın değer gösterildi; özgün dosyayla karşılaştırın.",
);
pub(super) const NUMBER_FORMAT_UNDECLARED: Finding = loss(
    "xlsx.number_format_undeclared",
    "A cell refers to a style or number format that the file does not define. The plain value is shown.",
    "Bir hücre, dosyada tanımlanmamış bir stile veya sayı biçimine başvuruyor. Yalın değer gösterildi.",
);
pub(super) const CURRENCY_SYMBOL_UNKNOWN: Finding = loss(
    "xlsx.currency_symbol_unknown",
    "An amount uses the computer's own currency symbol and the file does not say which one. The amount is shown without a symbol.",
    "Bir tutar bilgisayarın kendi para birimi simgesini kullanıyor ve dosya bunun hangisi olduğunu belirtmiyor. Tutar simgesiz gösterildi.",
);
pub(super) const DATE_OUT_OF_RANGE: Finding = loss(
    "xlsx.date_out_of_range",
    "A number formatted as a date or time is outside the range Excel can show (it displays ##### there). The plain number is shown.",
    "Tarih veya saat biçimindeki bir sayı Excel'in gösterebileceği aralığın dışında (Excel burada ##### gösterir). Yalın sayı gösterildi.",
);
pub(super) const NUMBER_FORMAT_APPROXIMATED: Finding = warning(
    "xlsx.number_format_approximated",
    "The value is exact, but fill characters, spacing or the place of the minus sign may differ from Excel.",
    "Değer doğru; ancak dolgu karakterleri, boşluklar veya eksi işaretinin yeri Excel'dekinden farklı olabilir.",
);
pub(super) const REGION_UNSTATED: Finding = warning(
    "xlsx.region_unstated",
    "The file does not state its regional settings, and Excel takes them from the computer. Numbers are written as 1,234.56 and regional dates as year-month-day. Compare them with the original.",
    "Dosya bölge ayarını belirtmiyor; Excel bunu bilgisayardan alır. Sayılar 1,234.56 düzeninde, bölgesel tarihler yıl-ay-gün sırasıyla yazıldı. Özgün dosyayla karşılaştırın.",
);
pub(super) const REGION_TURKISH: Finding = info(
    "xlsx.region_turkish",
    "The file identifies itself as Turkish, so numbers and dates follow Turkish conventions (1.234,56 and 31.12.2024).",
    "Dosya Türkçe olduğunu belirttiği için sayılar ve tarihler Türkçe düzende yazıldı (1.234,56 ve 31.12.2024).",
);
pub(super) const GENERAL_ROUNDED: Finding = info(
    "xlsx.general_rounded",
    "A number in General format is shown with fewer digits than the cell stores, as in Excel.",
    "Genel biçimindeki bir sayı, Excel'de olduğu gibi hücrede kayıtlı olandan daha az basamakla gösterildi.",
);
pub(super) const DIGITS_BEYOND_EXCEL: Finding = warning(
    "xlsx.digits_beyond_excel",
    "A number has more than 15 digits. Excel keeps only the first 15 and shows zeros for the rest, and so does the output.",
    "Bir sayı 15 basamaktan uzun. Excel yalnızca ilk 15 basamağı tutar, kalanını sıfır gösterir; çıktı da aynıdır.",
);
pub(super) const VALUE_HIDDEN: Finding = warning(
    "xlsx.value_hidden_by_format",
    "A cell holds a value that its format hides in Excel. It is left out here too.",
    "Bir hücredeki değer, biçimi nedeniyle Excel'de görünmüyor. Çıktıya da alınmadı.",
);
pub(super) const ZERO_HIDDEN: Finding = info(
    "xlsx.zero_hidden",
    "Zeros that Excel does not show are left blank.",
    "Excel'in göstermediği sıfırlar boş bırakıldı.",
);
pub(super) const VALUE_UNDER_MERGE: Finding = warning(
    "xlsx.value_under_merge",
    "A merged area covers another cell that holds a value. Excel does not show it, so it is left out.",
    "Birleştirilmiş bir alanın altında değer içeren başka bir hücre var. Excel bunu göstermediği için çıktıya alınmadı.",
);
pub(super) const STALE_RESULTS: Finding = warning(
    "xlsx.results_may_be_stale",
    "The file asks Excel to recalculate its formulas on opening, so the stored results may be out of date.",
    "Dosya, açıldığında formüllerin yeniden hesaplanmasını istiyor; kayıtlı sonuçlar güncel olmayabilir.",
);
pub(super) const EXTERNAL_WORKBOOKS: Finding = info(
    "xlsx.external_workbooks_not_read",
    "Formulas refer to other workbooks. Their stored results are used; the other files were not opened.",
    "Formüller başka çalışma kitaplarına başvuruyor. Kayıtlı sonuçlar kullanıldı, diğer dosyalar açılmadı.",
);
pub(super) const FORMULA_VIEW: Finding = warning(
    "xlsx.formula_view",
    "The sheet is set to show formulas. Their results are shown instead.",
    "Sayfa formülleri gösterecek şekilde ayarlanmış. Bunların yerine sonuçları gösterildi.",
);
pub(super) const CONDITIONAL_NUMBER_FORMAT: Finding = loss(
    "xlsx.conditional_number_format",
    "Conditional formatting can change how numbers are written here, and it is not evaluated. Check these numbers against the original.",
    "Buradaki koşullu biçimlendirme sayıların yazılışını değiştirebilir ve değerlendirilmez. Bu sayıları özgün dosyayla karşılaştırın.",
);

// Left out or moved.
pub(super) const HIDDEN_SHEET: Finding = warning(
    "xlsx.hidden_sheet_excluded",
    "A hidden sheet was left out.",
    "Gizli bir sayfa çıktıya alınmadı.",
);
pub(super) const HIDDEN_CELLS: Finding = warning(
    "xlsx.hidden_cells_excluded",
    "Hidden rows or columns contain values. They were left out, as in print.",
    "Gizli satır veya sütunlarda değerler var. Yazdırmada olduğu gibi çıktıya alınmadı.",
);
pub(super) const OUTSIDE_PRINT_AREA: Finding = warning(
    "xlsx.outside_print_area",
    "The sheet has content outside its print area. Only the print area was converted.",
    "Sayfada yazdırma alanının dışında içerik var. Yalnızca yazdırma alanı dönüştürüldü.",
);
/// Safety net: every displayed value is checked for having reached a table.
pub(super) const CONTENT_NOT_PLACED: Finding = loss(
    "xlsx.content_not_placed",
    "A cell could not be placed in the output.",
    "Bir hücre çıktıya yerleştirilemedi.",
);
pub(super) const PRINT_AREA_UNREADABLE: Finding = warning(
    "xlsx.print_area_unreadable",
    "The print area or the print titles are defined by a formula and cannot be determined. The whole sheet was converted.",
    "Yazdırma alanı veya yazdırma başlıkları bir formülle tanımlı ve belirlenemiyor. Sayfanın tamamı dönüştürüldü.",
);
pub(super) const TITLES_NOT_REPEATED: Finding = warning(
    "xlsx.print_titles_not_repeated",
    "UDF cannot repeat title rows on every page. They appear at the start of the table and after each manual page break.",
    "UDF başlık satırlarını her sayfada yineleyemez. Başlıklar tablonun başında ve elle konulan her sayfa sonundan sonra yer alır.",
);
pub(super) const BLANK_RUN_SHORTENED: Finding = warning(
    "xlsx.blank_area_shortened",
    "A long run of empty rows or columns was shortened.",
    "Uzun bir boş satır veya sütun dizisi kısaltıldı.",
);
pub(super) const SHEET_SCALED: Finding = warning(
    "xlsx.sheet_scaled_to_page",
    "The sheet is wider than the page and was scaled down to fit.",
    "Sayfa kâğıttan geniş olduğu için sığacak şekilde küçültüldü.",
);
pub(super) const SHEET_SPLIT: Finding = warning(
    "xlsx.columns_split_across_pages",
    "The sheet is too wide for one page. Its columns continue on the following pages, as in print.",
    "Sayfa tek kâğıda sığmayacak kadar geniş. Sütunlar, yazdırmada olduğu gibi izleyen sayfalarda devam ediyor.",
);
pub(super) const NOTHING_VISIBLE: Finding = warning(
    "xlsx.no_visible_content",
    "The workbook has no visible cell content.",
    "Çalışma kitabında görünür hücre içeriği yok.",
);

// Appearance.
pub(super) const CONDITIONAL_FORMAT: Finding = warning(
    "xlsx.conditional_format_ignored",
    "Conditional formatting (colours, bars, icons) is not carried over.",
    "Koşullu biçimlendirme (renkler, çubuklar, simgeler) aktarılmadı.",
);
pub(super) const TABLE_STYLE: Finding = warning(
    "xlsx.table_style_ignored",
    "The colours and lines of an Excel table style are not carried over. The cell contents are complete.",
    "Excel tablo stilinin renkleri ve çizgileri aktarılmadı. Hücre içerikleri eksiksizdir.",
);
pub(super) const ROTATED_TEXT: Finding = warning(
    "xlsx.rotated_text",
    "Rotated text is written horizontally.",
    "Döndürülmüş metin yatay yazıldı.",
);
pub(super) const SCRIPT_TEXT: Finding = warning(
    "xlsx.superscript_flattened",
    "Superscript or subscript text is written on the baseline. Digits next to it may read as one number.",
    "Üst veya alt simge metin normal satır düzeyinde yazıldı. Yanındaki rakamlarla tek sayı gibi okunabilir.",
);
pub(super) const DIAGONAL_BORDER: Finding = warning(
    "xlsx.diagonal_border_dropped",
    "A diagonal line across a cell cannot be drawn in UDF.",
    "Hücreyi çapraz kesen çizgi UDF'de çizilemez.",
);
pub(super) const REPEATED_FILL_TEXT: Finding = warning(
    "xlsx.fill_alignment",
    "Text that Excel repeats across the cell is written once.",
    "Excel'in hücre boyunca yinelediği metin bir kez yazıldı.",
);
pub(super) const SHRUNK_TEXT: Finding = info(
    "xlsx.shrink_to_fit",
    "Text that Excel shrinks to fit its cell keeps its size and may wrap.",
    "Excel'in hücreye sığdırmak için küçülttüğü metin kendi boyutunda bırakıldı, alt satıra geçebilir.",
);
pub(super) const NUMBER_MAY_OVERFLOW: Finding = info(
    "xlsx.number_may_overflow",
    "A column was widened to keep a number readable. Check its digits before printing.",
    "Sayının tüm basamaklarını göstermek için bir sütun genişletildi. Baskıdan önce basamakları kontrol edin.",
);
pub(super) const TEXT_MAY_WRAP: Finding = info(
    "xlsx.text_may_wrap",
    "A long label may wrap within its cell. Adjacent blank cells remain separate.",
    "Uzun metin kendi hücresinde alt satıra geçebilir. Yanındaki boş hücreler ayrı tutuldu.",
);
pub(super) const CENTER_ACROSS_SELECTION: Finding = warning(
    "xlsx.center_across_selection",
    "Text centered across several cells is centered within its own cell.",
    "Birden fazla hücre boyunca ortalanmış metin kendi hücresinde ortalandı.",
);
pub(super) const PARTIAL_MERGE_BORDER: Finding = warning(
    "xlsx.partial_merge_border",
    "Only part of a merged cell's edge has a border. The whole edge is drawn.",
    "Birleştirilmiş bir hücrenin kenarında çizgi yalnızca kısmen var. Kenarın tamamı çizildi.",
);
pub(super) const RIGHT_TO_LEFT: Finding = warning(
    "xlsx.right_to_left_sheet",
    "The sheet runs from right to left. Its columns are written from left to right.",
    "Sayfa sağdan sola düzenlenmiş. Sütunlar soldan sağa yazıldı.",
);
pub(super) const ROW_COLUMN_HEADINGS: Finding = warning(
    "xlsx.row_column_headings",
    "The printed row numbers and column letters are not carried over.",
    "Yazdırılan satır numaraları ve sütun harfleri aktarılmadı.",
);
pub(super) const PAGE_CENTERING: Finding = info(
    "xlsx.page_centering",
    "Centring the sheet on the page is not possible in UDF.",
    "Sayfanın kâğıtta ortalanması UDF'de mümkün değil.",
);
pub(super) const UNKNOWN_PAPER: Finding = warning(
    "xlsx.unknown_paper_size",
    "The paper size is not recognised. A4 is used.",
    "Kâğıt boyutu tanınmadı. A4 kullanıldı.",
);
pub(super) const IMPOSSIBLE_MARGINS: Finding = warning(
    "xlsx.margins_too_large",
    "The page margins leave no usable space. Default margins are used.",
    "Kenar boşlukları kullanılabilir alan bırakmıyor. Varsayılan boşluklar kullanıldı.",
);
pub(super) const LINK_DROPPED: Finding = warning(
    "xlsx.link_target_dropped",
    "The target of a link inside the workbook or made by a formula is not carried over. The text is kept.",
    "Çalışma kitabı içine giden veya formülle oluşturulan bir bağlantının hedefi aktarılmadı. Metin korundu.",
);

// Objects.
pub(super) const CHART: Finding = loss(
    "xlsx.chart_dropped",
    "A chart could not be converted.",
    "Bir grafik dönüştürülemedi.",
);
pub(super) const DIAGRAM: Finding = loss(
    "xlsx.diagram_dropped",
    "A SmartArt diagram could not be converted.",
    "Bir SmartArt diyagramı dönüştürülemedi.",
);
pub(super) const DRAWING_OBJECT: Finding = loss(
    "xlsx.drawing_object_dropped",
    "An embedded drawing object could not be converted.",
    "Gömülü bir çizim nesnesi dönüştürülemedi.",
);
pub(super) const CHART_SHEET: Finding = loss(
    "xlsx.chart_sheet_dropped",
    "A sheet that consists of a chart could not be converted.",
    "Yalnızca grafikten oluşan bir sayfa dönüştürülemedi.",
);
pub(super) const SPARKLINE: Finding = loss(
    "xlsx.sparkline_dropped",
    "Small charts inside cells (sparklines) could not be converted.",
    "Hücre içindeki küçük grafikler (mini grafikler) dönüştürülemedi.",
);
pub(super) const FORM_CONTROL: Finding = loss(
    "xlsx.form_control_dropped",
    "Form controls such as check boxes could not be converted.",
    "Onay kutusu gibi form denetimleri dönüştürülemedi.",
);
pub(super) const EMBEDDED_OBJECT: Finding = loss(
    "xlsx.embedded_object_dropped",
    "An embedded document or object could not be converted.",
    "Gömülü bir belge veya nesne dönüştürülemedi.",
);
pub(super) const SHAPE_WITHOUT_TEXT: Finding = warning(
    "xlsx.shape_dropped",
    "A drawn line or shape without text was left out.",
    "Metin içermeyen bir çizgi veya şekil çıktıya alınmadı.",
);
pub(super) const TEXT_BOX: Finding = warning(
    "xlsx.text_box_moved",
    "The text of a text box or shape was placed in the document flow next to its original row.",
    "Bir metin kutusunun veya şeklin metni, özgün satırının yanına belge akışı içine yerleştirildi.",
);
pub(super) const OBJECT_NOT_PRINTED: Finding = warning(
    "xlsx.object_not_printed",
    "An object that is hidden or excluded from printing was left out.",
    "Gizli olan veya yazdırılmaması istenen bir nesne çıktıya alınmadı.",
);
pub(super) const PIVOT_TABLE: Finding = warning(
    "xlsx.pivot_table_flattened",
    "A pivot table is written as an ordinary table with its last shown values. Its source data is not included.",
    "Bir özet tablo, son gösterilen değerleriyle sıradan tablo olarak yazıldı. Kaynak verisi çıktıda yer almaz.",
);
pub(super) const SHEET_BACKGROUND: Finding = warning(
    "xlsx.sheet_background_dropped",
    "The background picture of the sheet, which Excel does not print either, was left out.",
    "Excel'in de yazdırmadığı sayfa arka plan resmi çıktıya alınmadı.",
);
pub(super) const UNKNOWN_SHEET_PART: Finding = warning(
    "xlsx.unknown_sheet_content",
    "The sheet contains an element this version does not know. Compare the output with the original.",
    "Sayfa, bu sürümün tanımadığı bir öğe içeriyor. Çıktıyı özgün dosyayla karşılaştırın.",
);
pub(super) const COMMENTS: Finding = warning(
    "xlsx.comments_not_included",
    "Cell comments are not included, as in print.",
    "Hücre açıklamaları, yazdırmada olduğu gibi çıktıya alınmadı.",
);
pub(super) const COMMENTS_APPENDED: Finding = info(
    "xlsx.comments_appended",
    "Cell comments are set to print and were added after the sheet.",
    "Hücre açıklamaları yazdırılacak şekilde ayarlanmış, sayfanın sonuna eklendi.",
);

// Pictures.
pub(super) const PICTURE_MISSING: Finding = loss(
    "xlsx.picture_missing",
    "A picture is not stored in the file.",
    "Bir resim dosyanın içinde kayıtlı değil.",
);
pub(super) const PICTURE_EXTERNAL: Finding = Finding {
    category: DiagnosticCategory::Security,
    ..loss(
        "xlsx.external_picture_blocked",
        "A picture is linked from outside the file. It was not fetched.",
        "Bir resim dosya dışından bağlanmış. Alınmadı.",
    )
};
pub(super) const PICTURE_UNSUPPORTED: Finding = loss(
    "xlsx.picture_format_unsupported",
    "A picture is damaged or in a format that cannot be converted (for example EMF or WMF).",
    "Bir resim bozuk veya dönüştürülemeyen bir biçimde (örneğin EMF ya da WMF).",
);
pub(super) const PICTURE_EFFECTS: Finding = warning(
    "xlsx.picture_effects_ignored",
    "Transparency, recolouring or free rotation of a picture is not carried over.",
    "Bir resmin saydamlığı, yeniden renklendirmesi veya serbest döndürmesi aktarılmadı.",
);

// Headers and footers.
pub(super) const HEADER_PICTURE: Finding = loss(
    "xlsx.header_picture_dropped",
    "A picture in the header or footer could not be converted.",
    "Üst veya alt bilgideki bir resim dönüştürülemedi.",
);
pub(super) const HEADER_VOLATILE: Finding = warning(
    "xlsx.header_field_dropped",
    "The header or footer prints the current date, time or file name. These depend on the moment of printing and were left out.",
    "Üst veya alt bilgi, yazdırma anındaki tarihi, saati veya dosya adını gösteriyor. Yazdırma anına bağlı olduğu için çıktıya alınmadı.",
);
pub(super) const PAGE_COUNT: Finding = warning(
    "xlsx.page_count_dropped",
    "UDF has no field for the total number of pages. The page number is kept.",
    "UDF'de toplam sayfa sayısı alanı yok. Sayfa numarası korundu.",
);
pub(super) const PAGE_LABEL: Finding = warning(
    "xlsx.page_label_dropped",
    "Words around the page number, such as “Page”, were left out. UDF prints only the number.",
    "Sayfa numarasının yanındaki “Sayfa” gibi sözcükler çıkarıldı. UDF yalnızca numarayı yazar.",
);
pub(super) const PAGE_NUMBER_MOVED: Finding = warning(
    "xlsx.page_number_moved",
    "The page number was moved from the header to the footer, the only place UDF supports.",
    "Sayfa numarası üst bilgiden alt bilgiye taşındı; UDF yalnızca orayı destekler.",
);
pub(super) const HEADER_IN_BODY: Finding = warning(
    "xlsx.header_moved_to_body",
    "UDF has one header and footer for the whole document. Headers and footers that differ by sheet or on the first page were placed in the text.",
    "UDF'de belge genelinde tek üst ve alt bilgi bulunur. Sayfaya göre değişen veya ilk sayfaya özel üst ve alt bilgiler metnin içine yerleştirildi.",
);
pub(super) const EVEN_HEADER: Finding = loss(
    "xlsx.even_page_header_dropped",
    "The separate header or footer for even pages cannot be represented in UDF.",
    "Çift sayfalara özel üst veya alt bilgi UDF'de gösterilemez.",
);

/// Groups findings per sheet before handing them to the shared collector.
pub(super) struct Report<'a> {
    sink: &'a mut DiagnosticCollector,
    scope: String,
    open: Vec<(&'static Finding, String, usize)>,
}

impl<'a> Report<'a> {
    pub fn new(sink: &'a mut DiagnosticCollector) -> Self {
        Self {
            sink,
            scope: "workbook".to_string(),
            open: Vec::new(),
        }
    }

    /// Starts collecting for the sheet at this one-based position, reporting what came before.
    pub fn enter_sheet(&mut self, position: usize) {
        self.flush();
        self.scope = format!("sheet[{position}]");
    }

    pub fn leave_sheet(&mut self) {
        self.flush();
        self.scope = "workbook".to_string();
    }

    pub fn note(&mut self, finding: &'static Finding, location: &str) {
        match self
            .open
            .iter_mut()
            .find(|(f, _, _)| f.code == finding.code)
        {
            Some((_, _, count)) => *count += 1,
            None => self.open.push((finding, location.to_string(), 1)),
        }
    }

    pub fn note_cell(&mut self, finding: &'static Finding, (row, col): (u32, u32)) {
        match self
            .open
            .iter_mut()
            .find(|(f, _, _)| f.code == finding.code)
        {
            Some((_, _, count)) => *count += 1,
            None => self.open.push((finding, cell_name(row, col), 1)),
        }
    }

    pub fn flush(&mut self) {
        for (finding, location, count) in self.open.drain(..) {
            let (en, tr) = if count > 1 {
                (
                    format!("{} ({count} places)", finding.en),
                    format!("{} ({count} yerde)", finding.tr),
                )
            } else {
                (finding.en.to_string(), finding.tr.to_string())
            };
            self.sink.push(Diagnostic::new(
                finding.code,
                finding.severity,
                finding.category,
                format!("{}!{location}", self.scope),
                en,
                tr,
            ));
        }
    }
}
