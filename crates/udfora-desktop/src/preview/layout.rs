//! Approximate page layout of a UDF document.
//!
//! Turns the document model into positioned text, rules and images, one [`PageScene`] per page.
//! It is a reading aid that shows what the file contains and in which order. The official UYAP
//! Editor breaks lines and pages itself, so nothing here predicts its page numbers.
//!
//! The module has no user interface dependency: text widths come from [`TextMeasure`].

use std::collections::HashMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use udfora_document::{
    Block, BorderEdge, BorderStyle, CellBorders, Color, ColumnWidth, Document, HeaderFooterSection,
    Inline, LineSpacing, ListItem, ListKind, Paragraph, ParagraphStyle, TabAlignment, Table,
    TableCell, TextAlignment, TextStyle, VerticalAlign,
};

/// Pages laid out for the preview. A longer document is cut here and marked as truncated.
pub const MAX_PAGES: usize = 500;
/// Positioned items over the whole document, so a hostile file cannot exhaust memory.
const MAX_ITEMS: usize = 600_000;
const MAX_TABLE_DEPTH: usize = 12;
const MAX_TABLE_COLUMNS: usize = 256;
const MAX_TABLE_ROWS: usize = 20_000;

const DEFAULT_FONT_PT: f32 = 12.0;
const DEFAULT_FONT_FAMILY: &str = "Times New Roman";
/// Single line height relative to the font size, close to Java's Times metrics.
const LINE_HEIGHT: f32 = 1.15;
/// Distance from the top of a line to its baseline, relative to the font size.
const ASCENT: f32 = 0.92;
const DEFAULT_TAB_PT: f32 = 36.0;
const CELL_INSET_PT: f32 = 1.0;
const MAX_WORD_CHARS: usize = 256;

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct FontKey {
    pub family: Arc<str>,
    pub bold: bool,
    pub italic: bool,
}

/// Supplies the width of a piece of text at a font size of one point.
pub trait TextMeasure {
    fn advance(&mut self, text: &str, font: &FontKey) -> f32;
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Area {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
}

#[derive(Debug, Clone, PartialEq)]
pub struct TextItem {
    pub x: f32,
    pub baseline: f32,
    pub width: f32,
    pub text: String,
    pub font: FontKey,
    pub size: f32,
    pub color: Color,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LineItem {
    pub from: (f32, f32),
    pub to: (f32, f32),
    pub thickness: f32,
    pub color: Color,
    pub style: BorderStyle,
}

#[derive(Debug, Clone, PartialEq)]
pub enum SceneItem {
    Highlight {
        area: Area,
        color: Color,
    },
    Text(TextItem),
    Line(LineItem),
    /// `resource` indexes [`Document::resources`].
    Image {
        area: Area,
        resource: usize,
    },
    /// Content the preview cannot draw. The reader sees an empty frame, never a silent gap.
    Missing {
        area: Area,
    },
}

impl SceneItem {
    fn vertical_extent(&self) -> (f32, f32) {
        match self {
            Self::Highlight { area, .. } | Self::Image { area, .. } | Self::Missing { area } => {
                (area.y, area.y + area.height)
            }
            Self::Text(t) => (t.baseline - ASCENT * t.size, t.baseline + 0.25 * t.size),
            Self::Line(l) => (l.from.1.min(l.to.1), l.from.1.max(l.to.1)),
        }
    }

    /// The part a page break must not cut through. Tight line spacing lets the boxes of two lines
    /// overlap, their letters do not.
    fn solid_extent(&self) -> (f32, f32) {
        match self {
            Self::Text(t) => (t.baseline - 0.7 * t.size, t.baseline + 0.1 * t.size),
            other => other.vertical_extent(),
        }
    }

    fn shifted(mut self, dx: f32, dy: f32) -> Self {
        match &mut self {
            Self::Highlight { area, .. } | Self::Image { area, .. } | Self::Missing { area } => {
                area.x += dx;
                area.y += dy;
            }
            Self::Text(t) => {
                t.x += dx;
                t.baseline += dy;
            }
            Self::Line(l) => {
                l.from = (l.from.0 + dx, l.from.1 + dy);
                l.to = (l.to.0 + dx, l.to.1 + dy);
            }
        }
        self
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct PageScene {
    pub width: f32,
    pub height: f32,
    pub items: Vec<SceneItem>,
}

#[derive(Debug, Clone)]
pub struct LaidOutDocument {
    pub pages: Vec<Arc<PageScene>>,
    /// `true` when the document continues after the last page of the preview.
    pub truncated: bool,
}

/// Lays out the whole document. Returns `None` when `cancel` was set while working.
pub fn lay_out(
    doc: &Document,
    measure: &mut dyn TextMeasure,
    cancel: &AtomicBool,
) -> Option<LaidOutDocument> {
    let page = PageBox::of(doc);
    let mut builder = Builder {
        doc,
        measure,
        cancel,
        cancelled: false,
        items: 0,
        counters: HashMap::new(),
        fonts: HashMap::new(),
    };

    let headers = builder.sections(&doc.headers, page.content_width);
    let footers = builder.sections(&doc.footers, page.content_width);
    let flow = builder.flow(&doc.body, page.content_width, 0);
    let item_limit_reached = builder.items >= MAX_ITEMS;
    if builder.cancelled {
        return None;
    }

    let mut paginator = Paginator::new(&page, &headers, &footers);
    for entry in flow {
        if cancel.load(Ordering::Relaxed) {
            return None;
        }
        if paginator.truncated {
            break;
        }
        match entry {
            Flow::PageBreak => paginator.break_page(),
            Flow::Band(band) => paginator.place(band),
        }
    }
    let truncated = paginator.truncated || item_limit_reached;
    Some(LaidOutDocument {
        pages: paginator.finish(),
        truncated,
    })
}

/// The marker UYAP draws in front of a list item.
fn list_marker(item: &ListItem, number: u32) -> String {
    let style = item.marker_style.as_deref().unwrap_or_default();
    if item.kind == ListKind::Bulleted {
        return match style.strip_prefix("BULLET_TYPE_").unwrap_or_default() {
            "ARROW" => "➤",
            "DIAMOND" => "◆",
            "DIAMOND_2" => "❖",
            "RECTANGLE" => "■",
            "RECTANGLE_D" => "□",
            "TRIANGLE" => "▶",
            _ => "•",
        }
        .to_string();
    }
    let value = if style.contains("ROMAN") {
        roman(number)
    } else if style.contains("CHAR") {
        letters(number)
    } else {
        number.to_string()
    };
    let value = if style.contains("SMALL") {
        value.to_lowercase()
    } else {
        value
    };
    if style.contains("D_PARANTHESE") {
        format!("({value})")
    } else if style.contains("PARANTHESE") {
        format!("{value})")
    } else if style.contains("DOT") {
        format!("{value}.")
    } else {
        format!("{value}-")
    }
}

fn letters(number: u32) -> String {
    let mut n = number.max(1);
    let mut out = Vec::new();
    while n > 0 {
        n -= 1;
        out.push(char::from(b'A' + (n % 26) as u8));
        n /= 26;
    }
    out.iter().rev().collect()
}

fn roman(number: u32) -> String {
    if number == 0 || number > 3999 {
        return number.to_string();
    }
    let mut rest = number;
    let mut out = String::new();
    for (value, digits) in [
        (1000, "M"),
        (900, "CM"),
        (500, "D"),
        (400, "CD"),
        (100, "C"),
        (90, "XC"),
        (50, "L"),
        (40, "XL"),
        (10, "X"),
        (9, "IX"),
        (5, "V"),
        (4, "IV"),
        (1, "I"),
    ] {
        while rest >= value {
            out.push_str(digits);
            rest -= value;
        }
    }
    out
}

/// Model measurements are untrusted `f64`s; this maps them into a drawable range.
fn pt(value: f64, min: f32, max: f32) -> f32 {
    if value.is_finite() {
        (value as f32).clamp(min, max)
    } else {
        min
    }
}

struct PageBox {
    width: f32,
    height: f32,
    left: f32,
    content_width: f32,
    top: f32,
    bottom: f32,
    header_offset: f32,
    footer_offset: f32,
}

impl PageBox {
    fn of(doc: &Document) -> Self {
        let layout = &doc.page_layout;
        let width = pt(layout.width_pt, 72.0, 5000.0);
        let height = pt(layout.height_pt, 72.0, 5000.0);
        let left = pt(layout.margins.left_pt, 0.0, width * 0.45);
        let right = pt(layout.margins.right_pt, 0.0, width * 0.45);
        Self {
            width,
            height,
            left,
            content_width: width - left - right,
            top: pt(layout.margins.top_pt, 0.0, height * 0.4),
            bottom: height - pt(layout.margins.bottom_pt, 0.0, height * 0.4),
            header_offset: pt(layout.header_offset_pt, 0.0, height * 0.3),
            footer_offset: pt(layout.footer_offset_pt, 0.0, height * 0.3),
        }
    }
}

/// A strip of content that stays on one page if it fits on one.
#[derive(Debug, Default)]
struct Band {
    height: f32,
    items: Vec<SceneItem>,
}

enum Flow {
    Band(Band),
    PageBreak,
}

struct Section {
    start_page: u32,
    height: f32,
    items: Vec<SceneItem>,
}

struct Paginator<'a> {
    page: &'a PageBox,
    headers: &'a [Section],
    footers: &'a [Section],
    pages: Vec<Arc<PageScene>>,
    items: Vec<SceneItem>,
    top: f32,
    bottom: f32,
    y: f32,
    truncated: bool,
}

impl<'a> Paginator<'a> {
    fn new(page: &'a PageBox, headers: &'a [Section], footers: &'a [Section]) -> Self {
        let mut paginator = Self {
            page,
            headers,
            footers,
            pages: Vec::new(),
            items: Vec::new(),
            top: page.top,
            bottom: page.bottom,
            y: page.top,
            truncated: false,
        };
        paginator.start_page();
        paginator
    }

    fn section_for(sections: &[Section], page_number: usize) -> Option<&Section> {
        sections
            .iter()
            .filter(|s| s.start_page as usize <= page_number)
            .max_by_key(|s| s.start_page)
    }

    fn start_page(&mut self) {
        let number = self.pages.len() + 1;
        self.top = self.page.top;
        self.bottom = self.page.bottom;
        if let Some(header) = Self::section_for(self.headers, number) {
            let y = self.page.header_offset;
            self.items.extend(
                header
                    .items
                    .iter()
                    .map(|i| i.clone().shifted(self.page.left, y)),
            );
            self.top = self.top.max(y + header.height);
        }
        if let Some(footer) = Self::section_for(self.footers, number) {
            let y = (self.page.height - self.page.footer_offset - footer.height).max(0.0);
            self.items.extend(
                footer
                    .items
                    .iter()
                    .map(|i| i.clone().shifted(self.page.left, y)),
            );
            self.bottom = self.bottom.min(y);
        }
        // A header or footer as tall as the page must not leave a body without any room.
        if self.bottom - self.top < self.page.height * 0.2 {
            self.top = self.page.top;
            self.bottom = self.page.bottom;
        }
        self.y = self.top;
    }

    fn break_page(&mut self) {
        if self.pages.len() + 1 >= MAX_PAGES {
            self.truncated = true;
            return;
        }
        self.pages.push(Arc::new(PageScene {
            width: self.page.width,
            height: self.page.height,
            items: std::mem::take(&mut self.items),
        }));
        self.start_page();
    }

    fn place(&mut self, mut band: Band) {
        loop {
            let room = self.bottom - self.y;
            if band.height <= room + 0.01 {
                break;
            }
            if band.items.is_empty() {
                // Paragraph spacing never opens a page of its own.
                self.y = self.bottom;
                return;
            }
            if self.y > self.top + 0.01 {
                self.break_page();
                if self.truncated {
                    return;
                }
                continue;
            }
            let (head, tail) = split_band(band, room);
            self.push(head);
            let Some(tail) = tail else { return };
            band = tail;
            self.break_page();
            if self.truncated {
                return;
            }
        }
        self.push(band);
    }

    fn push(&mut self, band: Band) {
        let y = self.y;
        self.items
            .extend(band.items.into_iter().map(|i| i.shifted(self.page.left, y)));
        self.y += band.height;
    }

    fn finish(mut self) -> Vec<Arc<PageScene>> {
        self.pages.push(Arc::new(PageScene {
            width: self.page.width,
            height: self.page.height,
            items: self.items,
        }));
        self.pages
    }
}

/// Cuts a band that is taller than a whole page (a very tall table row) between two lines of text.
/// An image taller than the page stays whole and is clipped by the page edge.
fn split_band(band: Band, max_height: f32) -> (Band, Option<Band>) {
    let mut cut = max_height;
    loop {
        let crossing = band
            .items
            .iter()
            .filter(|i| !matches!(i, SceneItem::Line(_)))
            .map(SceneItem::solid_extent)
            .filter(|(top, bottom)| *top > 0.5 && *top < cut - 0.01 && *bottom > cut + 0.01)
            .map(|(top, _)| top)
            .fold(cut, f32::min);
        if crossing >= cut {
            break;
        }
        cut = crossing;
        // Overlapping content would push the break further and further up; cut through it instead.
        if cut < 0.5 * max_height {
            cut = max_height;
            break;
        }
    }

    let mut head = Band {
        height: cut,
        items: Vec::new(),
    };
    let mut tail = Band {
        height: band.height - cut,
        items: Vec::new(),
    };
    for item in band.items {
        let (top, bottom) = item.solid_extent();
        if let SceneItem::Line(line) = &item
            && top < cut
            && bottom > cut
        {
            let (mut upper, mut lower) = (*line, *line);
            (upper.from.1, upper.to.1) = (top, cut);
            (lower.from.1, lower.to.1) = (0.0, bottom - cut);
            head.items.push(SceneItem::Line(upper));
            tail.items.push(SceneItem::Line(lower));
        } else if top < cut - 0.01 {
            head.items.push(item);
        } else {
            tail.items.push(item.shifted(0.0, -cut));
        }
    }
    let has_tail = !tail.items.is_empty();
    (head, has_tail.then_some(tail))
}

/// A run of characters or an image that is placed as one unit.
#[derive(Debug, Clone)]
struct Piece {
    content: PieceContent,
    width: f32,
}

#[derive(Debug, Clone)]
enum PieceContent {
    Text {
        text: String,
        style: usize,
    },
    Image {
        height: f32,
        resource: Option<usize>,
    },
}

enum Token {
    /// Pieces without a space between them; a line never breaks inside unless it has to.
    Cluster(Vec<Piece>),
    Space {
        width: f32,
        count: usize,
    },
    Tab,
    LineBreak,
}

struct RunStyle {
    font: FontKey,
    size: f32,
    color: Color,
    highlight: Option<Color>,
    underline: bool,
    strikethrough: bool,
}

struct Placed {
    x: f32,
    /// Spaces between this piece and the one before it on the same line.
    spaces: usize,
    piece: Piece,
}

#[derive(Default)]
struct Line {
    pieces: Vec<Placed>,
    has_tab: bool,
}

struct Builder<'a> {
    doc: &'a Document,
    measure: &'a mut dyn TextMeasure,
    cancel: &'a AtomicBool,
    cancelled: bool,
    items: usize,
    counters: HashMap<(String, u8), u32>,
    fonts: HashMap<String, Arc<str>>,
}

impl Builder<'_> {
    fn sections(&mut self, sections: &[HeaderFooterSection], width: f32) -> Vec<Section> {
        sections
            .iter()
            .map(|section| {
                let (items, height) = self.stack(&section.blocks, width, 0);
                Section {
                    start_page: section.start_page,
                    height,
                    items,
                }
            })
            .collect()
    }

    /// Lays blocks out below each other without page breaks (cells, headers and footers).
    fn stack(&mut self, blocks: &[Block], width: f32, depth: usize) -> (Vec<SceneItem>, f32) {
        let mut items = Vec::new();
        let mut y = 0.0;
        for entry in self.flow(blocks, width, depth) {
            if let Flow::Band(band) = entry {
                items.extend(band.items.into_iter().map(|i| i.shifted(0.0, y)));
                y += band.height;
            }
        }
        (items, y)
    }

    fn flow(&mut self, blocks: &[Block], width: f32, depth: usize) -> Vec<Flow> {
        let mut out = Vec::new();
        for block in blocks {
            if self.items >= MAX_ITEMS || self.cancelled {
                break;
            }
            if self.cancel.load(Ordering::Relaxed) {
                self.cancelled = true;
                break;
            }
            match block {
                Block::Paragraph(paragraph) => self.paragraph(paragraph, width, &mut out),
                Block::Table(table) if depth < MAX_TABLE_DEPTH => {
                    self.table(table, width, depth, &mut out);
                }
                Block::PageBreak | Block::SectionBreak(_) => out.push(Flow::PageBreak),
                Block::Table(_) | Block::Unsupported(_) => out.push(Flow::Band(Band {
                    height: 24.0,
                    items: vec![self.count(SceneItem::Missing {
                        area: Area {
                            x: 0.0,
                            y: 2.0,
                            width,
                            height: 20.0,
                        },
                    })],
                })),
            }
        }
        out
    }

    fn count(&mut self, item: SceneItem) -> SceneItem {
        self.items += 1;
        item
    }

    fn resolve_paragraph(&self, paragraph: &Paragraph) -> (ParagraphStyle, TextStyle) {
        let mut chain = Vec::new();
        let mut name = paragraph.style_name.as_deref();
        while let Some(current) = name
            && chain.len() < 16
            && let Some(definition) = self.doc.styles.iter().find(|s| s.name == current)
        {
            chain.push(definition);
            name = definition.based_on.as_deref();
        }
        let mut layout = ParagraphStyle::default();
        let mut text = TextStyle::default();
        for definition in chain.into_iter().rev() {
            layout = layout.merge_over(&definition.paragraph);
            text = text.merge_over(&definition.text);
        }
        (
            layout.merge_over(&paragraph.style),
            text.merge_over(&paragraph.default_text_style),
        )
    }

    fn run_style(&mut self, style: &TextStyle) -> RunStyle {
        let family = style.font_family.as_deref().unwrap_or(DEFAULT_FONT_FAMILY);
        let family = match self.fonts.get(family) {
            Some(known) => known.clone(),
            None => {
                let shared: Arc<str> = Arc::from(family);
                self.fonts.insert(family.to_string(), shared.clone());
                shared
            }
        };
        RunStyle {
            font: FontKey {
                family,
                bold: style.bold.unwrap_or(false),
                italic: style.italic.unwrap_or(false),
            },
            size: style
                .font_size_pt
                .map_or(DEFAULT_FONT_PT, |s| pt(s, 1.0, 400.0)),
            color: style.foreground.unwrap_or(Color::BLACK),
            highlight: style.background.filter(|c| c.a > 0 && *c != Color::WHITE),
            underline: style.underline.unwrap_or(false),
            strikethrough: style.strikethrough.unwrap_or(false),
        }
    }

    fn paragraph(&mut self, paragraph: &Paragraph, width: f32, out: &mut Vec<Flow>) {
        let (layout, base_text) = self.resolve_paragraph(paragraph);
        if layout.page_break_before && !out.is_empty() {
            out.push(Flow::PageBreak);
        }

        let mut styles = vec![self.run_style(&base_text)];
        let mut tokens = Vec::new();
        self.tokenize(paragraph, &base_text, width, &mut styles, &mut tokens);

        let mut left = pt(layout.left_indent_pt.unwrap_or(0.0), 0.0, width * 0.8);
        let right_indent = pt(layout.right_indent_pt.unwrap_or(0.0), 0.0, width * 0.8);
        let right = (width - right_indent).max(left + width * 0.1);
        let first_indent = pt(
            layout.first_line_indent_pt.unwrap_or(0.0)
                - layout.hanging_indent_pt.unwrap_or(0.0).max(0.0),
            -left,
            width * 0.8,
        );
        let mut first_left = left + first_indent;

        let mut marker = None;
        if let Some(item) = &layout.list {
            let number = self.next_number(item);
            let text = list_marker(item, number);
            let style = &styles[0];
            let marker_width = self.measure.advance(&text, &style.font) * style.size;
            let gap = style.size * 0.4;
            let marker_x = (first_left - marker_width - gap).max(0.0);
            let text_left = marker_x + marker_width + gap;
            first_left = first_left.max(text_left);
            left = left.max(text_left);
            marker = Some((marker_x, text, marker_width));
        }

        let lines = self.break_lines(&tokens, &layout, &styles, first_left, left, right);
        let before = pt(layout.space_before_pt.unwrap_or(0.0), 0.0, 2000.0);
        let after = pt(layout.space_after_pt.unwrap_or(0.0), 0.0, 2000.0);
        if before > 0.0 {
            out.push(Flow::Band(Band {
                height: before,
                items: Vec::new(),
            }));
        }
        let last = lines.len() - 1;
        for (index, line) in lines.into_iter().enumerate() {
            let line_left = if index == 0 { first_left } else { left };
            let justify =
                layout.alignment == Some(TextAlignment::Justify) && index != last && !line.has_tab;
            let mut band = self.line_band(line, &layout, &styles, line_left, right, justify);
            if index == 0
                && let Some((x, text, marker_width)) = marker.take()
            {
                let style = &styles[0];
                let baseline = band
                    .items
                    .iter()
                    .find_map(|i| match i {
                        SceneItem::Text(t) => Some(t.baseline),
                        _ => None,
                    })
                    .unwrap_or(style.size * ASCENT);
                let item = SceneItem::Text(TextItem {
                    x,
                    baseline,
                    width: marker_width,
                    text,
                    font: style.font.clone(),
                    size: style.size,
                    color: style.color,
                });
                band.items.push(self.count(item));
            }
            out.push(Flow::Band(band));
        }
        if after > 0.0 {
            out.push(Flow::Band(Band {
                height: after,
                items: Vec::new(),
            }));
        }
    }

    fn next_number(&mut self, item: &ListItem) -> u32 {
        self.counters
            .retain(|(id, level), _| *id != item.list_id || *level <= item.level);
        let counter = self
            .counters
            .entry((item.list_id.clone(), item.level))
            .or_insert(0);
        *counter = counter.saturating_add(1);
        *counter
    }

    fn tokenize(
        &mut self,
        paragraph: &Paragraph,
        base: &TextStyle,
        width: f32,
        styles: &mut Vec<RunStyle>,
        tokens: &mut Vec<Token>,
    ) {
        for inline in &paragraph.inlines {
            match inline {
                Inline::TextRun(run) => self.add_text(&run.text, base, &run.style, styles, tokens),
                Inline::Hyperlink(link) => {
                    for run in &link.runs {
                        self.add_text(&run.text, base, &run.style, styles, tokens);
                    }
                }
                Inline::Field(field) => {
                    self.add_text(&field.display_text, base, &field.style, styles, tokens);
                }
                Inline::Unsupported(element) => {
                    if let Some(text) = &element.fallback_text {
                        self.add_text(text, base, &TextStyle::default(), styles, tokens);
                    }
                }
                Inline::Tab => tokens.push(Token::Tab),
                Inline::LineBreak => tokens.push(Token::LineBreak),
                Inline::Image(image) => {
                    let natural = pt(image.width_pt, 1.0, 5000.0);
                    let drawn = natural.min(width);
                    add_piece(
                        tokens,
                        Piece {
                            content: PieceContent::Image {
                                height: pt(image.height_pt, 1.0, 5000.0) * drawn / natural,
                                resource: self
                                    .doc
                                    .resources
                                    .iter()
                                    .position(|r| r.id == image.resource_id),
                            },
                            width: drawn,
                        },
                    );
                }
            }
        }
    }

    fn add_text(
        &mut self,
        text: &str,
        base: &TextStyle,
        style: &TextStyle,
        styles: &mut Vec<RunStyle>,
        tokens: &mut Vec<Token>,
    ) {
        let resolved = self.run_style(&base.merge_over(style));
        let style_index = styles.len();
        let mut rest = text;
        while !rest.is_empty() {
            // A very long word is measured in parts that still belong to one cluster.
            let window = rest
                .char_indices()
                .nth(MAX_WORD_CHARS)
                .map_or(rest.len(), |(index, _)| index);
            let end = rest[..window]
                .find([' ', '\t', '\n', '\r'])
                .unwrap_or(window);
            if end > 0 {
                let word = &rest[..end];
                let width = self.measure.advance(word, &resolved.font) * resolved.size;
                add_piece(
                    tokens,
                    Piece {
                        content: PieceContent::Text {
                            text: word.to_string(),
                            style: style_index,
                        },
                        width,
                    },
                );
                rest = &rest[end..];
                continue;
            }
            if rest.starts_with(' ') {
                let count = rest.len() - rest.trim_start_matches(' ').len();
                let one = self.measure.advance(" ", &resolved.font) * resolved.size;
                tokens.push(Token::Space {
                    width: one * count as f32,
                    count,
                });
                rest = &rest[count..];
                continue;
            }
            if rest.starts_with('\t') {
                tokens.push(Token::Tab);
            } else if rest.starts_with('\n') {
                tokens.push(Token::LineBreak);
            }
            rest = &rest[1..];
        }
        styles.push(resolved);
    }

    fn break_lines(
        &mut self,
        tokens: &[Token],
        layout: &ParagraphStyle,
        styles: &[RunStyle],
        first_left: f32,
        left: f32,
        right: f32,
    ) -> Vec<Line> {
        let mut lines = vec![Line::default()];
        let mut x = first_left;
        let mut spaces = 0usize;
        let mut pending: Option<PendingTab> = None;

        for token in tokens {
            match token {
                Token::Space { width, count } => {
                    x += width;
                    spaces += count;
                }
                Token::LineBreak => {
                    settle_tab(&mut lines, &mut pending, &mut x);
                    lines.push(Line::default());
                    (x, spaces) = (left, 0);
                }
                Token::Tab => {
                    settle_tab(&mut lines, &mut pending, &mut x);
                    let (stop, alignment) = next_tab_stop(layout, x);
                    if stop > right && current(&mut lines).pieces.is_empty() {
                        continue;
                    }
                    let line = current(&mut lines);
                    line.has_tab = true;
                    if alignment == TabAlignment::Left {
                        x = stop.min(right);
                    } else {
                        pending = Some(PendingTab {
                            stop: stop.min(right),
                            alignment,
                            first_piece: line.pieces.len(),
                            start: x,
                        });
                    }
                    spaces = 0;
                }
                Token::Cluster(pieces) => {
                    let width: f32 = pieces.iter().map(|p| p.width).sum();
                    let started = !current(&mut lines).pieces.is_empty();
                    if started && pending.is_none() && x + width > right + 0.01 {
                        lines.push(Line::default());
                        (x, spaces) = (left, 0);
                    }
                    if width > right - x + 0.01 && current(&mut lines).pieces.is_empty() {
                        for piece in self.split_to_fit(pieces, styles, right - x, right - left) {
                            if !current(&mut lines).pieces.is_empty()
                                && x + piece.width > right + 0.01
                            {
                                lines.push(Line::default());
                                x = left;
                            }
                            let piece_width = piece.width;
                            current(&mut lines).pieces.push(Placed {
                                x,
                                spaces: 0,
                                piece,
                            });
                            x += piece_width;
                        }
                    } else {
                        for (index, piece) in pieces.iter().enumerate() {
                            current(&mut lines).pieces.push(Placed {
                                x,
                                spaces: if index == 0 { spaces } else { 0 },
                                piece: piece.clone(),
                            });
                            x += piece.width;
                        }
                    }
                    spaces = 0;
                }
            }
        }
        settle_tab(&mut lines, &mut pending, &mut x);
        lines
    }

    /// Breaks an unbreakable cluster (a long number, a URL) into parts that fit the line.
    fn split_to_fit(
        &mut self,
        pieces: &[Piece],
        styles: &[RunStyle],
        first_room: f32,
        room: f32,
    ) -> Vec<Piece> {
        let mut out = Vec::new();
        let mut available = first_room;
        for piece in pieces {
            let PieceContent::Text { text, style } = &piece.content else {
                out.push(piece.clone());
                available = room;
                continue;
            };
            let run = &styles[*style];
            let mut part = String::new();
            let mut part_width = 0.0;
            for ch in text.chars() {
                let mut buffer = [0u8; 4];
                let ch_width =
                    self.measure.advance(ch.encode_utf8(&mut buffer), &run.font) * run.size;
                if !part.is_empty() && part_width + ch_width > available {
                    out.push(Piece {
                        content: PieceContent::Text {
                            text: std::mem::take(&mut part),
                            style: *style,
                        },
                        width: part_width,
                    });
                    part_width = 0.0;
                    available = room;
                }
                part.push(ch);
                part_width += ch_width;
            }
            available -= part_width;
            out.push(Piece {
                content: PieceContent::Text {
                    text: part,
                    style: *style,
                },
                width: part_width,
            });
        }
        out
    }

    fn line_band(
        &mut self,
        line: Line,
        layout: &ParagraphStyle,
        styles: &[RunStyle],
        left: f32,
        right: f32,
        justify: bool,
    ) -> Band {
        let mut size = 0.0f32;
        let mut image_height = 0.0f32;
        for placed in &line.pieces {
            match &placed.piece.content {
                PieceContent::Text { style, .. } => size = size.max(styles[*style].size),
                PieceContent::Image { height, .. } => image_height = image_height.max(*height),
            }
        }
        if line.pieces.is_empty() {
            size = styles[0].size;
        }
        let text_height = match layout.line_spacing {
            Some(LineSpacing::Multiplier(m)) => size * LINE_HEIGHT * pt(m, 0.2, 20.0),
            Some(LineSpacing::ExactPt(v)) => pt(v, 1.0, 1000.0),
            Some(LineSpacing::AtLeastPt(v)) => (size * LINE_HEIGHT).max(pt(v, 0.0, 1000.0)),
            None => size * LINE_HEIGHT,
        };
        let ascent = (size * ASCENT).max(image_height);
        let height = text_height.max(ascent + size * (LINE_HEIGHT - ASCENT));

        let line_end = line.pieces.last().map_or(left, |p| p.x + p.piece.width);
        let slack = (right - line_end).max(0.0);
        let total_spaces: usize = line.pieces.iter().skip(1).map(|p| p.spaces).sum();
        let (shift, per_space) = match layout.alignment {
            _ if line.has_tab => (0.0, 0.0),
            Some(TextAlignment::Center) => (slack / 2.0, 0.0),
            Some(TextAlignment::Right) => (slack, 0.0),
            Some(TextAlignment::Justify) if justify && total_spaces > 0 => {
                (0.0, slack / total_spaces as f32)
            }
            _ => (0.0, 0.0),
        };

        let mut items: Vec<SceneItem> = Vec::with_capacity(line.pieces.len());
        let mut extra = 0.0;
        let mut previous: Option<(usize, usize)> = None;
        let mut decorated: Option<(usize, f32)> = None;
        for (index, placed) in line.pieces.into_iter().enumerate() {
            if index > 0 {
                extra += per_space * placed.spaces as f32;
            }
            let x = placed.x + shift + extra;
            match placed.piece.content {
                PieceContent::Image { height, resource } => {
                    let area = Area {
                        x,
                        y: ascent - height,
                        width: placed.piece.width,
                        height,
                    };
                    items.push(self.count(match resource {
                        Some(resource) => SceneItem::Image { area, resource },
                        None => SceneItem::Missing { area },
                    }));
                    previous = None;
                }
                PieceContent::Text { text, style } => {
                    // Words of one style join into a single item unless justification moves them.
                    if let Some((item, joined_style)) = previous
                        && joined_style == style
                        && (per_space == 0.0 || placed.spaces == 0)
                        && !line.has_tab
                        && let SceneItem::Text(t) = &mut items[item]
                    {
                        t.text.extend(std::iter::repeat_n(' ', placed.spaces));
                        t.text.push_str(&text);
                        t.width = x + placed.piece.width - t.x;
                        continue;
                    }
                    let run = &styles[style];
                    previous = Some((items.len(), style));
                    items.push(self.count(SceneItem::Text(TextItem {
                        x,
                        baseline: ascent,
                        width: placed.piece.width,
                        text,
                        font: run.font.clone(),
                        size: run.size,
                        color: run.color,
                    })));
                    if run.highlight.is_some() || run.underline || run.strikethrough {
                        // Decorated words stay separate items; the decoration spans the space
                        // between two words of the same run.
                        previous = None;
                        let end = x + placed.piece.width;
                        let start = match decorated {
                            Some((decorated_style, x)) if decorated_style == style => x,
                            _ => x,
                        };
                        self.decorate(run, start, end - start, ascent, &mut items);
                        decorated = Some((style, end));
                    } else {
                        decorated = None;
                    }
                }
            }
        }
        Band { height, items }
    }

    fn decorate(
        &mut self,
        run: &RunStyle,
        x: f32,
        width: f32,
        baseline: f32,
        items: &mut Vec<SceneItem>,
    ) {
        if let Some(color) = run.highlight {
            let item = self.count(SceneItem::Highlight {
                area: Area {
                    x,
                    y: baseline - ASCENT * run.size,
                    width,
                    height: run.size * LINE_HEIGHT,
                },
                color,
            });
            items.push(item);
        }
        for (enabled, offset) in [(run.underline, 0.12), (run.strikethrough, -0.28)] {
            if enabled {
                let y = baseline + offset * run.size;
                let item = self.count(SceneItem::Line(LineItem {
                    from: (x, y),
                    to: (x + width, y),
                    thickness: (run.size * 0.06).max(0.4),
                    color: run.color,
                    style: BorderStyle::Single,
                }));
                items.push(item);
            }
        }
    }

    fn table(&mut self, table: &Table, width: f32, depth: usize, out: &mut Vec<Flow>) {
        let rows = table.rows.len().min(MAX_TABLE_ROWS);
        let columns = table
            .rows
            .iter()
            .flat_map(|r| r.cells.iter())
            .map(|c| c.grid_col.saturating_add(c.col_span.max(1)))
            .max()
            .unwrap_or(0)
            .max(table.column_count)
            .clamp(1, MAX_TABLE_COLUMNS);
        let edges = column_edges(table, columns, width);

        struct LaidCell<'c> {
            cell: &'c TableCell,
            row: usize,
            row_end: usize,
            x: f32,
            width: f32,
            items: Vec<SceneItem>,
            content_height: f32,
        }

        let mut cells = Vec::new();
        for (row_index, row) in table.rows.iter().take(rows).enumerate() {
            for cell in &row.cells {
                if self.cancelled || self.items >= MAX_ITEMS || cell.grid_col >= columns {
                    continue;
                }
                let end = cell
                    .grid_col
                    .saturating_add(cell.col_span.max(1))
                    .min(columns);
                let x = edges[cell.grid_col];
                let cell_width = edges[end] - x;
                let pad = |own: Option<f64>, default: Option<f64>| {
                    pt(own.or(default).unwrap_or(0.0), CELL_INSET_PT, 200.0)
                };
                let (own, default) = (&cell.padding, &table.default_padding);
                let pad_left = pad(own.left_pt, default.left_pt).min(cell_width * 0.4);
                let pad_right = pad(own.right_pt, default.right_pt).min(cell_width * 0.4);
                let pad_top = pad(own.top_pt, default.top_pt);
                let pad_bottom = pad(own.bottom_pt, default.bottom_pt);
                let inner = (cell_width - pad_left - pad_right).max(1.0);
                let (items, height) = self.stack(&cell.blocks, inner, depth + 1);
                cells.push(LaidCell {
                    cell,
                    row: row_index,
                    row_end: row_index.saturating_add(cell.row_span.max(1)).min(rows),
                    x,
                    width: cell_width,
                    items: items
                        .into_iter()
                        .map(|i| i.shifted(x + pad_left, pad_top))
                        .collect(),
                    content_height: height + pad_top + pad_bottom,
                });
            }
        }

        let mut heights: Vec<f32> = table
            .rows
            .iter()
            .take(rows)
            .map(|r| r.height_pt.map_or(6.0, |h| pt(h, 1.0, 3000.0)))
            .collect();
        for cell in cells.iter().filter(|c| c.row_end - c.row == 1) {
            heights[cell.row] = heights[cell.row].max(cell.content_height);
        }
        for cell in cells.iter().filter(|c| c.row_end - c.row > 1) {
            let spanned: f32 = heights[cell.row..cell.row_end].iter().sum();
            heights[cell.row_end - 1] += (cell.content_height - spanned).max(0.0);
        }

        // Rows joined by a vertical merge stay together; every other row may start a new page.
        let mut group_end = vec![0usize; rows];
        for (row, end) in group_end.iter_mut().enumerate() {
            *end = row + 1;
        }
        for cell in &cells {
            group_end[cell.row] = group_end[cell.row].max(cell.row_end);
        }
        let mut cells = cells.into_iter().peekable();
        let mut start = 0;
        while start < rows {
            let mut end = start + 1;
            let mut row = start;
            while row < end {
                end = end.max(group_end[row]);
                row += 1;
            }
            let mut band = Band {
                height: heights[start..end].iter().sum(),
                items: Vec::new(),
            };
            while let Some(cell) = cells.next_if(|c| c.row < end) {
                let y: f32 = heights[start..cell.row].iter().sum();
                let height: f32 = heights[cell.row..cell.row_end].iter().sum();
                let free = (height - cell.content_height).max(0.0);
                let offset = match cell.cell.vertical_align {
                    VerticalAlign::Top => 0.0,
                    VerticalAlign::Center => free / 2.0,
                    VerticalAlign::Bottom => free,
                };
                band.items
                    .extend(cell.items.into_iter().map(|i| i.shifted(0.0, y + offset)));
                let area = Area {
                    x: cell.x,
                    y,
                    width: cell.width,
                    height,
                };
                let borders = cell
                    .cell
                    .borders
                    .effective_with_fallback(&table.default_borders);
                self.cell_borders(&borders, area, &mut band.items);
            }
            out.push(Flow::Band(band));
            start = end;
        }
    }

    fn cell_borders(&mut self, borders: &CellBorders, area: Area, items: &mut Vec<SceneItem>) {
        let (left, top) = (area.x, area.y);
        let (right, bottom) = (area.x + area.width, area.y + area.height);
        let mut edge = |edge: Option<BorderEdge>, from: (f32, f32), to: (f32, f32)| {
            if let Some(edge) = edge.filter(BorderEdge::is_visible) {
                items.push(SceneItem::Line(LineItem {
                    from,
                    to,
                    thickness: pt(edge.width_pt, 0.25, 12.0),
                    color: edge.color,
                    style: edge.style,
                }));
                self.items += 1;
            }
        };
        edge(borders.top, (left, top), (right, top));
        edge(borders.right, (right, top), (right, bottom));
        edge(borders.bottom, (left, bottom), (right, bottom));
        edge(borders.left, (left, top), (left, bottom));
    }
}

fn current(lines: &mut [Line]) -> &mut Line {
    lines.last_mut().expect("a paragraph has at least one line")
}

fn add_piece(tokens: &mut Vec<Token>, piece: Piece) {
    match tokens.last_mut() {
        Some(Token::Cluster(pieces)) => pieces.push(piece),
        _ => tokens.push(Token::Cluster(vec![piece])),
    }
}

/// Text after a centred, right or decimal tab, moved into place once its width is known.
struct PendingTab {
    stop: f32,
    alignment: TabAlignment,
    first_piece: usize,
    start: f32,
}

fn settle_tab(lines: &mut [Line], pending: &mut Option<PendingTab>, x: &mut f32) {
    let Some(tab) = pending.take() else { return };
    let width = *x - tab.start;
    let target = match tab.alignment {
        TabAlignment::Center => tab.stop - width / 2.0,
        _ => tab.stop - width,
    };
    let shift = target.max(tab.start) - tab.start;
    for placed in current(lines).pieces.iter_mut().skip(tab.first_piece) {
        placed.x += shift;
    }
    *x += shift;
}

fn next_tab_stop(layout: &ParagraphStyle, x: f32) -> (f32, TabAlignment) {
    layout
        .tabs
        .iter()
        .map(|t| (pt(t.position_pt, 0.0, 5000.0), t.alignment))
        .filter(|(position, _)| *position > x + 0.5)
        .min_by(|a, b| a.0.total_cmp(&b.0))
        .unwrap_or((
            ((x / DEFAULT_TAB_PT).floor() + 1.0) * DEFAULT_TAB_PT,
            TabAlignment::Left,
        ))
}

/// Left edge of every column plus the right edge of the last one.
fn column_edges(table: &Table, columns: usize, width: f32) -> Vec<f32> {
    let mut widths: Vec<Option<f32>> = (0..columns)
        .map(|i| match table.column_widths.get(i) {
            Some(ColumnWidth::Points(p)) if *p > 0.0 => Some(pt(*p, 1.0, 5000.0)),
            Some(ColumnWidth::Percent(p)) if *p > 0.0 => {
                Some((pt(*p, 0.1, 100.0) / 100.0 * width).max(1.0))
            }
            _ => None,
        })
        .collect();
    let known: f32 = widths.iter().flatten().sum();
    let open = widths.iter().filter(|w| w.is_none()).count();
    if open > 0 {
        let share = ((width - known) / open as f32).max(width / columns as f32 * 0.5);
        widths.iter_mut().for_each(|w| *w = w.or(Some(share)));
    }
    let total: f32 = widths.iter().flatten().sum();
    let scale = (width / total.max(1.0)).min(1.0);
    let mut edges = Vec::with_capacity(columns + 1);
    let mut x = 0.0;
    edges.push(x);
    for w in widths.into_iter().flatten() {
        x += w * scale;
        edges.push(x);
    }
    edges
}

#[cfg(test)]
mod tests {
    use super::*;
    use udfora_document::{
        HeaderFooterKind, ImageAnchor, ImageElement, ImageResource, TabLeader, TabStop, TableRow,
        TextRun,
    };

    /// Every character is half as wide as the font size.
    struct Monospace;

    impl TextMeasure for Monospace {
        fn advance(&mut self, text: &str, _font: &FontKey) -> f32 {
            text.chars().count() as f32 * 0.5
        }
    }

    fn lay(doc: &Document) -> LaidOutDocument {
        lay_out(doc, &mut Monospace, &AtomicBool::new(false)).unwrap()
    }

    fn texts(page: &PageScene) -> Vec<&TextItem> {
        page.items
            .iter()
            .filter_map(|i| match i {
                SceneItem::Text(t) => Some(t),
                _ => None,
            })
            .collect()
    }

    /// All text in reading order, words separated by single spaces.
    fn words(doc: &LaidOutDocument) -> Vec<String> {
        doc.pages
            .iter()
            .flat_map(|p| texts(p))
            .flat_map(|t| t.text.split_whitespace())
            .map(str::to_string)
            .collect()
    }

    fn body(blocks: Vec<Block>) -> Document {
        Document {
            body: blocks,
            ..Document::default()
        }
    }

    fn paragraph(text: &str) -> Block {
        Block::Paragraph(Paragraph::from_text(text))
    }

    fn styled(text: &str, style: ParagraphStyle) -> Block {
        Block::Paragraph(Paragraph {
            style,
            ..Paragraph::from_text(text)
        })
    }

    #[test]
    fn long_turkish_text_wraps_and_paginates_without_losing_a_word() {
        let sentence = "Davacı vekili İstanbul Çağlayan Adliyesi'ne ıslak imzalı şikâyet \
                        dilekçesini ğüşöç harfleriyle sundu. ";
        let doc = body((0..40).map(|_| paragraph(&sentence.repeat(6))).collect());
        let laid = lay(&doc);
        assert!(laid.pages.len() > 3);
        assert!(!laid.truncated);

        let expected: Vec<String> = doc
            .body
            .iter()
            .flat_map(|b| match b {
                Block::Paragraph(p) => p
                    .plain_text()
                    .split_whitespace()
                    .map(str::to_string)
                    .collect::<Vec<_>>(),
                _ => Vec::new(),
            })
            .collect();
        assert_eq!(words(&laid), expected);

        let layout = &doc.page_layout;
        for page in &laid.pages {
            for t in texts(page) {
                assert!(t.x >= layout.margins.left_pt as f32 - 0.1);
                assert!(t.x + t.width <= (layout.width_pt - layout.margins.right_pt) as f32 + 0.1);
                assert!(t.baseline > layout.margins.top_pt as f32);
                assert!(t.baseline < (layout.height_pt - layout.margins.bottom_pt) as f32);
            }
        }
    }

    #[test]
    fn alignment_moves_lines_and_justification_reaches_the_right_edge() {
        let page = Document::default().page_layout;
        let right = (page.width_pt - page.margins.right_pt) as f32;
        let with = |alignment| ParagraphStyle {
            alignment: Some(alignment),
            ..ParagraphStyle::default()
        };
        let long = "kelime ".repeat(30);
        let doc = body(vec![
            styled("sağa", with(TextAlignment::Right)),
            styled("orta", with(TextAlignment::Center)),
            styled(&long, with(TextAlignment::Justify)),
        ]);
        let laid = lay(&doc);
        let items = texts(&laid.pages[0]);
        assert!((items[0].x + items[0].width - right).abs() < 0.1);
        let center = page.margins.left_pt as f32 + page.printable_width_pt() as f32 / 2.0;
        assert!((items[1].x + items[1].width / 2.0 - center).abs() < 0.1);

        let first_line = items[2].baseline;
        let end = items[2..]
            .iter()
            .filter(|t| t.baseline == first_line)
            .map(|t| t.x + t.width)
            .fold(0.0, f32::max);
        assert!((end - right).abs() < 0.5, "justified line ends at {end}");
        let last = items.last().unwrap();
        assert!(
            last.x + last.width < right - 20.0,
            "last line is not stretched"
        );
    }

    #[test]
    fn explicit_page_breaks_and_empty_documents_produce_the_expected_pages() {
        assert_eq!(lay(&Document::default()).pages.len(), 1);
        let doc = body(vec![paragraph("bir"), Block::PageBreak, paragraph("iki")]);
        let laid = lay(&doc);
        assert_eq!(laid.pages.len(), 2);
        assert_eq!(texts(&laid.pages[1])[0].text, "iki");
    }

    fn table(rows: usize, cell_text: &str, height: Option<f64>) -> Table {
        let edge = BorderEdge::single(0.5, Color::BLACK);
        Table {
            name: None,
            column_count: 2,
            column_widths: vec![ColumnWidth::Points(100.0), ColumnWidth::Points(200.0)],
            default_borders: CellBorders::all(edge),
            default_padding: Default::default(),
            rows: (0..rows)
                .map(|r| TableRow {
                    name: None,
                    is_header: false,
                    height_pt: height,
                    cells: (0..2)
                        .map(|c| TableCell::new(r, c, vec![paragraph(cell_text)]))
                        .collect(),
                })
                .collect(),
        }
    }

    fn lines(page: &PageScene) -> Vec<&LineItem> {
        page.items
            .iter()
            .filter_map(|i| match i {
                SceneItem::Line(l) => Some(l),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn table_borders_follow_the_cells_and_hidden_edges_stay_hidden() {
        let mut t = table(2, "hücre", None);
        t.rows[0].cells[0].borders.right = Some(BorderEdge::default());
        let doc = body(vec![Block::Table(t)]);
        let laid = lay(&doc);
        let lines = lines(&laid.pages[0]);
        assert_eq!(lines.len(), 15);
        let left = doc.page_layout.margins.left_pt as f32;
        let xs: Vec<f32> = lines
            .iter()
            .filter(|l| l.from.0 == l.to.0)
            .map(|l| l.from.0 - left)
            .collect();
        assert!(
            xs.iter()
                .all(|x| [0.0, 100.0, 300.0].iter().any(|e| (e - x).abs() < 0.01))
        );
        assert_eq!(texts(&laid.pages[0]).len(), 4);
    }

    #[test]
    fn merged_cells_span_their_rows_and_stay_on_one_page() {
        let mut t = table(3, "x", Some(300.0));
        t.rows[1].cells[0].row_span = 2;
        t.rows[2].cells.remove(0);
        let doc = body(vec![Block::Table(t)]);
        let laid = lay(&doc);
        // Row 1 (300 pt) fits under row 0, but rows 1 and 2 are merged and need 600 pt together.
        assert_eq!(laid.pages.len(), 2);
        assert_eq!(texts(&laid.pages[0]).len(), 2);
        assert_eq!(texts(&laid.pages[1]).len(), 3);
        let tallest = lines(&laid.pages[1])
            .iter()
            .map(|l| l.to.1 - l.from.1)
            .fold(0.0, f32::max);
        assert!((tallest - 600.0).abs() < 0.1);
    }

    #[test]
    fn a_row_taller_than_a_page_continues_on_the_next_one() {
        let mut t = table(1, "x", None);
        t.rows[0].cells[1].blocks = (0..90).map(|i| paragraph(&format!("satır{i}"))).collect();
        let laid = lay(&body(vec![Block::Table(t)]));
        assert_eq!(laid.pages.len(), 2);
        let mut found = words(&laid);
        found.retain(|w| w.starts_with("satır"));
        assert_eq!(
            found,
            (0..90).map(|i| format!("satır{i}")).collect::<Vec<_>>()
        );
        assert!(!lines(&laid.pages[1]).is_empty(), "side borders continue");
    }

    #[test]
    fn a_tall_row_with_staggered_columns_still_fills_its_pages() {
        // No height is free of text in both columns, so the break has to cut through a line.
        let mut t = table(1, "x", None);
        for cell in &mut t.rows[0].cells {
            cell.blocks = (0..90).map(|i| paragraph(&format!("satır{i}"))).collect();
        }
        if let Block::Paragraph(first) = &mut t.rows[0].cells[0].blocks[0] {
            first.style.space_before_pt = Some(7.0);
        }
        let laid = lay(&body(vec![Block::Table(t)]));
        assert_eq!(laid.pages.len(), 2);
        let found = words(&laid)
            .iter()
            .filter(|w| w.starts_with("satır"))
            .count();
        assert_eq!(found, 180);
    }

    #[test]
    fn images_shrink_to_the_page_and_missing_resources_leave_a_frame() {
        let image = |id: &str, width_pt| {
            Block::Paragraph(Paragraph {
                inlines: vec![Inline::Image(ImageElement {
                    resource_id: id.to_string(),
                    width_pt,
                    height_pt: 100.0,
                    anchor: ImageAnchor::Inline,
                    alt_text: None,
                })],
                ..Paragraph::default()
            })
        };
        let mut doc = body(vec![image("a", 2000.0), image("yok", 50.0)]);
        doc.resources.push(ImageResource {
            id: "a".to_string(),
            sha256_hex: String::new(),
            media_type: "image/png".to_string(),
            bytes: Vec::new(),
            pixel_width: 1,
            pixel_height: 1,
        });
        let laid = lay(&doc);
        let SceneItem::Image { area, resource } = &laid.pages[0].items[0] else {
            panic!("expected an image, got {:?}", laid.pages[0].items[0]);
        };
        assert_eq!(*resource, 0);
        assert!((area.width - doc.page_layout.printable_width_pt() as f32).abs() < 0.1);
        assert!((area.height / area.width - 100.0 / 2000.0).abs() < 0.001);
        assert!(matches!(laid.pages[0].items[1], SceneItem::Missing { .. }));
    }

    #[test]
    fn headers_and_footers_repeat_from_their_start_page() {
        let mut doc = body(vec![paragraph("bir"), Block::PageBreak, paragraph("iki")]);
        doc.headers.push(HeaderFooterSection {
            kind: HeaderFooterKind::Header,
            start_page: 1,
            blocks: vec![paragraph("ÜSTBİLGİ")],
        });
        doc.footers.push(HeaderFooterSection {
            kind: HeaderFooterKind::Footer,
            start_page: 2,
            blocks: vec![paragraph("altbilgi")],
        });
        let laid = lay(&doc);
        let has = |page: usize, text: &str| texts(&laid.pages[page]).iter().any(|t| t.text == text);
        assert!(has(0, "ÜSTBİLGİ") && has(1, "ÜSTBİLGİ"));
        assert!(!has(0, "altbilgi") && has(1, "altbilgi"));
    }

    #[test]
    fn list_markers_count_per_level_and_use_the_stored_notation() {
        let item = |level, style: &str| {
            styled(
                "madde",
                ParagraphStyle {
                    left_indent_pt: Some(36.0),
                    list: Some(ListItem {
                        kind: ListKind::Numbered,
                        level,
                        list_id: "1".to_string(),
                        marker_style: Some(style.to_string()),
                    }),
                    ..ParagraphStyle::default()
                },
            )
        };
        let laid = lay(&body(vec![
            item(0, "NUMBER_TYPE_NUMBER_DOT"),
            item(1, "NUMBER_TYPE_CHAR_SMALL_PARANTHESE"),
            item(1, "NUMBER_TYPE_CHAR_SMALL_PARANTHESE"),
            item(0, "NUMBER_TYPE_ROMAN_BIG_DOT"),
            item(1, "NUMBER_TYPE_NUMBER_D_PARANTHESE"),
        ]));
        let markers: Vec<&str> = texts(&laid.pages[0])
            .iter()
            .map(|t| t.text.as_str())
            .filter(|t| *t != "madde")
            .collect();
        assert_eq!(markers, ["1.", "a)", "b)", "II.", "(1)"]);
        assert_eq!(letters(28), "AB");
        assert_eq!(roman(1994), "MCMXCIV");
    }

    #[test]
    fn tab_stops_align_text_to_the_right() {
        let style = ParagraphStyle {
            tabs: vec![TabStop {
                position_pt: 400.0,
                alignment: TabAlignment::Right,
                leader: TabLeader::None,
            }],
            ..ParagraphStyle::default()
        };
        let mut p = Paragraph::from_text("Tutar");
        p.style = style;
        p.inlines.push(Inline::Tab);
        p.inlines
            .push(Inline::TextRun(TextRun::plain("1.250,00 TL")));
        let doc = body(vec![Block::Paragraph(p)]);
        let laid = lay(&doc);
        let items = texts(&laid.pages[0]);
        let last = items.last().unwrap();
        let expected = doc.page_layout.margins.left_pt as f32 + 400.0;
        assert!((last.x + last.width - expected).abs() < 0.1);
    }

    #[test]
    fn hostile_measurements_terminate_and_stay_finite() {
        let mut nested = table(1, "derin", None);
        for _ in 0..40 {
            let mut outer = table(1, "x", Some(f64::NAN));
            outer.rows[0].cells[0].blocks = vec![Block::Table(nested)];
            nested = outer;
        }
        nested.column_count = usize::MAX;
        nested.rows[0].cells[1].grid_col = usize::MAX;
        let mut doc = body(vec![
            Block::Table(nested),
            styled(
                &"W".repeat(5000),
                ParagraphStyle {
                    left_indent_pt: Some(f64::INFINITY),
                    right_indent_pt: Some(1e300),
                    hanging_indent_pt: Some(-1e300),
                    line_spacing: Some(LineSpacing::Multiplier(f64::NAN)),
                    ..ParagraphStyle::default()
                },
            ),
        ]);
        doc.page_layout.width_pt = f64::NAN;
        doc.page_layout.margins.top_pt = 1e12;
        doc.page_layout.margins.left_pt = -5.0;
        let laid = lay(&doc);
        assert!(!laid.pages.is_empty());
        let letters: usize = words(&laid)
            .iter()
            .filter(|w| w.starts_with('W'))
            .map(|w| w.len())
            .sum();
        assert_eq!(letters, 5000);
        for page in &laid.pages {
            for t in texts(page) {
                assert!(t.x.is_finite() && t.baseline.is_finite() && t.width.is_finite());
            }
        }
    }

    #[test]
    fn very_long_documents_are_cut_and_reported() {
        let blocks = (0..MAX_PAGES + 20)
            .flat_map(|i| [paragraph(&format!("s{i}")), Block::PageBreak])
            .collect();
        let laid = lay(&body(blocks));
        assert_eq!(laid.pages.len(), MAX_PAGES);
        assert!(laid.truncated);
    }

    #[test]
    fn a_cancelled_layout_returns_nothing() {
        let doc = body(vec![paragraph("x")]);
        assert!(lay_out(&doc, &mut Monospace, &AtomicBool::new(true)).is_none());
    }
}
