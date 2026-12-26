use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use udfora_core::SourceFormat;

use crate::style::{ParagraphStyle, StyleDefinition, TextStyle};
use crate::table::Table;

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SignatureInfo {
    pub present: bool,
    pub size_bytes: u64,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct DocumentMetadata {
    pub title: Option<String>,
    pub author: Option<String>,
    pub subject: Option<String>,
    pub language: Option<String>,
    pub source_format: Option<SourceFormat>,
    /// Resolution actually used for pages rendered from PDF, including office printouts.
    /// Conversion evidence only. Never copy the field into document properties.
    #[serde(skip)]
    pub rendered_dpi: Option<u16>,
    pub custom_properties: BTreeMap<String, String>,
    pub signature: SignatureInfo,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PageOrientation {
    #[default]
    Portrait,
    Landscape,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct PageMargins {
    pub top_pt: f64,
    pub right_pt: f64,
    pub bottom_pt: f64,
    pub left_pt: f64,
}

impl Default for PageMargins {
    fn default() -> Self {
        // 15 mm top/right/bottom (42.52 pt), 20 mm left (56.69 pt) for binding margin.
        Self {
            top_pt: 42.52,
            right_pt: 42.52,
            bottom_pt: 42.52,
            left_pt: 56.69,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PageLayout {
    pub media_size_name: String,
    pub width_pt: f64,
    pub height_pt: f64,
    pub orientation: PageOrientation,
    pub margins: PageMargins,
    pub header_offset_pt: f64,
    pub footer_offset_pt: f64,
}

impl Default for PageLayout {
    fn default() -> Self {
        // ISO A4 portrait in points (210mm x 297mm).
        Self {
            media_size_name: "1".to_string(),
            width_pt: 595.28,
            height_pt: 841.89,
            orientation: PageOrientation::Portrait,
            margins: PageMargins::default(),
            header_offset_pt: 20.0,
            footer_offset_pt: 20.0,
        }
    }
}

impl PageLayout {
    pub fn a4_landscape() -> Self {
        Self {
            media_size_name: "1".to_string(),
            width_pt: 841.89,
            height_pt: 595.28,
            orientation: PageOrientation::Landscape,
            margins: PageMargins::default(),
            header_offset_pt: 20.0,
            footer_offset_pt: 20.0,
        }
    }

    pub fn printable_width_pt(&self) -> f64 {
        (self.width_pt - self.margins.left_pt - self.margins.right_pt).max(1.0)
    }

    pub fn printable_height_pt(&self) -> f64 {
        (self.height_pt - self.margins.top_pt - self.margins.bottom_pt).max(1.0)
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct UnsupportedElement {
    pub source_tag: String,
    pub reason: String,
    pub fallback_text: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TextRun {
    pub text: String,
    pub style: TextStyle,
}

impl TextRun {
    pub fn plain(text: impl Into<String>) -> Self {
        Self {
            text: text.into(),
            style: TextStyle::default(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Hyperlink {
    pub target: String,
    pub runs: Vec<TextRun>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ImageAnchor {
    Inline,
    Floating {
        horizontal_pt: f64,
        vertical_pt: f64,
        wrap_mode: String,
    },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ImageElement {
    pub resource_id: String,
    pub width_pt: f64,
    pub height_pt: f64,
    pub anchor: ImageAnchor,
    pub alt_text: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FieldElement {
    pub name: String,
    pub field_type: Option<String>,
    pub group_name: Option<String>,
    pub display_text: String,
    pub style: TextStyle,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Inline {
    TextRun(TextRun),
    Tab,
    LineBreak,
    Hyperlink(Hyperlink),
    Image(ImageElement),
    Field(FieldElement),
    Unsupported(UnsupportedElement),
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Paragraph {
    pub style_name: Option<String>,
    pub style: ParagraphStyle,
    pub default_text_style: TextStyle,
    pub inlines: Vec<Inline>,
}

impl Paragraph {
    pub fn from_text(text: impl Into<String>) -> Self {
        Self {
            style_name: Some("hvl-default".to_string()),
            inlines: vec![Inline::TextRun(TextRun::plain(text))],
            ..Default::default()
        }
    }

    pub fn plain_text(&self) -> String {
        let mut out = String::new();
        for inline in &self.inlines {
            match inline {
                Inline::TextRun(r) => out.push_str(&r.text),
                Inline::Tab => out.push('\t'),
                Inline::LineBreak => out.push('\n'),
                Inline::Hyperlink(h) => {
                    for r in &h.runs {
                        out.push_str(&r.text);
                    }
                }
                Inline::Field(f) => out.push_str(&f.display_text),
                Inline::Unsupported(u) => {
                    if let Some(t) = &u.fallback_text {
                        out.push_str(t);
                    }
                }
                Inline::Image(_) => {}
            }
        }
        out
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Block {
    Paragraph(Paragraph),
    Table(Table),
    PageBreak,
    SectionBreak(PageLayout),
    Unsupported(UnsupportedElement),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum HeaderFooterKind {
    Header,
    Footer,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct HeaderFooterSection {
    pub kind: HeaderFooterKind,
    pub start_page: u32,
    pub blocks: Vec<Block>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ImageResource {
    pub id: String,
    pub sha256_hex: String,
    pub media_type: String,
    #[serde(skip_serializing)]
    pub bytes: Vec<u8>,
    pub pixel_width: u32,
    pub pixel_height: u32,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct DocumentStats {
    pub paragraphs: usize,
    pub tables: usize,
    pub nested_tables: usize,
    pub table_rows: usize,
    pub table_cells: usize,
    pub merged_cells: usize,
    pub images: usize,
    pub headers: usize,
    pub footers: usize,
    pub page_breaks: usize,
    pub hyperlinks: usize,
    pub unsupported_elements: usize,
    pub char_count: usize,
    pub utf16_unit_count: usize,
}

/// Format-independent Intermediate Document Model (IR).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
pub struct Document {
    pub metadata: DocumentMetadata,
    pub page_layout: PageLayout,
    pub styles: Vec<StyleDefinition>,
    pub headers: Vec<HeaderFooterSection>,
    pub footers: Vec<HeaderFooterSection>,
    pub body: Vec<Block>,
    pub resources: Vec<ImageResource>,
}

impl Document {
    pub fn find_resource(&self, id: &str) -> Option<&ImageResource> {
        self.resources.iter().find(|r| r.id == id)
    }

    pub fn add_resource_dedup(&mut self, resource: ImageResource) -> String {
        if let Some(existing) = self
            .resources
            .iter()
            .find(|r| r.sha256_hex == resource.sha256_hex)
        {
            return existing.id.clone();
        }
        let id = resource.id.clone();
        self.resources.push(resource);
        id
    }

    /// Deterministic plain-text projection of all visible body blocks (including table cell text).
    pub fn plain_text(&self) -> String {
        let mut lines = Vec::new();
        collect_blocks_text(&self.body, &mut lines);
        lines.join("\n")
    }

    /// Deterministic plain-text projection including headers, body, and footers.
    pub fn full_plain_text(&self) -> String {
        let mut lines = Vec::new();
        for h in &self.headers {
            collect_blocks_text(&h.blocks, &mut lines);
        }
        collect_blocks_text(&self.body, &mut lines);
        for f in &self.footers {
            collect_blocks_text(&f.blocks, &mut lines);
        }
        lines.join("\n")
    }

    pub fn stats(&self) -> DocumentStats {
        let mut stats = DocumentStats {
            headers: self.headers.len(),
            footers: self.footers.len(),
            ..Default::default()
        };
        for h in &self.headers {
            collect_blocks_stats(&h.blocks, 0, &mut stats);
        }
        collect_blocks_stats(&self.body, 0, &mut stats);
        for f in &self.footers {
            collect_blocks_stats(&f.blocks, 0, &mut stats);
        }
        let full = self.full_plain_text();
        stats.char_count = full.chars().count();
        stats.utf16_unit_count = full.encode_utf16().count();
        stats
    }
}

fn collect_blocks_text(blocks: &[Block], out: &mut Vec<String>) {
    for block in blocks {
        match block {
            Block::Paragraph(p) => out.push(p.plain_text()),
            Block::Table(t) => {
                for row in &t.rows {
                    for cell in &row.cells {
                        collect_blocks_text(&cell.blocks, out);
                    }
                }
            }
            Block::PageBreak | Block::SectionBreak(_) => {}
            Block::Unsupported(u) => {
                if let Some(t) = &u.fallback_text
                    && !t.is_empty()
                {
                    out.push(t.clone());
                }
            }
        }
    }
}

fn collect_blocks_stats(blocks: &[Block], table_depth: usize, stats: &mut DocumentStats) {
    for block in blocks {
        match block {
            Block::Paragraph(p) => {
                stats.paragraphs += 1;
                for inline in &p.inlines {
                    match inline {
                        Inline::Image(_) => stats.images += 1,
                        Inline::Hyperlink(_) => stats.hyperlinks += 1,
                        Inline::Unsupported(_) => stats.unsupported_elements += 1,
                        _ => {}
                    }
                }
            }
            Block::Table(t) => {
                stats.tables += 1;
                if table_depth > 0 {
                    stats.nested_tables += 1;
                }
                stats.table_rows += t.rows.len();
                for row in &t.rows {
                    stats.table_cells += row.cells.len();
                    for cell in &row.cells {
                        if cell.row_span > 1 || cell.col_span > 1 {
                            stats.merged_cells += 1;
                        }
                        collect_blocks_stats(&cell.blocks, table_depth + 1, stats);
                    }
                }
            }
            Block::PageBreak => stats.page_breaks += 1,
            Block::SectionBreak(_) => stats.page_breaks += 1,
            Block::Unsupported(_) => stats.unsupported_elements += 1,
        }
    }
}
