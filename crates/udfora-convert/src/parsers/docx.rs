//! Reads Word documents (`.docx`, OOXML) into the document model.
//!
//! The package is untrusted: every part is read through [`SafeZipArchive`], macros are never run
//! and nothing outside the file is opened. What UDF cannot hold is written as readable text where
//! that is possible, and is always reported.

use std::collections::{BTreeMap, HashMap, HashSet};

use roxmltree::{Document as XmlDoc, Node, NodeId, ParsingOptions};
use sha2::{Digest, Sha256};
use udfora_core::{
    CoreError, Diagnostic, DiagnosticCategory, DiagnosticCollector, DiagnosticSeverity,
    SafeZipArchive, SecurityLimits, SourceFormat, ZipEntryPolicy,
};
use udfora_document::notation::{
    NumberFormat, format_number, is_symbol_font, subscript, superscript, symbol_font_char,
    uppercase,
};
use udfora_document::{
    Block, BorderEdge, BorderStyle, CellBorders, CellPadding, Color, ColumnWidth, Document,
    FieldElement, HeaderFooterKind, HeaderFooterSection, Hyperlink, ImageAnchor, ImageElement,
    ImageResource, Inline, LineSpacing, ListItem, ListKind, PageLayout, PageMargins,
    PageOrientation, Paragraph, ParagraphStyle, StyleDefinition, TabAlignment, TabLeader, TabStop,
    Table, TableCell, TableRow, TextAlignment, TextRun, TextStyle, UnsupportedElement,
    VerticalAlign,
};
use udfora_render::{HayroPdfRenderer, PdfRenderOptions, PdfRenderer, RenderError};

use crate::error::{ConvertError, Result};

const EMUS_PER_POINT: f64 = 12_700.0;
/// Content controls, tables, text boxes and inline wrappers can be nested this deep.
const MAX_NESTING: usize = 32;
/// Headers (or footers) of one document that are carried over.
const MAX_BANDS: usize = 16;
const FALLBACK_FONT: &str = "Times New Roman";

/// Something that is reported about the document as a whole. Repeated cases are counted and
/// reported once, so a long document cannot flood the list.
struct Notice {
    code: &'static str,
    severity: DiagnosticSeverity,
    category: DiagnosticCategory,
    en: &'static str,
    tr: &'static str,
}

macro_rules! notices {
    ($($name:ident: $severity:ident $category:ident $code:literal, $en:literal, $tr:literal;)*) => {
        $(static $name: Notice = Notice {
            code: $code,
            severity: DiagnosticSeverity::$severity,
            category: DiagnosticCategory::$category,
            en: $en,
            tr: $tr,
        };)*
    };
}

notices! {
    MACROS: Warning Security "security.macros_ignored",
        "The document contains macros. They were not run and are not part of the output.",
        "Belgede makro var. Makrolar çalıştırılmadı ve çıktıya alınmadı.";
    EXTERNAL: Warning Security "security.external_resource_blocked",
        "The document refers to a file outside itself. It was not opened or downloaded.",
        "Belge, kendi dışındaki bir dosyaya bağlantı veriyor. Bu dosya açılmadı ve indirilmedi.";
    UNLINKED_STYLES: Warning Fidelity "docx.unlinked_styles",
        "The document has no relationship to its styles file. Those styles were ignored. Check the text and table borders against the source.",
        "Belgenin stil dosyasıyla bağlantısı yok. Bu stiller uygulanmadı. Metni ve tablo kenarlıklarını kaynakla karşılaştırın.";

    TEXT_LOST: Error Fidelity "docx.text_not_converted",
        "Text in an unexpected place of the document could not be carried over.",
        "Belgenin beklenmeyen bir yerindeki metin aktarılamadı.";
    UNKNOWN_BLOCK: Warning Fidelity "docx.unsupported_block",
        "An unknown part of the document was written as plain text.",
        "Belgenin tanınmayan bir bölümü düz metin olarak yazıldı.";
    UNKNOWN_INLINE: Warning Fidelity "docx.unsupported_inline",
        "An unknown element inside a paragraph was written as plain text.",
        "Paragraf içindeki tanınmayan bir öğe düz metin olarak yazıldı.";
    UNKNOWN_EMPTY: Error Fidelity "docx.unsupported_element",
        "An unknown element without text could not be carried over.",
        "Metin içermeyen, tanınmayan bir öğe aktarılamadı.";
    EMBEDDED_DOCUMENT: Error Fidelity "docx.embedded_document_omitted",
        "Another document is inserted here. Its content could not be carried over.",
        "Buraya başka bir belge eklenmiş. İçeriği aktarılamadı.";

    IMAGE_LINKED: Error Fidelity "docx.linked_image_missing",
        "A picture is only linked, not stored in the document, and is missing from the output.",
        "Bir resim belgenin içinde değil, yalnızca bağlantı olarak duruyor; çıktıda yer almıyor.";
    IMAGE_NO_TARGET: Error Fidelity "docx.image_missing_relationship",
        "A picture does not say which image file it shows.",
        "Bir resmin hangi görsel dosyasını gösterdiği belgede belirtilmemiş.";
    IMAGE_NO_PART: Error Fidelity "docx.missing_media_part",
        "The image file of a picture is missing from the document.",
        "Bir resmin görsel dosyası belgede bulunamadı.";
    IMAGE_BROKEN: Error Fidelity "docx.image_decode_failed",
        "The image file of a picture is damaged and could not be read.",
        "Bir resmin görsel dosyası bozuk olduğu için okunamadı.";
    IMAGE_FORMAT: Error Fidelity "docx.unsupported_image_format",
        "A picture uses a format that cannot be converted (for example EMF, WMF or SVG).",
        "Bir resim, dönüştürülemeyen bir biçim kullanıyor (örneğin EMF, WMF veya SVG).";
    IMAGE_FROM_PDF: Warning Fidelity "docx.pdf_picture_rasterized",
        "A PDF inserted as a picture was converted to an image of its first page.",
        "Resim olarak eklenmiş bir PDF, ilk sayfasının görüntüsüne dönüştürüldü.";
    IMAGE_ANGLE: Warning Fidelity "docx.image_rotation_approximated",
        "A picture is rotated at an angle that UDF cannot show; the nearest quarter turn was used.",
        "Bir resim UDF'nin gösteremeyeceği bir açıyla döndürülmüş; en yakın dik açı kullanıldı.";
    IMAGE_FLOATING: Info Compatibility "docx.floating_image_inlined",
        "A freely placed picture was put into the text line, because UDF has no free placement.",
        "Serbest konumlu bir resim, UDF serbest konumu desteklemediği için metin satırına yerleştirildi.";
    IMAGE_LINK: Warning Compatibility "docx.picture_link_dropped",
        "The link behind a picture was dropped; the picture itself is kept.",
        "Bir resmin arkasındaki bağlantı kaldırıldı; resmin kendisi korundu.";

    CHART: Error Fidelity "docx.chart_unsupported",
        "A chart cannot be drawn in UDF. Its title and values were written as text.",
        "Bir grafik UDF'de çizilemiyor. Başlığı ve değerleri metin olarak yazıldı.";
    SMART_ART: Error Fidelity "docx.smartart_unsupported",
        "A SmartArt diagram cannot be drawn in UDF. Only its text was written.",
        "Bir SmartArt şeması UDF'de çizilemiyor. Yalnızca metni yazıldı.";
    DRAWING: Error Fidelity "docx.drawing_unsupported",
        "A drawing made of lines or shapes cannot be shown in UDF and is missing from the output.",
        "Çizgi veya şekillerden oluşan bir çizim UDF'de gösterilemiyor; çıktıda yer almıyor.";
    SHAPE: Warning Fidelity "docx.shape_dropped",
        "A simple line or shape without text was left out, because UDF has no shapes.",
        "Metin içermeyen basit bir çizgi veya şekil, UDF'de şekil bulunmadığı için çıkarıldı.";
    TEXT_BOX: Warning Fidelity "docx.textbox_flattened",
        "The content of a text box was written after the paragraph it belongs to, because UDF has no text boxes.",
        "UDF'de metin kutusu bulunmadığı için bir metin kutusunun içeriği, bağlı olduğu paragrafın altına yazıldı.";
    WORD_ART: Warning Fidelity "docx.wordart_flattened",
        "Decorative text (WordArt or a watermark) was written as normal text.",
        "Süslü yazı (WordArt veya filigran) normal metin olarak yazıldı.";
    OBJECT: Error Fidelity "docx.embedded_object_unsupported",
        "An embedded object could not be carried over.",
        "Belgeye gömülü bir nesne aktarılamadı.";
    OBJECT_PICTURE: Info Compatibility "docx.embedded_object_as_picture",
        "An embedded object was carried over as its preview picture.",
        "Belgeye gömülü bir nesne, önizleme resmi olarak aktarıldı.";

    INSERTED: Warning Fidelity "docx.tracked_insertion_accepted",
        "The document has unaccepted insertions. They are part of the output.",
        "Belgede henüz kabul edilmemiş eklemeler var. Bunlar çıktıya alındı.";
    DELETED: Warning Fidelity "docx.tracked_deletion_omitted",
        "The document has unaccepted deletions. The deleted text is not part of the output.",
        "Belgede henüz kabul edilmemiş silmeler var. Silinen metin çıktıya alınmadı.";
    COMMENTS: Warning Fidelity "docx.comments_omitted",
        "The document has comments. They are not part of the output.",
        "Belgede açıklama notları var. Bunlar çıktıya alınmadı.";
    HIDDEN: Warning Fidelity "docx.hidden_text_omitted",
        "The document contains hidden text. It is not part of the output.",
        "Belgede gizli metin var. Bu metin çıktıya alınmadı.";

    MATH: Warning Fidelity "docx.math_equation_flattened",
        "An equation was written on one line as text.",
        "Bir denklem tek satırlık metin olarak yazıldı.";
    RUBY: Warning Fidelity "docx.ruby_flattened",
        "Small text above a word was written after it in brackets.",
        "Bir kelimenin üzerindeki küçük yazı, kelimeden sonra ayraç içinde yazıldı.";
    SYMBOL: Error Fidelity "docx.symbol_unmapped",
        "A character from a symbol font has no known equivalent and was written as its code.",
        "Sembol yazı tipindeki bir karakterin bilinen karşılığı yok; kodu yazıldı.";
    RAISED: Warning Fidelity "docx.vertical_align_flattened",
        "Raised or lowered text was written on the normal line.",
        "Üst simge veya alt simge olan metin normal satır hizasında yazıldı.";
    SMALL_CAPS: Warning Fidelity "docx.small_caps_dropped",
        "Small capitals were written as normal letters.",
        "Küçük büyük harf (small caps) biçimi normal harfle yazıldı.";

    FIELD_OPEN: Warning Fidelity "docx.field_unclosed",
        "A field (automatic text) is damaged. The text around it was kept.",
        "Bir alan (otomatik metin) bozuk. Çevresindeki metin korundu.";
    FIELD_KEPT: Info Compatibility "docx.field_result_kept",
        "Automatic text such as dates and page references was written as last saved and will not update.",
        "Tarih ve sayfa başvurusu gibi otomatik metinler son kaydedilen hâliyle yazıldı; güncellenmez.";
    FIELD_EMPTY: Error Fidelity "docx.field_without_result",
        "Word calculates some text when it opens the document. That text is not stored in the file and is missing.",
        "Word, belgeyi açarken bazı metinleri hesaplıyor. Bu metin dosyada kayıtlı olmadığı için çıktıda yok.";
    LINK_TARGET: Warning Compatibility "docx.hyperlink_target_missing",
        "The address of a link is missing from the document. Its text was kept.",
        "Bir bağlantının adresi belgede yok. Metni korundu.";

    LAYOUT: Warning Fidelity "docx.section_layout_unified",
        "The document has sections with different margins or page sizes. UDF has one page setup for all pages.",
        "Belgede kenar boşluğu veya sayfa boyutu farklı bölümler var. UDF'de tüm sayfalar aynı düzeni kullanır.";
    COLUMNS: Warning Fidelity "docx.columns_flattened",
        "Text in several columns was written in one column.",
        "Birden çok sütunlu metin tek sütun olarak yazıldı.";
    PAGE_DECORATION: Warning Fidelity "docx.page_borders_dropped",
        "Page borders or line numbers were left out, because UDF does not have them.",
        "Sayfa kenarlığı veya satır numaraları UDF'de bulunmadığı için çıkarıldı.";
    PAGE_NUMBERING: Warning Fidelity "docx.page_number_format_dropped",
        "Page numbers do not start at 1 or are not written as 1, 2, 3 in the source. UYAP Editor always counts from 1.",
        "Kaynakta sayfa numaraları 1'den başlamıyor veya 1, 2, 3 biçiminde değil. UYAP Editör her zaman 1'den sayar.";
    BANDS_DIFFER: Warning Fidelity "docx.section_headers_differ",
        "Some sections have their own header or footer. UDF shows the same one on every page.",
        "Bazı bölümlerin kendi üst veya alt bilgisi var. UDF her sayfada aynısını gösterir.";
    BANDS_DROPPED: Error Fidelity "docx.header_variants_dropped",
        "The document has more different headers or footers than can be carried over.",
        "Belgede aktarılabilecek olandan fazla sayıda farklı üst veya alt bilgi var.";
    BAND_MISSING: Error Fidelity "docx.header_part_missing",
        "A header or footer is missing from the document file.",
        "Bir üst veya alt bilgi belge dosyasında bulunamadı.";

    PARAGRAPH_BORDER: Warning Fidelity "docx.paragraph_borders_dropped",
        "Lines around paragraphs were left out, because UDF does not have them.",
        "Paragrafların çevresindeki çizgiler UDF'de bulunmadığı için çıkarıldı.";
    PARAGRAPH_SHADING: Info Compatibility "docx.paragraph_shading_on_text",
        "The background of a paragraph is only drawn behind its text.",
        "Paragraf arka plan rengi yalnızca metnin arkasında gösterilir.";
    LIST_NUMBERS: Warning Fidelity "docx.list_number_format_approximated",
        "A list numbers its items in words or in another script. The items were numbered 1, 2, 3.",
        "Bir liste maddelerini yazıyla veya başka bir alfabeyle numaralıyor. Maddeler 1, 2, 3 diye numaralandı.";
    CELL_DIRECTION: Warning Fidelity "docx.vertical_text_flattened",
        "Vertical text in a table cell was written horizontally.",
        "Tablo hücresindeki dikey metin yatay yazıldı.";
    CELL_DIAGONAL: Warning Fidelity "docx.diagonal_borders_dropped",
        "Diagonal lines in table cells were left out, because UDF does not have them.",
        "Tablo hücrelerindeki çapraz çizgiler UDF'de bulunmadığı için çıkarıldı.";

    FOOTNOTES: Warning Fidelity "docx.footnotes_appended",
        "Footnotes were written at the end of the document, because UDF has no footnotes.",
        "UDF'de dipnot bulunmadığı için dipnotlar belgenin sonuna yazıldı.";
    ENDNOTES: Warning Fidelity "docx.endnotes_appended",
        "Endnotes were written at the end of the document as normal text.",
        "Sonnotlar belgenin sonuna normal metin olarak yazıldı.";
    NOTE_MISSING: Error Fidelity "docx.note_text_missing",
        "A footnote or endnote reference has no unique matching note.",
        "Bir dipnot veya sonnot başvurusu tek bir notla eşleştirilemedi.";
}

struct Tally {
    notice: &'static Notice,
    count: usize,
    place: String,
}

#[derive(Debug, Clone)]
struct Relationship {
    target: String,
    /// Last part of the relationship type, for example `styles`.
    kind: String,
    external: bool,
}

type Relationships = HashMap<String, Relationship>;

/// Where content is being read.
#[derive(Clone, Copy)]
struct Scope<'s> {
    /// Path of the package part; its relationships are relative to it.
    part: &'s str,
    rels: &'s Relationships,
    /// Page numbers change from page to page only in headers and footers.
    band: bool,
    depth: usize,
    /// Text formatting that a table style gives to the content of a cell.
    cell: Option<&'s CellText>,
}

impl Scope<'_> {
    fn deeper(self) -> Result<Self> {
        if self.depth >= MAX_NESTING {
            return Err(CoreError::SecurityLimitExceeded(format!(
                "DOCX content is nested deeper than {MAX_NESTING} levels"
            ))
            .into());
        }
        Ok(Self {
            depth: self.depth + 1,
            ..self
        })
    }
}

#[derive(Debug, Clone, Default)]
struct CellText {
    run: RunProps,
    para: ParaProps,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Raised {
    Baseline,
    Super,
    Sub,
}

/// Character formatting. `None` means "not set here"; an inner `None` means "set back to automatic".
#[derive(Debug, Clone, Default)]
struct RunProps {
    base: TextStyle,
    color: Option<Option<Color>>,
    highlight: Option<Option<Color>>,
    shading: Option<Option<Color>>,
    caps: Option<bool>,
    small_caps: Option<bool>,
    hidden: Option<bool>,
    raised: Option<Raised>,
    turkish: Option<bool>,
}

impl RunProps {
    fn merge_over(&self, child: &Self) -> Self {
        Self {
            base: self.base.merge_over(&child.base),
            color: child.color.or(self.color),
            highlight: child.highlight.or(self.highlight),
            shading: child.shading.or(self.shading),
            caps: child.caps.or(self.caps),
            small_caps: child.small_caps.or(self.small_caps),
            hidden: child.hidden.or(self.hidden),
            raised: child.raised.or(self.raised),
            turkish: child.turkish.or(self.turkish),
        }
    }

    fn text_style(&self) -> TextStyle {
        let background = self.highlight.flatten().or(self.shading.flatten());
        // Automatic text colour turns white on a dark background.
        let foreground = self
            .color
            .flatten()
            .or_else(|| background.filter(|c| is_dark(*c)).map(|_| Color::WHITE));
        TextStyle {
            foreground,
            background,
            ..self.base.clone()
        }
    }
}

/// Paragraph formatting, kept apart from [`ParagraphStyle`] so that "off" can override "on".
#[derive(Debug, Clone, Default)]
struct ParaProps {
    base: ParagraphStyle,
    page_break_before: Option<bool>,
    keep_next: Option<bool>,
    contextual_spacing: Option<bool>,
    /// Tab stops by position; `None` removes an inherited one.
    tabs: Vec<(f64, Option<TabStop>)>,
    list_id: Option<String>,
    level: Option<usize>,
    shading: Option<Option<Color>>,
    bordered: Option<bool>,
}

impl ParaProps {
    fn merge_over(&self, child: &Self) -> Self {
        let mut tabs = self.tabs.clone();
        for (position, stop) in &child.tabs {
            tabs.retain(|(existing, _)| (existing - position).abs() > 0.5);
            tabs.push((*position, stop.clone()));
        }
        Self {
            base: self.base.merge_over(&child.base),
            page_break_before: child.page_break_before.or(self.page_break_before),
            keep_next: child.keep_next.or(self.keep_next),
            contextual_spacing: child.contextual_spacing.or(self.contextual_spacing),
            tabs,
            list_id: child.list_id.clone().or_else(|| self.list_id.clone()),
            level: child.level.or(self.level),
            shading: child.shading.or(self.shading),
            bordered: child.bordered.or(self.bordered),
        }
    }

    /// Formatting without the list it belongs to.
    fn unnumbered(&self) -> Self {
        Self {
            list_id: None,
            level: None,
            ..self.clone()
        }
    }

    fn paragraph_style(&self) -> ParagraphStyle {
        let mut tabs: Vec<TabStop> = self.tabs.iter().filter_map(|(_, t)| t.clone()).collect();
        tabs.sort_by(|a, b| a.position_pt.total_cmp(&b.position_pt));
        ParagraphStyle {
            page_break_before: self.page_break_before == Some(true),
            keep_with_next: self.keep_next == Some(true),
            list: None,
            tabs,
            ..self.base.clone()
        }
    }
}

#[derive(Debug, Clone, Copy, Default)]
struct TableBorders {
    outer: CellBorders,
    inside_h: Option<BorderEdge>,
    inside_v: Option<BorderEdge>,
}

impl TableBorders {
    fn merge_over(&self, child: &Self) -> Self {
        Self {
            outer: child.outer.effective_with_fallback(&self.outer),
            inside_h: child.inside_h.or(self.inside_h),
            inside_v: child.inside_v.or(self.inside_v),
        }
    }
}

/// Formatting from a table style, for the whole table or for one kind of row, column or corner.
#[derive(Debug, Clone, Default)]
struct TableFormat {
    borders: TableBorders,
    /// Lines that special rows and columns add to one cell.
    edges: CellBorders,
    padding: CellPadding,
    fill: Option<Option<Color>>,
    vertical_align: Option<VerticalAlign>,
    text: CellText,
}

impl TableFormat {
    fn merge_over(&self, child: &Self) -> Self {
        Self {
            borders: self.borders.merge_over(&child.borders),
            edges: child.edges.effective_with_fallback(&self.edges),
            padding: merge_padding(&self.padding, &child.padding),
            fill: child.fill.or(self.fill),
            vertical_align: child.vertical_align.or(self.vertical_align),
            text: CellText {
                run: self.text.run.merge_over(&child.text.run),
                para: self.text.para.merge_over(&child.text.para),
            },
        }
    }
}

#[derive(Debug, Clone)]
struct StyleEntry {
    name: String,
    based_on: Option<String>,
    run: RunProps,
    para: ParaProps,
    table: Option<TableFormat>,
    /// Formats for `firstRow`, `band1Horz` and so on.
    conditional: Vec<(String, TableFormat)>,
    row_band: usize,
    column_band: usize,
}

#[derive(Debug, Default)]
struct Styles {
    run: RunProps,
    para: ParaProps,
    entries: BTreeMap<String, StyleEntry>,
    default_paragraph: Option<String>,
    default_table: Option<String>,
    unlinked: bool,
}

impl Styles {
    /// The style and its ancestors, oldest ancestor first.
    fn chain(&self, id: &str) -> Vec<(&str, &StyleEntry)> {
        let mut chain: Vec<(&str, &StyleEntry)> = Vec::new();
        let mut next = self.entries.get_key_value(id);
        while let Some((id, entry)) = next {
            if chain.len() >= 24 || chain.iter().any(|(seen, _)| *seen == id.as_str()) {
                break;
            }
            chain.push((id.as_str(), entry));
            next = entry
                .based_on
                .as_deref()
                .and_then(|parent| self.entries.get_key_value(parent));
        }
        chain.reverse();
        chain
    }

    fn run_props(&self, id: &str) -> RunProps {
        self.chain(id)
            .iter()
            .fold(RunProps::default(), |all, (_, e)| all.merge_over(&e.run))
    }
}

/// Fonts that styles refer to as "heading font" and "body font".
#[derive(Debug, Default)]
struct Theme {
    major: Option<String>,
    minor: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum LevelFormat {
    Number(NumberFormat),
    Bullet,
    NoLabel,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum LabelEnd {
    Tab,
    Space,
    Nothing,
}

#[derive(Debug, Clone)]
struct Level {
    start: u32,
    format: LevelFormat,
    /// The numbers are written in words or in a script that is not converted.
    approximated: bool,
    /// `%1.%2` stands for the numbers of the first and the second level.
    text: String,
    /// Restart after an item of this level or a higher one; `Some(0)` never restarts.
    restart: Option<usize>,
    legal: bool,
    end: LabelEnd,
    para: ParaProps,
    run: RunProps,
    style: Option<String>,
}

#[derive(Debug, Default)]
struct AbstractList {
    levels: BTreeMap<usize, Level>,
    style_link: Option<String>,
}

#[derive(Debug)]
struct ListInstance {
    abstract_id: String,
    starts: BTreeMap<usize, u32>,
    levels: BTreeMap<usize, Level>,
}

/// Numbers list items the way Word does. All lists built on one definition share its counters.
#[derive(Debug, Default)]
struct Numbering {
    definitions: HashMap<String, AbstractList>,
    instances: HashMap<String, ListInstance>,
    counters: HashMap<String, [Option<u32>; 9]>,
    started: HashSet<(String, usize)>,
    /// Editor lists that can take the next item: id and last number by definition and level.
    running: HashMap<(String, usize), (String, u32)>,
    native_ids: HashSet<String>,
}

struct Label {
    text: String,
    end: LabelEnd,
    run: RunProps,
    /// The editor can number the item itself.
    native: Option<ListItem>,
    approximated: bool,
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum BandVariant {
    First,
    #[default]
    Default,
    Even,
}

#[derive(Debug, Clone, Default)]
struct Section {
    layout: PageLayout,
    /// Starts on the same page as the end of the previous section.
    continuous: bool,
    title_page: bool,
    headers: BTreeMap<BandVariant, String>,
    footers: BTreeMap<BandVariant, String>,
}

#[derive(Debug)]
struct Settings {
    even_and_odd: bool,
    gutter_at_top: bool,
    footnotes: NoteFormat,
    endnotes: NoteFormat,
    /// Language for capital letters when the text does not name one.
    turkish: bool,
}

#[derive(Debug, Clone, Copy)]
struct NoteFormat {
    format: NumberFormat,
    start: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum NoteKind {
    Footnote,
    Endnote,
}

/// A field ("automatic text") or link whose end has not been reached.
#[derive(Debug, Default)]
struct OpenField {
    instruction: String,
    in_result: bool,
    /// Where the result starts in the paragraph.
    start: usize,
    /// Text that arrived before the result. It belongs to the instruction, unless the field turns
    /// out to be damaged.
    withheld: Vec<Inline>,
    /// State of a check box or drop-down list.
    form_value: Option<String>,
    link: Option<String>,
    /// Opened by an element that also closes it, not by field characters.
    from_element: bool,
    style: TextStyle,
}

/// A paragraph while its content is being read.
#[derive(Default)]
struct OpenParagraph {
    style: ParagraphStyle,
    run: RunProps,
    /// Formatting of the paragraph mark, which sets the height of an empty line.
    empty_line: TextStyle,
    inlines: Vec<Inline>,
    fields: Vec<OpenField>,
    boxes: Vec<Block>,
    blocks: Vec<Block>,
    place: String,
}

impl OpenParagraph {
    fn push(&mut self, inline: Inline) {
        match self.fields.iter_mut().find(|f| !f.in_result) {
            Some(field) => field.withheld.push(inline),
            None => self.inlines.push(inline),
        }
    }

    fn text(&mut self, text: impl Into<String>, style: &TextStyle) {
        let text = text.into();
        if !text.is_empty() {
            self.push(Inline::TextRun(TextRun {
                text,
                style: style.clone(),
            }));
        }
    }

    /// Ends the current stretch of text, for example at a page break.
    fn finish_part(&mut self) {
        if !self.inlines.is_empty() {
            self.blocks.push(Block::Paragraph(Paragraph {
                style_name: Some("hvl-default".to_string()),
                style: self.style.clone(),
                default_text_style: self.run.text_style(),
                inlines: std::mem::take(&mut self.inlines),
            }));
            self.style.list = None;
            self.style.page_break_before = false;
            self.style.first_line_indent_pt = None;
        }
        for field in &mut self.fields {
            field.start = 0;
        }
        self.blocks.append(&mut self.boxes);
    }
}

/// Collects blocks and remembers what is needed for "no space between paragraphs of one style".
#[derive(Default)]
struct BlockSink {
    blocks: Vec<Block>,
    previous: Option<(usize, String, bool)>,
}

#[derive(Debug, Clone)]
struct LoadedPicture {
    resource_id: String,
    width_pt: f64,
    height_pt: f64,
}

/// Crop from the left, top, right and bottom edge, as parts of the full size.
type Crop = (f64, f64, f64, f64);

#[derive(Debug, Clone, Copy, Default, PartialEq)]
struct Turn {
    degrees: f64,
    flip_h: bool,
    flip_v: bool,
}

impl Turn {
    /// Clockwise quarter turns, 0 to 3.
    fn quarters(self) -> u8 {
        ((self.degrees / 90.0).round() as i64).rem_euclid(4) as u8
    }

    fn is_exact(self) -> bool {
        (self.degrees / 90.0 - (self.degrees / 90.0).round()).abs() < 0.01
    }
}

/// A converted picture, or what to report every time the document uses it.
type PictureOutcome = std::result::Result<LoadedPicture, &'static Notice>;

/// How a picture is shown in the document.
#[derive(Default)]
struct Placement {
    size: Option<(f64, f64)>,
    turn: Turn,
    floating: bool,
    alt_text: Option<String>,
}

/// What one drawing consists of, besides its pictures.
struct Shapes {
    /// Lines and shapes without text.
    bare: usize,
    /// One of them is drawn by hand or point by point.
    freehand: bool,
    boxes: usize,
    /// A picture, text or data of the drawing is part of the output.
    carried: bool,
}

/// Parses an untrusted `.docx` file. Macros are never run and external files are never opened.
pub fn parse_docx_bytes(
    bytes: &[u8],
    limits: &SecurityLimits,
    diagnostics: &mut DiagnosticCollector,
) -> Result<Document> {
    let archive = SafeZipArchive::from_bytes(bytes, limits, ZipEntryPolicy::AllowSubdirectories)?;
    let package = Package {
        archive: &archive,
        limits,
    };

    let main = package.main_part()?;
    let rels = package.relationships(&main)?;
    let main_text = package
        .text(&main)?
        .ok_or_else(|| ConvertError::InvalidDocx(format!("missing {main}")))?;
    let main_xml = parse_xml(&main_text, &main, limits)?;
    let body = child(main_xml.root_element(), "body")
        .ok_or_else(|| ConvertError::InvalidDocx("missing <w:body> element".to_string()))?;

    let theme = package.theme(&main, &rels)?;
    let styles = package.styles(&main, &rels, &theme)?;
    let numbering = package.numbering(&main, &rels, &theme)?;
    let settings = package.settings(&main, &rels, &main_text)?;

    let mut doc = Document::default();
    doc.metadata.source_format = Some(SourceFormat::Docx);
    package.core_properties(&mut doc)?;
    for (id, entry) in &styles.entries {
        let props = entry.para.paragraph_style();
        doc.styles.push(StyleDefinition {
            name: if entry.name.is_empty() {
                id.clone()
            } else {
                entry.name.clone()
            },
            description: Some(entry.name.clone()),
            based_on: entry.based_on.clone(),
            text: entry.run.text_style(),
            paragraph: props,
        });
    }

    let mut parser = Parser {
        package,
        doc,
        styles,
        numbering,
        settings,
        theme,
        tally: Vec::new(),
        total_image_bytes: 0,
        pictures: HashMap::new(),
        decoded_pixels: 0,
        seen_text: HashSet::new(),
        footnotes: Vec::new(),
        endnotes: Vec::new(),
        note_label: None,
        section_at: HashMap::new(),
        sections: Vec::new(),
    };
    if archive
        .entry_names()
        .iter()
        .any(|n| n.ends_with("/vbaProject.bin") || n.ends_with("/vbaData.xml"))
    {
        parser.report(&MACROS, "word/vbaProject.bin");
    }
    if parser.styles.unlinked {
        parser.report(&UNLINKED_STYLES, &main);
    }

    parser.read_sections(body);
    let scope = Scope {
        part: &main,
        rels: &rels,
        band: false,
        depth: 0,
        cell: None,
    };
    parser.doc.body = parser.parse_blocks(body, "body", scope)?;
    parser.check_text(body, &main);
    parser.read_bands(&main, &rels)?;
    parser.append_notes(NoteKind::Footnote, &main, &rels)?;
    parser.append_notes(NoteKind::Endnote, &main, &rels)?;

    for tally in std::mem::take(&mut parser.tally) {
        diagnostics.push(tally.into_diagnostic());
    }
    Ok(parser.doc)
}

impl Tally {
    fn into_diagnostic(self) -> Diagnostic {
        let Notice {
            code,
            severity,
            category,
            en,
            tr,
        } = *self.notice;
        let (en, tr) = match self.count {
            0 | 1 => (en.to_string(), tr.to_string()),
            n => (format!("{en} ({n} times)"), format!("{tr} ({n} kez)")),
        };
        Diagnostic::new(code, severity, category, self.place, en, tr)
    }
}

/// The file as a set of parts that refer to each other.
#[derive(Clone, Copy)]
struct Package<'a> {
    archive: &'a SafeZipArchive,
    limits: &'a SecurityLimits,
}

impl Package<'_> {
    fn text(&self, part: &str) -> Result<Option<String>> {
        self.archive
            .get_bytes(part)
            .map(|raw| decode_xml_text(raw, part, self.limits))
            .transpose()
    }

    /// Path of the part that `target` names when used in `base`.
    ///
    /// A target that leaves the package is an attack or a badly damaged file, never a picture that
    /// happens to be missing.
    fn resolve(&self, base: &str, target: &str) -> Result<String> {
        let target = target.replace('\\', "/");
        let target = target.split(['#', '?']).next().unwrap_or_default();
        let mut path: Vec<&str> = Vec::new();
        if !target.starts_with('/') {
            path.extend(base.split('/'));
            path.pop();
        }
        for segment in target.split('/') {
            match segment {
                "" | "." => {}
                ".." => {
                    if path.pop().is_none() {
                        return Err(CoreError::UnsafeArchiveEntry(format!(
                            "a relationship of '{base}' points outside the DOCX package"
                        ))
                        .into());
                    }
                }
                name => path.push(name),
            }
        }
        let resolved = path.join("/");
        if self.archive.contains(&resolved) {
            return Ok(resolved);
        }
        // Some programs escape names, use another letter case or write paths from the root.
        let decoded = percent_decode(&resolved);
        let from_root = target.trim_start_matches('/');
        Ok(self
            .archive
            .entry_names()
            .iter()
            .find(|name| {
                name.eq_ignore_ascii_case(&resolved)
                    || name.eq_ignore_ascii_case(&decoded)
                    || name.as_str() == from_root
            })
            .cloned()
            .unwrap_or(resolved))
    }

    fn main_part(&self) -> Result<String> {
        const USUAL: &str = "word/document.xml";
        let rels = self.relationships("")?;
        let named = rels
            .values()
            .find(|r| r.kind == "officeDocument" && !r.external)
            .map(|r| self.resolve("", &r.target))
            .transpose()?;
        match named {
            Some(path) if self.archive.contains(&path) => Ok(path),
            _ if self.archive.contains(USUAL) => Ok(USUAL.to_string()),
            _ => Err(ConvertError::InvalidDocx(
                "missing word/document.xml".to_string(),
            )),
        }
    }

    /// Path of a part that belongs to the main part, such as its styles.
    fn companion(&self, main: &str, rels: &Relationships, kind: &str) -> Result<String> {
        match rels.values().find(|r| r.kind == kind && !r.external) {
            Some(rel) => self.resolve(main, &rel.target),
            None => self.resolve(main, &format!("{kind}.xml")),
        }
    }

    fn relationships(&self, part: &str) -> Result<Relationships> {
        let path = match part.rsplit_once('/') {
            Some((folder, file)) => format!("{folder}/_rels/{file}.rels"),
            None => format!("_rels/{part}.rels"),
        };
        let mut out = Relationships::new();
        let Some(text) = self.text(&path)? else {
            return Ok(out);
        };
        let xml = parse_xml(&text, &path, self.limits)?;
        for rel in elements(xml.root_element()).filter(|n| local(*n) == "Relationship") {
            if let (Some(id), Some(target)) = (rel.attribute("Id"), rel.attribute("Target")) {
                let external = rel
                    .attribute("TargetMode")
                    .is_some_and(|mode| mode.eq_ignore_ascii_case("external"))
                    || target.contains("://");
                let kind = rel.attribute("Type").unwrap_or_default();
                out.insert(
                    id.to_string(),
                    Relationship {
                        target: target.to_string(),
                        kind: kind.rsplit('/').next().unwrap_or_default().to_string(),
                        external,
                    },
                );
            }
        }
        Ok(out)
    }

    fn core_properties(&self, doc: &mut Document) -> Result<()> {
        const PART: &str = "docProps/core.xml";
        let Some(text) = self.text(PART)? else {
            return Ok(());
        };
        let xml = parse_xml(&text, PART, self.limits)?;
        for property in elements(xml.root_element()) {
            let value = own_text(property).trim().to_string();
            if value.is_empty() {
                continue;
            }
            match local(property) {
                "title" => doc.metadata.title = Some(value),
                "creator" => doc.metadata.author = Some(value),
                "subject" => doc.metadata.subject = Some(value),
                "language" => doc.metadata.language = Some(value),
                _ => {}
            }
        }
        Ok(())
    }

    fn theme(&self, main: &str, rels: &Relationships) -> Result<Theme> {
        let path = match rels.values().find(|r| r.kind == "theme" && !r.external) {
            Some(rel) => self.resolve(main, &rel.target)?,
            None => return Ok(Theme::default()),
        };
        let Some(text) = self.text(&path)? else {
            return Ok(Theme::default());
        };
        let xml = parse_xml(&text, &path, self.limits)?;
        let font = |group: &str| {
            xml.descendants()
                .find(|n| local(*n) == group)
                .and_then(|n| child(n, "latin"))
                .and_then(|n| attr(n, "typeface"))
                .filter(|name| !name.trim().is_empty())
                .map(ToString::to_string)
        };
        Ok(Theme {
            major: font("majorFont"),
            minor: font("minorFont"),
        })
    }

    fn settings(&self, main: &str, rels: &Relationships, main_text: &str) -> Result<Settings> {
        let mut settings = Settings {
            even_and_odd: false,
            gutter_at_top: false,
            footnotes: NoteFormat {
                format: NumberFormat::Decimal,
                start: 1,
            },
            endnotes: NoteFormat {
                format: NumberFormat::LowerRoman,
                start: 1,
            },
            turkish: main_text.contains(['ğ', 'Ğ', 'ı', 'İ', 'ş', 'Ş']),
        };
        let path = self.companion(main, rels, "settings")?;
        let Some(text) = self.text(&path)? else {
            return Ok(settings);
        };
        let xml = parse_xml(&text, &path, self.limits)?;
        for node in elements(xml.root_element()) {
            match local(node) {
                "evenAndOddHeaders" => settings.even_and_odd = is_on(node),
                "gutterAtTop" => settings.gutter_at_top = is_on(node),
                "footnotePr" => settings.footnotes.update(node),
                "endnotePr" => settings.endnotes.update(node),
                _ => {}
            }
        }
        Ok(settings)
    }

    fn styles(&self, main: &str, rels: &Relationships, theme: &Theme) -> Result<Styles> {
        let mut styles = Styles {
            run: RunProps {
                base: TextStyle {
                    font_family: Some(FALLBACK_FONT.to_string()),
                    font_size_pt: Some(12.0),
                    ..TextStyle::default()
                },
                ..RunProps::default()
            },
            ..Styles::default()
        };
        // A stray styles.xml is not part of the main document. Applying it can
        // invent borders or hide otherwise visible text through w:vanish.
        let mut links = rels.values().filter(|rel| rel.kind == "styles");
        let Some(link) = links.next() else {
            styles.unlinked = self.archive.contains(&self.resolve(main, "styles.xml")?);
            return Ok(styles);
        };
        if link.external || links.next().is_some() {
            return Err(ConvertError::InvalidDocx(
                "external or ambiguous styles relationship".to_string(),
            ));
        }
        let path = self.resolve(main, &link.target)?;
        let text = self.text(&path)?.ok_or_else(|| {
            ConvertError::InvalidDocx("missing referenced styles part".to_string())
        })?;
        let xml = parse_xml(&text, &path, self.limits)?;
        let root = xml.root_element();
        if let Some(defaults) = child(root, "docDefaults") {
            if let Some(props) = child(defaults, "rPrDefault").and_then(|d| child(d, "rPr")) {
                // Without a size in the file, Word uses 10 pt.
                styles.run.base.font_size_pt = Some(10.0);
                styles.run = styles.run.merge_over(&run_props(props, theme));
            }
            if let Some(props) = child(defaults, "pPrDefault").and_then(|d| child(d, "pPr")) {
                styles.para = para_props(props);
            }
        }
        for node in elements(root).filter(|n| local(*n) == "style") {
            let Some(id) = attr(node, "styleId") else {
                continue;
            };
            let kind = attr(node, "type").unwrap_or("paragraph");
            if attr(node, "default").is_some_and(is_true) {
                match kind {
                    "paragraph" => styles.default_paragraph = Some(id.to_string()),
                    "table" => styles.default_table = Some(id.to_string()),
                    _ => {}
                }
            }
            let band = |name: &str| {
                child(node, "tblPr")
                    .and_then(|p| child(p, name))
                    .and_then(|n| attr(n, "val"))
                    .and_then(|v| v.parse::<usize>().ok())
                    .unwrap_or(1)
                    .clamp(1, 1000)
            };
            styles.entries.insert(
                id.to_string(),
                StyleEntry {
                    name: child(node, "name")
                        .and_then(|n| attr(n, "val"))
                        .unwrap_or(id)
                        .to_string(),
                    based_on: child(node, "basedOn")
                        .and_then(|n| attr(n, "val"))
                        .map(ToString::to_string),
                    run: child(node, "rPr")
                        .map(|p| run_props(p, theme))
                        .unwrap_or_default(),
                    para: child(node, "pPr").map(para_props).unwrap_or_default(),
                    table: (kind == "table").then(|| table_format(node, theme)),
                    conditional: elements(node)
                        .filter(|n| local(*n) == "tblStylePr")
                        .filter_map(|n| {
                            Some((attr(n, "type")?.to_string(), table_format(n, theme)))
                        })
                        .collect(),
                    row_band: band("tblStyleRowBandSize"),
                    column_band: band("tblStyleColBandSize"),
                },
            );
        }
        Ok(styles)
    }

    fn numbering(&self, main: &str, rels: &Relationships, theme: &Theme) -> Result<Numbering> {
        let mut numbering = Numbering::default();
        let path = self.companion(main, rels, "numbering")?;
        let Some(text) = self.text(&path)? else {
            return Ok(numbering);
        };
        let xml = parse_xml(&text, &path, self.limits)?;
        for node in elements(xml.root_element()) {
            match local(node) {
                "abstractNum" => {
                    let Some(id) = attr(node, "abstractNumId") else {
                        continue;
                    };
                    let levels = elements(node)
                        .filter(|n| local(*n) == "lvl")
                        .filter_map(|n| list_level(n, theme))
                        .collect();
                    let link = child(node, "numStyleLink").and_then(|n| attr(n, "val"));
                    numbering.definitions.insert(
                        id.to_string(),
                        AbstractList {
                            levels,
                            style_link: link.map(ToString::to_string),
                        },
                    );
                }
                "num" => {
                    let (Some(id), Some(abstract_id)) = (
                        attr(node, "numId"),
                        child(node, "abstractNumId").and_then(|n| attr(n, "val")),
                    ) else {
                        continue;
                    };
                    let mut instance = ListInstance {
                        abstract_id: abstract_id.to_string(),
                        starts: BTreeMap::new(),
                        levels: BTreeMap::new(),
                    };
                    for change in elements(node).filter(|n| local(*n) == "lvlOverride") {
                        let Some(index) = level_index(attr(change, "ilvl")) else {
                            continue;
                        };
                        if let Some(start) = child(change, "startOverride")
                            .and_then(|n| attr(n, "val"))
                            .and_then(|v| v.parse().ok())
                        {
                            instance.starts.insert(index, start);
                        }
                        if let Some((_, level)) =
                            child(change, "lvl").and_then(|n| list_level(n, theme))
                        {
                            instance.levels.insert(index, level);
                        }
                    }
                    numbering.instances.insert(id.to_string(), instance);
                }
                _ => {}
            }
        }
        Ok(numbering)
    }
}

struct Parser<'a> {
    package: Package<'a>,
    doc: Document,
    styles: Styles,
    numbering: Numbering,
    settings: Settings,
    theme: Theme,
    tally: Vec<Tally>,
    total_image_bytes: usize,
    /// Pictures that were already converted; documents often repeat a logo on every page.
    pictures: HashMap<String, PictureOutcome>,
    decoded_pixels: u64,
    /// Text elements of the current part that were read.
    seen_text: HashSet<NodeId>,
    /// Ids of the notes in the order in which the text refers to them.
    footnotes: Vec<String>,
    endnotes: Vec<String>,
    /// Number of the note that is being read, until it has been written.
    note_label: Option<String>,
    /// Which section ends at a `<w:sectPr>`.
    section_at: HashMap<NodeId, usize>,
    sections: Vec<Section>,
}

impl Parser<'_> {
    fn report(&mut self, notice: &'static Notice, place: &str) {
        match self.tally.iter_mut().find(|t| t.notice.code == notice.code) {
            Some(tally) => tally.count += 1,
            None => self.tally.push(Tally {
                notice,
                count: 1,
                place: place.to_string(),
            }),
        }
    }

    /// Reads the page setup of all sections and picks the one that fits most of the document.
    fn read_sections(&mut self, body: Node<'_, '_>) {
        let ends: Vec<Node<'_, '_>> = body
            .descendants()
            .filter(|n| {
                local(*n) == "sectPr"
                    && n.parent()
                        .is_some_and(|p| matches!(local(p), "pPr" | "body"))
            })
            .collect();
        let mut sections: Vec<Section> = Vec::new();
        for (index, end) in ends.iter().enumerate() {
            let mut section = self.section(*end);
            // A section without a header of its own repeats the one before it.
            if let Some(previous) = sections.last() {
                for (own, inherited) in [
                    (&mut section.headers, &previous.headers),
                    (&mut section.footers, &previous.footers),
                ] {
                    for (variant, id) in inherited {
                        own.entry(*variant).or_insert_with(|| id.clone());
                    }
                }
            }
            self.section_at.insert(end.id(), index);
            sections.push(section);
        }
        if sections.is_empty() {
            return;
        }

        let mut weight = vec![0usize; sections.len()];
        let mut current = 0;
        for block in elements(body) {
            weight[current.min(sections.len() - 1)] += 1 + block
                .descendants()
                .filter(|n| matches!(local(*n), "p" | "drawing" | "pict"))
                .count();
            if block
                .descendants()
                .any(|n| self.section_at.contains_key(&n.id()))
            {
                current += 1;
            }
        }
        // Weights of sections that share a layout count together.
        let share = |of: &Section| -> usize {
            sections
                .iter()
                .zip(&weight)
                .filter(|(s, _)| same_layout(&s.layout, &of.layout))
                .map(|(_, w)| w)
                .sum()
        };
        let mut main = 0;
        for index in 1..sections.len() {
            if share(&sections[index]) > share(&sections[main]) {
                main = index;
            }
        }
        self.doc.page_layout = sections[main].layout.clone();
        for section in &sections {
            if !same_layout(&section.layout, &sections[main].layout) {
                self.report(&LAYOUT, "body.sectPr");
            }
        }
        self.sections = sections;
    }

    fn section(&mut self, node: Node<'_, '_>) -> Section {
        const PLACE: &str = "body.sectPr";
        let mut section = Section {
            layout: page_layout(node, self.settings.gutter_at_top),
            ..Section::default()
        };
        for item in elements(node) {
            match local(item) {
                "type" => {
                    section.continuous =
                        matches!(attr(item, "val"), Some("continuous") | Some("nextColumn"));
                }
                "titlePg" => section.title_page = is_on(item),
                "headerReference" | "footerReference" => {
                    let variant = match attr(item, "type") {
                        Some("first") => BandVariant::First,
                        Some("even") => BandVariant::Even,
                        _ => BandVariant::Default,
                    };
                    let target = if local(item) == "headerReference" {
                        &mut section.headers
                    } else {
                        &mut section.footers
                    };
                    target.insert(variant, attr_r(item, "id").unwrap_or_default().to_string());
                }
                "cols" => {
                    let count = attr(item, "num")
                        .and_then(|v| v.parse::<usize>().ok())
                        .unwrap_or_else(|| elements(item).filter(|n| local(*n) == "col").count());
                    if count > 1 {
                        self.report(&COLUMNS, PLACE);
                    }
                }
                "pgBorders" | "lnNumType" => {
                    if elements(item).any(|n| !is_no_border(n)) || local(item) == "lnNumType" {
                        self.report(&PAGE_DECORATION, PLACE);
                    }
                }
                "pgNumType" => {
                    if attr(item, "start").is_some_and(|v| v != "1")
                        || attr(item, "fmt").is_some_and(|v| v != "decimal")
                    {
                        self.report(&PAGE_NUMBERING, PLACE);
                    }
                }
                "footnotePr" => self.settings.footnotes.update(item),
                "endnotePr" => self.settings.endnotes.update(item),
                _ => {}
            }
        }
        section
    }

    /// Reads the headers and footers that the sections use.
    fn read_bands(&mut self, main: &str, rels: &Relationships) -> Result<()> {
        for kind in [HeaderFooterKind::Header, HeaderFooterKind::Footer] {
            let mut wanted: Vec<(String, u32)> = Vec::new();
            for (index, section) in self.sections.iter().enumerate() {
                let bands = match kind {
                    HeaderFooterKind::Header => &section.headers,
                    HeaderFooterKind::Footer => &section.footers,
                };
                for (variant, id) in bands {
                    let start_page = match variant {
                        BandVariant::First if !section.title_page => continue,
                        BandVariant::Even if !self.settings.even_and_odd => continue,
                        BandVariant::First => 1,
                        // The first page has its own header, or none at all.
                        _ if section.title_page && index == 0 => 2,
                        _ => 1,
                    };
                    if !wanted.iter().any(|(known, _)| known == id) {
                        wanted.push((id.clone(), start_page));
                    }
                }
            }
            let place = match kind {
                HeaderFooterKind::Header => "headers",
                HeaderFooterKind::Footer => "footers",
            };
            let mut later_differs = false;
            let mut read: Vec<HeaderFooterSection> = Vec::new();
            for (index, (id, start_page)) in wanted.into_iter().enumerate() {
                let place = format!("{place}[{index}]");
                if read.len() >= MAX_BANDS || index >= 4 * MAX_BANDS {
                    self.report(&BANDS_DROPPED, &place);
                    continue;
                }
                let Some(blocks) = self.band_blocks(&id, main, rels, &place)? else {
                    continue;
                };
                if read
                    .iter()
                    .any(|known| known.start_page == start_page && known.blocks == blocks)
                {
                    continue;
                }
                let first_section = self.sections.first().is_some_and(|s| {
                    s.headers
                        .values()
                        .chain(s.footers.values())
                        .any(|v| *v == id)
                });
                later_differs |= !first_section && !read.iter().any(|known| known.blocks == blocks);
                read.push(HeaderFooterSection {
                    kind,
                    start_page,
                    blocks,
                });
            }
            if later_differs {
                self.report(&BANDS_DIFFER, place);
            }
            match kind {
                HeaderFooterKind::Header => self.doc.headers = read,
                HeaderFooterKind::Footer => self.doc.footers = read,
            }
        }
        Ok(())
    }

    fn band_blocks(
        &mut self,
        id: &str,
        main: &str,
        rels: &Relationships,
        place: &str,
    ) -> Result<Option<Vec<Block>>> {
        let Some(rel) = rels.get(id) else {
            self.report(&BAND_MISSING, place);
            return Ok(None);
        };
        if rel.external {
            self.report(&EXTERNAL, place);
            self.report(&BAND_MISSING, place);
            return Ok(None);
        }
        let package = self.package;
        let part = package.resolve(main, &rel.target)?;
        let Some(text) = package.text(&part)? else {
            self.report(&BAND_MISSING, place);
            return Ok(None);
        };
        let xml = parse_xml(&text, &part, package.limits)?;
        let own_rels = package.relationships(&part)?;
        self.seen_text.clear();
        let blocks = self.parse_blocks(
            xml.root_element(),
            place,
            Scope {
                part: &part,
                rels: &own_rels,
                band: true,
                depth: 0,
                cell: None,
            },
        )?;
        self.check_text(xml.root_element(), &part);
        Ok(Some(blocks))
    }

    /// Only live references may disclose note text. Removed content can leave unused parts.
    fn append_notes(&mut self, kind: NoteKind, main: &str, rels: &Relationships) -> Result<()> {
        let (name, title, notice, format, order) = match kind {
            NoteKind::Footnote => (
                "footnotes",
                "Dipnotlar",
                &FOOTNOTES,
                self.settings.footnotes,
                std::mem::take(&mut self.footnotes),
            ),
            NoteKind::Endnote => (
                "endnotes",
                "Sonnotlar",
                &ENDNOTES,
                self.settings.endnotes,
                std::mem::take(&mut self.endnotes),
            ),
        };
        if order.is_empty() {
            return Ok(());
        }
        let package = self.package;
        let part = package.companion(main, rels, name)?;
        let Some(text) = package.text(&part)? else {
            for _ in &order {
                self.report(&NOTE_MISSING, &part);
            }
            return Ok(());
        };
        let xml = parse_xml(&text, &part, package.limits)?;
        let own_rels = package.relationships(&part)?;
        let mut notes = HashMap::new();
        let tag = name.trim_end_matches('s');
        for node in elements(xml.root_element()) {
            if local(node) == tag
                && matches!(attr(node, "type"), None | Some("normal"))
                && let Some(id) = attr(node, "id").filter(|id| !id.is_empty())
            {
                notes
                    .entry(id)
                    .and_modify(|previous| *previous = None)
                    .or_insert(Some(node));
            }
        }
        self.seen_text.clear();
        let mut written: Vec<Block> = Vec::new();
        for (index, id) in order.iter().enumerate() {
            let Some(&Some(node)) = notes.get(id.as_str()) else {
                self.report(&NOTE_MISSING, &part);
                continue;
            };
            self.note_label = Some(format.label(index));
            let mut blocks = self.parse_blocks(
                node,
                name,
                Scope {
                    part: &part,
                    rels: &own_rels,
                    band: false,
                    depth: 0,
                    cell: None,
                },
            )?;
            self.check_text(node, &part);
            let unused_label = self.note_label.take();
            if !blocks.iter().any(has_visible_content) {
                continue;
            }
            if let Some(label) = unused_label {
                let run = Inline::TextRun(TextRun::plain(format!("{label} ")));
                match blocks.first_mut() {
                    Some(Block::Paragraph(p)) => p.inlines.insert(0, run),
                    _ => blocks.insert(
                        0,
                        Block::Paragraph(Paragraph {
                            inlines: vec![run],
                            ..Paragraph::default()
                        }),
                    ),
                }
            }
            written.append(&mut blocks);
        }
        if !written.is_empty() {
            self.report(notice, &part);
            let mut style = self.styles.run.text_style();
            style.bold = Some(true);
            self.doc.body.push(Block::Paragraph(Paragraph {
                style_name: Some("hvl-default".to_string()),
                style: ParagraphStyle {
                    space_before_pt: Some(12.0),
                    space_after_pt: Some(4.0),
                    keep_with_next: true,
                    ..ParagraphStyle::default()
                },
                inlines: vec![Inline::TextRun(TextRun {
                    text: title.to_string(),
                    style: style.clone(),
                })],
                default_text_style: style,
            }));
            self.doc.body.append(&mut written);
        }
        Ok(())
    }

    /// Looks for text that no part of this parser has read. Whatever the cause, a document must
    /// not lose text without a word.
    fn check_text(&mut self, root: Node<'_, '_>, part: &str) {
        let lost = visible_descendants(root, true)
            .into_iter()
            .filter(|n| {
                is_text(*n) && !own_text(*n).trim().is_empty() && !self.seen_text.contains(&n.id())
            })
            .count();
        for _ in 0..lost {
            self.report(&TEXT_LOST, part);
        }
    }

    /// Marks text that is left out on purpose and reported in another way.
    fn skip_text(&mut self, node: Node<'_, '_>) -> bool {
        let mut any = false;
        for text in node.descendants().filter(|n| is_text(*n)) {
            any |= !own_text(text).trim().is_empty();
            self.seen_text.insert(text.id());
        }
        any
    }

    /// All text below a node, for elements that are only known as text.
    fn take_text(&mut self, node: Node<'_, '_>) -> String {
        let mut out = String::new();
        for next in visible_descendants(node, true) {
            match local(next) {
                "t" => {
                    self.seen_text.insert(next.id());
                    out.push_str(&own_text(next));
                }
                "tab" | "br" | "cr" => out.push(' '),
                "p" if !out.is_empty() => out.push('\n'),
                _ => {}
            }
        }
        out.trim().to_string()
    }
}

impl NoteFormat {
    fn update(&mut self, node: Node<'_, '_>) {
        if let Some(format) = child(node, "numFmt")
            .and_then(|n| attr(n, "val"))
            .and_then(number_format)
        {
            self.format = format;
        }
        if let Some(start) = child(node, "numStart")
            .and_then(|n| attr(n, "val"))
            .and_then(|v| v.parse().ok())
        {
            self.start = start;
        }
    }

    /// `¹` for a plain number, otherwise the number in brackets.
    fn label(self, index: usize) -> String {
        let number = u32::try_from(index)
            .unwrap_or(u32::MAX)
            .saturating_add(self.start);
        let text = format_number(number, self.format);
        match self.format {
            NumberFormat::Decimal => superscript(&text).unwrap_or(text),
            _ => format!("[{text}]"),
        }
    }
}

fn has_visible_content(block: &Block) -> bool {
    match block {
        Block::Paragraph(p) => {
            !p.plain_text().trim().is_empty()
                || p.inlines
                    .iter()
                    .any(|i| matches!(i, Inline::Image(_) | Inline::Unsupported(_)))
        }
        Block::Table(_) | Block::Unsupported(_) => true,
        Block::PageBreak | Block::SectionBreak(_) => false,
    }
}

fn same_layout(a: &PageLayout, b: &PageLayout) -> bool {
    let near = |x: f64, y: f64| (x - y).abs() <= 1.0;
    near(a.width_pt, b.width_pt)
        && near(a.height_pt, b.height_pt)
        && near(a.margins.top_pt, b.margins.top_pt)
        && near(a.margins.right_pt, b.margins.right_pt)
        && near(a.margins.bottom_pt, b.margins.bottom_pt)
        && near(a.margins.left_pt, b.margins.left_pt)
}

impl Parser<'_> {
    fn parse_blocks(
        &mut self,
        container: Node<'_, '_>,
        place: &str,
        scope: Scope<'_>,
    ) -> Result<Vec<Block>> {
        let mut sink = BlockSink::default();
        self.parse_blocks_into(container, place, scope, &mut sink)?;
        Ok(sink.blocks)
    }

    fn parse_blocks_into(
        &mut self,
        container: Node<'_, '_>,
        place: &str,
        scope: Scope<'_>,
        sink: &mut BlockSink,
    ) -> Result<()> {
        let scope = scope.deeper()?;
        for (index, node) in elements(container).enumerate() {
            let here = format!("{place}[{index}]");
            match local(node) {
                "p" => self.parse_paragraph(node, &here, scope, sink)?,
                "tbl" => {
                    if let Some(table) = self.parse_table(node, &here, scope)? {
                        sink.blocks.push(Block::Table(table));
                    }
                }
                "sdt" => {
                    if let Some(content) = child(node, "sdtContent") {
                        self.parse_blocks_into(content, &here, scope, sink)?;
                    }
                }
                "customXml" | "smartTag" => self.parse_blocks_into(node, &here, scope, sink)?,
                "AlternateContent" => {
                    if let Some(branch) = select_branch(node) {
                        self.parse_blocks_into(branch, &here, scope, sink)?;
                    }
                }
                "ins" | "moveTo" => {
                    self.report(&INSERTED, &here);
                    self.parse_blocks_into(node, &here, scope, sink)?;
                }
                "del" | "moveFrom" => self.report(&DELETED, &here),
                "oMath" | "oMathPara" => {
                    let text = self.equation(node, &here);
                    sink.blocks.push(Block::Unsupported(UnsupportedElement {
                        source_tag: local(node).to_string(),
                        reason: "equation".to_string(),
                        fallback_text: Some(text),
                    }));
                }
                "altChunk" | "subDoc" => {
                    self.report(&EMBEDDED_DOCUMENT, &here);
                    sink.blocks.push(Block::Unsupported(UnsupportedElement {
                        source_tag: local(node).to_string(),
                        reason: "embedded document".to_string(),
                        fallback_text: None,
                    }));
                }
                name if is_silent(name) => {}
                name => {
                    let text = self.take_text(node);
                    self.report(
                        if text.is_empty() {
                            &UNKNOWN_EMPTY
                        } else {
                            &UNKNOWN_BLOCK
                        },
                        &here,
                    );
                    sink.blocks.push(Block::Unsupported(UnsupportedElement {
                        source_tag: name.to_string(),
                        reason: "unknown block element".to_string(),
                        fallback_text: (!text.is_empty()).then_some(text),
                    }));
                }
            }
        }
        Ok(())
    }

    fn parse_paragraph(
        &mut self,
        node: Node<'_, '_>,
        place: &str,
        scope: Scope<'_>,
        sink: &mut BlockSink,
    ) -> Result<()> {
        let props = child(node, "pPr");
        let direct = props.map(para_props).unwrap_or_default();
        let mark = props.and_then(|p| child(p, "rPr"));
        let style_id = props
            .and_then(|p| child(p, "pStyle"))
            .and_then(|n| attr(n, "val"))
            .filter(|id| self.styles.entries.contains_key(*id))
            .map(ToString::to_string)
            .or_else(|| self.styles.default_paragraph.clone())
            .unwrap_or_default();

        let (run, inherited) = self.style_props(&style_id, scope.cell);
        let mut para = inherited.merge_over(&direct);
        if direct.list_id.is_some() {
            if direct.level.is_none() {
                para.level = self.linked_level(&para, &style_id);
            }
            if let Some(level) = self.list_level(&para) {
                // Direct numbering beats the indents of the style, direct indents beat both.
                para = inherited.merge_over(&level.para).merge_over(&ParaProps {
                    level: para.level,
                    ..direct
                });
            }
        }

        let mut style = para.paragraph_style();
        let to_the_left = !matches!(
            style.alignment,
            Some(TextAlignment::Center | TextAlignment::Right)
        );
        let has_room = style.hanging_indent_pt.unwrap_or(0.0) > 0.0
            || style.left_indent_pt.unwrap_or(0.0) >= 18.0;
        let label = para.list_id.as_deref().and_then(|list_id| {
            self.next_label(
                list_id,
                para.level.unwrap_or(0).min(8),
                to_the_left && has_room,
            )
        });
        let mut open = OpenParagraph {
            run,
            place: place.to_string(),
            ..OpenParagraph::default()
        };
        if let Some(shade) = para.shading.flatten() {
            self.report(&PARAGRAPH_SHADING, place);
            open.run.shading = open.run.shading.or(Some(Some(shade)));
        }
        if para.bordered == Some(true) {
            self.report(&PARAGRAPH_BORDER, place);
        }
        let mark_run = mark.map(|m| self.run_props(m, &open.run));
        open.empty_line = mark_run.as_ref().unwrap_or(&open.run).text_style();

        if let Some(mut label) = label {
            if label.approximated {
                self.report(&LIST_NUMBERS, place);
            }
            if !to_the_left && label.end == LabelEnd::Tab {
                label.end = LabelEnd::Space;
            }
            match label.native.take() {
                Some(item) => style.list = Some(item),
                None => {
                    let run = mark_run
                        .as_ref()
                        .unwrap_or(&open.run)
                        .merge_over(&label.run);
                    self.write_label(&label, &run, &mut open);
                }
            }
        }
        open.style = style;
        let label_only = open.inlines.len();

        self.parse_inlines(node, &mut open, scope)?;
        self.close_fields(&mut open, 0, scope);

        let mark_deleted = mark.is_some_and(|m| child(m, "del").or(child(m, "moveFrom")).is_some());
        let only_anchor = !open.boxes.is_empty() && open.inlines.len() == label_only;
        let is_empty = open.inlines.is_empty();
        if is_empty && open.blocks.is_empty() && !mark_deleted && !only_anchor {
            open.blocks.push(Block::Paragraph(Paragraph {
                style_name: Some("hvl-default".to_string()),
                style: open.style.clone(),
                default_text_style: open.empty_line.clone(),
                inlines: Vec::new(),
            }));
        }
        open.finish_part();

        self.add_paragraph(
            open.blocks,
            style_id,
            para.contextual_spacing == Some(true),
            sink,
        );
        if let Some(end) = props.and_then(|p| child(p, "sectPr"))
            && let Some(index) = self.section_at.get(&end.id()).copied()
        {
            sink.blocks.extend(self.section_break(index));
            sink.previous = None;
        }
        Ok(())
    }

    /// Adds the blocks of one paragraph and drops the space between neighbours of one style.
    fn add_paragraph(
        &mut self,
        mut blocks: Vec<Block>,
        style_id: String,
        contextual: bool,
        sink: &mut BlockSink,
    ) {
        let last = sink.blocks.len().checked_sub(1);
        if let Some((index, previous_style, previous_contextual)) = &sink.previous
            && Some(*index) == last
            && *previous_style == style_id
        {
            if *previous_contextual && let Some(Block::Paragraph(p)) = sink.blocks.get_mut(*index) {
                p.style.space_after_pt = Some(0.0);
            }
            if contextual && let Some(Block::Paragraph(p)) = blocks.first_mut() {
                p.style.space_before_pt = Some(0.0);
            }
        }
        sink.blocks.append(&mut blocks);
        sink.previous = match sink.blocks.last() {
            Some(Block::Paragraph(_)) => Some((sink.blocks.len() - 1, style_id, contextual)),
            _ => None,
        };
    }

    /// The break after section `index`. How the next section starts decides about a new page.
    fn section_break(&self, index: usize) -> Option<Block> {
        let ended = self.sections.get(index)?;
        let next = self.sections.get(index + 1)?;
        let same_page = (ended.layout.width_pt - next.layout.width_pt).abs() <= 1.0
            && (ended.layout.height_pt - next.layout.height_pt).abs() <= 1.0;
        if next.continuous && same_page {
            return None;
        }
        Some(Block::SectionBreak(next.layout.clone()))
    }

    /// Text and paragraph formatting of a style, on top of the document defaults and the format of
    /// the table cell around it.
    fn style_props(&self, style_id: &str, cell: Option<&CellText>) -> (RunProps, ParaProps) {
        let mut run = self.styles.run.clone();
        let mut para = self.styles.para.clone();
        if let Some(cell) = cell {
            run = run.merge_over(&cell.run);
            para = para.merge_over(&cell.para);
        }
        for (id, entry) in self.styles.chain(style_id) {
            run = run.merge_over(&entry.run);
            if entry.para.list_id.is_some() {
                // The indents of the list apply before those of the style that uses it.
                let mut listed = entry.para.clone();
                listed.level = listed.level.or_else(|| self.linked_level(&listed, id));
                if let Some(level) = self.list_level(&listed) {
                    para = para.merge_over(&level.para.unnumbered());
                }
                para = para.merge_over(&listed);
            } else {
                para = para.merge_over(&entry.para);
            }
        }
        (run, para)
    }

    fn definition(&self, list_id: &str) -> Option<(&str, &AbstractList, &ListInstance)> {
        let instance = self.numbering.instances.get(list_id)?;
        let (id, definition) = self
            .numbering
            .definitions
            .get_key_value(&instance.abstract_id)?;
        // "numStyleLink" says: use the list of that style.
        if definition.levels.is_empty()
            && let Some(style) = &definition.style_link
            && let Some(linked) = self
                .styles
                .entries
                .get(style)
                .and_then(|s| s.para.list_id.as_deref())
                .and_then(|id| self.numbering.instances.get(id))
        {
            let (id, definition) = self
                .numbering
                .definitions
                .get_key_value(&linked.abstract_id)?;
            return Some((id, definition, linked));
        }
        Some((id, definition, instance))
    }

    fn list_level(&self, para: &ParaProps) -> Option<&Level> {
        let (_, definition, instance) = self.definition(para.list_id.as_deref()?)?;
        let index = para.level.unwrap_or(0);
        instance
            .levels
            .get(&index)
            .or_else(|| definition.levels.get(&index))
    }

    /// The level that is reserved for paragraphs of this style.
    fn linked_level(&self, para: &ParaProps, style_id: &str) -> Option<usize> {
        let (_, definition, _) = self.definition(para.list_id.as_deref()?)?;
        definition
            .levels
            .iter()
            .find(|(_, level)| level.style.as_deref() == Some(style_id))
            .map(|(index, _)| *index)
    }

    /// Counts the paragraph as a list item and returns what stands in front of it. `native` says
    /// whether the editor could draw its own number there.
    fn next_label(&mut self, list_id: &str, index: usize, native: bool) -> Option<Label> {
        let (definition_id, definition, instance) = self.definition(list_id)?;
        let definition_id = definition_id.to_string();
        let level_at = |i: usize| {
            instance
                .levels
                .get(&i)
                .or_else(|| definition.levels.get(&i))
        };
        let level = level_at(index)?.clone();
        let restart_to = instance.starts.get(&index).copied();
        let starts: Vec<u32> = (0..9)
            .map(|i| {
                instance
                    .starts
                    .get(&i)
                    .copied()
                    .or_else(|| level_at(i).map(|l| l.start))
                    .unwrap_or(1)
            })
            .collect();
        let restarts: Vec<Option<usize>> = (0..9)
            .map(|i| level_at(i).and_then(|l| l.restart))
            .collect();
        let formats: Vec<LevelFormat> = (0..9)
            .map(|i| level_at(i).map_or(LevelFormat::NoLabel, |l| l.format))
            .collect();

        let counters = self
            .numbering
            .counters
            .entry(definition_id.clone())
            .or_default();
        let first_use = self.numbering.started.insert((list_id.to_string(), index));
        if first_use && restart_to.is_some() {
            counters[index] = None;
        }
        let value = counters[index].map_or(starts[index], |last| last.saturating_add(1));
        counters[index] = Some(value);
        for upper in 0..index {
            counters[upper].get_or_insert(starts[upper]);
        }
        for lower in index + 1..9 {
            // By default every higher level restarts it; otherwise only the levels up to `r`.
            if restarts[lower].is_none_or(|r| index < r) {
                counters[lower] = None;
            }
        }
        let numbers = *counters;

        let (text, native_style) = match level.format {
            LevelFormat::NoLabel => return None,
            LevelFormat::Bullet => {
                let (text, native) = bullet_label(&level);
                (text, native)
            }
            LevelFormat::Number(_) => {
                let text = label_text(&level, &numbers, &formats);
                (text, native_number_style(&level, index))
            }
        };
        if text.is_empty() {
            return None;
        }
        let kind = match level.format {
            LevelFormat::Bullet => ListKind::Bulleted,
            _ => ListKind::Numbered,
        };
        let native = native_style
            .filter(|_| native && level.end == LabelEnd::Tab)
            .and_then(|marker| {
                let id = if kind == ListKind::Bulleted {
                    format!("{list_id}-{index}")
                } else {
                    self.numbering
                        .native_run(&definition_id, list_id, index, value)?
                };
                Some(ListItem {
                    kind,
                    level: u8::try_from(index).unwrap_or(8),
                    list_id: id,
                    marker_style: Some(marker.to_string()),
                })
            });
        Some(Label {
            text,
            end: level.end,
            run: level.run,
            native,
            approximated: level.approximated,
        })
    }

    fn write_label(&mut self, label: &Label, run: &RunProps, open: &mut OpenParagraph) {
        let mut run = run.clone();
        let text = self.symbols(&label.text, &mut run, &open.place.clone());
        let style = run.text_style();
        match label.end {
            LabelEnd::Tab => {
                open.text(text, &style);
                open.push(Inline::Tab);
            }
            LabelEnd::Space => open.text(format!("{text} "), &style),
            LabelEnd::Nothing => open.text(text, &style),
        }
    }

    fn run_props(&self, props: Node<'_, '_>, inherited: &RunProps) -> RunProps {
        let mut run = inherited.clone();
        if let Some(id) = child(props, "rStyle").and_then(|n| attr(n, "val")) {
            run = run.merge_over(&self.styles.run_props(id));
        }
        run.merge_over(&run_props(props, &self.theme))
    }

    /// Reads what stands inside a paragraph, or inside an element that groups part of one.
    fn parse_inlines(
        &mut self,
        parent: Node<'_, '_>,
        open: &mut OpenParagraph,
        scope: Scope<'_>,
    ) -> Result<()> {
        let scope = scope.deeper()?;
        for node in elements(parent) {
            match local(node) {
                "r" => self.parse_run(node, open, scope)?,
                "hyperlink" => {
                    let target = self.link_target(node, open, scope);
                    self.parse_field_element(node, open, scope, |field| {
                        field.link = Some(target);
                    })?;
                }
                "fldSimple" => {
                    let instruction = attr(node, "instr").unwrap_or_default().to_string();
                    self.parse_field_element(node, open, scope, |field| {
                        field.instruction = instruction;
                    })?;
                }
                "ins" | "moveTo" => {
                    self.report(&INSERTED, &open.place);
                    self.parse_inlines(node, open, scope)?;
                }
                "del" | "moveFrom" => self.report(&DELETED, &open.place),
                "sdt" => {
                    if let Some(content) = child(node, "sdtContent") {
                        self.parse_inlines(content, open, scope)?;
                    }
                }
                "smartTag" | "customXml" | "dir" | "bdo" => {
                    self.parse_inlines(node, open, scope)?;
                }
                "AlternateContent" => {
                    if let Some(branch) = select_branch(node) {
                        self.parse_inlines(branch, open, scope)?;
                    }
                }
                "oMath" | "oMathPara" => {
                    let text = self.equation(node, &open.place);
                    open.push(Inline::Unsupported(UnsupportedElement {
                        source_tag: local(node).to_string(),
                        reason: "equation".to_string(),
                        fallback_text: Some(text),
                    }));
                }
                "drawing" | "pict" | "object" => {
                    let run = open.run.clone();
                    self.parse_run_item(node, &run, open, scope)?;
                }
                "subDoc" => {
                    self.report(&EMBEDDED_DOCUMENT, &open.place);
                    open.push(unsupported(node, "embedded document"));
                }
                name if is_silent(name) => {}
                _ => self.unknown_inline(node, open),
            }
        }
        Ok(())
    }

    fn unknown_inline(&mut self, node: Node<'_, '_>, open: &mut OpenParagraph) {
        let text = self.take_text(node);
        self.report(
            if text.is_empty() {
                &UNKNOWN_EMPTY
            } else {
                &UNKNOWN_INLINE
            },
            &open.place,
        );
        open.push(Inline::Unsupported(UnsupportedElement {
            source_tag: local(node).to_string(),
            reason: "unknown inline element".to_string(),
            fallback_text: (!text.is_empty()).then_some(text),
        }));
    }

    fn parse_run(
        &mut self,
        node: Node<'_, '_>,
        open: &mut OpenParagraph,
        scope: Scope<'_>,
    ) -> Result<()> {
        let run = match child(node, "rPr") {
            Some(props) => self.run_props(props, &open.run),
            None => open.run.clone(),
        };
        if run.small_caps == Some(true) && run.hidden != Some(true) {
            self.report(&SMALL_CAPS, &open.place);
        }
        if run.hidden == Some(true) {
            // Index entries are hidden fields; their boundaries still count.
            for item in elements(node) {
                if matches!(local(item), "fldChar" | "instrText") {
                    self.parse_run_item(item, &run, open, scope)?;
                }
            }
            if self.skip_text(node) {
                self.report(&HIDDEN, &open.place);
            }
            return Ok(());
        }
        for item in elements(node) {
            self.parse_run_item(item, &run, open, scope)?;
        }
        Ok(())
    }

    fn parse_run_item(
        &mut self,
        item: Node<'_, '_>,
        run: &RunProps,
        open: &mut OpenParagraph,
        scope: Scope<'_>,
    ) -> Result<()> {
        match local(item) {
            "t" => {
                self.seen_text.insert(item.id());
                self.write_text(&own_text(item), run, open);
            }
            "tab" | "ptab" => open.push(Inline::Tab),
            "br" => match attr(item, "type") {
                Some("page") => {
                    open.finish_part();
                    open.blocks.push(Block::PageBreak);
                }
                _ => open.push(Inline::LineBreak),
            },
            "cr" => open.push(Inline::LineBreak),
            "noBreakHyphen" => open.text("\u{2011}", &run.text_style()),
            // Only visible where a word is divided at the end of a line.
            "softHyphen" => {}
            "sym" => {
                let code = attr(item, "char").and_then(|v| u32::from_str_radix(v, 16).ok());
                let mut run = run.clone();
                run.base.font_family = attr(item, "font").map(ToString::to_string);
                match code.and_then(char::from_u32) {
                    Some(c) => {
                        let place = open.place.clone();
                        let text = self.symbols(&c.to_string(), &mut run, &place);
                        open.text(text, &run.text_style());
                    }
                    None => {
                        self.report(&SYMBOL, &open.place);
                        open.push(unsupported(item, "symbol without a character code"));
                    }
                }
            }
            "fldChar" => match attr(item, "fldCharType") {
                Some("begin") => open.fields.push(OpenField {
                    start: open.inlines.len(),
                    form_value: child(item, "ffData").and_then(form_value),
                    style: run.text_style(),
                    ..OpenField::default()
                }),
                Some("separate") => {
                    let start = open.inlines.len();
                    if let Some(field) = open.fields.last_mut().filter(|f| !f.from_element) {
                        field.in_result = true;
                        field.start = start;
                    }
                }
                Some("end") => {
                    if open.fields.last().is_some_and(|f| !f.from_element)
                        && let Some(field) = open.fields.pop()
                    {
                        self.finish_field(field, true, open, scope);
                    }
                }
                _ => {}
            },
            "instrText" => {
                if let Some(field) = open.fields.last_mut().filter(|f| !f.in_result) {
                    field.instruction.push_str(&own_text(item));
                }
            }
            "footnoteReference" => self.note_reference(NoteKind::Footnote, item, run, open),
            "endnoteReference" => self.note_reference(NoteKind::Endnote, item, run, open),
            "footnoteRef" | "endnoteRef" => {
                if let Some(label) = self.note_label.take() {
                    open.text(label, &run.text_style());
                }
            }
            "commentReference" => self.report(&COMMENTS, &open.place),
            "AlternateContent" => {
                if let Some(branch) = select_branch(item) {
                    let scope = scope.deeper()?;
                    for item in elements(branch) {
                        self.parse_run_item(item, run, open, scope)?;
                    }
                }
            }
            "ruby" => {
                self.report(&RUBY, &open.place);
                let base = child(item, "rubyBase");
                let above = child(item, "rt");
                if let Some(base) = base {
                    self.parse_inlines(base, open, scope)?;
                }
                if let Some(above) = above {
                    let text = self.take_text(above);
                    if !text.is_empty() {
                        open.text(format!(" ({text})"), &run.text_style());
                    }
                }
            }
            "pgNum" => {
                let field = OpenField {
                    instruction: "PAGE".to_string(),
                    in_result: true,
                    start: open.inlines.len(),
                    style: run.text_style(),
                    ..OpenField::default()
                };
                self.finish_field(field, true, open, scope);
            }
            "drawing" => self.parse_drawing(item, open, scope)?,
            "pict" | "object" => self.parse_vml(item, run, open, scope)?,
            "contentPart" | "control" => {
                self.report(&OBJECT, &open.place);
                open.push(unsupported(item, "embedded content"));
            }
            "del" | "delText" | "delInstrText" => {}
            name if is_silent(name) => {}
            _ => self.unknown_inline(item, open),
        }
        Ok(())
    }

    fn write_text(&mut self, text: &str, run: &RunProps, open: &mut OpenParagraph) {
        if text.is_empty() {
            return;
        }
        let mut run = run.clone();
        let place = open.place.clone();
        let mut text = self.symbols(text, &mut run, &place);
        if run.caps == Some(true) {
            text = uppercase(&text, run.turkish.unwrap_or(self.settings.turkish));
        }
        let shifted = match run.raised {
            Some(Raised::Super) => Some((superscript(&text), '^')),
            Some(Raised::Sub) => Some((subscript(&text), '_')),
            _ => None,
        };
        if let Some((shifted, sign)) = shifted
            && !text.trim().is_empty()
        {
            text = shifted.unwrap_or_else(|| {
                if text.chars().all(|c| c.is_alphabetic() || c.is_whitespace()) {
                    self.report(&RAISED, &place);
                    text
                } else {
                    // `10` raised by `a+1` must not read as `10a+1`.
                    format!("{sign}({text})")
                }
            });
        }
        let style = run.text_style();
        // Line ends inside <w:t> are formatting of the file, not of the text.
        for (index, part) in text.replace(['\r', '\n'], " ").split('\t').enumerate() {
            if index > 0 {
                open.push(Inline::Tab);
            }
            open.text(part, &style);
        }
    }

    /// Replaces the characters of symbol fonts by the ones they look like.
    fn symbols(&mut self, text: &str, run: &mut RunProps, place: &str) -> String {
        let font = run.base.font_family.clone().unwrap_or_default();
        let symbolic = is_symbol_font(&font);
        let is_private = |c: char| ('\u{E000}'..='\u{F8FF}').contains(&c);
        if !symbolic && !text.contains(is_private) {
            return text.to_string();
        }
        let mut out = String::with_capacity(text.len());
        for c in text.chars() {
            let code = c as u32;
            if !is_private(c) && (!symbolic || c.is_whitespace() || code > 0xFF) {
                out.push(c);
                continue;
            }
            let table = if symbolic { font.as_str() } else { "Symbol" };
            match symbol_font_char(table, code) {
                Some(known) => out.push(known),
                None => {
                    self.report(&SYMBOL, place);
                    out.push_str(&format!("[U+{code:04X}]"));
                }
            }
        }
        if symbolic {
            run.base.font_family = self
                .styles
                .run
                .base
                .font_family
                .clone()
                .or_else(|| Some(FALLBACK_FONT.to_string()));
        }
        out
    }

    fn note_reference(
        &mut self,
        kind: NoteKind,
        node: Node<'_, '_>,
        run: &RunProps,
        open: &mut OpenParagraph,
    ) {
        let Some(id) = attr(node, "id") else {
            self.report(&NOTE_MISSING, &open.place);
            return;
        };
        let (order, format) = match kind {
            NoteKind::Footnote => (&mut self.footnotes, self.settings.footnotes),
            NoteKind::Endnote => (&mut self.endnotes, self.settings.endnotes),
        };
        let index = match order.iter().position(|known| known == id) {
            Some(index) => index,
            None => {
                order.push(id.to_string());
                order.len() - 1
            }
        };
        // With a mark of its own, the mark follows as normal text.
        if !attr(node, "customMarkFollows").is_some_and(is_true) {
            open.text(format.label(index), &run.text_style());
        }
    }

    fn equation(&mut self, node: Node<'_, '_>, place: &str) -> String {
        self.report(&MATH, place);
        self.skip_text(node);
        equation_text(node).trim().to_string()
    }

    fn link_target(
        &mut self,
        node: Node<'_, '_>,
        open: &OpenParagraph,
        scope: Scope<'_>,
    ) -> String {
        let anchor = attr(node, "anchor").filter(|a| !a.is_empty());
        let address = match attr_r(node, "id").filter(|id| !id.is_empty()) {
            Some(id) => match scope.rels.get(id) {
                Some(rel) => Some(rel.target.clone()),
                None => {
                    self.report(&LINK_TARGET, &open.place);
                    None
                }
            },
            None => None,
        };
        match (address, anchor) {
            (Some(address), Some(anchor)) if !address.contains('#') => {
                format!("{address}#{anchor}")
            }
            (Some(address), _) => address,
            (None, Some(anchor)) => format!("#{anchor}"),
            (None, None) => String::new(),
        }
    }

    /// Reads an element whose whole content is the result of a field or the text of a link.
    fn parse_field_element(
        &mut self,
        node: Node<'_, '_>,
        open: &mut OpenParagraph,
        scope: Scope<'_>,
        setup: impl FnOnce(&mut OpenField),
    ) -> Result<()> {
        let level = open.fields.len();
        let mut field = OpenField {
            in_result: true,
            from_element: true,
            start: open.inlines.len(),
            style: open.run.text_style(),
            ..OpenField::default()
        };
        setup(&mut field);
        open.fields.push(field);
        self.parse_inlines(node, open, scope)?;
        self.close_fields(open, level + 1, scope);
        if let Some(field) = open.fields.pop() {
            self.finish_field(field, true, open, scope);
        }
        Ok(())
    }

    /// Ends every field above `level`. A field never reaches past the paragraph it is read in, so
    /// a missing end cannot swallow the text that follows.
    fn close_fields(&mut self, open: &mut OpenParagraph, level: usize, scope: Scope<'_>) {
        while open.fields.len() > level {
            if let Some(field) = open.fields.pop() {
                self.finish_field(field, false, open, scope);
            }
        }
    }

    fn finish_field(
        &mut self,
        field: OpenField,
        ended: bool,
        open: &mut OpenParagraph,
        scope: Scope<'_>,
    ) {
        let start = field.start.min(open.inlines.len());
        if !field.in_result && !ended {
            self.report(&FIELD_OPEN, &open.place);
            for inline in field.withheld {
                open.push(inline);
            }
            return;
        }
        if let Some(target) = field.link {
            let result = open.inlines.split_off(start);
            open.inlines.extend(link_inlines(result, &target));
            return;
        }

        let words = field_words(&field.instruction);
        let name = words
            .first()
            .map(|w| w.to_ascii_uppercase())
            .unwrap_or_default();
        let result = if field.in_result {
            &open.inlines[start..]
        } else {
            &[]
        };
        let has_result = result.iter().any(|inline| match inline {
            Inline::TextRun(run) => !run.text.is_empty(),
            _ => true,
        });
        let number_field = |name: &str, shown: String| {
            Inline::Field(FieldElement {
                name: name.to_string(),
                field_type: Some("page_number".to_string()),
                group_name: None,
                display_text: shown,
                style: field.style.clone(),
            })
        };
        match name.as_str() {
            "PAGE" if scope.band => {
                open.inlines.truncate(start);
                open.push(number_field("PAGE", String::new()));
            }
            "NUMPAGES" | "SECTIONPAGES" if scope.band => {
                let shown = plain_text(result);
                open.inlines.truncate(start);
                open.push(number_field("NUMPAGES", shown));
            }
            "HYPERLINK" => {
                let target = hyperlink_target(&words);
                let result = open.inlines.split_off(start);
                open.inlines.extend(link_inlines(result, &target));
            }
            "FORMCHECKBOX" | "FORMDROPDOWN" => {
                if let Some(value) = field.form_value.filter(|_| !has_result) {
                    open.text(value, &field.style);
                }
            }
            _ if has_result => {
                if ended
                    && !matches!(
                        name.as_str(),
                        "FORMTEXT" | "MACROBUTTON" | "QUOTE" | "SYMBOL"
                    )
                {
                    self.report(&FIELD_KEPT, &open.place);
                }
            }
            "SYMBOL" => self.symbol_field(&words, &field.style, open),
            "MACROBUTTON" | "GOTOBUTTON" => {
                open.text(words.get(2..).unwrap_or_default().join(" "), &field.style);
            }
            "EQ" => {
                self.report(&FIELD_EMPTY, &open.place);
                open.push(Inline::Unsupported(UnsupportedElement {
                    source_tag: "field".to_string(),
                    reason: "equation field".to_string(),
                    fallback_text: Some(words.get(1..).unwrap_or_default().join(" ")),
                }));
            }
            // Entries for an index or a table of contents show nothing where they stand.
            "" | "XE" | "TC" | "TA" | "RD" | "SET" | "ASK" | "PRIVATE" | "ADVANCE" | "NEXT"
            | "NEXTIF" | "SKIPIF" | "FORMTEXT" => {}
            _ if !field.in_result => {
                self.report(&FIELD_EMPTY, &open.place);
                open.push(Inline::Unsupported(UnsupportedElement {
                    source_tag: "field".to_string(),
                    reason: format!("{name} field without a stored result"),
                    fallback_text: None,
                }));
            }
            _ => {}
        }
    }

    /// `SYMBOL 254 \f Wingdings` has no stored result; the instruction says what to draw.
    fn symbol_field(&mut self, words: &[String], style: &TextStyle, open: &mut OpenParagraph) {
        let code = words.get(1).and_then(|w| {
            match w.strip_prefix("0x").or_else(|| w.strip_prefix("0X")) {
                Some(hex) => u32::from_str_radix(hex, 16).ok(),
                None => w.parse().ok(),
            }
        });
        let font = words
            .iter()
            .position(|w| w.eq_ignore_ascii_case("\\f"))
            .and_then(|at| words.get(at + 1));
        let mut run = RunProps {
            base: style.clone(),
            ..RunProps::default()
        };
        if let Some(font) = font {
            run.base.font_family = Some(font.clone());
        }
        let place = open.place.clone();
        match code.and_then(char::from_u32) {
            Some(c) => {
                let text = self.symbols(&c.to_string(), &mut run, &place);
                open.text(text, &run.base);
            }
            None => self.report(&FIELD_EMPTY, &place),
        }
    }
}

impl Numbering {
    /// The editor list that continues with `value`, or `None` if the editor would count wrongly.
    fn native_run(
        &mut self,
        definition: &str,
        list_id: &str,
        level: usize,
        value: u32,
    ) -> Option<String> {
        let key = (definition.to_string(), level);
        if value != 1 {
            let (id, last) = self.running.get_mut(&key)?;
            if *last + 1 != value {
                return None;
            }
            *last = value;
            return Some(id.clone());
        }
        let mut id = list_id.to_string();
        let mut copy = 1;
        while !self.native_ids.insert(id.clone()) {
            copy += 1;
            id = format!("{list_id}-{copy}");
        }
        self.running.insert(key, (id.clone(), value));
        Some(id)
    }
}

fn unsupported(node: Node<'_, '_>, reason: &str) -> Inline {
    Inline::Unsupported(UnsupportedElement {
        source_tag: local(node).to_string(),
        reason: reason.to_string(),
        fallback_text: None,
    })
}

fn plain_text(inlines: &[Inline]) -> String {
    inlines
        .iter()
        .filter_map(|inline| match inline {
            Inline::TextRun(run) => Some(run.text.as_str()),
            _ => None,
        })
        .collect()
}

/// Puts a link on the text and leaves everything else where it is.
fn link_inlines(inlines: Vec<Inline>, target: &str) -> Vec<Inline> {
    if target.is_empty() {
        return inlines;
    }
    let mut out = Vec::with_capacity(inlines.len());
    let mut runs: Vec<TextRun> = Vec::new();
    let flush = |runs: &mut Vec<TextRun>, out: &mut Vec<Inline>| {
        if !runs.is_empty() {
            out.push(Inline::Hyperlink(Hyperlink {
                target: target.to_string(),
                runs: std::mem::take(runs),
            }));
        }
    };
    for inline in inlines {
        match inline {
            Inline::TextRun(run) => runs.push(run),
            other => {
                flush(&mut runs, &mut out);
                out.push(other);
            }
        }
    }
    flush(&mut runs, &mut out);
    out
}

/// Splits a field instruction into words. Quotation marks group words, `\\` is one backslash.
fn field_words(instruction: &str) -> Vec<String> {
    let mut words = Vec::new();
    let mut word = String::new();
    let mut quoted = false;
    let mut started = false;
    let mut chars = instruction.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '"' | '\u{201C}' | '\u{201D}' => {
                quoted = !quoted;
                started = true;
            }
            '\\' if chars.peek() == Some(&'\\') => {
                chars.next();
                word.push('\\');
            }
            '\\' if quoted && chars.peek() == Some(&'"') => {
                chars.next();
                word.push('"');
            }
            c if c.is_whitespace() && !quoted => {
                if started || !word.is_empty() {
                    words.push(std::mem::take(&mut word));
                }
                started = false;
            }
            c => word.push(c),
        }
    }
    if started || !word.is_empty() {
        words.push(word);
    }
    words
}

/// Address of a `HYPERLINK "https://…" \l "place"` field.
fn hyperlink_target(words: &[String]) -> String {
    let mut address = "";
    let mut anchor = "";
    let mut rest = words.iter().skip(1);
    while let Some(word) = rest.next() {
        match word.as_str() {
            "\\l" => anchor = rest.next().map_or("", String::as_str),
            "\\o" | "\\t" => {
                rest.next();
            }
            switch if switch.starts_with('\\') && switch.len() == 2 => {}
            other if address.is_empty() => address = other,
            _ => {}
        }
    }
    if anchor.is_empty() {
        address.to_string()
    } else {
        format!("{address}#{anchor}")
    }
}

/// What a form field shows: a ticked or empty box, or the chosen entry of a list.
fn form_value(data: Node<'_, '_>) -> Option<String> {
    if let Some(tick) = child(data, "checkBox") {
        let on = child(tick, "checked")
            .or_else(|| child(tick, "default"))
            .is_some_and(is_on);
        return Some(if on { "☒" } else { "☐" }.to_string());
    }
    let list = child(data, "ddList")?;
    let chosen = child(list, "result")
        .or_else(|| child(list, "default"))
        .and_then(|n| attr(n, "val"))
        .and_then(|v| v.parse::<usize>().ok())
        .unwrap_or(0);
    elements(list)
        .filter(|n| local(*n) == "listEntry")
        .nth(chosen)
        .and_then(|n| attr(n, "val"))
        .map(ToString::to_string)
}

fn label_text(level: &Level, numbers: &[Option<u32>; 9], formats: &[LevelFormat]) -> String {
    let mut out = String::new();
    let mut chars = level.text.chars().peekable();
    while let Some(c) = chars.next() {
        let place = (c == '%')
            .then(|| chars.peek().and_then(|d| d.to_digit(10)))
            .flatten()
            .filter(|d| (1..=9).contains(d));
        let Some(place) = place else {
            out.push(c);
            continue;
        };
        chars.next();
        let index = place as usize - 1;
        let format = match formats[index] {
            LevelFormat::Number(format) if !level.legal => format,
            LevelFormat::Number(_) => NumberFormat::Decimal,
            _ => continue,
        };
        out.push_str(&format_number(numbers[index].unwrap_or(1), format));
    }
    out
}

/// The editor's own style for `1.`, `1)`, `(1)`, `I.` and `i.`. Letters are left out on purpose:
/// the editor uses the Turkish alphabet, so its third item would be `c.` but the fourth `ç.`.
fn native_number_style(level: &Level, index: usize) -> Option<&'static str> {
    let LevelFormat::Number(format) = level.format else {
        return None;
    };
    if level.approximated {
        return None;
    }
    let number = format!("%{}", index + 1);
    let shape = level.text.replace(&number, "#");
    match (format, shape.as_str()) {
        (NumberFormat::Decimal, "#.") => Some("NUMBER_TYPE_NUMBER_DOT"),
        (NumberFormat::Decimal, "#)") => Some("NUMBER_TYPE_NUMBER_PARANTHESE"),
        (NumberFormat::Decimal, "(#)") => Some("NUMBER_TYPE_NUMBER_D_PARANTHESE"),
        (NumberFormat::UpperRoman, "#.") => Some("NUMBER_TYPE_ROMAN_BIG_DOT"),
        (NumberFormat::LowerRoman, "#.") => Some("NUMBER_TYPE_ROMAN_SMALL_DOT"),
        _ => None,
    }
}

/// The bullet as text, and the editor's own bullet if it has one like it.
fn bullet_label(level: &Level) -> (String, Option<&'static str>) {
    let font = level.run.base.font_family.as_deref().unwrap_or_default();
    let symbolic = is_symbol_font(font);
    let text: String = level
        .text
        .chars()
        .map(|c| match c {
            '\u{E000}'..='\u{F8FF}' => {
                let table = if symbolic { font } else { "Symbol" };
                // Any bullet is better than none: its shape carries no meaning.
                symbol_font_char(table, c as u32).unwrap_or('•')
            }
            _ if symbolic => symbol_font_char(font, c as u32).unwrap_or(c),
            _ => c,
        })
        .collect();
    let native = match text.as_str() {
        "•" | "●" | "·" => Some("BULLET_TYPE_ELLIPSE"),
        "■" | "▪" | "◼" => Some("BULLET_TYPE_RECTANGLE"),
        "◆" | "❖" | "♦" => Some("BULLET_TYPE_DIAMOND"),
        "➢" | "➤" | "►" => Some("BULLET_TYPE_ARROW"),
        _ => None,
    };
    (text, native)
}

/// Drawings, pictures and embedded objects.
impl Parser<'_> {
    fn parse_drawing(
        &mut self,
        drawing: Node<'_, '_>,
        open: &mut OpenParagraph,
        scope: Scope<'_>,
    ) -> Result<()> {
        if elements(drawing).next().is_none() {
            return Ok(());
        }
        let nodes = visible_descendants(drawing, false);
        let find = |name: &str| nodes.iter().copied().find(|n| local(*n) == name);
        let extent = find("extent").and_then(emu_size);
        let floating = find("anchor").is_some();
        let alt_text = find("docPr")
            .and_then(|n| attr(n, "descr"))
            .filter(|text| !text.trim().is_empty())
            .map(ToString::to_string);
        let group_scale = find("grpSpPr")
            .and_then(|n| child(n, "xfrm"))
            .and_then(|n| child(n, "chExt"))
            .and_then(emu_size)
            .zip(extent)
            .map_or(1.0, |(inner, outer)| outer.0 / inner.0);

        let blips: Vec<Node<'_, '_>> = nodes
            .iter()
            .copied()
            .filter(|n| local(*n) == "blip")
            .collect();
        for blip in &blips {
            let fill = blip.parent_element();
            let holder = fill.and_then(|n| n.parent_element());
            let xfrm = holder
                .and_then(|n| {
                    if local(n) == "spPr" {
                        Some(n)
                    } else {
                        child(n, "spPr")
                    }
                })
                .and_then(|n| child(n, "xfrm"));
            let own_size = xfrm
                .and_then(|n| child(n, "ext"))
                .and_then(emu_size)
                .map(|(w, h)| (w * group_scale, h * group_scale));
            let size = if blips.len() == 1 && find("wgp").is_none() {
                extent.or(own_size)
            } else {
                own_size
            };
            let crop = fill.and_then(|n| child(n, "srcRect")).and_then(crop_rect);
            let turn = xfrm.map(turn).unwrap_or_default();
            let picture = match attr_r(*blip, "embed").filter(|id| !id.is_empty()) {
                Some(id) => self.picture(Some(id), crop, turn, &open.place, scope)?,
                None if attr_r(*blip, "link").is_some() => {
                    self.report(&EXTERNAL, &open.place);
                    self.report(&IMAGE_LINKED, &open.place);
                    None
                }
                None => self.picture(None, crop, turn, &open.place, scope)?,
            };
            let placement = Placement {
                size,
                turn,
                floating,
                alt_text: alt_text.clone(),
            };
            self.place_picture(picture, placement, open);
        }
        if !blips.is_empty() && find("hlinkClick").is_some() {
            self.report(&IMAGE_LINK, &open.place);
        }

        let mut carried = !blips.is_empty();
        let mut boxes = 0;
        for node in &nodes {
            match local(*node) {
                "txbxContent" => {
                    boxes += 1;
                    carried = true;
                    self.parse_text_box(*node, open, scope)?;
                }
                "chart" if attr_r(*node, "id").is_some() => {
                    carried = true;
                    self.report(&CHART, &open.place);
                    let text = self.related_text(*node, "id", scope, chart_text)?;
                    open.push(Inline::Unsupported(UnsupportedElement {
                        source_tag: "chart".to_string(),
                        reason: "chart".to_string(),
                        fallback_text: Some(format!("[Grafik] {text}").trim_end().to_string()),
                    }));
                }
                "relIds" => {
                    carried = true;
                    self.report(&SMART_ART, &open.place);
                    let text = self.related_text(*node, "dm", scope, diagram_text)?;
                    open.push(Inline::Unsupported(UnsupportedElement {
                        source_tag: "smartArt".to_string(),
                        reason: "SmartArt diagram".to_string(),
                        fallback_text: Some(format!("[Şema] {text}").trim_end().to_string()),
                    }));
                }
                _ => {}
            }
        }

        let bare: Vec<Node<'_, '_>> = nodes
            .iter()
            .copied()
            .filter(|n| {
                matches!(local(*n), "wsp" | "cxnSp" | "sp")
                    && child(*n, "txbx").is_none()
                    && !n.descendants().any(|d| local(d) == "blip")
            })
            .collect();
        let freehand = bare
            .iter()
            .any(|n| n.descendants().any(|d| local(d) == "custGeom"));
        let shapes = Shapes {
            bare: bare.len(),
            freehand,
            boxes,
            carried,
        };
        self.report_shapes(shapes, drawing, open);
        Ok(())
    }

    /// Reports shapes that cannot be drawn. One plain line or frame is decoration; several of them,
    /// or a freehand shape such as a signature, are content.
    fn report_shapes(&mut self, shapes: Shapes, node: Node<'_, '_>, open: &mut OpenParagraph) {
        if shapes.carried && shapes.bare == 0 {
            return;
        }
        let is_drawing = if shapes.carried {
            shapes.freehand || shapes.boxes > 1
        } else {
            shapes.freehand || shapes.bare != 1
        };
        self.report(if is_drawing { &DRAWING } else { &SHAPE }, &open.place);
        open.push(unsupported(node, "drawing"));
    }

    fn parse_text_box(
        &mut self,
        content: Node<'_, '_>,
        open: &mut OpenParagraph,
        scope: Scope<'_>,
    ) -> Result<()> {
        self.report(&TEXT_BOX, &open.place);
        let place = format!("{}.textbox", open.place);
        let scope = Scope {
            cell: None,
            ..scope
        };
        let mut blocks = self.parse_blocks(content, &place, scope)?;
        if blocks.iter().any(has_visible_content) {
            open.boxes.append(&mut blocks);
        }
        Ok(())
    }

    /// VML: the older drawing format, also used for the preview picture of embedded objects.
    fn parse_vml(
        &mut self,
        item: Node<'_, '_>,
        run: &RunProps,
        open: &mut OpenParagraph,
        scope: Scope<'_>,
    ) -> Result<()> {
        if elements(item).next().is_none() {
            return Ok(());
        }
        let nodes = visible_descendants(item, false);
        let has = |name: &str| nodes.iter().any(|n| local(*n) == name);
        let mut pictures = 0;
        let mut loaded = 0;
        let mut boxes = 0;
        let mut carried = false;
        for node in &nodes {
            match local(*node) {
                "imagedata" => {
                    pictures += 1;
                    let shape = node.parent_element();
                    let size = shape.map(vml_size).unwrap_or_default();
                    let picture = match attr_r(*node, "id")
                        .or_else(|| attr_r(*node, "pict"))
                        .filter(|id| !id.is_empty())
                    {
                        Some(id) => self.picture(
                            Some(id),
                            vml_crop(*node),
                            Turn::default(),
                            &open.place,
                            scope,
                        )?,
                        None if attr(*node, "href").is_some() || attr(*node, "src").is_some() => {
                            self.report(&EXTERNAL, &open.place);
                            self.report(&IMAGE_LINKED, &open.place);
                            None
                        }
                        None => self.picture(None, None, Turn::default(), &open.place, scope)?,
                    };
                    loaded += usize::from(picture.is_some());
                    let alt = shape
                        .and_then(|n| attr(n, "alt"))
                        .filter(|text| !text.trim().is_empty())
                        .map(ToString::to_string);
                    let placement = Placement {
                        size,
                        alt_text: alt,
                        ..Placement::default()
                    };
                    self.place_picture(picture, placement, open);
                }
                "txbxContent" => {
                    boxes += 1;
                    self.parse_text_box(*node, open, scope)?;
                }
                "textpath" => {
                    if let Some(text) = attr(*node, "string").filter(|t| !t.trim().is_empty()) {
                        carried = true;
                        self.report(&WORD_ART, &open.place);
                        open.text(text, &run.text_style());
                    }
                }
                _ => {}
            }
        }
        carried |= pictures + boxes > 0;

        if local(item) == "object" || has("OLEObject") || has("control") {
            if loaded > 0 {
                self.report(&OBJECT_PICTURE, &open.place);
            } else {
                self.report(&OBJECT, &open.place);
                if pictures == 0 {
                    open.push(unsupported(item, "embedded object"));
                }
            }
            return Ok(());
        }
        let bare: Vec<Node<'_, '_>> = nodes
            .iter()
            .copied()
            .filter(|n| {
                matches!(
                    local(*n),
                    "shape" | "rect" | "roundrect" | "oval" | "line" | "polyline" | "curve" | "arc"
                ) && !elements(*n).any(|c| matches!(local(c), "imagedata" | "textbox" | "textpath"))
            })
            .collect();
        let freehand = bare.iter().any(|n| {
            matches!(local(*n), "polyline" | "curve")
                || (local(*n) == "shape" && attr(*n, "path").is_some())
        });
        let shapes = Shapes {
            bare: bare.len(),
            freehand,
            boxes,
            carried,
        };
        self.report_shapes(shapes, item, open);
        Ok(())
    }

    fn place_picture(
        &mut self,
        picture: Option<LoadedPicture>,
        placement: Placement,
        open: &mut OpenParagraph,
    ) {
        let Placement {
            size,
            turn,
            floating,
            alt_text,
        } = placement;
        let Some(picture) = picture else {
            open.push(Inline::Unsupported(UnsupportedElement {
                source_tag: "picture".to_string(),
                reason: "picture".to_string(),
                fallback_text: None,
            }));
            return;
        };
        let (mut width_pt, mut height_pt) = size
            .filter(|(w, h)| *w > 0.0 && *h > 0.0)
            .unwrap_or((picture.width_pt, picture.height_pt));
        if size.is_some() && turn.quarters() % 2 == 1 {
            std::mem::swap(&mut width_pt, &mut height_pt);
        }
        if !turn.is_exact() {
            self.report(&IMAGE_ANGLE, &open.place);
        }
        let anchor = if floating {
            self.report(&IMAGE_FLOATING, &open.place);
            ImageAnchor::Floating {
                horizontal_pt: 0.0,
                vertical_pt: 0.0,
                wrap_mode: "floating".to_string(),
            }
        } else {
            ImageAnchor::Inline
        };
        open.push(Inline::Image(ImageElement {
            resource_id: picture.resource_id,
            width_pt,
            height_pt,
            anchor,
            alt_text,
        }));
    }

    /// Loads the picture that a relationship points to. `None` means that it was reported as lost.
    fn picture(
        &mut self,
        id: Option<&str>,
        crop: Option<Crop>,
        turn: Turn,
        place: &str,
        scope: Scope<'_>,
    ) -> Result<Option<LoadedPicture>> {
        let Some(rel) = id.and_then(|id| scope.rels.get(id)) else {
            self.report(&IMAGE_NO_TARGET, place);
            return Ok(None);
        };
        if rel.external {
            self.report(&EXTERNAL, place);
            self.report(&IMAGE_LINKED, place);
            return Ok(None);
        }
        let part = self.package.resolve(scope.part, &rel.target)?;
        let key = format!("{part}|{crop:?}|{turn:?}");
        let outcome = match self.pictures.get(&key) {
            Some(known) => known.clone(),
            None => {
                let outcome = self.convert_picture(&part, crop, turn, place)?;
                self.pictures.insert(key, outcome.clone());
                outcome
            }
        };
        Ok(match outcome {
            Ok(picture) => Some(picture),
            Err(notice) => {
                self.report(notice, place);
                None
            }
        })
    }

    fn convert_picture(
        &mut self,
        part: &str,
        crop: Option<Crop>,
        turn: Turn,
        place: &str,
    ) -> Result<PictureOutcome> {
        let limits = self.package.limits;
        let Some(raw) = self.package.archive.get_bytes(part) else {
            return Ok(Err(&IMAGE_NO_PART));
        };
        self.check_image_bytes(raw.len())?;

        let quarters = turn.quarters();
        let untouched = crop.is_none() && quarters == 0 && !turn.flip_h && !turn.flip_v;
        let mut natural_size = None;
        let (mut media_type, mut size, mut bytes) = ("image/png", (0, 0), Vec::new());
        let decoded = if raw.starts_with(b"%PDF-") {
            let page = match pdf_first_page(raw, limits) {
                Ok(Some(page)) => page,
                Err(RenderError::LimitExceeded(message)) => {
                    return Err(CoreError::SecurityLimitExceeded(message).into());
                }
                _ => {
                    return Ok(Err(&IMAGE_BROKEN));
                }
            };
            self.report(&IMAGE_FROM_PDF, place);
            natural_size = Some((page.width_pt, page.height_pt));
            if untouched {
                size = (page.pixel_width, page.pixel_height);
                bytes = page.png_bytes;
                None
            } else {
                image::load_from_memory(&page.png_bytes).ok()
            }
        } else {
            let Ok(format) = image::guess_format(raw) else {
                return Ok(Err(&IMAGE_FORMAT));
            };
            let reader = || {
                let mut reader = image::ImageReader::with_format(std::io::Cursor::new(raw), format);
                let mut bounds = image::Limits::default();
                bounds.max_alloc =
                    Some((limits.max_image_pixels.saturating_mul(4)).min(512 * 1024 * 1024));
                reader.limits(bounds);
                reader
            };
            let dimensions = match reader().into_dimensions() {
                Ok(dimensions) => dimensions,
                Err(image::ImageError::Unsupported(_)) => {
                    return Ok(Err(&IMAGE_FORMAT));
                }
                Err(_) => {
                    return Ok(Err(&IMAGE_BROKEN));
                }
            };
            if dimensions.0 > limits.max_image_dimension
                || dimensions.1 > limits.max_image_dimension
                || u64::from(dimensions.0) * u64::from(dimensions.1) > limits.max_image_pixels
            {
                return Err(CoreError::SecurityLimitExceeded(format!(
                    "DOCX picture is {}x{} pixels, more than the limit allows",
                    dimensions.0, dimensions.1
                ))
                .into());
            }
            self.decoded_pixels += u64::from(dimensions.0) * u64::from(dimensions.1);
            if self.decoded_pixels > limits.max_image_pixels.saturating_mul(32) {
                return Err(CoreError::SecurityLimitExceeded(
                    "DOCX pictures have too many pixels together".to_string(),
                )
                .into());
            }
            let Ok(image) = reader().decode() else {
                return Ok(Err(&IMAGE_BROKEN));
            };
            // PNG and JPEG stay as they are, without any loss.
            let keeps = matches!(format, image::ImageFormat::Png | image::ImageFormat::Jpeg);
            if keeps && untouched {
                media_type = format.to_mime_type();
                size = dimensions;
                bytes = raw.to_vec();
                None
            } else {
                Some(image)
            }
        };

        if let Some(mut image) = decoded {
            if let Some((left, top, right, bottom)) = crop {
                let (w, h) = (f64::from(image.width()), f64::from(image.height()));
                let x = (w * left).round() as u32;
                let y = (h * top).round() as u32;
                let width = ((w * (1.0 - left - right)).round() as u32).max(1);
                let height = ((h * (1.0 - top - bottom)).round() as u32).max(1);
                image = image.crop_imm(
                    x.min(image.width().saturating_sub(1)),
                    y.min(image.height().saturating_sub(1)),
                    width,
                    height,
                );
            }
            if turn.flip_h {
                image = image.fliph();
            }
            if turn.flip_v {
                image = image.flipv();
            }
            image = match quarters {
                1 => image.rotate90(),
                2 => image.rotate180(),
                3 => image.rotate270(),
                _ => image,
            };
            let mut png = std::io::Cursor::new(Vec::new());
            if image.write_to(&mut png, image::ImageFormat::Png).is_err() {
                return Ok(Err(&IMAGE_FORMAT));
            }
            size = (image.width(), image.height());
            bytes = png.into_inner();
            self.check_image_bytes(bytes.len())?;
        }
        if bytes.is_empty() {
            return Ok(Err(&IMAGE_BROKEN));
        }

        self.total_image_bytes += bytes.len();
        let hash = format!("{:x}", Sha256::digest(&bytes));
        let resource_id = self.doc.add_resource_dedup(ImageResource {
            id: format!("img-{}", &hash[..16]),
            sha256_hex: hash,
            media_type: media_type.to_string(),
            bytes,
            pixel_width: size.0,
            pixel_height: size.1,
        });
        // 96 pixels per inch, unless the file says how large it is.
        let (width_pt, height_pt) = natural_size.unwrap_or((
            (f64::from(size.0) * 0.75).max(16.0),
            (f64::from(size.1) * 0.75).max(16.0),
        ));
        Ok(Ok(LoadedPicture {
            resource_id,
            width_pt,
            height_pt,
        }))
    }

    fn check_image_bytes(&self, added: usize) -> Result<()> {
        let limits = self.package.limits;
        if added > limits.max_image_bytes
            || self.total_image_bytes.saturating_add(added) > limits.max_total_image_bytes
        {
            return Err(CoreError::SecurityLimitExceeded(format!(
                "DOCX pictures exceed the limit of {} bytes each or {} bytes together",
                limits.max_image_bytes, limits.max_total_image_bytes
            ))
            .into());
        }
        Ok(())
    }

    /// Text from a part that a drawing refers to, such as the values of a chart.
    fn related_text(
        &mut self,
        node: Node<'_, '_>,
        attribute: &str,
        scope: Scope<'_>,
        extract: fn(Node<'_, '_>) -> String,
    ) -> Result<String> {
        let Some(rel) = attr_r(node, attribute)
            .and_then(|id| scope.rels.get(id))
            .filter(|rel| !rel.external)
        else {
            return Ok(String::new());
        };
        let package = self.package;
        let part = package.resolve(scope.part, &rel.target)?;
        let Some(text) = package.text(&part)? else {
            return Ok(String::new());
        };
        let xml = parse_xml(&text, &part, package.limits)?;
        Ok(extract(xml.root_element()))
    }
}

fn pdf_first_page(
    raw: &[u8],
    limits: &SecurityLimits,
) -> std::result::Result<Option<udfora_render::RenderedPage>, RenderError> {
    let pages = HayroPdfRenderer.render_pdf_pages(raw, PdfRenderOptions::default(), limits)?;
    Ok(pages.into_iter().next())
}

/// Title, series and values of a chart, for example `Gelir: 2024 = 10; 2025 = 12`.
fn chart_text(root: Node<'_, '_>) -> String {
    let runs = |node: Node<'_, '_>| -> String {
        node.descendants()
            .filter(|n| local(*n) == "t")
            .map(own_text)
            .collect()
    };
    let values = |node: Option<Node<'_, '_>>| -> BTreeMap<u32, String> {
        node.into_iter()
            .flat_map(|n| n.descendants())
            .filter(|n| local(*n) == "pt")
            .filter_map(|point| {
                let index = attr(point, "idx")?.parse().ok()?;
                let value = child(point, "v").map_or_else(|| own_text(point), own_text);
                Some((index, shorter_number(value.trim())))
            })
            .collect()
    };
    let mut lines = Vec::new();
    let title: Vec<String> = root
        .descendants()
        .filter(|n| local(*n) == "title")
        .map(runs)
        .filter(|t| !t.trim().is_empty())
        .collect();
    if !title.is_empty() {
        lines.push(title.join(", "));
    }
    for series in root.descendants().filter(|n| local(*n) == "ser") {
        let name: Vec<String> = values(child(series, "tx")).into_values().collect();
        let names = values(child(series, "cat").or_else(|| child(series, "xVal")));
        let numbers = values(child(series, "val").or_else(|| child(series, "yVal")));
        let points: Vec<String> = numbers
            .iter()
            .map(|(index, value)| match names.get(index) {
                Some(name) => format!("{name} = {value}"),
                None => value.clone(),
            })
            .collect();
        let name = name.join(" ");
        lines.push(match (name.is_empty(), points.is_empty()) {
            (false, false) => format!("{name}: {}", points.join("; ")),
            (false, true) => name,
            (true, _) => points.join("; "),
        });
    }
    // Newer chart types keep their data outside of the series.
    for data in root.descendants().filter(|n| local(*n) == "data") {
        let points: Vec<String> = values(Some(data)).into_values().collect();
        lines.push(points.join("; "));
    }
    lines.retain(|line| !line.trim().is_empty());
    lines.join("\n")
}

/// `0.30000000000000004` is `0.3` to a reader.
fn shorter_number(value: &str) -> String {
    match value.parse::<f64>() {
        Ok(number) if value.len() > 12 && number.is_finite() && number.abs() < 1e9 => {
            format!("{}", (number * 1e6).round() / 1e6)
        }
        _ => value.to_string(),
    }
}

/// The text of each node of a SmartArt diagram.
fn diagram_text(root: Node<'_, '_>) -> String {
    let lines: Vec<String> = root
        .descendants()
        .filter(|n| {
            local(*n) == "pt" && matches!(attr(*n, "type"), None | Some("node") | Some("asst"))
        })
        .map(|node| {
            node.descendants()
                .filter(|n| local(*n) == "t")
                .map(own_text)
                .collect::<String>()
        })
        .filter(|line| !line.trim().is_empty())
        .collect();
    lines.join("\n")
}

fn emu_size(node: Node<'_, '_>) -> Option<(f64, f64)> {
    let side = |name: &str| {
        attr(node, name)
            .and_then(|v| v.parse::<f64>().ok())
            .filter(|v| v.is_finite() && *v > 0.0)
            .map(|v| v / EMUS_PER_POINT)
    };
    Some((side("cx")?, side("cy")?))
}

/// `srcRect` in thousandths of a percent. Negative values add an empty margin and are ignored.
fn crop_rect(node: Node<'_, '_>) -> Option<Crop> {
    let part = |name: &str| {
        attr(node, name)
            .and_then(|v| match v.strip_suffix('%') {
                Some(percent) => percent.parse::<f64>().ok().map(|p| p / 100.0),
                None => v.parse::<f64>().ok().map(|p| p / 100_000.0),
            })
            .filter(|v| v.is_finite())
            .unwrap_or(0.0)
    };
    usable_crop((part("l"), part("t"), part("r"), part("b")))
}

/// VML writes parts of the size as `6554f` (of 65536) or as a decimal number.
fn vml_crop(node: Node<'_, '_>) -> Option<Crop> {
    let part = |name: &str| {
        attr(node, name)
            .and_then(|v| match v.strip_suffix('f') {
                Some(fixed) => fixed.parse::<f64>().ok().map(|p| p / 65_536.0),
                None => v.parse::<f64>().ok(),
            })
            .filter(|v| v.is_finite())
            .unwrap_or(0.0)
    };
    usable_crop((
        part("cropleft"),
        part("croptop"),
        part("cropright"),
        part("cropbottom"),
    ))
}

fn usable_crop((left, top, right, bottom): Crop) -> Option<Crop> {
    let [left, top, right, bottom] = [left, top, right, bottom].map(|v| v.max(0.0));
    let leaves_something = left + right < 1.0 && top + bottom < 1.0;
    let cuts_something = left + top + right + bottom > 0.0001;
    (leaves_something && cuts_something).then_some((left, top, right, bottom))
}

fn turn(xfrm: Node<'_, '_>) -> Turn {
    Turn {
        degrees: attr(xfrm, "rot")
            .and_then(|v| v.parse::<f64>().ok())
            .filter(|v| v.is_finite())
            .map_or(0.0, |v| (v / 60_000.0) % 360.0),
        flip_h: attr(xfrm, "flipH").is_some_and(is_true),
        flip_v: attr(xfrm, "flipV").is_some_and(is_true),
    }
}

/// Size of a VML shape in points. Inside a group it is given in units of the group.
fn vml_size(shape: Node<'_, '_>) -> Option<(f64, f64)> {
    let sides = |node: Node<'_, '_>| {
        let style = attr(node, "style").unwrap_or_default();
        let side = |name: &str| {
            style
                .split(';')
                .filter_map(|part| part.split_once(':'))
                .find(|(key, _)| key.trim().eq_ignore_ascii_case(name))
                .map(|(_, value)| value.trim().to_ascii_lowercase())
        };
        side("width").zip(side("height"))
    };
    let (width, height) = sides(shape)?;
    if let (Some(width), Some(height)) = (length_pt(&width), length_pt(&height)) {
        return Some((width, height)).filter(|(w, h)| *w > 0.0 && *h > 0.0);
    }
    let group = shape
        .ancestors()
        .find(|n| local(*n) == "group" && attr(*n, "coordsize").is_some())?;
    let (group_width, group_height) = sides(group)?;
    let (units_x, units_y) = attr(group, "coordsize")?.split_once(',')?;
    let scaled = |value: &str, total: &str, units: &str| -> Option<f64> {
        let part = value.parse::<f64>().ok()? / units.trim().parse::<f64>().ok()?;
        Some(part * length_pt(total)?).filter(|v| v.is_finite() && *v > 0.0)
    };
    Some((
        scaled(&width, &group_width, units_x)?,
        scaled(&height, &group_height, units_y)?,
    ))
}

/// Tables.
impl Parser<'_> {
    /// `None` when every row was deleted in a tracked change.
    fn parse_table(
        &mut self,
        node: Node<'_, '_>,
        place: &str,
        scope: Scope<'_>,
    ) -> Result<Option<Table>> {
        let limits = self.package.limits;
        let mut rows_found = Vec::new();
        self.collect_wrapped(node, "tr", place, 0, &mut rows_found)?;
        let mut row_nodes = Vec::with_capacity(rows_found.len());
        for row in rows_found {
            let props = child(row, "trPr");
            if props.is_some_and(|p| child(p, "del").is_some()) {
                self.report(&DELETED, place);
                self.skip_text(row);
                continue;
            }
            if props.is_some_and(|p| child(p, "ins").is_some()) {
                self.report(&INSERTED, place);
            }
            let mut cells = Vec::new();
            self.collect_wrapped(row, "tc", place, 0, &mut cells)?;
            row_nodes.push((row, cells));
        }
        if row_nodes.is_empty() {
            return Ok(None);
        }

        let mut column_widths: Vec<ColumnWidth> = child(node, "tblGrid")
            .into_iter()
            .flat_map(elements)
            .filter(|n| local(*n) == "gridCol")
            .map(|n| match twips(n, "w").filter(|w| *w > 0.0) {
                Some(width) => ColumnWidth::Points(width),
                None => ColumnWidth::Auto,
            })
            .collect();
        let mut columns = column_widths.len();
        for (row, cells) in &row_nodes {
            let mut end = row_offset(*row);
            for cell in cells {
                end = end.saturating_add(column_span(*cell));
            }
            columns = columns.max(end);
        }
        if columns > limits.max_table_columns {
            return Err(CoreError::SecurityLimitExceeded(format!(
                "DOCX table has {columns} columns, more than the limit of {}",
                limits.max_table_columns
            ))
            .into());
        }
        if row_nodes.len().saturating_mul(columns) > limits.max_table_cells {
            return Err(CoreError::SecurityLimitExceeded(format!(
                "DOCX table has {} rows and {columns} columns, more than {} cells",
                row_nodes.len(),
                limits.max_table_cells
            ))
            .into());
        }

        let props = child(node, "tblPr");
        let style = self.table_style(props);
        let direct = props.map(direct_table_format).unwrap_or_default();
        let whole = style.whole.merge_over(&direct);

        let mut measured: Vec<Option<f64>> = vec![None; columns];
        // Cells that a vertical merge can continue: start column -> (row, position in the row).
        let mut merging: HashMap<usize, (usize, usize)> = HashMap::new();
        let mut rows: Vec<TableRow> = Vec::with_capacity(row_nodes.len());
        let row_count = row_nodes.len();
        for (row_index, (row, cell_nodes)) in row_nodes.into_iter().enumerate() {
            let row_props = child(row, "trPr");
            let exception = child(row, "tblPrEx")
                .map(direct_table_format)
                .unwrap_or_default();
            let mut cells: Vec<TableCell> = Vec::with_capacity(cell_nodes.len());
            let mut column = row_offset(row);
            let mut still_merging = HashMap::new();
            for (cell_index, cell) in cell_nodes.into_iter().enumerate() {
                let here = format!("{place}.rows[{row_index}].cells[{cell_index}]");
                let cell_props = child(cell, "tcPr");
                let span = column_span(cell);
                let at = CellPlace {
                    row: row_index,
                    rows: row_count,
                    column,
                    span,
                    columns,
                };
                if span == 1
                    && let Some(slot) = measured.get_mut(column)
                    && slot.is_none()
                {
                    *slot = cell_props
                        .and_then(|p| child(p, "tcW"))
                        .filter(|w| matches!(attr(*w, "type"), None | Some("dxa")))
                        .and_then(|w| twips(w, "w"))
                        .filter(|w| *w > 0.0);
                }

                let format = style
                    .for_cell(at)
                    .merge_over(&direct)
                    .merge_over(&exception);
                let own = cell_props.map(cell_format).unwrap_or_default();
                let borders = cell_borders(&format, &own, at);
                self.report_cell_loss(cell_props, &here);
                let text = format.text.clone();
                let cell_scope = Scope {
                    cell: Some(&text),
                    ..scope
                };
                let mut blocks = self.parse_blocks(cell, &here, cell_scope)?;
                let fill = own.fill.or(format.fill).flatten();

                let continues = |name: &str| {
                    cell_props.and_then(|p| child(p, name)).is_some_and(|n| {
                        !attr(n, "val").is_some_and(|v| v.eq_ignore_ascii_case("restart"))
                    })
                };
                let merge_target = if continues("vMerge") {
                    merging.get(&column).copied()
                } else {
                    None
                };
                if let Some((origin_row, origin_cell)) = merge_target {
                    let origin: &mut TableCell = &mut rows[origin_row].cells[origin_cell];
                    if origin.col_span == span {
                        origin.row_span = row_index - origin_row + 1;
                        // The lower edge of a merged cell is that of its last part.
                        origin.borders.bottom = borders.bottom;
                        if blocks.iter().any(has_visible_content) {
                            origin.blocks.append(&mut blocks);
                        }
                        still_merging.insert(column, (origin_row, origin_cell));
                        column += span;
                        continue;
                    }
                }
                if continues("hMerge")
                    && let Some(previous) = cells.last_mut()
                {
                    previous.col_span += span;
                    previous.borders.right = borders.right;
                    if blocks.iter().any(has_visible_content) {
                        previous.blocks.append(&mut blocks);
                    }
                    column += span;
                    continue;
                }
                if cell_props.is_some_and(|p| child(p, "vMerge").is_some()) {
                    still_merging.insert(column, (row_index, cells.len()));
                }
                cells.push(TableCell {
                    grid_row: row_index,
                    grid_col: column,
                    row_span: 1,
                    col_span: span,
                    borders,
                    padding: merge_padding(&format.padding, &own.padding),
                    vertical_align: own
                        .vertical_align
                        .or(format.vertical_align)
                        .unwrap_or(VerticalAlign::Top),
                    background: fill,
                    blocks,
                });
                column += span;
            }
            merging = still_merging;
            rows.push(TableRow {
                name: Some(format!("row{}", row_index + 1)),
                is_header: row_props
                    .and_then(|p| child(p, "tblHeader"))
                    .is_some_and(is_on),
                height_pt: row_props
                    .and_then(|p| child(p, "trHeight"))
                    .and_then(|n| twips(n, "val"))
                    .filter(|h| *h > 0.0),
                cells,
            });
        }

        let known = |widths: &[ColumnWidth]| {
            widths.len() == columns && widths.iter().all(|w| matches!(w, ColumnWidth::Points(_)))
        };
        if !known(&column_widths) {
            column_widths.resize(columns, ColumnWidth::Auto);
            for (width, measured) in column_widths.iter_mut().zip(&measured) {
                if let (ColumnWidth::Auto, Some(points)) = (&width, measured) {
                    *width = ColumnWidth::Points(*points);
                }
            }
        }
        let borders = whole.borders;
        Ok(Some(Table {
            name: Some("Sabit".to_string()),
            column_count: columns,
            column_widths,
            default_borders: borders.outer,
            default_padding: whole.padding,
            rows,
        }))
    }

    /// Rows or cells of a table, also those inside content controls and tracked changes.
    fn collect_wrapped<'a, 'i>(
        &mut self,
        parent: Node<'a, 'i>,
        wanted: &str,
        place: &str,
        depth: usize,
        out: &mut Vec<Node<'a, 'i>>,
    ) -> Result<()> {
        if depth > MAX_NESTING {
            return Err(CoreError::SecurityLimitExceeded(
                "DOCX table rows are nested too deeply".to_string(),
            )
            .into());
        }
        for node in elements(parent) {
            match local(node) {
                name if name == wanted => out.push(node),
                "sdt" => {
                    if let Some(content) = child(node, "sdtContent") {
                        self.collect_wrapped(content, wanted, place, depth + 1, out)?;
                    }
                }
                "customXml" | "smartTag" => {
                    self.collect_wrapped(node, wanted, place, depth + 1, out)?;
                }
                "ins" | "moveTo" => {
                    self.report(&INSERTED, place);
                    self.collect_wrapped(node, wanted, place, depth + 1, out)?;
                }
                "del" | "moveFrom" => self.report(&DELETED, place),
                "AlternateContent" => {
                    if let Some(branch) = select_branch(node) {
                        self.collect_wrapped(branch, wanted, place, depth + 1, out)?;
                    }
                }
                _ => {}
            }
        }
        Ok(())
    }

    fn report_cell_loss(&mut self, props: Option<Node<'_, '_>>, place: &str) {
        let Some(props) = props else {
            return;
        };
        if child(props, "textDirection")
            .and_then(|n| attr(n, "val"))
            .is_some_and(|v| !matches!(v, "lrTb" | "lr" | "lrTbV"))
        {
            self.report(&CELL_DIRECTION, place);
        }
        let diagonal = child(props, "tcBorders").is_some_and(|b| {
            ["tl2br", "tr2bl"]
                .iter()
                .any(|name| child(b, name).is_some_and(|n| !is_no_border(n)))
        });
        if diagonal {
            self.report(&CELL_DIAGONAL, place);
        }
    }

    fn table_style(&self, props: Option<Node<'_, '_>>) -> ResolvedTableStyle {
        let id = props
            .and_then(|p| child(p, "tblStyle"))
            .and_then(|n| attr(n, "val"));
        let known = id.is_some_and(|id| self.styles.entries.contains_key(id));
        let mut resolved = ResolvedTableStyle {
            row_band: 1,
            column_band: 1,
            look: table_look(props.and_then(|p| child(p, "tblLook"))),
            ..ResolvedTableStyle::default()
        };
        // Some minimal producers request a built-in grid without a styles part.
        // Never reconstruct a style from an unlinked part by name.
        if !self.styles.unlinked
            && !known
            && matches!(
                id,
                Some("TableGrid" | "TableGridLight" | "TabloKlavuzu" | "GridTable1Light")
            )
        {
            let line = BorderEdge::single(0.5, Color::BLACK);
            resolved.whole.borders = TableBorders {
                outer: CellBorders::all(line),
                inside_h: Some(line),
                inside_v: Some(line),
            };
            return resolved;
        }
        // A missing built-in grid style above needs the writer's protective insets.
        // For unstyled tables and styles the package actually defines, resolve
        // Word's defaults *before* applying style, row and individual cell overrides.
        // ISO 29500, tblCellMar: 115 twips on either side, none above or below.
        resolved.whole.padding = CellPadding {
            top_pt: Some(0.0),
            bottom_pt: Some(0.0),
            left_pt: Some(115.0 / 20.0),
            right_pt: Some(115.0 / 20.0),
        };
        let Some(id) = id
            .filter(|_| known)
            .or(self.styles.default_table.as_deref())
        else {
            return resolved;
        };
        for (_, entry) in self.styles.chain(id) {
            if let Some(format) = &entry.table {
                resolved.whole = resolved.whole.merge_over(format);
            }
            resolved.whole.text.run = resolved.whole.text.run.merge_over(&entry.run);
            resolved.whole.text.para = resolved.whole.text.para.merge_over(&entry.para);
            resolved.row_band = entry.row_band;
            resolved.column_band = entry.column_band;
            for (condition, format) in &entry.conditional {
                match resolved
                    .conditional
                    .iter_mut()
                    .find(|(known, _)| known == condition)
                {
                    Some((_, known)) => *known = known.merge_over(format),
                    None => resolved
                        .conditional
                        .push((condition.clone(), format.clone())),
                }
            }
        }
        resolved
    }
}

#[derive(Debug, Clone, Copy)]
struct CellPlace {
    row: usize,
    rows: usize,
    column: usize,
    span: usize,
    columns: usize,
}

/// Which special rows and columns of a table style are switched on.
#[derive(Debug, Clone, Copy, Default)]
struct TableLook {
    first_row: bool,
    last_row: bool,
    first_column: bool,
    last_column: bool,
    row_bands: bool,
    column_bands: bool,
}

#[derive(Debug, Default)]
struct ResolvedTableStyle {
    whole: TableFormat,
    conditional: Vec<(String, TableFormat)>,
    row_band: usize,
    column_band: usize,
    look: TableLook,
}

impl ResolvedTableStyle {
    /// Applies the formats of special rows and columns in the order Word uses.
    fn for_cell(&self, at: CellPlace) -> TableFormat {
        if self.conditional.is_empty() {
            return self.whole.clone();
        }
        let look = self.look;
        let first_row = look.first_row && at.row == 0;
        let last_row = look.last_row && at.row + 1 == at.rows && at.rows > 1;
        let first_column = look.first_column && at.column == 0;
        let last_column = look.last_column && at.column + at.span >= at.columns && at.columns > 1;
        let row_in_bands = at.row.checked_sub(usize::from(look.first_row));
        let column_in_bands = at.column.checked_sub(usize::from(look.first_column));
        let odd =
            |index: Option<usize>, size: usize| index.map(|i| (i / size.max(1)).is_multiple_of(2));
        let row_band = odd(row_in_bands, self.row_band).filter(|_| look.row_bands && !last_row);
        let column_band =
            odd(column_in_bands, self.column_band).filter(|_| look.column_bands && !last_column);
        let order = [
            ("wholeTable", true),
            ("band1Vert", column_band == Some(true)),
            ("band2Vert", column_band == Some(false)),
            ("band1Horz", row_band == Some(true)),
            ("band2Horz", row_band == Some(false)),
            ("firstCol", first_column),
            ("lastCol", last_column),
            ("firstRow", first_row),
            ("lastRow", last_row),
            ("neCell", first_row && last_column),
            ("nwCell", first_row && first_column),
            ("seCell", last_row && last_column),
            ("swCell", last_row && first_column),
        ];
        let mut format = self.whole.clone();
        for (name, applies) in order {
            if applies
                && let Some((_, extra)) = self.conditional.iter().find(|(known, _)| known == name)
            {
                format = merge_condition(&format, extra, name, at);
            }
        }
        format
    }
}

/// The outer borders of a format for one row surround the row, not each of its cells.
fn merge_condition(
    format: &TableFormat,
    extra: &TableFormat,
    name: &str,
    at: CellPlace,
) -> TableFormat {
    let mut merged = format.merge_over(extra);
    let outer = extra.borders.outer;
    let edges = &mut merged.edges;
    match name {
        "firstRow" | "lastRow" | "band1Horz" | "band2Horz" => {
            merged.borders = format.borders;
            merged.borders.inside_v = extra.borders.inside_v.or(format.borders.inside_v);
            edges.top = outer.top.or(edges.top);
            edges.bottom = outer.bottom.or(edges.bottom);
            if at.column == 0 {
                edges.left = outer.left.or(edges.left);
            }
            if at.column + at.span >= at.columns {
                edges.right = outer.right.or(edges.right);
            }
        }
        "firstCol" | "lastCol" | "band1Vert" | "band2Vert" => {
            merged.borders = format.borders;
            merged.borders.inside_h = extra.borders.inside_h.or(format.borders.inside_h);
            edges.left = outer.left.or(edges.left);
            edges.right = outer.right.or(edges.right);
            if at.row == 0 {
                edges.top = outer.top.or(edges.top);
            }
            if at.row + 1 == at.rows {
                edges.bottom = outer.bottom.or(edges.bottom);
            }
        }
        _ => {}
    }
    merged
}

/// Borders of one cell: its own, then those of its row or column, then those of the table.
/// Every side is set, so an absent line stays absent.
fn cell_borders(format: &TableFormat, own: &TableFormat, at: CellPlace) -> CellBorders {
    let table = format.borders;
    let side = |own: Option<BorderEdge>,
                condition: Option<BorderEdge>,
                at_edge: bool,
                outer: Option<BorderEdge>,
                inside: Option<BorderEdge>| {
        Some(
            own.or(condition)
                .or(if at_edge { outer } else { inside })
                .unwrap_or_default(),
        )
    };
    let own = own.borders.outer;
    let row = format.edges;
    CellBorders {
        top: side(
            own.top,
            row.top,
            at.row == 0,
            table.outer.top,
            table.inside_h,
        ),
        bottom: side(
            own.bottom,
            row.bottom,
            at.row + 1 == at.rows,
            table.outer.bottom,
            table.inside_h,
        ),
        left: side(
            own.left,
            row.left,
            at.column == 0,
            table.outer.left,
            table.inside_v,
        ),
        right: side(
            own.right,
            row.right,
            at.column + at.span >= at.columns,
            table.outer.right,
            table.inside_v,
        ),
    }
}

fn row_offset(row: Node<'_, '_>) -> usize {
    child(row, "trPr")
        .and_then(|p| child(p, "gridBefore"))
        .and_then(|n| attr(n, "val"))
        .and_then(|v| v.parse().ok())
        .unwrap_or(0)
}

fn column_span(cell: Node<'_, '_>) -> usize {
    child(cell, "tcPr")
        .and_then(|p| child(p, "gridSpan"))
        .and_then(|n| attr(n, "val"))
        .and_then(|v| v.parse::<usize>().ok())
        .unwrap_or(1)
        .max(1)
}

fn table_look(node: Option<Node<'_, '_>>) -> TableLook {
    let Some(node) = node else {
        return TableLook::default();
    };
    let bits = attr(node, "val")
        .and_then(|v| u32::from_str_radix(v, 16).ok())
        .unwrap_or(0);
    let flag = |name: &str, bit: u32| attr(node, name).map_or(bits & bit != 0, is_true);
    TableLook {
        first_row: flag("firstRow", 0x20),
        last_row: flag("lastRow", 0x40),
        first_column: flag("firstColumn", 0x80),
        last_column: flag("lastColumn", 0x100),
        row_bands: !flag("noHBand", 0x200),
        column_bands: !flag("noVBand", 0x400),
    }
}

/// Table formatting from a table style, or from one of its conditional parts.
fn table_format(style: Node<'_, '_>, theme: &Theme) -> TableFormat {
    let mut format = child(style, "tblPr")
        .map(direct_table_format)
        .unwrap_or_default();
    if let Some(props) = child(style, "tcPr") {
        format = format.merge_over(&cell_format(props));
    }
    if local(style) == "tblStylePr" {
        format.text = CellText {
            run: child(style, "rPr")
                .map(|p| run_props(p, theme))
                .unwrap_or_default(),
            para: child(style, "pPr").map(para_props).unwrap_or_default(),
        };
    }
    format
}

/// Formatting written on the table itself.
fn direct_table_format(props: Node<'_, '_>) -> TableFormat {
    TableFormat {
        borders: child(props, "tblBorders").map(borders).unwrap_or_default(),
        padding: child(props, "tblCellMar").map(padding).unwrap_or_default(),
        fill: child(props, "shd").map(shading),
        ..TableFormat::default()
    }
}

/// Formatting written on a cell.
fn cell_format(props: Node<'_, '_>) -> TableFormat {
    TableFormat {
        borders: child(props, "tcBorders").map(borders).unwrap_or_default(),
        padding: child(props, "tcMar").map(padding).unwrap_or_default(),
        fill: child(props, "shd").map(shading),
        vertical_align: child(props, "vAlign").and_then(|n| match attr(n, "val")? {
            "center" => Some(VerticalAlign::Center),
            "bottom" => Some(VerticalAlign::Bottom),
            _ => Some(VerticalAlign::Top),
        }),
        ..TableFormat::default()
    }
}

fn borders(node: Node<'_, '_>) -> TableBorders {
    let edge = |names: [&str; 2]| {
        child(node, names[0])
            .or_else(|| child(node, names[1]))
            .map(border_edge)
    };
    TableBorders {
        outer: CellBorders {
            top: edge(["top", "top"]),
            right: edge(["right", "end"]),
            bottom: edge(["bottom", "bottom"]),
            left: edge(["left", "start"]),
        },
        inside_h: edge(["insideH", "insideH"]),
        inside_v: edge(["insideV", "insideV"]),
    }
}

fn is_no_border(node: Node<'_, '_>) -> bool {
    matches!(attr(node, "val"), None | Some("none" | "nil"))
}

fn border_edge(node: Node<'_, '_>) -> BorderEdge {
    if is_no_border(node) {
        return BorderEdge::default();
    }
    BorderEdge {
        style: match attr(node, "val").unwrap_or_default() {
            "double" => BorderStyle::Double,
            "dashed" | "dashSmallGap" | "dotDash" | "dashDotStroked" => BorderStyle::Dashed,
            "dotted" | "dotDotDash" => BorderStyle::Dotted,
            "thick" => BorderStyle::Thick,
            _ => BorderStyle::Single,
        },
        // Written in eighths of a point.
        width_pt: attr(node, "sz")
            .and_then(|v| v.parse::<f64>().ok())
            .filter(|v| v.is_finite())
            .map_or(0.5, |v| (v / 8.0).clamp(0.25, 12.0)),
        color: attr(node, "color")
            .and_then(Color::from_hex)
            .unwrap_or(Color::BLACK),
    }
}

fn padding(node: Node<'_, '_>) -> CellPadding {
    let side = |names: [&str; 2]| {
        child(node, names[0])
            .or_else(|| child(node, names[1]))
            .and_then(|n| twips(n, "w"))
            .map(|w| w.max(0.0))
    };
    CellPadding {
        top_pt: side(["top", "top"]),
        right_pt: side(["right", "end"]),
        bottom_pt: side(["bottom", "bottom"]),
        left_pt: side(["left", "start"]),
    }
}

fn merge_padding(base: &CellPadding, over: &CellPadding) -> CellPadding {
    CellPadding {
        top_pt: over.top_pt.or(base.top_pt),
        right_pt: over.right_pt.or(base.right_pt),
        bottom_pt: over.bottom_pt.or(base.bottom_pt),
        left_pt: over.left_pt.or(base.left_pt),
    }
}

/// Fill colour of a shading; `None` for "automatic". Patterns are mixed to one colour.
fn shading(node: Node<'_, '_>) -> Option<Color> {
    let color = |name: &str| attr(node, name).and_then(Color::from_hex);
    let pattern = attr(node, "val").unwrap_or("clear");
    let share = match pattern {
        "nil" => return None,
        "solid" => 100.0,
        other => other
            .strip_prefix("pct")
            .and_then(|v| v.parse::<f64>().ok())
            .unwrap_or(0.0)
            .clamp(0.0, 100.0),
    };
    if share <= 0.0 {
        return color("fill");
    }
    let front = color("color").unwrap_or(Color::BLACK);
    let back = color("fill").unwrap_or(Color::WHITE);
    let mix = |f: u8, b: u8| {
        (f64::from(f) * share / 100.0 + f64::from(b) * (1.0 - share / 100.0)).round() as u8
    };
    Some(Color::rgb(
        mix(front.r, back.r),
        mix(front.g, back.g),
        mix(front.b, back.b),
    ))
}

fn run_props(props: Node<'_, '_>, theme: &Theme) -> RunProps {
    let toggle = |name: &str| child(props, name).map(is_on);
    let font = child(props, "rFonts").and_then(|n| {
        let themed = ["asciiTheme", "hAnsiTheme"].iter().find_map(|name| {
            let value = attr(n, name)?;
            if value.starts_with("major") {
                theme.major.clone()
            } else {
                theme.minor.clone()
            }
        });
        themed.or_else(|| {
            ["ascii", "hAnsi", "cs", "eastAsia"]
                .iter()
                .find_map(|name| attr(n, name))
                .filter(|name| !name.trim().is_empty())
                .map(ToString::to_string)
        })
    });
    let hex = |node: Node<'_, '_>, name: &str| match attr(node, name) {
        Some("auto") | None => None,
        Some(value) => Color::from_hex(value),
    };
    RunProps {
        base: TextStyle {
            font_family: font,
            // Written in half points.
            font_size_pt: child(props, "sz")
                .and_then(|n| attr(n, "val"))
                .and_then(|v| {
                    v.parse::<f64>()
                        .map(|half| half / 2.0)
                        .ok()
                        .or_else(|| length_pt(v))
                })
                .filter(|size| size.is_finite() && *size > 0.0),
            bold: toggle("b"),
            italic: toggle("i"),
            underline: child(props, "u").map(|n| !matches!(attr(n, "val"), Some("none"))),
            strikethrough: toggle("strike")
                .filter(|on| *on)
                .or(toggle("dstrike"))
                .or(toggle("strike")),
            foreground: None,
            background: None,
        },
        color: child(props, "color").map(|n| hex(n, "val")),
        highlight: child(props, "highlight").map(|n| attr(n, "val").and_then(highlight_color)),
        shading: child(props, "shd").map(shading),
        caps: toggle("caps"),
        small_caps: toggle("smallCaps"),
        hidden: toggle("vanish"),
        raised: child(props, "vertAlign").map(|n| match attr(n, "val") {
            Some("superscript") => Raised::Super,
            Some("subscript") => Raised::Sub,
            _ => Raised::Baseline,
        }),
        turkish: child(props, "lang")
            .and_then(|n| attr(n, "val"))
            .map(|v| v.to_ascii_lowercase().starts_with("tr")),
    }
}

fn para_props(props: Node<'_, '_>) -> ParaProps {
    let mut base = ParagraphStyle {
        alignment: child(props, "jc").and_then(|n| match attr(n, "val")? {
            "left" | "start" => Some(TextAlignment::Left),
            "center" => Some(TextAlignment::Center),
            "right" | "end" => Some(TextAlignment::Right),
            "both" | "distribute" | "thaiDistribute" => Some(TextAlignment::Justify),
            _ => None,
        }),
        ..ParagraphStyle::default()
    };
    if let Some(indent) = child(props, "ind") {
        base.left_indent_pt = twips(indent, "left").or_else(|| twips(indent, "start"));
        base.right_indent_pt = twips(indent, "right").or_else(|| twips(indent, "end"));
        // Only one of the two can be in effect; setting one switches the other off.
        if let Some(hanging) = twips(indent, "hanging") {
            base.hanging_indent_pt = Some(hanging);
            base.first_line_indent_pt = Some(0.0);
        } else if let Some(first) = twips(indent, "firstLine") {
            base.first_line_indent_pt = Some(first);
            base.hanging_indent_pt = Some(0.0);
        }
    }
    if let Some(spacing) = child(props, "spacing") {
        let automatic = |name: &str| attr(spacing, name).is_some_and(is_true).then_some(14.0);
        base.space_before_pt =
            automatic("beforeAutospacing").or_else(|| twips(spacing, "before").map(|v| v.max(0.0)));
        base.space_after_pt =
            automatic("afterAutospacing").or_else(|| twips(spacing, "after").map(|v| v.max(0.0)));
        base.line_spacing = match attr(spacing, "lineRule") {
            Some("exact") => twips(spacing, "line").map(LineSpacing::ExactPt),
            Some("atLeast") => twips(spacing, "line").map(LineSpacing::AtLeastPt),
            _ => attr(spacing, "line")
                .and_then(|v| v.parse::<f64>().ok())
                .filter(|v| v.is_finite())
                .map(|v| LineSpacing::Multiplier((v / 240.0).max(0.5))),
        };
    }
    let tabs = child(props, "tabs")
        .into_iter()
        .flat_map(elements)
        .filter(|n| local(*n) == "tab")
        .filter_map(|n| {
            let position_pt = twips(n, "pos")?;
            let alignment = match attr(n, "val") {
                Some("clear") => return Some((position_pt, None)),
                // Draws a line at the position and does not move the text.
                Some("bar") => return None,
                Some("center") => TabAlignment::Center,
                Some("right" | "end") => TabAlignment::Right,
                Some("decimal") => TabAlignment::Decimal,
                _ => TabAlignment::Left,
            };
            let leader = match attr(n, "leader") {
                Some("dot" | "middleDot") => TabLeader::Dot,
                Some("hyphen" | "underscore" | "heavy") => TabLeader::Dash,
                _ => TabLeader::None,
            };
            Some((
                position_pt,
                Some(TabStop {
                    position_pt,
                    alignment,
                    leader,
                }),
            ))
        })
        .collect();
    let list = child(props, "numPr");
    ParaProps {
        base,
        page_break_before: child(props, "pageBreakBefore").map(is_on),
        keep_next: child(props, "keepNext").map(is_on),
        contextual_spacing: child(props, "contextualSpacing").map(is_on),
        tabs,
        list_id: list
            .and_then(|n| child(n, "numId"))
            .and_then(|n| attr(n, "val"))
            .map(ToString::to_string),
        level: list
            .and_then(|n| child(n, "ilvl"))
            .and_then(|n| level_index(attr(n, "val"))),
        shading: child(props, "shd")
            .map(shading)
            .map(|c| c.filter(|c| *c != Color::WHITE)),
        bordered: child(props, "pBdr").map(|n| elements(n).any(|edge| !is_no_border(edge))),
    }
}

fn level_index(value: Option<&str>) -> Option<usize> {
    value?.parse::<usize>().ok().filter(|index| *index < 9)
}

fn number_format(name: &str) -> Option<NumberFormat> {
    Some(match name {
        "decimal" => NumberFormat::Decimal,
        "decimalZero" => NumberFormat::DecimalZero,
        "upperRoman" => NumberFormat::UpperRoman,
        "lowerRoman" => NumberFormat::LowerRoman,
        "upperLetter" => NumberFormat::UpperLetter,
        "lowerLetter" => NumberFormat::LowerLetter,
        _ => return None,
    })
}

fn list_level(node: Node<'_, '_>, theme: &Theme) -> Option<(usize, Level)> {
    let index = level_index(attr(node, "ilvl"))?;
    let value = |name: &str| child(node, name).and_then(|n| attr(n, "val"));
    let format = value("numFmt").unwrap_or("decimal");
    let known = number_format(format);
    let level = Level {
        start: value("start").and_then(|v| v.parse().ok()).unwrap_or(1),
        format: match format {
            "bullet" => LevelFormat::Bullet,
            "none" => LevelFormat::NoLabel,
            _ => LevelFormat::Number(known.unwrap_or(NumberFormat::Decimal)),
        },
        approximated: known.is_none() && !matches!(format, "bullet" | "none"),
        text: value("lvlText").unwrap_or_default().to_string(),
        restart: value("lvlRestart").and_then(|v| v.parse().ok()),
        legal: child(node, "isLgl").is_some_and(is_on),
        end: match value("suff") {
            Some("space") => LabelEnd::Space,
            Some("nothing") => LabelEnd::Nothing,
            _ => LabelEnd::Tab,
        },
        para: child(node, "pPr").map(para_props).unwrap_or_default(),
        run: child(node, "rPr")
            .map(|p| run_props(p, theme))
            .unwrap_or_default(),
        style: value("pStyle").map(ToString::to_string),
    };
    Some((index, level))
}

fn page_layout(section: Node<'_, '_>, gutter_at_top: bool) -> PageLayout {
    let mut layout = PageLayout::default();
    if let Some(size) = child(section, "pgSz") {
        let positive = |name: &str| twips(size, name).filter(|v| *v > 0.0);
        layout.width_pt = positive("w").unwrap_or(layout.width_pt);
        layout.height_pt = positive("h").unwrap_or(layout.height_pt);
        layout.orientation = if layout.width_pt > layout.height_pt {
            PageOrientation::Landscape
        } else {
            PageOrientation::Portrait
        };
        if attr(size, "orient") == Some("landscape") {
            layout.orientation = PageOrientation::Landscape;
        }
    }
    if let Some(margins) = child(section, "pgMar") {
        // A negative margin only says that a tall header may not push the text down.
        let side = |name: &str, usual: f64| twips(margins, name).map_or(usual, f64::abs);
        let usual = layout.margins;
        layout.margins = PageMargins {
            top_pt: side("top", usual.top_pt),
            right_pt: side("right", usual.right_pt),
            bottom_pt: side("bottom", usual.bottom_pt),
            left_pt: side("left", usual.left_pt),
        };
        let gutter = side("gutter", 0.0);
        if gutter_at_top {
            layout.margins.top_pt += gutter;
        } else {
            layout.margins.left_pt += gutter;
        }
        layout.header_offset_pt = side("header", layout.header_offset_pt);
        layout.footer_offset_pt = side("footer", layout.footer_offset_pt);
    }
    layout
}

fn highlight_color(name: &str) -> Option<Color> {
    let (r, g, b) = match name {
        "black" => (0, 0, 0),
        "blue" => (0, 0, 255),
        "cyan" => (0, 255, 255),
        "green" => (0, 255, 0),
        "magenta" => (255, 0, 255),
        "red" => (255, 0, 0),
        "yellow" => (255, 255, 0),
        "white" => (255, 255, 255),
        "darkBlue" => (0, 0, 128),
        "darkCyan" => (0, 128, 128),
        "darkGreen" => (0, 128, 0),
        "darkMagenta" => (128, 0, 128),
        "darkRed" => (128, 0, 0),
        "darkYellow" => (128, 128, 0),
        "darkGray" => (128, 128, 128),
        "lightGray" => (192, 192, 192),
        _ => return None,
    };
    Some(Color::rgb(r, g, b))
}

fn is_dark(color: Color) -> bool {
    let light =
        0.299 * f64::from(color.r) + 0.587 * f64::from(color.g) + 0.114 * f64::from(color.b);
    light < 96.0
}

/// Writes an equation on one line: `(a+b)/2`, `x²`, `√(x)`, `∑_(i=1)^(n) i`.
fn equation_text(node: Node<'_, '_>) -> String {
    let part = |name: &str| child(node, name).map(equation_text).unwrap_or_default();
    let setting = |name: &str| {
        node.children()
            .find(|n| n.is_element() && local(*n).ends_with("Pr"))
            .and_then(|props| child(props, name))
            .and_then(|n| attr(n, "val"))
    };
    match local(node) {
        "r" => elements(node)
            .filter(|n| local(*n) == "t")
            .map(own_text)
            .collect(),
        "t" => own_text(node),
        "f" => format!("{}/{}", grouped(&part("num")), grouped(&part("den"))),
        "sSup" => format!("{}{}", grouped(&part("e")), raised_text(&part("sup"))),
        "sSub" => format!("{}{}", part("e"), lowered_text(&part("sub"))),
        "sSubSup" => format!(
            "{}{}{}",
            part("e"),
            lowered_text(&part("sub")),
            raised_text(&part("sup"))
        ),
        "sPre" => format!(
            "{}{}{}",
            lowered_text(&part("sub")),
            raised_text(&part("sup")),
            part("e")
        ),
        "rad" => {
            let degree = part("deg");
            let degree = superscript(&degree).unwrap_or_else(|| format!("({degree})"));
            format!("{degree}√({})", part("e"))
        }
        "nary" => format!(
            "{}{}{} {}",
            setting("chr").unwrap_or("∫"),
            limit_text('_', &part("sub")),
            limit_text('^', &part("sup")),
            part("e")
        ),
        "d" => {
            let inner: Vec<String> = elements(node)
                .filter(|n| local(*n) == "e")
                .map(equation_text)
                .collect();
            format!(
                "{}{}{}",
                setting("begChr").unwrap_or("("),
                inner.join(setting("sepChr").unwrap_or("|")),
                setting("endChr").unwrap_or(")")
            )
        }
        "func" => format!("{} {}", part("fName"), part("e")),
        "limLow" => format!("{}{}", part("e"), limit_text('_', &part("lim"))),
        "limUpp" => format!("{}{}", part("e"), limit_text('^', &part("lim"))),
        "acc" => format!("{}{}", part("e"), setting("chr").unwrap_or("\u{0302}")),
        "bar" => format!("{}\u{0305}", part("e")),
        "m" => {
            let rows: Vec<String> = elements(node)
                .filter(|n| local(*n) == "mr")
                .map(|row| {
                    let cells: Vec<String> = elements(row).map(equation_text).collect();
                    cells.join(", ")
                })
                .collect();
            format!("[{}]", rows.join("; "))
        }
        "eqArr" => {
            let lines: Vec<String> = elements(node)
                .filter(|n| local(*n) == "e")
                .map(equation_text)
                .collect();
            lines.join("; ")
        }
        "oMathPara" => {
            let equations: Vec<String> = elements(node)
                .filter(|n| local(*n) == "oMath")
                .map(equation_text)
                .collect();
            equations.join("; ")
        }
        "del" | "moveFrom" => String::new(),
        name if name.ends_with("Pr") => String::new(),
        _ => elements(node).map(equation_text).collect(),
    }
}

/// Brackets around anything longer than one number or word.
fn grouped(text: &str) -> String {
    let text = text.trim();
    let simple = text.chars().all(char::is_alphanumeric)
        || (text.starts_with(['(', '[', '{']) && text.ends_with([')', ']', '}']));
    if simple {
        text.to_string()
    } else {
        format!("({text})")
    }
}

fn raised_text(text: &str) -> String {
    superscript(text).unwrap_or_else(|| limit_text('^', text))
}

fn lowered_text(text: &str) -> String {
    subscript(text).unwrap_or_else(|| limit_text('_', text))
}

fn limit_text(sign: char, text: &str) -> String {
    match text.trim() {
        "" => String::new(),
        text => format!("{sign}{}", grouped(text)),
    }
}

fn decode_xml_text(raw: &[u8], part: &str, limits: &SecurityLimits) -> Result<String> {
    if raw.len() > limits.max_xml_bytes {
        return Err(CoreError::SecurityLimitExceeded(format!(
            "DOCX part '{part}' has {} bytes, more than the limit of {}",
            raw.len(),
            limits.max_xml_bytes
        ))
        .into());
    }
    let wide = |bytes: &[u8], read: fn([u8; 2]) -> u16| {
        let (pairs, rest) = bytes.as_chunks::<2>();
        if !rest.is_empty() {
            return None;
        }
        let units: Vec<u16> = pairs.iter().copied().map(read).collect();
        String::from_utf16(&units).ok()
    };
    let text = match raw {
        [0xFF, 0xFE, rest @ ..] => wide(rest, u16::from_le_bytes),
        [0xFE, 0xFF, rest @ ..] => wide(rest, u16::from_be_bytes),
        [0xEF, 0xBB, 0xBF, rest @ ..] => std::str::from_utf8(rest).ok().map(ToString::to_string),
        _ => std::str::from_utf8(raw).ok().map(ToString::to_string),
    };
    text.ok_or_else(|| ConvertError::InvalidDocx(format!("{part} is not valid UTF-8 or UTF-16")))
}

fn parse_xml<'t>(text: &'t str, part: &str, limits: &SecurityLimits) -> Result<XmlDoc<'t>> {
    let options = ParsingOptions {
        allow_dtd: false,
        nodes_limit: u32::try_from(limits.max_xml_nodes).unwrap_or(u32::MAX),
        ..ParsingOptions::default()
    };
    let xml = XmlDoc::parse_with_options(text, options).map_err(|error| match error {
        roxmltree::Error::NodesLimitReached => {
            ConvertError::from(CoreError::SecurityLimitExceeded(format!(
                "DOCX part '{part}' has more than {} XML nodes",
                limits.max_xml_nodes
            )))
        }
        other => ConvertError::InvalidDocx(format!("XML error in {part}: {other}")),
    })?;
    check_depth(xml.root(), 0, limits.max_xml_depth)?;
    Ok(xml)
}

fn check_depth(node: Node<'_, '_>, depth: usize, max: usize) -> Result<()> {
    if depth > max {
        return Err(CoreError::SecurityLimitExceeded(format!(
            "DOCX XML is nested deeper than {max} levels"
        ))
        .into());
    }
    for child in elements(node) {
        check_depth(child, depth + 1, max)?;
    }
    Ok(())
}

fn elements<'a, 'i: 'a>(node: Node<'a, 'i>) -> impl Iterator<Item = Node<'a, 'i>> {
    node.children().filter(Node::is_element)
}

/// Name without its prefix; empty for anything but an element.
fn local<'a>(node: Node<'a, '_>) -> &'a str {
    if node.is_element() {
        node.tag_name().name()
    } else {
        ""
    }
}

fn child<'a, 'i>(node: Node<'a, 'i>, name: &str) -> Option<Node<'a, 'i>> {
    elements(node).find(|n| local(*n) == name)
}

fn attr<'a>(node: Node<'a, '_>, name: &str) -> Option<&'a str> {
    node.attributes()
        .find(|a| a.name() == name)
        .map(|a| a.value())
}

/// An attribute of the relationship namespace, such as `r:id` next to a plain `id`.
fn attr_r<'a>(node: Node<'a, '_>, name: &str) -> Option<&'a str> {
    node.attributes()
        .find(|a| a.name() == name && a.namespace().is_some_and(|ns| ns.contains("relationships")))
        .map(|a| a.value())
}

fn is_true(value: &str) -> bool {
    matches!(
        value.to_ascii_lowercase().as_str(),
        "1" | "true" | "on" | "t"
    )
}

/// `<w:b/>` means on; only an explicit "off" switches it off.
fn is_on(node: Node<'_, '_>) -> bool {
    !attr(node, "val")
        .is_some_and(|v| matches!(v.to_ascii_lowercase().as_str(), "0" | "false" | "off" | "f"))
}

/// A length in points, written in twentieths of a point or with a unit.
fn twips(node: Node<'_, '_>, name: &str) -> Option<f64> {
    let value = attr(node, name)?.trim();
    match value.parse::<f64>() {
        Ok(number) if number.is_finite() => Some(number / 20.0),
        Ok(_) => None,
        Err(_) => length_pt(value),
    }
}

/// `12pt`, `2.5cm`, `1in` in points.
fn length_pt(value: &str) -> Option<f64> {
    const UNITS: [(&str, f64); 7] = [
        ("pt", 1.0),
        ("in", 72.0),
        ("cm", 72.0 / 2.54),
        ("mm", 72.0 / 25.4),
        ("px", 0.75),
        ("pc", 12.0),
        ("pi", 12.0),
    ];
    UNITS.iter().find_map(|(unit, points)| {
        value
            .strip_suffix(unit)?
            .trim()
            .parse::<f64>()
            .ok()
            .map(|v| v * points)
            .filter(|v| v.is_finite())
    })
}

fn own_text(node: Node<'_, '_>) -> String {
    node.children()
        .filter(Node::is_text)
        .filter_map(|n| n.text())
        .collect()
}

fn is_text(node: Node<'_, '_>) -> bool {
    local(node) == "t"
}

/// Elements that mark a position or hold settings and never show anything themselves.
fn is_silent(name: &str) -> bool {
    matches!(
        name,
        "pPr"
            | "rPr"
            | "tcPr"
            | "trPr"
            | "tblPr"
            | "tblPrEx"
            | "tblGrid"
            | "sectPr"
            | "sdtPr"
            | "sdtEndPr"
            | "customXmlPr"
            | "smartTagPr"
            | "fldData"
            | "proofErr"
            | "lastRenderedPageBreak"
            | "annotationRef"
            | "separator"
            | "continuationSeparator"
    ) || [
        "bookmark",
        "commentRange",
        "perm",
        "moveFromRange",
        "moveToRange",
        "customXmlIns",
        "customXmlDel",
        "customXmlMove",
        "customXmlConflict",
    ]
    .iter()
    .any(|prefix| name.starts_with(prefix))
}

/// The one branch of an alternative that is shown.
///
/// The first branch is the richer one. The older one is better only when the first has neither text
/// nor a picture (a chart, for example) and the older one has a picture of it.
fn select_branch<'a, 'i>(alternative: Node<'a, 'i>) -> Option<Node<'a, 'i>> {
    let filled = |name: &str| {
        elements(alternative).find(|n| local(*n) == name && elements(*n).next().is_some())
    };
    let has_picture = |node: Node<'_, '_>| {
        node.descendants().any(|n| match local(n) {
            "blip" => attr_r(n, "embed").is_some(),
            "imagedata" => attr_r(n, "id").is_some(),
            _ => false,
        })
    };
    let has_text = |node: Node<'_, '_>| {
        node.descendants()
            .any(|n| is_text(n) && !own_text(n).trim().is_empty())
    };
    match (filled("Choice"), filled("Fallback")) {
        (Some(choice), Some(fallback))
            if !has_text(choice) && !has_picture(choice) && has_picture(fallback) =>
        {
            Some(fallback)
        }
        (choice, fallback) => choice.or(fallback),
    }
}

/// Everything a reader sees below `node`: one branch of each alternative, nothing that a tracked
/// change deleted. Text boxes appear as one node unless `inside_boxes` is set.
fn visible_descendants<'a, 'i>(node: Node<'a, 'i>, inside_boxes: bool) -> Vec<Node<'a, 'i>> {
    let mut found = Vec::new();
    let mut open = vec![node];
    while let Some(next) = open.pop() {
        let before = open.len();
        match local(next) {
            "AlternateContent" => {
                if let Some(branch) = select_branch(next) {
                    open.push(branch);
                }
                continue;
            }
            "shapetype" | "del" | "moveFrom" => continue,
            "txbxContent" if !inside_boxes => {}
            _ => {
                open.extend(elements(next));
                open[before..].reverse();
            }
        }
        if next != node {
            found.push(next);
        }
    }
    found
}

fn percent_decode(text: &str) -> String {
    let mut out = Vec::with_capacity(text.len());
    let mut rest = text.as_bytes();
    while let [first, tail @ ..] = rest {
        let escaped = (*first == b'%')
            .then(|| tail.get(..2))
            .flatten()
            .and_then(|hex| std::str::from_utf8(hex).ok())
            .and_then(|hex| u8::from_str_radix(hex, 16).ok());
        match escaped {
            Some(byte) => {
                out.push(byte);
                rest = &tail[2..];
            }
            None => {
                out.push(*first);
                rest = tail;
            }
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}
