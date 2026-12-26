//! Computed styles: browser defaults, presentational attributes and author CSS for one element.

use std::rc::Rc;

use udfora_core::SecurityLimits;
use udfora_document::{
    BorderEdge, BorderStyle, Color, LineSpacing, TextAlignment, TextStyle, VerticalAlign,
};

use super::colors::{parse_color, parse_legacy_color};
use super::css::{
    Declaration, Matcher, Pseudo, Stylesheet, contains_url, is_link, parse_declarations,
    split_top_level,
};
use super::dom::{Dom, Element, Namespace, NodeId};
use super::report::{self, Report};
use super::symbols;
use crate::error::Result;

pub(super) const PT_PER_PX: f64 = 0.75;
pub(super) const DEFAULT_FONT_SIZE_PT: f64 = 12.0;
/// Browser default indentation of lists, quotations and definitions (40 px).
pub(super) const INDENT_STEP_PT: f64 = 30.0;
const MAX_LENGTH_PT: f64 = 14_400.0;
/// Text moved this far off the page is only meant for screen readers.
const OFF_PAGE_PT: f64 = -700.0;
/// Height of a normal text line relative to its font size.
const NORMAL_LINE_HEIGHT: f64 = 1.15;
const LINK_COLOR: Color = Color::rgb(0, 0, 238);

#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) enum Length {
    Points(f64),
    Percent(f64),
}

impl Length {
    pub(super) fn resolve(self, full: f64) -> f64 {
        match self {
            Self::Points(pt) => pt,
            Self::Percent(p) => full * p / 100.0,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Display {
    None,
    Inline,
    InlineBlock,
    Block,
    ListItem,
    /// Lays out its children side by side (flex, grid, CSS tables).
    Row,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum WhiteSpace {
    Collapse,
    Preserve,
    /// Collapses spaces but keeps line breaks.
    PreserveLines,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum ScriptPosition {
    Baseline,
    Super,
    Sub,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum TextCase {
    AsWritten,
    Upper,
    Lower,
    Capitalize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Marker {
    None,
    Disc,
    Circle,
    Square,
    Decimal,
    DecimalLeadingZero,
    LowerLetter,
    UpperLetter,
    LowerRoman,
    UpperRoman,
}

impl Marker {
    pub(super) fn is_numbered(self) -> bool {
        !matches!(self, Self::None | Self::Disc | Self::Circle | Self::Square)
    }

    pub(super) fn parse(value: &str) -> Option<Self> {
        Some(match value {
            "none" => Self::None,
            "disc" => Self::Disc,
            "circle" => Self::Circle,
            "square" => Self::Square,
            "decimal" => Self::Decimal,
            "decimal-leading-zero" => Self::DecimalLeadingZero,
            "lower-alpha" | "lower-latin" => Self::LowerLetter,
            "upper-alpha" | "upper-latin" => Self::UpperLetter,
            "lower-roman" => Self::LowerRoman,
            "upper-roman" => Self::UpperRoman,
            _ => return None,
        })
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum LineHeight {
    Normal,
    Factor(f64),
    Points { height: f64, exact: bool },
}

/// What the reader sees behind the text.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) enum Backdrop {
    Paper,
    /// Table shading, carried by the cell itself.
    Cell(Color),
    /// Shading of a paragraph or section, which UDF cannot draw.
    Block(Color),
}

#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub(super) struct Edge {
    pub(super) style: Option<BorderStyle>,
    width: Option<f64>,
    color: Option<Color>,
}

pub(super) const TOP: usize = 0;
pub(super) const RIGHT: usize = 1;
pub(super) const BOTTOM: usize = 2;
pub(super) const LEFT: usize = 3;
const SIDES: [&str; 4] = ["top", "right", "bottom", "left"];

#[derive(Debug, Clone)]
pub(super) struct Style {
    // Inherited by child elements
    font_family: Option<Rc<str>>,
    pub(super) font_size: f64,
    pub(super) bold: bool,
    italic: bool,
    color: Option<Color>,
    /// Colour of the page body, which tables fall back to in quirks mode.
    page_color: Option<Color>,
    link_color: Color,
    underline: bool,
    strike: bool,
    highlight: Option<Color>,
    pub(super) backdrop: Backdrop,
    pub(super) align: Option<TextAlignment>,
    /// Alignment came from `align=` or `<center>`, which tables do not inherit.
    legacy_align: bool,
    pub(super) rtl: bool,
    line_height: LineHeight,
    pub(super) text_indent: Length,
    pub(super) white_space: WhiteSpace,
    pub(super) text_case: TextCase,
    pub(super) turkish: bool,
    pub(super) position: ScriptPosition,
    pub(super) marker: Marker,
    in_list: bool,
    pub(super) cell_align: Option<VerticalAlign>,
    pub(super) collapse_borders: bool,
    pub(super) caption_below: bool,
    hidden: bool,
    /// Fully transparent, zero-sized or moved off the page; children cannot undo this.
    invisible: bool,
    /// Line heights are multiples of a full text line (office exports), not of the font size.
    office_line_height: bool,

    // Not inherited
    pub(super) display: Display,
    /// Author-specified margins; `None` leaves the browser default in place.
    margin: [Option<Length>; 4],
    default_margin: [f64; 4],
    padding: [Option<Length>; 4],
    default_padding: [f64; 4],
    pub(super) borders: [Edge; 4],
    pub(super) background: Option<Color>,
    pub(super) width: Option<Length>,
    pub(super) height: Option<Length>,
    pub(super) break_before: bool,
    pub(super) break_after: bool,
    pub(super) keep_with_next: bool,
    pub(super) page: Option<Rc<str>>,
    pub(super) floating: Option<&'static str>,
    pub(super) out_of_flow: bool,
    pub(super) columns: bool,
    pub(super) tab_count: usize,
    content: Option<String>,
    own_underline: Option<bool>,
    own_strike: Option<bool>,
}

impl Style {
    fn root(office_line_height: bool) -> Self {
        Self {
            font_family: None,
            font_size: DEFAULT_FONT_SIZE_PT,
            bold: false,
            italic: false,
            color: None,
            page_color: None,
            link_color: LINK_COLOR,
            underline: false,
            strike: false,
            highlight: None,
            backdrop: Backdrop::Paper,
            align: None,
            legacy_align: false,
            rtl: false,
            line_height: LineHeight::Normal,
            text_indent: Length::Points(0.0),
            white_space: WhiteSpace::Collapse,
            text_case: TextCase::AsWritten,
            turkish: false,
            position: ScriptPosition::Baseline,
            marker: Marker::Disc,
            in_list: false,
            cell_align: None,
            collapse_borders: false,
            caption_below: false,
            hidden: false,
            invisible: false,
            office_line_height,
            display: Display::Block,
            margin: [None; 4],
            default_margin: [0.0; 4],
            padding: [None; 4],
            default_padding: [0.0; 4],
            borders: [Edge::default(); 4],
            background: None,
            width: None,
            height: None,
            break_before: false,
            break_after: false,
            keep_with_next: false,
            page: None,
            floating: None,
            out_of_flow: false,
            columns: false,
            tab_count: 0,
            content: None,
            own_underline: None,
            own_strike: None,
        }
    }

    /// Starting point for a child: inherited values kept, everything else reset.
    pub(super) fn child(&self) -> Self {
        let mut style = Self::root(self.office_line_height);
        style.display = Display::Inline;
        style.font_family.clone_from(&self.font_family);
        style.font_size = self.font_size;
        style.bold = self.bold;
        style.italic = self.italic;
        style.color = self.color;
        style.page_color = self.page_color;
        style.link_color = self.link_color;
        style.underline = self.underline;
        style.strike = self.strike;
        style.highlight = self.highlight;
        style.backdrop = self.backdrop;
        style.align = self.align;
        style.legacy_align = self.legacy_align;
        style.rtl = self.rtl;
        style.line_height = self.line_height;
        style.text_indent = self.text_indent;
        style.white_space = self.white_space;
        style.text_case = self.text_case;
        style.turkish = self.turkish;
        style.position = self.position;
        style.marker = self.marker;
        style.in_list = self.in_list;
        style.cell_align = self.cell_align;
        style.collapse_borders = self.collapse_borders;
        style.caption_below = self.caption_below;
        style.hidden = self.hidden;
        style.invisible = self.invisible;
        style
    }

    pub(super) fn is_visible(&self) -> bool {
        !self.hidden && !self.invisible
    }

    pub(super) fn is_block(&self) -> bool {
        matches!(
            self.display,
            Display::Block | Display::ListItem | Display::Row
        )
    }

    /// Margin in points and whether the page author set it.
    pub(super) fn margin(&self, side: usize, full: f64) -> (f64, bool) {
        match self.margin[side] {
            Some(length) => (length.resolve(full), true),
            None => (self.default_margin[side], false),
        }
    }

    pub(super) fn padding(&self, side: usize, full: f64) -> f64 {
        self.padding[side]
            .map_or(self.default_padding[side], |l| l.resolve(full))
            .max(0.0)
    }

    pub(super) fn author_padding(&self, side: usize) -> Option<f64> {
        self.padding[side].map(|l| l.resolve(0.0).max(0.0))
    }

    pub(super) fn border(&self, side: usize) -> BorderEdge {
        let edge = self.borders[side];
        match edge.style {
            Some(style) if style != BorderStyle::None => BorderEdge {
                style,
                width_pt: edge.width.unwrap_or(3.0 * PT_PER_PX),
                color: edge.color.or(self.color).unwrap_or(Color::BLACK),
            },
            _ => BorderEdge::default(),
        }
    }

    pub(super) fn has_border(&self) -> bool {
        (TOP..=LEFT).any(|side| self.border(side).is_visible())
    }

    pub(super) fn font_name(&self) -> Option<&str> {
        self.font_family.as_deref()
    }

    /// For text that was converted from a symbol font to ordinary characters.
    pub(super) fn without_symbol_font(&self) -> Self {
        let mut style = self.clone();
        if self.font_name().is_some_and(symbols::is_symbol_font) {
            style.font_family = None;
        }
        style
    }

    /// Whether the reader could mistake this text for blank paper.
    pub(super) fn is_low_contrast(&self) -> bool {
        self.color.is_some_and(is_light)
            && self.highlight.is_none_or(is_light)
            && !matches!(self.backdrop, Backdrop::Cell(c) | Backdrop::Block(c) if !is_light(c))
    }

    pub(super) fn text_style(&self) -> TextStyle {
        // Light text on a dark section stays legible by shading the text itself.
        let highlight = self.highlight.or(match self.backdrop {
            Backdrop::Block(c) if !is_light(c) && self.color.is_some_and(is_light) => Some(c),
            _ => None,
        });
        TextStyle {
            font_family: self.font_family.as_deref().map(str::to_string),
            font_size_pt: Some((self.font_size * 100.0).round() / 100.0),
            bold: self.bold.then_some(true),
            italic: self.italic.then_some(true),
            underline: self.underline.then_some(true),
            strikethrough: self.strike.then_some(true),
            foreground: self.color.filter(|c| *c != Color::BLACK),
            background: highlight,
        }
    }

    /// Paragraph-wide fallback: only what an empty line or a line-height needs.
    pub(super) fn paragraph_text_style(&self) -> TextStyle {
        let full = self.text_style();
        TextStyle {
            font_family: full.font_family,
            font_size_pt: full.font_size_pt,
            ..TextStyle::default()
        }
    }

    pub(super) fn line_spacing(&self) -> Option<LineSpacing> {
        match self.line_height {
            LineHeight::Normal => None,
            LineHeight::Factor(factor) => {
                let lines = if self.office_line_height {
                    factor
                } else {
                    factor / NORMAL_LINE_HEIGHT
                };
                let lines = (lines * 100.0).round() / 100.0;
                // Lines cannot be set tighter than single spacing in UDF.
                (lines > 1.0).then_some(LineSpacing::Multiplier(lines))
            }
            LineHeight::Points { height, exact } if exact => Some(LineSpacing::ExactPt(height)),
            LineHeight::Points { height, .. } => Some(LineSpacing::AtLeastPt(height)),
        }
    }

    pub(super) fn smaller_script(&self) -> Self {
        let mut style = self.clone();
        style.font_size = (style.font_size / 1.2).max(1.0);
        style
    }
}

pub(super) fn is_light(c: Color) -> bool {
    (0.2126 * f64::from(c.r) + 0.7152 * f64::from(c.g) + 0.0722 * f64::from(c.b)) / 255.0 > 0.72
}

/// Computes styles for a whole document from its style sheets.
pub(super) struct Styler<'a> {
    dom: &'a Dom,
    matcher: Matcher<'a>,
    office: bool,
}

impl<'a> Styler<'a> {
    pub(super) fn new(dom: &'a Dom, sheet: &'a Stylesheet) -> Self {
        let office = dom.all().filter_map(|id| dom.element(id)).any(|e| {
            e.is_html("meta")
                && e.attr("name")
                    .is_some_and(|n| n.eq_ignore_ascii_case("generator"))
                && e.attr("content").is_some_and(|c| {
                    let c = c.to_ascii_lowercase();
                    ["microsoft word", "libreoffice", "openoffice"]
                        .iter()
                        .any(|office| c.contains(office))
                })
        });
        Self {
            dom,
            matcher: Matcher::new(sheet, dom),
            office,
        }
    }

    pub(super) fn root(&self) -> Style {
        Style::root(self.office)
    }

    pub(super) fn compute(
        &mut self,
        node: NodeId,
        parent: &Style,
        report: &mut Report,
    ) -> Result<Style> {
        let Some(element) = self.dom.element(node) else {
            return Ok(parent.child());
        };
        let line = self.dom.line(node);
        let mut style = parent.child();
        apply_defaults(&mut style, element, parent, self.dom.quirks, report, line);
        let sheet_blocks = self.matcher.matching(node, Pseudo::None)?;
        let inline = element
            .attr("style")
            .map(parse_declarations)
            .unwrap_or_default();
        let blocks: Vec<&[Declaration]> = sheet_blocks
            .iter()
            .map(|b| &**b)
            .chain(std::iter::once(inline.as_slice()))
            .collect();
        cascade(&mut style, &blocks, parent, report, line);
        finish(&mut style, element, parent);
        if element.is_html("body") {
            style.page_color = style.color;
        }
        Ok(style)
    }

    /// Text and style of `::before` or `::after`, if a rule generates any.
    pub(super) fn pseudo(
        &mut self,
        node: NodeId,
        pseudo: Pseudo,
        parent: &Style,
        report: &mut Report,
    ) -> Result<Option<(Style, String)>> {
        let sheet_blocks = self.matcher.matching(node, pseudo)?;
        if sheet_blocks.is_empty() {
            return Ok(None);
        }
        let blocks: Vec<&[Declaration]> = sheet_blocks.iter().map(|b| &**b).collect();
        let mut style = parent.child();
        cascade(&mut style, &blocks, parent, report, self.dom.line(node));
        let content = style
            .content
            .take()
            .filter(|_| style.display != Display::None);
        Ok(content.map(|content| (style, content)))
    }
}

/// Adds every style sheet found in the document, in order.
pub(super) fn collect_stylesheet(
    dom: &Dom,
    archived: impl Fn(&Element) -> Option<String>,
    limits: &SecurityLimits,
    report: &mut Report,
) -> Result<Stylesheet> {
    let mut sheet = Stylesheet::default();
    for id in dom.all() {
        let Some(element) = dom.element(id) else {
            continue;
        };
        let applies = element.attr("media").is_none_or(|m| {
            let m = m.to_ascii_lowercase();
            m.trim().is_empty() || m.contains("all") || m.contains("print")
        });
        if element.is_html("style") {
            if applies {
                sheet.add(&dom.text_content(id), dom.line(id), limits, report)?;
            }
        } else if element.is_html("link")
            && element
                .attr("rel")
                .is_some_and(|rel| rel.to_ascii_lowercase().contains("stylesheet"))
        {
            match archived(element) {
                Some(css) if applies => sheet.add(&css, dom.line(id), limits, report)?,
                Some(_) => {}
                None => report.add(report::EXTERNAL_STYLE_IGNORED, dom.line(id)),
            }
        }
    }
    Ok(sheet)
}

fn cascade(
    style: &mut Style,
    blocks: &[&[Declaration]],
    parent: &Style,
    report: &mut Report,
    line: u32,
) {
    // Lengths in `em` depend on the final font size, so font properties come first.
    for fonts in [true, false] {
        for important in [false, true] {
            for declaration in blocks.iter().flat_map(|b| b.iter()) {
                let is_font = matches!(declaration.name.as_str(), "font" | "font-size");
                if is_font == fonts && declaration.important == important {
                    apply_declaration(style, declaration, parent, report, line);
                }
            }
        }
        if fonts {
            let em = style.font_size;
            for side in [TOP, BOTTOM] {
                style.default_margin[side] *= em;
            }
        }
    }
}

fn finish(style: &mut Style, element: &Element, parent: &Style) {
    style.underline = parent.underline || style.own_underline == Some(true);
    style.strike = parent.strike || style.own_strike == Some(true);
    if style.font_size < 0.5 {
        style.invisible = true;
        style.font_size = 0.5;
    }
    let is_blockified =
        style.out_of_flow || style.floating.is_some() || parent.display == Display::Row;
    if is_blockified && style.display != Display::None && !style.is_block() {
        style.display = Display::Block;
    }
    let is_table_part = element.namespace == Namespace::Html
        && matches!(
            element.name.as_str(),
            "table" | "tbody" | "thead" | "tfoot" | "tr" | "td" | "th"
        );
    if let Some(color) = style.background {
        if is_table_part {
            style.backdrop = Backdrop::Cell(color);
        } else if style.is_block() {
            style.backdrop = Backdrop::Block(color);
        } else {
            style.highlight = (color != Color::WHITE).then_some(color);
        }
        if color == Color::WHITE && style.is_block() {
            style.backdrop = Backdrop::Paper;
        }
    }
    if style.is_block() || is_table_part {
        style.highlight = None;
    }
}

fn apply_defaults(
    s: &mut Style,
    element: &Element,
    parent: &Style,
    quirks: bool,
    report: &mut Report,
    line: u32,
) {
    if let Some(lang) = element.attr("lang").or_else(|| element.attr("xml:lang")) {
        let lang = lang.trim().to_ascii_lowercase();
        s.turkish = lang.starts_with("tr") || lang.starts_with("az");
    }
    match element.attr("dir") {
        Some(dir) if dir.eq_ignore_ascii_case("rtl") => s.rtl = true,
        Some(dir) if dir.eq_ignore_ascii_case("ltr") => s.rtl = false,
        _ => {}
    }
    if element.namespace != Namespace::Html {
        return;
    }
    let name = element.name.as_str();
    let mono = || Some(Rc::from("Courier New"));
    match name {
        "head" | "script" | "style" | "title" | "meta" | "link" | "base" | "template" | "param"
        | "source" | "track" | "area" | "datalist" | "noframes" | "noembed" | "col"
        | "colgroup" | "basefont" | "bgsound" => s.display = Display::None,
        "html" | "body" | "address" | "article" | "aside" | "blockquote" | "center" | "dd"
        | "details" | "dialog" | "dir" | "div" | "dl" | "dt" | "fieldset" | "figcaption"
        | "figure" | "footer" | "form" | "frameset" | "h1" | "h2" | "h3" | "h4" | "h5" | "h6"
        | "header" | "hgroup" | "hr" | "legend" | "listing" | "main" | "menu" | "nav" | "ol"
        | "optgroup" | "option" | "p" | "plaintext" | "pre" | "search" | "section" | "summary"
        | "table" | "ul" | "xmp" | "caption" | "tbody" | "thead" | "tfoot" | "tr" | "td" | "th" => {
            s.display = Display::Block
        }
        "li" => s.display = Display::ListItem,
        "button" | "marquee" => s.display = Display::InlineBlock,
        _ => {}
    }
    match name {
        "h1" | "h2" | "h3" | "h4" | "h5" | "h6" => {
            let (size, margin) = match name {
                "h1" => (2.0, 0.67),
                "h2" => (1.5, 0.83),
                "h3" => (1.17, 1.0),
                "h4" => (1.0, 1.33),
                "h5" => (0.83, 1.67),
                _ => (0.67, 2.33),
            };
            s.font_size = parent.font_size * size;
            s.bold = true;
            s.keep_with_next = true;
            (s.default_margin[TOP], s.default_margin[BOTTOM]) = (margin, margin);
        }
        "p" | "dl" => (s.default_margin[TOP], s.default_margin[BOTTOM]) = (1.0, 1.0),
        "hr" => (s.default_margin[TOP], s.default_margin[BOTTOM]) = (0.5, 0.5),
        "blockquote" | "figure" => {
            s.default_margin = [1.0, INDENT_STEP_PT, 1.0, INDENT_STEP_PT];
        }
        "ul" | "ol" | "menu" | "dir" => {
            let margin = if parent.in_list { 0.0 } else { 1.0 };
            (s.default_margin[TOP], s.default_margin[BOTTOM]) = (margin, margin);
            s.default_padding[LEFT] = INDENT_STEP_PT;
            s.in_list = true;
            s.marker = if name == "ol" {
                Marker::Decimal
            } else {
                Marker::Disc
            };
        }
        "dd" => s.default_margin[LEFT] = INDENT_STEP_PT,
        "pre" | "listing" | "xmp" | "plaintext" => {
            (s.default_margin[TOP], s.default_margin[BOTTOM]) = (1.0, 1.0);
            s.white_space = WhiteSpace::Preserve;
            s.font_family = mono();
            s.font_size = parent.font_size * 13.0 / 16.0;
        }
        "textarea" => s.white_space = WhiteSpace::Preserve,
        "tt" | "code" | "kbd" | "samp" => {
            s.font_family = mono();
            if parent.font_family != s.font_family {
                s.font_size = parent.font_size * 13.0 / 16.0;
            }
        }
        "b" | "strong" => s.bold = true,
        "i" | "em" | "cite" | "var" | "dfn" | "address" => s.italic = true,
        "u" | "ins" => s.own_underline = Some(true),
        "s" | "strike" | "del" => s.own_strike = Some(true),
        "big" => s.font_size = parent.font_size * 1.2,
        "small" => s.font_size = parent.font_size / 1.2,
        "sup" => s.position = ScriptPosition::Super,
        "sub" => s.position = ScriptPosition::Sub,
        "mark" => s.background = Some(Color::rgb(255, 255, 0)),
        "center" => {
            s.align = Some(TextAlignment::Center);
            s.legacy_align = true;
        }
        "caption" => s.align = Some(TextAlignment::Center),
        "th" => {
            s.bold = true;
            s.align = s.align.or(Some(TextAlignment::Center));
        }
        "table" => {
            s.text_indent = Length::Points(0.0);
            s.cell_align = None;
            s.collapse_borders = false;
            if s.legacy_align || quirks {
                s.align = None;
                s.legacy_align = false;
            }
            if quirks {
                s.font_size = DEFAULT_FONT_SIZE_PT;
                s.color = s.page_color;
                s.bold = false;
                s.italic = false;
                s.line_height = LineHeight::Normal;
                s.white_space = WhiteSpace::Collapse;
            }
        }
        "font" => {
            if let Some(size) = element.attr("size").and_then(legacy_font_size) {
                s.font_size = size;
            }
            if let Some(face) = element.attr("face").and_then(font_family) {
                s.font_family = Some(face);
            }
        }
        _ => {}
    }
    if is_link(element) {
        s.own_underline = Some(true);
        s.color = Some(s.link_color);
    }
    apply_attributes(s, element, report, line);
}

fn apply_attributes(s: &mut Style, element: &Element, report: &mut Report, line: u32) {
    let name = element.name.as_str();
    let color = |attr: &str| element.attr(attr).and_then(parse_legacy_color);
    if element.has_attr("hidden") || (name == "dialog" && !element.has_attr("open")) {
        s.display = Display::None;
    }
    if element.has_attr("background") {
        report.add(report::BACKGROUND_IMAGE_IGNORED, line);
    }
    match name {
        "body" => {
            s.color = color("text").or(s.color);
            s.link_color = color("link").unwrap_or(s.link_color);
            s.background = color("bgcolor");
        }
        "table" | "tbody" | "thead" | "tfoot" | "tr" | "td" | "th" => {
            s.background = color("bgcolor");
            s.height = element.attr("height").and_then(legacy_length);
            if let Some(valign) = element.attr("valign") {
                s.cell_align = parse_cell_align(&valign.trim().to_ascii_lowercase());
            }
        }
        "font" => s.color = color("color").or(s.color),
        "ol" | "ul" | "li" => {
            if let Some(marker) = element.attr("type").and_then(legacy_marker) {
                s.marker = marker;
            }
        }
        _ => {}
    }
    if matches!(
        name,
        "table" | "td" | "th" | "col" | "img" | "hr" | "object" | "pre"
    ) {
        s.width = element.attr("width").and_then(legacy_length);
    }
    if matches!(name, "img" | "object") {
        s.height = element.attr("height").and_then(legacy_length);
    }
    let Some(align) = element.attr("align").map(|a| a.trim().to_ascii_lowercase()) else {
        return;
    };
    match name {
        "img" | "object" | "table" => match align.as_str() {
            "left" if name != "table" => s.floating = Some("left"),
            "right" if name != "table" => s.floating = Some("right"),
            _ => {}
        },
        "caption" => s.caption_below = align == "bottom",
        "hr" => {}
        _ => {
            if let Some(alignment) = parse_alignment(&align, s.rtl) {
                s.align = Some(alignment);
                s.legacy_align = name == "div";
            }
        }
    }
}

fn apply_declaration(
    s: &mut Style,
    declaration: &Declaration,
    parent: &Style,
    report: &mut Report,
    line: u32,
) {
    let name = declaration.name.as_str();
    let raw = declaration.value.as_str();
    let value = raw.to_ascii_lowercase();
    let value = value.as_str();
    if value == "inherit" {
        apply_inherit(s, name, parent);
        return;
    }
    let em = s.font_size;
    match name {
        "font-size" => {
            if let Some(size) = parse_font_size(value, parent.font_size) {
                s.font_size = size;
            }
        }
        "font" => apply_font_shorthand(s, raw, parent, report, line),
        "font-family" => {
            if let Some(family) = font_family(raw) {
                s.font_family = Some(family);
            }
        }
        "font-weight" => {
            if let Some(bold) = parse_weight(value) {
                s.bold = bold;
            }
        }
        "font-style" => s.italic = value.starts_with("italic") || value.starts_with("oblique"),
        "font-variant" | "font-variant-caps" => {
            if value.contains("small-caps") {
                report.add(report::TEXT_EFFECT_IGNORED, line);
            }
        }
        "color" => {
            if value == "transparent" {
                s.invisible = true;
            } else if let Some(color) = parse_color(value) {
                s.color = Some(color);
            }
        }
        "background" | "background-color" | "background-image" => {
            if contains_url(value) {
                report.add(report::BACKGROUND_IMAGE_IGNORED, line);
            }
            if name != "background-image" {
                let color = split_top_level(value, b' ').find_map(parse_color);
                if color.is_some() || value.contains("transparent") || value.contains("none") {
                    s.background = color;
                }
            }
        }
        "text-align" => {
            if let Some(alignment) = parse_alignment(value, s.rtl) {
                s.align = Some(alignment);
                s.legacy_align = false;
            }
        }
        "text-indent" => {
            if let Some(length) = parse_length(value, em) {
                s.text_indent = length;
                s.invisible |= length.resolve(0.0) <= OFF_PAGE_PT;
            }
        }
        "text-transform" => {
            s.text_case = match value {
                "uppercase" => TextCase::Upper,
                "lowercase" => TextCase::Lower,
                "capitalize" => TextCase::Capitalize,
                _ => TextCase::AsWritten,
            };
        }
        "text-decoration" | "text-decoration-line" => {
            s.own_underline = Some(value.contains("underline"));
            s.own_strike = Some(value.contains("line-through"));
        }
        "line-height" => {
            if let Some(height) = parse_line_height(value, em) {
                s.line_height = height;
            }
        }
        "mso-line-height-rule" => {
            if let LineHeight::Points { exact, .. } = &mut s.line_height {
                *exact = value != "at-least";
            }
        }
        "vertical-align" => match value {
            "super" => s.position = ScriptPosition::Super,
            "sub" => s.position = ScriptPosition::Sub,
            "baseline" => s.position = ScriptPosition::Baseline,
            _ => s.cell_align = parse_cell_align(value).or(s.cell_align),
        },
        "white-space" => {
            s.white_space = match value {
                "pre" | "pre-wrap" | "break-spaces" => WhiteSpace::Preserve,
                "pre-line" => WhiteSpace::PreserveLines,
                _ => WhiteSpace::Collapse,
            };
        }
        "direction" => s.rtl = value == "rtl",
        "visibility" => s.hidden = matches!(value, "hidden" | "collapse"),
        "opacity" => s.invisible |= value.parse::<f64>().is_ok_and(|v| v <= 0.0),
        "mso-hide" if value == "all" => s.display = Display::None,
        "display" => {
            if let Some(display) = parse_display(value) {
                s.display = display;
            }
        }
        "float" => {
            s.floating = match value {
                "left" => Some("left"),
                "right" => Some("right"),
                _ => None,
            };
        }
        "position" => s.out_of_flow = matches!(value, "absolute" | "fixed"),
        "left" | "top" => {
            let off_page =
                matches!(parse_length(value, em), Some(Length::Points(pt)) if pt <= OFF_PAGE_PT);
            s.invisible |= off_page;
        }
        "columns" | "column-count" => {
            s.columns = value
                .split_ascii_whitespace()
                .any(|v| v.parse::<u32>().is_ok_and(|n| n > 1));
        }
        "border-collapse" => s.collapse_borders = value == "collapse",
        "caption-side" => s.caption_below = value == "bottom",
        "width" => s.width = parse_length(value, em).filter(|l| l.resolve(1.0) >= 0.0),
        "height" => s.height = parse_length(value, em).filter(|l| l.resolve(1.0) >= 0.0),
        "page-break-before" | "break-before" => s.break_before = is_forced_break(value),
        "page-break-after" | "break-after" => {
            s.break_after = is_forced_break(value);
            s.keep_with_next = value.starts_with("avoid");
        }
        "page" => s.page = (value != "auto").then(|| Rc::from(value)),
        "mso-tab-count" => {
            let count = value.split_ascii_whitespace().next().unwrap_or_default();
            s.tab_count = count.parse::<usize>().unwrap_or(0).min(32);
        }
        "list-style" | "list-style-type" => {
            for word in split_top_level(value, b' ') {
                if let Some(marker) = Marker::parse(word) {
                    s.marker = marker;
                }
            }
            if contains_url(value) {
                report.add(report::BACKGROUND_IMAGE_IGNORED, line);
            }
        }
        "content" => s.content = Some(raw.to_string()),
        "margin" => apply_box(&mut s.margin, value, em),
        "padding" => apply_box(&mut s.padding, value, em),
        _ => {
            if let Some(side) = name.strip_prefix("margin-") {
                if let Some(side) = SIDES.iter().position(|n| *n == side) {
                    s.margin[side] = parse_length(value, em).or(s.margin[side]);
                }
            } else if let Some(side) = name.strip_prefix("padding-") {
                if let Some(side) = SIDES.iter().position(|n| *n == side) {
                    s.padding[side] = parse_length(value, em).or(s.padding[side]);
                }
            } else if let Some(rest) = name.strip_prefix("border") {
                apply_border(&mut s.borders, rest, value, em);
            }
        }
    }
}

fn apply_inherit(s: &mut Style, name: &str, parent: &Style) {
    match name {
        "color" => s.color = parent.color,
        "font-size" => s.font_size = parent.font_size,
        "font-family" => s.font_family.clone_from(&parent.font_family),
        "font-weight" => s.bold = parent.bold,
        "font-style" => s.italic = parent.italic,
        "text-align" => s.align = parent.align,
        "text-decoration" => (s.own_underline, s.own_strike) = (None, None),
        "list-style" | "list-style-type" => s.marker = parent.marker,
        _ => {}
    }
}

fn apply_font_shorthand(s: &mut Style, raw: &str, parent: &Style, report: &mut Report, line: u32) {
    let mut words = raw.split_ascii_whitespace();
    let (mut bold, mut italic) = (false, false);
    let mut size = None;
    for word in words.by_ref() {
        let word = word.to_ascii_lowercase();
        let (head, height) = word.split_once('/').unwrap_or((&word, ""));
        match head {
            "italic" | "oblique" => italic = true,
            "small-caps" => report.add(report::TEXT_EFFECT_IGNORED, line),
            _ => {
                if let Some(weight) = parse_weight(head) {
                    bold = weight;
                } else if let Some(parsed) = parse_font_size(head, parent.font_size) {
                    size = Some((parsed, parse_line_height(height, parsed)));
                    break;
                } else {
                    return;
                }
            }
        }
    }
    let Some((font_size, line_height)) = size else {
        return;
    };
    s.bold = bold;
    s.italic = italic;
    s.font_size = font_size;
    s.line_height = line_height.unwrap_or(LineHeight::Normal);
    let family = words.collect::<Vec<_>>().join(" ");
    if let Some(family) = font_family(&family) {
        s.font_family = Some(family);
    }
}

fn apply_box(sides: &mut [Option<Length>; 4], value: &str, em: f64) {
    let values: Vec<Option<Length>> = split_top_level(value, b' ')
        .filter(|v| !v.is_empty())
        .map(|v| parse_length(v, em).or((v == "auto").then_some(Length::Points(0.0))))
        .collect();
    let picks = match values.len() {
        1 => [0, 0, 0, 0],
        2 => [0, 1, 0, 1],
        3 => [0, 1, 2, 1],
        4 => [0, 1, 2, 3],
        _ => return,
    };
    for (side, pick) in picks.into_iter().enumerate() {
        sides[side] = values[pick].or(sides[side]);
    }
}

fn apply_border(borders: &mut [Edge; 4], rest: &str, value: &str, em: f64) {
    let rest = rest.trim_start_matches('-');
    let (side, aspect) = match SIDES.iter().position(|n| rest.starts_with(n)) {
        Some(side) => (
            Some(side),
            rest[SIDES[side].len()..].trim_start_matches('-'),
        ),
        None => (None, rest),
    };
    let selected = |i: usize| side.is_none_or(|s| s == i);
    let words: Vec<&str> = split_top_level(value, b' ')
        .filter(|w| !w.is_empty())
        .collect();
    // One to four values map onto the sides exactly as for margins.
    let word_for = |i: usize| match (side, words.len()) {
        (Some(_), _) | (None, 1) => words.first().copied(),
        (None, 2) => words.get(i % 2).copied(),
        (None, 3) => words.get(if i == LEFT { RIGHT } else { i }).copied(),
        (None, _) => words.get(i).copied(),
    };
    for (i, edge) in borders.iter_mut().enumerate().filter(|(i, _)| selected(*i)) {
        match aspect {
            "" => {
                *edge = Edge {
                    style: Some(
                        words
                            .iter()
                            .find_map(|w| border_style(w))
                            .unwrap_or_default(),
                    ),
                    width: words.iter().find_map(|w| border_width(w, em)),
                    color: words.iter().find_map(|w| parse_color(w)),
                };
            }
            "style" => edge.style = word_for(i).and_then(border_style).or(edge.style),
            "width" => edge.width = word_for(i).and_then(|w| border_width(w, em)).or(edge.width),
            "color" => edge.color = word_for(i).and_then(parse_color).or(edge.color),
            _ => {}
        }
    }
}

fn border_style(word: &str) -> Option<BorderStyle> {
    Some(match word {
        "none" | "hidden" => BorderStyle::None,
        "solid" | "groove" | "ridge" | "inset" | "outset" => BorderStyle::Single,
        "double" => BorderStyle::Double,
        "dashed" => BorderStyle::Dashed,
        "dotted" => BorderStyle::Dotted,
        _ => return None,
    })
}

fn border_width(word: &str, em: f64) -> Option<f64> {
    match word {
        "thin" => Some(PT_PER_PX),
        "medium" => Some(3.0 * PT_PER_PX),
        "thick" => Some(5.0 * PT_PER_PX),
        _ => match parse_length(word, em)? {
            Length::Points(pt) => Some(pt.max(0.0)),
            Length::Percent(_) => None,
        },
    }
}

fn is_forced_break(value: &str) -> bool {
    matches!(
        value,
        "always" | "page" | "left" | "right" | "recto" | "verso" | "all"
    )
}

fn parse_display(value: &str) -> Option<Display> {
    Some(match value {
        "none" => Display::None,
        "inline" | "contents" => Display::Inline,
        "inline-block" | "inline-table" => Display::InlineBlock,
        "block" | "flow-root" | "table-caption" | "table-row" | "table-row-group"
        | "table-header-group" | "table-footer-group" => Display::Block,
        "list-item" => Display::ListItem,
        "flex" | "inline-flex" | "grid" | "inline-grid" | "table" | "table-cell" => Display::Row,
        _ => return None,
    })
}

fn parse_weight(value: &str) -> Option<bool> {
    match value {
        "bold" | "bolder" => Some(true),
        "normal" | "lighter" => Some(false),
        _ => value
            .parse::<u16>()
            .ok()
            .filter(|w| (1..=1000).contains(w))
            .map(|w| w >= 600),
    }
}

fn parse_alignment(value: &str, rtl: bool) -> Option<TextAlignment> {
    Some(match value {
        "left" | "-webkit-left" | "-moz-left" => TextAlignment::Left,
        "right" | "-webkit-right" | "-moz-right" => TextAlignment::Right,
        "center" | "middle" | "-webkit-center" | "-moz-center" => TextAlignment::Center,
        "justify" | "text-justify" => TextAlignment::Justify,
        "start" if rtl => TextAlignment::Right,
        "start" => TextAlignment::Left,
        "end" if rtl => TextAlignment::Left,
        "end" => TextAlignment::Right,
        _ => return None,
    })
}

fn parse_cell_align(value: &str) -> Option<VerticalAlign> {
    match value {
        "top" | "baseline" => Some(VerticalAlign::Top),
        "middle" | "center" => Some(VerticalAlign::Center),
        "bottom" => Some(VerticalAlign::Bottom),
        _ => None,
    }
}

fn parse_line_height(value: &str, em: f64) -> Option<LineHeight> {
    if value == "normal" {
        return Some(LineHeight::Normal);
    }
    if let Ok(factor) = value.parse::<f64>() {
        return (factor.is_finite() && factor > 0.0).then(|| LineHeight::Factor(factor.min(20.0)));
    }
    match parse_length(value, em)? {
        Length::Percent(p) if p > 0.0 => Some(LineHeight::Factor((p / 100.0).min(20.0))),
        Length::Points(height) if height > 0.0 => Some(LineHeight::Points {
            height,
            exact: true,
        }),
        _ => None,
    }
}

fn parse_font_size(value: &str, parent: f64) -> Option<f64> {
    let px = match value {
        "xx-small" => 9.0,
        "x-small" => 10.0,
        "small" => 13.0,
        "medium" => 16.0,
        "large" => 18.0,
        "x-large" => 24.0,
        "xx-large" => 32.0,
        "xxx-large" => 48.0,
        "smaller" => return Some(parent / 1.2),
        "larger" => return Some(parent * 1.2),
        _ => {
            let size = parse_length(value, parent)?.resolve(parent);
            return (size >= 0.0).then(|| size.min(400.0));
        }
    };
    Some(px * PT_PER_PX)
}

/// `<font size>`: 1 to 7, or relative to the default size 3.
fn legacy_font_size(value: &str) -> Option<f64> {
    let value = value.trim();
    let number: i32 = value.trim_start_matches('+').parse().ok()?;
    let step = if value.starts_with(['+', '-']) {
        3i32.saturating_add(number)
    } else {
        number
    };
    let px = [10.0, 13.0, 16.0, 18.0, 24.0, 32.0, 48.0];
    Some(px[(step.clamp(1, 7) - 1) as usize] * PT_PER_PX)
}

fn legacy_marker(value: &str) -> Option<Marker> {
    match value.trim() {
        "1" => Some(Marker::Decimal),
        "a" => Some(Marker::LowerLetter),
        "A" => Some(Marker::UpperLetter),
        "i" => Some(Marker::LowerRoman),
        "I" => Some(Marker::UpperRoman),
        other => Marker::parse(&other.to_ascii_lowercase()),
    }
}

/// Width and height attributes: pixels unless followed by `%`.
pub(super) fn legacy_length(value: &str) -> Option<Length> {
    let value = value.trim().trim_start_matches('+');
    let digits = value
        .find(|c: char| !c.is_ascii_digit() && c != '.')
        .unwrap_or(value.len());
    let number: f64 = value[..digits].parse().ok()?;
    if value[digits..].trim_start().starts_with('%') {
        Some(Length::Percent(number.min(1000.0)))
    } else if value[digits..].starts_with("pt") {
        Some(Length::Points(number.min(MAX_LENGTH_PT)))
    } else {
        Some(Length::Points((number * PT_PER_PX).min(MAX_LENGTH_PT)))
    }
}

pub(super) fn parse_length(value: &str, em: f64) -> Option<Length> {
    let value = value.trim();
    let unit_at = value
        .find(|c: char| c.is_ascii_alphabetic() || c == '%')
        .unwrap_or(value.len());
    let number: f64 = value[..unit_at].trim().parse().ok()?;
    if !number.is_finite() {
        return None;
    }
    let points = match value[unit_at..].to_ascii_lowercase().as_str() {
        "pt" => number,
        "px" => number * PT_PER_PX,
        "cm" => number * 72.0 / 2.54,
        "mm" => number * 72.0 / 25.4,
        "q" => number * 72.0 / 101.6,
        "in" => number * 72.0,
        "pc" => number * 12.0,
        "em" => number * em,
        "rem" => number * DEFAULT_FONT_SIZE_PT,
        "ex" | "ch" => number * em * 0.5,
        "%" => return Some(Length::Percent(number.clamp(-1000.0, 1000.0))),
        "" if number == 0.0 => 0.0,
        _ => return None,
    };
    Some(Length::Points(points.clamp(-MAX_LENGTH_PT, MAX_LENGTH_PT)))
}

/// First usable font of a list; generic names map to fonts UYAP installations have.
fn font_family(value: &str) -> Option<Rc<str>> {
    split_top_level(value, b',').find_map(|name| {
        let name = name.trim().trim_matches(['"', '\'']).trim();
        let generic = name.to_ascii_lowercase();
        let mapped = match generic.as_str() {
            "" | "inherit" | "initial" | "unset" | "system-ui" | "-apple-system"
            | "blinkmacsystemfont" | "ui-sans-serif" => return None,
            "serif" => "Times New Roman",
            "sans-serif" => "Arial",
            "monospace" => "Courier New",
            _ => name,
        };
        let is_plain = mapped.chars().count() <= 64
            && mapped
                .chars()
                .all(|c| c.is_alphanumeric() || matches!(c, ' ' | '-' | '_' | '.' | '&' | '+'));
        is_plain.then(|| Rc::from(mapped))
    })
}
