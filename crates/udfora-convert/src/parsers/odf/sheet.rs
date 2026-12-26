//! Spreadsheets: every visible sheet becomes a heading and one table per print range.

use std::rc::Rc;

use udfora_document::{
    Block, CellBorders, ColumnWidth, Inline, PageLayout, Paragraph, ParagraphStyle, Table,
    TableCell, TableRow, TextAlignment, TextRun, TextStyle, VerticalAlign,
};

use super::pages::is_blank;
use super::styles::{Family, Resolved, Scope};
use super::table::{Grid, column_nodes, complete_grid, limit, repeat, row_nodes, styled_cell};
use super::xml::{
    LOEXT, Ns, OFFICE, STYLE, TABLE, XNode, attr, attr_is, elements, has_text, kind, percent,
};
use super::{Ctx, Parser, Place, notes};
use crate::error::Result;

const DEFAULT_FONT_SIZE_PT: f64 = 10.0;
const DEFAULT_COLUMN_WIDTH_PT: f64 = 64.0;
const MIN_FONT_SIZE_PT: f64 = 4.0;
/// A narrower column cannot show two small characters between the cell margins.
const MIN_READABLE_COLUMN_PT: f64 = 14.0;
/// Longer empty stretches only push content apart and are shortened to one row or column.
const MAX_EMPTY_ROWS: usize = 20;
const MAX_EMPTY_COLUMNS: usize = 8;
/// Borders repeated over more empty cells than this are formatting, not a form to fill in.
const MAX_BORDERED_ROWS: usize = 100;
const MAX_BORDERED_COLUMNS: usize = 64;

/// Half-open interval of row or column positions in the source sheet.
type Span = (usize, usize);

struct ColumnRun<'a> {
    span: Span,
    style: Rc<Resolved>,
    hidden: bool,
    default_cell: Option<&'a str>,
}

struct RowRun<'a> {
    node: XNode<'a>,
    span: Span,
    is_header: bool,
    hidden: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct PrintRange {
    rows: Span,
    columns: Span,
}

/// Which rows and columns show something.
#[derive(Default)]
struct Usage {
    rows: Vec<Span>,
    columns: Vec<Span>,
}

/// Source positions that appear in the output, in order.
#[derive(Default)]
struct Axis {
    slots: Vec<usize>,
    collapsed: usize,
    hidden: usize,
}

impl Axis {
    /// Output positions that belong to a source interval.
    fn map(&self, (start, end): Span) -> Span {
        (
            self.slots.partition_point(|s| *s < start),
            self.slots.partition_point(|s| *s < end),
        )
    }
}

struct Placed {
    cell: TableCell,
    /// Text that runs over empty neighbours on screen instead of wrapping.
    overflows: bool,
}

struct SheetScale {
    stated: Option<f64>,
    fit_width: bool,
}

impl<'a> Parser<'a> {
    pub(super) fn spreadsheet(&mut self, body: XNode<'a>) -> Result<()> {
        let mut sheets = Vec::new();
        let mut unprinted = Vec::new();
        for (index, node) in elements(body)
            .filter(|n| kind(*n) == (Ns::Table, "table"))
            .enumerate()
        {
            let style =
                self.styles
                    .resolve(Scope::Body, Family::Table, attr(node, TABLE, "style-name"));
            self.location = format!("sheet[{index}]");
            if style.not_displayed {
                self.note(&notes::SHEETS_HIDDEN);
            } else if attr_is(node, TABLE, "print", "false") {
                unprinted.push((index, node, style));
            } else {
                sheets.push((index, node, style));
            }
        }
        if sheets.is_empty() {
            sheets = unprinted;
        } else {
            self.note_many(&notes::SHEETS_NOT_PRINTED, unprinted.len());
        }

        let mut blocks: Vec<Block> = Vec::new();
        let mut previous_layout: Option<PageLayout> = None;
        for (index, node, style) in sheets {
            self.location = format!("sheet[{index}]");
            let master = style
                .master_page
                .clone()
                .filter(|name| self.styles.master_page(name).is_some())
                .or_else(|| self.styles.default_master_page().map(ToString::to_string));
            let layout = master
                .as_deref()
                .map(|name| self.master_layout(name))
                .unwrap_or_default();
            let scale = self.sheet_scale(master.as_deref());
            let mut content = self.sheet(node, &layout, &scale)?;
            if content.is_empty() {
                self.note(&notes::SHEET_EMPTY);
                continue;
            }
            if let Some(master) = &master {
                self.use_master(master);
            }
            match previous_layout.replace(layout.clone()) {
                None => {}
                Some(previous) if previous == layout => blocks.push(Block::PageBreak),
                Some(_) => blocks.push(Block::SectionBreak(layout)),
            }
            if let Some(name) = attr(node, TABLE, "name").filter(|n| !n.trim().is_empty()) {
                self.spend_text(name.len())?;
                blocks.push(sheet_heading(name));
            }
            blocks.append(&mut content);
        }

        self.location = super::STYLES.to_string();
        let leftovers = self.page_furniture(&mut blocks)?;
        self.append_notes(&mut blocks);
        blocks.extend(leftovers);
        self.doc.body = blocks;
        Ok(())
    }

    fn sheet_scale(&self, master: Option<&str>) -> SheetScale {
        let props = master.and_then(|name| self.page_properties(name));
        let value =
            |name: &str| props.and_then(|p| attr(p, STYLE, name).or_else(|| attr(p, LOEXT, name)));
        SheetScale {
            stated: value("scale-to")
                .and_then(percent)
                .filter(|v| (0.1..=4.0).contains(v)),
            fit_width: ["scale-to-X", "scale-to-pages"]
                .iter()
                .filter_map(|name| value(name))
                .any(|v| v.parse::<u32>().is_ok_and(|pages| pages > 0)),
        }
    }

    fn sheet(
        &mut self,
        node: XNode<'a>,
        layout: &PageLayout,
        scale: &SheetScale,
    ) -> Result<Vec<Block>> {
        let columns = self.column_runs(node);
        let rows = self.row_runs(node);
        let printed = attr(node, TABLE, "print-ranges").and_then(parse_print_ranges);
        let (usage, content_outside) = self.usage(&rows, &columns, printed.as_deref());
        if content_outside {
            self.note(&notes::OUTSIDE_PRINT_RANGE);
        }
        if elements(node).any(|n| n.tag_name().name() == "conditional-formats") {
            self.note(&notes::CONDITIONAL_FORMAT);
        }

        let everything = PrintRange {
            rows: (0, usize::MAX),
            columns: (0, usize::MAX),
        };
        let mut out = Vec::new();
        let mut floating = Vec::new();
        for range in printed.unwrap_or_else(|| vec![everything]) {
            let row_axis = axis(
                rows.iter().map(|r| (r.span, r.hidden)),
                &usage.rows,
                range.rows,
                MAX_EMPTY_ROWS,
                self.limits.max_table_cells,
            )?;
            let column_axis = axis(
                columns.iter().map(|c| (c.span, c.hidden)),
                &usage.columns,
                range.columns,
                MAX_EMPTY_COLUMNS,
                self.limits.max_table_columns,
            )?;
            self.note_many(&notes::ROWS_HIDDEN, row_axis.hidden);
            self.note_many(&notes::COLUMNS_HIDDEN, column_axis.hidden);
            self.note_many(
                &notes::EMPTY_AREA_COLLAPSED,
                row_axis.collapsed + column_axis.collapsed,
            );
            let (height, width) = (row_axis.slots.len(), column_axis.slots.len());
            if height == 0 || width == 0 {
                continue;
            }
            if height.saturating_mul(width) > self.limits.max_table_cells {
                return Err(limit(format!(
                    "sheet range {height}x{width} exceeds {} cells",
                    self.limits.max_table_cells
                )));
            }
            let widths = column_widths(&columns, &column_axis);
            let mut table =
                self.sheet_table(&rows, &columns, &row_axis, &column_axis, &mut floating)?;
            self.fit_to_page(&mut table, &widths, layout, scale);
            if !out.is_empty() {
                out.push(Block::PageBreak);
            }
            out.push(Block::Table(table));
        }

        for shapes in elements(node).filter(|n| kind(*n) == (Ns::Table, "shapes")) {
            for shape in elements(shapes) {
                self.floating_object(shape, &mut floating)?;
            }
        }
        out.append(&mut floating);
        Ok(out)
    }

    fn floating_object(&mut self, node: XNode<'a>, out: &mut Vec<Block>) -> Result<()> {
        self.note(&notes::FLOATING_MOVED);
        self.block_drawing(node, &Ctx::sheet(None), out)
    }

    fn column_runs(&self, table: XNode<'a>) -> Vec<ColumnRun<'a>> {
        let mut position = 0usize;
        column_nodes(table)
            .into_iter()
            .map(|node| {
                let start = position;
                position = position.saturating_add(repeat(node, "number-columns-repeated"));
                ColumnRun {
                    span: (start, position),
                    style: self.styles.resolve(
                        Scope::Body,
                        Family::TableColumn,
                        attr(node, TABLE, "style-name"),
                    ),
                    hidden: is_collapsed(node),
                    default_cell: attr(node, TABLE, "default-cell-style-name"),
                }
            })
            .collect()
    }

    fn row_runs(&mut self, table: XNode<'a>) -> Vec<RowRun<'a>> {
        let mut position = 0usize;
        let mut manual_breaks = 0usize;
        let mut rows = Vec::new();
        for (node, is_header) in row_nodes(table) {
            let start = position;
            position = position.saturating_add(repeat(node, "number-rows-repeated"));
            if start > 0 && self.row_style(node).break_before {
                manual_breaks += 1;
            }
            rows.push(RowRun {
                node,
                span: (start, position),
                is_header,
                hidden: is_collapsed(node),
            });
        }
        self.note_many(&notes::MANUAL_BREAKS_DROPPED, manual_breaks);
        rows
    }

    fn row_style(&self, row: XNode<'a>) -> Rc<Resolved> {
        self.styles.resolve(
            Scope::Body,
            Family::TableRow,
            attr(row, TABLE, "style-name"),
        )
    }

    /// Cells fall back to the default cell style of their row, then of their column.
    fn cell_style(
        &self,
        cell: XNode<'a>,
        row: XNode<'a>,
        columns: &[ColumnRun<'a>],
        column: usize,
    ) -> Rc<Resolved> {
        let name = attr(cell, TABLE, "style-name")
            .or_else(|| attr(row, TABLE, "default-cell-style-name"))
            .or_else(|| column_at(columns, column).and_then(|c| c.default_cell));
        self.styles.resolve(Scope::Body, Family::TableCell, name)
    }

    fn usage(
        &self,
        rows: &[RowRun<'a>],
        columns: &[ColumnRun<'a>],
        printed: Option<&[PrintRange]>,
    ) -> (Usage, bool) {
        let mut usage = Usage::default();
        let mut content_outside = false;
        for row in rows {
            for (cell, span, covered) in cell_runs(row.node) {
                if covered {
                    continue;
                }
                let has_content = shows_content(cell);
                let bordered = !has_content
                    && row.span.1 - row.span.0 <= MAX_BORDERED_ROWS
                    && span.1 - span.0 <= MAX_BORDERED_COLUMNS
                    && self
                        .cell_style(cell, row.node, columns, span.0)
                        .borders
                        .any_visible();
                if !has_content && !bordered {
                    continue;
                }
                // Whole rows or columns are sometimes merged at once. Only the part next to other
                // content matters then, not the million empty positions behind it.
                let merge_tail = |name: &str, most: usize| {
                    Some(repeat(cell, name) - 1)
                        .filter(|extra| *extra <= most)
                        .unwrap_or(0)
                };
                let extra_rows = merge_tail("number-rows-spanned", MAX_BORDERED_ROWS);
                let extra_columns = merge_tail("number-columns-spanned", MAX_BORDERED_COLUMNS);
                usage
                    .rows
                    .push((row.span.0, row.span.1.saturating_add(extra_rows)));
                usage
                    .columns
                    .push((span.0, span.1.saturating_add(extra_columns)));
                content_outside |= has_content
                    && printed.is_some_and(|ranges| {
                        !ranges
                            .iter()
                            .any(|r| overlaps(r.rows, row.span) && overlaps(r.columns, span))
                    });
            }
        }
        usage.rows = merged(usage.rows);
        usage.columns = merged(usage.columns);
        (usage, content_outside)
    }

    fn sheet_table(
        &mut self,
        rows: &[RowRun<'a>],
        columns: &[ColumnRun<'a>],
        row_axis: &Axis,
        column_axis: &Axis,
        floating: &mut Vec<Block>,
    ) -> Result<Table> {
        let mut placed: Vec<Vec<Placed>> = Vec::new();
        placed.resize_with(row_axis.slots.len(), Vec::new);
        let mut out_rows = vec![
            TableRow {
                name: None,
                is_header: false,
                height_pt: None,
                cells: Vec::new(),
            };
            row_axis.slots.len()
        ];

        for row in rows {
            let visible_rows = row_axis.map(row.span);
            let style = self.row_style(row.node);
            for out_row in &mut out_rows[visible_rows.0..visible_rows.1] {
                out_row.is_header = row.is_header;
                out_row.height_pt = style.height_pt.filter(|_| !style.optimal_height);
            }
            for (node, span, covered) in cell_runs(row.node) {
                let visible_columns = column_axis.map(span);
                if covered {
                    let on_page = !is_nothing(visible_rows) && !is_nothing(visible_columns);
                    if on_page && has_text(node) {
                        self.note(&notes::COVERED_TEXT_OMITTED);
                    }
                    continue;
                }
                let row_span = repeat(node, "number-rows-spanned");
                let column_span = repeat(node, "number-columns-spanned");
                let is_merged = row_span > 1 || column_span > 1;
                if !is_merged && (is_nothing(visible_rows) || is_nothing(visible_columns)) {
                    continue;
                }
                let style = self.cell_style(node, row.node, columns, span.0);
                if is_merged {
                    let areas = merged_areas(
                        (row.span, row_span, row_axis),
                        (span, column_span, column_axis),
                    );
                    if areas.is_empty() {
                        continue;
                    }
                    let (cell, _) = self.sheet_cell(node, &style, floating)?;
                    let copy_cost = cell_text_len(&cell);
                    for (area_rows, area_columns) in areas {
                        self.spend_text(copy_cost)?;
                        placed[area_rows.0].push(Placed {
                            cell: TableCell {
                                grid_row: area_rows.0,
                                grid_col: area_columns.0,
                                row_span: area_rows.1 - area_rows.0,
                                col_span: area_columns.1 - area_columns.0,
                                ..cell.clone()
                            },
                            overflows: false,
                        });
                    }
                    continue;
                }
                if !shows_content(node) && !style.borders.any_visible() {
                    continue;
                }
                let (cell, overflows) = self.sheet_cell(node, &style, floating)?;
                let copy_cost = cell_text_len(&cell);
                for (grid_row, cells) in placed
                    .iter_mut()
                    .enumerate()
                    .take(visible_rows.1)
                    .skip(visible_rows.0)
                {
                    for grid_col in visible_columns.0..visible_columns.1 {
                        self.spend_text(copy_cost)?;
                        cells.push(Placed {
                            cell: TableCell {
                                grid_row,
                                grid_col,
                                ..cell.clone()
                            },
                            overflows,
                        });
                    }
                }
            }
        }

        if spread_overflowing_text(&mut placed, &column_widths(columns, column_axis)) {
            self.note(&notes::OVERFLOW_AS_SPAN);
        }
        for (row, cells) in out_rows.iter_mut().zip(placed) {
            row.cells = without_overlaps(cells);
        }
        Ok(Table {
            name: None,
            column_count: column_axis.slots.len(),
            column_widths: Vec::new(),
            default_borders: CellBorders::none(),
            default_padding: Default::default(),
            rows: out_rows,
        })
    }

    /// Applies the scale of the page style and shrinks tables that would leave the page.
    fn fit_to_page(
        &mut self,
        table: &mut Table,
        widths: &[f64],
        layout: &PageLayout,
        scale: &SheetScale,
    ) {
        let total: f64 = widths.iter().sum();
        let fitting = layout.printable_width_pt() / total.max(1.0);
        let wanted = match scale.stated {
            Some(stated) => stated,
            None if scale.fit_width => fitting.min(1.0),
            None => 1.0,
        };
        let factor = wanted.min(fitting);
        if factor < wanted - 0.001 {
            self.note(&notes::SHEET_SCALED);
        }
        let unreadable = table.rows.iter().flat_map(|r| &r.cells).any(|cell| {
            let width: f64 = widths[cell.grid_col..cell.grid_col + cell.col_span]
                .iter()
                .sum();
            width >= MIN_READABLE_COLUMN_PT
                && width * factor < MIN_READABLE_COLUMN_PT
                && !is_blank(&cell.blocks)
        });
        if unreadable {
            self.note(&notes::SHEET_TOO_WIDE);
        }

        for row in &mut table.rows {
            row.height_pt = row.height_pt.map(|h| h * factor);
            for cell in &mut row.cells {
                scale_blocks(&mut cell.blocks, factor);
            }
        }
        table.column_widths = widths
            .iter()
            .map(|w| ColumnWidth::Points(w * factor))
            .collect();
        let filler = TextStyle {
            font_size_pt: Some((DEFAULT_FONT_SIZE_PT * factor).max(MIN_FONT_SIZE_PT)),
            ..TextStyle::default()
        };
        complete_grid(&mut table.rows, table.column_count, &filler);
    }

    fn sheet_cell(
        &mut self,
        node: XNode<'a>,
        style: &Rc<Resolved>,
        floating: &mut Vec<Block>,
    ) -> Result<(TableCell, bool)> {
        if style.cell_effect {
            self.note(&notes::CELL_EFFECT_DROPPED);
        }
        if style.conditional {
            self.note(&notes::CONDITIONAL_FORMAT);
        }
        let ctx = Ctx::sheet(Some(Rc::clone(style)));
        let mut blocks = Vec::new();
        for content in elements(node) {
            if matches!(kind(content), (Ns::Draw | Ns::Dr3d, _)) {
                self.floating_object(content, floating)?;
            } else {
                self.block(content, &ctx, &mut blocks)?;
            }
        }
        if blocks.is_empty()
            && let Some(value) = stored_value(node)
        {
            self.note(&notes::DISPLAY_TEXT_MISSING);
            self.spend_text(value.len())?;
            blocks.push(Block::Paragraph(Paragraph {
                default_text_style: style.text.style.clone(),
                style: style.paragraph.clone(),
                ..Paragraph::from_text(value)
            }));
        }

        if attr(node, TABLE, "formula").is_some()
            && is_blank(&blocks)
            && attr(node, OFFICE, "string-value") != Some("")
        {
            self.note(&notes::FORMULA_WITHOUT_VALUE);
            blocks.push(Block::Unsupported(udfora_document::UnsupportedElement {
                source_tag: "table:formula".into(),
                reason: "missing stored formula result".into(),
                fallback_text: None,
            }));
        }
        let by_type = match attr(node, OFFICE, "value-type") {
            Some("float" | "percentage" | "currency" | "date" | "time") => TextAlignment::Right,
            Some("boolean") => TextAlignment::Center,
            _ => TextAlignment::Left,
        };
        let mut left_aligned = false;
        for block in &mut blocks {
            if let Block::Paragraph(p) = block {
                if style.align_by_value_type {
                    p.style.alignment = Some(by_type);
                }
                let alignment = *p.style.alignment.get_or_insert(by_type);
                left_aligned = alignment == TextAlignment::Left;
            }
        }
        let overflows = left_aligned
            && by_type == TextAlignment::Left
            && blocks.len() == 1
            && !style.wraps
            && !style.borders.any_visible();
        Ok((styled_cell(style, blocks, VerticalAlign::Bottom), overflows))
    }
}

impl Ctx {
    fn sheet(cell: Option<Rc<Resolved>>) -> Self {
        Self {
            scope: Scope::Body,
            place: Place::Body,
            table_depth: 1,
            cell,
        }
    }
}

fn is_nothing(span: Span) -> bool {
    span.0 >= span.1
}

fn is_collapsed(node: XNode<'_>) -> bool {
    matches!(attr(node, TABLE, "visibility"), Some("collapse" | "filter"))
}

fn column_at<'c, 'a>(columns: &'c [ColumnRun<'a>], column: usize) -> Option<&'c ColumnRun<'a>> {
    columns.get(columns.partition_point(|c| c.span.1 <= column))
}

fn column_widths(columns: &[ColumnRun<'_>], axis: &Axis) -> Vec<f64> {
    axis.slots
        .iter()
        .map(|slot| {
            column_at(columns, *slot)
                .and_then(|c| c.style.width_pt)
                .unwrap_or(DEFAULT_COLUMN_WIDTH_PT)
        })
        .collect()
}

/// Cells of a row with the source columns they repeat over.
fn cell_runs<'a>(row: XNode<'a>) -> impl Iterator<Item = (XNode<'a>, Span, bool)> {
    let mut position = 0usize;
    elements(row).filter_map(move |node| {
        let covered = match kind(node) {
            (Ns::Table, "table-cell") => false,
            (Ns::Table, "covered-table-cell") => true,
            _ => return None,
        };
        let start = position;
        position = position.saturating_add(repeat(node, "number-columns-repeated"));
        Some((node, (start, position), covered))
    })
}

fn shows_content(cell: XNode<'_>) -> bool {
    elements(cell).any(|n| match kind(n) {
        (Ns::Office, "annotation") => false,
        (Ns::Draw | Ns::Dr3d, _) => true,
        _ => has_text(n),
    }) || stored_value(cell).is_some()
        || attr(cell, TABLE, "formula").is_some()
}

/// The raw value of a cell whose displayed text was not saved.
fn stored_value<'a>(cell: XNode<'a>) -> Option<&'a str> {
    if elements(cell).any(|n| kind(n).0 == Ns::Text) {
        return None;
    }
    [
        "string-value",
        "value",
        "date-value",
        "time-value",
        "boolean-value",
    ]
    .iter()
    .find_map(|name| attr(cell, OFFICE, name))
    .filter(|v| !v.trim().is_empty())
}

fn overlaps(a: Span, b: Span) -> bool {
    a.0 < b.1 && b.0 < a.1
}

fn merged(mut spans: Vec<Span>) -> Vec<Span> {
    spans.sort_unstable();
    let mut out: Vec<Span> = Vec::new();
    for span in spans {
        match out.last_mut() {
            Some(last) if span.0 <= last.1 => last.1 = last.1.max(span.1),
            _ => out.push(span),
        }
    }
    out
}

/// Selects the visible positions inside `range`. Empty ends are cut off and long empty stretches
/// shortened by arithmetic, so a repeat count of a million never allocates a million slots.
fn axis(
    runs: impl Iterator<Item = (Span, bool)>,
    used: &[Span],
    range: Span,
    max_gap: usize,
    max_slots: usize,
) -> Result<Axis> {
    let mut out = Axis::default();
    let mut inside = used
        .iter()
        .map(|s| (s.0.max(range.0), s.1.min(range.1)))
        .filter(|s| !is_nothing(*s));
    let Some(first) = inside.next() else {
        return Ok(out);
    };
    let bounds = (first.0, inside.next_back().map_or(first.1, |s| s.1));

    let mut segments: Vec<(Span, bool)> = runs.collect();
    // Files may define fewer columns than their cells use; such columns are simply visible.
    let defined = segments.last().map_or(0, |(span, _)| span.1);
    if defined < bounds.1 {
        segments.push(((defined, bounds.1), false));
    }

    // Holds at most `max_gap + 1` positions of the current empty stretch.
    let mut gap: Vec<usize> = Vec::new();
    for (span, hidden) in segments {
        let mut at = span.0.max(bounds.0);
        let end = span.1.min(bounds.1);
        while at < end {
            let (is_used, stop) = match used.get(used.partition_point(|s| s.1 <= at)) {
                Some(s) if s.0 <= at => (true, s.1.min(end)),
                Some(s) => (false, s.0.min(end)),
                None => (false, end),
            };
            match (is_used, hidden) {
                (true, true) => out.hidden += stop - at,
                (false, true) => {}
                (false, false) => {
                    let room = max_gap + 1 - gap.len();
                    gap.extend((at..stop).take(room));
                }
                (true, false) => {
                    if gap.len() > max_gap {
                        out.collapsed += 1;
                        gap.drain(1..);
                    }
                    out.slots.append(&mut gap);
                    if out.slots.len().saturating_add(stop - at) > max_slots {
                        return Err(limit(format!(
                            "sheet uses more than {max_slots} rows or columns"
                        )));
                    }
                    out.slots.extend(at..stop);
                }
            }
            at = stop;
        }
    }
    Ok(out)
}

/// The visible areas of a merged cell, one for every repetition of its row and column.
fn merged_areas(
    (rows, row_span, row_axis): (Span, usize, &Axis),
    (columns, column_span, column_axis): (Span, usize, &Axis),
) -> Vec<(Span, Span)> {
    let areas = |run: Span, length: usize, axis: &Axis| -> Vec<Span> {
        let starts = if run.1 - run.0 == 1 {
            // A merge stays visible as long as any of its rows and columns is visible.
            vec![run.0]
        } else {
            let visible = axis.map(run);
            axis.slots[visible.0..visible.1].to_vec()
        };
        starts
            .into_iter()
            .map(|start| axis.map((start, start.saturating_add(length))))
            .filter(|area| !is_nothing(*area))
            .collect()
    };
    let column_areas = areas(columns, column_span, column_axis);
    areas(rows, row_span, row_axis)
        .into_iter()
        .flat_map(|r| column_areas.iter().map(move |c| (r, *c)))
        .collect()
}

/// Lets long text use the empty cells to its right, as the spreadsheet shows it.
fn spread_overflowing_text(rows: &mut [Vec<Placed>], widths: &[f64]) -> bool {
    let mut changed = false;
    let mut grid = Grid::new(widths.len());
    for (index, cells) in rows.iter_mut().enumerate() {
        cells.sort_by_key(|p| p.cell.grid_col);
        for p in cells.iter() {
            grid.take(index, p.cell.grid_col, p.cell.row_span, p.cell.col_span);
        }
        for p in cells.iter_mut().filter(|p| p.overflows) {
            let start = p.cell.grid_col;
            let needed = estimated_text_width(&p.cell);
            let mut available = widths[start];
            let mut span = 1;
            while available < needed
                && start + span < widths.len()
                && grid.is_free(index, start + span)
            {
                available += widths[start + span];
                span += 1;
            }
            grid.take(index, start, 1, span);
            changed |= span > 1;
            p.cell.col_span = span;
        }
    }
    changed
}

/// Damaged files may place two cells on one position. The first one keeps it and takes over the
/// text of the other, so that nothing disappears.
fn without_overlaps(cells: Vec<Placed>) -> Vec<TableCell> {
    let mut out: Vec<TableCell> = Vec::with_capacity(cells.len());
    for Placed { cell, .. } in cells {
        match out.last_mut() {
            Some(last) if cell.grid_col < last.grid_col + last.col_span => {
                if !is_blank(&cell.blocks) {
                    last.blocks.extend(cell.blocks);
                }
            }
            _ => out.push(cell),
        }
    }
    out
}

fn cell_text_len(cell: &TableCell) -> usize {
    let text = cell.blocks.iter().map(|b| match b {
        Block::Paragraph(p) => p.plain_text().len(),
        _ => 0,
    });
    text.sum::<usize>() + 1
}

fn estimated_text_width(cell: &TableCell) -> f64 {
    const AVERAGE_GLYPH_WIDTH: f64 = 0.55;
    const CELL_MARGINS_PT: f64 = 10.0;
    cell.blocks
        .iter()
        .map(|block| match block {
            Block::Paragraph(p) => {
                let size = p
                    .default_text_style
                    .font_size_pt
                    .unwrap_or(DEFAULT_FONT_SIZE_PT);
                p.plain_text().chars().count() as f64 * size * AVERAGE_GLYPH_WIDTH + CELL_MARGINS_PT
            }
            _ => 0.0,
        })
        .fold(0.0, f64::max)
}

fn scale_blocks(blocks: &mut [Block], factor: f64) {
    let scaled = |size: f64| {
        if factor >= 1.0 {
            size * factor
        } else {
            (size * factor).max(MIN_FONT_SIZE_PT.min(size))
        }
    };
    let scale_run = |run: &mut TextRun| {
        run.style.font_size_pt = run.style.font_size_pt.map(scaled);
    };
    for block in blocks {
        match block {
            Block::Paragraph(p) => {
                let base = &mut p.default_text_style.font_size_pt;
                *base = Some(scaled(base.unwrap_or(DEFAULT_FONT_SIZE_PT)));
                for inline in &mut p.inlines {
                    match inline {
                        Inline::TextRun(run) => scale_run(run),
                        Inline::Hyperlink(link) => link.runs.iter_mut().for_each(scale_run),
                        _ => {}
                    }
                }
            }
            Block::Table(table) => {
                for cell in table.rows.iter_mut().flat_map(|r| &mut r.cells) {
                    scale_blocks(&mut cell.blocks, factor);
                }
            }
            _ => {}
        }
    }
}

fn sheet_heading(name: &str) -> Block {
    Block::Paragraph(Paragraph {
        style: ParagraphStyle {
            space_after_pt: Some(6.0),
            keep_with_next: true,
            ..ParagraphStyle::default()
        },
        default_text_style: TextStyle {
            bold: Some(true),
            ..TextStyle::default()
        },
        ..Paragraph::from_text(name)
    })
}

/// Parses `Sheet1.A1:Sheet1.D20 $'My sheet'.$F$1:.$G$9`. An unreadable list returns `None`, which
/// converts the whole sheet instead of guessing.
fn parse_print_ranges(raw: &str) -> Option<Vec<PrintRange>> {
    let ranges = split_unquoted(raw, ' ')
        .into_iter()
        .filter(|part| !part.is_empty())
        .map(|part| {
            let corners = split_unquoted(part, ':');
            let (from_column, from_row) = cell_address(corners.first()?)?;
            let (to_column, to_row) = cell_address(corners.last()?)?;
            Some(PrintRange {
                rows: (from_row.min(to_row), from_row.max(to_row) + 1),
                columns: (from_column.min(to_column), from_column.max(to_column) + 1),
            })
        })
        .collect::<Option<Vec<_>>>()?;
    (!ranges.is_empty()).then_some(ranges)
}

fn split_unquoted(raw: &str, separator: char) -> Vec<&str> {
    let mut quoted = false;
    raw.split(move |c| {
        if c == '\'' {
            quoted = !quoted;
        }
        c == separator && !quoted
    })
    .collect()
}

/// Zero-based column and row of `$Sheet1.$B$12`.
fn cell_address(raw: &str) -> Option<(usize, usize)> {
    let address = split_unquoted(raw, '.').last()?.replace('$', "");
    let digits = address.find(|c: char| c.is_ascii_digit())?;
    let (letters, digits) = address.split_at(digits);
    if letters.is_empty() || letters.len() > 4 || digits.len() > 9 {
        return None;
    }
    let mut column = 0usize;
    for c in letters.chars() {
        if !c.is_ascii_alphabetic() {
            return None;
        }
        column = column * 26 + (c.to_ascii_uppercase() as usize - 'A' as usize + 1);
    }
    let row = digits.parse::<usize>().ok()?;
    Some((column - 1, row.checked_sub(1)?))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn print_ranges_accept_quoted_sheet_names() {
        let ranges = parse_print_ranges("$'Gelir. gider 2024'.$B$2:.D10 Sayfa1.A1:Sayfa1.AA3");
        assert_eq!(
            ranges,
            Some(vec![
                PrintRange {
                    rows: (1, 10),
                    columns: (1, 4)
                },
                PrintRange {
                    rows: (0, 3),
                    columns: (0, 27)
                }
            ])
        );
        for bad in ["", "Sheet1", "Sheet1.A0:B2", "A:C", "Sheet1.ZZZZZ1:B2"] {
            assert_eq!(parse_print_ranges(bad), None, "{bad}");
        }
    }

    #[test]
    fn huge_repeat_counts_are_handled_without_allocating_them() {
        let everything = (0, usize::MAX);
        let runs = [
            ((0, 1), false),
            ((1, 1_000_000), false),
            ((1_000_000, 1_000_001), false),
        ];
        let used = [(0, 1), (1_000_000, 1_000_001)];
        let result = axis(runs.into_iter(), &used, everything, 20, 1_000).unwrap();
        assert_eq!(result.slots, vec![0, 1, 1_000_000]);
        assert_eq!(result.collapsed, 1);

        let filled = [(0, 5_000_000)];
        let runs = [((0, 5_000_000), false)];
        assert!(axis(runs.into_iter(), &filled, everything, 20, 1_000).is_err());
    }
}
