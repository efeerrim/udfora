//! Page setup, page breaks, headers and footers.

use udfora_document::{
    Block, HeaderFooterKind, HeaderFooterSection, Inline, PageLayout, PageMargins, PageOrientation,
    Paragraph, ParagraphStyle, TextAlignment, TextStyle,
};

use super::styles::{Resolved, Scope, master_child};
use super::text::page_field;
use super::xml::{FO, STYLE, SVG, XNode, attr, attr_pt, child};
use super::{Ctx, Parser, Place, divider, notes};
use crate::error::Result;

const MIN_PAGE_PT: f64 = 72.0;
/// Longer page style chains only occur in damaged or hostile files.
const MAX_PAGE_CHAIN: usize = 32;

/// Follows the body while it is read, to place page breaks and note which page styles are used.
#[derive(Default)]
pub(super) struct Flow {
    started: bool,
    pub(super) pending_break: bool,
    /// Page styles in order of first use. The first one starts the document.
    masters: Vec<String>,
    current: Option<String>,
}

impl<'a> Parser<'a> {
    /// Called for every top-level paragraph or table. Returns whether a page break comes first.
    pub(super) fn enter_flow(&mut self, style: &Resolved, out: &mut Vec<Block>) -> bool {
        let pending = std::mem::take(&mut self.flow.pending_break);
        let first = !std::mem::replace(&mut self.flow.started, true);
        let requested = style
            .master_page
            .clone()
            .filter(|name| self.styles.master_page(name).is_some());
        let Some(master) = requested.or_else(|| {
            first
                .then(|| self.styles.default_master_page().map(ToString::to_string))
                .flatten()
        }) else {
            // A break before the very first paragraph would only add an empty page.
            return !first && (pending || style.break_before);
        };

        let previous = self.flow.current.replace(master.clone());
        if !self.flow.masters.contains(&master) {
            self.flow.masters.push(master.clone());
        }
        if first {
            return false;
        }
        let layout = self.master_layout(self.running_master(&master));
        let previous_layout = previous
            .as_deref()
            .map(|name| self.master_layout(self.running_master(name)));
        if previous_layout.as_ref() == Some(&layout) {
            return true;
        }
        out.push(Block::SectionBreak(layout));
        false
    }

    /// The page style used from the second page on, following `style:next-style-name`.
    fn running_master<'n>(&self, first: &'n str) -> &'n str
    where
        'a: 'n,
    {
        if self.page_count == Some(1) {
            return first;
        }
        let mut current = first;
        for _ in 0..MAX_PAGE_CHAIN {
            let next = self
                .styles
                .master_page(current)
                .and_then(|n| attr(n, STYLE, "next-style-name"))
                .filter(|next| self.styles.master_page(next).is_some());
            match next {
                // Alternating left and right pages: keep the one the section starts with.
                Some(next) if next == first => return first,
                Some(next) if next != current => current = next,
                _ => return current,
            }
        }
        first
    }

    pub(super) fn master_layout(&self, master: &str) -> PageLayout {
        self.styles
            .master_page(master)
            .and_then(|m| self.layout_of(m))
            .unwrap_or_default()
    }

    /// `None` when the page has no usable size or margins.
    fn layout_of(&self, master: XNode<'a>) -> Option<PageLayout> {
        let node = self
            .styles
            .page_layout(attr(master, STYLE, "page-layout-name")?)?;
        let props = child(node, STYLE, "page-layout-properties")?;
        // Templates may leave the paper size open. LibreOffice then uses A4 portrait as well.
        let paper = PageLayout::default();
        let width_pt = attr_pt(props, FO, "page-width").unwrap_or(paper.width_pt);
        let height_pt = attr_pt(props, FO, "page-height").unwrap_or(paper.height_pt);
        let shared = attr_pt(props, FO, "margin").unwrap_or(0.0);
        let margin = |side: &str| {
            attr_pt(props, FO, &format!("margin-{side}"))
                .unwrap_or(shared)
                .max(0.0)
        };
        // The page margin ends at the header; the text starts below it. UDF measures to the text.
        let furniture = |kind: &str| {
            master_child(master, kind)
                .and_then(|_| child(node, STYLE, &format!("{kind}-style")))
                .and_then(|s| child(s, STYLE, "header-footer-properties"))
                .and_then(|p| attr_pt(p, SVG, "height").or_else(|| attr_pt(p, FO, "min-height")))
                .unwrap_or(0.0)
                .max(0.0)
        };
        let (header_offset_pt, footer_offset_pt) = (margin("top"), margin("bottom"));
        let margins = PageMargins {
            top_pt: header_offset_pt + furniture("header"),
            right_pt: margin("right"),
            bottom_pt: footer_offset_pt + furniture("footer"),
            left_pt: margin("left"),
        };
        let usable = width_pt >= MIN_PAGE_PT
            && height_pt >= MIN_PAGE_PT
            && margins.left_pt + margins.right_pt + 18.0 < width_pt
            && margins.top_pt + margins.bottom_pt + 18.0 < height_pt;
        usable.then(|| PageLayout {
            width_pt,
            height_pt,
            orientation: if width_pt > height_pt {
                PageOrientation::Landscape
            } else {
                PageOrientation::Portrait
            },
            margins,
            header_offset_pt,
            footer_offset_pt,
            ..PageLayout::default()
        })
    }

    pub(super) fn page_properties(&self, master: &str) -> Option<XNode<'a>> {
        let name = attr(self.styles.master_page(master)?, STYLE, "page-layout-name")?;
        child(
            self.styles.page_layout(name)?,
            STYLE,
            "page-layout-properties",
        )
    }

    /// Records page styles for documents that do not go through [`Parser::enter_flow`].
    pub(super) fn use_master(&mut self, master: &str) {
        if !self.flow.masters.iter().any(|m| m == master) {
            self.flow.masters.push(master.to_string());
        }
    }

    /// Applies the page setup, headers and footers. Returns the blocks that have no place in the
    /// single UDF header and footer and belong at the end of the document.
    pub(super) fn page_furniture(&mut self, body: &mut Vec<Block>) -> Result<Vec<Block>> {
        let masters = std::mem::take(&mut self.flow.masters);
        let Some(first) = masters.first() else {
            return Ok(Vec::new());
        };
        let main = self.running_master(first).to_string();
        let main = main.as_str();
        match self.styles.master_page(main).map(|m| self.layout_of(m)) {
            Some(Some(layout)) => self.doc.page_layout = layout,
            Some(None) => self.note(&notes::PAGE_LAYOUT_INVALID),
            None => {}
        }
        let other_layouts = masters
            .iter()
            .filter(|m| self.master_layout(m) != self.doc.page_layout)
            .count();
        self.note_many(&notes::SECTION_LAYOUTS_UNIFIED, other_layouts);

        let mut variants: Vec<Vec<Block>> = Vec::new();
        for place in [Place::Header, Place::Footer] {
            self.furniture(place, &masters, first, main, body, &mut variants)?;
        }
        if std::mem::take(&mut self.page_number_elsewhere) {
            self.add_page_number_footer();
        }
        if variants.is_empty() {
            return Ok(Vec::new());
        }
        self.note_many(&notes::HEADER_VARIANTS_APPENDED, variants.len());
        let mut out = vec![divider(
            "--- Diğer üstbilgi ve altbilgi metinleri / Other headers and footers ---",
        )];
        out.extend(variants.into_iter().flatten());
        Ok(out)
    }

    fn furniture(
        &mut self,
        place: Place,
        masters: &[String],
        first: &str,
        main: &str,
        body: &mut Vec<Block>,
        variants: &mut Vec<Vec<Block>>,
    ) -> Result<()> {
        let (kind, name) = if place == Place::Header {
            (HeaderFooterKind::Header, "header")
        } else {
            (HeaderFooterKind::Footer, "footer")
        };
        let first_name = format!("{name}-first");
        let mut default = self
            .furniture_blocks(main, name, place)?
            .unwrap_or_default();
        let mut first_page = if first == main {
            self.furniture_blocks(main, &first_name, place)?
        } else {
            Some(
                match self.furniture_blocks(first, &first_name, place)? {
                    Some(blocks) => Some(blocks),
                    None => self.furniture_blocks(first, name, place)?,
                }
                .unwrap_or_default(),
            )
        };
        let mut start_page = 1;
        let mut missing_somewhere = false;

        if self.page_count == Some(1) {
            if let Some(blocks) = first_page.take() {
                default = blocks;
            }
        } else {
            let left_name = format!("{name}-left");
            for master in masters {
                let running = self.running_master(master).to_string();
                for (style, part) in [
                    (running.as_str(), name),
                    (running.as_str(), left_name.as_str()),
                    (running.as_str(), first_name.as_str()),
                    (master.as_str(), name),
                ] {
                    let is_first_page =
                        style == first && (part == first_name.as_str() || first != main);
                    if (style, part) == (main, name) || is_first_page {
                        continue;
                    }
                    match self.furniture_blocks(style, part, place)? {
                        Some(blocks) if !is_blank(&blocks) => {
                            if blocks != default
                                && Some(&blocks) != first_page.as_ref()
                                && !variants.contains(&blocks)
                            {
                                variants.push(blocks);
                            }
                        }
                        Some(_) => missing_somewhere = true,
                        None => missing_somewhere |= part == name,
                    }
                }
            }
        }

        if let Some(blocks) = first_page.filter(|b| *b != default) {
            match (place, is_blank(&blocks)) {
                (Place::Header, blank) => {
                    start_page = 2;
                    if !blank {
                        self.note(&notes::FIRST_HEADER_IN_BODY);
                        body.splice(0..0, blocks);
                    }
                }
                (_, true) => missing_somewhere = true,
                (_, false) => variants.push(blocks),
            }
        }
        if is_blank(&default) {
            return Ok(());
        }
        if missing_somewhere {
            self.note(&notes::HEADER_SHOWN_EVERYWHERE);
        }
        let section = HeaderFooterSection {
            kind,
            start_page,
            blocks: default,
        };
        if place == Place::Header {
            self.doc.headers.push(section);
        } else {
            self.doc.footers.push(section);
        }
        Ok(())
    }

    /// `None` when the page style does not have this header or footer at all.
    fn furniture_blocks(
        &mut self,
        master: &str,
        part: &str,
        place: Place,
    ) -> Result<Option<Vec<Block>>> {
        let Some(node) = self
            .styles
            .master_page(master)
            .and_then(|m| master_child(m, part))
        else {
            return Ok(None);
        };
        let ctx = Ctx {
            scope: Scope::Master,
            place,
            table_depth: 0,
            cell: None,
        };
        let mut blocks = Vec::new();
        self.container(node, &ctx, &mut blocks)?;
        while blocks
            .last()
            .is_some_and(|b| is_blank(std::slice::from_ref(b)))
        {
            blocks.pop();
        }
        Ok(Some(blocks))
    }

    /// UYAP only numbers pages in the footer.
    fn add_page_number_footer(&mut self) {
        self.note(&notes::PAGE_NUMBER_MOVED);
        let has_field = |blocks: &[Block]| {
            blocks.iter().any(|b| {
                matches!(b, Block::Paragraph(p)
                    if p.inlines.iter().any(|i| matches!(i, Inline::Field(_))))
            })
        };
        if self.doc.footers.iter().any(|f| has_field(&f.blocks)) {
            return;
        }
        let paragraph = Block::Paragraph(Paragraph {
            style: ParagraphStyle {
                alignment: Some(TextAlignment::Center),
                ..ParagraphStyle::default()
            },
            inlines: vec![page_field(TextStyle::default())],
            ..Paragraph::from_text("")
        });
        match self.doc.footers.first_mut() {
            Some(footer) => footer.blocks.push(paragraph),
            None => self.doc.footers.push(HeaderFooterSection {
                kind: HeaderFooterKind::Footer,
                start_page: 1,
                blocks: vec![paragraph],
            }),
        }
    }
}

/// Whether the reader would see nothing at all.
pub(super) fn is_blank(blocks: &[Block]) -> bool {
    blocks.iter().all(|block| match block {
        Block::Paragraph(p) => p.inlines.iter().all(|inline| match inline {
            Inline::TextRun(run) => run.text.trim().is_empty(),
            Inline::Tab | Inline::LineBreak => true,
            _ => false,
        }),
        Block::PageBreak | Block::SectionBreak(_) => true,
        Block::Table(_) | Block::Unsupported(_) => false,
    })
}
