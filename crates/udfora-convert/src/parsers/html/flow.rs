//! Builds paragraphs from inline content the way a browser lays out lines: white space collapses
//! across element boundaries, margins between blocks collapse, and page breaks stay pending until
//! there is something to put on the next page.

use std::cell::Cell;
use std::rc::Rc;

use udfora_document::{
    Block, Hyperlink, ImageElement, Inline, ListItem, PageLayout, Paragraph, ParagraphStyle, Table,
    TextAlignment, TextRun, TextStyle, UnsupportedElement,
};

use super::style::{BOTTOM, Length, Style, TOP, WhiteSpace};

/// First-line offset of a list number that is written as text.
const TEXT_MARKER_INDENT_PT: f64 = 18.0;

#[derive(Clone)]
pub(super) struct Link {
    /// Distinguishes two adjacent links to the same address.
    pub(super) id: u32,
    pub(super) url: Rc<str>,
}

/// The block element that currently receives lines of text.
pub(super) struct BlockBox {
    pub(super) style: Style,
    pub(super) left: f64,
    pub(super) right: f64,
    /// Width available to the content, for percentages and image sizes.
    pub(super) width: f64,
    /// `text-indent` applies to the first line of a block only.
    pub(super) first_line: Cell<bool>,
}

pub(super) enum Marker {
    Native(ListItem),
    Text(String, TextStyle),
}

enum Item {
    Text(String, TextStyle, Option<Link>),
    Break,
    Tab,
    Other(Inline),
}

struct Line {
    block: Rc<BlockBox>,
    items: Vec<Item>,
    /// A collapsible space that only counts if more text follows on the same line.
    space: Option<(TextStyle, Option<Link>)>,
    at_start: bool,
    is_first: bool,
}

/// Collapsed vertical space between two blocks.
#[derive(Default)]
struct Gap {
    fixed: f64,
    author: f64,
    default: f64,
    negative: f64,
    /// Share of the gap that belongs to the block above.
    above: Option<f64>,
}

impl Gap {
    fn total(&self, with_defaults: bool) -> f64 {
        let positive = if with_defaults {
            self.author.max(self.default)
        } else {
            self.author
        };
        (self.fixed + positive + self.negative).max(0.0)
    }

    fn add(&mut self, (margin, by_author): (f64, bool)) {
        if margin < 0.0 {
            self.negative = self.negative.min(margin);
        } else if by_author {
            self.author = self.author.max(margin);
        } else {
            self.default = self.default.max(margin);
        }
    }

    /// Padding keeps the margins on both of its sides from collapsing into each other.
    fn add_padding(&mut self, padding: f64) {
        if padding > 0.0 {
            self.fixed = self.total(true) + padding;
            (self.author, self.default, self.negative) = (0.0, 0.0, 0.0);
        }
    }
}

#[derive(Default)]
pub(super) struct Flow {
    pub(super) blocks: Vec<Block>,
    line: Option<Line>,
    gap: Gap,
    marker: Option<Marker>,
    /// Page breaks written as `<br style="page-break-before:always">`.
    explicit_breaks: usize,
    styled_break: bool,
    next_layout: Option<PageLayout>,
}

impl Flow {
    pub(super) fn is_empty(&self) -> bool {
        self.blocks.is_empty() && self.line.is_none()
    }

    pub(super) fn last_char(&self) -> Option<char> {
        let line = self.line.as_ref()?;
        if line.space.is_some() {
            return Some(' ');
        }
        match line.items.last()? {
            Item::Text(text, ..) => text.chars().next_back(),
            _ => None,
        }
    }

    // ---- blocks ------------------------------------------------------------------------------

    pub(super) fn open_block(&mut self, style: &Style, width: f64) {
        self.finish_line();
        if self.gap.above.is_none() {
            self.gap.above = Some(self.gap.total(true));
        }
        self.gap.add(style.margin(TOP, width));
        self.gap.add_padding(style.padding(TOP, width));
    }

    pub(super) fn close_block(&mut self, style: &Style, width: f64) {
        self.finish_line();
        self.gap.add_padding(style.padding(BOTTOM, width));
        self.gap.add(style.margin(BOTTOM, width));
    }

    /// A break requested by CSS: several at the same place count once.
    pub(super) fn break_page(&mut self) {
        self.finish_line();
        self.styled_break |= !self.blocks.is_empty();
    }

    pub(super) fn break_page_explicitly(&mut self) {
        self.finish_line();
        self.explicit_breaks += 1;
    }

    pub(super) fn change_layout(&mut self, layout: PageLayout) {
        self.break_page();
        self.next_layout = Some(layout);
    }

    pub(super) fn set_marker(&mut self, marker: Marker, block: &Rc<BlockBox>) {
        self.flush_marker(block);
        self.marker = Some(marker);
    }

    /// Emits a list marker that never received any text as a line of its own.
    pub(super) fn flush_marker(&mut self, block: &Rc<BlockBox>) {
        self.finish_line();
        if self.marker.is_some() {
            self.line_mut(block);
            self.finish_line();
        }
    }

    /// Line that keeps the font size of an otherwise empty table cell.
    pub(super) fn empty_line(block: &Rc<BlockBox>) -> Block {
        Line {
            block: Rc::clone(block),
            items: Vec::new(),
            space: None,
            at_start: true,
            is_first: true,
        }
        .into_paragraph(None, 0.0)
    }

    pub(super) fn push_table(&mut self, table: Table, block: &Rc<BlockBox>) {
        self.flush_marker(block);
        self.start_page_if_pending();
        let gap = std::mem::take(&mut self.gap);
        if let Some(Block::Paragraph(previous)) = self.blocks.last_mut() {
            previous.style.space_after_pt = points(gap.total(true));
        }
        self.blocks.push(Block::Table(table));
    }

    fn start_page_if_pending(&mut self) {
        let breaks = self.explicit_breaks.max(usize::from(self.styled_break));
        let layout = self.next_layout.take();
        (self.explicit_breaks, self.styled_break) = (0, false);
        if self.blocks.is_empty() {
            return;
        }
        for _ in 1..breaks {
            self.blocks.push(Block::PageBreak);
        }
        if let Some(layout) = layout {
            self.blocks.push(Block::SectionBreak(layout));
        } else if breaks > 0 {
            self.blocks.push(Block::PageBreak);
        }
    }

    /// Ends the flow of a table cell or page and returns its blocks.
    pub(super) fn finish(mut self) -> Vec<Block> {
        self.finish_line();
        let trailing = self.gap.total(false);
        if let Some(Block::Paragraph(last)) = self.blocks.last_mut() {
            last.style.space_after_pt = points(trailing);
        }
        self.blocks
    }

    // ---- inline content ------------------------------------------------------------------------

    fn line_mut(&mut self, block: &Rc<BlockBox>) -> &mut Line {
        self.line.get_or_insert_with(|| Line {
            block: Rc::clone(block),
            items: Vec::new(),
            space: None,
            at_start: true,
            is_first: block.first_line.replace(false),
        })
    }

    pub(super) fn add_text(
        &mut self,
        text: &str,
        white_space: WhiteSpace,
        style: &TextStyle,
        link: Option<&Link>,
        block: &Rc<BlockBox>,
    ) {
        if white_space == WhiteSpace::Preserve {
            return self.add_preserved(text, style, link, block);
        }
        let mut buffer = String::new();
        let mut pending = false;
        for c in text.chars() {
            if c == '\n' && white_space == WhiteSpace::PreserveLines {
                self.push_text(&buffer, style, link, block);
                buffer.clear();
                pending = false;
                self.add_break(block);
            } else if matches!(c, ' ' | '\t' | '\n' | '\r' | '\x0C') {
                pending = true;
            } else {
                if std::mem::take(&mut pending) {
                    if !buffer.is_empty() {
                        buffer.push(' ');
                    } else if let Some(line) = &mut self.line
                        && !line.at_start
                        && line.space.is_none()
                    {
                        line.space = Some((style.clone(), link.cloned()));
                    }
                }
                buffer.push(c);
            }
        }
        self.push_text(&buffer, style, link, block);
        if pending
            && let Some(line) = &mut self.line
            && !line.at_start
            && line.space.is_none()
        {
            line.space = Some((style.clone(), link.cloned()));
        }
    }

    fn add_preserved(
        &mut self,
        text: &str,
        style: &TextStyle,
        link: Option<&Link>,
        block: &Rc<BlockBox>,
    ) {
        for (index, line) in text.split('\n').enumerate() {
            if index > 0 {
                self.add_break(block);
            }
            for (index, piece) in line.split('\t').enumerate() {
                if index > 0 {
                    self.add_tab(block);
                }
                self.push_text(piece, style, link, block);
            }
        }
    }

    fn push_text(
        &mut self,
        text: &str,
        style: &TextStyle,
        link: Option<&Link>,
        block: &Rc<BlockBox>,
    ) {
        if text.is_empty() {
            return;
        }
        let line = self.line_mut(block);
        line.flush_space();
        line.append(text, style, link);
        line.at_start = false;
    }

    pub(super) fn add_break(&mut self, block: &Rc<BlockBox>) {
        let line = self.line_mut(block);
        line.space = None;
        line.items.push(Item::Break);
        line.at_start = true;
    }

    pub(super) fn add_tab(&mut self, block: &Rc<BlockBox>) {
        let line = self.line_mut(block);
        line.space = None;
        line.items.push(Item::Tab);
        line.at_start = false;
    }

    pub(super) fn add_image(&mut self, image: ImageElement, block: &Rc<BlockBox>) {
        self.add_other(Inline::Image(image), block);
    }

    pub(super) fn add_unsupported(&mut self, element: UnsupportedElement, block: &Rc<BlockBox>) {
        self.add_other(Inline::Unsupported(element), block);
    }

    fn add_other(&mut self, inline: Inline, block: &Rc<BlockBox>) {
        let line = self.line_mut(block);
        line.flush_space();
        line.items.push(Item::Other(inline));
        line.at_start = false;
    }

    pub(super) fn finish_line(&mut self) {
        let Some(mut line) = self.line.take() else {
            return;
        };
        // The last line break of a block ends its line; it does not open an empty one.
        if matches!(line.items.last(), Some(Item::Break)) {
            line.items.pop();
        }
        let marker = self.marker.take();
        self.start_page_if_pending();

        let gap = std::mem::take(&mut self.gap);
        let total = gap.total(!self.blocks.is_empty());
        let mut before = total;
        if let Some(Block::Paragraph(previous)) = self.blocks.last_mut() {
            let above = gap.above.unwrap_or(total).min(total);
            previous.style.space_after_pt = points(above);
            before = total - above;
        }
        self.blocks.push(line.into_paragraph(marker, before));
    }
}

impl Line {
    fn flush_space(&mut self) {
        if let Some((style, link)) = self.space.take() {
            self.append(" ", &style, link.as_ref());
        }
    }

    fn append(&mut self, text: &str, style: &TextStyle, link: Option<&Link>) {
        if let Some(Item::Text(last, last_style, last_link)) = self.items.last_mut()
            && last_style == style
            && last_link.as_ref().map(|l| l.id) == link.map(|l| l.id)
        {
            last.push_str(text);
            return;
        }
        self.items
            .push(Item::Text(text.to_string(), style.clone(), link.cloned()));
    }

    fn into_paragraph(self, marker: Option<Marker>, space_before: f64) -> Block {
        let block = &self.block;
        let mut style = ParagraphStyle {
            alignment: block
                .style
                .align
                .or(block.style.rtl.then_some(TextAlignment::Right)),
            left_indent_pt: points(block.left),
            right_indent_pt: points(block.right),
            space_before_pt: points(space_before),
            line_spacing: block.style.line_spacing(),
            keep_with_next: block.style.keep_with_next,
            ..ParagraphStyle::default()
        };
        if self.is_first && marker.is_none() {
            let indent = match block.style.text_indent {
                Length::Points(pt) => pt,
                percent => percent.resolve(block.width),
            };
            if indent > 0.0 {
                style.first_line_indent_pt = points(indent);
            } else {
                style.hanging_indent_pt = points((-indent).min(block.left));
            }
        }

        let mut inlines = Vec::new();
        match marker {
            Some(Marker::Native(item)) => style.list = Some(item),
            Some(Marker::Text(text, text_style)) => {
                style.hanging_indent_pt = points(TEXT_MARKER_INDENT_PT.min(block.left));
                inlines.push(Inline::TextRun(TextRun {
                    text,
                    style: text_style,
                }));
            }
            None => {}
        }
        let mut open_link = None;
        for item in self.items {
            let Item::Text(text, style, link) = item else {
                open_link = None;
                inlines.push(match item {
                    Item::Break => Inline::LineBreak,
                    Item::Tab => Inline::Tab,
                    Item::Other(inline) => inline,
                    Item::Text(..) => continue,
                });
                continue;
            };
            let run = TextRun { text, style };
            let Some(link) = link else {
                open_link = None;
                inlines.push(Inline::TextRun(run));
                continue;
            };
            if open_link == Some(link.id)
                && let Some(Inline::Hyperlink(previous)) = inlines.last_mut()
            {
                previous.runs.push(run);
            } else {
                open_link = Some(link.id);
                inlines.push(Inline::Hyperlink(Hyperlink {
                    target: link.url.to_string(),
                    runs: vec![run],
                }));
            }
        }
        Block::Paragraph(Paragraph {
            style_name: Some("hvl-default".to_string()),
            style,
            default_text_style: block.style.paragraph_text_style(),
            inlines,
        })
    }
}

/// Rounds to a hundredth of a point and drops zero, which is the default everywhere.
fn points(value: f64) -> Option<f64> {
    let rounded = (value * 100.0).round() / 100.0;
    (rounded > 0.0).then_some(rounded)
}
