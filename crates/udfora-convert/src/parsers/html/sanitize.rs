//! Writes an inert copy of a page for the local renderer.
//!
//! Nothing is copied from the source except visible text and font names restricted to plain
//! characters. Tags come from a fixed list, and every attribute is written from a parsed number,
//! colour or keyword. The only address in the output is a `data:` URI with an image that was
//! decoded successfully, so the renderer has no reference it could follow.

use std::fmt::Write as _;
use std::rc::Rc;

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use udfora_core::{CoreError, SecurityLimits};
use udfora_document::{
    BorderEdge, BorderStyle, Color, Document, LineSpacing, PageLayout, TextAlignment, TextStyle,
    VerticalAlign,
};

use super::content::{self, Generated};
use super::convert::image_size;
use super::css::{Pseudo, Stylesheet, is_link};
use super::dom::{Dom, Element, Namespace, NodeData, NodeId};
use super::media::{self, Gallery, ImageSource, StoreError};
use super::page::Pages;
use super::report::{self, Report};
use super::source::Source;
use super::style::{
    BOTTOM, Backdrop, Display, LEFT, Length, Marker, PT_PER_PX, RIGHT, ScriptPosition, Style,
    Styler, TOP, WhiteSpace,
};
use crate::error::Result;

struct Sanitizer<'a> {
    dom: &'a Dom,
    styler: Styler<'a>,
    source: &'a Source,
    report: &'a mut Report,
    gallery: Gallery<'a>,
    images: Document,
    max_bytes: usize,
    pages: Pages,
    current_page: Option<Rc<str>>,
    layout: PageLayout,
    width: f64,
    has_output: bool,
    page_is_blank: bool,
    /// Last character of the current line, for `text-transform: capitalize`.
    last: Option<char>,
    quote_depth: usize,
    out: String,
}

pub(super) fn sanitize(
    dom: &Dom,
    sheet: &Stylesheet,
    source: &Source,
    limits: &SecurityLimits,
    report: &mut Report,
) -> Result<Vec<u8>> {
    let mut styler = Styler::new(dom, sheet);
    let mut style = styler.root();
    let mut body = None;
    let mut is_shown = true;
    for id in dom.all() {
        if dom
            .element(id)
            .is_some_and(|e| e.is_html("html") || e.is_html("body"))
        {
            style = styler.compute(id, &style, report)?;
            is_shown &= style.display != Display::None;
            body = Some(id);
        }
    }
    let pages = Pages::new(sheet, &style);
    let layout = pages.default_layout().clone();
    let mut sanitizer = Sanitizer {
        dom,
        styler,
        source,
        report,
        gallery: Gallery::new(limits),
        images: Document::default(),
        max_bytes: usize::try_from(limits.max_uncompressed_total_bytes).unwrap_or(usize::MAX),
        pages,
        current_page: None,
        width: layout.printable_width_pt(),
        layout,
        has_output: false,
        page_is_blank: true,
        last: None,
        quote_depth: 0,
        out: String::new(),
    };
    if let Some(body) = body {
        if is_shown {
            sanitizer.children(body, &style, None)?;
        } else if content::has_content(dom, body) {
            sanitizer
                .report
                .add(report::HIDDEN_CONTENT_OMITTED, dom.line(body));
        }
    }
    let page = &sanitizer.layout;
    let html = format!(
        "<!DOCTYPE html>\n<html><head>\
         <meta http-equiv=\"content-type\" content=\"text/html; charset=utf-8\">\
         <title></title><style type=\"text/css\">@page {{ size: {:.2}pt {:.2}pt; \
         margin-top: {:.2}pt; margin-right: {:.2}pt; margin-bottom: {:.2}pt; \
         margin-left: {:.2}pt }}</style></head>\n<body style=\"{}\">{}</body></html>\n",
        page.width_pt,
        page.height_pt,
        page.margins.top_pt,
        page.margins.right_pt,
        page.margins.bottom_pt,
        page.margins.left_pt,
        text_css(&style.text_style(), &TextStyle::default()).trim_end(),
        sanitizer.out,
    );
    Ok(html.into_bytes())
}

impl Sanitizer<'_> {
    fn children(&mut self, node: NodeId, style: &Style, ordinal: Option<i64>) -> Result<()> {
        let dom = self.dom;
        let mut item = dom
            .element(node)
            .and_then(|e| e.attr("start"))
            .and_then(|v| v.trim().parse::<i32>().ok())
            .map_or(1, i64::from);
        for child in dom.children(node) {
            if self.out.len() > self.max_bytes {
                return Err(CoreError::SecurityLimitExceeded(
                    "cleaned HTML document is too large".to_string(),
                )
                .into());
            }
            match dom.data(child) {
                NodeData::Text(text) => {
                    if style.is_visible() {
                        let cased = content::apply_case(text, style, self.last);
                        self.text(cased.as_deref().unwrap_or(text), style.white_space);
                    } else if !text.trim().is_empty() {
                        self.report
                            .add(report::HIDDEN_CONTENT_OMITTED, dom.line(child));
                    }
                }
                NodeData::Element(e) if e.is_html("li") => {
                    self.element(child, style, Some(item))?;
                    item += 1;
                }
                NodeData::Element(_) => self.element(child, style, ordinal)?,
                NodeData::Document => {}
            }
        }
        Ok(())
    }

    fn text(&mut self, text: &str, white_space: WhiteSpace) {
        self.last = text.chars().next_back().or(self.last);
        if !text.trim().is_empty() {
            self.has_output = true;
            self.page_is_blank = false;
        }
        for c in text.chars() {
            match c {
                '<' => self.out.push_str("&lt;"),
                '>' => self.out.push_str("&gt;"),
                '&' => self.out.push_str("&amp;"),
                '"' => self.out.push_str("&quot;"),
                '\n' if white_space != WhiteSpace::Collapse => self.out.push_str("<br>"),
                ' ' if white_space == WhiteSpace::Preserve => self.out.push_str("&nbsp;"),
                '\t' if white_space == WhiteSpace::Preserve => {
                    self.out.push_str("&nbsp;&nbsp;&nbsp;&nbsp;");
                }
                '\n' | '\t' => self.out.push(c),
                c if c.is_control() => {}
                c => self.out.push(c),
            }
        }
    }

    fn element(&mut self, node: NodeId, parent: &Style, ordinal: Option<i64>) -> Result<()> {
        let dom = self.dom;
        let Some(element) = dom.element(node) else {
            return Ok(());
        };
        let line = dom.line(node);
        let style = self.styler.compute(node, parent, self.report)?;
        let is_column = element.namespace == Namespace::Html
            && matches!(element.name.as_str(), "col" | "colgroup");
        if style.display == Display::None && !is_column {
            if element.name == "br" && style.break_before {
                self.page_break();
            } else if !content::is_metadata(element) && content::has_content(dom, node) {
                self.report.add(report::HIDDEN_CONTENT_OMITTED, line);
            }
            return Ok(());
        }
        let name = element.name.as_str();
        if element.namespace != Namespace::Html
            || matches!(
                name,
                "canvas" | "video" | "audio" | "iframe" | "frame" | "embed"
            )
        {
            self.placeholder(node, element, line);
            return Ok(());
        }
        match name {
            "br" if style.break_before || style.break_after => self.page_break(),
            "br" => {
                self.last = None;
                self.out.push_str("<br>");
            }
            "wbr" => {}
            "img" => self.image(element, element.attr("src"), line, &style)?,
            "input"
                if element
                    .attr("type")
                    .is_some_and(|t| t.trim().eq_ignore_ascii_case("image")) =>
            {
                self.image(element, element.attr("src"), line, &style)?;
            }
            "input" | "select" | "textarea" | "meter" | "progress" => {
                if let Some(value) = content::control_value(dom, node, self.report)
                    && style.is_visible()
                {
                    self.out.push(' ');
                    self.text(&value, style.white_space);
                    self.out.push(' ');
                }
            }
            "object" | "applet" => {
                let data = element.attr("data");
                if data.is_some_and(media::is_data_image) {
                    return self.image(element, data, line, &style);
                }
                if name == "applet" || data.is_some() || element.has_attr("classid") {
                    self.report.add(report::EMBEDDED_CONTENT_IGNORED, line);
                }
                self.children(node, &style, ordinal)?;
            }
            _ => self.container(node, element, &style, parent, ordinal)?,
        }
        Ok(())
    }

    fn container(
        &mut self,
        node: NodeId,
        element: &Element,
        style: &Style,
        parent: &Style,
        ordinal: Option<i64>,
    ) -> Result<()> {
        self.enter_page(style, self.dom.line(node));
        let tag = output_tag(element, style, parent);
        self.out.push('<');
        self.out.push_str(tag);
        self.attributes(tag, element, style, parent);
        self.out.push('>');
        if matches!(tag, "hr" | "col") {
            return Ok(());
        }
        if style.is_block() {
            self.last = None;
        }
        let is_nested_quote = self.quote_depth % 2 == 1;
        if element.name == "q" {
            self.quote_depth += 1;
            self.out.push(if is_nested_quote {
                '\u{2018}'
            } else {
                '\u{201C}'
            });
        }
        self.pseudo(node, Pseudo::Before, style, ordinal)?;
        self.children(node, style, ordinal)?;
        self.pseudo(node, Pseudo::After, style, ordinal)?;
        if element.name == "q" {
            self.quote_depth -= 1;
            self.out.push(if is_nested_quote {
                '\u{2019}'
            } else {
                '\u{201D}'
            });
        }
        let _ = write!(self.out, "</{tag}>");
        if style.is_block() {
            self.last = None;
            self.out.push('\n');
        }
        Ok(())
    }

    fn pseudo(
        &mut self,
        node: NodeId,
        pseudo: Pseudo,
        style: &Style,
        ordinal: Option<i64>,
    ) -> Result<()> {
        let Some((pseudo_style, value)) = self.styler.pseudo(node, pseudo, style, self.report)?
        else {
            return Ok(());
        };
        match content::generated_content(&value, ordinal) {
            Generated::Text(text) if pseudo_style.is_visible() => {
                self.text(&text, pseudo_style.white_space);
            }
            Generated::Text(_) => {}
            Generated::Unsupported => self
                .report
                .add(report::GENERATED_CONTENT_IGNORED, self.dom.line(node)),
        }
        Ok(())
    }

    /// The renderer knows one page layout, so later ones only start a new page.
    fn enter_page(&mut self, style: &Style, line: u32) {
        let Some(name) = &style.page else {
            return;
        };
        if self.current_page.as_ref() == Some(name) {
            return;
        }
        self.current_page = Some(Rc::clone(name));
        let Some(layout) = self.pages.named(name) else {
            return;
        };
        if !self.has_output {
            self.layout = layout.clone();
            self.width = layout.printable_width_pt();
            return;
        }
        if *layout != self.layout {
            self.report.add(report::PAGE_LAYOUT_UNIFIED, line);
        }
        if !self.page_is_blank && !style.break_before {
            self.page_break();
        }
    }

    fn page_break(&mut self) {
        self.page_is_blank = true;
        self.out
            .push_str("<br clear=\"all\" style=\"page-break-before: always\">");
    }

    fn placeholder(&mut self, node: NodeId, element: &Element, line: u32) {
        let text = match element.name.as_str() {
            "iframe" | "frame" | "embed" => {
                self.report.add(report::EMBEDDED_CONTENT_IGNORED, line);
                element.attr("title").map(content::squeeze)
            }
            _ => {
                let text = content::graphic_text(self.dom, node);
                if text.is_some() || self.dom.children(node).next().is_some() {
                    self.report.add(report::GRAPHIC_UNSUPPORTED, line);
                }
                text
            }
        };
        if let Some(text) = text {
            self.text(&text, WhiteSpace::Collapse);
        }
    }

    fn image(
        &mut self,
        element: &Element,
        reference: Option<&str>,
        line: u32,
        style: &Style,
    ) -> Result<()> {
        if !style.is_visible() {
            self.report.add(report::HIDDEN_CONTENT_OMITTED, line);
            return Ok(());
        }
        let reference = reference.unwrap_or_default();
        let problem = match media::locate(reference, self.source) {
            ImageSource::Embedded(bytes) => match self.gallery.store(bytes, &mut self.images)? {
                Ok(picture) => {
                    let (width, height) = image_size(
                        style,
                        f64::from(picture.pixel_width) * PT_PER_PX,
                        f64::from(picture.pixel_height) * PT_PER_PX,
                        self.width,
                    );
                    let Some(resource) = self.images.find_resource(&picture.resource_id) else {
                        return Ok(());
                    };
                    self.has_output = true;
                    self.page_is_blank = false;
                    let _ = write!(
                        self.out,
                        "<img src=\"data:{};base64,{}\" width=\"{:.0}\" height=\"{:.0}\"{}>",
                        resource.media_type,
                        STANDARD.encode(&resource.bytes),
                        (width / PT_PER_PX).max(1.0),
                        (height / PT_PER_PX).max(1.0),
                        match style.floating {
                            Some("left") => " align=\"left\"",
                            Some(_) => " align=\"right\"",
                            None => "",
                        },
                    );
                    return Ok(());
                }
                Err(StoreError::Unreadable) => report::IMAGE_UNREADABLE,
                Err(StoreError::Unsupported) => report::IMAGE_FORMAT_UNSUPPORTED,
            },
            ImageSource::Unreadable => report::IMAGE_UNREADABLE,
            ImageSource::Unsupported => report::IMAGE_FORMAT_UNSUPPORTED,
            ImageSource::External if reference.trim().is_empty() && !element.has_attr("alt") => {
                return Ok(());
            }
            ImageSource::External if super::convert::is_tracker_sized(style) => {
                self.report.add(report::TRACKER_IGNORED, line);
                return Ok(());
            }
            ImageSource::External => report::IMAGE_NOT_EMBEDDED,
        };
        self.report.add(problem, line);
        if let Some(alt) = element.attr("alt") {
            self.text(alt, WhiteSpace::Collapse);
        }
        Ok(())
    }

    fn attributes(&mut self, tag: &str, element: &Element, style: &Style, parent: &Style) {
        let integer = |name: &str, max: u32| {
            element
                .attr(name)
                .and_then(|v| v.trim().parse::<u32>().ok())
                .map(|v| v.clamp(1, max))
        };
        match tag {
            "td" | "th" => {
                for (name, max) in [("colspan", 1000), ("rowspan", 1024)] {
                    if let Some(value) = integer(name, max).filter(|v| *v > 1) {
                        let _ = write!(self.out, " {name}=\"{value}\"");
                    }
                }
                let align = match style.cell_align {
                    Some(VerticalAlign::Top) => "top",
                    Some(VerticalAlign::Bottom) => "bottom",
                    _ => "middle",
                };
                let _ = write!(self.out, " valign=\"{align}\"");
                self.width_attribute(style);
            }
            "table" => {
                self.width_attribute(style);
                let border = element
                    .attr("border")
                    .map(|v| v.trim().parse::<u32>().unwrap_or(1).min(20));
                if let Some(border) = border {
                    let _ = write!(self.out, " border=\"{border}\"");
                }
                let spacing = if style.collapse_borders {
                    Some(0)
                } else {
                    element
                        .attr("cellspacing")
                        .and_then(|v| v.trim().parse::<u32>().ok())
                };
                if let Some(spacing) = spacing {
                    let _ = write!(self.out, " cellspacing=\"{}\"", spacing.min(100));
                }
                if let Some(padding) = element
                    .attr("cellpadding")
                    .and_then(|v| v.trim().parse::<u32>().ok())
                {
                    let _ = write!(self.out, " cellpadding=\"{}\"", padding.min(100));
                }
                match element.attr("align").map(|a| a.trim().to_ascii_lowercase()) {
                    Some(a) if a == "center" => self.out.push_str(" align=\"center\""),
                    Some(a) if a == "right" => self.out.push_str(" align=\"right\""),
                    _ => {}
                }
            }
            "col" | "colgroup" => {
                if let Some(span) = integer("span", 1000) {
                    let _ = write!(self.out, " span=\"{span}\"");
                }
                self.width_attribute(style);
            }
            "ol" => {
                let kind = match style.marker {
                    Marker::LowerLetter => "a",
                    Marker::UpperLetter => "A",
                    Marker::LowerRoman => "i",
                    Marker::UpperRoman => "I",
                    _ => "1",
                };
                let _ = write!(self.out, " type=\"{kind}\"");
                self.signed_attribute(element, "start");
            }
            "li" => self.signed_attribute(element, "value"),
            _ => {}
        }
        let css = css_text(tag, element, style, parent, self.width);
        if !css.is_empty() {
            let _ = write!(self.out, " style=\"{css}\"");
        }
    }

    fn signed_attribute(&mut self, element: &Element, name: &str) {
        if let Some(value) = element
            .attr(name)
            .and_then(|v| v.trim().parse::<i32>().ok())
        {
            let _ = write!(self.out, " {name}=\"{value}\"");
        }
    }

    fn width_attribute(&mut self, style: &Style) {
        let _ = match style.width {
            Some(Length::Points(pt)) if pt > 0.0 => {
                write!(self.out, " width=\"{:.0}\"", (pt / PT_PER_PX).max(1.0))
            }
            Some(Length::Percent(p)) if p > 0.0 => {
                write!(self.out, " width=\"{:.0}%\"", p.clamp(1.0, 100.0))
            }
            _ => Ok(()),
        };
    }
}

/// Fixed list of tags that may appear in the output.
fn output_tag(element: &Element, style: &Style, parent: &Style) -> &'static str {
    match element.name.as_str() {
        "table" => "table",
        "caption" => "caption",
        "colgroup" => "colgroup",
        "col" => "col",
        "thead" => "thead",
        "tbody" => "tbody",
        "tfoot" => "tfoot",
        "tr" => "tr",
        "td" => "td",
        "th" => "th",
        "ul" | "menu" | "dir" => "ul",
        "ol" => "ol",
        "li" if style.display == Display::ListItem => "li",
        "hr" => "hr",
        "p" => "p",
        "h1" => "h1",
        "h2" => "h2",
        "h3" => "h3",
        "h4" => "h4",
        "h5" => "h5",
        "h6" => "h6",
        _ if style.is_block() => "div",
        _ if style.position != parent.position => match style.position {
            ScriptPosition::Super => "sup",
            ScriptPosition::Sub => "sub",
            ScriptPosition::Baseline => "span",
        },
        _ => "span",
    }
}

fn css_text(tag: &str, element: &Element, style: &Style, parent: &Style, width: f64) -> String {
    let mut css = text_css(&style.text_style(), &parent.text_style());
    let is_cell = matches!(tag, "td" | "th");
    let is_table_part = is_cell
        || matches!(
            tag,
            "table" | "tr" | "tbody" | "thead" | "tfoot" | "col" | "colgroup"
        );
    if is_cell || tag == "table" || (style.is_block() && !is_table_part) {
        for (side, name) in ["top", "right", "bottom", "left"].into_iter().enumerate() {
            if style.borders[side].style.is_some() {
                border_css(&mut css, name, &style.border(side));
            }
            if let Some(padding) = style.author_padding(side).filter(|_| tag != "table") {
                let _ = write!(css, "padding-{name}: {padding:.2}pt; ");
            }
        }
    }
    if let (true, Backdrop::Cell(color)) = (is_cell, style.backdrop) {
        let _ = write!(css, "background: {}; ", hex(color));
    }
    if style.is_block() && !is_table_part {
        for (side, name) in [
            (TOP, "top"),
            (RIGHT, "right"),
            (BOTTOM, "bottom"),
            (LEFT, "left"),
        ] {
            let (margin, by_author) = style.margin(side, width);
            // Lists keep the renderer's own indentation unless the page changes it.
            if by_author || (margin > 0.0 && !matches!(tag, "ul" | "ol")) {
                let _ = write!(css, "margin-{name}: {margin:.2}pt; ");
            }
        }
        if let Some(color) = style.background {
            let _ = write!(css, "background: {}; ", hex(color));
        }
        if let Some(LineSpacing::Multiplier(lines)) = style.line_spacing() {
            let _ = write!(css, "line-height: {:.0}%; ", lines * 100.0);
        }
        let indent = style.text_indent.resolve(width);
        if indent != 0.0 {
            let _ = write!(css, "text-indent: {indent:.2}pt; ");
        }
    }
    if (style.is_block() || is_cell)
        && let Some(align) = style.align
    {
        let name = match align {
            TextAlignment::Left => "left",
            TextAlignment::Center => "center",
            TextAlignment::Right => "right",
            TextAlignment::Justify => "justify",
        };
        let _ = write!(css, "text-align: {name}; ");
    }
    if style.break_before {
        css.push_str("page-break-before: always; ");
    }
    if style.break_after {
        css.push_str("page-break-after: always; ");
    }
    if is_link(element) && !style.text_style().underline.unwrap_or(false) {
        css.push_str("text-decoration: none; ");
    }
    css.truncate(css.trim_end().len());
    css
}

/// Text formatting that differs from the surrounding element.
fn text_css(style: &TextStyle, parent: &TextStyle) -> String {
    let mut css = String::new();
    if style.font_family != parent.font_family
        && let Some(family) = &style.font_family
    {
        let plain: String = family
            .chars()
            .filter(|c| c.is_alphanumeric() || matches!(c, ' ' | '-' | '_' | '.'))
            .collect();
        let _ = write!(css, "font-family: '{plain}'; ");
    }
    if style.font_size_pt != parent.font_size_pt
        && let Some(size) = style.font_size_pt
    {
        let _ = write!(css, "font-size: {size:.2}pt; ");
    }
    if style.bold != parent.bold {
        let weight = if style.bold == Some(true) {
            "bold"
        } else {
            "normal"
        };
        let _ = write!(css, "font-weight: {weight}; ");
    }
    if style.italic != parent.italic {
        let slant = if style.italic == Some(true) {
            "italic"
        } else {
            "normal"
        };
        let _ = write!(css, "font-style: {slant}; ");
    }
    let lines = (style.underline, style.strikethrough);
    if lines != (parent.underline, parent.strikethrough) {
        css.push_str(match lines {
            (Some(true), Some(true)) => "text-decoration: underline line-through; ",
            (Some(true), _) => "text-decoration: underline; ",
            (_, Some(true)) => "text-decoration: line-through; ",
            _ => "text-decoration: none; ",
        });
    }
    if style.foreground != parent.foreground {
        let color = style.foreground.unwrap_or(Color::BLACK);
        let _ = write!(css, "color: {}; ", hex(color));
    }
    if style.background != parent.background
        && let Some(color) = style.background
    {
        let _ = write!(css, "background: {}; ", hex(color));
    }
    css
}

fn border_css(css: &mut String, side: &str, edge: &BorderEdge) {
    let line = match edge.style {
        BorderStyle::None => {
            let _ = write!(css, "border-{side}: none; ");
            return;
        }
        BorderStyle::Single | BorderStyle::Thick => "solid",
        BorderStyle::Double => "double",
        BorderStyle::Dashed => "dashed",
        BorderStyle::Dotted => "dotted",
    };
    let _ = write!(
        css,
        "border-{side}: {:.2}pt {line} {}; ",
        edge.width_pt,
        hex(edge.color)
    );
}

fn hex(color: Color) -> String {
    format!("#{:02x}{:02x}{:02x}", color.r, color.g, color.b)
}
