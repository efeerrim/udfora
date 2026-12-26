//! Builds one output table from a block of sheet rows and columns.

use std::collections::{BTreeMap, HashMap, HashSet};

use udfora_document::{
    Block, BorderEdge, CellBorders, Color, ColumnWidth, Inline, Paragraph, ParagraphStyle, Table,
    TableCell, TableRow, TextAlignment, TextStyle, VerticalAlign,
};

use super::display::{Display, Kind};
use super::drawing::{Content, Floating};
use super::findings::{self, Report};
use super::refs::Range;
use super::sheet::Sheet;
use super::styles::{CellStyle, Horizontal, Styles};

/// UYAP keeps 3 pt left and 2 pt right of the text in every cell.
pub(super) const CELL_INSET_PT: f64 = 5.0;
const INDENT_PT: f64 = 6.75;
const MIN_FONT_PT: f64 = 6.0;

pub(super) type Objects = HashMap<(u32, u32), Vec<Floating>>;

/// The part of the sheet that one table shows.
#[derive(Clone, Copy)]
pub(super) struct Grid<'g> {
    pub rows: &'g [u32],
    pub columns: &'g [u32],
    /// Final column widths in points, `scale` included.
    pub widths: &'g [f64],
    pub scale: f64,
    pub title_rows: &'g [u32],
}

/// A rectangle of the grid that becomes one cell. Indexes are positions in the grid.
#[derive(Clone, Copy)]
struct Region {
    top: usize,
    left: usize,
    bottom: usize,
    right: usize,
    /// Sheet cell whose content is shown.
    source: (u32, u32),
    /// Sheet cell whose style applies; differs from `source` when a merge starts hidden.
    styled_by: (u32, u32),
    merged: bool,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Side {
    Top,
    Right,
    Bottom,
    Left,
}

impl Side {
    fn of(self, borders: &CellBorders) -> Option<BorderEdge> {
        match self {
            Self::Top => borders.top,
            Self::Right => borders.right,
            Self::Bottom => borders.bottom,
            Self::Left => borders.left,
        }
    }

    fn opposite(self) -> Self {
        match self {
            Self::Top => Self::Bottom,
            Self::Right => Self::Left,
            Self::Bottom => Self::Top,
            Self::Left => Self::Right,
        }
    }
}

pub(super) struct TableBuilder<'a, 'r, 'd> {
    pub sheet: &'a Sheet,
    pub styles: &'a Styles,
    pub displays: &'a BTreeMap<(u32, u32), Display>,
    /// Merged ranges that show text or lines.
    pub merges: &'a [Range],
    /// Cells whose content has reached the output.
    pub placed: &'r mut HashSet<(u32, u32)>,
    pub report: &'r mut Report<'d>,
}

impl TableBuilder<'_, '_, '_> {
    /// Takes the objects it can place out of `objects`.
    pub fn build(&mut self, grid: Grid<'_>, objects: &mut Objects) -> Table {
        let mut rows: Vec<TableRow> = grid
            .rows
            .iter()
            .map(|row| TableRow {
                name: None,
                is_header: grid.title_rows.contains(row),
                height_pt: self.sheet.fixed_heights.get(row).map(|h| h * grid.scale),
                cells: Vec::new(),
            })
            .collect();
        for region in self.regions(grid) {
            let inside = objects.remove(&region.source).unwrap_or_default();
            let (cell, height) = self.build_cell(region, grid, inside);
            let row = &mut rows[region.top];
            // A fixed height that the text would exceed could cut the text off.
            if region.top == region.bottom && row.height_pt.is_some_and(|h| h < height) {
                row.height_pt = None;
            }
            row.cells.push(cell);
        }
        Table {
            name: None,
            column_count: grid.columns.len(),
            column_widths: grid
                .widths
                .iter()
                .map(|w| ColumnWidth::Points(*w))
                .collect(),
            default_borders: CellBorders::none(),
            default_padding: Default::default(),
            rows,
        }
    }

    /// Covers the whole grid with regions, ordered by row and column.
    fn regions(&self, grid: Grid<'_>) -> Vec<Region> {
        let Grid { rows, columns, .. } = grid;
        let mut taken = vec![false; rows.len() * columns.len()];
        let index = |row: usize, col: usize| row * columns.len() + col;
        let mut regions = Vec::new();
        for merge in self.merges {
            let top = rows.partition_point(|r| *r < merge.top);
            let bottom = rows.partition_point(|r| *r <= merge.bottom);
            let left = columns.partition_point(|c| *c < merge.left);
            let right = columns.partition_point(|c| *c <= merge.right);
            if top >= bottom || left >= right {
                continue;
            }
            for row in top..bottom {
                taken[index(row, left)..=index(row, right - 1)].fill(true);
            }
            regions.push(Region {
                top,
                left,
                bottom: bottom - 1,
                right: right - 1,
                source: self
                    .sheet
                    .first_visible(merge)
                    .unwrap_or((merge.top, merge.left)),
                styled_by: (merge.top, merge.left),
                merged: true,
            });
        }

        // A displayed label can extend into a blank neighbour in Excel. Only
        // actual merge ranges may consume that neighbour in the editable table.
        for (r, &row) in rows.iter().enumerate() {
            for (c, &col) in columns.iter().enumerate() {
                if !taken[index(r, c)] {
                    regions.push(Region {
                        top: r,
                        left: c,
                        bottom: r,
                        right: c,
                        source: (row, col),
                        styled_by: (row, col),
                        merged: false,
                    });
                }
            }
        }
        regions.sort_unstable_by_key(|r| (r.top, r.left));
        regions
    }

    /// Returns the cell and the height its text needs.
    fn build_cell(
        &mut self,
        region: Region,
        grid: Grid<'_>,
        objects: Vec<Floating>,
    ) -> (TableCell, f64) {
        let borders = self.borders(region, grid);
        let width: f64 = grid.widths[region.left..=region.right].iter().sum();
        // Later parts of a merged range that a page break cuts have no content of their own.
        let (row, col) = region.source;
        let shows_content = grid.rows[region.top..=region.bottom].contains(&row)
            && grid.columns[region.left..=region.right].contains(&col);
        let display = self.displays.get(&region.source).filter(|_| shows_content);
        let style = self.style_at(region.styled_by).clone();

        let text_style = scaled(&style.font.style, grid.scale);
        let mut height = text_style.font_size_pt.unwrap_or_default() * 1.25;
        let mut inlines = Vec::new();
        if let Some(display) = display {
            self.placed.insert(region.source);
            let line_breaks = display
                .inlines
                .iter()
                .filter(|i| matches!(i, Inline::LineBreak))
                .count();
            let text_width = (width - CELL_INSET_PT).max(1.0);
            let wrapped_lines = (display.width_pt * grid.scale / text_width).ceil();
            // A review-only placeholder for an uncached formula is not a label
            // in the source workbook and will never be printed by Calc.
            if wrapped_lines > 1.0
                && display.kind == Kind::Text
                && !style.alignment.wrap
                && !matches!(display.inlines.as_slice(), [Inline::Unsupported(_)])
            {
                self.report
                    .note_cell(&findings::TEXT_MAY_WRAP, region.source);
            }
            height *= wrapped_lines.max(1.0) + line_breaks as f64;
            inlines = display
                .inlines
                .iter()
                .map(|i| scaled_inline(i, grid.scale))
                .collect();
            self.note_appearance(&style, region.styled_by);
        } else if style.diagonal_border {
            self.report
                .note_cell(&findings::DIAGONAL_BORDER, region.styled_by);
        }

        let alignment = alignment_of(&style, display.map_or(Kind::Text, |d| d.kind));
        let indent = f64::from(style.alignment.indent) * INDENT_PT * grid.scale;
        let indent = Some(indent.min(width / 2.0)).filter(|i| *i > 0.0);
        let from_right = alignment == TextAlignment::Right;
        let mut blocks = Vec::new();
        if display.is_some() || objects.is_empty() {
            blocks.push(Block::Paragraph(Paragraph {
                style: ParagraphStyle {
                    alignment: Some(alignment),
                    left_indent_pt: indent.filter(|_| !from_right),
                    right_indent_pt: indent.filter(|_| from_right),
                    ..ParagraphStyle::default()
                },
                default_text_style: text_style,
                inlines,
                ..Paragraph::default()
            }));
        }
        for object in objects {
            blocks.extend(object_blocks(object, 0.0, grid.scale));
        }

        let mut cell = TableCell::new(region.top, region.left, blocks);
        cell.row_span = region.bottom - region.top + 1;
        cell.col_span = region.right - region.left + 1;
        cell.borders = borders;
        cell.vertical_align = style.alignment.vertical.unwrap_or(VerticalAlign::Bottom);
        cell.background = style.fill;
        (cell, height)
    }

    fn note_appearance(&mut self, style: &CellStyle, position: (u32, u32)) {
        let alignment = style.alignment;
        for (applies, finding) in [
            (alignment.rotated, &findings::ROTATED_TEXT),
            (alignment.shrink, &findings::SHRUNK_TEXT),
            (
                alignment.horizontal == Horizontal::Fill,
                &findings::REPEATED_FILL_TEXT,
            ),
            (
                alignment.horizontal == Horizontal::CenterContinuous,
                &findings::CENTER_ACROSS_SELECTION,
            ),
            (style.diagonal_border, &findings::DIAGONAL_BORDER),
        ] {
            if applies {
                self.report.note_cell(finding, position);
            }
        }
    }

    fn style_at(&self, position: (u32, u32)) -> &CellStyle {
        self.sheet.style_at(position, self.styles)
    }

    /// The line between two neighbouring cells; either of them can define it.
    fn seam(
        &self,
        own: (u32, u32),
        neighbour: Option<(u32, u32)>,
        side: Side,
    ) -> Option<BorderEdge> {
        let mine = side.of(&self.style_at(own).borders);
        let other = neighbour.and_then(|n| side.opposite().of(&self.style_at(n).borders));
        match (mine, other) {
            (Some(a), Some(b)) if b.width_pt > a.width_pt => Some(b),
            (Some(a), _) => Some(a),
            (None, b) => b,
        }
    }

    fn borders(&mut self, region: Region, grid: Grid<'_>) -> CellBorders {
        let missing_edge = if self.sheet.print.gridlines {
            BorderEdge::single(0.5, Color::rgb(166, 166, 166))
        } else {
            BorderEdge::default()
        };
        let cell = |r: usize, c: usize| (grid.rows[r], grid.columns[c]);
        let mut partial = false;
        let mut outline = |side: Side| {
            let steps = match side {
                Side::Top | Side::Bottom => region.left..=region.right,
                Side::Left | Side::Right => region.top..=region.bottom,
            };
            let edges: Vec<Option<BorderEdge>> = steps
                .map(|step| {
                    let (r, c) = match side {
                        Side::Top => (region.top, step),
                        Side::Bottom => (region.bottom, step),
                        Side::Left => (step, region.left),
                        Side::Right => (step, region.right),
                    };
                    let neighbour = match side {
                        Side::Top => r.checked_sub(1).map(|r| cell(r, c)),
                        Side::Bottom => (r + 1 < grid.rows.len()).then(|| cell(r + 1, c)),
                        Side::Left => c.checked_sub(1).map(|c| cell(r, c)),
                        Side::Right => (c + 1 < grid.columns.len()).then(|| cell(r, c + 1)),
                    };
                    self.seam(cell(r, c), neighbour, side)
                })
                .collect();
            let strongest = edges
                .iter()
                .flatten()
                .copied()
                .reduce(|a, b| if b.width_pt > a.width_pt { b } else { a });
            partial |= strongest.is_some() && edges.iter().any(Option::is_none);
            Some(strongest.unwrap_or(missing_edge))
        };
        let borders = CellBorders {
            top: outline(Side::Top),
            right: outline(Side::Right),
            bottom: outline(Side::Bottom),
            left: outline(Side::Left),
        };
        if partial && region.merged {
            self.report
                .note_cell(&findings::PARTIAL_MERGE_BORDER, region.styled_by);
        }
        borders
    }
}

fn alignment_of(style: &CellStyle, kind: Kind) -> TextAlignment {
    match (style.alignment.horizontal, kind) {
        (Horizontal::General, Kind::Number) | (Horizontal::Right, _) => TextAlignment::Right,
        (Horizontal::General, Kind::Centered)
        | (Horizontal::Center | Horizontal::CenterContinuous, _) => TextAlignment::Center,
        (Horizontal::Justify, _) => TextAlignment::Justify,
        _ => TextAlignment::Left,
    }
}

fn scaled(style: &TextStyle, scale: f64) -> TextStyle {
    let size = style.font_size_pt.unwrap_or(11.0);
    // Half points, and never so small that printed text becomes unreadable.
    let target = ((size * scale * 2.0).round() / 2.0).max(size.min(MIN_FONT_PT));
    TextStyle {
        font_size_pt: Some(target),
        ..style.clone()
    }
}

fn scaled_inline(inline: &Inline, scale: f64) -> Inline {
    let resize = |style: &mut TextStyle| {
        if style.font_size_pt.is_some() {
            *style = scaled(style, scale);
        }
    };
    let mut inline = inline.clone();
    match &mut inline {
        Inline::TextRun(run) => resize(&mut run.style),
        Inline::Hyperlink(link) => link.runs.iter_mut().for_each(|r| resize(&mut r.style)),
        _ => {}
    }
    inline
}

/// Blocks for an object that starts `left_pt` from the edge of its page or cell.
pub(super) fn object_blocks(object: Floating, left_pt: f64, scale: f64) -> Vec<Block> {
    let indent = Some(left_pt + object.inset_pt * scale).filter(|i| *i >= 1.0);
    match object.content {
        Content::Picture(mut picture) => {
            picture.width_pt = (picture.width_pt * scale).max(1.0);
            picture.height_pt = (picture.height_pt * scale).max(1.0);
            vec![Block::Paragraph(Paragraph {
                style: ParagraphStyle {
                    left_indent_pt: indent,
                    ..ParagraphStyle::default()
                },
                inlines: vec![Inline::Image(picture)],
                ..Paragraph::default()
            })]
        }
        Content::Text(paragraphs) => paragraphs
            .into_iter()
            .map(|mut paragraph| {
                paragraph.style.left_indent_pt = indent;
                Block::Paragraph(paragraph)
            })
            .collect(),
        Content::Missing(element) => vec![Block::Unsupported(element)],
    }
}
