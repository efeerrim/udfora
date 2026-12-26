//! Tables in text documents.

use udfora_core::CoreError;
use udfora_document::{
    Block, CellBorders, ColumnWidth, Paragraph, Table, TableCell, TableRow, TextStyle,
    VerticalAlign,
};

use super::styles::{Family, Resolved};
use super::xml::{Ns, TABLE, XNode, attr, attr_usize, elements, has_text, kind};
use super::{Ctx, Parser, notes};
use crate::error::Result;

pub(super) const MAX_TABLE_DEPTH: usize = 16;
/// The document model rejects taller vertical merges.
const MAX_ROW_SPAN: usize = 1_024;

/// `table:number-*-repeated`, never zero.
pub(super) fn repeat(node: XNode<'_>, name: &str) -> usize {
    attr_usize(node, TABLE, name).unwrap_or(1).max(1)
}

/// Column definitions in order, looking through groups and header wrappers.
pub(super) fn column_nodes<'a>(table: XNode<'a>) -> Vec<XNode<'a>> {
    let mut out = Vec::new();
    collect(table, false, "table-column", &mut |node, _| out.push(node));
    out
}

/// Rows in order. The flag marks header rows that repeat on every page.
pub(super) fn row_nodes<'a>(table: XNode<'a>) -> Vec<(XNode<'a>, bool)> {
    let mut out = Vec::new();
    collect(table, false, "table-row", &mut |node, header| {
        out.push((node, header));
    });
    out
}

/// Grid positions a row states, covered cells included.
fn listed_columns(row: XNode<'_>) -> usize {
    elements(row)
        .filter(|n| matches!(kind(*n), (Ns::Table, "table-cell" | "covered-table-cell")))
        .fold(0usize, |sum, cell| {
            sum.saturating_add(repeat(cell, "number-columns-repeated"))
        })
}

fn collect<'a>(node: XNode<'a>, header: bool, wanted: &str, push: &mut dyn FnMut(XNode<'a>, bool)) {
    for child in elements(node) {
        match kind(child) {
            (Ns::Table, name) if name == wanted => push(child, header),
            (Ns::Table, "table-header-rows" | "table-header-columns") => {
                collect(child, true, wanted, push);
            }
            (
                Ns::Table,
                "table-rows" | "table-row-group" | "table-columns" | "table-column-group",
            ) => collect(child, header, wanted, push),
            _ => {}
        }
    }
}

/// Tracks which grid positions are taken by cells and their spans.
pub(super) struct Grid {
    columns: Vec<Taken>,
}

/// The cell that was placed last in a column.
#[derive(Clone, Copy, Default)]
struct Taken {
    /// The first row that is free again.
    free_from: usize,
    /// Grid position of the cell.
    row: usize,
    column: usize,
}

impl Grid {
    pub(super) fn new(columns: usize) -> Self {
        Self {
            columns: vec![Taken::default(); columns],
        }
    }

    pub(super) fn is_free(&self, row: usize, column: usize) -> bool {
        self.columns.get(column).is_none_or(|c| c.free_from <= row)
    }

    fn widen(&mut self, columns: usize) {
        if self.columns.len() < columns {
            self.columns.resize(columns, Taken::default());
        }
    }

    pub(super) fn take(&mut self, row: usize, column: usize, rows: usize, columns: usize) {
        self.widen(column + columns);
        self.columns[column..column + columns].fill(Taken {
            free_from: row + rows,
            row,
            column,
        });
    }

    /// Cuts the merge that reaches into `row` and `column`, so that the position becomes free.
    /// `current` holds the cells of `row`, `rows` everything above it.
    fn cut_merge(
        &mut self,
        row: usize,
        column: usize,
        rows: &mut [TableRow],
        current: &mut [TableCell],
    ) {
        let owner = self.columns[column];
        let cells = match rows.get_mut(owner.row) {
            Some(above) => above.cells.as_mut_slice(),
            None => current,
        };
        let Ok(index) = cells.binary_search_by_key(&owner.column, |c| c.grid_col) else {
            return;
        };
        let cell = &mut cells[index];
        let end = cell.grid_col + cell.col_span;
        if owner.column < column {
            cell.col_span = column - owner.column;
        } else {
            cell.row_span = row - owner.row;
        }
        for taken in &mut self.columns[column..end] {
            taken.free_from = row;
        }
    }
}

impl<'a> Parser<'a> {
    pub(super) fn table(&mut self, node: XNode<'a>, ctx: &Ctx, out: &mut Vec<Block>) -> Result<()> {
        if ctx.table_depth >= MAX_TABLE_DEPTH {
            return Err(limit(format!(
                "tables are nested deeper than {MAX_TABLE_DEPTH} levels"
            )));
        }
        let style = self
            .styles
            .resolve(ctx.scope, Family::Table, attr(node, TABLE, "style-name"));
        if ctx.is_flow() && self.enter_flow(&style, out) {
            out.push(Block::PageBreak);
        }
        if style.displaced_table && ctx.table_depth == 0 {
            self.note(&notes::TABLE_ALIGNMENT_DROPPED);
        }

        let columns = column_nodes(node);
        let declared_columns = columns.iter().fold(0usize, |sum, column| {
            sum.saturating_add(repeat(*column, "number-columns-repeated"))
        });
        let mut rows: Vec<TableRow> = Vec::new();
        let mut grid = Grid::new(0);
        let mut positions = 0usize;
        for (row_node, is_header) in row_nodes(node) {
            let repeated = repeat(row_node, "number-rows-repeated");
            let listed_columns = listed_columns(row_node);
            positions = positions.saturating_add(repeated.saturating_mul(listed_columns.max(1)));
            if positions > self.limits.max_table_cells {
                return Err(limit(format!(
                    "table has more than {} cells",
                    self.limits.max_table_cells
                )));
            }
            // A row that lists every column states the exact position of each cell.
            let is_complete = listed_columns == declared_columns;
            for _ in 0..repeated {
                let row =
                    self.table_row(row_node, is_header, is_complete, ctx, &mut grid, &mut rows)?;
                rows.push(row);
            }
        }
        if rows.is_empty() {
            return Ok(());
        }

        let column_count = grid.columns.len().max(1);
        if rows.len().saturating_mul(column_count) > self.limits.max_table_cells {
            return Err(limit(format!(
                "table grid {}x{column_count} exceeds {} cells",
                rows.len(),
                self.limits.max_table_cells
            )));
        }
        let column_widths = self.column_widths(&columns, column_count, &style, ctx);
        complete_grid(&mut rows, column_count, &TextStyle::default());
        out.push(Block::Table(Table {
            name: None,
            column_count,
            column_widths,
            default_borders: CellBorders::none(),
            default_padding: Default::default(),
            rows,
        }));
        if ctx.is_flow() && style.break_after {
            self.flow.pending_break = true;
        }
        Ok(())
    }

    fn table_row(
        &mut self,
        node: XNode<'a>,
        is_header: bool,
        is_complete: bool,
        ctx: &Ctx,
        grid: &mut Grid,
        rows: &mut [TableRow],
    ) -> Result<TableRow> {
        let row = rows.len();
        let row_style =
            self.styles
                .resolve(ctx.scope, Family::TableRow, attr(node, TABLE, "style-name"));
        let inner = Ctx {
            table_depth: ctx.table_depth + 1,
            cell: None,
            ..ctx.clone()
        };
        let mut cells = Vec::new();
        let mut column = 0usize;
        for cell_node in elements(node) {
            let is_covered = match kind(cell_node) {
                (Ns::Table, "table-cell") => false,
                (Ns::Table, "covered-table-cell") => true,
                _ => continue,
            };
            let count = repeat(cell_node, "number-columns-repeated");
            if column.saturating_add(count) > self.limits.max_table_columns {
                return Err(self.too_many_columns());
            }
            let covers_text = is_covered && has_text(cell_node);
            for _ in 0..count {
                if is_covered && (!covers_text || !grid.is_free(row, column)) {
                    if covers_text {
                        self.note(&notes::COVERED_TEXT_OMITTED);
                    }
                    column += 1;
                    // A column that no merge claims still exists and becomes an empty cell.
                    grid.widen(column);
                    continue;
                }
                if !grid.is_free(row, column) {
                    self.note(&notes::TABLE_GRID_REPAIRED);
                    if is_complete {
                        grid.cut_merge(row, column, rows, &mut cells);
                    }
                    // Files from other programs may leave out the covered cells of a merge.
                    while !grid.is_free(row, column) {
                        column += 1;
                    }
                }
                let wanted = repeat(cell_node, "number-columns-spanned");
                if column.saturating_add(wanted) > self.limits.max_table_columns {
                    return Err(self.too_many_columns());
                }
                let col_span = (1..wanted)
                    .take_while(|offset| grid.is_free(row, column + offset))
                    .count()
                    + 1;
                let row_span =
                    repeat(cell_node, "number-rows-spanned").min(self.limits.max_table_cells);
                grid.take(row, column, row_span, col_span);

                let mut cell = self.table_cell(cell_node, &inner)?;
                (cell.grid_row, cell.grid_col) = (row, column);
                (cell.row_span, cell.col_span) = (row_span, col_span);
                cells.push(cell);
                column += 1;
            }
        }
        Ok(TableRow {
            name: None,
            is_header,
            height_pt: row_style.height_pt.filter(|_| !row_style.optimal_height),
            cells,
        })
    }

    fn table_cell(&mut self, node: XNode<'a>, ctx: &Ctx) -> Result<TableCell> {
        let style = self.styles.resolve(
            ctx.scope,
            Family::TableCell,
            attr(node, TABLE, "style-name"),
        );
        if style.cell_effect {
            self.note(&notes::CELL_EFFECT_DROPPED);
        }
        let mut blocks = Vec::new();
        self.container(node, ctx, &mut blocks)?;
        Ok(styled_cell(&style, blocks, VerticalAlign::Top))
    }

    fn too_many_columns(&self) -> crate::error::ConvertError {
        limit(format!(
            "table has more than {} columns",
            self.limits.max_table_columns
        ))
    }

    fn column_widths(
        &self,
        columns: &[XNode<'a>],
        column_count: usize,
        table: &Resolved,
        ctx: &Ctx,
    ) -> Vec<ColumnWidth> {
        let mut absolute: Vec<Option<f64>> = Vec::with_capacity(column_count);
        let mut relative: Vec<Option<f64>> = Vec::with_capacity(column_count);
        for node in columns {
            let style = self.styles.resolve(
                ctx.scope,
                Family::TableColumn,
                attr(*node, TABLE, "style-name"),
            );
            let free = column_count - absolute.len();
            for _ in 0..repeat(*node, "number-columns-repeated").min(free) {
                absolute.push(style.width_pt);
                relative.push(style.relative_width);
            }
        }
        absolute.resize(column_count, None);
        relative.resize(column_count, None);

        if absolute.iter().all(Option::is_some) {
            return absolute
                .into_iter()
                .flatten()
                .map(ColumnWidth::Points)
                .collect();
        }
        let total: f64 = relative.iter().flatten().sum();
        if relative.iter().all(Option::is_some) && total > 0.0 {
            return relative
                .into_iter()
                .flatten()
                .map(|share| match table.width_pt {
                    Some(width) => ColumnWidth::Points(width * share / total),
                    None => ColumnWidth::Percent(
                        100.0 * share / total * table.relative_width.unwrap_or(1.0).min(1.0),
                    ),
                })
                .collect();
        }
        absolute
            .into_iter()
            .map(|w| w.map_or(ColumnWidth::Auto, ColumnWidth::Points))
            .collect()
    }
}

pub(super) fn styled_cell(
    style: &Resolved,
    mut blocks: Vec<Block>,
    automatic: VerticalAlign,
) -> TableCell {
    if blocks.is_empty() {
        blocks.push(empty_paragraph(&style.text.style));
    }
    let mut cell = TableCell::new(0, 0, blocks);
    cell.borders = style.borders;
    cell.padding = style.padding;
    cell.vertical_align = style.vertical.resolve(automatic);
    cell.background = style.background;
    cell
}

fn empty_paragraph(text: &TextStyle) -> Block {
    Block::Paragraph(Paragraph {
        default_text_style: TextStyle {
            background: None,
            ..text.clone()
        },
        inlines: Vec::new(),
        ..Paragraph::from_text("")
    })
}

/// Limits spans to the table and fills every position that no cell covers, because a row with
/// missing cells moves all following cells to the left in UYAP.
pub(super) fn complete_grid(rows: &mut [TableRow], column_count: usize, filler: &TextStyle) {
    let row_count = rows.len();
    let mut grid = Grid::new(column_count);
    for (index, row) in rows.iter_mut().enumerate() {
        for cell in &mut row.cells {
            cell.row_span = cell
                .row_span
                .clamp(1, (row_count - index).min(MAX_ROW_SPAN));
            grid.take(index, cell.grid_col, cell.row_span, cell.col_span);
        }
        let missing: Vec<usize> = (0..column_count)
            .filter(|column| grid.is_free(index, *column))
            .collect();
        if missing.is_empty() {
            continue;
        }
        for column in missing {
            let mut cell = TableCell::new(index, column, vec![empty_paragraph(filler)]);
            cell.borders = CellBorders::none();
            row.cells.push(cell);
        }
        row.cells.sort_by_key(|c| c.grid_col);
    }
}

pub(super) fn limit(message: String) -> crate::error::ConvertError {
    CoreError::SecurityLimitExceeded(message).into()
}
