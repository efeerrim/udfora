//! Turns the styled document tree into the format-independent document model.

use std::cell::Cell;
use std::rc::Rc;

use udfora_core::{SecurityLimits, SourceFormat};
use udfora_document::{
    Block, BorderEdge, CellBorders, Color, ColumnWidth, Document, ImageAnchor, ImageElement,
    ListItem, ListKind, Paragraph, Table, TableCell, TableRow, TextStyle, UnsupportedElement,
};

use super::content::{self, Generated, LinkKind};
use super::css::{Pseudo, Stylesheet, is_link};
use super::dom::{Dom, Element, Namespace, NodeData, NodeId};
use super::flow::{BlockBox, Flow, Link, Marker as FlowMarker};
use super::media::{self, Gallery, ImageSource, StoreError};
use super::page::Pages;
use super::report::{self, Report};
use super::source::Source;
use super::style::{
    BOTTOM, Backdrop, Display, LEFT, Length, Marker, PT_PER_PX, RIGHT, ScriptPosition, Style,
    Styler, TOP, WhiteSpace, legacy_length,
};
use super::symbols;
use crate::error::Result;

/// Everything a piece of content needs to know about its surroundings.
#[derive(Clone)]
pub(super) struct Context {
    pub(super) block: Rc<BlockBox>,
    link: Option<Link>,
    list: Option<Rc<List>>,
    /// Number of the enclosing list item, for generated numbering.
    ordinal: Option<i64>,
    pub(super) in_cell: bool,
    quote_depth: u8,
}

impl Context {
    /// Context for the content of a table cell of the given width.
    pub(super) fn cell(&self, style: &Style, width: f64) -> Self {
        Self {
            block: Rc::new(BlockBox {
                style: style.clone(),
                left: 0.0,
                right: 0.0,
                width,
                first_line: Cell::new(true),
            }),
            link: self.link.clone(),
            list: None,
            ordinal: None,
            in_cell: true,
            quote_depth: 0,
        }
    }
}

struct List {
    id: String,
    level: u8,
    next: Cell<i64>,
    step: i64,
    /// UYAP numbers lists 1, 2, 3; anything else is written as text to stay correct.
    as_text: Cell<bool>,
    /// Lists opened inside the current item.
    nested: Cell<usize>,
}

pub(super) struct Converter<'a> {
    pub(super) dom: &'a Dom,
    pub(super) styler: Styler<'a>,
    pub(super) limits: &'a SecurityLimits,
    pub(super) report: &'a mut Report,
    source: &'a Source,
    gallery: Gallery<'a>,
    document: Document,
    pages: Pages,
    current_page: Option<Rc<str>>,
    next_id: u32,
}

pub(super) fn convert(
    dom: &Dom,
    sheet: &Stylesheet,
    source: &Source,
    limits: &SecurityLimits,
    report: &mut Report,
) -> Result<Document> {
    let mut styler = Styler::new(dom, sheet);
    let root = styler.root();
    let html = dom
        .all()
        .find(|id| dom.element(*id).is_some_and(|e| e.is_html("html")));
    let body = dom
        .all()
        .find(|id| dom.element(*id).is_some_and(|e| e.is_html("body")));
    let (Some(html), Some(body)) = (html, body) else {
        return Ok(Document::default());
    };
    let html_style = styler.compute(html, &root, report)?;
    let mut body_style = styler.compute(body, &html_style, report)?;
    // The canvas colour of a page is not printed, but light text on it must stay legible.
    if let (Backdrop::Paper, Some(color)) = (body_style.backdrop, html_style.background) {
        body_style.backdrop = Backdrop::Block(color);
    }

    let pages = Pages::new(sheet, &body_style);
    let layout = pages.default_layout().clone();
    let width = layout.printable_width_pt();
    let mut document = Document {
        page_layout: layout,
        ..Document::default()
    };
    read_metadata(dom, &mut document);

    let mut converter = Converter {
        dom,
        styler,
        limits,
        report,
        source,
        gallery: Gallery::new(limits),
        document,
        pages,
        current_page: None,
        next_id: 0,
    };
    let context = Context {
        block: Rc::new(BlockBox {
            style: body_style.clone(),
            left: 0.0,
            right: 0.0,
            width,
            first_line: Cell::new(true),
        }),
        link: None,
        list: None,
        ordinal: None,
        in_cell: false,
        quote_depth: 0,
    };
    let mut flow = Flow::default();
    if html_style.display != Display::None && body_style.display != Display::None {
        converter.children(body, &body_style, &context, &mut flow)?;
        flow.flush_marker(&context.block);
    } else {
        converter.note_hidden(body);
    }
    let blocks = flow.finish();
    let Converter {
        mut document,
        report,
        ..
    } = converter;
    if blocks.is_empty() {
        report.add(report::NO_VISIBLE_CONTENT, dom.line(body));
    }
    document.body = blocks;
    Ok(document)
}

fn read_metadata(dom: &Dom, document: &mut Document) {
    let metadata = &mut document.metadata;
    metadata.source_format = Some(SourceFormat::Html);
    for id in dom.all() {
        let Some(element) = dom.element(id).filter(|e| e.namespace == Namespace::Html) else {
            continue;
        };
        match element.name.as_str() {
            "html" => {
                metadata.language = element
                    .attr("lang")
                    .map(str::trim)
                    .filter(|l| !l.is_empty())
                    .map(str::to_string);
            }
            "title" if metadata.title.is_none() => {
                let title = content::squeeze(&dom.text_content(id));
                metadata.title = (!title.is_empty()).then_some(title);
            }
            "meta" => {
                let value = element
                    .attr("content")
                    .map(content::squeeze)
                    .filter(|v| !v.is_empty());
                let slot = match element.attr("name").map(str::to_ascii_lowercase).as_deref() {
                    Some("author") => &mut metadata.author,
                    Some("subject") => &mut metadata.subject,
                    _ => continue,
                };
                if slot.is_none() {
                    *slot = value;
                }
            }
            _ => {}
        }
    }
}

impl Converter<'_> {
    pub(super) fn children(
        &mut self,
        node: NodeId,
        style: &Style,
        context: &Context,
        flow: &mut Flow,
    ) -> Result<()> {
        let dom = self.dom;
        for child in dom.children(node) {
            match dom.data(child) {
                NodeData::Text(text) => self.text(child, text, style, context, flow),
                NodeData::Element(_) => self.element(child, style, context, flow)?,
                NodeData::Document => {}
            }
        }
        Ok(())
    }

    fn text(
        &mut self,
        node: NodeId,
        text: &str,
        style: &Style,
        context: &Context,
        flow: &mut Flow,
    ) {
        let is_blank = text.bytes().all(super::tokenizer::is_space);
        if !style.is_visible() {
            if !is_blank {
                self.report
                    .add(report::HIDDEN_CONTENT_OMITTED, self.dom.line(node));
            }
            return;
        }
        if !is_blank && style.is_low_contrast() {
            self.report
                .add(report::LOW_CONTRAST_TEXT, self.dom.line(node));
        }
        let mapped = symbols::to_unicode(text, style.font_name());
        let plain_style;
        let (text, style) = match &mapped {
            Some(mapped) => {
                if mapped.is_incomplete {
                    self.report.add(report::SYMBOL_UNKNOWN, self.dom.line(node));
                }
                plain_style = style.without_symbol_font();
                (mapped.text.as_str(), &plain_style)
            }
            None => (text, style),
        };
        let cased = content::apply_case(text, style, flow.last_char());
        let text = cased.as_deref().unwrap_or(text);
        if style.position == ScriptPosition::Baseline || is_blank {
            self.add_text(text, style, context, flow);
            return;
        }
        let line = self.dom.line(node);
        match content::script_text(text, style.position == ScriptPosition::Super) {
            Some(converted) => {
                self.report.add(report::SCRIPT_POSITION_CONVERTED, line);
                self.add_text(&converted, style, context, flow);
            }
            None => {
                self.report.add(report::SCRIPT_POSITION_FLATTENED, line);
                self.add_text(text, &style.smaller_script(), context, flow);
            }
        }
    }

    fn add_text(&mut self, text: &str, style: &Style, context: &Context, flow: &mut Flow) {
        let mut text_style = style.text_style();
        if context.link.is_some() {
            // UYAP underlines and colours links itself unless told otherwise.
            text_style.underline = Some(text_style.underline == Some(true));
            text_style.foreground = text_style.foreground.or(Some(Color::BLACK));
        }
        flow.add_text(
            text,
            style.white_space,
            &text_style,
            context.link.as_ref(),
            &context.block,
        );
    }

    pub(super) fn element(
        &mut self,
        node: NodeId,
        parent: &Style,
        context: &Context,
        flow: &mut Flow,
    ) -> Result<()> {
        let dom = self.dom;
        let Some(element) = dom.element(node) else {
            return Ok(());
        };
        let line = dom.line(node);
        let style = self.styler.compute(node, parent, self.report)?;
        if style.display == Display::None {
            if element.name == "br" && style.break_before {
                flow.break_page_explicitly();
            } else if !content::is_metadata(element) {
                self.note_hidden(node);
            }
            return Ok(());
        }
        if element.namespace != Namespace::Html {
            self.graphic(node, element, &style, context, flow);
            return Ok(());
        }
        match element.name.as_str() {
            "br" => {
                if style.break_before || style.break_after {
                    flow.break_page_explicitly();
                } else if style.is_visible() {
                    flow.add_break(&context.block);
                }
            }
            "wbr" => {}
            "img" => {
                let reference = element.attr("src").unwrap_or_default();
                self.image(element, reference, line, &style, context, flow)?;
            }
            "input"
                if element
                    .attr("type")
                    .is_some_and(|t| t.trim().eq_ignore_ascii_case("image")) =>
            {
                let reference = element.attr("src").unwrap_or_default();
                self.image(element, reference, line, &style, context, flow)?;
            }
            "input" | "select" | "textarea" | "meter" | "progress" => {
                if let Some(value) = content::control_value(dom, node, self.report) {
                    if style.is_visible() {
                        let mut around = style.clone();
                        around.white_space = WhiteSpace::Collapse;
                        self.add_text(" ", &around, context, flow);
                        self.add_text(&value, &style, context, flow);
                        self.add_text(" ", &around, context, flow);
                    } else {
                        self.note_hidden(node);
                    }
                }
            }
            "canvas" | "video" | "audio" => {
                self.graphic(node, element, &style, context, flow);
            }
            "iframe" | "frame" | "embed" => self.embedded(element, line, &style, context, flow),
            "object" | "applet" => {
                let data = element.attr("data").unwrap_or_default();
                let is_image = element
                    .attr("type")
                    .is_some_and(|t| t.trim_start().starts_with("image/"));
                if is_image || media::is_data_image(data) {
                    return self.image(element, data, line, &style, context, flow);
                }
                if element.name == "applet" || !data.is_empty() || element.has_attr("classid") {
                    self.embedded(element, line, &style, context, flow);
                }
                self.children(node, &style, context, flow)?;
            }
            "hr" => {
                self.before_block(&style, node, context, flow);
                flow.open_block(&style, context.block.width);
                self.rule(element, &style, context, flow);
                flow.close_block(&style, context.block.width);
                self.after_block(&style, flow);
            }
            "table" => {
                self.before_block(&style, node, context, flow);
                flow.open_block(&style, context.block.width);
                self.table(node, element, &style, context, flow)?;
                flow.close_block(&style, context.block.width);
                self.after_block(&style, flow);
            }
            _ if style.is_block() => self.block(node, element, style, context, flow)?,
            _ => self.inline(node, element, &style, context, flow)?,
        }
        Ok(())
    }

    fn inline(
        &mut self,
        node: NodeId,
        element: &Element,
        style: &Style,
        context: &Context,
        flow: &mut Flow,
    ) -> Result<()> {
        if style.tab_count > 0 && is_tab_filler(&self.dom.text_content(node)) {
            for _ in 0..style.tab_count {
                flow.add_tab(&context.block);
            }
            return Ok(());
        }
        let mut context = context.clone();
        if is_link(element) {
            context.link = self.link(node, element);
        }
        let quotes = (element.name == "q").then(|| {
            context.quote_depth += 1;
            if context.quote_depth % 2 == 1 {
                ("\u{201C}", "\u{201D}")
            } else {
                ("\u{2018}", "\u{2019}")
            }
        });
        if let Some((open, _)) = quotes
            && style.is_visible()
        {
            self.add_text(open, style, &context, flow);
        }
        if element.name == "button" {
            self.report
                .add(report::FORM_CONTROL_FLATTENED, self.dom.line(node));
        }
        self.pseudo(node, Pseudo::Before, style, &context, flow)?;
        self.children(node, style, &context, flow)?;
        self.pseudo(node, Pseudo::After, style, &context, flow)?;
        if let Some((_, close)) = quotes
            && style.is_visible()
        {
            self.add_text(close, style, &context, flow);
        }
        Ok(())
    }

    fn link(&mut self, node: NodeId, element: &Element) -> Option<Link> {
        match content::classify_link(element.attr("href")?) {
            LinkKind::Web(url) => {
                self.next_id += 1;
                Some(Link {
                    id: self.next_id,
                    url: Rc::from(url),
                })
            }
            LinkKind::Script => None,
            LinkKind::Other => {
                if content::has_content(self.dom, node) {
                    self.report
                        .add(report::LINK_TARGET_DROPPED, self.dom.line(node));
                }
                None
            }
        }
    }

    fn pseudo(
        &mut self,
        node: NodeId,
        pseudo: Pseudo,
        style: &Style,
        context: &Context,
        flow: &mut Flow,
    ) -> Result<()> {
        let Some((pseudo_style, value)) = self.styler.pseudo(node, pseudo, style, self.report)?
        else {
            return Ok(());
        };
        match content::generated_content(&value, context.ordinal) {
            Generated::Text(text) => {
                if pseudo_style.is_visible() {
                    self.add_text(&text, &pseudo_style, context, flow);
                }
            }
            Generated::Unsupported => self
                .report
                .add(report::GENERATED_CONTENT_IGNORED, self.dom.line(node)),
        }
        Ok(())
    }

    // ---- blocks --------------------------------------------------------------------------------

    /// Page breaks, page type changes and layout loss shared by all block-level elements.
    fn before_block(&mut self, style: &Style, node: NodeId, context: &Context, flow: &mut Flow) {
        let line = self.dom.line(node);
        let loses_layout = style.floating.is_some()
            || style.out_of_flow
            || style.columns
            || (style.display == Display::Row && self.dom.children(node).nth(1).is_some());
        if loses_layout && content::has_content(self.dom, node) {
            self.report.add(report::LAYOUT_SIMPLIFIED, line);
        }
        if let Some(page) = &style.page
            && !context.in_cell
            && self.current_page.as_ref() != Some(page)
        {
            self.current_page = Some(Rc::clone(page));
            if let Some(layout) = self.pages.named(page) {
                if flow.is_empty() {
                    self.document.page_layout = layout.clone();
                } else if *layout == self.document.page_layout {
                    flow.break_page();
                } else {
                    flow.change_layout(layout.clone());
                }
            }
        }
        if style.break_before {
            flow.break_page();
        }
    }

    fn after_block(&mut self, style: &Style, flow: &mut Flow) {
        if style.break_after {
            flow.break_page();
        }
    }

    fn block(
        &mut self,
        node: NodeId,
        element: &Element,
        style: Style,
        context: &Context,
        flow: &mut Flow,
    ) -> Result<()> {
        self.before_block(&style, node, context, flow);
        let outer = &context.block;
        outer.first_line.set(false);
        flow.open_block(&style, outer.width);

        let side = |side: usize, from: f64| {
            let (margin, _) = style.margin(side, outer.width);
            (from + margin + style.padding(side, outer.width)).clamp(0.0, 400.0)
        };
        let (left, right) = (side(LEFT, outer.left), side(RIGHT, outer.right));
        let used = (left - outer.left) + (right - outer.right);
        let mut inner = context.clone();
        let decorated = style.has_border() || style.background.is_some_and(|c| c != Color::WHITE);
        if decorated && content::has_content(self.dom, node) {
            self.report
                .add(report::BOX_DECORATION_IGNORED, self.dom.line(node));
        }
        inner.block = Rc::new(BlockBox {
            style: style.clone(),
            left,
            right,
            width: (outer.width - used).max(20.0),
            first_line: Cell::new(true),
        });

        if is_link(element) {
            inner.link = self.link(node, element);
        }
        match element.name.as_str() {
            "ol" | "ul" | "menu" | "dir" => {
                inner.list = Some(self.open_list(node, element, &style, context));
            }
            "button" => self
                .report
                .add(report::FORM_CONTROL_FLATTENED, self.dom.line(node)),
            _ => {}
        }
        if style.display == Display::ListItem {
            self.list_item(node, element, &style, &mut inner, flow);
        }
        self.pseudo(node, Pseudo::Before, &style, &inner, flow)?;
        self.children(node, &style, &inner, flow)?;
        self.pseudo(node, Pseudo::After, &style, &inner, flow)?;
        if style.display == Display::ListItem {
            flow.flush_marker(&inner.block);
        }
        flow.close_block(&style, outer.width);
        self.after_block(&style, flow);
        Ok(())
    }

    fn open_list(
        &mut self,
        node: NodeId,
        element: &Element,
        style: &Style,
        context: &Context,
    ) -> Rc<List> {
        let dom = self.dom;
        let items = || {
            dom.children(node)
                .filter_map(|id| dom.element(id))
                .filter(|e| e.is_html("li"))
        };
        let integer = |value: Option<&str>| value.and_then(|v| v.trim().parse::<i32>().ok());
        let reversed = element.name == "ol" && element.has_attr("reversed");
        let step = if reversed { -1 } else { 1 };
        let start = integer(element.attr("start")).map_or_else(
            || if reversed { items().count() as i64 } else { 1 },
            i64::from,
        );
        let has_values = items().any(|e| e.has_attr("value"));
        let as_text = element.name == "ol"
            && (start != 1 || reversed || has_values || style.marker == Marker::DecimalLeadingZero);

        // A list inside an item continues its parent one level deeper, as in office formats. A
        // second one in the same item needs its own identity, or its numbers would run on.
        let parent = context.list.as_ref().filter(|p| {
            p.nested.set(p.nested.get() + 1);
            p.nested.get() == 1 && p.level < 8
        });
        let (id, level) = match parent {
            Some(parent) => (parent.id.clone(), parent.level + 1),
            None => {
                self.next_id += 1;
                (self.next_id.to_string(), 0)
            }
        };
        Rc::new(List {
            id,
            level,
            next: Cell::new(start),
            step,
            as_text: Cell::new(as_text),
            nested: Cell::new(0),
        })
    }

    fn list_item(
        &mut self,
        node: NodeId,
        element: &Element,
        style: &Style,
        context: &mut Context,
        flow: &mut Flow,
    ) {
        let list = context.list.clone();
        let value = element
            .attr("value")
            .and_then(|v| v.trim().parse::<i32>().ok())
            .map(i64::from);
        let ordinal = match &list {
            Some(list) => {
                let number = value.unwrap_or_else(|| list.next.get());
                if value.is_some_and(|v| v != list.next.get()) {
                    list.as_text.set(true);
                }
                list.next.set(number.saturating_add(list.step));
                list.nested.set(0);
                number
            }
            None => value.unwrap_or(1),
        };
        context.ordinal = Some(ordinal);
        if style.marker == Marker::None || !style.is_visible() {
            return;
        }
        let as_text = match &list {
            Some(list) => list.as_text.get(),
            None => true,
        };
        let marker = if style.marker.is_numbered() && as_text {
            self.report
                .add(report::LIST_NUMBER_AS_TEXT, self.dom.line(node));
            FlowMarker::Text(
                format!("{}. ", content::format_number(ordinal, style.marker)),
                style.text_style(),
            )
        } else {
            let (kind, name) = match style.marker {
                Marker::Square => (ListKind::Bulleted, "BULLET_TYPE_RECTANGLE"),
                Marker::LowerLetter => (ListKind::Numbered, "lowerLetter"),
                Marker::UpperLetter => (ListKind::Numbered, "upperLetter"),
                Marker::LowerRoman => (ListKind::Numbered, "lowerRoman"),
                Marker::UpperRoman => (ListKind::Numbered, "upperRoman"),
                Marker::Decimal | Marker::DecimalLeadingZero => (ListKind::Numbered, "decimal"),
                Marker::None | Marker::Disc | Marker::Circle => {
                    (ListKind::Bulleted, "BULLET_TYPE_ELLIPSE")
                }
            };
            FlowMarker::Native(ListItem {
                kind,
                level: list.as_ref().map_or(0, |l| l.level),
                list_id: list.map_or_else(|| "0".to_string(), |l| l.id.clone()),
                marker_style: Some(name.to_string()),
            })
        };
        flow.set_marker(marker, &context.block);
    }

    /// `<hr>`: UDF has no rule element, so a one-cell table lends its top border.
    fn rule(&mut self, element: &Element, style: &Style, context: &Context, flow: &mut Flow) {
        if !style.is_visible() {
            return;
        }
        let has_css_border = style.borders.iter().any(|edge| edge.style.is_some());
        let edge = if has_css_border {
            [TOP, BOTTOM, LEFT, RIGHT]
                .into_iter()
                .map(|side| style.border(side))
                .find(BorderEdge::is_visible)
        } else {
            let size = element
                .attr("size")
                .and_then(legacy_length)
                .map_or(PT_PER_PX, |l| l.resolve(PT_PER_PX));
            let color = element
                .attr("color")
                .and_then(super::colors::parse_legacy_color)
                .unwrap_or(Color::rgb(128, 128, 128));
            (size > 0.0).then(|| BorderEdge::single(size.min(6.0), color))
        };
        let edge = edge.or_else(|| {
            let height = style.height?.resolve(0.0);
            (height > 0.0).then(|| {
                BorderEdge::single(height.min(6.0), style.background.unwrap_or(Color::BLACK))
            })
        });
        let Some(edge) = edge else {
            return;
        };
        let filler = Paragraph {
            style_name: Some("hvl-default".to_string()),
            default_text_style: TextStyle {
                font_size_pt: Some(2.0),
                ..TextStyle::default()
            },
            ..Paragraph::default()
        };
        let cell = TableCell {
            borders: CellBorders {
                top: Some(edge),
                ..CellBorders::none()
            },
            ..TableCell::new(0, 0, vec![Block::Paragraph(filler)])
        };
        let width = match style.width {
            Some(Length::Points(pt)) if pt > 0.0 => ColumnWidth::Points(pt),
            Some(Length::Percent(p)) if p > 0.0 => ColumnWidth::Percent(p.min(100.0)),
            _ => ColumnWidth::Percent(100.0),
        };
        flow.push_table(
            Table {
                name: None,
                column_count: 1,
                column_widths: vec![width],
                default_borders: CellBorders::default(),
                default_padding: Default::default(),
                rows: vec![TableRow {
                    name: None,
                    is_header: false,
                    height_pt: None,
                    cells: vec![cell],
                }],
            },
            &context.block,
        );
    }

    // ---- images and other embedded content -------------------------------------------------------

    fn image(
        &mut self,
        element: &Element,
        reference: &str,
        line: u32,
        style: &Style,
        context: &Context,
        flow: &mut Flow,
    ) -> Result<()> {
        if !style.is_visible() {
            self.report.add(report::HIDDEN_CONTENT_OMITTED, line);
            return Ok(());
        }
        let alt = element
            .attr("alt")
            .map(content::squeeze)
            .filter(|a| !a.is_empty());
        let problem = match media::locate(reference, self.source) {
            ImageSource::Embedded(bytes) => match self.gallery.store(bytes, &mut self.document)? {
                Ok(picture) => {
                    let (width_pt, height_pt) = image_size(
                        style,
                        f64::from(picture.pixel_width) * PT_PER_PX,
                        f64::from(picture.pixel_height) * PT_PER_PX,
                        context.block.width,
                    );
                    let anchor = match style.floating {
                        Some(side) => ImageAnchor::Floating {
                            horizontal_pt: 0.0,
                            vertical_pt: 0.0,
                            wrap_mode: side.to_string(),
                        },
                        None => ImageAnchor::Inline,
                    };
                    flow.add_image(
                        ImageElement {
                            resource_id: picture.resource_id,
                            width_pt,
                            height_pt,
                            anchor,
                            alt_text: alt,
                        },
                        &context.block,
                    );
                    return Ok(());
                }
                Err(StoreError::Unreadable) => report::IMAGE_UNREADABLE,
                Err(StoreError::Unsupported) => report::IMAGE_FORMAT_UNSUPPORTED,
            },
            ImageSource::Unreadable => report::IMAGE_UNREADABLE,
            ImageSource::Unsupported => report::IMAGE_FORMAT_UNSUPPORTED,
            ImageSource::External => {
                let has_reference = !reference.trim().is_empty()
                    || element.has_attr("srcset")
                    || element.has_attr("data-src");
                if !has_reference && alt.is_none() {
                    return Ok(());
                }
                if is_tracker_sized(style) {
                    self.report.add(report::TRACKER_IGNORED, line);
                    return Ok(());
                }
                report::IMAGE_NOT_EMBEDDED
            }
        };
        self.report.add(problem, line);
        flow.add_unsupported(
            UnsupportedElement {
                source_tag: element.name.clone(),
                reason: "image not available / görsel yok".to_string(),
                fallback_text: alt,
            },
            &context.block,
        );
        Ok(())
    }

    fn graphic(
        &mut self,
        node: NodeId,
        element: &Element,
        style: &Style,
        context: &Context,
        flow: &mut Flow,
    ) {
        if !style.is_visible() {
            self.note_hidden(node);
            return;
        }
        let fallback_text = content::graphic_text(self.dom, node);
        let is_empty = self.dom.children(node).next().is_none();
        if fallback_text.is_none()
            && element.namespace != Namespace::Html
            && (is_empty || is_tracker_sized_element(element))
        {
            return;
        }
        self.report
            .add(report::GRAPHIC_UNSUPPORTED, self.dom.line(node));
        flow.add_unsupported(
            UnsupportedElement {
                source_tag: element.name.clone(),
                reason: "only the text was kept / yalnızca metin korundu".to_string(),
                fallback_text,
            },
            &context.block,
        );
    }

    fn embedded(
        &mut self,
        element: &Element,
        line: u32,
        style: &Style,
        context: &Context,
        flow: &mut Flow,
    ) {
        if !style.is_visible() || is_tracker_sized_element(element) || is_tracker_sized(style) {
            self.report.add(report::TRACKER_IGNORED, line);
            return;
        }
        self.report.add(report::EMBEDDED_CONTENT_IGNORED, line);
        flow.add_unsupported(
            UnsupportedElement {
                source_tag: element.name.clone(),
                reason: "embedded content / gömülü içerik".to_string(),
                fallback_text: element
                    .attr("title")
                    .map(content::squeeze)
                    .filter(|t| !t.is_empty()),
            },
            &context.block,
        );
    }

    pub(super) fn note_hidden(&mut self, node: NodeId) {
        if content::has_content(self.dom, node) {
            self.report
                .add(report::HIDDEN_CONTENT_OMITTED, self.dom.line(node));
        }
    }
}

pub(super) fn is_tracker_sized(style: &Style) -> bool {
    [style.width, style.height]
        .into_iter()
        .all(|size| matches!(size, Some(Length::Points(pt)) if pt <= PT_PER_PX + 0.01))
}

fn is_tracker_sized_element(element: &Element) -> bool {
    ["width", "height"].into_iter().all(|name| {
        matches!(
            element.attr(name).and_then(legacy_length),
            Some(Length::Points(pt)) if pt <= PT_PER_PX + 0.01
        )
    })
}

/// Display size of an image: CSS or attribute size, keeping the aspect ratio when only one side
/// is given.
pub(super) fn image_size(style: &Style, natural_w: f64, natural_h: f64, full: f64) -> (f64, f64) {
    let width = style.width.map(|w| w.resolve(full)).filter(|w| *w > 0.0);
    let height = match style.height {
        Some(Length::Points(h)) if h > 0.0 => Some(h),
        _ => None,
    };
    let ratio = natural_h / natural_w;
    let (width, height) = match (width, height) {
        (Some(w), Some(h)) => (w, h),
        (Some(w), None) => (w, w * ratio),
        (None, Some(h)) => (h / ratio, h),
        (None, None) => (natural_w, natural_h),
    };
    (width.max(0.5), height.max(0.5))
}

/// Word marks tab stops with spans that contain only filler characters.
fn is_tab_filler(text: &str) -> bool {
    text.chars()
        .all(|c| c.is_whitespace() || matches!(c, '.' | '-' | '_' | '\u{B7}'))
}
