//! RTF 1.9.1 reader built on an iterative tokenizer: group state lives on an explicit, depth-capped
//! stack, so hostile nesting cannot exhaust the call stack.
//!
//! Text goes into a stack of "flows" (body, header, footnote, text box, list marker). Every flow owns
//! its paragraphs and its open tables, which keeps nested destinations from leaking into each other.

use std::collections::{HashMap, HashSet};
use std::io::Cursor;
use std::mem;
use std::rc::Rc;

use encoding_rs::Encoding;
use image::ImageDecoder;
use image::metadata::Orientation;
use sha2::{Digest, Sha256};
use udfora_core::{
    CoreError, Diagnostic, DiagnosticCategory, DiagnosticCollector, DiagnosticSeverity,
    SecurityLimits, SourceFormat,
};
use udfora_document::{
    Block, BorderEdge, BorderStyle, CellBorders, CellPadding, Color, ColumnWidth, Document,
    FieldElement, HeaderFooterKind, HeaderFooterSection, Hyperlink, ImageAnchor, ImageElement,
    ImageResource, Inline, LineSpacing, ListItem, ListKind, PageLayout, PageMargins,
    PageOrientation, Paragraph, ParagraphStyle, StyleDefinition, TabAlignment, TabLeader, TabStop,
    Table, TableCell, TableRow, TextAlignment, TextRun, TextStyle, UnsupportedElement,
    VerticalAlign,
};

use crate::error::{ConvertError, Result};

const TWIPS_PER_POINT: f64 = 20.0;
/// Word's largest page side (22 inches). Every measurement is clamped to this range.
const MAX_TWIPS: i32 = 31_680;
const MAX_UNICODE_FALLBACK: i32 = 64;
const MAX_TAB_STOPS: usize = 64;
const MAX_LABEL_CHARS: usize = 128;
const MAX_CAPTURED_CHARS: usize = 16 * 1024;
const MAX_TABLE_DEPTH: usize = 30;
/// Column edges closer than this (0.75 pt) are the same edge; Word writes such jitter between rows.
const COLUMN_SNAP_TWIPS: i32 = 15;
/// Outer table edges closer than this (6 pt) are aligned, so jitter does not create sliver columns.
const OUTER_EDGE_SNAP_TWIPS: i32 = 120;
const FALLBACK_CELL_TWIPS: i32 = 1_440;
const LANG_TURKISH: i32 = 1055;
const LANG_AZERI_LATIN: i32 = 1068;

/// A diagnostic this reader can raise. Repeated occurrences are merged into one entry with a count.
struct Notice {
    code: &'static str,
    severity: DiagnosticSeverity,
    category: DiagnosticCategory,
    en: &'static str,
    tr: &'static str,
}

macro_rules! notices {
    ($($name:ident = $code:literal, $severity:ident, $category:ident, $en:literal, $tr:literal;)*) => {
        $(const $name: Notice = Notice {
            code: $code,
            severity: DiagnosticSeverity::$severity,
            category: DiagnosticCategory::$category,
            en: $en,
            tr: $tr,
        };)*
    };
}

notices! {
    TRUNCATED = "rtf.truncated", Error, Fidelity,
        "The RTF file ends before all of its groups are closed. The end of the document may be missing.",
        "RTF dosyası, açık grupları kapanmadan bitiyor. Belgenin sonu eksik olabilir.";
    TRAILING_CONTENT = "rtf.content_after_end", Error, Fidelity,
        "There is more RTF content after the end of the document. It was not converted.",
        "Belgenin bittiği yerden sonra başka RTF içeriği var. Bu bölüm dönüştürülmedi.";
    TRAILING_DATA = "rtf.trailing_data_ignored", Warning, Structure,
        "Extra data after the end of the RTF document was ignored.",
        "RTF belgesinin sonundan sonraki fazladan veri dikkate alınmadı.";
    UNDECODABLE = "rtf.undecodable_text", Error, Fidelity,
        "Some characters are damaged or have no meaning in the file's code page and were replaced with U+FFFD.",
        "Bazı karakterler bozuk ya da dosyanın kod sayfasında karşılığı yok; yerlerine U+FFFD konuldu.";
    UNICODE_HALF_MISSING = "rtf.unicode_text_missing", Error, Fidelity,
        "A piece of text is stored without its Unicode version and could not be read.",
        "Bir metin parçasının Unicode hâli dosyada yok; bu parça okunamadı.";
    UNSUPPORTED_CODEPAGE = "rtf.unsupported_codepage", Error, Fidelity,
        "Some text uses a code page that Udfora cannot read. Its letters were replaced with U+FFFD.",
        "Bazı metinler Udfora'nın okuyamadığı bir kod sayfasında. Bu harflerin yerine U+FFFD konuldu.";
    TURKISH_CODEPAGE_ASSUMED = "rtf.turkish_codepage_assumed", Warning, Fidelity,
        "A font says its text is Western European, but the document is Turkish. The letters were read as Turkish (windows-1254); check ğ, ı, İ, ş and Ş.",
        "Bir yazı tipi metnin Batı Avrupa kodlamasında olduğunu söylüyor, ancak belge Türkçe. Harfler Türkçe (windows-1254) okundu; ğ, ı, İ, ş ve Ş harflerini kontrol edin.";
    WESTERN_LETTERS = "rtf.western_letters_suspicious", Warning, Fidelity,
        "The file declares Western European text and contains ð, ý or þ. In a Turkish document these usually stand for ğ, ı and ş; check the text.",
        "Dosya, metnin Batı Avrupa kodlamasında olduğunu belirtiyor ve ð, ý ya da þ içeriyor. Türkçe bir belgede bunlar genellikle ğ, ı ve ş yerine geçer; metni kontrol edin.";
    SYMBOL_UNMAPPED = "rtf.symbol_unmapped", Error, Fidelity,
        "A character from a symbol font has no known Unicode equivalent, so its appearance is lost.",
        "Sembol yazı tipindeki bir karakterin bilinen bir Unicode karşılığı yok; görünümü korunamadı.";
    BULLET_SUBSTITUTED = "rtf.bullet_substituted", Warning, Fidelity,
        "A list bullet from a symbol font was replaced with a plain round bullet.",
        "Sembol yazı tipindeki bir liste imi, düz yuvarlak imle değiştirildi.";
    HIDDEN_TEXT = "rtf.hidden_text_omitted", Warning, Fidelity,
        "Text marked as hidden in the RTF file was left out.",
        "RTF dosyasında gizli olarak işaretlenmiş metin çıktıya alınmadı.";
    DELETED_TEXT = "rtf.tracked_deletion_omitted", Warning, Fidelity,
        "Text deleted with Track Changes was left out.",
        "Değişiklik izlemede silinmiş görünen metin çıktıya alınmadı.";
    SKIPPED_TEXT = "rtf.skipped_text", Error, Fidelity,
        "A marker in the middle of a text tells readers to skip the rest, so some text is missing from the output.",
        "Metnin ortasındaki bir işaret, okuyuculara devamını atlamasını söylüyor; bu yüzden bazı metinler çıktıda yok.";
    INSERTED_TEXT = "rtf.tracked_insertion_accepted", Warning, Fidelity,
        "Text added with Track Changes was included as normal text.",
        "Değişiklik izlemede eklenen metin, normal metin olarak alındı.";
    RAISED_AS_UNICODE = "rtf.superscript_as_unicode", Info, Compatibility,
        "UDF has no superscript or subscript. Raised and lowered digits were written with the matching Unicode characters (for example 10³).",
        "UDF'de üst simge ve alt simge yok. Bu konumdaki rakamlar, karşılık gelen Unicode karakterleriyle yazıldı (örneğin 10³).";
    RAISED_FLATTENED = "rtf.superscript_flattened", Warning, Fidelity,
        "UDF has no superscript or subscript. Some raised or lowered text is now on the normal line; check that its meaning did not change.",
        "UDF'de üst simge ve alt simge yok. Bazı üst ya da alt simgeler normal satıra indi; anlamın değişmediğini kontrol edin.";
    TEXT_EFFECTS = "rtf.text_effect_ignored", Warning, Fidelity,
        "Text effects such as small caps, outline, shadow or changed letter spacing were not carried over.",
        "Küçük büyük harf, dış çizgi, gölge ve harf aralığı gibi metin efektleri aktarılmadı.";
    PARAGRAPH_DECORATION = "rtf.paragraph_decoration_ignored", Warning, Fidelity,
        "Paragraph borders and shading were not carried over because UDF cannot store them.",
        "UDF'de karşılığı olmadığı için paragraf kenarlıkları ve gölgelendirmesi aktarılmadı.";
    POSITION_IGNORED = "rtf.position_ignored", Warning, Fidelity,
        "A paragraph or table placed at a fixed position on the page was moved into the normal text flow.",
        "Sayfada sabit bir konuma yerleştirilmiş paragraf ya da tablo, normal metin akışına alındı.";
    COLUMNS_FLATTENED = "rtf.columns_flattened", Warning, Fidelity,
        "Newspaper-style columns were converted to a single column.",
        "Gazete tipi sütunlar tek sütuna dönüştürüldü.";
    SECTION_MARGINS = "rtf.section_margins_ignored", Warning, Fidelity,
        "A section on the same page uses different margins. UDF has one margin setting for the whole document.",
        "Aynı sayfadaki bir bölüm farklı kenar boşlukları kullanıyor. UDF'de tüm belge için tek kenar boşluğu ayarı var.";
    PAGE_SIZE_ASSUMED = "rtf.page_size_assumed", Info, Compatibility,
        "The RTF file does not state a page size; A4 was used.",
        "RTF dosyası sayfa boyutu belirtmiyor; A4 kullanıldı.";
    PAGE_REPAIRED = "rtf.page_geometry_repaired", Warning, Fidelity,
        "The page size or margins in the RTF file are not usable; standard A4 values were used.",
        "RTF dosyasındaki sayfa boyutu ya da kenar boşlukları kullanılamıyor; standart A4 değerleri kullanıldı.";
    HEADER_VARIANTS = "rtf.header_variants", Warning, Compatibility,
        "The document uses different headers or footers for some pages or sections. All of them were kept, but UDF cannot assign them to those pages.",
        "Belgede bazı sayfa ya da bölümler için farklı üstbilgi veya altbilgi var. Hepsi korundu, ancak UDF bunları ilgili sayfalara atayamaz.";
    HEADER_INACTIVE = "rtf.header_inactive_omitted", Info, Compatibility,
        "The file contains a header or footer that is switched off and not shown in the source document. It was left out.",
        "Dosyada kapalı durumda olan ve kaynak belgede görünmeyen bir üstbilgi ya da altbilgi var. Çıktıya alınmadı.";
    HEADER_PAGE_NUMBER = "rtf.header_page_number", Warning, Fidelity,
        "The header contains an automatic page number. UYAP only numbers pages in the footer, so the number is missing from the header.",
        "Üstbilgide otomatik sayfa numarası var. UYAP yalnızca altbilgide sayfa numarası gösterir; bu yüzden numara üstbilgide yer almıyor.";
    NOTES_APPENDED = "rtf.notes_appended", Warning, Fidelity,
        "Footnotes and endnotes were placed at the end of the document because UDF has no footnotes.",
        "UDF'de dipnot bulunmadığı için dipnotlar ve sonnotlar belgenin sonuna eklendi.";
    COMMENTS_OMITTED = "rtf.comments_omitted", Warning, Fidelity,
        "Reviewer comments were left out.",
        "Gözden geçirenlerin yorumları çıktıya alınmadı.";
    TEXT_BOX = "rtf.textbox_flattened", Warning, Fidelity,
        "The text of a text box was placed after the paragraph it belongs to because UDF has no text boxes.",
        "UDF'de metin kutusu bulunmadığı için kutudaki metin, bağlı olduğu paragrafın arkasına yerleştirildi.";
    LINE_OR_BOX = "rtf.decorative_shape_ignored", Warning, Fidelity,
        "A drawn line, empty box or shape outline was not carried over.",
        "Çizilmiş bir çizgi, boş kutu ya da şekil çerçevesi aktarılmadı.";
    PAGE_BACKGROUND = "rtf.page_background_ignored", Warning, Fidelity,
        "The page background was not carried over.",
        "Sayfa arka planı aktarılmadı.";
    DRAWING = "rtf.drawing_unsupported", Error, Fidelity,
        "A drawing in the document cannot be converted and is missing from the output.",
        "Belgedeki bir çizim dönüştürülemiyor ve çıktıda yer almıyor.";
    SHAPE_ROTATION = "rtf.shape_rotation_ignored", Warning, Fidelity,
        "A rotated picture was placed without its rotation.",
        "Döndürülmüş bir resim, döndürülmeden yerleştirildi.";
    OBJECT_NOT_OPENED = "rtf.embedded_object_not_opened", Warning, Security,
        "An embedded object was not opened. Only the preview stored in the file was used.",
        "Gömülü bir nesne açılmadı. Yalnızca dosyada kayıtlı önizlemesi kullanıldı.";
    OBJECT_WITHOUT_PREVIEW = "rtf.object_without_preview", Error, Fidelity,
        "An embedded object has no preview in the file, so its content is missing from the output.",
        "Gömülü bir nesnenin dosyada önizlemesi yok; içeriği çıktıda yer almıyor.";
    EQUATION_AS_IMAGE = "rtf.equation_as_image", Warning, Fidelity,
        "An equation was added as a picture and can no longer be edited.",
        "Bir denklem resim olarak eklendi; artık düzenlenemez.";
    EQUATION_LOST = "rtf.equation_unsupported", Error, Fidelity,
        "An equation has no picture in the file and is missing from the output.",
        "Bir denklemin dosyada resmi yok; çıktıda yer almıyor.";
    IMAGE_FORMAT = "rtf.image_format_unsupported", Error, Fidelity,
        "A picture is stored as EMF, WMF, PICT or another format that Udfora cannot read. It is missing from the output.",
        "Bir resim EMF, WMF, PICT ya da Udfora'nın okuyamadığı başka bir biçimde kayıtlı. Çıktıda yer almıyor.";
    IMAGE_DAMAGED = "rtf.image_decode_failed", Error, Fidelity,
        "A picture is damaged or incomplete and is missing from the output.",
        "Bir resim bozuk ya da eksik; çıktıda yer almıyor.";
    EXTERNAL_BLOCKED = "security.external_resource_blocked", Warning, Security,
        "The document refers to a file or address outside itself. It was not opened or downloaded.",
        "Belge, kendi dışındaki bir dosyaya ya da adrese başvuruyor. Bu kaynak açılmadı ve indirilmedi.";
    FIELD_EMPTY = "rtf.field_without_result", Error, Fidelity,
        "A field has no stored result, so what it shows in the source program is missing from the output.",
        "Bir alanın dosyada kayıtlı sonucu yok; kaynak programda gösterdiği içerik çıktıda yer almıyor.";
    FIELD_FROZEN = "rtf.field_frozen", Info, Compatibility,
        "Automatic fields were written as fixed text with the value stored in the file.",
        "Otomatik alanlar, dosyada kayıtlı değerleriyle sabit metin olarak yazıldı.";
    PAGE_FIELD_FROZEN = "rtf.page_reference_frozen", Warning, Fidelity,
        "Page counts and page references were written as fixed text. They can be wrong if the pages break differently in UYAP.",
        "Sayfa sayıları ve sayfa başvuruları sabit metin olarak yazıldı. UYAP'ta sayfalar farklı bölünürse bu sayılar yanlış kalabilir.";
    LIST_AS_TEXT = "rtf.list_numbers_as_text", Info, Compatibility,
        "Some list numbers and bullets were written as normal text so that they stay exactly as in the source.",
        "Bazı liste numaraları ve imleri, kaynaktakiyle aynı kalmaları için normal metin olarak yazıldı.";
    LIST_NUMBER_MISSING = "rtf.list_number_missing", Error, Fidelity,
        "The file does not store the visible number of a list item, so the numbering can differ from the source.",
        "Dosyada bir liste öğesinin görünen numarası kayıtlı değil; numaralandırma kaynaktan farklı olabilir.";
    TABLE_REPAIRED = "rtf.table_repaired", Warning, Fidelity,
        "A table has missing or contradictory row or column information. Its text was kept; check the layout.",
        "Bir tablonun satır ya da sütun bilgisi eksik veya çelişkili. Metni korundu; düzenini kontrol edin.";
    TABLE_ALIGNMENT = "rtf.table_alignment_ignored", Warning, Fidelity,
        "A centered or right-aligned table starts at the left margin.",
        "Ortalanmış ya da sağa hizalı bir tablo sol kenardan başlıyor.";
    CELL_ROTATION = "rtf.cell_text_rotation_ignored", Warning, Fidelity,
        "Rotated text in a table cell was written horizontally.",
        "Tablo hücresindeki döndürülmüş metin yatay yazıldı.";
    TRACKED_CHANGES_RENDERED = "rtf.tracked_changes_rendered", Warning, Fidelity,
        "The document contains tracked changes. The page images can show deleted and inserted text with revision marks.",
        "Belgede izlenen değişiklikler var. Sayfa görüntülerinde silinen ve eklenen metin düzeltme işaretleriyle görünebilir.";
}

pub fn parse_rtf_bytes(
    bytes: &[u8],
    limits: &SecurityLimits,
    diagnostics: &mut DiagnosticCollector,
) -> Result<Document> {
    let mut parser = RtfParser::new(rtf_payload(bytes, limits)?, limits);
    parser.run()?;
    let document = parser.finish()?;
    parser.notes.emit(diagnostics);
    Ok(document)
}

/// Returns the bytes from the opening `{\rtf` on.
fn rtf_payload<'a>(bytes: &'a [u8], limits: &SecurityLimits) -> Result<&'a [u8]> {
    if bytes.len() as u64 > limits.max_compressed_bytes {
        return Err(limit("RTF input is larger than the configured maximum"));
    }
    let mut data = bytes.strip_prefix(&[0xEF, 0xBB, 0xBF]).unwrap_or(bytes);
    while let [first, rest @ ..] = data
        && first.is_ascii_whitespace()
    {
        data = rest;
    }
    if !data.starts_with(b"{\\rtf") {
        return Err(ConvertError::InvalidDocument(
            "the file does not start with an RTF header".to_string(),
        ));
    }
    Ok(data)
}

fn limit(what: &str) -> ConvertError {
    CoreError::SecurityLimitExceeded(what.to_string()).into()
}

#[derive(Default)]
struct Notes {
    entries: Vec<(&'static Notice, String, usize)>,
}

impl Notes {
    fn add(&mut self, notice: &'static Notice, location: impl FnOnce() -> String) {
        match self
            .entries
            .iter_mut()
            .find(|(known, ..)| known.code == notice.code)
        {
            Some((.., count)) => *count = count.saturating_add(1),
            None => self.entries.push((notice, location(), 1)),
        }
    }

    fn emit(&self, diagnostics: &mut DiagnosticCollector) {
        for (notice, location, count) in &self.entries {
            let (mut en, mut tr) = (notice.en.to_string(), notice.tr.to_string());
            if *count > 1 {
                en.push_str(&format!(" ({count} places)"));
                tr.push_str(&format!(" ({count} yerde)"));
            }
            diagnostics.push(Diagnostic::new(
                notice.code,
                notice.severity,
                notice.category,
                location.clone(),
                en,
                tr,
            ));
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Token<'a> {
    Open,
    Close,
    Word(&'a [u8], Option<i32>),
    Symbol(u8),
    Hex(u8),
    BadHex,
    Text(&'a [u8]),
    Binary(&'a [u8]),
}

struct Tokenizer<'a> {
    data: &'a [u8],
    pos: usize,
}

impl<'a> Tokenizer<'a> {
    fn new(data: &'a [u8]) -> Self {
        Self { data, pos: 0 }
    }

    fn next_token(&mut self) -> Result<Option<Token<'a>>> {
        let data = self.data;
        while matches!(data.get(self.pos), Some(b'\r' | b'\n')) {
            self.pos += 1;
        }
        let Some(&byte) = data.get(self.pos) else {
            return Ok(None);
        };
        let start = self.pos;
        self.pos += 1;
        match byte {
            b'{' => Ok(Some(Token::Open)),
            b'}' => Ok(Some(Token::Close)),
            b'\\' => self.control(),
            _ => {
                while let Some(&next) = data.get(self.pos)
                    && !matches!(next, b'\\' | b'{' | b'}' | b'\r' | b'\n')
                {
                    self.pos += 1;
                }
                Ok(Some(Token::Text(&data[start..self.pos])))
            }
        }
    }

    fn control(&mut self) -> Result<Option<Token<'a>>> {
        let data = self.data;
        let Some(&byte) = data.get(self.pos) else {
            return Ok(None);
        };
        if !byte.is_ascii_alphabetic() {
            self.pos += 1;
            return Ok(Some(match byte {
                b'\'' => match (
                    data.get(self.pos).and_then(|b| hex_value(*b)),
                    data.get(self.pos + 1).and_then(|b| hex_value(*b)),
                ) {
                    (Some(high), Some(low)) => {
                        self.pos += 2;
                        Token::Hex(high << 4 | low)
                    }
                    _ => Token::BadHex,
                },
                b'\r' => {
                    if data.get(self.pos) == Some(&b'\n') {
                        self.pos += 1;
                    }
                    Token::Symbol(b'\n')
                }
                other => Token::Symbol(other),
            }));
        }

        let start = self.pos;
        while data.get(self.pos).is_some_and(u8::is_ascii_alphabetic) {
            self.pos += 1;
        }
        let name = &data[start..self.pos];

        let negative = data.get(self.pos) == Some(&b'-')
            && data.get(self.pos + 1).is_some_and(u8::is_ascii_digit);
        let digits_start = self.pos + usize::from(negative);
        let mut digits_end = digits_start;
        let mut value = 0i64;
        while let Some(digit) = data.get(digits_end).filter(|b| b.is_ascii_digit()) {
            value = (value * 10 + i64::from(digit - b'0')).min(i64::from(i32::MAX));
            digits_end += 1;
        }
        let mut param = None;
        if digits_end > digits_start {
            param = i32::try_from(if negative { -value } else { value }).ok();
            self.pos = digits_end;
        }
        if data.get(self.pos) == Some(&b' ') {
            self.pos += 1;
        }

        if name == b"bin" {
            let len = usize::try_from(param.unwrap_or(0)).unwrap_or(0);
            let end = self
                .pos
                .checked_add(len)
                .filter(|end| *end <= data.len())
                .ok_or_else(|| {
                    ConvertError::InvalidDocument(
                        "an RTF binary block is longer than the file".to_string(),
                    )
                })?;
            let payload = &data[self.pos..end];
            self.pos = end;
            return Ok(Some(Token::Binary(payload)));
        }
        Ok(Some(Token::Word(name, param)))
    }
}

fn hex_value(byte: u8) -> Option<u8> {
    char::from(byte)
        .to_digit(16)
        .and_then(|digit| u8::try_from(digit).ok())
}

/// Maps a Windows code page number to a decoder. DOS and some Mac code pages have none.
fn encoding_for_codepage(codepage: i32) -> Option<&'static Encoding> {
    Some(match codepage {
        1252 | 20127 | 28591 => encoding_rs::WINDOWS_1252,
        1254 | 28599 => encoding_rs::WINDOWS_1254,
        874 => encoding_rs::WINDOWS_874,
        866 => encoding_rs::IBM866,
        932 => encoding_rs::SHIFT_JIS,
        936 => encoding_rs::GBK,
        54936 => encoding_rs::GB18030,
        949 => encoding_rs::EUC_KR,
        950 => encoding_rs::BIG5,
        1250 => encoding_rs::WINDOWS_1250,
        1251 => encoding_rs::WINDOWS_1251,
        1253 => encoding_rs::WINDOWS_1253,
        1255 => encoding_rs::WINDOWS_1255,
        1256 => encoding_rs::WINDOWS_1256,
        1257 => encoding_rs::WINDOWS_1257,
        1258 => encoding_rs::WINDOWS_1258,
        10000 => encoding_rs::MACINTOSH,
        10007 => encoding_rs::X_MAC_CYRILLIC,
        20866 => encoding_rs::KOI8_R,
        21866 => encoding_rs::KOI8_U,
        28592 => encoding_rs::ISO_8859_2,
        28595 => encoding_rs::ISO_8859_5,
        28597 => encoding_rs::ISO_8859_7,
        65001 => encoding_rs::UTF_8,
        _ => return None,
    })
}

fn codepage_for_charset(charset: i32) -> Option<i32> {
    Some(match charset {
        0 => 1252,
        77 => 10000,
        128 => 932,
        129 => 949,
        130 => 1361,
        134 => 936,
        136 => 950,
        161 => 1253,
        162 => 1254,
        163 => 1258,
        177 => 1255,
        178 => 1256,
        186 => 1257,
        204 => 1251,
        222 => 874,
        238 => 1250,
        254 => 437,
        255 => 850,
        _ => return None,
    })
}

/// The six bytes that differ between windows-1252 (Ð Ý Þ ð ý þ) and windows-1254 (Ğ İ Ş ğ ı ş).
fn has_turkish_only_byte(bytes: &[u8]) -> bool {
    bytes
        .iter()
        .any(|b| matches!(b, 0xD0 | 0xDD | 0xDE | 0xF0 | 0xFD | 0xFE))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
enum FontKind {
    #[default]
    Text,
    Symbol,
    Wingdings,
    Wingdings2,
    OtherSymbol,
}

#[derive(Debug, Clone, Default)]
struct Font {
    family: Option<String>,
    charset: Option<i32>,
    codepage: Option<i32>,
    kind: FontKind,
}

impl Font {
    fn finished(mut self, raw_name: &str) -> Self {
        let name = clean_label(raw_name.trim().trim_end_matches(';'));
        self.kind = font_kind(&name, self.charset);
        // Windows lists script variants such as "Arial TUR"; the installed family is "Arial".
        const SCRIPT_SUFFIXES: [&str; 6] =
            [" tur", " ce", " cyr", " greek", " baltic", " (turkish)"];
        let lower = name.to_ascii_lowercase();
        let base = SCRIPT_SUFFIXES
            .iter()
            .find(|suffix| lower.ends_with(*suffix) && name.len() > suffix.len())
            .map_or(name.as_str(), |suffix| &name[..name.len() - suffix.len()]);
        self.family = (!base.is_empty()).then(|| base.to_string());
        self
    }
}

fn font_kind(name: &str, charset: Option<i32>) -> FontKind {
    let lower = name.to_ascii_lowercase();
    if lower == "symbol" || lower.starts_with("symbol ") {
        FontKind::Symbol
    } else if lower == "wingdings" {
        FontKind::Wingdings
    } else if lower == "wingdings 2" {
        FontKind::Wingdings2
    } else if charset == Some(2) || lower == "wingdings 3" || lower == "webdings" {
        FontKind::OtherSymbol
    } else {
        FontKind::Text
    }
}

const SYMBOL_LOW: &str = " !∀#∃%&∋()∗+,−./0123456789:;<=>?≅ΑΒΧΔΕΦΓΗΙϑΚΛΜΝΟΠΘΡΣΤΥςΩΞΨΖ[∴]⊥_‾αβχδεφγηιϕκλμνοπθρστυϖωξψζ{|}∼";
const SYMBOL_HIGH: &str = "€ϒ′≤⁄∞ƒ♣♦♥♠↔←↑→↓°±″≥×∝∂•÷≠≡≈…⏐⎯↵ℵℑℜ℘⊗⊕∅∩∪⊃⊇⊄⊂⊆∈∉∠∇®©™∏√⋅¬∧∨⇔⇐⇑⇒⇓◊〈®©™∑⎛⎜⎝⎡⎢⎣⎧⎨⎩⎪\u{FFFD}〉∫⌠⎮⌡⎞⎟⎠⎤⎥⎦⎫⎬⎭";

/// Unicode equivalent of one byte in a symbol font, or `None` when there is no safe equivalent.
fn symbol_char(kind: FontKind, byte: u8) -> Option<char> {
    if byte == b' ' {
        return Some(' ');
    }
    match kind {
        FontKind::Symbol => match byte {
            0x20..=0x7E => SYMBOL_LOW.chars().nth(usize::from(byte - 0x20)),
            0xA0..=0xFE => SYMBOL_HIGH.chars().nth(usize::from(byte - 0xA0)),
            _ => None,
        }
        .filter(|ch| *ch != char::REPLACEMENT_CHARACTER),
        FontKind::Wingdings => Some(match byte {
            0x22 => '✂',
            0x28 => '☎',
            0x2A => '✉',
            0x36 => '⌛',
            0x3F => '✍',
            0x41 => '✌',
            0x45 => '☜',
            0x46 => '☞',
            0x47 => '☝',
            0x48 => '☟',
            0x4A => '☺',
            0x4C => '☹',
            0x4E => '☠',
            0x52 => '☼',
            0x6A | 0x6B => '&',
            0x6C => '●',
            0x6E => '■',
            0x6F => '□',
            0x71 => '❑',
            0x72 => '❒',
            0x75 => '◆',
            0x76 => '❖',
            0x80 => '⓪',
            0x81..=0x8A => char::from_u32(0x2460 + u32::from(byte - 0x81))?,
            0x8C..=0x95 => char::from_u32(0x2776 + u32::from(byte - 0x8C))?,
            0x9E => '·',
            0x9F => '•',
            0xA1 => '○',
            0xA7 => '▪',
            0xA8 => '☐',
            0xAB => '★',
            0xD8 => '➢',
            0xDF => '←',
            0xE0 => '→',
            0xE1 => '↑',
            0xE2 => '↓',
            0xE8 => '➔',
            0xEF => '⇦',
            0xF0 => '⇨',
            0xF1 => '⇧',
            0xF2 => '⇩',
            0xFB => '✗',
            0xFC => '✓',
            0xFD => '☒',
            0xFE => '☑',
            _ => return None,
        }),
        FontKind::Wingdings2 => Some(match byte {
            0x4F => '✗',
            0x50 => '✓',
            0x51 | 0x53 | 0x54 => '☒',
            0x52 => '☑',
            0xA3 => '☐',
            _ => return None,
        }),
        FontKind::Text | FontKind::OtherSymbol => None,
    }
}

/// Keeps names taken from the file usable as XML attribute values.
fn clean_label(raw: &str) -> String {
    raw.chars()
        .filter(|ch| !ch.is_control() && !matches!(*ch as u32, 0xFFFC..))
        .take(MAX_LABEL_CHARS)
        .collect::<String>()
        .trim()
        .to_string()
}

fn push_capped(buffer: &mut String, text: &str) {
    if buffer.len() < MAX_CAPTURED_CHARS {
        buffer.push_str(text);
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
enum Vertical {
    #[default]
    Baseline,
    Raised,
    Lowered,
}

#[derive(Debug, Clone, Copy, PartialEq, Default)]
struct CharProps {
    font: i32,
    half_points: i32,
    bold: bool,
    italic: bool,
    underline: bool,
    strike: bool,
    caps: bool,
    hidden: bool,
    deleted: bool,
    inserted: bool,
    vertical: Vertical,
    color: usize,
    fill: usize,
    highlight: usize,
    lang: i32,
    link: Option<usize>,
}

#[derive(Debug, Clone, PartialEq)]
struct ParaProps {
    alignment: Option<TextAlignment>,
    left: i32,
    right: i32,
    first_line: i32,
    before: i32,
    after: i32,
    line: i32,
    line_is_multiple: bool,
    page_break_before: bool,
    keep_with_next: bool,
    table_depth: usize,
    list: i32,
    list_level: u8,
    legacy_numbered: bool,
    tabs: Vec<TabStop>,
    next_tab_alignment: TabAlignment,
    next_tab_leader: TabLeader,
}

impl Default for ParaProps {
    fn default() -> Self {
        Self {
            alignment: None,
            left: 0,
            right: 0,
            first_line: 0,
            before: 0,
            after: 0,
            line: 0,
            line_is_multiple: false,
            page_break_before: false,
            keep_with_next: false,
            table_depth: 0,
            list: 0,
            list_level: 0,
            legacy_numbered: false,
            tabs: Vec::new(),
            next_tab_alignment: TabAlignment::Left,
            next_tab_leader: TabLeader::None,
        }
    }
}

impl ParaProps {
    fn style(&self) -> ParagraphStyle {
        let length = |twips: i32| (twips != 0).then(|| points(twips));
        ParagraphStyle {
            alignment: self.alignment,
            left_indent_pt: length(self.left),
            right_indent_pt: length(self.right),
            first_line_indent_pt: length(self.first_line.max(0)),
            hanging_indent_pt: length((-self.first_line).max(0)),
            space_before_pt: length(self.before.max(0)),
            space_after_pt: length(self.after.max(0)),
            line_spacing: match self.line {
                0 => None,
                line if self.line_is_multiple => {
                    Some(LineSpacing::Multiplier(f64::from(line.abs()) / 240.0))
                }
                line if line > 0 => Some(LineSpacing::AtLeastPt(points(line))),
                line => Some(LineSpacing::ExactPt(points(-line))),
            },
            page_break_before: self.page_break_before,
            keep_with_next: self.keep_with_next,
            list: None,
            tabs: self.tabs.clone(),
        }
    }
}

fn points(twips: i32) -> f64 {
    f64::from(twips) / TWIPS_PER_POINT
}

fn clamp_twips(value: i32) -> i32 {
    value.clamp(-MAX_TWIPS, MAX_TWIPS)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
enum Merge {
    #[default]
    None,
    First,
    Continue,
}

const TOP: usize = 0;
const LEFT: usize = 1;
const BOTTOM: usize = 2;
const RIGHT: usize = 3;
const INSIDE_H: usize = 4;
const INSIDE_V: usize = 5;

/// A padding value with its RTF unit; only unit 3 (twips) carries a usable value.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
struct Padding {
    value: i32,
    unit: i32,
}

impl Padding {
    fn points(self) -> Option<f64> {
        (self.unit == 3 && self.value >= 0).then(|| points(self.value))
    }
}

#[derive(Debug, Clone, PartialEq, Default)]
struct CellDef {
    right: i32,
    horizontal: Merge,
    vertical: Merge,
    borders: [Option<BorderEdge>; 4],
    padding: [Padding; 4],
    vertical_align: VerticalAlign,
    fill: usize,
    pattern: usize,
    shading: i32,
}

#[derive(Debug, Clone, PartialEq, Default)]
struct RowDef {
    left: i32,
    half_gap: i32,
    height: i32,
    is_header: bool,
    borders: [Option<BorderEdge>; 6],
    padding: [Padding; 4],
    cells: Vec<CellDef>,
    next_cell: CellDef,
}

struct RawRow {
    cells: Vec<Vec<Block>>,
    def: Rc<RowDef>,
}

/// One open table: finished rows, finished cells of the current row, blocks of the current cell.
#[derive(Default)]
struct TableLevel {
    rows: Vec<RawRow>,
    cells: Vec<Vec<Block>>,
    blocks: Vec<Block>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum PageSet {
    All,
    Even,
    First,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum FlowKind {
    Body,
    Page(HeaderFooterKind, PageSet),
    Note { endnote: bool },
    TextBox,
    ListMarker,
}

struct Flow {
    kind: FlowKind,
    blocks: Vec<Block>,
    levels: Vec<TableLevel>,
    inlines: Vec<Inline>,
    /// Formatting of the last inline while more text can still be appended to it.
    open_run: Option<CharProps>,
    /// Paragraph formatting in force where the last text was written, so `{\qc text}\par` works.
    text_para: Option<Rc<ParaProps>>,
    marker: Option<Vec<Inline>>,
    /// Text-box content waiting for the end of the paragraph it is anchored to.
    anchored: Vec<Block>,
    /// Where a row started, for writers that leave out `\intbl`.
    row_start: Option<usize>,
}

impl Flow {
    fn new(kind: FlowKind) -> Self {
        Self {
            kind,
            blocks: Vec::new(),
            levels: Vec::new(),
            inlines: Vec::new(),
            open_run: None,
            text_para: None,
            marker: None,
            anchored: Vec::new(),
            row_start: None,
        }
    }

    fn target(&mut self) -> &mut Vec<Block> {
        match self.levels.last_mut() {
            Some(level) => &mut level.blocks,
            None => &mut self.blocks,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Label {
    Title,
    Author,
    Subject,
    StyleName,
    ShapeProperty,
    ShapeValue,
}

/// Where the text of the current group goes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Dest {
    Content,
    Skip,
    /// First half of `{\upr{ansi}{\*\ud{unicode}}}`: skipped in favour of the Unicode half.
    UprAnsi,
    Fonts,
    Colors,
    Styles,
    Info,
    Label(Label),
    Lists,
    Overrides,
    FieldInstruction,
    FormField,
    Picture,
    Shape,
    Object,
    Equation,
}

/// Work to do when the current group closes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum OnClose {
    Nothing,
    Flow,
    Font,
    Style,
    Info(Label),
    Field,
    FieldInstruction,
    Picture,
    ShapePicture,
    Shape,
    ShapeProperty,
    Object,
    Equation,
    PictureFallback,
    LegacyNumbering,
    Upr,
}

#[derive(Clone)]
struct Group {
    dest: Dest,
    on_close: OnClose,
    chars: CharProps,
    para: Rc<ParaProps>,
    row: Rc<RowDef>,
    fallback_len: usize,
    starred: bool,
    /// Nothing but control words seen so far; only then can a word turn the group into a destination.
    fresh: bool,
    /// Destination outside an `\upr` group, handed on to its Unicode half.
    outer: Option<Dest>,
    /// The group turned into a skipped one after its content had already started.
    cut_short: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
enum FieldKind {
    #[default]
    Unknown,
    PageNumber,
    PageDependent,
    Link,
    Symbol,
    Checkbox,
    Invisible,
}

#[derive(Default)]
struct Field {
    kind: FieldKind,
    instruction: String,
    emitted_before: u64,
    link: Option<usize>,
    form_value: Option<i32>,
    form_default: i32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
enum PictureFormat {
    Png,
    Jpeg,
    #[default]
    Other,
}

#[derive(Default)]
struct Picture {
    format: PictureFormat,
    pixel_width: i32,
    pixel_height: i32,
    goal_width: i32,
    goal_height: i32,
    scale_x: Option<i32>,
    scale_y: Option<i32>,
    /// Twips cut from each side, indexed by `TOP`, `LEFT`, `BOTTOM`, `RIGHT`.
    crop: [i32; 4],
    data: Vec<u8>,
    high_nibble: Option<u8>,
    malformed: bool,
}

#[derive(Default)]
struct Shape {
    property: String,
    kind: Option<i32>,
    /// Shape box in twips: left, top, right, bottom.
    bounds: [i32; 4],
    crop: [f64; 4],
    rotated: bool,
    picture: Option<Picture>,
    word_art: Option<String>,
    has_text: bool,
    has_children: bool,
}

struct StyleBuilder {
    id: i32,
    is_paragraph: bool,
    based_on: Option<i32>,
}

struct NamedStyle {
    id: i32,
    based_on: Option<i32>,
    definition: StyleDefinition,
}

#[derive(Debug, Clone, Copy, PartialEq)]
struct Section {
    width: i32,
    height: i32,
    landscape: bool,
    margins: [i32; 4],
    gutter: i32,
    header_offset: i32,
    footer_offset: i32,
    columns: i32,
    continuous: bool,
    title_page: bool,
}

impl Default for Section {
    fn default() -> Self {
        Self {
            width: 0,
            height: 0,
            landscape: false,
            margins: [1_440, 1_800, 1_440, 1_800],
            gutter: 0,
            header_offset: 720,
            footer_offset: 720,
            columns: 1,
            continuous: false,
            title_page: false,
        }
    }
}

struct PageContent {
    kind: HeaderFooterKind,
    pages: PageSet,
    section: usize,
    blocks: Vec<Block>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum BorderTarget {
    Paragraph,
    Row(usize),
    Cell(usize),
    Other,
}

struct ImageFailure {
    notice: &'static Notice,
    reason: &'static str,
}

struct RtfParser<'a> {
    tokens: Tokenizer<'a>,
    limits: &'a SecurityLimits,
    notes: Notes,
    stack: Vec<Group>,
    cur: Group,
    flows: Vec<Flow>,

    pending: Vec<u8>,
    fallback_left: usize,
    high_surrogate: Option<u32>,
    codepage: Option<i32>,
    default_font: i32,
    default_lang: i32,

    fonts: HashMap<i32, Font>,
    font: Option<(i32, Font)>,
    colors: Vec<Option<Color>>,
    rgb: [Option<u8>; 3],
    style: Option<StyleBuilder>,
    styles: Vec<NamedStyle>,
    label: String,

    list_levels: Vec<i32>,
    list_id: i32,
    lists: HashMap<i32, Vec<i32>>,
    overrides: HashMap<i32, i32>,
    markers: Vec<Marker>,

    fields: Vec<Field>,
    links: Vec<String>,
    shapes: Vec<Shape>,
    objects: Vec<u64>,
    equations: Vec<u64>,
    picture: Option<Picture>,
    picture_fallback_expected: bool,
    picture_in_fallback_pair: bool,
    deferred_failure: Option<ImageFailure>,
    /// Number of visible items written so far; used to tell whether a field or object showed anything.
    emitted: u64,

    border_target: BorderTarget,
    last_row: Rc<RowDef>,

    document_section: Section,
    section: Section,
    section_index: usize,
    title_page_sections: HashSet<usize>,
    section_break_pending: bool,
    layout_known: bool,
    even_pages_differ: bool,

    pages: Vec<PageContent>,
    footnotes: Vec<Block>,
    endnotes: Vec<Block>,
    footnote_number: i32,
    endnote_number: i32,
    endnotes_arabic: bool,
    note_label: String,

    nodes: usize,
    image_cache: HashMap<[u8; 32], (String, u32, u32)>,
    image_bytes: usize,
    image_pixels: u64,
    doc: Document,
}

impl<'a> RtfParser<'a> {
    fn new(data: &'a [u8], limits: &'a SecurityLimits) -> Self {
        let mut doc = Document::default();
        doc.metadata.source_format = Some(SourceFormat::Rtf);
        Self {
            tokens: Tokenizer::new(data),
            limits,
            notes: Notes::default(),
            stack: Vec::new(),
            cur: Group {
                dest: Dest::Content,
                on_close: OnClose::Nothing,
                chars: CharProps {
                    half_points: 24,
                    ..CharProps::default()
                },
                para: Rc::default(),
                row: Rc::default(),
                fallback_len: 1,
                starred: false,
                fresh: true,
                outer: None,
                cut_short: false,
            },
            flows: vec![Flow::new(FlowKind::Body)],
            pending: Vec::new(),
            fallback_left: 0,
            high_surrogate: None,
            codepage: None,
            default_font: 0,
            default_lang: 0,
            fonts: HashMap::new(),
            font: None,
            colors: Vec::new(),
            rgb: [None; 3],
            style: None,
            styles: Vec::new(),
            label: String::new(),
            list_levels: Vec::new(),
            list_id: 0,
            lists: HashMap::new(),
            overrides: HashMap::new(),
            markers: Vec::new(),
            fields: Vec::new(),
            links: Vec::new(),
            shapes: Vec::new(),
            objects: Vec::new(),
            equations: Vec::new(),
            picture: None,
            picture_fallback_expected: false,
            picture_in_fallback_pair: false,
            deferred_failure: None,
            emitted: 0,
            border_target: BorderTarget::Other,
            last_row: Rc::default(),
            document_section: Section::default(),
            section: Section::default(),
            section_index: 0,
            title_page_sections: HashSet::new(),
            section_break_pending: false,
            layout_known: false,
            even_pages_differ: false,
            pages: Vec::new(),
            footnotes: Vec::new(),
            endnotes: Vec::new(),
            footnote_number: 0,
            endnote_number: 0,
            endnotes_arabic: false,
            note_label: String::new(),
            nodes: 0,
            image_cache: HashMap::new(),
            image_bytes: 0,
            image_pixels: 0,
            doc,
        }
    }

    fn run(&mut self) -> Result<()> {
        while let Some(token) = self.tokens.next_token()? {
            match token {
                Token::Open => self.open_group()?,
                Token::Close => {
                    self.close_group()?;
                    if self.stack.is_empty() {
                        self.check_trailing_data();
                        return Ok(());
                    }
                }
                Token::Word(b"u", Some(code)) => self.unicode_char(code)?,
                // LibreOffice changes `\uc` between the two halves of a surrogate pair, so this
                // word must not end the character that is being put together.
                Token::Word(b"uc", len) => {
                    let len = len.unwrap_or(1).clamp(0, MAX_UNICODE_FALLBACK);
                    self.cur.fallback_len = usize::try_from(len).unwrap_or(1);
                    self.fallback_left = 0;
                }
                Token::Word(name, param) => {
                    if let Some(text) = character_word(name) {
                        if !self.skip_fallback_unit() {
                            self.flush_bytes()?;
                            self.put_text(text)?;
                        }
                    } else {
                        self.fallback_left = 0;
                        self.flush_bytes()?;
                        self.word(name, param)?;
                    }
                }
                Token::Symbol(symbol) => self.symbol(symbol)?,
                Token::Hex(byte) => {
                    if !self.skip_fallback_unit() {
                        self.push_bytes(&[byte])?;
                    }
                }
                Token::BadHex => {
                    if !self.skip_fallback_unit() {
                        self.flush_bytes()?;
                        self.damaged_char()?;
                    }
                }
                Token::Text(bytes) => {
                    let skipped = self.fallback_left.min(bytes.len());
                    self.fallback_left -= skipped;
                    self.push_bytes(&bytes[skipped..])?;
                }
                Token::Binary(bytes) => {
                    if !self.skip_fallback_unit()
                        && self.cur.dest == Dest::Picture
                        && let Some(picture) = self.picture.as_mut()
                    {
                        picture.data.extend_from_slice(bytes);
                        self.check_picture_size()?;
                    }
                }
            }
        }

        self.notes.add(&TRUNCATED, || "document".to_string());
        while !self.stack.is_empty() {
            self.close_group()?;
        }
        Ok(())
    }

    fn check_trailing_data(&mut self) {
        if let Some(notice) = trailing_notice(&self.tokens.data[self.tokens.pos..]) {
            self.notes.add(notice, || "document".to_string());
        }
    }

    fn open_group(&mut self) -> Result<()> {
        self.fallback_left = 0;
        self.flush_bytes()?;
        if self.stack.len() >= self.limits.max_xml_depth {
            return Err(limit("RTF groups are nested too deeply"));
        }
        let child = Group {
            on_close: OnClose::Nothing,
            starred: false,
            fresh: true,
            outer: None,
            ..self.cur.clone()
        };
        self.stack.push(mem::replace(&mut self.cur, child));
        if self.cur.dest == Dest::Styles {
            self.cur.on_close = OnClose::Style;
            self.cur.dest = Dest::Label(Label::StyleName);
            self.cur.chars = self.plain_chars();
            self.cur.para = Rc::default();
            self.label.clear();
            self.style = Some(StyleBuilder {
                id: 0,
                is_paragraph: true,
                based_on: None,
            });
        }
        Ok(())
    }

    fn close_group(&mut self) -> Result<()> {
        self.fallback_left = 0;
        self.flush_bytes()?;
        self.close_action()?;
        if let Some(parent) = self.stack.pop() {
            let closed = mem::replace(&mut self.cur, parent);
            if !closed.row.cells.is_empty() && !Rc::ptr_eq(&closed.row, &self.cur.row) {
                self.last_row = closed.row;
            }
            if closed.on_close == OnClose::LegacyNumbering {
                Rc::make_mut(&mut self.cur.para).legacy_numbered = true;
            }
        }
        Ok(())
    }

    fn close_action(&mut self) -> Result<()> {
        match self.cur.on_close {
            OnClose::Nothing | OnClose::LegacyNumbering => {}
            OnClose::Flow => self.close_flow()?,
            OnClose::Font => self.commit_font(),
            OnClose::Style => self.commit_style()?,
            OnClose::Info(label) => {
                let text = clean_label(&mem::take(&mut self.label));
                if !text.is_empty() {
                    let metadata = &mut self.doc.metadata;
                    match label {
                        Label::Title => metadata.title = Some(text),
                        Label::Author => metadata.author = Some(text),
                        _ => metadata.subject = Some(text),
                    }
                }
            }
            OnClose::Field => self.close_field()?,
            OnClose::FieldInstruction => self.classify_field()?,
            OnClose::Picture => {
                if let Some(picture) = self.picture.take() {
                    self.place_picture(&picture, None)?;
                }
            }
            OnClose::ShapePicture => {
                let picture = self.picture.take();
                if let Some(shape) = self.shapes.last_mut() {
                    shape.picture = picture;
                }
            }
            OnClose::Shape => self.close_shape()?,
            OnClose::ShapeProperty => self.apply_shape_property(),
            OnClose::Object => {
                self.cur.dest = Dest::Content;
                self.place_deferred_failure()?;
                if let Some(before) = self.objects.pop() {
                    self.note(&OBJECT_NOT_OPENED);
                    if before == self.emitted {
                        self.put_unsupported(&OBJECT_WITHOUT_PREVIEW, "object", "no preview")?;
                    }
                }
            }
            OnClose::Equation => {
                self.cur.dest = Dest::Content;
                self.place_deferred_failure()?;
                if let Some(before) = self.equations.pop() {
                    if before == self.emitted {
                        self.put_unsupported(&EQUATION_LOST, "mmath", "no picture")?;
                    } else {
                        self.note(&EQUATION_AS_IMAGE);
                    }
                }
            }
            OnClose::PictureFallback => self.picture_in_fallback_pair = false,
            OnClose::Upr => {
                if self.emits_text(self.cur.outer) {
                    self.note(&UNICODE_HALF_MISSING);
                }
            }
        }
        Ok(())
    }

    fn emits_text(&self, dest: Option<Dest>) -> bool {
        dest == Some(Dest::Content) && !self.cur.chars.hidden && !self.cur.chars.deleted
    }

    fn location(&self) -> String {
        let name = match self.flows.last().map(|flow| flow.kind) {
            Some(FlowKind::Page(HeaderFooterKind::Header, _)) => "header",
            Some(FlowKind::Page(HeaderFooterKind::Footer, _)) => "footer",
            Some(FlowKind::Note { .. }) => "note",
            _ => "body",
        };
        let index = self.flows.last().map_or(0, |flow| flow.blocks.len());
        format!("{name}[{index}]")
    }

    fn note(&mut self, notice: &'static Notice) {
        let mut notes = mem::take(&mut self.notes);
        notes.add(notice, || self.location());
        self.notes = notes;
    }

    /// Bounds the size of the document model independently of the input size.
    fn charge(&mut self, nodes: usize) -> Result<()> {
        self.nodes = self.nodes.saturating_add(nodes);
        if self.nodes > self.limits.max_xml_nodes {
            return Err(limit("the RTF document has too many elements"));
        }
        Ok(())
    }

    fn flow(&mut self) -> &mut Flow {
        let last = self.flows.len() - 1;
        &mut self.flows[last]
    }

    fn plain_chars(&self) -> CharProps {
        CharProps {
            font: self.default_font,
            half_points: 24,
            lang: self.default_lang,
            link: self.cur.chars.link,
            ..CharProps::default()
        }
    }

    // ----- Text -------------------------------------------------------------------------------

    fn skip_fallback_unit(&mut self) -> bool {
        let skip = self.fallback_left > 0;
        self.fallback_left -= usize::from(skip);
        skip
    }

    fn symbol(&mut self, symbol: u8) -> Result<()> {
        let text = match symbol {
            b'~' => "\u{A0}",
            b'_' => "\u{2011}",
            b'-' => "\u{AD}",
            b'{' => "{",
            b'}' => "}",
            b'\\' => "\\",
            _ => {
                self.fallback_left = 0;
                self.flush_bytes()?;
                match symbol {
                    b'*' => self.cur.starred = true,
                    b'\n' => self.end_paragraph()?,
                    b'\t' => self.put_tab()?,
                    _ => {}
                }
                return Ok(());
            }
        };
        if !self.skip_fallback_unit() {
            self.flush_bytes()?;
            self.put_text(text)?;
        }
        Ok(())
    }

    fn unicode_char(&mut self, param: i32) -> Result<()> {
        if !self.pending.is_empty() {
            self.flush_bytes()?;
        }
        self.fallback_left = self.cur.fallback_len;
        let code = if param < 0 { param + 65_536 } else { param };
        let Ok(code) = u32::try_from(code) else {
            return self.damaged_char();
        };
        let high = self.high_surrogate.take();
        match (high, code) {
            (Some(high), 0xDC00..=0xDFFF) => {
                self.put_scalar(0x10000 + ((high - 0xD800) << 10) + (code - 0xDC00))
            }
            (Some(_), _) => {
                self.damaged_char()?;
                self.single_unicode_char(code)
            }
            (None, _) => self.single_unicode_char(code),
        }
    }

    fn single_unicode_char(&mut self, code: u32) -> Result<()> {
        let kind = self.font_kind();
        match code {
            0 => Ok(()),
            0xD800..=0xDBFF => {
                self.high_surrogate = Some(code);
                Ok(())
            }
            0xF000..=0xF0FF => {
                let byte = (code & 0xFF) as u8;
                let kind = if kind == FontKind::Text && byte == 0xB7 {
                    FontKind::Symbol
                } else {
                    kind
                };
                self.put_symbol(kind, byte)
            }
            0x20..=0xFF if kind != FontKind::Text => self.put_symbol(kind, code as u8),
            0xE000..=0xF8FF => {
                self.unmapped_symbol(char::from_u32(code).unwrap_or(char::REPLACEMENT_CHARACTER))
            }
            0x09 => self.put_tab(),
            0x0A | 0x0B | 0x0D | 0x2028 => self.put_inline(Inline::LineBreak),
            0x01..=0x1F | 0x7F..=0x9F | 0xFFFE | 0xFFFF => self.damaged_char(),
            _ => self.put_scalar(code),
        }
    }

    fn put_scalar(&mut self, code: u32) -> Result<()> {
        match char::from_u32(code) {
            Some(ch) => self.put_text(ch.encode_utf8(&mut [0; 4])),
            None => self.damaged_char(),
        }
    }

    fn damaged_char(&mut self) -> Result<()> {
        if self.is_visible_text() {
            self.note(&UNDECODABLE);
        }
        self.put_text("\u{FFFD}")
    }

    fn put_symbol(&mut self, kind: FontKind, byte: u8) -> Result<()> {
        match symbol_char(kind, byte) {
            Some(ch) => self.put_text(ch.encode_utf8(&mut [0; 4])),
            // Keep ASCII readable: some barcode fonts call themselves symbol fonts.
            None if byte.is_ascii_graphic() => self.unmapped_symbol(char::from(byte)),
            None => self.unmapped_symbol(char::REPLACEMENT_CHARACTER),
        }
    }

    fn unmapped_symbol(&mut self, shown: char) -> Result<()> {
        if self.flow().kind == FlowKind::ListMarker {
            self.note(&BULLET_SUBSTITUTED);
            return self.put_text("•");
        }
        if self.is_visible_text() {
            self.note(&SYMBOL_UNMAPPED);
        }
        self.put_text(shown.encode_utf8(&mut [0; 4]))
    }

    fn is_visible_text(&self) -> bool {
        self.emits_text(Some(self.cur.dest))
    }

    fn font_kind(&self) -> FontKind {
        self.fonts
            .get(&self.cur.chars.font)
            .map_or(FontKind::Text, |font| font.kind)
    }

    /// Groups made to be skipped are silent; text cut off from a visible group is not.
    fn report_skipped(&mut self, is_blank: bool) {
        if self.cur.cut_short && !is_blank {
            self.note(&SKIPPED_TEXT);
        }
    }

    fn push_bytes(&mut self, bytes: &[u8]) -> Result<()> {
        match self.cur.dest {
            _ if bytes.is_empty() => Ok(()),
            Dest::Skip | Dest::UprAnsi => {
                self.report_skipped(bytes.trim_ascii().is_empty());
                Ok(())
            }
            Dest::Picture => self.push_picture_hex(bytes),
            Dest::Colors => {
                for _ in bytes.iter().filter(|b| **b == b';') {
                    let color = match mem::take(&mut self.rgb) {
                        [None, None, None] => None,
                        [r, g, b] => {
                            Some(Color::rgb(r.unwrap_or(0), g.unwrap_or(0), b.unwrap_or(0)))
                        }
                    };
                    self.charge(1)?;
                    self.colors.push(color);
                }
                Ok(())
            }
            _ => {
                let mut rest = bytes;
                while let Some(at) = rest.iter().position(|b| *b < 0x20) {
                    self.pending.extend_from_slice(&rest[..at]);
                    if rest[at] == b'\t' {
                        self.flush_bytes()?;
                        self.put_tab()?;
                    }
                    rest = &rest[at + 1..];
                }
                self.pending.extend_from_slice(rest);
                Ok(())
            }
        }
    }

    /// Decodes the collected bytes with the current font. Bytes are collected first because one
    /// multi-byte character can be split over several `\'xx` escapes.
    fn flush_bytes(&mut self) -> Result<()> {
        if self.high_surrogate.take().is_some() {
            self.damaged_char()?;
        }
        if self.pending.is_empty() {
            return Ok(());
        }
        let bytes = mem::take(&mut self.pending);
        let result = self.put_bytes(&bytes);
        self.pending = bytes;
        self.pending.clear();
        result
    }

    fn put_bytes(&mut self, bytes: &[u8]) -> Result<()> {
        let font = match (&self.font, self.cur.dest) {
            (Some((_, font)), Dest::Fonts) => Some(font),
            _ => self.fonts.get(&self.cur.chars.font),
        };
        let (kind, charset, font_page) = font.map_or((FontKind::Text, None, None), |font| {
            (font.kind, font.charset, font.codepage)
        });
        if kind != FontKind::Text && self.cur.dest == Dest::Content {
            for byte in bytes {
                self.put_symbol(kind, *byte)?;
            }
            return Ok(());
        }
        if let Ok(text) = std::str::from_utf8(bytes)
            && text.is_ascii()
        {
            return self.put_text(text);
        }

        let document_page = self.codepage.unwrap_or(match self.default_lang {
            LANG_TURKISH | LANG_AZERI_LATIN => 1254,
            _ => 1252,
        });
        let mut assumed_turkish = self.codepage.is_none() && document_page == 1254;
        let codepage = match (font_page, charset) {
            (Some(codepage), _) => codepage,
            (None, Some(0)) if document_page == 1254 => {
                assumed_turkish = true;
                1254
            }
            (None, Some(charset)) => codepage_for_charset(charset).unwrap_or(document_page),
            (None, None) => document_page,
        };
        let visible = self.is_visible_text();
        if visible && has_turkish_only_byte(bytes) {
            if codepage == 1254 && assumed_turkish {
                self.note(&TURKISH_CODEPAGE_ASSUMED);
            } else if codepage == 1252 {
                self.note(&WESTERN_LETTERS);
            }
        }

        let Some(encoding) = encoding_for_codepage(codepage) else {
            if visible {
                self.note(&UNSUPPORTED_CODEPAGE);
            }
            let text: String = bytes
                .iter()
                .map(|b| {
                    if b.is_ascii() {
                        char::from(*b)
                    } else {
                        '\u{FFFD}'
                    }
                })
                .collect();
            return self.put_text(&text);
        };
        let (decoded, damaged) = encoding.decode_without_bom_handling(bytes);
        // The WHATWG tables map unassigned bytes to invisible C1 controls.
        let has_c1 = decoded.chars().any(|ch| matches!(ch, '\u{80}'..='\u{9F}'));
        if (damaged || has_c1) && visible {
            self.note(&UNDECODABLE);
        }
        if has_c1 {
            let cleaned = decoded.replace(|ch| matches!(ch, '\u{80}'..='\u{9F}'), "\u{FFFD}");
            return self.put_text(&cleaned);
        }
        self.put_text(&decoded)
    }

    fn put_text(&mut self, text: &str) -> Result<()> {
        self.cur.fresh = false;
        match self.cur.dest {
            Dest::Content => self.put_content(text),
            Dest::Fonts => {
                // Entries without their own group: `\f0\fnil Arial;\f1 ...`.
                for part in text.split_inclusive(';') {
                    push_capped(&mut self.label, part);
                    if part.ends_with(';') {
                        self.commit_font();
                    }
                }
                Ok(())
            }
            Dest::Label(_) => {
                push_capped(&mut self.label, text);
                Ok(())
            }
            Dest::FieldInstruction => {
                if let Some(field) = self.fields.last_mut() {
                    push_capped(&mut field.instruction, text);
                }
                Ok(())
            }
            Dest::Skip => {
                self.report_skipped(text.trim().is_empty());
                Ok(())
            }
            _ => Ok(()),
        }
    }

    fn put_content(&mut self, text: &str) -> Result<()> {
        let chars = self.cur.chars;
        if chars.deleted || chars.hidden {
            if !text.trim().is_empty() {
                self.note(if chars.deleted {
                    &DELETED_TEXT
                } else {
                    &HIDDEN_TEXT
                });
            }
            return Ok(());
        }
        if chars.inserted {
            self.note(&INSERTED_TEXT);
        }

        let mut text = std::borrow::Cow::Borrowed(text);
        if chars.caps {
            text = uppercase(&text, chars.lang).into();
        }
        if chars.vertical != Vertical::Baseline && !text.trim().is_empty() {
            match raised_as_unicode(&text, chars.vertical) {
                Some(mapped) => {
                    self.note(&RAISED_AS_UNICODE);
                    text = mapped.into();
                }
                None => self.note(&RAISED_FLATTENED),
            }
        }

        self.before_content()?;
        self.emitted += 1;
        let para = self.cur.para.clone();
        let flow = self.flow();
        flow.text_para = Some(para);
        if flow.open_run == Some(chars) {
            match flow.inlines.last_mut() {
                Some(Inline::TextRun(run)) => {
                    run.text.push_str(&text);
                    return Ok(());
                }
                Some(Inline::Hyperlink(link)) => {
                    if let Some(run) = link.runs.last_mut() {
                        run.text.push_str(&text);
                        return Ok(());
                    }
                }
                _ => {}
            }
        }

        self.charge(1)?;
        let mut run = TextRun {
            text: text.into_owned(),
            style: self.text_style(&chars),
        };
        let continues_link = self
            .flow()
            .open_run
            .is_some_and(|open| open.link == chars.link);
        let target = chars.link.and_then(|link| self.links.get(link)).cloned();
        let flow = self.flow();
        flow.open_run = Some(chars);
        let Some(target) = target else {
            flow.inlines.push(Inline::TextRun(run));
            return Ok(());
        };
        // State both explicitly: the writer would otherwise apply its own link colour and underline.
        run.style.underline = Some(chars.underline);
        run.style.foreground = run.style.foreground.or(Some(Color::BLACK));
        match flow.inlines.last_mut() {
            Some(Inline::Hyperlink(link)) if continues_link => link.runs.push(run),
            _ => flow.inlines.push(Inline::Hyperlink(Hyperlink {
                target,
                runs: vec![run],
            })),
        }
        Ok(())
    }

    fn put_tab(&mut self) -> Result<()> {
        match self.cur.dest {
            Dest::FieldInstruction => self.put_text(" "),
            _ => self.put_inline(Inline::Tab),
        }
    }

    /// Adds a non-text inline. Hidden and deleted content is left out exactly like text.
    fn put_inline(&mut self, inline: Inline) -> Result<()> {
        self.cur.fresh = false;
        if self.cur.dest != Dest::Content {
            return Ok(());
        }
        let chars = self.cur.chars;
        if chars.deleted || chars.hidden {
            if !matches!(inline, Inline::Tab | Inline::LineBreak) {
                self.note(if chars.deleted {
                    &DELETED_TEXT
                } else {
                    &HIDDEN_TEXT
                });
            }
            return Ok(());
        }
        self.before_content()?;
        self.charge(1)?;
        self.emitted += u64::from(!matches!(inline, Inline::Tab | Inline::LineBreak));
        let para = self.cur.para.clone();
        let flow = self.flow();
        flow.text_para = Some(para);
        flow.open_run = None;
        flow.inlines.push(inline);
        Ok(())
    }

    fn put_unsupported(&mut self, notice: &'static Notice, tag: &str, reason: &str) -> Result<()> {
        if !self.is_visible_text() {
            return Ok(());
        }
        self.note(notice);
        self.put_inline(Inline::Unsupported(UnsupportedElement {
            source_tag: tag.to_string(),
            reason: reason.to_string(),
            fallback_text: None,
        }))
    }

    fn color(&self, index: usize) -> Option<Color> {
        self.colors.get(index).copied().flatten()
    }

    fn text_style(&self, chars: &CharProps) -> TextStyle {
        TextStyle {
            font_family: self
                .fonts
                .get(&chars.font)
                .and_then(|font| font.family.clone()),
            font_size_pt: Some(f64::from(chars.half_points) / 2.0),
            bold: chars.bold.then_some(true),
            italic: chars.italic.then_some(true),
            underline: chars.underline.then_some(true),
            strikethrough: chars.strike.then_some(true),
            foreground: self.color(chars.color),
            background: self
                .color(chars.highlight)
                .or_else(|| self.color(chars.fill)),
        }
    }
}

/// Control words that stand for one character and therefore also count as one `\ucN` fallback unit.
fn character_word(name: &[u8]) -> Option<&'static str> {
    Some(match name {
        b"emdash" => "—",
        b"endash" => "–",
        b"bullet" => "•",
        b"lquote" => "‘",
        b"rquote" => "’",
        b"ldblquote" => "“",
        b"rdblquote" => "”",
        b"emspace" => "\u{2003}",
        b"enspace" => "\u{2002}",
        b"qmspace" => "\u{2005}",
        b"zwj" => "\u{200D}",
        b"zwnj" => "\u{200C}",
        b"zwbo" => "\u{200B}",
        b"zwnbo" => "\u{2060}",
        b"ltrmark" => "\u{200E}",
        b"rtlmark" => "\u{200F}",
        _ => return None,
    })
}

/// Turkish and Azeri keep the dot: `i` becomes `İ`, `ı` becomes `I`.
fn uppercase(text: &str, lang: i32) -> String {
    if !matches!(lang, LANG_TURKISH | LANG_AZERI_LATIN) {
        return text.to_uppercase();
    }
    text.chars()
        .flat_map(|ch| if ch == 'i' { 'İ' } else { ch }.to_uppercase())
        .collect()
}

/// Rewrites raised or lowered digits and signs with their Unicode forms. Returns `None` when any
/// character has no such form, so a word is never left half converted.
fn raised_as_unicode(text: &str, vertical: Vertical) -> Option<String> {
    const PLAIN: &str = "0123456789+-−=() ";
    const RAISED: &str = "⁰¹²³⁴⁵⁶⁷⁸⁹⁺⁻⁻⁼⁽⁾ ";
    const LOWERED: &str = "₀₁₂₃₄₅₆₇₈₉₊₋₋₌₍₎ ";
    let forms = if vertical == Vertical::Raised {
        RAISED
    } else {
        LOWERED
    };
    text.chars()
        .map(|ch| {
            let at = PLAIN.chars().position(|plain| plain == ch)?;
            forms.chars().nth(at)
        })
        .collect()
}

/// Judges what follows the closing brace of the document. Editors ignore it; markup there means
/// that a stray brace ended the document too early.
fn trailing_notice(rest: &[u8]) -> Option<&'static Notice> {
    let is_padding = |b: &u8| b.is_ascii_whitespace() || matches!(b, 0 | 0x1A);
    if rest.iter().all(is_padding) {
        None
    } else if rest.iter().any(|b| matches!(b, b'{' | b'}' | b'\\')) {
        Some(&TRAILING_CONTENT)
    } else {
        Some(&TRAILING_DATA)
    }
}

/// Destinations that keep their meaning after `\*`. Everything else after `\*` is skipped.
const KNOWN_STARRED: &[&[u8]] = &[
    b"annotation",
    b"background",
    b"cs",
    b"do",
    b"ds",
    b"fldinst",
    b"footnote",
    b"formfield",
    b"listoverridetable",
    b"listtable",
    b"mmath",
    b"nesttableprops",
    b"pn",
    b"shpinst",
    b"shppict",
    b"ts",
    b"ud",
];

/// Formatting words that belong to effects UDF cannot show. A parameter of 0 switches them off.
const TEXT_EFFECTS_WORDS: &[&[u8]] = &[
    b"charscalex",
    b"embo",
    b"expnd",
    b"expndtw",
    b"impr",
    b"outl",
    b"scaps",
    b"shad",
];

impl RtfParser<'_> {
    fn word(&mut self, name: &[u8], param: Option<i32>) -> Result<()> {
        let starred = mem::take(&mut self.cur.starred);
        match self.cur.dest {
            Dest::Skip => return Ok(()),
            Dest::UprAnsi => {
                if name == b"ud"
                    && let Some(outer) = self.stack.iter_mut().rev().find_map(|g| g.outer.take())
                {
                    self.cur.dest = outer;
                }
                return Ok(());
            }
            _ => {}
        }
        if starred && !KNOWN_STARRED.contains(&name) {
            self.cur.cut_short |= !self.cur.fresh && self.is_visible_text();
            self.cur.dest = Dest::Skip;
            return Ok(());
        }
        if self.cur.fresh && self.cur.on_close == OnClose::Nothing && self.open_destination(name)? {
            return Ok(());
        }
        let on = param != Some(0);
        let value = param.unwrap_or(0);
        match self.cur.dest {
            Dest::Picture => self.picture_word(name, value),
            Dest::Fonts => self.font_word(name, value),
            Dest::Colors => {
                let part = Some(value.clamp(0, 255) as u8);
                match name {
                    b"red" => self.rgb[0] = part,
                    b"green" => self.rgb[1] = part,
                    b"blue" => self.rgb[2] = part,
                    _ => {}
                }
            }
            Dest::Lists | Dest::Overrides => self.list_table_word(name, value)?,
            Dest::FormField => {
                if let Some(field) = self.fields.last_mut() {
                    match name {
                        b"ffres" => field.form_value = Some(value),
                        b"ffdefres" => field.form_default = value,
                        _ => {}
                    }
                }
            }
            Dest::Shape => self.shape_word(name, value),
            Dest::Content | Dest::Label(Label::StyleName) | Dest::FieldInstruction => {
                if self.char_word(name, value, on) || self.para_word(name, value, on)? {
                    return Ok(());
                }
                if self.cur.dest == Dest::Content {
                    if self.table_word(name, value, on)? || self.section_word(name, value, on) {
                        return Ok(());
                    }
                    self.content_word(name, value)?;
                } else if let Some(style) = &mut self.style {
                    match name {
                        b"s" => style.id = value,
                        b"sbasedon" => style.based_on = Some(value),
                        b"cs" | b"ds" | b"ts" => style.is_paragraph = false,
                        _ => {}
                    }
                }
            }
            _ => {}
        }
        Ok(())
    }

    /// Turns the current group into a destination. Returns `false` for ordinary words.
    fn open_destination(&mut self, name: &[u8]) -> Result<bool> {
        let content = self.cur.dest == Dest::Content;
        let top_flow = self.flows.len() == 1;
        let (dest, on_close) = match name {
            b"rtf" => {
                self.cur.fresh = false;
                return Ok(true);
            }
            b"upr" => {
                self.cur.outer = Some(self.cur.dest);
                (Dest::UprAnsi, OnClose::Upr)
            }
            b"ud" => (self.cur.dest, OnClose::Nothing),

            b"fonttbl" if content => {
                self.label.clear();
                (Dest::Fonts, OnClose::Font)
            }
            b"colortbl" if content => (Dest::Colors, OnClose::Nothing),
            b"stylesheet" if content => (Dest::Styles, OnClose::Nothing),
            b"listtable" if content => (Dest::Lists, OnClose::Nothing),
            b"listoverridetable" if content => (Dest::Overrides, OnClose::Nothing),
            b"info" if content => (Dest::Info, OnClose::Nothing),
            b"title" | b"author" | b"subject" if self.cur.dest == Dest::Info => {
                self.label.clear();
                let label = match name {
                    b"title" => Label::Title,
                    b"author" => Label::Author,
                    _ => Label::Subject,
                };
                (Dest::Label(label), OnClose::Info(label))
            }

            b"pict" if content => {
                self.picture = Some(Picture::default());
                (Dest::Picture, OnClose::Picture)
            }
            b"pict" if self.cur.dest == Dest::Label(Label::ShapeValue) => {
                let shows_picture = self
                    .shapes
                    .last()
                    .is_some_and(|shape| shape.property.trim() == "pib");
                if !shows_picture {
                    (Dest::Skip, OnClose::Nothing)
                } else {
                    self.picture = Some(Picture::default());
                    (Dest::Picture, OnClose::ShapePicture)
                }
            }
            b"shppict" if content => {
                self.picture_fallback_expected = false;
                self.picture_in_fallback_pair = true;
                (Dest::Content, OnClose::PictureFallback)
            }
            b"nonshppict" if content => {
                if mem::take(&mut self.picture_fallback_expected) {
                    (Dest::Skip, OnClose::Nothing)
                } else {
                    (Dest::Content, OnClose::Nothing)
                }
            }

            b"field" if content => {
                let field = Field {
                    emitted_before: self.emitted,
                    ..Field::default()
                };
                self.fields.push(field);
                (Dest::Content, OnClose::Field)
            }
            b"fldinst" if content && !self.fields.is_empty() => {
                (Dest::FieldInstruction, OnClose::FieldInstruction)
            }
            b"fldrslt" if content => {
                let field = self.fields.last();
                self.cur.chars.link = field.and_then(|f| f.link).or(self.cur.chars.link);
                let replaced = field.is_some_and(|f| f.kind == FieldKind::PageNumber)
                    && self.page_kind().is_some();
                (
                    if replaced { Dest::Skip } else { Dest::Content },
                    OnClose::Nothing,
                )
            }
            b"formfield" if self.cur.dest == Dest::FieldInstruction => {
                (Dest::FormField, OnClose::Nothing)
            }

            b"header" | b"headerr" if content && top_flow => {
                self.open_page_flow(HeaderFooterKind::Header, PageSet::All)
            }
            b"headerl" if content && top_flow => {
                self.open_page_flow(HeaderFooterKind::Header, PageSet::Even)
            }
            b"headerf" if content && top_flow => {
                self.open_page_flow(HeaderFooterKind::Header, PageSet::First)
            }
            b"footer" | b"footerr" if content && top_flow => {
                self.open_page_flow(HeaderFooterKind::Footer, PageSet::All)
            }
            b"footerl" if content && top_flow => {
                self.open_page_flow(HeaderFooterKind::Footer, PageSet::Even)
            }
            b"footerf" if content && top_flow => {
                self.open_page_flow(HeaderFooterKind::Footer, PageSet::First)
            }
            b"footnote" if content => self.open_flow(FlowKind::Note { endnote: false }),
            b"listtext" | b"pntext" if content => self.open_flow(FlowKind::ListMarker),
            b"pn" if content => (Dest::Skip, OnClose::LegacyNumbering),

            b"shpinst" if self.cur.dest == Dest::Shape => (Dest::Shape, OnClose::Nothing),
            b"shp" | b"shpgrp" | b"shpinst" | b"do" if content || self.cur.dest == Dest::Shape => {
                self.shapes.push(Shape::default());
                (Dest::Shape, OnClose::Shape)
            }
            b"shptxt" | b"dptxbxtext" if self.cur.dest == Dest::Shape => {
                if let Some(shape) = self.shapes.last_mut() {
                    shape.has_text = true;
                }
                self.cur.dest = Dest::Content;
                self.open_flow(FlowKind::TextBox)
            }
            b"sn" if self.cur.dest == Dest::Shape => {
                self.label.clear();
                (Dest::Label(Label::ShapeProperty), OnClose::ShapeProperty)
            }
            b"sv" if self.cur.dest == Dest::Shape => {
                self.label.clear();
                (Dest::Label(Label::ShapeValue), OnClose::ShapeProperty)
            }
            b"shprslt" => (Dest::Skip, OnClose::Nothing),
            b"background" => {
                self.note(&PAGE_BACKGROUND);
                (Dest::Skip, OnClose::Nothing)
            }

            b"object" if content => {
                self.objects.push(self.emitted);
                (Dest::Object, OnClose::Object)
            }
            b"result" if self.cur.dest == Dest::Object => (Dest::Content, OnClose::Nothing),
            b"mmath" if content => {
                self.equations.push(self.emitted);
                (Dest::Equation, OnClose::Equation)
            }
            b"mmathPict" if self.cur.dest == Dest::Equation => (Dest::Content, OnClose::Nothing),

            b"annotation" => {
                if self.is_visible_text() {
                    self.note(&COMMENTS_OMITTED);
                }
                (Dest::Skip, OnClose::Nothing)
            }
            b"nonesttables" | b"filetbl" | b"xe" | b"tc" | b"tcn" | b"pntxta" | b"pntxtb"
            | b"leveltext" | b"levelnumbers" | b"listname" | b"template" | b"private"
            | b"ftnsep" | b"ftnsepc" | b"ftncn" | b"aftnsep" | b"aftnsepc" | b"aftncn"
            | b"comment" | b"operator" | b"keywords" | b"doccomm" | b"objclass" | b"objdata"
            | b"objname" => (Dest::Skip, OnClose::Nothing),
            _ => return Ok(false),
        };
        self.cur.dest = dest;
        self.cur.on_close = on_close;
        Ok(true)
    }

    fn open_flow(&mut self, kind: FlowKind) -> (Dest, OnClose) {
        self.flows.push(Flow::new(kind));
        self.cur.para = Rc::default();
        self.cur.row = Rc::default();
        (Dest::Content, OnClose::Flow)
    }

    fn open_page_flow(&mut self, kind: HeaderFooterKind, pages: PageSet) -> (Dest, OnClose) {
        self.open_flow(FlowKind::Page(kind, pages))
    }

    fn page_kind(&self) -> Option<HeaderFooterKind> {
        self.flows.iter().find_map(|flow| match flow.kind {
            FlowKind::Page(kind, _) => Some(kind),
            _ => None,
        })
    }

    fn close_flow(&mut self) -> Result<()> {
        if self.flow().kind == FlowKind::ListMarker {
            if let Some(flow) = self.flows.pop() {
                self.flow().marker = Some(flow.inlines);
            }
            return Ok(());
        }
        self.finish_flow()?;
        let Some(flow) = self.flows.pop() else {
            return Ok(());
        };
        match flow.kind {
            FlowKind::Page(kind, pages) => {
                if flow.blocks.iter().any(block_has_content) {
                    self.pages.push(PageContent {
                        kind,
                        pages,
                        section: self.section_index,
                        blocks: flow.blocks,
                    });
                }
            }
            FlowKind::Note { endnote } => {
                if endnote {
                    self.endnotes.extend(flow.blocks);
                } else {
                    self.footnotes.extend(flow.blocks);
                }
            }
            FlowKind::TextBox => {
                if flow.blocks.iter().any(block_has_content) {
                    self.note(&TEXT_BOX);
                    self.flow().anchored.extend(flow.blocks);
                }
            }
            FlowKind::Body | FlowKind::ListMarker => {}
        }
        Ok(())
    }

    /// Ends the last paragraph and all open tables of the innermost flow.
    fn finish_flow(&mut self) -> Result<()> {
        self.finish_paragraph(false, None)?;
        self.sync_tables(0)
    }

    // ----- Tables of the header ---------------------------------------------------------------

    fn font_word(&mut self, name: &[u8], value: i32) {
        if name == b"f" {
            self.commit_font();
            self.font = Some((value, Font::default()));
            self.cur.dest = Dest::Fonts;
        } else if let Some((_, font)) = &mut self.font {
            match name {
                b"fcharset" => font.charset = (value != 1).then_some(value),
                b"cpg" => font.codepage = Some(value),
                _ => {}
            }
        }
    }

    fn commit_font(&mut self) {
        if let Some((id, font)) = self.font.take() {
            self.fonts.insert(id, font.finished(&self.label));
        }
        self.label.clear();
    }

    fn commit_style(&mut self) -> Result<()> {
        let Some(style) = self.style.take() else {
            return Ok(());
        };
        let name = clean_label(self.label.trim().trim_end_matches(';'));
        // These two names are the editor's own defaults and must not be redefined by a document.
        let reserved = matches!(name.as_str(), "" | "default" | "hvl-default");
        if !style.is_paragraph || reserved || self.styles.iter().any(|s| s.definition.name == name)
        {
            return Ok(());
        }
        self.charge(8)?;
        self.styles.push(NamedStyle {
            id: style.id,
            based_on: style.based_on,
            definition: StyleDefinition {
                description: Some(name.clone()),
                name,
                based_on: None,
                text: self.text_style(&self.cur.chars),
                paragraph: self.cur.para.style(),
            },
        });
        Ok(())
    }

    fn list_table_word(&mut self, name: &[u8], value: i32) -> Result<()> {
        match name {
            b"list" => self.list_levels.clear(),
            b"listlevel" => {
                self.charge(1)?;
                self.list_levels.push(0);
            }
            b"levelnfc" => {
                if let Some(level) = self.list_levels.last_mut() {
                    *level = value;
                }
            }
            b"listid" if self.cur.dest == Dest::Overrides => self.list_id = value,
            b"listid" => {
                self.lists.insert(value, mem::take(&mut self.list_levels));
            }
            b"ls" => {
                self.charge(1)?;
                self.overrides.insert(value, self.list_id);
            }
            _ => {}
        }
        Ok(())
    }

    // ----- Formatting -------------------------------------------------------------------------

    fn char_word(&mut self, name: &[u8], value: i32, on: bool) -> bool {
        let plain = self.plain_chars();
        let index = usize::try_from(value).unwrap_or(0);
        let chars = &mut self.cur.chars;
        match name {
            b"plain" => *chars = plain,
            b"f" => chars.font = value,
            b"fs" => {
                chars.half_points = if value > 0 { value.min(3_276) } else { 24 };
            }
            b"b" => chars.bold = on,
            b"i" => chars.italic = on,
            b"ulnone" => chars.underline = false,
            b"ul" | b"uld" | b"uldash" | b"uldashd" | b"uldashdd" | b"uldb" | b"ulhair"
            | b"ulhwave" | b"ulldash" | b"ulth" | b"ulthd" | b"ulthdash" | b"ulthdashd"
            | b"ulthdashdd" | b"ulthldash" | b"ululdbwave" | b"ulw" | b"ulwave" => {
                chars.underline = on;
            }
            b"strike" | b"striked" => chars.strike = on,
            b"caps" => chars.caps = on,
            b"v" => chars.hidden = on,
            b"deleted" => chars.deleted = on,
            b"revised" => chars.inserted = on,
            b"super" if on => chars.vertical = Vertical::Raised,
            b"sub" if on => chars.vertical = Vertical::Lowered,
            b"up" if value > 0 => chars.vertical = Vertical::Raised,
            b"dn" if value > 0 => chars.vertical = Vertical::Lowered,
            b"super" | b"sub" | b"up" | b"dn" | b"nosupersub" => {
                chars.vertical = Vertical::Baseline;
            }
            b"cf" => chars.color = index,
            b"cb" | b"chcbpat" => chars.fill = index,
            b"highlight" => chars.highlight = index,
            b"lang" => chars.lang = value,
            _ if TEXT_EFFECTS_WORDS.contains(&name) => {
                let neutral = !on || (name == b"charscalex" && value == 100);
                if !neutral && self.cur.dest == Dest::Content {
                    self.note(&TEXT_EFFECTS);
                }
            }
            _ => return false,
        }
        true
    }

    /// Paragraph formatting for modification. Copies of tab lists are paid for from the node budget.
    fn para(&mut self) -> Result<&mut ParaProps> {
        if Rc::strong_count(&self.cur.para) > 1 {
            self.charge(self.cur.para.tabs.len())?;
        }
        self.flow().text_para = None;
        Ok(Rc::make_mut(&mut self.cur.para))
    }

    fn para_word(&mut self, name: &[u8], value: i32, on: bool) -> Result<bool> {
        let twips = clamp_twips(value);
        let known = matches!(
            name,
            b"pard"
                | b"ql"
                | b"qc"
                | b"qr"
                | b"qj"
                | b"qd"
                | b"li"
                | b"lin"
                | b"ri"
                | b"rin"
                | b"fi"
                | b"sb"
                | b"sa"
                | b"sl"
                | b"slmult"
                | b"pagebb"
                | b"keepn"
                | b"intbl"
                | b"itap"
                | b"ls"
                | b"ilvl"
                | b"tqr"
                | b"tqc"
                | b"tqdec"
                | b"tldot"
                | b"tlmdot"
                | b"tlhyph"
                | b"tlul"
                | b"tlth"
                | b"tleq"
                | b"tx"
        );
        if !known {
            return Ok(false);
        }
        if name == b"pard" {
            self.flow().text_para = None;
            self.cur.para = Rc::default();
            return Ok(true);
        }
        if name == b"itap" && value > MAX_TABLE_DEPTH as i32 {
            return Err(limit("RTF tables are nested too deeply"));
        }
        let para = self.para()?;
        match name {
            b"ql" => para.alignment = Some(TextAlignment::Left),
            b"qc" => para.alignment = Some(TextAlignment::Center),
            b"qr" => para.alignment = Some(TextAlignment::Right),
            b"qj" | b"qd" => para.alignment = Some(TextAlignment::Justify),
            b"li" | b"lin" => para.left = twips,
            b"ri" | b"rin" => para.right = twips,
            b"fi" => para.first_line = twips,
            b"sb" => para.before = twips,
            b"sa" => para.after = twips,
            b"sl" => para.line = twips,
            b"slmult" => para.line_is_multiple = value == 1,
            b"pagebb" => para.page_break_before = on,
            b"keepn" => para.keep_with_next = on,
            b"intbl" => para.table_depth = if on { para.table_depth.max(1) } else { 0 },
            b"itap" => para.table_depth = usize::try_from(value).unwrap_or(0),
            b"ls" => para.list = value,
            b"ilvl" => para.list_level = value.clamp(0, 8) as u8,
            b"tqr" => para.next_tab_alignment = TabAlignment::Right,
            b"tqc" => para.next_tab_alignment = TabAlignment::Center,
            b"tqdec" => para.next_tab_alignment = TabAlignment::Decimal,
            b"tldot" | b"tlmdot" => para.next_tab_leader = TabLeader::Dot,
            b"tlhyph" | b"tlul" | b"tlth" | b"tleq" => para.next_tab_leader = TabLeader::Dash,
            _ => {
                let stop = TabStop {
                    position_pt: points(twips),
                    alignment: mem::replace(&mut para.next_tab_alignment, TabAlignment::Left),
                    leader: mem::replace(&mut para.next_tab_leader, TabLeader::None),
                };
                if para.tabs.len() < MAX_TAB_STOPS && !para.tabs.contains(&stop) {
                    para.tabs.push(stop);
                }
            }
        }
        Ok(true)
    }

    fn content_word(&mut self, name: &[u8], value: i32) -> Result<()> {
        match name {
            b"par" => self.end_paragraph()?,
            b"line" | b"lbr" => self.put_inline(Inline::LineBreak)?,
            b"tab" => self.put_tab()?,
            b"column" => {
                self.note(&COLUMNS_FLATTENED);
                self.finish_paragraph(false, None)?;
            }
            b"page" => {
                if self.is_visible_text() {
                    self.finish_paragraph(false, None)?;
                    self.before_content()?;
                    let depth = self.cur.para.table_depth;
                    self.sync_tables(depth)?;
                    self.charge(2)?;
                    self.flow().target().push(Block::PageBreak);
                }
            }
            b"sect" if self.flows.len() == 1 => {
                self.finish_flow()?;
                self.close_section();
                self.section_break_pending = true;
            }
            b"chpgn" => self.put_page_number()?,
            b"chftn" => self.put_note_number()?,
            b"ftnalt" => {
                let flow = self.flow();
                if let FlowKind::Note { endnote } = &mut flow.kind {
                    *endnote = true;
                }
            }
            b"chdate" | b"chdpl" | b"chdpa" | b"chtime" | b"sectnum" => {
                self.put_unsupported(&FIELD_EMPTY, "field", "no stored result")?;
            }
            b"absw" | b"posx" | b"posy" | b"posxc" | b"posxr" | b"posyc" | b"posyb" | b"tposx"
            | b"tposy" | b"tposxc" | b"tposxr" | b"tposyc" | b"tposyb" => {
                self.note(&POSITION_IGNORED);
            }
            b"cbpat" => {
                let shade = usize::try_from(value).ok().and_then(|at| self.color(at));
                if shade.is_some_and(|color| color != Color::WHITE) {
                    self.note(&PARAGRAPH_DECORATION);
                }
            }
            _ => {}
        }
        Ok(())
    }

    fn put_page_number(&mut self) -> Result<()> {
        match self.page_kind() {
            None => self.put_unsupported(&FIELD_EMPTY, "field", "no stored result"),
            Some(kind) => {
                if kind == HeaderFooterKind::Header && self.is_visible_text() {
                    self.note(&HEADER_PAGE_NUMBER);
                }
                let style = self.text_style(&self.cur.chars);
                self.put_inline(Inline::Field(FieldElement {
                    name: "PAGE".to_string(),
                    field_type: Some("page_number".to_string()),
                    group_name: None,
                    display_text: String::new(),
                    style,
                }))
            }
        }
    }

    /// Writes the automatic note number: the next number in the text, the same number in the note.
    fn put_note_number(&mut self) -> Result<()> {
        let in_note = self
            .flows
            .iter()
            .any(|flow| matches!(flow.kind, FlowKind::Note { .. }));
        if !in_note && self.is_visible_text() {
            self.note_label = if self.note_ahead_is_endnote() {
                self.endnote_number = self.endnote_number.saturating_add(1);
                if self.endnotes_arabic {
                    self.endnote_number.to_string()
                } else {
                    roman(self.endnote_number)
                }
            } else {
                self.footnote_number = self.footnote_number.saturating_add(1);
                self.footnote_number.to_string()
            };
        }
        let label = self.note_label.clone();
        self.put_text(&label)
    }

    /// Looks a fixed distance ahead for the note that belongs to a reference mark.
    fn note_ahead_is_endnote(&self) -> bool {
        let start = self.tokens.pos;
        let end = self.tokens.data.len().min(start + 512);
        let mut ahead = Tokenizer::new(&self.tokens.data[start..end]);
        let mut in_note = false;
        while let Ok(Some(token)) = ahead.next_token() {
            match token {
                Token::Word(b"footnote", _) => in_note = true,
                Token::Word(b"ftnalt", _) => return in_note,
                Token::Text(_) | Token::Open if in_note => return false,
                _ => {}
            }
        }
        false
    }

    // ----- Sections and page geometry -----------------------------------------------------------

    fn section_word(&mut self, name: &[u8], value: i32, on: bool) -> bool {
        let twips = clamp_twips(value);
        let size = twips.max(0);
        let document_level = |section: &mut Section| match name {
            b"paperw" => section.width = size,
            b"paperh" => section.height = size,
            b"margt" => section.margins[TOP] = twips.abs(),
            b"margb" => section.margins[BOTTOM] = twips.abs(),
            b"margl" => section.margins[LEFT] = size,
            b"margr" => section.margins[RIGHT] = size,
            b"gutter" => section.gutter = size,
            _ => section.landscape = on,
        };
        match name {
            b"ansicpg" => self.codepage = (value > 0).then_some(value),
            b"mac" => self.codepage = Some(10000),
            b"pc" => self.codepage = Some(437),
            b"pca" => self.codepage = Some(850),
            b"deff" => {
                self.default_font = value;
                self.cur.chars.font = value;
            }
            b"deflang" => {
                self.default_lang = value;
                self.cur.chars.lang = value;
            }
            b"paperw" | b"paperh" | b"margt" | b"margb" | b"margl" | b"margr" | b"gutter"
            | b"landscape" => {
                document_level(&mut self.document_section);
                document_level(&mut self.section);
            }
            b"facingp" => self.even_pages_differ = on,
            b"ftnstart" => self.footnote_number = value.clamp(1, 9_999) - 1,
            b"aftnstart" => self.endnote_number = value.clamp(1, 9_999) - 1,
            b"aftnnar" | b"saftnnar" => self.endnotes_arabic = true,
            b"aftnnrlc" | b"saftnnrlc" => self.endnotes_arabic = false,
            b"sectd" => self.section = self.document_section,
            b"pgwsxn" => self.section.width = size,
            b"pghsxn" => self.section.height = size,
            b"margtsxn" => self.section.margins[TOP] = twips.abs(),
            b"margbsxn" => self.section.margins[BOTTOM] = twips.abs(),
            b"marglsxn" => self.section.margins[LEFT] = size,
            b"margrsxn" => self.section.margins[RIGHT] = size,
            b"guttersxn" => self.section.gutter = size,
            b"lndscpsxn" => self.section.landscape = on,
            b"headery" => self.section.header_offset = size,
            b"footery" => self.section.footer_offset = size,
            b"cols" => self.section.columns = value,
            b"sbknone" => self.section.continuous = true,
            b"sbkcol" | b"sbkpage" | b"sbkeven" | b"sbkodd" => self.section.continuous = false,
            b"titlepg" => self.section.title_page = on,
            _ => return false,
        }
        true
    }

    fn close_section(&mut self) {
        if self.section.title_page {
            self.title_page_sections.insert(self.section_index);
        }
        self.section_index += 1;
    }

    /// Runs before anything is added to a flow. The page layout is only known once a section shows
    /// its first content, because section properties follow the `\sect` that starts it.
    fn before_content(&mut self) -> Result<()> {
        self.place_deferred_failure()?;
        if self.flows.len() > 1 {
            return Ok(());
        }
        if self.section_break_pending || !self.layout_known {
            if self.section.columns > 1 {
                self.note(&COLUMNS_FLATTENED);
            }
            let layout = self.page_layout();
            let first = !mem::replace(&mut self.layout_known, true);
            self.section_break_pending = false;
            if first {
                self.doc.page_layout = layout;
                return Ok(());
            }
            let page = &self.doc.page_layout;
            let same_paper = (page.width_pt - layout.width_pt).abs() < 1.0
                && (page.height_pt - layout.height_pt).abs() < 1.0;
            if self.section.continuous && same_paper {
                if page.margins != layout.margins {
                    self.note(&SECTION_MARGINS);
                }
            } else {
                self.charge(2)?;
                self.flow().blocks.push(Block::SectionBreak(layout));
            }
        }
        Ok(())
    }

    fn page_layout(&mut self) -> PageLayout {
        let section = self.section;
        let default = PageLayout::default();
        let (mut width, mut height) = (points(section.width), points(section.height));
        if section.width == 0 || section.height == 0 {
            self.note(&PAGE_SIZE_ASSUMED);
            (width, height) = (default.width_pt, default.height_pt);
        }
        if section.landscape && width < height {
            mem::swap(&mut width, &mut height);
        }
        let margins = PageMargins {
            top_pt: points(section.margins[TOP]),
            right_pt: points(section.margins[RIGHT]),
            bottom_pt: points(section.margins[BOTTOM]),
            left_pt: points(section.margins[LEFT].saturating_add(section.gutter)),
        };
        let usable = width >= 72.0
            && height >= 72.0
            && margins.left_pt + margins.right_pt < width
            && margins.top_pt + margins.bottom_pt < height;
        if !usable {
            self.note(&PAGE_REPAIRED);
            return default;
        }
        PageLayout {
            width_pt: width,
            height_pt: height,
            orientation: if width > height {
                PageOrientation::Landscape
            } else {
                PageOrientation::Portrait
            },
            margins,
            header_offset_pt: points(section.header_offset),
            footer_offset_pt: points(section.footer_offset),
            ..default
        }
    }
}

/// Lower-case Roman numeral, the default numbering of endnotes.
fn roman(number: i32) -> String {
    const STEPS: [(i32, &str); 13] = [
        (1000, "m"),
        (900, "cm"),
        (500, "d"),
        (400, "cd"),
        (100, "c"),
        (90, "xc"),
        (50, "l"),
        (40, "xl"),
        (10, "x"),
        (9, "ix"),
        (5, "v"),
        (4, "iv"),
        (1, "i"),
    ];
    if !(1..=3_999).contains(&number) {
        return number.to_string();
    }
    let mut rest = number;
    let mut out = String::new();
    for (value, digits) in STEPS {
        while rest >= value {
            out.push_str(digits);
            rest -= value;
        }
    }
    out
}

fn block_has_content(block: &Block) -> bool {
    match block {
        Block::Paragraph(p) => p.inlines.iter().any(|inline| match inline {
            Inline::TextRun(run) => !run.text.trim().is_empty(),
            Inline::Tab | Inline::LineBreak => false,
            _ => true,
        }),
        _ => true,
    }
}

// ----- Paragraphs and tables --------------------------------------------------------------------

/// A cell after horizontal merging, positioned by its edges in twips.
struct PlacedCell<'d> {
    left: i32,
    right: i32,
    right_border: Option<BorderEdge>,
    def: &'d CellDef,
    blocks: Vec<Block>,
}

impl RtfParser<'_> {
    fn end_paragraph(&mut self) -> Result<()> {
        // A deleted paragraph mark joins the paragraph with the next one.
        if self.cur.dest == Dest::Content && !self.cur.chars.deleted {
            self.finish_paragraph(true, None)?;
        }
        self.cur.fresh = false;
        Ok(())
    }

    /// Moves the collected inlines into a paragraph. Without `force`, an empty paragraph is not
    /// created. `depth` overrides the table depth stated by the paragraph formatting.
    fn finish_paragraph(&mut self, force: bool, depth: Option<usize>) -> Result<()> {
        self.place_deferred_failure()?;
        let flow = self.flow();
        let has_text = !flow.inlines.is_empty() || flow.marker.is_some();
        if !force && !has_text && flow.anchored.is_empty() {
            return Ok(());
        }
        self.before_content()?;
        let cur_para = self.cur.para.clone();
        let flow = self.flow();
        let para = flow.text_para.take().unwrap_or(cur_para);
        flow.open_run = None;
        let inlines = mem::take(&mut flow.inlines);
        let marker = flow.marker.take();
        let anchored = mem::take(&mut flow.anchored);
        // Cells of an unfinished row stay together even when a paragraph forgets `\intbl`.
        let in_row = flow.levels.first().is_some_and(|l| !l.cells.is_empty());
        self.sync_tables(depth.unwrap_or(para.table_depth.max(usize::from(in_row))))?;

        if force || has_text {
            self.charge(4 + para.tabs.len())?;
            let mut style = para.style();
            style.list = self.list_item(&para, marker, !inlines.is_empty())?;
            let chars = self.cur.chars;
            let mark = self.text_style(&chars);
            self.flow().target().push(Block::Paragraph(Paragraph {
                style_name: Some("hvl-default".to_string()),
                style,
                default_text_style: TextStyle {
                    font_family: mark.font_family,
                    font_size_pt: mark.font_size_pt,
                    ..TextStyle::default()
                },
                inlines,
            }));
        }
        self.flow().target().extend(anchored);
        Ok(())
    }

    /// Opens or closes nested tables until `depth` levels are open.
    fn sync_tables(&mut self, depth: usize) -> Result<()> {
        while self.flow().levels.len() > depth {
            self.close_table()?;
        }
        while self.flow().levels.len() < depth {
            self.charge(4)?;
            self.flow().levels.push(TableLevel::default());
        }
        Ok(())
    }

    fn close_table(&mut self) -> Result<()> {
        let Some(mut level) = self.flow().levels.pop() else {
            return Ok(());
        };
        let mut rest = mem::take(&mut level.blocks);
        if !level.cells.is_empty() {
            self.note(&TABLE_REPAIRED);
            if rest.iter().any(block_has_content) {
                level.cells.push(mem::take(&mut rest));
            }
            let def = self.row_definition();
            level.rows.push(RawRow {
                cells: level.cells,
                def,
            });
        }
        if !level.rows.is_empty() {
            let table = self.build_table(level.rows)?;
            self.flow().target().push(Block::Table(table));
        }
        self.flow().target().extend(rest);
        Ok(())
    }

    fn end_cell(&mut self, depth: usize) -> Result<()> {
        let table_depth = self.cur.para.table_depth;
        let flow = self.flow();
        let mut without_intbl = Vec::new();
        if table_depth == 0
            && flow.levels.is_empty()
            && let Some(start) = flow.row_start.take()
        {
            without_intbl = flow.blocks.split_off(start.min(flow.blocks.len()));
        }
        self.sync_tables(depth)?;
        self.flow().target().extend(without_intbl);
        self.finish_paragraph(true, Some(depth))?;
        self.charge(2)?;
        if let Some(level) = self.flow().levels.last_mut() {
            let blocks = mem::take(&mut level.blocks);
            level.cells.push(blocks);
        }
        Ok(())
    }

    fn nested_depth(&mut self) -> usize {
        match self.cur.para.table_depth {
            0 | 1 => self.flow().levels.len().max(2),
            depth => depth,
        }
    }

    fn end_row(&mut self, depth: usize) -> Result<()> {
        self.finish_paragraph(false, Some(depth))?;
        self.flow().row_start = None;
        if self.flow().levels.len() < depth {
            return Ok(());
        }
        self.sync_tables(depth)?;
        let def = self.row_definition();
        self.charge(2 + 2 * def.cells.len())?;
        let Some(level) = self.flow().levels.last_mut() else {
            return Ok(());
        };
        let unfinished = mem::take(&mut level.blocks);
        let mut cells = mem::take(&mut level.cells);
        let repaired = unfinished.iter().any(block_has_content);
        if repaired {
            cells.push(unfinished);
        }
        if !cells.is_empty() {
            level.rows.push(RawRow { cells, def });
        }
        if repaired {
            self.note(&TABLE_REPAIRED);
        }
        Ok(())
    }

    /// The row definition in force. Some writers close the group that holds it before `\row`.
    fn row_definition(&self) -> Rc<RowDef> {
        if self.cur.row.cells.is_empty() {
            self.last_row.clone()
        } else {
            self.cur.row.clone()
        }
    }

    /// Row definition for modification. Copies of shared definitions are paid for from the budget.
    fn row(&mut self) -> Result<&mut RowDef> {
        if Rc::strong_count(&self.cur.row) > 1 {
            self.charge(self.cur.row.cells.len())?;
        }
        Ok(Rc::make_mut(&mut self.cur.row))
    }

    fn table_word(&mut self, name: &[u8], value: i32, on: bool) -> Result<bool> {
        let twips = clamp_twips(value);
        match name {
            b"cell" => self.end_cell(1)?,
            b"nestcell" => {
                let depth = self.nested_depth();
                self.end_cell(depth)?;
            }
            b"row" => self.end_row(1)?,
            b"nestrow" => {
                let depth = self.nested_depth();
                self.end_row(depth)?;
            }
            b"trowd" => {
                self.cur.row = Rc::default();
                let flow = self.flow();
                if flow.levels.is_empty() {
                    flow.row_start = Some(flow.blocks.len());
                }
            }
            b"cellx" => {
                if self.cur.row.cells.len() >= self.limits.max_table_columns {
                    return Err(limit("an RTF table row has too many cells"));
                }
                self.charge(1)?;
                let row = self.row()?;
                let mut cell = mem::take(&mut row.next_cell);
                cell.right = twips;
                row.cells.push(cell);
            }
            b"trleft" => self.row()?.left = twips,
            b"trgaph" => self.row()?.half_gap = twips.max(0),
            b"trrh" => self.row()?.height = twips.abs(),
            b"trhdr" => self.row()?.is_header = on,
            b"trqc" | b"trqr" => self.note(&TABLE_ALIGNMENT),
            b"trpaddt" => self.row()?.padding[TOP].value = twips,
            b"trpaddl" => self.row()?.padding[LEFT].value = twips,
            b"trpaddb" => self.row()?.padding[BOTTOM].value = twips,
            b"trpaddr" => self.row()?.padding[RIGHT].value = twips,
            b"trpaddft" => self.row()?.padding[TOP].unit = value,
            b"trpaddfl" => self.row()?.padding[LEFT].unit = value,
            b"trpaddfb" => self.row()?.padding[BOTTOM].unit = value,
            b"trpaddfr" => self.row()?.padding[RIGHT].unit = value,
            // Word swaps top and left for cells (not for rows), and every other writer copies it.
            b"clpadt" => self.row()?.next_cell.padding[LEFT].value = twips,
            b"clpadl" => self.row()?.next_cell.padding[TOP].value = twips,
            b"clpadb" => self.row()?.next_cell.padding[BOTTOM].value = twips,
            b"clpadr" => self.row()?.next_cell.padding[RIGHT].value = twips,
            b"clpadft" => self.row()?.next_cell.padding[LEFT].unit = value,
            b"clpadfl" => self.row()?.next_cell.padding[TOP].unit = value,
            b"clpadfb" => self.row()?.next_cell.padding[BOTTOM].unit = value,
            b"clpadfr" => self.row()?.next_cell.padding[RIGHT].unit = value,
            b"clmgf" => self.row()?.next_cell.horizontal = Merge::First,
            b"clmrg" => self.row()?.next_cell.horizontal = Merge::Continue,
            b"clvmgf" => self.row()?.next_cell.vertical = Merge::First,
            b"clvmrg" => self.row()?.next_cell.vertical = Merge::Continue,
            b"clvertalt" => self.row()?.next_cell.vertical_align = VerticalAlign::Top,
            b"clvertalc" => self.row()?.next_cell.vertical_align = VerticalAlign::Center,
            b"clvertalb" => self.row()?.next_cell.vertical_align = VerticalAlign::Bottom,
            b"clcbpat" => self.row()?.next_cell.fill = usize::try_from(value).unwrap_or(0),
            b"clcfpat" => self.row()?.next_cell.pattern = usize::try_from(value).unwrap_or(0),
            b"clshdng" => self.row()?.next_cell.shading = value.clamp(0, 10_000),
            b"cltxbtlr" | b"cltxtbrl" | b"cltxlrtbv" | b"cltxtbrlv" => self.note(&CELL_ROTATION),
            _ => return self.border_word(name, value),
        }
        Ok(true)
    }

    fn border_word(&mut self, name: &[u8], value: i32) -> Result<bool> {
        let target = match name {
            b"clbrdrt" => BorderTarget::Cell(TOP),
            b"clbrdrl" => BorderTarget::Cell(LEFT),
            b"clbrdrb" => BorderTarget::Cell(BOTTOM),
            b"clbrdrr" => BorderTarget::Cell(RIGHT),
            b"trbrdrt" => BorderTarget::Row(TOP),
            b"trbrdrl" => BorderTarget::Row(LEFT),
            b"trbrdrb" => BorderTarget::Row(BOTTOM),
            b"trbrdrr" => BorderTarget::Row(RIGHT),
            b"trbrdrh" => BorderTarget::Row(INSIDE_H),
            b"trbrdrv" => BorderTarget::Row(INSIDE_V),
            b"brdrt" | b"brdrb" | b"brdrl" | b"brdrr" | b"brdrbtw" | b"brdrbar" | b"box" => {
                BorderTarget::Paragraph
            }
            b"chbrdr" | b"pgbrdrt" | b"pgbrdrb" | b"pgbrdrl" | b"pgbrdrr" | b"cldglu"
            | b"cldgll" => BorderTarget::Other,
            _ if name.starts_with(b"brdr") => {
                self.border_property(name, value)?;
                return Ok(true);
            }
            _ => return Ok(false),
        };
        self.border_target = target;
        Ok(true)
    }

    fn border_property(&mut self, name: &[u8], value: i32) -> Result<()> {
        let color = usize::try_from(value)
            .ok()
            .and_then(|index| self.color(index))
            .unwrap_or(Color::BLACK);
        let edge = match self.border_target {
            BorderTarget::Cell(side) => &mut self.row()?.next_cell.borders[side],
            BorderTarget::Row(side) => &mut self.row()?.borders[side],
            BorderTarget::Paragraph => {
                if name == b"brdrs" || name == b"brdrdb" || name == b"brdrth" {
                    self.note(&PARAGRAPH_DECORATION);
                }
                return Ok(());
            }
            BorderTarget::Other => return Ok(()),
        }
        .get_or_insert_default();
        match name {
            b"brdrw" => edge.width_pt = points(value.clamp(5, 255)),
            b"brdrcf" => edge.color = color,
            b"brdrnone" | b"brdrnil" | b"brdrtbl" => edge.style = BorderStyle::None,
            _ => {
                edge.style = match name {
                    b"brdrdb" | b"brdrtriple" => BorderStyle::Double,
                    b"brdrdot" => BorderStyle::Dotted,
                    b"brdrdash" | b"brdrdashsm" | b"brdrdashd" | b"brdrdashdd" => {
                        BorderStyle::Dashed
                    }
                    b"brdrth" => BorderStyle::Thick,
                    _ => BorderStyle::Single,
                };
                if edge.width_pt <= 0.0 {
                    edge.width_pt = 0.5;
                }
            }
        }
        Ok(())
    }

    /// Lays the rows out on one column grid built from the cell edges of all rows.
    fn build_table(&mut self, rows: Vec<RawRow>) -> Result<Table> {
        let defs: Vec<Rc<RowDef>> = rows.iter().map(|row| row.def.clone()).collect();
        let mut repaired = false;
        let mut placed: Vec<Vec<PlacedCell>> = rows
            .into_iter()
            .zip(&defs)
            .map(|(row, def)| place_cells(row.cells, def, &mut repaired))
            .collect();
        align_outer_edges(&mut placed);

        let mut edges = column_edges(&placed, COLUMN_SNAP_TWIPS);
        let collapses = |edges: &[i32]| {
            placed
                .iter()
                .flatten()
                .any(|cell| column_at(edges, cell.left) == column_at(edges, cell.right))
        };
        if collapses(&edges) {
            edges = column_edges(&placed, 0);
        }
        let columns = edges.len().saturating_sub(1);
        if columns > self.limits.max_table_columns {
            return Err(limit("an RTF table has too many different column edges"));
        }

        let row_count = placed.len();
        let mut table_rows: Vec<TableRow> = Vec::with_capacity(row_count);
        // For every column: the cell that a `\clvmrg` cell starting there continues.
        let mut merges: Vec<Option<(usize, usize)>> = vec![None; columns];
        let mut cell_count = 0usize;
        for (row_index, (cells, def)) in placed.into_iter().zip(&defs).enumerate() {
            let mut out: Vec<TableCell> = Vec::with_capacity(cells.len());
            let mut next_merges = vec![None; columns];
            let mut column = 0usize;
            for cell in cells {
                let start = column_at(&edges, cell.left).max(column);
                let end = column_at(&edges, cell.right).max(start + 1).min(columns);
                if start > column {
                    out.push(filler_cell(row_index, column, start));
                }
                column = end;
                let span = end - start;

                if cell.def.vertical == Merge::Continue
                    && let Some((origin_row, origin_cell)) = merges[start]
                    && let Some(origin) = table_rows[origin_row].cells.get_mut(origin_cell)
                    && origin.col_span == span
                    && origin.row_span < 1_024
                {
                    origin.row_span += 1;
                    origin.borders.bottom = cell.def.borders[BOTTOM].or(origin.borders.bottom);
                    if cell.blocks.iter().any(block_has_content) {
                        origin.blocks.extend(cell.blocks);
                    }
                    next_merges[start] = Some((origin_row, origin_cell));
                    continue;
                }
                if cell.def.vertical != Merge::None {
                    next_merges[start] = Some((row_index, out.len()));
                }

                let inherited = |outer: usize, inside: usize, at_edge: bool| {
                    def.borders[if at_edge { outer } else { inside }]
                };
                let own = &cell.def.borders;
                let mut blocks = cell.blocks;
                if blocks.is_empty() {
                    blocks.push(Block::Paragraph(empty_paragraph()));
                }
                out.push(TableCell {
                    col_span: span,
                    borders: CellBorders {
                        top: own[TOP].or(inherited(TOP, INSIDE_H, row_index == 0)),
                        bottom: own[BOTTOM].or(inherited(
                            BOTTOM,
                            INSIDE_H,
                            row_index + 1 == row_count,
                        )),
                        left: own[LEFT].or(inherited(LEFT, INSIDE_V, start == 0)),
                        right: cell
                            .right_border
                            .or(inherited(RIGHT, INSIDE_V, end == columns)),
                    },
                    padding: CellPadding {
                        top_pt: cell.def.padding[TOP].points(),
                        right_pt: cell.def.padding[RIGHT].points(),
                        bottom_pt: cell.def.padding[BOTTOM].points(),
                        left_pt: cell.def.padding[LEFT].points(),
                    },
                    vertical_align: cell.def.vertical_align,
                    background: self.cell_background(cell.def),
                    ..TableCell::new(row_index, start, blocks)
                });
            }
            if column < columns {
                out.push(filler_cell(row_index, column, columns));
            }
            merges = next_merges;
            cell_count = cell_count.saturating_add(out.len());
            if cell_count > self.limits.max_table_cells {
                return Err(limit("an RTF table has too many cells"));
            }
            self.charge(out.len())?;
            table_rows.push(TableRow {
                name: None,
                is_header: def.is_header,
                height_pt: (def.height > 0).then(|| points(def.height)),
                cells: out,
            });
        }

        let widths = edges.windows(2).map(|pair| points(pair[1] - pair[0]));
        // Some generators write placeholder edges such as \cellx1\cellx2; they carry no width.
        let placeholder = widths.clone().sum::<f64>() < columns as f64 * 2.0;
        repaired |= placeholder;
        if repaired {
            self.note(&TABLE_REPAIRED);
        }
        let side_gap = defs
            .first()
            .and_then(|def| (def.half_gap > 0).then(|| points(def.half_gap)));
        let row_padding = defs.first().map(|def| def.padding).unwrap_or_default();
        Ok(Table {
            name: None,
            column_count: columns,
            column_widths: widths
                .map(|width| {
                    if placeholder {
                        ColumnWidth::Auto
                    } else {
                        ColumnWidth::Points(width)
                    }
                })
                .collect(),
            default_borders: CellBorders::default(),
            default_padding: CellPadding {
                top_pt: row_padding[TOP].points(),
                right_pt: row_padding[RIGHT].points().or(side_gap),
                bottom_pt: row_padding[BOTTOM].points(),
                left_pt: row_padding[LEFT].points().or(side_gap),
            },
            rows: table_rows,
        })
    }

    fn cell_background(&self, def: &CellDef) -> Option<Color> {
        let fill = self.color(def.fill);
        if def.shading == 0 {
            return fill;
        }
        let back = fill.unwrap_or(Color::WHITE);
        let front = self.color(def.pattern).unwrap_or(Color::BLACK);
        let mix = |back: u8, front: u8| {
            let mixed = i32::from(back) * (10_000 - def.shading) + i32::from(front) * def.shading;
            (mixed / 10_000) as u8
        };
        Some(Color::rgb(
            mix(back.r, front.r),
            mix(back.g, front.g),
            mix(back.b, front.b),
        ))
    }
}

fn empty_paragraph() -> Paragraph {
    Paragraph {
        style_name: Some("hvl-default".to_string()),
        ..Paragraph::default()
    }
}

/// Borderless cell that keeps later cells in their column when a row is narrower than the table.
fn filler_cell(row: usize, start: usize, end: usize) -> TableCell {
    TableCell {
        col_span: end - start,
        borders: CellBorders::none(),
        ..TableCell::new(row, start, vec![Block::Paragraph(empty_paragraph())])
    }
}

/// Gives every cell of a row its edges and joins horizontally merged cells.
fn place_cells<'d>(
    contents: Vec<Vec<Block>>,
    def: &'d RowDef,
    repaired: &mut bool,
) -> Vec<PlacedCell<'d>> {
    static UNDEFINED: CellDef = CellDef {
        right: 0,
        horizontal: Merge::None,
        vertical: Merge::None,
        borders: [None; 4],
        padding: [Padding { value: 0, unit: 0 }; 4],
        vertical_align: VerticalAlign::Top,
        fill: 0,
        pattern: 0,
        shading: 0,
    };
    *repaired |= contents.len() != def.cells.len();
    let count = contents.len().max(def.cells.len());
    let mut contents = contents.into_iter();
    let mut out: Vec<PlacedCell> = Vec::with_capacity(count);
    let mut left = def.left;
    for index in 0..count {
        let blocks = contents.next().unwrap_or_default();
        let cell = def.cells.get(index).unwrap_or(&UNDEFINED);
        let mut right = cell.right;
        if right <= left {
            *repaired = true;
            right = left.saturating_add(FALLBACK_CELL_TWIPS);
        }
        match out.last_mut() {
            Some(previous) if cell.horizontal == Merge::Continue => {
                previous.right = right;
                previous.right_border = cell.borders[RIGHT].or(previous.right_border);
                if blocks.iter().any(block_has_content) {
                    previous.blocks.extend(blocks);
                }
            }
            _ => out.push(PlacedCell {
                left,
                right,
                right_border: cell.borders[RIGHT],
                def: cell,
                blocks,
            }),
        }
        left = right;
    }
    out
}

/// Aligns row starts and ends that differ by a hair, which Word does for rows edited separately.
fn align_outer_edges(rows: &mut [Vec<PlacedCell>]) {
    let left = rows.iter().filter_map(|r| r.first()).map(|c| c.left).min();
    let right = rows.iter().filter_map(|r| r.last()).map(|c| c.right).max();
    let (Some(left), Some(right)) = (left, right) else {
        return;
    };
    for row in rows {
        if let Some(first) = row.first_mut()
            && first.left - left <= OUTER_EDGE_SNAP_TWIPS
        {
            first.left = left;
        }
        if let Some(last) = row.last_mut()
            && right - last.right <= OUTER_EDGE_SNAP_TWIPS
        {
            last.right = right;
        }
    }
}

/// Sorted column edges; edges within `tolerance` of the previous one share a column.
fn column_edges(rows: &[Vec<PlacedCell>], tolerance: i32) -> Vec<i32> {
    let mut all: Vec<i32> = rows
        .iter()
        .flatten()
        .flat_map(|cell| [cell.left, cell.right])
        .collect();
    all.sort_unstable();
    all.dedup();
    let mut edges: Vec<i32> = Vec::new();
    for edge in all {
        if edges.last().is_none_or(|last| edge - last > tolerance) {
            edges.push(edge);
        }
    }
    edges
}

fn column_at(edges: &[i32], position: i32) -> usize {
    edges
        .partition_point(|edge| *edge <= position)
        .saturating_sub(1)
}

// ----- Lists --------------------------------------------------------------------------------------

/// The marker a list paragraph shows in the source, kept until all neighbours are known.
struct Marker {
    inlines: Vec<Inline>,
    text: String,
}

const MARKER_REFERENCE: &str = "rtf-marker:";

impl RtfParser<'_> {
    fn list_item(
        &mut self,
        para: &ParaProps,
        marker: Option<Vec<Inline>>,
        has_content: bool,
    ) -> Result<Option<ListItem>> {
        let list_id = if para.list > 0 {
            para.list.to_string()
        } else {
            "legacy".to_string()
        };
        let mut item = ListItem {
            kind: ListKind::Numbered,
            level: para.list_level,
            list_id,
            marker_style: None,
        };
        if let Some(inlines) = marker {
            let probe = Paragraph {
                inlines,
                ..Paragraph::default()
            };
            if !block_has_content(&Block::Paragraph(probe.clone())) {
                return Ok(None);
            }
            self.charge(1)?;
            item.marker_style = Some(format!("{MARKER_REFERENCE}{}", self.markers.len()));
            self.markers.push(Marker {
                text: probe.plain_text().trim().to_string(),
                inlines: probe.inlines,
            });
            return Ok(Some(item));
        }

        if !has_content || (para.list <= 0 && !para.legacy_numbered) {
            return Ok(None);
        }
        const NUMBER_FORMAT_BULLET: i32 = 23;
        const NUMBER_FORMAT_NONE: i32 = 255;
        let format = self
            .overrides
            .get(&para.list)
            .and_then(|id| self.lists.get(id))
            .and_then(|levels| levels.get(usize::from(para.list_level)))
            .copied();
        match format {
            Some(NUMBER_FORMAT_NONE) => Ok(None),
            Some(NUMBER_FORMAT_BULLET) => {
                item.kind = ListKind::Bulleted;
                Ok(Some(item))
            }
            _ => {
                self.note(&LIST_NUMBER_MISSING);
                Ok(Some(item))
            }
        }
    }

    fn resolve_lists(&mut self, blocks: &mut [Block]) {
        let mut markers = mem::take(&mut self.markers);
        let mut run_number = 0;
        let mut as_text = 0;
        resolve_list_runs(blocks, &mut markers, &mut run_number, &mut as_text);
        self.markers = markers;
        for _ in 0..as_text {
            self.note(&LIST_AS_TEXT);
        }
    }
}

fn marker_reference(block: &Block) -> Option<(usize, &ListItem)> {
    let Block::Paragraph(paragraph) = block else {
        return None;
    };
    let item = paragraph.style.list.as_ref()?;
    let index = item
        .marker_style
        .as_deref()?
        .strip_prefix(MARKER_REFERENCE)?;
    Some((index.parse().ok()?, item))
}

fn resolve_list_runs(
    blocks: &mut [Block],
    markers: &mut [Marker],
    run_number: &mut usize,
    as_text: &mut usize,
) {
    let mut start = 0;
    while start < blocks.len() {
        if let Block::Table(table) = &mut blocks[start] {
            for cell in table.rows.iter_mut().flat_map(|row| &mut row.cells) {
                resolve_list_runs(&mut cell.blocks, markers, run_number, as_text);
            }
        }
        let Some((_, first)) = marker_reference(&blocks[start]) else {
            start += 1;
            continue;
        };
        let id = first.list_id.clone();
        let len = blocks[start..]
            .iter()
            .take_while(|b| marker_reference(b).is_some_and(|(_, item)| item.list_id == id))
            .count();
        *run_number += 1;
        resolve_list_run(
            &mut blocks[start..start + len],
            markers,
            &format!("{id}-{run_number}"),
            as_text,
        );
        start += len;
    }
}

/// Decides how consecutive items of one list are written. UYAP numbers lists itself, so native
/// numbering is used only when it is certain to show the numbers stored in the source: one level,
/// starting at 1, without gaps. Everything else keeps its marker as text.
fn resolve_list_run(run: &mut [Block], markers: &mut [Marker], id: &str, as_text: &mut usize) {
    let texts: Vec<(usize, u8)> = run
        .iter()
        .filter_map(marker_reference)
        .map(|(index, item)| (index, item.level))
        .collect();
    let numbering = texts
        .first()
        .and_then(|(index, _)| markers.get(*index))
        .and_then(|marker| Numbering::starting_with(&marker.text))
        .filter(|numbering| {
            texts.iter().zip(1..).all(|((index, level), number)| {
                *level == 0
                    && markers
                        .get(*index)
                        .is_some_and(|marker| marker.text == numbering.marker(number))
            })
        });

    for (block, (index, level)) in run.iter_mut().zip(texts) {
        let (Block::Paragraph(paragraph), Some(marker)) = (block, markers.get_mut(index)) else {
            continue;
        };
        let native = match &numbering {
            Some(numbering) => Some((ListKind::Numbered, numbering.style)),
            None => bullet_style(&marker.text).map(|style| (ListKind::Bulleted, style)),
        };
        paragraph.style.list = native.map(|(kind, style)| ListItem {
            kind,
            level,
            list_id: id.to_string(),
            marker_style: Some(style.to_string()),
        });
        if native.is_none() {
            *as_text += 1;
            let content = mem::take(&mut paragraph.inlines);
            paragraph.inlines = mem::take(&mut marker.inlines);
            paragraph.inlines.extend(content);
        }
    }
}

fn bullet_style(marker: &str) -> Option<&'static str> {
    Some(match marker {
        "•" | "●" | "·" => "BULLET_TYPE_ELLIPSE",
        "▪" | "■" => "BULLET_TYPE_RECTANGLE",
        "◆" | "♦" => "BULLET_TYPE_DIAMOND",
        "➢" => "BULLET_TYPE_ARROW",
        _ => return None,
    })
}

/// A numbering scheme that UYAP can reproduce.
struct Numbering {
    first: &'static str,
    suffix: &'static str,
    style: &'static str,
}

const NUMBERINGS: [Numbering; 8] = [
    Numbering {
        first: "1",
        suffix: ".",
        style: "NUMBER_TYPE_NUMBER_DOT",
    },
    Numbering {
        first: "1",
        suffix: ")",
        style: "NUMBER_TYPE_NUMBER_PARANTHESE",
    },
    Numbering {
        first: "a",
        suffix: ".",
        style: "NUMBER_TYPE_CHAR_SMALL_DOT",
    },
    Numbering {
        first: "a",
        suffix: ")",
        style: "NUMBER_TYPE_CHAR_SMALL_PARANTHESE",
    },
    Numbering {
        first: "A",
        suffix: ".",
        style: "NUMBER_TYPE_CHAR_BIG_DOT",
    },
    Numbering {
        first: "A",
        suffix: ")",
        style: "NUMBER_TYPE_CHAR_BIG_PARANTHESE",
    },
    Numbering {
        first: "I",
        suffix: ".",
        style: "NUMBER_TYPE_ROMAN_BIG_DOT",
    },
    Numbering {
        first: "i",
        suffix: ".",
        style: "NUMBER_TYPE_ROMAN_SMALL_DOT",
    },
];

impl Numbering {
    fn starting_with(marker: &str) -> Option<&'static Self> {
        NUMBERINGS
            .iter()
            .find(|numbering| numbering.marker(1) == marker)
    }

    fn marker(&self, number: i32) -> String {
        let letter = |base: u8| match u8::try_from(number) {
            // Past "z" the source and UYAP may continue differently, so such lists stay text.
            Ok(n @ 1..=26) => char::from(base + n - 1).to_string(),
            _ => String::new(),
        };
        let value = match self.first {
            "1" => number.to_string(),
            "a" => letter(b'a'),
            "A" => letter(b'A'),
            "I" => roman(number).to_uppercase(),
            _ => roman(number),
        };
        format!("{value}{}", self.suffix)
    }
}

// ----- Fields, pictures and shapes ----------------------------------------------------------------

/// Field types that show nothing in the text.
const INVISIBLE_FIELDS: &[&str] = &[
    "ADVANCE", "ASK", "DATA", "NEXT", "NEXTIF", "PRIVATE", "RD", "SET", "SKIPIF", "TA", "TC", "XE",
];

/// Field types that read files, databases or other programs.
const EXTERNAL_FIELDS: &[&str] = &[
    "DATABASE",
    "DDE",
    "DDEAUTO",
    "HTMLCONTROL",
    "IMPORT",
    "INCLUDE",
    "INCLUDEPICTURE",
    "INCLUDETEXT",
    "LINK",
];

/// Splits a field instruction into its words; quoted text stays together.
fn field_arguments(instruction: &str) -> Vec<String> {
    let mut words = Vec::new();
    let mut word = String::new();
    let mut quoted = false;
    let mut started = false;
    for ch in instruction.chars() {
        match ch {
            '"' | '“' | '”' => {
                quoted = !quoted;
                started = true;
            }
            _ if ch.is_whitespace() && !quoted => {
                if mem::take(&mut started) {
                    words.push(mem::take(&mut word));
                }
            }
            _ if ch.is_control() => {}
            _ => {
                started = true;
                word.push(ch);
            }
        }
    }
    if started {
        words.push(word);
    }
    words
}

fn hyperlink_target(arguments: &[String]) -> String {
    let mut target = String::new();
    let mut anchor = None;
    let mut words = arguments.iter().skip(1);
    while let Some(word) = words.next() {
        match word.as_str() {
            "\\l" => anchor = words.next(),
            "\\o" | "\\t" => {
                words.next();
            }
            switch if switch.starts_with('\\') && !switch.starts_with("\\\\") => {}
            _ if target.is_empty() => target.clone_from(word),
            _ => {}
        }
    }
    if let Some(anchor) = anchor {
        target.push('#');
        target.push_str(anchor);
    }
    target
}

impl RtfParser<'_> {
    fn classify_field(&mut self) -> Result<()> {
        let Some(field) = self.fields.last() else {
            return Ok(());
        };
        let complete = field.instruction.len() < MAX_CAPTURED_CHARS;
        let arguments = field_arguments(&field.instruction);
        let name = arguments
            .first()
            .map(|name| name.to_ascii_uppercase())
            .unwrap_or_default();
        let mut link = None;
        let kind = match name.as_str() {
            "PAGE" => FieldKind::PageNumber,
            "NUMPAGES" | "SECTIONPAGES" | "PAGEREF" | "TOC" | "INDEX" => FieldKind::PageDependent,
            "SYMBOL" => FieldKind::Symbol,
            "FORMCHECKBOX" => FieldKind::Checkbox,
            "HYPERLINK" => {
                let target = hyperlink_target(&arguments);
                if complete && !target.is_empty() {
                    self.charge(1)?;
                    self.links.push(target);
                    link = Some(self.links.len() - 1);
                }
                FieldKind::Link
            }
            name if INVISIBLE_FIELDS.contains(&name) => FieldKind::Invisible,
            name => {
                if EXTERNAL_FIELDS.contains(&name) {
                    self.note(&EXTERNAL_BLOCKED);
                }
                FieldKind::Unknown
            }
        };
        if let Some(field) = self.fields.last_mut() {
            field.kind = kind;
            field.link = link;
        }
        Ok(())
    }

    fn close_field(&mut self) -> Result<()> {
        self.place_deferred_failure()?;
        self.cur.dest = Dest::Content;
        let Some(field) = self.fields.pop() else {
            return Ok(());
        };
        let shown = self.emitted != field.emitted_before;
        match field.kind {
            FieldKind::PageNumber if self.page_kind().is_some() => self.put_page_number(),
            FieldKind::Invisible => Ok(()),
            FieldKind::Link => Ok(()),
            FieldKind::Symbol if !shown => self.put_symbol_field(&field.instruction),
            FieldKind::Checkbox if !shown => {
                let state = field
                    .form_value
                    .filter(|value| matches!(value, 0 | 1))
                    .unwrap_or(field.form_default);
                self.put_text(if state == 1 { "☒" } else { "☐" })
            }
            _ if !shown => self.put_unsupported(&FIELD_EMPTY, "field", "no stored result"),
            FieldKind::PageNumber | FieldKind::PageDependent => {
                self.note(&PAGE_FIELD_FROZEN);
                Ok(())
            }
            _ => {
                self.note(&FIELD_FROZEN);
                Ok(())
            }
        }
    }

    /// `SYMBOL 109 \f "Symbol"` names its character only in the instruction.
    fn put_symbol_field(&mut self, instruction: &str) -> Result<()> {
        let arguments = field_arguments(instruction);
        let code = arguments.get(1).and_then(|word| {
            match word.strip_prefix("0x").or_else(|| word.strip_prefix("0X")) {
                Some(hex) => u32::from_str_radix(hex, 16).ok(),
                None => word.parse().ok(),
            }
        });
        let Some(code) = code else {
            return self.put_unsupported(&FIELD_EMPTY, "field", "unreadable symbol code");
        };
        let font = arguments
            .iter()
            .position(|word| word.eq_ignore_ascii_case("\\f"))
            .and_then(|at| arguments.get(at + 1))
            .map(String::as_str)
            .unwrap_or_default();
        let kind = font_kind(font, None);
        match u8::try_from(code) {
            Ok(byte) if kind != FontKind::Text => self.put_symbol(kind, byte),
            Ok(byte) if byte >= 0x80 => self.put_bytes(&[byte]),
            _ => self.single_unicode_char(code),
        }
    }

    fn picture_word(&mut self, name: &[u8], value: i32) {
        let Some(picture) = &mut self.picture else {
            return;
        };
        let twips = clamp_twips(value);
        match name {
            b"pngblip" => picture.format = PictureFormat::Png,
            b"jpegblip" => picture.format = PictureFormat::Jpeg,
            b"picw" => picture.pixel_width = value,
            b"pich" => picture.pixel_height = value,
            b"picwgoal" => picture.goal_width = twips,
            b"pichgoal" => picture.goal_height = twips,
            b"picscalex" => picture.scale_x = Some(value),
            b"picscaley" => picture.scale_y = Some(value),
            b"piccropt" => picture.crop[TOP] = twips,
            b"piccropl" => picture.crop[LEFT] = twips,
            b"piccropb" => picture.crop[BOTTOM] = twips,
            b"piccropr" => picture.crop[RIGHT] = twips,
            _ => {}
        }
    }

    fn push_picture_hex(&mut self, bytes: &[u8]) -> Result<()> {
        let Some(picture) = &mut self.picture else {
            return Ok(());
        };
        for byte in bytes.iter().filter(|b| !b.is_ascii_whitespace()) {
            match (hex_value(*byte), picture.high_nibble.take()) {
                (Some(low), Some(high)) => picture.data.push(high << 4 | low),
                (Some(high), None) => picture.high_nibble = Some(high),
                (None, _) => picture.malformed = true,
            }
        }
        self.check_picture_size()
    }

    fn check_picture_size(&self) -> Result<()> {
        let size = self.picture.as_ref().map_or(0, |p| p.data.len());
        if size > self.limits.max_image_bytes {
            return Err(limit(
                "an RTF picture is larger than the configured maximum",
            ));
        }
        Ok(())
    }

    fn shape_word(&mut self, name: &[u8], value: i32) {
        let Some(shape) = self.shapes.last_mut() else {
            return;
        };
        let twips = clamp_twips(value);
        match name {
            b"shpleft" => shape.bounds[0] = twips,
            b"shptop" => shape.bounds[1] = twips,
            b"shpright" => shape.bounds[2] = twips,
            b"shpbottom" => shape.bounds[3] = twips,
            b"dpline" => shape.kind = Some(SHAPE_LINE),
            b"dprect" | b"dproundr" => shape.kind = Some(SHAPE_RECTANGLE),
            _ => {}
        }
    }

    fn apply_shape_property(&mut self) {
        let text = mem::take(&mut self.label);
        let is_name = self.cur.dest == Dest::Label(Label::ShapeProperty);
        let Some(shape) = self.shapes.last_mut() else {
            return;
        };
        if is_name {
            shape.property = text.trim().to_string();
            return;
        }
        let fixed_point = || text.trim().parse::<f64>().unwrap_or(0.0) / 65_536.0;
        match shape.property.as_str() {
            "shapeType" => shape.kind = text.trim().parse().ok(),
            "cropFromTop" => shape.crop[TOP] = fixed_point(),
            "cropFromLeft" => shape.crop[LEFT] = fixed_point(),
            "cropFromBottom" => shape.crop[BOTTOM] = fixed_point(),
            "cropFromRight" => shape.crop[RIGHT] = fixed_point(),
            "rotation" => shape.rotated = fixed_point() % 360.0 != 0.0,
            "gtextUNICODE" => shape.word_art = Some(clean_label(&text)),
            _ => {}
        }
    }

    fn close_shape(&mut self) -> Result<()> {
        let Some(mut shape) = self.shapes.pop() else {
            return Ok(());
        };
        self.cur.dest = Dest::Content;
        if let Some(parent) = self.shapes.last_mut() {
            parent.has_children = true;
        }
        if let Some(picture) = shape.picture.take() {
            if shape.rotated {
                self.note(&SHAPE_ROTATION);
            }
            return self.place_picture(&picture, Some(&shape));
        }
        if shape.has_text || shape.has_children {
            let outlined = !matches!(shape.kind, None | Some(SHAPE_TEXT_BOX));
            if shape.has_text && outlined && self.is_visible_text() {
                self.note(&LINE_OR_BOX);
            }
            return Ok(());
        }
        if let Some(text) = shape.word_art.filter(|text| !text.is_empty()) {
            if self.is_visible_text() {
                self.note(&DRAWING);
            }
            return self.put_inline(Inline::Unsupported(UnsupportedElement {
                source_tag: "shp".to_string(),
                reason: "word art".to_string(),
                fallback_text: Some(text),
            }));
        }
        match shape.kind {
            Some(
                SHAPE_RECTANGLE
                | SHAPE_ROUND_RECTANGLE
                | SHAPE_LINE
                | SHAPE_CONNECTOR
                | SHAPE_TEXT_BOX,
            ) => {
                if self.is_visible_text() {
                    self.note(&LINE_OR_BOX);
                    self.emitted += 1;
                }
                Ok(())
            }
            Some(SHAPE_PICTURE_FRAME) => {
                self.put_unsupported(&IMAGE_DAMAGED, "shp", "picture without data")
            }
            _ => self.put_unsupported(&DRAWING, "shp", "drawing"),
        }
    }

    /// Reports a `\shppict` picture that could not be read and had no usable `\nonshppict` twin.
    fn place_deferred_failure(&mut self) -> Result<()> {
        if self.picture_in_fallback_pair {
            return Ok(());
        }
        match self.deferred_failure.take() {
            Some(failure) => {
                let dest = mem::replace(&mut self.cur.dest, Dest::Content);
                let result = self.put_unsupported(failure.notice, "pict", failure.reason);
                self.cur.dest = dest;
                result
            }
            None => Ok(()),
        }
    }

    fn place_picture(&mut self, picture: &Picture, shape: Option<&Shape>) -> Result<()> {
        self.cur.dest = Dest::Content;
        if !self.is_visible_text() {
            self.note(if self.cur.chars.deleted {
                &DELETED_TEXT
            } else {
                &HIDDEN_TEXT
            });
            return Ok(());
        }

        let goal = |goal: i32, pixels: i32, actual: u32| -> f64 {
            // Without a goal size the picture shows at 96 dpi, which is 15 twips per pixel.
            let pixels = if pixels > 0 {
                f64::from(pixels)
            } else {
                f64::from(actual)
            };
            if goal > 0 {
                f64::from(goal)
            } else {
                pixels * 15.0
            }
        };
        let crop = match shape {
            Some(shape) => shape.crop,
            None => {
                let part = |crop: i32, goal: i32| {
                    if goal > 0 {
                        f64::from(crop) / f64::from(goal)
                    } else {
                        0.0
                    }
                };
                [
                    part(picture.crop[TOP], picture.goal_height),
                    part(picture.crop[LEFT], picture.goal_width),
                    part(picture.crop[BOTTOM], picture.goal_height),
                    part(picture.crop[RIGHT], picture.goal_width),
                ]
            }
        }
        .map(|part| part.clamp(0.0, 1.0));
        let cropped = crop.iter().any(|part| *part > 0.000_1)
            && crop[LEFT] + crop[RIGHT] < 0.99
            && crop[TOP] + crop[BOTTOM] < 0.99;
        let crop = if cropped { crop } else { [0.0; 4] };

        let (resource_id, pixel_width, pixel_height) = match self.load_image(picture, crop)? {
            Ok(image) => image,
            Err(failure) => {
                if self.picture_in_fallback_pair {
                    self.deferred_failure = Some(failure);
                    return Ok(());
                }
                self.deferred_failure = None;
                return self.put_unsupported(failure.notice, "pict", failure.reason);
            }
        };
        self.deferred_failure = None;
        self.picture_fallback_expected = self.picture_in_fallback_pair;

        let bounds = shape.map(|shape| shape.bounds).unwrap_or_default();
        let (box_width, box_height) = (bounds[2] - bounds[0], bounds[3] - bounds[1]);
        let (width, height) = if box_width > 0 && box_height > 0 {
            (f64::from(box_width), f64::from(box_height))
        } else {
            let scale = |scale: Option<i32>| match scale {
                Some(percent) if percent > 0 => f64::from(percent.min(10_000)) / 100.0,
                _ => 1.0,
            };
            (
                goal(picture.goal_width, picture.pixel_width, pixel_width)
                    * (1.0 - crop[LEFT] - crop[RIGHT])
                    * scale(picture.scale_x),
                goal(picture.goal_height, picture.pixel_height, pixel_height)
                    * (1.0 - crop[TOP] - crop[BOTTOM])
                    * scale(picture.scale_y),
            )
        };
        let length =
            |twips: f64| twips.clamp(TWIPS_PER_POINT, f64::from(MAX_TWIPS)) / TWIPS_PER_POINT;
        self.put_inline(Inline::Image(ImageElement {
            resource_id,
            width_pt: length(width),
            height_pt: length(height),
            anchor: match shape {
                Some(_) => ImageAnchor::Floating {
                    horizontal_pt: points(bounds[0]),
                    vertical_pt: points(bounds[1]),
                    wrap_mode: "shape".to_string(),
                },
                None => ImageAnchor::Inline,
            },
            alt_text: None,
        }))
    }

    /// Decodes a picture completely, so damaged data never reaches the output, and stores it once.
    /// The outer error is a violated limit; the inner one is a picture that cannot be used.
    fn load_image(
        &mut self,
        picture: &Picture,
        crop: [f64; 4],
    ) -> Result<std::result::Result<(String, u32, u32), ImageFailure>> {
        let damaged = |reason| {
            Ok(Err(ImageFailure {
                notice: &IMAGE_DAMAGED,
                reason,
            }))
        };
        let raw = picture.data.as_slice();
        let format = match image::guess_format(raw) {
            Ok(format) => format,
            Err(_) if picture.format == PictureFormat::Other && !raw.is_empty() => {
                return Ok(Err(ImageFailure {
                    notice: &IMAGE_FORMAT,
                    reason: "unsupported picture format",
                }));
            }
            Err(_) => return damaged("unreadable picture data"),
        };
        if picture.malformed || picture.high_nibble.is_some() {
            return damaged("malformed picture data");
        }

        let mut hasher = Sha256::new();
        hasher.update(raw);
        for part in crop {
            hasher.update(part.to_le_bytes());
        }
        let key: [u8; 32] = hasher.finalize().into();
        if let Some(known) = self.image_cache.get(&key) {
            return Ok(Ok(known.clone()));
        }

        let mut limits = image::Limits::default();
        limits.max_image_width = Some(self.limits.max_image_dimension);
        limits.max_image_height = Some(self.limits.max_image_dimension);
        limits.max_alloc = Some(
            self.limits
                .max_image_pixels
                .saturating_mul(8)
                .min(512 * 1024 * 1024),
        );
        let mut reader = image::ImageReader::with_format(Cursor::new(raw), format);
        reader.limits(limits);
        let mut decoder = match reader.into_decoder() {
            Ok(decoder) => decoder,
            Err(image::ImageError::Limits(_)) => {
                return Err(limit("an RTF picture has too many pixels"));
            }
            Err(_) => return damaged("unreadable picture header"),
        };
        let (width, height) = decoder.dimensions();
        let pixels = u64::from(width) * u64::from(height);
        self.image_pixels = self.image_pixels.saturating_add(pixels);
        if pixels > self.limits.max_image_pixels
            || width > self.limits.max_image_dimension
            || height > self.limits.max_image_dimension
            || self.image_pixels > self.limits.max_image_pixels.saturating_mul(8)
        {
            return Err(limit("the pictures in the RTF file have too many pixels"));
        }
        let orientation = decoder.orientation().unwrap_or(Orientation::NoTransforms);
        // Decoders accept JPEG data that stops early; the end marker shows whether it is complete.
        let complete = format != image::ImageFormat::Jpeg
            || raw.windows(2).rev().any(|pair| pair == [0xFF, 0xD9]);
        let mut decoded = match image::DynamicImage::from_decoder(decoder) {
            Ok(decoded) if complete => decoded,
            _ => return damaged("damaged picture data"),
        };

        let untouched = matches!(format, image::ImageFormat::Png | image::ImageFormat::Jpeg)
            && crop == [0.0; 4]
            && orientation == Orientation::NoTransforms;
        let (bytes, media_type) = if untouched {
            (raw.to_vec(), format.to_mime_type())
        } else {
            decoded.apply_orientation(orientation);
            let (width, height) = (f64::from(decoded.width()), f64::from(decoded.height()));
            decoded = decoded.crop_imm(
                (width * crop[LEFT]).round() as u32,
                (height * crop[TOP]).round() as u32,
                (width * (1.0 - crop[LEFT] - crop[RIGHT])).round().max(1.0) as u32,
                (height * (1.0 - crop[TOP] - crop[BOTTOM])).round().max(1.0) as u32,
            );
            let mut png = Cursor::new(Vec::new());
            if decoded.write_to(&mut png, image::ImageFormat::Png).is_err() {
                return damaged("picture could not be re-encoded");
            }
            (png.into_inner(), image::ImageFormat::Png.to_mime_type())
        };

        self.image_bytes = self.image_bytes.saturating_add(bytes.len());
        if bytes.len() > self.limits.max_image_bytes
            || self.image_bytes > self.limits.max_total_image_bytes
        {
            return Err(limit("the pictures in the RTF file are too large"));
        }
        let sha256_hex = format!("{:x}", Sha256::digest(&bytes));
        let (pixel_width, pixel_height) = (decoded.width(), decoded.height());
        let id = self.doc.add_resource_dedup(ImageResource {
            id: format!("img-{}", &sha256_hex[..16]),
            sha256_hex,
            media_type: media_type.to_string(),
            bytes,
            pixel_width,
            pixel_height,
        });
        let image = (id, pixel_width, pixel_height);
        self.image_cache.insert(key, image.clone());
        Ok(Ok(image))
    }

    // ----- Final assembly ---------------------------------------------------------------------

    fn finish(&mut self) -> Result<Document> {
        self.finish_flow()?;
        if !self.layout_known {
            self.doc.page_layout = self.page_layout();
        }
        self.close_section();

        let mut body = mem::take(&mut self.flow().blocks);
        for (title, notes) in [
            (
                "--- Dipnotlar / Footnotes ---",
                mem::take(&mut self.footnotes),
            ),
            (
                "--- Sonnotlar / Endnotes ---",
                mem::take(&mut self.endnotes),
            ),
        ] {
            if notes.iter().any(block_has_content) {
                self.note(&NOTES_APPENDED);
                body.push(Block::Paragraph(Paragraph::from_text(title)));
                body.extend(notes);
            }
        }
        self.resolve_lists(&mut body);
        self.doc.body = body;
        self.doc.headers = self.assemble_pages(HeaderFooterKind::Header);
        self.doc.footers = self.assemble_pages(HeaderFooterKind::Footer);

        let names: HashMap<i32, String> = self
            .styles
            .iter()
            .map(|style| (style.id, style.definition.name.clone()))
            .collect();
        self.doc.styles = mem::take(&mut self.styles)
            .into_iter()
            .map(|style| StyleDefinition {
                based_on: style.based_on.and_then(|id| names.get(&id).cloned()),
                ..style.definition
            })
            .collect();
        Ok(mem::take(&mut self.doc))
    }

    fn assemble_pages(&mut self, kind: HeaderFooterKind) -> Vec<HeaderFooterSection> {
        let mut chosen: Vec<HeaderFooterSection> = Vec::new();
        let mut contents: Vec<String> = Vec::new();
        let mut skips_first_page = false;
        for mut page in mem::take(&mut self.pages) {
            if page.kind != kind {
                self.pages.push(page);
                continue;
            }
            let active = match page.pages {
                PageSet::All => true,
                PageSet::Even => self.even_pages_differ,
                PageSet::First => self.title_page_sections.contains(&page.section),
            };
            if !active {
                self.note(&HEADER_INACTIVE);
                continue;
            }
            self.resolve_lists(&mut page.blocks);
            // Sections often repeat one header with slightly different tab stops.
            let mut content = String::new();
            describe_content(&page.blocks, &mut content);
            if contents.contains(&content) {
                continue;
            }
            contents.push(content);
            let after_title_page = page.pages != PageSet::First
                && page.section == 0
                && self.title_page_sections.contains(&0);
            skips_first_page |= after_title_page;
            chosen.push(HeaderFooterSection {
                kind,
                start_page: if after_title_page { 2 } else { 1 },
                blocks: page.blocks,
            });
        }
        // Only headers have a start page in UDF; a footer also shows on the title page.
        if chosen.len() > 1 || (skips_first_page && kind == HeaderFooterKind::Footer) {
            self.note(&HEADER_VARIANTS);
        }
        chosen
    }
}

/// Text and pictures of a header, without its formatting.
fn describe_content(blocks: &[Block], out: &mut String) {
    for block in blocks {
        match block {
            Block::Paragraph(paragraph) => {
                out.push_str(&paragraph.plain_text());
                for inline in &paragraph.inlines {
                    match inline {
                        Inline::Image(image) => out.push_str(&image.resource_id),
                        Inline::Field(field) => out.push_str(&field.name),
                        _ => {}
                    }
                }
                out.push('\n');
            }
            Block::Table(table) => {
                for cell in table.rows.iter().flat_map(|row| &row.cells) {
                    describe_content(&cell.blocks, out);
                }
            }
            _ => {}
        }
    }
}

const SHAPE_RECTANGLE: i32 = 1;
const SHAPE_ROUND_RECTANGLE: i32 = 2;
const SHAPE_LINE: i32 = 20;
const SHAPE_CONNECTOR: i32 = 32;
const SHAPE_PICTURE_FRAME: i32 = 75;
const SHAPE_TEXT_BOX: i32 = 202;

// ----- Sanitizer for the local renderer -----------------------------------------------------------

/// `\*` destinations the renderer needs; it also picks spacing rules by the `generator` name.
/// All others are dropped: this covers `\template`, linked data sources, embedded fonts, form
/// macros and anything unknown.
const RENDER_STARRED: &[&[u8]] = &[
    b"aftnsep",
    b"aftnsepc",
    b"background",
    b"cs",
    b"do",
    b"ds",
    b"falt",
    b"ffl",
    b"fldinst",
    b"footnote",
    b"formfield",
    b"ftnsep",
    b"ftnsepc",
    b"generator",
    b"listoverridetable",
    b"listpicture",
    b"listtable",
    b"moMath",
    b"moMathPara",
    b"nesttableprops",
    b"panose",
    b"picprop",
    b"pn",
    b"pnseclvl",
    b"shpinst",
    b"shppict",
    b"ts",
    b"ud",
];

/// Destinations dropped even without `\*`.
const RENDER_DROPPED: &[&[u8]] = &[
    b"datafield",
    b"ffentrymcr",
    b"ffexitmcr",
    b"filetbl",
    b"hlinkbase",
    b"info",
    b"linkval",
    b"nextfile",
    b"objalias",
    b"objclass",
    b"objdata",
    b"objname",
    b"objsect",
    b"template",
];

/// Fields the renderer may evaluate itself: they only use the document's own pages and characters.
/// Every other field keeps its stored result as plain text, which also stops `DATE` or `FILENAME`
/// from showing a value that was never in the document.
const RENDER_FIELDS: &[&str] = &[
    "FORMCHECKBOX",
    "FORMDROPDOWN",
    "NUMPAGES",
    "PAGE",
    "SECTIONPAGES",
    "SYMBOL",
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ScanKind {
    Plain,
    Field,
    FieldInstruction,
    Object,
    ShapeProperty,
    ShapeName,
    ShapeValue,
}

struct ScanFrame {
    start: usize,
    kind: ScanKind,
    /// Position of a `\*` that waits for its word.
    star: Option<usize>,
    fresh: bool,
    dropped: bool,
    /// Set when only the rest of the group goes away because its content had already started.
    cut: Option<usize>,
    cut_short: bool,
    /// Instruction, shape property name or shape property value found in this group.
    text: String,
    value: String,
    /// Part of `text` or `value` was written with character codes or has two versions.
    disguised: bool,
    /// `\field` and `\fldrslt` words that go away together with an unsafe instruction.
    words: Vec<(usize, usize)>,
    safe_field: bool,
    visible_before: usize,
    has_result: bool,
}

impl ScanFrame {
    fn drop_from(&mut self, at: usize) {
        self.dropped = true;
        self.cut = (!self.fresh).then_some(at);
        self.cut_short = !self.fresh;
    }
}

#[derive(Default)]
struct ScanReport {
    /// Byte ranges to leave out, in no particular order.
    removed: Vec<(usize, usize)>,
    /// End of the document group, or the end of the data when groups are left open.
    end: usize,
    truncated: bool,
}

/// Returns an inert copy of the RTF source that is safe to hand to the local renderer:
/// no active content and no reference that would read a file or the network.
pub fn sanitize_rtf_for_rendering(
    bytes: &[u8],
    limits: &SecurityLimits,
    diagnostics: &mut DiagnosticCollector,
) -> Result<Vec<u8>> {
    let data = rtf_payload(bytes, limits)?;
    let mut notes = Notes::default();
    let mut report = scan_active_content(data, limits, &mut notes)?;
    report.removed.sort_unstable();

    let mut out = Vec::with_capacity(data.len());
    let mut open_groups = 0usize;
    let mut tokens = Tokenizer::new(data);
    let mut removed = report.removed.iter().peekable();
    while tokens.pos < report.end {
        while let Some((_, end)) = removed.peek()
            && *end <= tokens.pos
        {
            removed.next();
        }
        if let Some((start, end)) = removed.peek()
            && *start <= tokens.pos
        {
            tokens.pos = *end;
            continue;
        }
        let Some(token) = tokens.next_token()? else {
            break;
        };
        match token {
            Token::Open => open_groups += 1,
            Token::Close => open_groups = open_groups.saturating_sub(1),
            _ => {}
        }
        write_token(&mut out, token);
    }
    out.extend(std::iter::repeat_n(b'}', open_groups));

    // Read the copy back as a new document: it must be complete and have nothing left to remove.
    let check = scan_active_content(&out, limits, &mut Notes::default())?;
    let is_whole = out.starts_with(b"{\\rtf") && !check.truncated && check.end == out.len();
    if !is_whole || !check.removed.is_empty() {
        return Err(limit("active RTF content could not be removed safely"));
    }
    notes.emit(diagnostics);
    Ok(out)
}

/// Writes tokens in one canonical form, so the renderer cannot read them differently than this scan.
fn write_token(out: &mut Vec<u8>, token: Token<'_>) {
    match token {
        Token::Open => out.push(b'{'),
        Token::Close => out.push(b'}'),
        Token::Word(name, param) => {
            out.push(b'\\');
            out.extend_from_slice(name);
            if let Some(param) = param {
                out.extend_from_slice(param.to_string().as_bytes());
            }
            out.push(b' ');
        }
        Token::Symbol(b'\n') => out.extend_from_slice(b"\\par "),
        Token::Symbol(symbol) => out.extend_from_slice(&[b'\\', symbol]),
        Token::Hex(byte) => out.extend_from_slice(format!("\\'{byte:02x}").as_bytes()),
        Token::BadHex => out.push(b'?'),
        Token::Text(text) => out.extend_from_slice(text),
        Token::Binary(data) => {
            out.extend_from_slice(format!("\\bin{} ", data.len()).as_bytes());
            out.extend_from_slice(data);
        }
    }
}

fn scan_active_content(
    data: &[u8],
    limits: &SecurityLimits,
    notes: &mut Notes,
) -> Result<ScanReport> {
    let here = || "document".to_string();
    let mut tokens = Tokenizer::new(data);
    let mut frames: Vec<ScanFrame> = Vec::new();
    let mut report = ScanReport {
        end: data.len(),
        ..ScanReport::default()
    };
    let mut visible = 0usize;
    loop {
        let start = tokens.pos;
        let Some(token) = tokens.next_token()? else {
            break;
        };
        let end = tokens.pos;
        match token {
            Token::Open => {
                if frames.len() >= limits.max_xml_depth {
                    return Err(limit("RTF groups are nested too deeply"));
                }
                let outer = frames.last_mut().map(|frame| {
                    frame.fresh = false;
                    (frame.dropped, frame.cut_short)
                });
                let (dropped, cut_short) = outer.unwrap_or_default();
                frames.push(ScanFrame {
                    start,
                    kind: ScanKind::Plain,
                    star: None,
                    fresh: true,
                    dropped,
                    cut: None,
                    cut_short,
                    text: String::new(),
                    value: String::new(),
                    disguised: false,
                    words: Vec::new(),
                    safe_field: false,
                    visible_before: visible,
                    has_result: false,
                });
            }
            Token::Close => {
                close_scan_frame(
                    &mut frames,
                    (start, end),
                    visible,
                    &mut report.removed,
                    notes,
                );
                if frames.is_empty() {
                    report.end = end;
                    break;
                }
            }
            Token::Symbol(b'*') => {
                if let Some(frame) = frames.last_mut() {
                    frame.star = Some(start);
                }
            }
            Token::Word(name, param) => {
                scan_word(&mut frames, name, (start, end), &mut report.removed, notes);
                if matches!(name, b"pict" | b"shp" | b"do")
                    && frames.last().is_some_and(|frame| !frame.dropped)
                {
                    visible += 1;
                }
                if name == b"u" {
                    // Editors keep the low 16 bits only, so `\u65616` is also a "P".
                    let unit = param.unwrap_or(0).rem_euclid(0x1_0000) as u32;
                    let ch = char::from_u32(unit).unwrap_or(char::REPLACEMENT_CHARACTER);
                    let text = ch.encode_utf8(&mut [0; 4]).to_string();
                    visible += scan_text(&mut frames, &text, true, notes);
                }
            }
            Token::Hex(byte) => {
                let text = char::from(byte).to_string();
                visible += scan_text(&mut frames, &text, true, notes);
            }
            Token::Text(text) => {
                visible += scan_text(&mut frames, &String::from_utf8_lossy(text), false, notes);
            }
            Token::Symbol(b'\\') => visible += scan_text(&mut frames, "\\", false, notes),
            Token::Symbol(_) | Token::BadHex | Token::Binary(_) => {}
        }
    }

    if !frames.is_empty() {
        notes.add(&TRUNCATED, here);
        report.truncated = true;
        while !frames.is_empty() {
            let close = (data.len(), data.len());
            close_scan_frame(&mut frames, close, visible, &mut report.removed, notes);
        }
    } else if let Some(notice) = trailing_notice(&data[report.end..]) {
        notes.add(notice, here);
    }
    Ok(report)
}

/// Hands text to the group that collects it. Returns 1 when the text would be visible.
fn scan_text(frames: &mut [ScanFrame], text: &str, coded: bool, notes: &mut Notes) -> usize {
    if let Some(frame) = frames.last_mut() {
        frame.fresh = false;
    }
    let mut collector = None;
    for (index, frame) in frames.iter().enumerate().rev() {
        match frame.kind {
            ScanKind::FieldInstruction => collector = Some((index, false)),
            ScanKind::ShapeName => collector = index.checked_sub(1).map(|at| (at, false)),
            ScanKind::ShapeValue => collector = index.checked_sub(1).map(|at| (at, true)),
            _ => continue,
        }
        break;
    }
    if let Some((index, is_value)) = collector {
        let frame = &mut frames[index];
        frame.disguised |= coded;
        push_capped(
            if is_value {
                &mut frame.value
            } else {
                &mut frame.text
            },
            text,
        );
        return 0;
    }
    if text.trim().is_empty() {
        return 0;
    }
    match frames.last() {
        Some(frame) if frame.dropped => {
            if frame.cut_short {
                notes.add(&SKIPPED_TEXT, || "document".to_string());
            }
            0
        }
        _ => 1,
    }
}

fn scan_word(
    frames: &mut [ScanFrame],
    name: &[u8],
    span: (usize, usize),
    removed: &mut Vec<(usize, usize)>,
    notes: &mut Notes,
) {
    let here = || "document".to_string();
    let Some((frame, outer)) = frames.split_last_mut() else {
        return;
    };
    let star = frame.star.take();
    if frame.dropped {
        return;
    }
    let at = star.unwrap_or(span.0);
    if matches!(name, b"field" | b"upr" | b"ud") {
        for frame in outer.iter_mut() {
            frame.disguised |= frame.kind != ScanKind::Plain;
        }
    }
    if star.is_some() && !RENDER_STARRED.contains(&name) || RENDER_DROPPED.contains(&name) {
        if name == b"template" || name == b"filetbl" || name == b"hlinkbase" {
            notes.add(&EXTERNAL_BLOCKED, here);
        }
        frame.drop_from(at);
        return;
    }
    match name {
        b"field" => {
            frame.kind = ScanKind::Field;
            frame.words.push(span);
        }
        b"fldinst" => {
            if outer.last().is_some_and(|f| f.kind == ScanKind::Field) {
                frame.kind = ScanKind::FieldInstruction;
            } else {
                frame.drop_from(at);
            }
        }
        b"fldrslt" => match outer.last_mut() {
            Some(field) if field.kind == ScanKind::Field => field.words.push(span),
            _ => removed.push(span),
        },
        b"object" => {
            frame.kind = ScanKind::Object;
            notes.add(&OBJECT_NOT_OPENED, here);
            removed.push(span);
        }
        b"result" => {
            if let Some(object) = outer.last_mut().filter(|f| f.kind == ScanKind::Object) {
                object.has_result = true;
            }
            removed.push(span);
        }
        b"linkself" | b"rsltpict" | b"rsltbmp" | b"rslttxt" | b"rsltrtf" | b"rslthtml"
        | b"rsltmerge" => removed.push(span),
        _ if name.starts_with(b"obj") => removed.push(span),
        b"sp" => frame.kind = ScanKind::ShapeProperty,
        b"sn" | b"sv" => match outer.last() {
            Some(property) if property.kind == ScanKind::ShapeProperty => {
                frame.kind = if name == b"sn" {
                    ScanKind::ShapeName
                } else {
                    ScanKind::ShapeValue
                };
            }
            _ => frame.drop_from(at),
        },
        b"deleted" | b"revised" => notes.add(&TRACKED_CHANGES_RENDERED, here),
        _ => {}
    }
    frame.fresh = false;
}

fn close_scan_frame(
    frames: &mut Vec<ScanFrame>,
    close: (usize, usize),
    visible: usize,
    removed: &mut Vec<(usize, usize)>,
    notes: &mut Notes,
) {
    let here = || "document".to_string();
    let Some(mut frame) = frames.pop() else {
        return;
    };
    let inside_dropped = frames.last().is_some_and(|outer| outer.dropped);
    if inside_dropped {
        return;
    }
    let shows_something = visible != frame.visible_before;
    match frame.kind {
        _ if frame.dropped => {}
        ScanKind::FieldInstruction => {
            let arguments = field_arguments(&frame.text);
            let name = arguments
                .first()
                .map(|name| name.to_ascii_uppercase())
                .unwrap_or_default();
            let safe = RENDER_FIELDS.contains(&name.as_str()) && !frame.disguised;
            if EXTERNAL_FIELDS.contains(&name.as_str()) {
                notes.add(&EXTERNAL_BLOCKED, here);
            }
            frame.dropped = !safe;
            if let Some(field) = frames.last_mut() {
                field.safe_field = safe;
                field.text = name;
            }
        }
        ScanKind::Field if !frame.safe_field => {
            removed.append(&mut frame.words);
            let silent =
                frame.text == "HYPERLINK" || INVISIBLE_FIELDS.contains(&frame.text.as_str());
            if !shows_something && !silent {
                notes.add(&FIELD_EMPTY, here);
            }
        }
        ScanKind::Object if !frame.has_result || !shows_something => {
            notes.add(&OBJECT_WITHOUT_PREVIEW, here);
        }
        ScanKind::ShapeProperty
            if !is_inert_shape_property(&frame.text, &frame.value, frame.disguised) =>
        {
            notes.add(&EXTERNAL_BLOCKED, here);
            frame.dropped = true;
        }
        _ => {}
    }
    if frame.dropped {
        removed.push(match frame.cut {
            Some(cut) => (cut, close.0),
            None => (frame.start, close.1),
        });
    }
}

/// Shape properties can name files and addresses (`pibName`, `fillBlipName`, `pihlShape`).
fn is_inert_shape_property(name: &str, value: &str, disguised: bool) -> bool {
    const REFERENCES: [&str; 9] = [
        "blipname",
        "blipflags",
        "pibname",
        "pibflags",
        "pibprint",
        "pihl",
        "wzscript",
        "scriptlang",
        "movie",
    ];
    let name = name.trim().to_ascii_lowercase();
    if matches!(name.as_str(), "wzdescription" | "wzname" | "gtextunicode") {
        // These values are only words to show, even when the words are an address.
        return true;
    }
    if disguised {
        return false;
    }
    let value = value.to_ascii_lowercase();
    !REFERENCES.iter().any(|reference| name.contains(reference))
        && !["://", "\\\\", "file:", "http"]
            .iter()
            .any(|reference| value.contains(reference))
}
