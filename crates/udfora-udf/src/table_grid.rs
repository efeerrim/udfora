//! Lays table rows out the way UYAP Document Editor v5.4.20 draws them.
//!
//! The editor ignores `rowspan`, and it ignores `colspan` for the geometry: a row with fewer
//! cells than the table has columns is divided evenly, whatever the spans say. Two facts verified
//! in the editor make merged tables line up anyway:
//!
//! - A `columnSpans` attribute on a `<row>` sets the cell widths of that row.
//! - Cells whose shared border is switched off look like one cell.
//!
//! So every row is written with cells that cover the whole grid. A vertically merged cell is
//! written once with its content and once per following row as an empty continuation.

use udfora_document::{BorderEdge, CellBorders, Table, TableCell};

#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum SlotKind<'a> {
    Cell(&'a TableCell),
    /// Lower part of a vertically merged cell.
    Continuation(&'a TableCell),
    /// Grid position without a source cell.
    Gap,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Slot<'a> {
    pub kind: SlotKind<'a>,
    pub grid_col: usize,
    pub col_span: usize,
    pub borders: CellBorders,
}

/// Returns the cells to write for each row. Every row covers `table.column_count` columns.
pub(crate) fn row_slots(table: &Table) -> Vec<Vec<Slot<'_>>> {
    let mut open: Vec<&TableCell> = Vec::new();
    let mut rows = Vec::with_capacity(table.rows.len());
    for (ri, row) in table.rows.iter().enumerate() {
        open.retain(|cell| cell.grid_row + cell.row_span > ri);
        let mut parts: Vec<(&TableCell, bool)> = open.iter().map(|cell| (*cell, false)).collect();
        parts.extend(row.cells.iter().map(|cell| (cell, true)));
        parts.sort_by_key(|(cell, _)| cell.grid_col);

        let mut slots = Vec::with_capacity(parts.len());
        let mut col = 0usize;
        for (cell, starts_here) in parts {
            push_gap(&mut slots, &mut col, cell.grid_col);
            let mut borders = cell.borders.effective_with_fallback(&table.default_borders);
            if !starts_here {
                borders.top = Some(BorderEdge::default());
            }
            if cell.grid_row + cell.row_span > ri + 1 {
                borders.bottom = Some(BorderEdge::default());
            }
            slots.push(Slot {
                kind: if starts_here {
                    SlotKind::Cell(cell)
                } else {
                    SlotKind::Continuation(cell)
                },
                grid_col: cell.grid_col,
                col_span: cell.col_span,
                borders,
            });
            col = cell.grid_col + cell.col_span;
        }
        push_gap(&mut slots, &mut col, table.column_count);
        rows.push(slots);
        open.extend(row.cells.iter().filter(|cell| cell.row_span > 1));
    }
    rows
}

fn push_gap(slots: &mut Vec<Slot<'_>>, col: &mut usize, until: usize) {
    if until > *col {
        slots.push(Slot {
            kind: SlotKind::Gap,
            grid_col: *col,
            col_span: until - *col,
            borders: CellBorders::none(),
        });
        *col = until;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use udfora_document::{Color, TableRow};

    fn table(column_count: usize, rows: Vec<Vec<TableCell>>) -> Table {
        Table {
            name: None,
            column_count,
            column_widths: Vec::new(),
            default_borders: CellBorders::all(BorderEdge::single(0.5, Color::BLACK)),
            default_padding: Default::default(),
            rows: rows
                .into_iter()
                .map(|cells| TableRow {
                    name: None,
                    is_header: false,
                    height_pt: None,
                    cells,
                })
                .collect(),
        }
    }

    fn cell(row: usize, col: usize, row_span: usize, col_span: usize) -> TableCell {
        let mut cell = TableCell::new(row, col, Vec::new());
        cell.row_span = row_span;
        cell.col_span = col_span;
        cell
    }

    #[test]
    fn middle_column_merge_keeps_every_row_on_the_grid() {
        let table = table(
            3,
            vec![
                vec![cell(0, 0, 1, 1), cell(0, 1, 3, 1), cell(0, 2, 1, 1)],
                vec![cell(1, 0, 1, 1), cell(1, 2, 1, 1)],
                vec![cell(2, 0, 1, 1), cell(2, 2, 1, 1)],
            ],
        );
        let rows = row_slots(&table);
        for slots in &rows {
            let cols: Vec<usize> = slots.iter().map(|s| s.grid_col).collect();
            assert_eq!(cols, [0, 1, 2]);
        }
        // Outer frame only: open at the bottom, open on both sides, open at the top.
        let masks: Vec<u32> = rows.iter().map(|s| s[1].borders.bitmask()).collect();
        assert_eq!(masks, [23, 21, 29]);
        assert!(matches!(rows[1][1].kind, SlotKind::Continuation(_)));
    }

    #[test]
    fn missing_cells_are_filled_without_borders() {
        let table = table(4, vec![vec![cell(0, 1, 1, 2)], vec![]]);
        let rows = row_slots(&table);
        let layout: Vec<(usize, usize, u32)> = rows[0]
            .iter()
            .map(|s| (s.grid_col, s.col_span, s.borders.bitmask()))
            .collect();
        assert_eq!(layout, [(0, 1, 1), (1, 2, 31), (3, 1, 1)]);
        assert_eq!(rows[1].len(), 1);
        assert_eq!((rows[1][0].kind, rows[1][0].col_span), (SlotKind::Gap, 4));
    }
}
