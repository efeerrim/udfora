use std::collections::{HashMap, HashSet};
use std::io::{Cursor, Write};

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD as BASE64_STD;
use quick_xml::Writer;
use quick_xml::events::{BytesCData, BytesDecl, BytesEnd, BytesStart, BytesText, Event};
use udfora_core::{
    CoreError, Diagnostic, DiagnosticCategory, DiagnosticCollector, DiagnosticSeverity,
    SecurityLimits, SourceFormat,
};
use udfora_document::{
    Block, BorderStyle, CellBorders, CellPadding, Color, ColumnWidth, Document, FieldElement,
    HeaderFooterKind, HeaderFooterSection, ImageAnchor, ImageElement, ImageResource, Inline,
    LineSpacing, ListItem, ListKind, PageOrientation, Paragraph, StyleDefinition, TabAlignment,
    TabLeader, TabStop, Table, TableRow, TextAlignment, TextStyle, VerticalAlign,
    validate_document_invariants,
};
use zip::DateTime;
use zip::write::SimpleFileOptions;

use crate::bands::{Band, plan_band};
use crate::error::{Result, UdfError};
use crate::table_grid::{Slot, SlotKind, row_slots};
use crate::text::{to_uyap_attribute, to_uyap_text};
use crate::utf16::utf16_len;

const VERIFICATION_CODE_KEY: &str = "uyapdogrulamakodu";
const DEFAULT_FONT_FAMILY: &str = "Times New Roman";
const DEFAULT_FONT_SIZE: f64 = 12.0;
const A4_WIDTH_PT: f64 = 595.28;
const A4_HEIGHT_PT: f64 = 841.89;

// Fallbacks for missing insets only. Explicit zeroes matter in dense tables.
const DEFAULT_CELL_LEFT_INDENT_PT: f64 = 3.0;
const DEFAULT_CELL_RIGHT_INDENT_PT: f64 = 2.0;
const DEFAULT_CELL_SPACE_ABOVE_PT: f64 = 2.0;
const DEFAULT_CELL_SPACE_BELOW_PT: f64 = 2.0;

/// The editor draws a list marker to the left of `LeftIndent`, so it needs some room there.
const MIN_LIST_INDENT_PT: f64 = 18.0;
/// Narrowest text column that indents may leave over.
const MIN_TEXT_WIDTH_PT: f64 = 24.0;

#[derive(Debug, Clone)]
pub struct UdfWriteOptions {
    pub format_id: String,
    pub limits: SecurityLimits,
}

impl Default for UdfWriteOptions {
    fn default() -> Self {
        Self {
            format_id: "1.8".to_string(),
            limits: SecurityLimits::default(),
        }
    }
}

#[derive(Debug, Clone)]
pub struct UdfWriteOutput {
    pub archive_bytes: Vec<u8>,
    pub content_xml: String,
    pub diagnostics: Vec<Diagnostic>,
}

/// Serializes an intermediate `Document` into a deterministic, unsigned `.udf` ZIP archive
/// matching official UYAP Document Editor v5.4.20 behavior.
pub fn write_udf_bytes(doc: &Document, options: &UdfWriteOptions) -> Result<UdfWriteOutput> {
    validate_document_invariants(doc, &options.limits)?;

    let (content_xml, mut diagnostics) = serialize_content_xml(doc, options)?;
    if content_xml.len() > options.limits.max_xml_bytes {
        return Err(CoreError::SecurityLimitExceeded(format!(
            "generated content.xml size ({} bytes) exceeds configured max_xml_bytes ({})",
            content_xml.len(),
            options.limits.max_xml_bytes
        ))
        .into());
    }

    let properties_xml = serialize_document_properties(doc, &mut diagnostics)?;

    let mut cursor = Cursor::new(Vec::new());
    {
        let mut zw = zip::ZipWriter::new(&mut cursor);
        let fixed_time = DateTime::from_date_and_time(1980, 1, 1, 0, 0, 0)
            .unwrap_or_else(|_| DateTime::default());
        let file_opts = SimpleFileOptions::default()
            // Use one ZIP attribute convention. The default puts a different
            // "version made by" byte in otherwise identical Windows archives.
            .system(zip::System::Unix)
            .compression_method(zip::CompressionMethod::Deflated)
            .last_modified_time(fixed_time);

        zw.start_file("content.xml", file_opts)
            .map_err(|e| UdfError::ArchiveWrite(e.to_string()))?;
        zw.write_all(content_xml.as_bytes())
            .map_err(|e| UdfError::ArchiveWrite(e.to_string()))?;

        if let Some(props_bytes) = properties_xml {
            zw.start_file("documentproperties.xml", file_opts)
                .map_err(|e| UdfError::ArchiveWrite(e.to_string()))?;
            zw.write_all(&props_bytes)
                .map_err(|e| UdfError::ArchiveWrite(e.to_string()))?;
        }

        zw.finish()
            .map_err(|e| UdfError::ArchiveWrite(e.to_string()))?;
    }

    Ok(UdfWriteOutput {
        archive_bytes: cursor.into_inner(),
        content_xml,
        diagnostics: diagnostics.into_vec(),
    })
}

/// Serializes only `content.xml` and returns the XML string alongside diagnostics.
pub fn serialize_content_xml(
    doc: &Document,
    options: &UdfWriteOptions,
) -> Result<(String, DiagnosticCollector)> {
    validate_document_invariants(doc, &options.limits)?;

    let mut diagnostics = DiagnosticCollector::new(options.limits.max_diagnostics);
    if doc.metadata.signature.present {
        diagnostics.push(Diagnostic::new(
            "udf.signature_not_transferred",
            DiagnosticSeverity::Warning,
            DiagnosticCategory::Signature,
            "signature",
            "Source document contained an electronic signature; generated UDF output is unsigned and must be re-signed in UYAP Editor.",
            "Kaynak belge elektronik imza içeriyordu; üretilen UDF çıktısı imzasızdır ve UYAP Editör'de yeniden imzalanmalıdır.",
        ));
    }

    // Resolve UYAP v5.4.20 verified mediaSizeName code (A4=1, A5=2, Letter=3, JIS B5=4, Legal=5).
    let (resolved_media_code, base_w, base_h, exact_match) =
        resolve_uyap_media_size(doc.page_layout.width_pt, doc.page_layout.height_pt);
    let (target_w, target_h) = match doc.page_layout.orientation {
        PageOrientation::Portrait => (base_w, base_h),
        PageOrientation::Landscape => (base_h, base_w),
    };
    if !exact_match {
        diagnostics.push(Diagnostic::new(
            "udf.non_a4_page_size_coerced",
            DiagnosticSeverity::Warning,
            DiagnosticCategory::Compatibility,
            "properties.pageFormat",
            format!(
                "Source page size ({:.1}x{:.1} pt) is not in UYAP v5.4.20's supported mediaSizeName table (A4/A5/Letter/B5/Legal); fitted to A4 ({target_w:.1}x{target_h:.1} pt).",
                doc.page_layout.width_pt, doc.page_layout.height_pt
            ),
            format!(
                "Kaynak sayfa boyutu ({:.1}x{:.1} pt) UYAP v5.4.20'nin desteklediği mediaSizeName tablosunda (A4/A5/Letter/B5/Legal) yok; A4 ({target_w:.1}x{target_h:.1} pt) alanına sığdırıldı.",
                doc.page_layout.width_pt, doc.page_layout.height_pt
            ),
        ));
    }

    let eff_printable_w =
        (target_w - doc.page_layout.margins.left_pt - doc.page_layout.margins.right_pt).max(36.0);
    let eff_printable_h =
        (target_h - doc.page_layout.margins.top_pt - doc.page_layout.margins.bottom_pt).max(36.0);

    let resources: HashMap<&str, &ImageResource> =
        doc.resources.iter().map(|r| (r.id.as_str(), r)).collect();

    let mut state = SerializerState {
        doc,
        resources,
        text_pool: String::new(),
        utf16_cursor: 0,
        diagnostics: &mut diagnostics,
        limits: &options.limits,
        eff_printable_w,
        eff_printable_h,
        table_counter: 0,
        estimated_xml_bytes: 0,
        invisible_removed: 0,
        soft_hyphens_removed: 0,
        transcribed: 0,
        unreadable: 0,
        scaled_tables: 0,
        native_links: 0,
        flattened_links: 0,
        lists: NativeLists::default(),
        reported: HashSet::new(),
    };

    let elements_xml = state.render_elements_fragment()?;
    let pool = std::mem::take(&mut state.text_pool);
    state.report_totals();

    let mut writer = Writer::new(Vec::new());
    writer
        .write_event(Event::Decl(BytesDecl::new("1.0", Some("UTF-8"), None)))
        .map_err(xml_err)?;

    let mut template_start = BytesStart::new("template");
    template_start.push_attribute(("format_id", options.format_id.as_str()));
    writer
        .write_event(Event::Start(template_start))
        .map_err(xml_err)?;

    writer
        .write_event(Event::Start(BytesStart::new("content")))
        .map_err(xml_err)?;
    write_safe_cdata(&mut writer, &pool)?;
    writer
        .write_event(Event::End(BytesEnd::new("content")))
        .map_err(xml_err)?;

    writer
        .write_event(Event::Start(BytesStart::new("properties")))
        .map_err(xml_err)?;
    write_page_format(&mut writer, doc, resolved_media_code)?;
    writer
        .write_event(Event::End(BytesEnd::new("properties")))
        .map_err(xml_err)?;

    writer.get_mut().extend_from_slice(elements_xml.as_bytes());
    write_styles(&mut writer, &mut state)?;

    writer
        .write_event(Event::End(BytesEnd::new("template")))
        .map_err(xml_err)?;

    let xml = String::from_utf8(writer.into_inner())
        .map_err(|e| UdfError::Serialization(e.to_string()))?;
    Ok((xml, diagnostics))
}

struct SerializerState<'a> {
    doc: &'a Document,
    resources: HashMap<&'a str, &'a ImageResource>,
    text_pool: String,
    utf16_cursor: usize,
    diagnostics: &'a mut DiagnosticCollector,
    limits: &'a SecurityLimits,
    eff_printable_w: f64,
    eff_printable_h: f64,
    table_counter: usize,
    estimated_xml_bytes: usize,
    invisible_removed: usize,
    soft_hyphens_removed: usize,
    transcribed: usize,
    unreadable: usize,
    scaled_tables: usize,
    native_links: usize,
    flattened_links: usize,
    lists: NativeLists,
    /// Codes that were already reported; one notice per document is enough for these.
    reported: HashSet<&'static str>,
}

#[derive(Debug, Clone, Copy)]
struct ContainerCtx {
    max_width_pt: f64,
    max_height_pt: f64,
    in_table_cell: bool,
    /// Page breaks only work directly in the body.
    page_breaks: bool,
    cell_padding: CellPadding,
    /// Extra fraction of each column's width when UYAP fills the printable area.
    table_stretch: f64,
    dark_unrendered_cell_bg: bool,
}

/// One line group of a paragraph: the editor joins the text around a line break, so every line
/// break in the source starts a new `<paragraph>`.
type Line<'a> = Vec<Piece<'a>>;

enum Piece<'a> {
    Text {
        text: String,
        style: TextStyle,
        link: Option<String>,
    },
    Field {
        field: &'a FieldElement,
        text: String,
        style: TextStyle,
    },
    Tab,
    Image {
        resource: &'a ImageResource,
        width_pt: f64,
        height_pt: f64,
    },
}

#[derive(Debug, Clone, Default, PartialEq)]
struct ParagraphGeometry {
    left: f64,
    right: f64,
    first_line: f64,
    hanging: f64,
    above: f64,
    below: f64,
    tabs: Vec<TabStop>,
}

/// Gives every list level its own UYAP `ListId`.
///
/// The editor keeps one counter per `ListId`, whatever the level: a sub-list with the id of its
/// parent would continue the numbering of the parent.
#[derive(Debug, Default)]
struct NativeLists {
    open: HashMap<String, Vec<Option<(String, usize)>>>,
    used: HashSet<String>,
    next_free: u32,
}

impl NativeLists {
    /// Returns the native id for the item and its one-based position in that list.
    fn advance(&mut self, item: &ListItem) -> (String, usize) {
        let level = usize::from(item.level);
        let levels = self.open.entry(item.list_id.clone()).or_default();
        levels.resize(level + 1, None);
        if levels[level].is_none() {
            let wanted = item.list_id.parse::<u32>().map(|id| id.to_string()).ok();
            let id = match wanted {
                Some(id) if self.used.insert(id.clone()) => id,
                _ => loop {
                    self.next_free += 1;
                    let id = (1000 + self.next_free).to_string();
                    if self.used.insert(id.clone()) {
                        break id;
                    }
                },
            };
            levels[level] = Some((id, 0));
        }
        match &mut levels[level] {
            Some((id, count)) => {
                *count += 1;
                (id.clone(), *count)
            }
            None => (item.list_id.clone(), 1),
        }
    }
}

impl<'a> SerializerState<'a> {
    fn account_xml_bytes(&mut self, add: usize) -> Result<()> {
        self.estimated_xml_bytes = self.estimated_xml_bytes.saturating_add(add);
        if self.estimated_xml_bytes > self.limits.max_xml_bytes {
            return Err(CoreError::SecurityLimitExceeded(format!(
                "serialized content.xml exceeded configured max_xml_bytes ({})",
                self.limits.max_xml_bytes
            ))
            .into());
        }
        Ok(())
    }

    fn append_raw_pool(&mut self, text: &str) -> Result<(usize, usize)> {
        self.account_xml_bytes(text.len())?;
        let start = self.utf16_cursor;
        let len = utf16_len(text);
        self.text_pool.push_str(text);
        self.utf16_cursor += len;
        Ok((start, len))
    }
    fn uyap_text(&mut self, text: &str) -> String {
        let clean = to_uyap_text(text);
        self.invisible_removed += clean.removed_invisible;
        self.soft_hyphens_removed += clean.removed_soft_hyphens;
        self.transcribed += clean.transcribed;
        self.unreadable += clean.unreadable;
        clean.text
    }

    fn report_once(
        &mut self,
        code: &'static str,
        severity: DiagnosticSeverity,
        category: DiagnosticCategory,
        loc: &str,
        en: &str,
        tr: &str,
    ) {
        if self.reported.insert(code) {
            self.diagnostics
                .push(Diagnostic::new(code, severity, category, loc, en, tr));
        }
    }

    /// Reports what was counted while writing: one notice with a number instead of many notices.
    fn report_totals(&mut self) {
        use DiagnosticCategory::{Compatibility, Fidelity};
        use DiagnosticSeverity::{Error, Info, Warning};
        let totals = [
            (
                self.unreadable,
                "udf.non_bmp_chars_replaced",
                Error,
                Fidelity,
                "character(s) outside the Unicode range that UYAP Editor can open have no readable equivalent and were written as their code, for example [U+20BB7].",
                "karakter UYAP Editör'ün açabildiği Unicode aralığının dışında ve okunur bir karşılığı yok; yerlerine kodları yazıldı, örneğin [U+20BB7].",
            ),
            (
                self.transcribed,
                "udf.non_bmp_chars_transcribed",
                Warning,
                Fidelity,
                "emoji or special letter(s) that UYAP Editor cannot open were written as text, for example [hap] for a pill emoji.",
                "emoji veya özel harf UYAP Editör'de açılamadığı için yazıyla aktarıldı; örneğin hap emojisi yerine [hap].",
            ),
            (
                self.invisible_removed,
                "udf.xml_control_chars_sanitized",
                Warning,
                Fidelity,
                "invisible control character(s) that would stop UYAP Editor from opening the file were removed.",
                "görünmeyen kontrol karakteri, UYAP Editör'ün dosyayı açmasını engelleyeceği için çıkarıldı.",
            ),
            (
                self.soft_hyphens_removed,
                "udf.soft_hyphens_removed",
                Info,
                Compatibility,
                "optional hyphen(s) were removed because UYAP Editor would show them inside words.",
                "isteğe bağlı tire, UYAP Editör'de kelime ortasında görüneceği için çıkarıldı.",
            ),
            (
                self.scaled_tables,
                "udf.table_width_scaled_to_page",
                Warning,
                Fidelity,
                "table(s) were wider than the space available and were narrowed in proportion.",
                "tablo, ayrılan alandan geniş olduğu için orantılı olarak daraltıldı.",
            ),
            (
                self.native_links,
                "udf.hyperlink_native_url_emitted",
                Info,
                Compatibility,
                "web or e-mail link(s) were written as UYAP links.",
                "web veya e-posta bağlantısı UYAP bağlantısı olarak aktarıldı.",
            ),
            (
                self.flattened_links,
                "udf.hyperlink_flattened",
                Warning,
                Fidelity,
                "link(s) do not point to a web or e-mail address; only their text was kept.",
                "bağlantı bir web veya e-posta adresine gitmiyor; yalnızca metni aktarıldı.",
            ),
        ];
        for (count, code, severity, category, en, tr) in totals {
            if count > 0 {
                self.diagnostics.push(Diagnostic::new(
                    code,
                    severity,
                    category,
                    "content",
                    format!("{count} {en}"),
                    format!("{count} {tr}"),
                ));
            }
        }
    }

    fn next_table_name(&mut self, preferred: Option<&str>) -> String {
        self.table_counter += 1;
        match preferred.map(to_uyap_attribute).as_deref() {
            Some(n) if !n.is_empty() && n != "Sabit" => {
                if self.table_counter == 1 {
                    n.to_string()
                } else {
                    format!("{n}_{}", self.table_counter)
                }
            }
            _ => {
                if self.table_counter == 1 {
                    "Sabit".to_string()
                } else {
                    format!("Sabit{}", self.table_counter)
                }
            }
        }
    }

    fn page_ctx(&self) -> ContainerCtx {
        ContainerCtx {
            max_width_pt: self.eff_printable_w,
            max_height_pt: self.eff_printable_h,
            in_table_cell: false,
            page_breaks: true,
            cell_padding: CellPadding::default(),
            table_stretch: 0.0,
            dark_unrendered_cell_bg: false,
        }
    }

    fn adjust_style_for_cell_contrast(
        &mut self,
        mut style: TextStyle,
        ctx: ContainerCtx,
        loc: &str,
    ) -> TextStyle {
        // The editor does not draw cell shading, so light text on a dark cell would be white on
        // white. Text with its own dark highlight stays readable: highlights are drawn.
        if ctx.dark_unrendered_cell_bg
            && style.foreground.is_some_and(is_light_color)
            && !style.background.is_some_and(is_dark_color)
        {
            style.foreground = Some(Color::BLACK);
            self.report_once(
                "udf.light_text_on_unshaded_cell_remapped",
                DiagnosticSeverity::Warning,
                DiagnosticCategory::Fidelity,
                loc,
                "Light text in dark table cells was made black: UYAP Editor does not draw the cell colour, and the text would be invisible.",
                "Koyu renkli tablo hücrelerindeki açık renk yazı siyaha çevrildi: UYAP Editör hücre rengini çizmediği için yazı görünmez olurdu.",
            );
        }
        style
    }

    fn render_elements_fragment(&mut self) -> Result<String> {
        let mut w = Writer::new(Vec::new());
        let mut elements = BytesStart::new("elements");
        elements.push_attribute(("resolver", "hvl-default"));
        w.write_event(Event::Start(elements)).map_err(xml_err)?;

        let doc = self.doc;
        let pctx = self.page_ctx();
        let band_ctx = ContainerCtx {
            page_breaks: false,
            ..pctx
        };
        let leading_body =
            self.write_band(&mut w, HeaderFooterKind::Header, &doc.headers, band_ctx)?;

        if doc.body.is_empty() && leading_body.is_empty() {
            self.write_paragraph(&mut w, &Paragraph::default(), "body[0]", pctx)?;
        }
        for (idx, block) in leading_body.iter().enumerate() {
            self.write_block(&mut w, block, &format!("headers[first][{idx}]"), 0, pctx)?;
        }
        for (idx, block) in doc.body.iter().enumerate() {
            self.write_block(&mut w, block, &format!("body[{idx}]"), 0, pctx)?;
        }

        self.write_band(&mut w, HeaderFooterKind::Footer, &doc.footers, band_ctx)?;

        w.write_event(Event::End(BytesEnd::new("elements")))
            .map_err(xml_err)?;
        String::from_utf8(w.into_inner()).map_err(|e| UdfError::Serialization(e.to_string()))
    }

    /// Writes the single header or footer the editor shows and returns the blocks that open the
    /// body instead (a header that only belongs to the first page).
    fn write_band(
        &mut self,
        w: &mut Writer<Vec<u8>>,
        kind: HeaderFooterKind,
        sections: &[HeaderFooterSection],
        ctx: ContainerCtx,
    ) -> Result<Vec<Block>> {
        let is_header = kind == HeaderFooterKind::Header;
        let (tag, loc) = if is_header {
            ("header", "headers[0]")
        } else {
            ("footer", "footers[0]")
        };
        let plan = plan_band(sections, is_header);
        if !plan.leading_body.is_empty() {
            self.report_once(
                "udf.first_page_header_in_body",
                DiagnosticSeverity::Warning,
                DiagnosticCategory::Compatibility,
                loc,
                "The header of the first page was placed at the top of the text, because UYAP has one header for all pages.",
                "UYAP'ta tüm sayfalar için tek üst bilgi olduğundan ilk sayfanın üst bilgisi metnin başına yerleştirildi.",
            );
        }
        if plan.merged {
            self.report_once(
                "udf.header_footer_variants_merged",
                DiagnosticSeverity::Warning,
                DiagnosticCategory::Compatibility,
                loc,
                "The document has different headers or footers for different pages. UYAP shows only one, so they were joined and appear together on every page.",
                "Belgede sayfalara göre değişen üst veya alt bilgiler var. UYAP yalnızca birini gösterdiği için birleştirildiler ve her sayfada birlikte görünürler.",
            );
        }
        if plan.total_dropped {
            self.report_once(
                "udf.page_total_not_supported",
                DiagnosticSeverity::Warning,
                DiagnosticCategory::Compatibility,
                loc,
                "The total number of pages was left out of the page number, because UYAP cannot show it (\"1 / 5\" becomes \"1\").",
                "UYAP toplam sayfa sayısını gösteremediği için sayfa numarasından çıkarıldı (\"1 / 5\" yerine \"1\").",
            );
        }
        if plan.number_moved {
            self.report_once(
                "udf.page_number_centred",
                DiagnosticSeverity::Warning,
                DiagnosticCategory::Compatibility,
                loc,
                "The page number is shown centred on its own line, the only position UYAP offers.",
                "Sayfa numarası, UYAP'ın desteklediği tek konum olan ortada ve kendi satırında gösterilir.",
            );
        }
        let Some(band) = plan.band else {
            return Ok(plan.leading_body);
        };

        let start = self.band_start(tag, &band);
        w.write_event(Event::Start(start)).map_err(xml_err)?;
        if band.blocks.is_empty() {
            self.write_paragraph(w, &Paragraph::default(), loc, ctx)?;
        }
        for (idx, block) in band.blocks.iter().enumerate() {
            self.write_block(w, block, &format!("{loc}[{idx}]"), 0, ctx)?;
        }
        w.write_event(Event::End(BytesEnd::new(tag)))
            .map_err(xml_err)?;
        Ok(plan.leading_body)
    }

    fn band_start(&mut self, tag: &'static str, band: &Band) -> BytesStart<'static> {
        let mut start = BytesStart::new(tag);
        if band.start_page > 0 {
            start.push_attribute(("startPage", band.start_page.to_string().as_str()));
        }
        if let Some(number) = &band.page_number {
            let prefix = self.uyap_text(&number.prefix).replace(['\n', '\t'], " ");
            let style = &number.style;
            let family = style.font_family.as_deref().unwrap_or(DEFAULT_FONT_FAMILY);
            let size = self.font_size(style.font_size_pt.unwrap_or(10.0));
            let color = style.foreground.unwrap_or(Color::BLACK).to_java_argb();
            start.push_attribute(("pageNumber-spec", "BSP32_40"));
            start.push_attribute(("color-boundary", "-1"));
            start.push_attribute(("pageNumber-color", color.to_string().as_str()));
            start.push_attribute(("pageNumber-fontFace", to_uyap_attribute(family).as_str()));
            start.push_attribute(("pageNumber-fontSize", size.as_str()));
            start.push_attribute(("pageNumber-foreStr", prefix.as_str()));
            start.push_attribute(("pageNumber-pageStartNumStr", ""));
        }
        start
    }

    fn write_page_break(&mut self, w: &mut Writer<Vec<u8>>) -> Result<()> {
        // Verified exact native UYAP Editor v5.4.20 serialization:
        // <page-break><paragraph><content startOffset="..." length="1"/></paragraph></page-break>
        w.write_event(Event::Start(BytesStart::new("page-break")))
            .map_err(xml_err)?;
        w.write_event(Event::Start(BytesStart::new("paragraph")))
            .map_err(xml_err)?;
        let (start, len) = self.append_raw_pool("\n")?;
        let mut c = BytesStart::new("content");
        let s_str = start.to_string();
        let l_str = len.to_string();
        c.push_attribute(("startOffset", s_str.as_str()));
        c.push_attribute(("length", l_str.as_str()));
        w.write_event(Event::Empty(c)).map_err(xml_err)?;
        w.write_event(Event::End(BytesEnd::new("paragraph")))
            .map_err(xml_err)?;
        w.write_event(Event::End(BytesEnd::new("page-break")))
            .map_err(xml_err)?;
        Ok(())
    }

    fn write_block(
        &mut self,
        w: &mut Writer<Vec<u8>>,
        block: &Block,
        loc: &str,
        table_depth: usize,
        ctx: ContainerCtx,
    ) -> Result<()> {
        match block {
            Block::Paragraph(p) => {
                if p.style.page_break_before {
                    if !ctx.page_breaks {
                        self.diagnostics.push(Diagnostic::new(
                            "udf.page_break_in_cell_ignored",
                            DiagnosticSeverity::Warning,
                            DiagnosticCategory::Compatibility,
                            loc.to_string(),
                            "A page break inside a table cell, header or footer is not supported by UYAP Editor and was left out.",
                            "Tablo hücresi, üst veya alt bilgi içindeki sayfa sonunu UYAP Editör desteklemediği için atlandı.",
                        ));
                    } else {
                        self.write_page_break(w)?;
                    }
                }
                self.write_paragraph(w, p, loc, ctx)
            }
            Block::Table(t) => self.write_table(w, t, loc, table_depth, ctx),
            Block::PageBreak => {
                if !ctx.page_breaks {
                    self.diagnostics.push(Diagnostic::new(
                        "udf.page_break_in_cell_ignored",
                        DiagnosticSeverity::Warning,
                        DiagnosticCategory::Compatibility,
                        loc.to_string(),
                        "A page break inside a table cell, header or footer is not supported by UYAP Editor and was left out.",
                        "Tablo hücresi, üst veya alt bilgi içindeki sayfa sonunu UYAP Editör desteklemediği için atlandı.",
                    ));
                    return Ok(());
                }
                self.write_page_break(w)
            }
            Block::SectionBreak(section_layout) => {
                if section_layout.orientation != self.doc.page_layout.orientation
                    || (section_layout.width_pt - self.doc.page_layout.width_pt).abs() > 1.0
                    || (section_layout.height_pt - self.doc.page_layout.height_pt).abs() > 1.0
                {
                    self.diagnostics.push(Diagnostic::new(
                        "udf.mixed_section_layout_unsupported",
                        DiagnosticSeverity::Warning,
                        DiagnosticCategory::Compatibility,
                        loc.to_string(),
                        "UDF uses a single document-wide pageFormat; section page size/orientation change was emitted as a page break.",
                        "UDF belge genelinde tek bir pageFormat kullanır; bölüm sayfa boyutu/yönelim değişikliği sayfa sonu olarak aktarıldı.",
                    ));
                }
                if ctx.page_breaks {
                    self.write_page_break(w)?;
                }
                Ok(())
            }
            Block::Unsupported(u) => {
                if let Some(text) = &u.fallback_text
                    && !text.is_empty()
                {
                    self.diagnostics.push(Diagnostic::new(
                        "udf.unsupported_block_flattened",
                        DiagnosticSeverity::Warning,
                        DiagnosticCategory::Fidelity,
                        loc.to_string(),
                        format!(
                            "Unsupported source element <{}> was serialized as plain paragraph text ({}).",
                            u.source_tag, u.reason
                        ),
                        format!(
                            "Desteklenmeyen kaynak öğe <{}> düz paragraf metni olarak aktarıldı ({}).",
                            u.source_tag, u.reason
                        ),
                    ));
                    let fallback_para = Paragraph::from_text(text.clone());
                    return self.write_paragraph(w, &fallback_para, loc, ctx);
                }
                self.diagnostics.push(Diagnostic::new(
                    "udf.unsupported_block_omitted",
                    DiagnosticSeverity::Warning,
                    DiagnosticCategory::Fidelity,
                    loc.to_string(),
                    format!(
                        "Unsupported source block <{}> had no text fallback and could not be represented in UDF ({}).",
                        u.source_tag, u.reason
                    ),
                    format!(
                        "Desteklenmeyen kaynak blok <{}> metin karşılığı olmadığı için UDF'ye aktarılamadı ({}).",
                        u.source_tag, u.reason
                    ),
                ));
                Ok(())
            }
        }
    }

    fn write_paragraph(
        &mut self,
        w: &mut Writer<Vec<u8>>,
        p: &Paragraph,
        loc: &str,
        ctx: ContainerCtx,
    ) -> Result<()> {
        let list = p.style.list.as_ref().map(|item| {
            let (id, position) = self.lists.advance(item);
            (item, id, position)
        });
        let geometry = paragraph_geometry(p, ctx, list.is_some());
        let lines = self.layout_lines(p, &geometry, loc, ctx)?;
        if lines.len() > 1 {
            self.report_once(
                "udf.line_breaks_written_as_paragraphs",
                DiagnosticSeverity::Info,
                DiagnosticCategory::Compatibility,
                loc,
                "Line breaks inside paragraphs were written as new paragraphs, because UYAP Editor joins the text around a line break.",
                "UYAP Editör satır sonunun iki yanındaki metni birleştirdiği için paragraf içi satır sonları yeni paragraf olarak yazıldı.",
            );
        }

        let last = lines.len().saturating_sub(1);
        for (index, line) in lines.into_iter().enumerate() {
            let mut start = paragraph_start(p);
            let mut part = geometry.for_line(index == 0, index == last);
            // UYAP stretches columnSpans to fill the page. A table-level width
            // or RightIndent had no effect in 5.4.20. Preserve the text measure
            // after layout so that neither pictures nor tabs are resized.
            // Leave room even in an editor that honors the original widths.
            let extra = ctx.max_width_pt * ctx.table_stretch;
            let insets = part.left + part.first_line.max(part.hanging) + part.right;
            if extra > 0.0
                && insets + extra + MIN_TEXT_WIDTH_PT <= ctx.max_width_pt
                && matches!(
                    p.style.alignment,
                    None | Some(TextAlignment::Left | TextAlignment::Justify)
                )
                && list.is_none()
                && !line.is_empty()
                && line.iter().all(|piece| matches!(piece, Piece::Text { .. }))
            {
                part.right += extra;
                self.report_once(
                    "udf.table_text_width_emulated",
                    DiagnosticSeverity::Info,
                    DiagnosticCategory::Compatibility,
                    loc,
                    "UYAP Editor can stretch tables across the page. A right indent preserves the original text width in long tables. Check page breaks and headings.",
                    "UYAP Editörü tabloları sayfa genişliğine yayabilir. Uzun tablolarda metnin özgün satır genişliğini korumak için sağ girinti uygulandı. Sayfa sonlarını ve başlıkları kontrol edin.",
                );
            }
            push_opt_f64(&mut start, "LeftIndent", Some(part.left));
            push_opt_f64(&mut start, "RightIndent", Some(part.right));
            push_opt_f64(&mut start, "FirstLineIndent", Some(part.first_line));
            push_opt_f64(&mut start, "Hanging", Some(part.hanging));
            push_opt_f64(&mut start, "SpaceAbove", Some(part.above));
            push_opt_f64(&mut start, "SpaceBelow", Some(part.below));
            self.push_line_spacing(&mut start, p, loc);
            if index == 0
                && let Some((item, id, position)) = &list
            {
                self.push_list_attrs(&mut start, item, id, *position, loc);
            }
            if !part.tabs.is_empty() {
                start.push_attribute(("TabSet", tab_set(&part.tabs).as_str()));
            }
            w.write_event(Event::Start(start)).map_err(xml_err)?;
            // UYAP includes the invisible LF in cell height. A 12 pt paragraph default
            // after an 8 pt run can push almost a third of a table onto another page.
            let mut end_style = p.default_text_style.clone();
            if ctx.in_table_cell {
                let run_size = line
                    .iter()
                    .filter_map(|piece| match piece {
                        Piece::Text { style, .. } | Piece::Field { style, .. } => {
                            style.font_size_pt
                        }
                        _ => None,
                    })
                    .max_by(f64::total_cmp);
                if let Some(size) = run_size
                    && size < end_style.font_size_pt.unwrap_or(DEFAULT_FONT_SIZE)
                {
                    end_style.font_size_pt = Some(size);
                }
            }
            for piece in line {
                self.write_piece(w, piece)?;
            }

            // Structural paragraph terminator LF in the shared text buffer.
            let mut term = self.span_element("content", "\n")?;
            push_text_style_attrs(&mut term, &end_style, self);
            w.write_event(Event::Empty(term)).map_err(xml_err)?;
            w.write_event(Event::End(BytesEnd::new("paragraph")))
                .map_err(xml_err)?;
        }
        Ok(())
    }

    /// Verified visually on UYAP Editor v5.4.20: LineSpacing="0.5" => ~1.5x, "1.5" => ~2.5x.
    fn push_line_spacing(&mut self, start: &mut BytesStart<'_>, p: &Paragraph, loc: &str) {
        let extra = match p.style.line_spacing {
            None => return,
            Some(LineSpacing::Multiplier(m)) => {
                if m < 0.99 {
                    self.report_once(
                        "udf.line_spacing_clamped",
                        DiagnosticSeverity::Info,
                        DiagnosticCategory::Compatibility,
                        loc,
                        "Tight line spacing (< 1.0x) was clamped to single spacing (1.0x) for UYAP compatibility.",
                        "Dar satır aralığı (< 1.0x) UYAP uyumluluğu için tek satır aralığına (1.0x) sabitlendi.",
                    );
                }
                m - 1.0
            }
            Some(LineSpacing::ExactPt(pt) | LineSpacing::AtLeastPt(pt)) => {
                self.report_once(
                    "udf.line_spacing_approximated",
                    DiagnosticSeverity::Info,
                    DiagnosticCategory::Compatibility,
                    loc,
                    "Exact/at-least point line spacing was approximated as a relative multiplier for UYAP Editor.",
                    "Sabit/en az punto satır aralığı UYAP Editör için oransal çarpan olarak yaklaşık dönüştürüldü.",
                );
                let font = p
                    .default_text_style
                    .font_size_pt
                    .unwrap_or(DEFAULT_FONT_SIZE);
                pt / font.max(6.0) - 1.0
            }
        };
        if extra > 0.001 {
            start.push_attribute(("LineSpacing", fmt_float(extra).as_str()));
        }
    }

    fn push_list_attrs(
        &mut self,
        start: &mut BytesStart<'_>,
        item: &ListItem,
        id: &str,
        position: usize,
        loc: &str,
    ) {
        match item.kind {
            ListKind::Bulleted => {
                start.push_attribute(("Bulleted", "true"));
                start.push_attribute(("BulletType", map_bullet_type(item.marker_style.as_deref())));
            }
            ListKind::Numbered => {
                let number_type = map_number_type(item.marker_style.as_deref());
                // a, b, c, ç, d: the fourth letter already differs from an English list.
                if position > 3 && number_type.contains("_CHAR_") {
                    self.report_once(
                        "udf.list_letters_turkish_alphabet",
                        DiagnosticSeverity::Warning,
                        DiagnosticCategory::Fidelity,
                        loc,
                        "UYAP numbers lettered lists with the Turkish alphabet (a, b, c, ç, d). Check references to list items after the third one.",
                        "UYAP harfli listeleri Türk alfabesiyle sıralar (a, b, c, ç, d). Üçüncü maddeden sonraki maddelere yapılan atıfları kontrol edin.",
                    );
                }
                start.push_attribute(("Numbered", "true"));
                start.push_attribute(("NumberType", number_type));
            }
        }
        start.push_attribute(("ListId", id));
        start.push_attribute(("ListLevel", item.level.to_string().as_str()));
    }

    fn layout_lines<'p>(
        &mut self,
        p: &'p Paragraph,
        geometry: &ParagraphGeometry,
        loc: &str,
        ctx: ContainerCtx,
    ) -> Result<Vec<Line<'p>>>
    where
        'a: 'p,
    {
        let mut lines: Vec<Line<'p>> = vec![Vec::new()];
        let mut image_row_pt = 0.0_f64;
        let base = &p.default_text_style;
        for (idx, inline) in p.inlines.iter().enumerate() {
            let loc = format!("{loc}.inlines[{idx}]");
            match inline {
                Inline::TextRun(run) => {
                    let style =
                        self.adjust_style_for_cell_contrast(base.merge_over(&run.style), ctx, &loc);
                    self.push_text(&mut lines, &run.text, style, None);
                }
                Inline::Tab => push_piece(&mut lines, Piece::Tab),
                Inline::LineBreak => {
                    lines.push(Vec::new());
                    image_row_pt = 0.0;
                }
                Inline::Hyperlink(link) => {
                    let url = uyap_link_url(&link.target);
                    if url.is_some() {
                        self.native_links += 1;
                    } else {
                        self.flattened_links += 1;
                    }
                    for run in &link.runs {
                        let mut style = self.adjust_style_for_cell_contrast(
                            base.merge_over(&run.style),
                            ctx,
                            &loc,
                        );
                        if url.is_some() {
                            style.underline = style.underline.or(Some(true));
                            style.foreground = style.foreground.or(Some(Color::rgb(0, 0, 238)));
                        }
                        self.push_text(&mut lines, &run.text, style, url.clone());
                    }
                }
                Inline::Field(field) => {
                    let style = base.merge_over(&field.style);
                    if self.doc.metadata.source_format == Some(SourceFormat::Udf) {
                        let text = self.uyap_text(&field.display_text);
                        if !text.is_empty() {
                            push_piece(&mut lines, Piece::Field { field, text, style });
                        }
                    } else {
                        self.push_text(&mut lines, &field.display_text, style, None);
                    }
                }
                Inline::Image(img) => {
                    let Some(&resource) = self.resources.get(img.resource_id.as_str()) else {
                        self.diagnostics.push(Diagnostic::new(
                            "udf.missing_image_resource",
                            DiagnosticSeverity::Error,
                            DiagnosticCategory::Fidelity,
                            loc,
                            "Referenced image resource could not be found during UDF serialization.",
                            "UDF serileştirme sırasında referans verilen görsel kaynağı bulunamadı.",
                        ));
                        continue;
                    };
                    let cell_frame = if ctx.in_table_cell { 1.0 } else { 0.0 };
                    let room =
                        (ctx.max_width_pt - geometry.left - geometry.right - cell_frame).max(16.0);
                    let (width_pt, height_pt) = self.fit_image(img, room, &loc, ctx);
                    // The editor does not wrap a row of images: what does not fit is cut off at
                    // the right margin.
                    if image_row_pt > 0.0 && image_row_pt + width_pt > room {
                        lines.push(Vec::new());
                        image_row_pt = 0.0;
                        self.report_once(
                            "udf.inline_image_row_wrapped",
                            DiagnosticSeverity::Info,
                            DiagnosticCategory::Compatibility,
                            &loc,
                            "Pictures standing side by side were wider than the page and continue on the next line.",
                            "Yan yana duran görseller sayfadan geniş olduğu için alt satırda devam ediyor.",
                        );
                    }
                    image_row_pt += width_pt;
                    push_piece(
                        &mut lines,
                        Piece::Image {
                            resource,
                            width_pt,
                            height_pt,
                        },
                    );
                }
                Inline::Unsupported(u) => {
                    if let Some(text) = &u.fallback_text {
                        self.push_text(&mut lines, text, base.clone(), None);
                    }
                    self.diagnostics.push(Diagnostic::new(
                        "udf.unsupported_inline_element",
                        DiagnosticSeverity::Warning,
                        DiagnosticCategory::Fidelity,
                        loc,
                        format!(
                            "Unsupported inline element <{}> encountered ({}).",
                            u.source_tag, u.reason
                        ),
                        format!(
                            "Desteklenmeyen satır içi öğe <{}> ile karşılaşıldı ({}).",
                            u.source_tag, u.reason
                        ),
                    ));
                }
            }
        }
        Ok(lines)
    }

    fn push_text<'p>(
        &mut self,
        lines: &mut Vec<Line<'p>>,
        text: &str,
        style: TextStyle,
        link: Option<String>,
    ) {
        let clean = self.uyap_text(text);
        for (index, line) in clean.split('\n').enumerate() {
            if index > 0 {
                lines.push(Vec::new());
            }
            for (index, part) in line.split('\t').enumerate() {
                if index > 0 {
                    push_piece(lines, Piece::Tab);
                }
                if !part.is_empty() {
                    push_piece(
                        lines,
                        Piece::Text {
                            text: part.to_string(),
                            style: style.clone(),
                            link: link.clone(),
                        },
                    );
                }
            }
        }
    }

    /// Scales a picture down to the space it has.
    fn fit_image(
        &mut self,
        img: &ImageElement,
        max_w: f64,
        loc: &str,
        ctx: ContainerCtx,
    ) -> (f64, f64) {
        if matches!(img.anchor, ImageAnchor::Floating { .. }) {
            self.report_once(
                "udf.image_anchor_inlined",
                DiagnosticSeverity::Warning,
                DiagnosticCategory::Compatibility,
                loc,
                "Floating image positioning is not supported in UDF 1.8; image was placed inline in document flow.",
                "Kayan görsel konumlandırması UDF 1.8'de desteklenmez; görsel belge akışına satır içi yerleştirildi.",
            );
        }
        let (width_pt, height_pt) = (img.width_pt, img.height_pt);
        let max_h = ctx.max_height_pt.max(16.0);
        if width_pt <= max_w && height_pt <= max_h {
            return (width_pt, height_pt);
        }
        let scale = (max_w / width_pt).min(max_h / height_pt).min(1.0);
        let (fitted_w, fitted_h) = (width_pt * scale, height_pt * scale);
        self.diagnostics.push(Diagnostic::new(
            "udf.image_scaled_to_page",
            DiagnosticSeverity::Warning,
            DiagnosticCategory::Fidelity,
            loc,
            format!(
                "Image exceeded enclosing container bounds ({max_w:.1}x{max_h:.1} pt) and was proportionally scaled to {fitted_w:.1}x{fitted_h:.1} pt."
            ),
            format!(
                "Görsel kapsayıcı sınırlarını ({max_w:.1}x{max_h:.1} pt) aştığı için orantılı olarak {fitted_w:.1}x{fitted_h:.1} pt boyutuna ölçeklendi."
            ),
        ));
        (fitted_w, fitted_h)
    }

    // On 5.4.20 a 7.5 pt run and even "8.0" rendered pixel-for-pixel
    // like "12". Only "8" applied the requested whole-point size.
    fn font_size(&mut self, size: f64) -> String {
        if size.fract() != 0.0 {
            self.report_once(
                "udf.font_size_rounded_up",
                DiagnosticSeverity::Warning,
                DiagnosticCategory::Compatibility,
                "text",
                "UYAP Editor can ignore fractional font sizes. They were rounded up to whole points. Check line and page breaks.",
                "UYAP Editörü kesirli yazı boyutlarını yok sayabildiği için bunlar bir üst tam puntoya yuvarlandı. Satır ve sayfa sonlarını kontrol edin.",
            );
        }
        fmt_num_clean(size.ceil())
    }

    fn write_piece(&mut self, w: &mut Writer<Vec<u8>>, piece: Piece<'_>) -> Result<()> {
        let el = match piece {
            Piece::Text { text, style, link } => {
                let mut el = self.span_element("content", &text)?;
                push_text_style_attrs(&mut el, &style, self);
                if let Some(url) = link {
                    el.push_attribute(("urlLinkData", url.as_str()));
                }
                el
            }
            Piece::Field { field, text, style } => {
                let mut el = BytesStart::new("field");
                el.push_attribute(("fieldName", to_uyap_attribute(&field.name).as_str()));
                if let Some(kind) = &field.field_type {
                    el.push_attribute(("fieldType", to_uyap_attribute(kind).as_str()));
                }
                if let Some(group) = &field.group_name {
                    el.push_attribute(("fieldGroupName", to_uyap_attribute(group).as_str()));
                }
                let (start, len) = self.append_raw_pool(&text)?;
                push_span(&mut el, start, len);
                push_text_style_attrs(&mut el, &style, self);
                el
            }
            Piece::Tab => self.span_element("tab", "\t")?,
            Piece::Image {
                resource,
                width_pt,
                height_pt,
            } => {
                let encoded = BASE64_STD.encode(&resource.bytes);
                self.account_xml_bytes(encoded.len())?;
                // UYAP uses U+FFFC (Object Replacement Character, length=1) as inline image placeholder.
                let (start, len) = self.append_raw_pool("\u{FFFC}")?;
                let mut el = BytesStart::new("image");
                el.push_attribute(("imageData", encoded.as_str()));
                el.push_attribute(("width", fmt_num_clean(width_pt).as_str()));
                el.push_attribute(("height", fmt_num_clean(height_pt).as_str()));
                push_span(&mut el, start, len);
                el
            }
        };
        w.write_event(Event::Empty(el)).map_err(xml_err)?;
        Ok(())
    }

    fn span_element(&mut self, tag: &'static str, text: &str) -> Result<BytesStart<'static>> {
        let (start, len) = self.append_raw_pool(text)?;
        let mut el = BytesStart::new(tag);
        push_span(&mut el, start, len);
        Ok(el)
    }

    fn write_table(
        &mut self,
        w: &mut Writer<Vec<u8>>,
        table: &Table,
        loc: &str,
        table_depth: usize,
        ctx: ContainerCtx,
    ) -> Result<()> {
        if table_depth > 0 {
            self.report_once(
                "udf.nested_table_used",
                DiagnosticSeverity::Info,
                DiagnosticCategory::Compatibility,
                loc,
                "Nested table serialized structurally (verified rendering in official UYAP Editor v5.4.20).",
                "İç içe tablo yapısal olarak aktarıldı (resmi UYAP Editör v5.4.20 içinde görünümü doğrulandı).",
            );
        }

        let (col_widths, scaled) = resolve_table_column_widths(table, ctx.max_width_pt);
        self.scaled_tables += usize::from(scaled);
        // As in analyze.multipage_table, target long tables where wrapping
        // differences compound. Only a complete, unscaled Word grid in the
        // page body gives us a reliable source measure.
        let grid_width: f64 = col_widths.iter().map(|&w| f64::from(w)).sum();
        let mut ctx = ctx;
        ctx.table_stretch = if self.doc.metadata.source_format == Some(SourceFormat::Docx)
            && ctx.page_breaks
            && !scaled
            && table.rows.len() > 40
            && table.column_count > 1
            && table.rows.first().is_some_and(|row| row.is_header)
            && table.column_widths.len() == table.column_count
            && table
                .column_widths
                .iter()
                .all(|w| matches!(w, ColumnWidth::Points(v) if *v > 0.0))
            && grid_width > 0.0
            && grid_width < ctx.max_width_pt.floor()
        {
            ctx.max_width_pt / grid_width - 1.0
        } else {
            0.0
        };
        if table.rows.iter().any(|row| row.is_header) {
            self.report_once(
                "udf.table_header_repeat_unverified",
                DiagnosticSeverity::Info,
                DiagnosticCategory::Compatibility,
                loc,
                "The header row is marked, but UYAP Editor 5.4.20 may not repeat it on later pages.",
                "Başlık satırı işaretlendi. UYAP Editörü 5.4.20 sonraki sayfalarda bu başlığı tekrarlamayabilir.",
            );
        }

        let table_name = self.next_table_name(table.name.as_deref());
        let mut t_start = BytesStart::new("table");
        t_start.push_attribute(("tableName", table_name.as_str()));
        t_start.push_attribute(("columnCount", table.column_count.to_string().as_str()));

        // CRITICAL (verified on live UYAP Editor v5.4.20):
        // columnSpans MUST be integer values ("180,260"). Floats like "180.0,260.0" throw
        // NullPointerException inside WPAppManager getScrollableTracksViewportWidth!
        if !col_widths.is_empty() {
            t_start.push_attribute(("columnSpans", join_widths(&col_widths).as_str()));
        }

        let any_table_or_cell_border = table.default_borders.any_visible()
            || table
                .rows
                .iter()
                .flat_map(|r| r.cells.iter())
                .any(|c| c.borders.any_visible());
        let table_border_kind = if any_table_or_cell_border {
            "borderCell"
        } else {
            "borderNone"
        };
        t_start.push_attribute(("border", table_border_kind));
        self.push_border_detail_attrs(&mut t_start, &table.default_borders, false);
        w.write_event(Event::Start(t_start)).map_err(xml_err)?;

        for (ri, (row, slots)) in table.rows.iter().zip(row_slots(table)).enumerate() {
            let r_start = self.row_start(row, ri, &slots, table.column_count, &col_widths);
            w.write_event(Event::Start(r_start)).map_err(xml_err)?;
            for (ci, slot) in slots.iter().enumerate() {
                let loc = format!("{loc}.rows[{ri}].cells[{ci}]");
                self.write_slot(w, table, slot, &col_widths, &loc, table_depth, ctx)?;
            }
            w.write_event(Event::End(BytesEnd::new("row")))
                .map_err(xml_err)?;
        }

        w.write_event(Event::End(BytesEnd::new("table")))
            .map_err(xml_err)?;
        Ok(())
    }

    fn row_start(
        &mut self,
        row: &TableRow,
        index: usize,
        slots: &[Slot<'_>],
        column_count: usize,
        col_widths: &[u32],
    ) -> BytesStart<'static> {
        let mut start = BytesStart::new("row");
        let name = row
            .name
            .as_deref()
            .map(to_uyap_attribute)
            .unwrap_or_else(|| format!("row{}", index + 1));
        start.push_attribute(("rowName", name.as_str()));
        start.push_attribute((
            "rowType",
            if row.is_header {
                "headerRow"
            } else {
                "dataRow"
            },
        ));
        if let Some(height) = row.height_pt {
            start.push_attribute(("height", fmt_float(height).as_str()));
        }
        // Without this the editor divides a row with merged cells evenly.
        if slots.len() != column_count && !col_widths.is_empty() {
            let widths: Vec<u32> = slots
                .iter()
                .map(|slot| slot_width(slot, col_widths))
                .collect();
            start.push_attribute(("columnSpans", join_widths(&widths).as_str()));
        }
        start
    }

    #[allow(clippy::too_many_arguments)]
    fn write_slot(
        &mut self,
        w: &mut Writer<Vec<u8>>,
        table: &Table,
        slot: &Slot<'_>,
        col_widths: &[u32],
        loc: &str,
        table_depth: usize,
        ctx: ContainerCtx,
    ) -> Result<()> {
        let source = match slot.kind {
            SlotKind::Cell(cell) | SlotKind::Continuation(cell) => Some(cell),
            SlotKind::Gap => None,
        };
        let merged = source.is_some_and(|cell| cell.row_span > 1);
        if merged {
            self.report_once(
                "udf.vertical_merge_split",
                DiagnosticSeverity::Info,
                DiagnosticCategory::Compatibility,
                loc,
                "Vertically merged cells were written as separate cells without lines between them, because UYAP Editor cannot merge cells vertically. The text stands in the top cell.",
                "UYAP Editör hücreleri dikey birleştiremediği için birleşik hücreler, aralarında çizgi olmayan ayrı hücreler olarak yazıldı. Metin en üstteki hücrededir.",
            );
        }

        let own_padding = source.map(|cell| cell.padding).unwrap_or_default();
        let padding = CellPadding {
            top_pt: own_padding.top_pt.or(table.default_padding.top_pt),
            right_pt: own_padding.right_pt.or(table.default_padding.right_pt),
            bottom_pt: own_padding.bottom_pt.or(table.default_padding.bottom_pt),
            left_pt: own_padding.left_pt.or(table.default_padding.left_pt),
        };
        if padding.has_any() {
            self.report_once(
                "udf.cell_padding_emulated",
                DiagnosticSeverity::Info,
                DiagnosticCategory::Compatibility,
                loc,
                "UYAP Editor v5.4.20 ignores XML cell padding attributes; padding was emulated via paragraph LeftIndent/RightIndent/SpaceAbove/SpaceBelow inside cells.",
                "UYAP Editör v5.4.20 XML hücre iç boşluğu özniteliklerini yoksaydığı için iç boşluklar hücre içi paragraf girinti/boşluklarıyla benzetildi.",
            );
        }
        if slot.borders.is_asymmetric() {
            self.report_once(
                "udf.asymmetric_cell_border_verified",
                DiagnosticSeverity::Info,
                DiagnosticCategory::Compatibility,
                loc,
                "Per-side cell borders encoded using UYAP Editor v5.4.20 verified borderSpec bitmask (enable=1, top=2, right=4, bottom=8, left=16).",
                "Kenar bazlı hücre kenarlıkları UYAP Editör v5.4.20 doğrulamalı borderSpec bit maskesiyle kodlandı (etkin=1, üst=2, sağ=4, alt=8, sol=16).",
            );
        }
        if slot.borders.has_mixed_visible_styles() {
            self.report_once(
                "udf.mixed_cell_border_styles_collapsed",
                DiagnosticSeverity::Warning,
                DiagnosticCategory::Fidelity,
                loc,
                "A table cell had differing colors, widths, or styles on its four edges; UYAP UDF supports one border style/width/color per cell.",
                "Bir tablo hücresinin dört kenarında farklı renk, kalınlık veya stil vardı; UYAP UDF hücre başına tek bir kenarlık stili/kalınlığı/rengi destekler.",
            );
        }

        let mut c_start = BytesStart::new("cell");
        if slot.col_span > 1 {
            c_start.push_attribute(("colspan", slot.col_span.to_string().as_str()));
        }
        let valign = match source.map(|cell| cell.vertical_align) {
            _ if merged => "top",
            Some(VerticalAlign::Center) => "center",
            Some(VerticalAlign::Bottom) => "bottom",
            Some(VerticalAlign::Top) | None => "top",
        };
        c_start.push_attribute(("align", valign));
        let background = source.and_then(|cell| cell.background);
        if let Some(bg) = background {
            c_start.push_attribute(("background", bg.to_java_argb().to_string().as_str()));
            self.report_once(
                "udf.cell_shading_unverified",
                DiagnosticSeverity::Info,
                DiagnosticCategory::Compatibility,
                loc,
                "Cell background color was serialized, but official UYAP Editor v5.4.20 did not render cell shading visually in Phase 02 tests.",
                "Hücre arka plan rengi yazıldı ancak resmi UYAP Editör v5.4.20 Faz 02 testlerinde hücre gölgelendirmesini görsel olarak çizmedi.",
            );
        }
        self.push_border_detail_attrs(&mut c_start, &slot.borders, true);
        w.write_event(Event::Start(c_start)).map_err(xml_err)?;

        let cell_ctx = ContainerCtx {
            max_width_pt: f64::from(slot_width(slot, col_widths)).max(16.0),
            max_height_pt: ctx.max_height_pt,
            in_table_cell: true,
            page_breaks: false,
            cell_padding: padding,
            table_stretch: if slot.col_span == 1 {
                ctx.table_stretch
            } else {
                0.0
            },
            dark_unrendered_cell_bg: background.map_or(ctx.dark_unrendered_cell_bg, is_dark_color),
        };
        let blocks = match slot.kind {
            SlotKind::Cell(cell) => cell.blocks.as_slice(),
            SlotKind::Continuation(_) | SlotKind::Gap => &[],
        };
        if blocks.is_empty() {
            self.write_paragraph(w, &Paragraph::default(), loc, cell_ctx)?;
        }
        for (index, block) in blocks.iter().enumerate() {
            // Insets belong to the outside of the cell, not to every paragraph.
            let mut cell_ctx = cell_ctx;
            if index != 0 {
                cell_ctx.cell_padding.top_pt = Some(0.0);
            }
            if index + 1 != blocks.len() {
                cell_ctx.cell_padding.bottom_pt = Some(0.0);
            } else if slot.borders.bottom.is_some_and(|edge| edge.is_visible())
                && padding
                    .bottom_pt
                    .is_some_and(|v| v < DEFAULT_CELL_SPACE_BELOW_PT)
                && let Block::Paragraph(p) = block
                && p.style.space_after_pt.unwrap_or_default() < DEFAULT_CELL_SPACE_BELOW_PT
                && p.inlines
                    .iter()
                    .any(|i| matches!(i, Inline::TextRun(run) if !run.text.trim().is_empty()))
            {
                // In 5.4.20, 8 pt descenders touched a ruled edge at 0–1.5 pt.
                // Keep borderless cells tight, including explicit zero margins.
                cell_ctx.cell_padding.bottom_pt = Some(DEFAULT_CELL_SPACE_BELOW_PT);
                self.report_once(
                    "udf.cell_border_clearance",
                    DiagnosticSeverity::Warning,
                    DiagnosticCategory::Compatibility,
                    loc,
                    "The last line in a ruled cell was given 2 pt of clearance so descenders do not touch the border. Check the table's page breaks.",
                    "Harflerin alt çizgiye değmemesi için kenarlıklı hücrenin son satırı altında 2 punto boşluk bırakıldı. Tablonun sayfa sonlarını kontrol edin.",
                );
            }
            self.write_block(
                w,
                block,
                &format!("{loc}[{index}]"),
                table_depth + 1,
                cell_ctx,
            )?;
        }
        w.write_event(Event::End(BytesEnd::new("cell")))
            .map_err(xml_err)?;
        Ok(())
    }

    fn push_border_detail_attrs(
        &mut self,
        el: &mut BytesStart<'_>,
        borders: &CellBorders,
        emit_kind: bool,
    ) {
        if let Some(edge) = borders.first_visible_edge() {
            if emit_kind {
                el.push_attribute(("border", "borderCell"));
            }
            let style_str = match edge.style {
                BorderStyle::Dashed => "borderStyle-dashed",
                BorderStyle::Dotted => "borderStyle-dotted",
                BorderStyle::Double => {
                    self.report_once(
                        "udf.double_border_mapped_to_plain",
                        DiagnosticSeverity::Info,
                        DiagnosticCategory::Compatibility,
                        "table",
                        "UYAP Editor v5.4.20 has no borderStyle-double; double borders were mapped to borderStyle-plain.",
                        "UYAP Editör v5.4.20 çift çizgi kenarlık (borderStyle-double) desteklemediğinden düz çizgi olarak aktarıldı.",
                    );
                    "borderStyle-plain"
                }
                BorderStyle::Thick | BorderStyle::Single | BorderStyle::None => "borderStyle-plain",
            };
            el.push_attribute(("borderStyle", style_str));
            let w_str = fmt_float(edge.width_pt.clamp(0.5, 4.0));
            el.push_attribute(("borderWidth", w_str.as_str()));
            let c_str = edge.color.to_java_argb().to_string();
            el.push_attribute(("borderColor", c_str.as_str()));
            let mask = borders.bitmask().to_string();
            el.push_attribute(("borderSpec", mask.as_str()));
        } else if emit_kind && borders.has_any_explicit_side() {
            el.push_attribute(("border", "borderNone"));
            // Verified on UYAP Editor v5.4.20: spec="1" (enable bit set, 0 side bits) draws NO border.
            el.push_attribute(("borderSpec", "1"));
        }
    }
}

fn paragraph_start(p: &Paragraph) -> BytesStart<'static> {
    let mut start = BytesStart::new("paragraph");
    let resolver = p
        .style_name
        .as_deref()
        .map(to_uyap_attribute)
        .filter(|name| !name.is_empty())
        .unwrap_or_else(|| "hvl-default".to_string());
    start.push_attribute(("resolver", resolver.as_str()));
    if let Some(align) = p.style.alignment {
        let code = match align {
            TextAlignment::Left => "0",
            TextAlignment::Center => "1",
            TextAlignment::Right => "2",
            TextAlignment::Justify => "3",
        };
        start.push_attribute(("Alignment", code));
    }
    start
}

fn push_piece<'p>(lines: &mut [Line<'p>], piece: Piece<'p>) {
    if let Some(line) = lines.last_mut() {
        line.push(piece);
    }
}

fn push_span(el: &mut BytesStart<'_>, start: usize, len: usize) {
    el.push_attribute(("startOffset", start.to_string().as_str()));
    el.push_attribute(("length", len.to_string().as_str()));
}

fn slot_width(slot: &Slot<'_>, col_widths: &[u32]) -> u32 {
    let end = (slot.grid_col + slot.col_span).min(col_widths.len());
    col_widths[slot.grid_col.min(end)..end].iter().sum()
}

fn join_widths(widths: &[u32]) -> String {
    widths
        .iter()
        .map(u32::to_string)
        .collect::<Vec<_>>()
        .join(",")
}

fn tab_set(tabs: &[TabStop]) -> String {
    tabs.iter()
        .map(|t| {
            let a = match t.alignment {
                TabAlignment::Left => "0",
                TabAlignment::Center => "1",
                TabAlignment::Right => "2",
                TabAlignment::Decimal => "3",
            };
            let l = match t.leader {
                TabLeader::None => "0",
                TabLeader::Dot => "1",
                TabLeader::Dash => "2",
            };
            format!("{}:{a}:{l}", fmt_float(t.position_pt))
        })
        .collect::<Vec<_>>()
        .join(",")
}

/// Translates paragraph indents into the way the editor applies them.
///
/// In UYAP the first line starts at `LeftIndent` and `Hanging` is added for the lines after it,
/// while the model (like Word) stores the position of the following lines and how far the first
/// line hangs out to the left. Tab stops count from `LeftIndent`, not from the page margin.
fn paragraph_geometry(p: &Paragraph, ctx: ContainerCtx, native_list: bool) -> ParagraphGeometry {
    let style = &p.style;
    let positive = |value: Option<f64>| value.filter(|v| v.is_finite()).unwrap_or(0.0).max(0.0);
    let (pad_l, pad_r, pad_t, pad_b) = if ctx.in_table_cell {
        // The editor ignores cell padding attributes, so the text itself keeps the distance.
        let pad = |value: Option<f64>, fallback: f64, max: f64| {
            value
                .filter(|v| v.is_finite())
                .unwrap_or(fallback)
                .clamp(0.0, max)
        };
        let padding = &ctx.cell_padding;
        (
            pad(padding.left_pt, DEFAULT_CELL_LEFT_INDENT_PT, 24.0),
            pad(padding.right_pt, DEFAULT_CELL_RIGHT_INDENT_PT, 24.0),
            pad(padding.top_pt, DEFAULT_CELL_SPACE_ABOVE_PT, 18.0),
            pad(padding.bottom_pt, DEFAULT_CELL_SPACE_BELOW_PT, 18.0),
        )
    } else {
        (0.0, 0.0, 0.0, 0.0)
    };

    let text_left = positive(style.left_indent_pt);
    let own_first = style.first_line_indent_pt.unwrap_or(0.0);
    let hanging = positive(style.hanging_indent_pt).max(-own_first.min(0.0));
    let (left, hanging, first_line) = if native_list {
        (text_left.max(MIN_LIST_INDENT_PT), 0.0, 0.0)
    } else if hanging > 0.0 {
        ((text_left - hanging).max(0.0), hanging.min(text_left), 0.0)
    } else {
        (text_left, 0.0, own_first.max(0.0))
    };
    let tabs_from = left;
    let mut geometry = ParagraphGeometry {
        left: left.max(pad_l),
        right: positive(style.right_indent_pt).max(pad_r),
        first_line,
        hanging,
        above: positive(style.space_before_pt).max(pad_t),
        below: positive(style.space_after_pt).max(pad_b),
        tabs: Vec::new(),
    };

    // Large indents in a narrow cell would leave one letter per line.
    let room = (ctx.max_width_pt - MIN_TEXT_WIDTH_PT).max(0.0);
    let taken = geometry.left + geometry.hanging.max(geometry.first_line) + geometry.right;
    if taken > room {
        let scale = room / taken;
        geometry.left *= scale;
        geometry.right *= scale;
        geometry.hanging *= scale;
        geometry.first_line *= scale;
    }

    if geometry.hanging > 0.0
        && !style
            .tabs
            .iter()
            .any(|t| t.position_pt > tabs_from + 0.5 && t.position_pt < text_left + 0.5)
    {
        geometry.tabs.push(TabStop {
            position_pt: geometry.hanging,
            alignment: TabAlignment::Left,
            leader: TabLeader::None,
        });
    }
    geometry
        .tabs
        .extend(style.tabs.iter().filter_map(|t| t.shifted(tabs_from)));
    geometry
}

impl ParagraphGeometry {
    /// Geometry of one line of a paragraph that is written as several paragraphs.
    fn for_line(&self, first: bool, last: bool) -> Self {
        let mut line = self.clone();
        if !first {
            line.left += line.hanging;
            line.tabs = self
                .tabs
                .iter()
                .filter_map(|t| t.shifted(line.hanging))
                .collect();
            line.hanging = 0.0;
            line.first_line = 0.0;
            line.above = 0.0;
        }
        if !last {
            line.below = 0.0;
        }
        line
    }
}

fn map_bullet_type(raw: Option<&str>) -> &'static str {
    let Some(v) = raw else {
        return "BULLET_TYPE_ELLIPSE";
    };
    if v.starts_with("BULLET_TYPE_") {
        return match v {
            "BULLET_TYPE_ARROW" => "BULLET_TYPE_ARROW",
            "BULLET_TYPE_DIAMOND" => "BULLET_TYPE_DIAMOND",
            "BULLET_TYPE_DIAMOND_2" => "BULLET_TYPE_DIAMOND_2",
            "BULLET_TYPE_RECTANGLE" => "BULLET_TYPE_RECTANGLE",
            "BULLET_TYPE_RECTANGLE_D" => "BULLET_TYPE_RECTANGLE_D",
            "BULLET_TYPE_TRIANGLE" => "BULLET_TYPE_TRIANGLE",
            _ => "BULLET_TYPE_ELLIPSE",
        };
    }
    "BULLET_TYPE_ELLIPSE"
}

fn map_number_type(raw: Option<&str>) -> &'static str {
    let Some(v) = raw else {
        return "NUMBER_TYPE_NUMBER_TRE";
    };
    if v.starts_with("NUMBER_TYPE_") {
        return match v {
            "NUMBER_TYPE_NUMBER_DOT" => "NUMBER_TYPE_NUMBER_DOT",
            "NUMBER_TYPE_NUMBER_PARANTHESE" => "NUMBER_TYPE_NUMBER_PARANTHESE",
            "NUMBER_TYPE_NUMBER_D_PARANTHESE" => "NUMBER_TYPE_NUMBER_D_PARANTHESE",
            "NUMBER_TYPE_CHAR_SMALL_DOT" => "NUMBER_TYPE_CHAR_SMALL_DOT",
            "NUMBER_TYPE_CHAR_SMALL_PARANTHESE" => "NUMBER_TYPE_CHAR_SMALL_PARANTHESE",
            "NUMBER_TYPE_CHAR_SMALL_TRE" => "NUMBER_TYPE_CHAR_SMALL_TRE",
            "NUMBER_TYPE_CHAR_BIG_DOT" => "NUMBER_TYPE_CHAR_BIG_DOT",
            "NUMBER_TYPE_CHAR_BIG_PARANTHESE" => "NUMBER_TYPE_CHAR_BIG_PARANTHESE",
            "NUMBER_TYPE_CHAR_BIG_TRE" => "NUMBER_TYPE_CHAR_BIG_TRE",
            "NUMBER_TYPE_ROMAN_BIG_DOT" => "NUMBER_TYPE_ROMAN_BIG_DOT",
            "NUMBER_TYPE_ROMAN_SMALL_DOT" => "NUMBER_TYPE_ROMAN_SMALL_DOT",
            _ => "NUMBER_TYPE_NUMBER_TRE",
        };
    }
    match v.to_ascii_lowercase().as_str() {
        "lowerletter" => "NUMBER_TYPE_CHAR_SMALL_DOT",
        "upperletter" => "NUMBER_TYPE_CHAR_BIG_DOT",
        "lowerroman" => "NUMBER_TYPE_ROMAN_SMALL_DOT",
        "upperroman" => "NUMBER_TYPE_ROMAN_BIG_DOT",
        "decimal" => "NUMBER_TYPE_NUMBER_DOT",
        _ => "NUMBER_TYPE_NUMBER_TRE",
    }
}

/// Returns whole-point column widths that fit into `printable_w`, and whether the table had to be
/// narrowed for that.
fn resolve_table_column_widths(table: &Table, printable_w: f64) -> (Vec<u32>, bool) {
    if table.column_count == 0 {
        return (Vec::new(), false);
    }
    let mut widths: Vec<f64> = if table.column_widths.len() == table.column_count {
        table
            .column_widths
            .iter()
            .map(|cw| match cw {
                ColumnWidth::Points(pt) if *pt > 0.0 => *pt,
                ColumnWidth::Percent(pct) if *pct > 0.0 => (printable_w * (*pct / 100.0)).max(12.0),
                _ => printable_w / (table.column_count as f64),
            })
            .collect()
    } else {
        vec![printable_w / (table.column_count as f64); table.column_count]
    };

    let sum: f64 = widths.iter().sum();
    let max_budget = printable_w.floor().max(table.column_count as f64);
    let scaled = sum > max_budget;
    if scaled {
        let ratio = max_budget / sum;
        for w in &mut widths {
            *w = (*w * ratio).max(4.0);
        }
    }

    // Guarantee rounded integer columnSpans sum strictly <= max_budget so multi-column tables
    // never trip validate.table_exceeds_page_width after rounding.
    let mut rounded: Vec<u32> = widths.iter().map(|w| w.round().max(1.0) as u32).collect();
    let budget_u32 = max_budget as u32;
    let mut total_u32: u32 = rounded.iter().copied().sum();
    while total_u32 > budget_u32 {
        if let Some((idx, &max_w)) = rounded.iter().enumerate().max_by_key(|(_, v)| **v)
            && max_w > 1
        {
            rounded[idx] -= 1;
            total_u32 -= 1;
        } else {
            break;
        }
    }
    (rounded, scaled)
}

/// Maps source page dimensions to official UYAP Document Editor v5.4.20 `mediaSizeName` codes
/// confirmed from `tr.com.havelsan.uyap.system.editor.common.text.gs`:
/// `"1"` = ISO A4, `"2"` = ISO A5, `"3"` = NA Letter, `"4"` = JIS B5, `"5"` = NA Legal.
fn resolve_uyap_media_size(width_pt: f64, height_pt: f64) -> (&'static str, f64, f64, bool) {
    let (short, long) = if width_pt <= height_pt {
        (width_pt, height_pt)
    } else {
        (height_pt, width_pt)
    };
    const SUPPORTED: &[(&str, f64, f64)] = &[
        ("1", A4_WIDTH_PT, A4_HEIGHT_PT), // ISO A4
        ("2", 419.53, 595.28),            // ISO A5
        ("3", 612.0, 792.0),              // NA Letter
        ("4", 515.91, 728.50),            // JIS B5
        ("5", 612.0, 1008.0),             // NA Legal
    ];
    for &(code, sw, sh) in SUPPORTED {
        if (short - sw).abs() <= 4.0 && (long - sh).abs() <= 4.0 {
            return (code, sw, sh, true);
        }
    }
    ("1", A4_WIDTH_PT, A4_HEIGHT_PT, false)
}

/// Returns the link target if the editor may open it: web and e-mail addresses only, never
/// `javascript:`, `file:` or other schemes that could run or open something on the reader's machine.
pub fn uyap_link_url(target: &str) -> Option<String> {
    let t = target.trim();
    if t.is_empty() || t.len() > 2048 || t.chars().any(char::is_control) {
        return None;
    }
    let lower = t.to_ascii_lowercase();
    if !["https://", "http://", "mailto:"]
        .iter()
        .any(|scheme| lower.starts_with(scheme))
    {
        return None;
    }
    let mut url = String::with_capacity(t.len());
    for ch in t.chars() {
        if ch as u32 > 0xFFFF || matches!(ch, '\u{FFFE}' | '\u{FFFF}') {
            let mut buf = [0u8; 4];
            for byte in ch.encode_utf8(&mut buf).bytes() {
                url.push_str(&format!("%{byte:02X}"));
            }
        } else {
            url.push(ch);
        }
    }
    Some(url)
}

fn relative_luminance(c: Color) -> f64 {
    (0.2126 * f64::from(c.r) + 0.7152 * f64::from(c.g) + 0.0722 * f64::from(c.b)) / 255.0
}

fn is_dark_color(c: Color) -> bool {
    relative_luminance(c) < 0.45
}

fn is_light_color(c: Color) -> bool {
    relative_luminance(c) > 0.72
}

fn write_page_format(
    writer: &mut Writer<Vec<u8>>,
    doc: &Document,
    resolved_media_code: &str,
) -> Result<()> {
    let p = &doc.page_layout;
    let mut pf = BytesStart::new("pageFormat");
    pf.push_attribute(("mediaSizeName", resolved_media_code));
    let lm = fmt_float(p.margins.left_pt);
    let rm = fmt_float(p.margins.right_pt);
    let tm = fmt_float(p.margins.top_pt);
    let bm = fmt_float(p.margins.bottom_pt);
    let ho = fmt_float(p.header_offset_pt);
    let fo = fmt_float(p.footer_offset_pt);
    pf.push_attribute(("leftMargin", lm.as_str()));
    pf.push_attribute(("rightMargin", rm.as_str()));
    pf.push_attribute(("topMargin", tm.as_str()));
    pf.push_attribute(("bottomMargin", bm.as_str()));
    pf.push_attribute((
        "paperOrientation",
        match p.orientation {
            PageOrientation::Portrait => "1",
            PageOrientation::Landscape => "0",
        },
    ));
    pf.push_attribute(("headerFOffset", ho.as_str()));
    pf.push_attribute(("footerFOffset", fo.as_str()));
    writer.write_event(Event::Empty(pf)).map_err(xml_err)?;
    Ok(())
}

fn write_styles(writer: &mut Writer<Vec<u8>>, state: &mut SerializerState<'_>) -> Result<()> {
    let doc = state.doc;
    writer
        .write_event(Event::Start(BytesStart::new("styles")))
        .map_err(xml_err)?;

    let has_default = doc.styles.iter().any(|s| s.name == "default");
    let has_hvl_default = doc.styles.iter().any(|s| s.name == "hvl-default");

    if !has_default {
        let mut s = BytesStart::new("style");
        s.push_attribute(("name", "default"));
        s.push_attribute(("description", "Geçerli"));
        s.push_attribute(("family", "Dialog"));
        s.push_attribute(("size", "12"));
        s.push_attribute(("bold", "false"));
        s.push_attribute(("italic", "false"));
        s.push_attribute(("foreground", "-13421773"));
        s.push_attribute((
            "FONT_ATTRIBUTE_KEY",
            "javax.swing.plaf.FontUIResource[family=Dialog,name=Dialog,style=plain,size=12]",
        ));
        writer.write_event(Event::Empty(s)).map_err(xml_err)?;
    }

    if !has_hvl_default {
        let mut s = BytesStart::new("style");
        s.push_attribute(("name", "hvl-default"));
        s.push_attribute(("description", "Gövde"));
        s.push_attribute(("family", DEFAULT_FONT_FAMILY));
        s.push_attribute(("size", "12"));
        s.push_attribute(("bold", "false"));
        s.push_attribute(("italic", "false"));
        writer.write_event(Event::Empty(s)).map_err(xml_err)?;
    }

    for style in &doc.styles {
        write_style_node(writer, style, state)?;
    }

    writer
        .write_event(Event::End(BytesEnd::new("styles")))
        .map_err(xml_err)?;
    Ok(())
}

fn write_style_node(
    writer: &mut Writer<Vec<u8>>,
    style: &StyleDefinition,
    state: &mut SerializerState<'_>,
) -> Result<()> {
    let mut s = BytesStart::new("style");
    s.push_attribute(("name", to_uyap_attribute(&style.name).as_str()));
    if let Some(desc) = &style.description {
        s.push_attribute(("description", to_uyap_attribute(desc).as_str()));
    }
    push_text_style_attrs(&mut s, &style.text, state);
    writer.write_event(Event::Empty(s)).map_err(xml_err)?;
    Ok(())
}

fn push_text_style_attrs(
    el: &mut BytesStart<'_>,
    style: &TextStyle,
    state: &mut SerializerState<'_>,
) {
    if let Some(family) = &style.font_family {
        el.push_attribute(("family", to_uyap_attribute(family).as_str()));
    }
    if let Some(size) = style.font_size_pt {
        let sz = state.font_size(size);
        el.push_attribute(("size", sz.as_str()));
    }
    if let Some(bold) = style.bold {
        el.push_attribute(("bold", if bold { "true" } else { "false" }));
    }
    if let Some(italic) = style.italic {
        el.push_attribute(("italic", if italic { "true" } else { "false" }));
    }
    if let Some(underline) = style.underline {
        el.push_attribute(("underline", if underline { "true" } else { "false" }));
    }
    if let Some(strike) = style.strikethrough {
        el.push_attribute(("strike", if strike { "true" } else { "false" }));
    }
    if let Some(fg) = style.foreground {
        let v = fg.to_java_argb().to_string();
        el.push_attribute(("foreground", v.as_str()));
    }
    if let Some(bg) = style.background {
        let v = bg.to_java_argb().to_string();
        el.push_attribute(("background", v.as_str()));
    }
}

fn serialize_document_properties(
    doc: &Document,
    diagnostics: &mut DiagnosticCollector,
) -> Result<Option<Vec<u8>>> {
    let mut entries = Vec::new();
    for (k, v) in &doc.metadata.custom_properties {
        if k.eq_ignore_ascii_case(VERIFICATION_CODE_KEY) {
            diagnostics.push(Diagnostic::new(
                "udf.verification_code_omitted",
                DiagnosticSeverity::Warning,
                DiagnosticCategory::Signature,
                "documentproperties.xml",
                "Source UYAP verification code was intentionally omitted from the unsigned output archive.",
                "Kaynak UYAP doğrulama kodu imzasız çıktı arşivinden bilerek çıkarıldı.",
            ));
            continue;
        }
        entries.push((to_uyap_attribute(k), to_uyap_text(v).text));
    }
    if entries.is_empty() {
        return Ok(None);
    }

    let mut w = Writer::new(Vec::new());
    w.write_event(Event::Decl(BytesDecl::new("1.0", Some("UTF-8"), None)))
        .map_err(xml_err)?;
    w.write_event(Event::Start(BytesStart::new("properties")))
        .map_err(xml_err)?;
    for (k, v) in entries {
        let mut e = BytesStart::new("entry");
        e.push_attribute(("key", k.as_str()));
        w.write_event(Event::Start(e)).map_err(xml_err)?;
        w.write_event(Event::Text(BytesText::new(&v)))
            .map_err(xml_err)?;
        w.write_event(Event::End(BytesEnd::new("entry")))
            .map_err(xml_err)?;
    }
    w.write_event(Event::End(BytesEnd::new("properties")))
        .map_err(xml_err)?;
    Ok(Some(w.into_inner()))
}

fn write_safe_cdata(writer: &mut Writer<Vec<u8>>, text: &str) -> Result<()> {
    let mut rest = text;
    loop {
        if let Some(idx) = rest.find("]]>") {
            let chunk = &rest[..idx + 2];
            writer
                .write_event(Event::CData(BytesCData::new(chunk)))
                .map_err(xml_err)?;
            rest = &rest[idx + 2..];
        } else {
            writer
                .write_event(Event::CData(BytesCData::new(rest)))
                .map_err(xml_err)?;
            break;
        }
    }
    Ok(())
}

fn push_opt_f64(el: &mut BytesStart<'_>, attr: &str, value: Option<f64>) {
    if let Some(v) = value
        && v.is_finite()
        && v.abs() > f64::EPSILON
    {
        let s = fmt_float(v);
        el.push_attribute((attr, s.as_str()));
    }
}

fn fmt_float(v: f64) -> String {
    if !v.is_finite() {
        return "0".to_string();
    }
    let rounded = (v * 100.0).round() / 100.0;
    if (rounded - rounded.trunc()).abs() < 1e-9 {
        format!("{rounded:.1}")
    } else {
        let s = format!("{rounded:.2}");
        s.trim_end_matches('0').to_string()
    }
}

fn fmt_num_clean(v: f64) -> String {
    if !v.is_finite() {
        return "0".to_string();
    }
    let rounded = (v * 100.0).round() / 100.0;
    if (rounded - rounded.trunc()).abs() < 1e-9 {
        format!("{}", rounded as i64)
    } else {
        let s = format!("{rounded:.2}");
        s.trim_end_matches('0').to_string()
    }
}

fn xml_err(e: impl std::fmt::Display) -> UdfError {
    UdfError::Serialization(e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::reader::read_udf_bytes;
    use udfora_document::{BorderEdge, Hyperlink, ImageElement, TableCell, TextRun};

    #[test]
    fn roundtrips_turkish_paragraphs_and_colspan_table_with_uyap_border_spec() {
        let mut doc = Document::default();
        doc.body.push(Block::Paragraph(Paragraph::from_text(
            "T.C. İSTANBUL ANADOLU ASLİYE HUKUK MAHKEMESİ — çğıİöşü ÇĞIÖŞÜ ]]> test",
        )));

        let border = CellBorders::all(BorderEdge::single(0.75, Color::BLACK));
        assert_eq!(border.bitmask(), 31); // verified UYAP v5.4.20 all-4-sides bitmask!

        let mut c0 = TableCell::new(0, 0, vec![Block::Paragraph(Paragraph::from_text("Başlık"))]);
        c0.col_span = 2;
        c0.borders = border;
        let mut c1 = TableCell::new(1, 0, vec![Block::Paragraph(Paragraph::from_text("Davacı"))]);
        c1.borders = border;
        let mut c2 = TableCell::new(
            1,
            1,
            vec![Block::Paragraph(Paragraph::from_text("Şükrü Öztürk"))],
        );
        c2.borders = border;

        doc.body.push(Block::Table(Table {
            name: Some("DavaTablosu".to_string()),
            column_count: 2,
            column_widths: vec![ColumnWidth::Points(180.0), ColumnWidth::Points(300.0)],
            default_borders: border,
            default_padding: Default::default(),
            rows: vec![
                TableRow {
                    name: None,
                    is_header: true,
                    height_pt: Some(24.0),
                    cells: vec![c0],
                },
                TableRow {
                    name: None,
                    is_header: false,
                    height_pt: None,
                    cells: vec![c1, c2],
                },
            ],
        }));

        let out = write_udf_bytes(&doc, &UdfWriteOptions::default()).unwrap();
        assert!(
            out.content_xml.contains(r#"columnSpans="180,300""#),
            "columnSpans must be integers for UYAP v5.4.20: {}",
            out.content_xml
        );
        assert!(out.content_xml.contains(r#"borderSpec="31""#));

        let parsed = read_udf_bytes(&out.archive_bytes, &SecurityLimits::default()).unwrap();
        assert_eq!(parsed.document.plain_text(), doc.plain_text());
        assert_eq!(parsed.inspection.stats.tables, 1);
        assert_eq!(parsed.inspection.stats.merged_cells, 1);
        assert_eq!(parsed.inspection.format_id.as_deref(), Some("1.8"));
    }

    fn paragraph(inlines: Vec<Inline>) -> Paragraph {
        Paragraph {
            style_name: Some("hvl-default".to_string()),
            inlines,
            ..Paragraph::default()
        }
    }

    fn text(value: &str) -> Inline {
        Inline::TextRun(TextRun::plain(value))
    }

    fn doc_with(blocks: Vec<Block>) -> Document {
        Document {
            body: blocks,
            ..Document::default()
        }
    }

    fn write(doc: &Document) -> UdfWriteOutput {
        write_udf_bytes(doc, &UdfWriteOptions::default()).unwrap()
    }

    fn read(out: &UdfWriteOutput) -> Document {
        read_udf_bytes(&out.archive_bytes, &SecurityLimits::default())
            .unwrap()
            .document
    }

    fn body_paragraphs(doc: &Document) -> Vec<&Paragraph> {
        doc.body
            .iter()
            .filter_map(|b| match b {
                Block::Paragraph(p) => Some(p),
                _ => None,
            })
            .collect()
    }

    /// UYAP joins the words around a line break, so "Ankara\n2024" would read "Ankara2024".
    #[test]
    fn line_breaks_become_paragraphs_with_the_spacing_of_the_original() {
        let mut p = paragraph(vec![text("Ankara"), Inline::LineBreak, text("2024\nMart")]);
        p.style.space_before_pt = Some(12.0);
        p.style.space_after_pt = Some(6.0);
        p.style.first_line_indent_pt = Some(35.0);
        let doc = read(&write(&doc_with(vec![Block::Paragraph(p)])));
        let lines = body_paragraphs(&doc);
        let texts: Vec<String> = lines.iter().map(|p| p.plain_text()).collect();
        assert_eq!(texts, ["Ankara", "2024", "Mart"]);
        let above: Vec<_> = lines.iter().map(|p| p.style.space_before_pt).collect();
        let below: Vec<_> = lines.iter().map(|p| p.style.space_after_pt).collect();
        let first: Vec<_> = lines.iter().map(|p| p.style.first_line_indent_pt).collect();
        assert_eq!(above, [Some(12.0), None, None]);
        assert_eq!(below, [None, None, Some(6.0)]);
        assert_eq!(first, [Some(35.0), None, None]);
    }

    #[test]
    fn hanging_indent_uses_uyap_geometry_and_survives_a_round_trip() {
        let mut p = paragraph(vec![text("1."), Inline::Tab, text("Uzun madde")]);
        p.style.left_indent_pt = Some(54.0);
        p.style.hanging_indent_pt = Some(18.0);
        let out = write(&doc_with(vec![Block::Paragraph(p.clone())]));
        assert!(
            out.content_xml
                .contains(r#"LeftIndent="36.0" Hanging="18.0" TabSet="18.0:0:0""#),
            "{}",
            out.content_xml
        );
        let doc = read(&out);
        let style = &body_paragraphs(&doc)[0].style;
        assert_eq!(style.left_indent_pt, Some(54.0));
        assert_eq!(style.hanging_indent_pt, Some(18.0));

        // Some parsers write the same layout as a negative first line indent.
        p.style.hanging_indent_pt = None;
        p.style.first_line_indent_pt = Some(-18.0);
        assert_eq!(
            write(&doc_with(vec![Block::Paragraph(p)])).content_xml,
            out.content_xml
        );
    }

    #[test]
    fn sub_lists_restart_under_every_item_with_their_own_list_id() {
        let item = |level: u8| {
            let mut p = paragraph(vec![text("madde")]);
            p.style.list = Some(ListItem {
                kind: ListKind::Numbered,
                level,
                list_id: "7".to_string(),
                marker_style: Some("decimal".to_string()),
            });
            Block::Paragraph(p)
        };
        let out = write(&doc_with(vec![item(0), item(1), item(1), item(0), item(1)]));
        let doc = read(&out);
        let ids: Vec<String> = body_paragraphs(&doc)
            .iter()
            .map(|p| p.style.list.as_ref().unwrap().list_id.clone())
            .collect();
        assert_eq!(ids[0], "7");
        assert_eq!(ids[3], ids[0], "the outer list continues");
        assert_eq!(ids[1], ids[2]);
        assert_ne!(ids[1], ids[0]);
        assert_ne!(ids[4], ids[1], "the inner list starts again at 1");
    }

    #[test]
    fn links_survive_a_round_trip_and_unsafe_targets_never_reach_the_file() {
        let link = |target: &str, runs: &[&str]| {
            Inline::Hyperlink(Hyperlink {
                target: target.to_string(),
                runs: runs.iter().map(|r| TextRun::plain(*r)).collect(),
            })
        };
        let out = write(&doc_with(vec![Block::Paragraph(paragraph(vec![
            link("https://www.example.org/?a=1&b=\"2\"", &["Karar ", "metni"]),
            text(" ve "),
            link("mailto:bilgi@example.org", &["e-posta"]),
            text(" "),
            link("JavaScript:alert(1)", &["tuzak"]),
            text(" "),
            link("file:///etc/passwd", &["dosya"]),
        ]))]));
        let links: Vec<(String, usize)> = body_paragraphs(&read(&out))[0]
            .inlines
            .iter()
            .filter_map(|i| match i {
                Inline::Hyperlink(l) => Some((l.target.clone(), l.runs.len())),
                _ => None,
            })
            .collect();
        assert_eq!(
            links,
            [
                ("https://www.example.org/?a=1&b=\"2\"".to_string(), 2),
                ("mailto:bilgi@example.org".to_string(), 1)
            ]
        );
        let lower = out.content_xml.to_ascii_lowercase();
        assert!(!lower.contains("javascript:") && !lower.contains("file:///"));
        assert!(out.content_xml.contains("tuzak"));
        assert!(
            out.diagnostics
                .iter()
                .any(|d| d.code == "udf.hyperlink_flattened" && d.message_en.starts_with("2 "))
        );
    }

    #[test]
    fn names_with_control_or_emoji_characters_cannot_break_the_file() {
        let mut p = paragraph(vec![text("metin")]);
        p.style_name = Some("Stil\u{1}💊".to_string());
        p.default_text_style.font_family = Some("Yazı\u{0}Tipi😀".to_string());
        let out = write(&doc_with(vec![Block::Paragraph(p)]));
        assert!(
            out.content_xml
                .chars()
                .all(|c| { c == '\n' || (c >= ' ' && (c as u32) <= 0xFFFF) })
        );
        assert!(out.content_xml.contains("Stil[hap]"));
        read(&out);
    }

    #[test]
    fn narrow_cells_keep_room_for_text_next_to_large_indents() {
        let mut p = paragraph(vec![text("dar")]);
        p.style.left_indent_pt = Some(72.0);
        p.style.hanging_indent_pt = Some(36.0);
        p.style.right_indent_pt = Some(20.0);
        let ctx = ContainerCtx {
            max_width_pt: 60.0,
            max_height_pt: 700.0,
            in_table_cell: true,
            page_breaks: false,
            cell_padding: CellPadding::default(),
            table_stretch: 0.0,
            dark_unrendered_cell_bg: false,
        };
        let geometry = paragraph_geometry(&p, ctx, false);
        assert!(
            geometry.left + geometry.hanging + geometry.right <= 60.0 - MIN_TEXT_WIDTH_PT + 0.01
        );
    }

    #[test]
    fn image_rows_take_paragraph_indents_into_account() {
        let mut doc = doc_with(Vec::new());
        doc.resources.push(ImageResource {
            id: "img".to_string(),
            sha256_hex: "00".to_string(),
            media_type: "image/png".to_string(),
            bytes: vec![1, 2, 3],
            pixel_width: 1,
            pixel_height: 1,
        });
        let image = |width_pt| {
            Inline::Image(ImageElement {
                resource_id: "img".to_string(),
                width_pt,
                height_pt: 50.0,
                anchor: ImageAnchor::Inline,
                alt_text: None,
            })
        };
        let mut p = paragraph(vec![image(200.0), image(200.0)]);
        p.style.left_indent_pt = Some(150.0);
        doc.body.push(Block::Paragraph(p));
        let out = write(&doc);
        let read_back = read(&out);
        assert_eq!(body_paragraphs(&read_back).len(), 2);
    }
}
