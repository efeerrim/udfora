//! Decides what of a sheet is printed and how it is divided into pages and tables.

use std::cmp::Reverse;
use std::collections::{BTreeMap, BTreeSet, BinaryHeap, HashMap, HashSet};

use udfora_document::Block;

use super::display::{Display, Kind};
use super::drawing::{Content, Floating};
use super::findings::{self, Report};
use super::package::{invalid, limit};
use super::refs::{Axis, Range};
use super::sheet::Sheet;
use super::styles::Styles;
use super::table::{CELL_INSET_PT, Grid, Objects, TableBuilder, object_blocks};
use crate::error::{ConvertError, Result};

/// Longer runs of empty rows or columns are shortened: two used cells a million rows apart
/// must not become a million table rows.
const MAX_BLANK_ROWS: usize = 100;
const MAX_BLANK_COLUMNS: usize = 20;
/// A sheet that needs more shrinking than this is split into column groups instead, because
/// 11 pt text would drop below a readable 6.6 pt.
const MIN_SHRINK: f64 = 0.6;
const MAX_TABLES_PER_SHEET: usize = 4_096;

const WHOLE_SHEET: Range = Range {
    top: 0,
    left: 0,
    bottom: u32::MAX,
    right: u32::MAX,
};

/// What the workbook defines about printing this sheet.
#[derive(Debug, Default)]
pub(super) struct PrintNames {
    pub areas: Vec<Range>,
    pub title_rows: Option<(u32, u32)>,
    pub title_columns: Option<(u32, u32)>,
}

pub(super) struct SheetLayout<'a, 'r, 'd> {
    pub sheet: &'a Sheet,
    pub styles: &'a Styles,
    pub displays: &'a BTreeMap<(u32, u32), Display>,
    pub print: &'a PrintNames,
    /// Cells left before the document exceeds the table limit.
    pub cell_budget: &'r mut usize,
    pub report: &'r mut Report<'d>,
}

/// One printed page column: sheet columns and the scale they are shown at.
struct ColumnGroup {
    columns: Vec<u32>,
    /// Final widths in points, `scale` included.
    widths: Vec<f64>,
    scale: f64,
}

/// Finds the stored cells that lie under a merged range without being its anchor.
///
/// Sweeps the sheet from top to bottom, which also proves that no two ranges overlap.
pub(super) fn covered_cells(sheet: &Sheet) -> Result<HashSet<(u32, u32)>> {
    let mut merges = sheet.merges.clone();
    merges.sort_unstable();
    let mut upcoming = merges.iter().peekable();
    let mut cells = sheet.cells.keys().copied().peekable();
    let mut active: BTreeMap<u32, &Range> = BTreeMap::new();
    let mut endings: BinaryHeap<Reverse<(u32, u32)>> = BinaryHeap::new();
    let mut covered = HashSet::new();
    while let Some(row) = [upcoming.peek().map(|m| m.top), cells.peek().map(|c| c.0)]
        .into_iter()
        .flatten()
        .min()
    {
        while let Some(Reverse((bottom, left))) = endings.peek().copied()
            && bottom < row
        {
            endings.pop();
            active.remove(&left);
        }
        while let Some(merge) = upcoming.next_if(|m| m.top == row) {
            let left_neighbour = active.range(..=merge.right).next_back();
            if left_neighbour.is_some_and(|(_, other)| other.right >= merge.left) {
                return Err(invalid("merged ranges overlap"));
            }
            active.insert(merge.left, merge);
            endings.push(Reverse((merge.bottom, merge.left)));
        }
        while let Some(cell) = cells.next_if(|c| c.0 == row) {
            if let Some((_, merge)) = active.range(..=cell.1).next_back()
                && merge.contains(cell.0, cell.1)
                && (merge.top, merge.left) != cell
            {
                covered.insert(cell);
            }
        }
    }
    Ok(covered)
}

impl SheetLayout<'_, '_, '_> {
    pub fn build(&mut self, floating: Vec<Floating>) -> Result<Vec<Block>> {
        let merges = self.used_merges();
        let mut placed = HashSet::new();
        let limited = !self.print.areas.is_empty();
        let whole = [WHOLE_SHEET];
        let areas: &[Range] = if limited { &self.print.areas } else { &whole };

        let mut blocks = Vec::new();
        let mut floating: Vec<Option<Floating>> = floating.into_iter().map(Some).collect();
        for area in areas {
            let inside: Vec<Floating> = floating
                .iter_mut()
                .filter_map(|f| f.take_if(|f| area.contains(f.row, f.col)))
                .collect();
            let pages = self.build_area(area, &merges, inside, &mut placed)?;
            if !pages.is_empty() && !blocks.is_empty() {
                blocks.push(Block::PageBreak);
            }
            blocks.extend(pages);
        }

        for missed in floating.into_iter().flatten() {
            self.report
                .note_cell(&findings::OUTSIDE_PRINT_AREA, (missed.row, missed.col));
        }
        for position in self.displays.keys().filter(|p| !placed.contains(p)) {
            let finding = if limited {
                &findings::OUTSIDE_PRINT_AREA
            } else {
                &findings::CONTENT_NOT_PLACED
            };
            self.report.note_cell(finding, *position);
        }
        Ok(blocks)
    }

    /// Merged ranges that show text or lines; the others leave no trace on the page.
    fn used_merges(&self) -> Vec<Range> {
        let has_borders = |row, col| {
            let style = self.sheet.style_at((row, col), self.styles);
            style.borders.any_visible()
        };
        self.sheet
            .merges
            .iter()
            .filter(|m| {
                self.sheet
                    .first_visible(m)
                    .is_some_and(|p| self.displays.contains_key(&p))
                    || has_borders(m.top, m.left)
                    || has_borders(m.bottom, m.right)
            })
            .copied()
            .collect()
    }

    /// Rows and columns that carry something visible inside `area`.
    fn used_lines(
        &self,
        area: &Range,
        merges: &[Range],
        floating: &[Floating],
    ) -> (BTreeSet<u32>, BTreeSet<u32>) {
        let mut rows = BTreeSet::new();
        let mut columns = BTreeSet::new();
        let mut add = |row: u32, col: u32| {
            if area.contains(row, col) {
                rows.insert(row);
                columns.insert(col);
            }
        };
        for &(row, col) in self.displays.keys() {
            add(row, col);
        }
        for (&(row, col), cell) in &self.sheet.cells {
            let style = self.styles.cell(cell.style);
            if style.is_some_and(|s| s.borders.any_visible()) {
                add(row, col);
            }
        }
        for merge in merges {
            add(merge.top.max(area.top), merge.left.max(area.left));
            add(merge.bottom.min(area.bottom), merge.right.min(area.right));
        }
        for object in floating {
            add(object.row, object.col);
        }
        (rows, columns)
    }

    fn build_area(
        &mut self,
        area: &Range,
        merges: &[Range],
        floating: Vec<Floating>,
        placed: &mut HashSet<(u32, u32)>,
    ) -> Result<Vec<Block>> {
        // Half a point below whole points keeps the writer's rounding inside the page.
        let page_width = (self.sheet.print.layout.printable_width_pt().floor() - 0.5).max(36.0);
        let (used_rows, used_columns) = self.used_lines(area, merges, &floating);
        let (rows, rows_shortened) =
            visible_lines(&self.sheet.rows, area.top, &used_rows, MAX_BLANK_ROWS);
        let (columns, columns_shortened) = visible_lines(
            &self.sheet.columns,
            area.left,
            &used_columns,
            MAX_BLANK_COLUMNS,
        );
        if rows_shortened || columns_shortened {
            self.report
                .note(&findings::BLANK_RUN_SHORTENED, "sheetData");
        }
        if rows.len().saturating_mul(columns.len()) > *self.cell_budget {
            return Err(too_many_cells());
        }

        let mut pages = Vec::new();
        let mut floating: Vec<Option<Floating>> = floating.into_iter().map(Some).collect();
        let mut scale = self.sheet.print.scale.min(1.0);
        if !rows.is_empty() && !columns.is_empty() {
            let widths = self.column_widths(&columns, merges);
            scale = self.base_scale(&rows, &widths, page_width);
            let titles = self.title_lines(merges);
            let groups = self.column_groups(&columns, &titles.1, &widths, scale, page_width);
            let segments = self.row_segments(&rows, &titles.0, scale);
            if groups.len() * segments.len() > MAX_TABLES_PER_SHEET {
                return Err(limit("XLSX sheet is split into too many pages"));
            }
            for group in &groups {
                for segment in &segments {
                    let here: Vec<Floating> = floating
                        .iter_mut()
                        .filter_map(|f| {
                            f.take_if(|f| {
                                Some(&f.row) <= segment.last()
                                    && Some(&f.col) <= group.columns.last()
                            })
                        })
                        .collect();
                    if here.is_empty() && !self.has_visible_cells(segment, &group.columns) {
                        continue;
                    }
                    if !pages.is_empty() {
                        pages.push(Block::PageBreak);
                    }
                    let page = self.build_page(segment, group, &titles.0, merges, here, placed)?;
                    pages.extend(page);
                }
            }
        }
        // Objects anchored in a hidden line still belong to the sheet.
        for object in floating.into_iter().flatten() {
            pages.extend(object_blocks(object, 0.0, scale));
        }
        Ok(pages)
    }

    /// Visible rows and columns that Excel repeats on every page.
    fn title_lines(&self, merges: &[Range]) -> (Vec<u32>, Vec<u32>) {
        let (used_rows, used_columns) = self.used_lines(&WHOLE_SHEET, merges, &[]);
        let pick = |range: Option<(u32, u32)>, used: &BTreeSet<u32>, axis: &Axis| {
            range
                .into_iter()
                .flat_map(|(first, last)| used.range(first..=last))
                .copied()
                .filter(|line| !axis.is_hidden(*line))
                .collect()
        };
        (
            pick(self.print.title_rows, &used_rows, &self.sheet.rows),
            pick(self.print.title_columns, &used_columns, &self.sheet.columns),
        )
    }

    /// Column widths in points, wide enough that no number is broken over two lines.
    fn column_widths(&mut self, columns: &[u32], merges: &[Range]) -> HashMap<u32, f64> {
        let mut widths: HashMap<u32, f64> = columns
            .iter()
            .map(|c| (*c, self.sheet.columns.size(*c)))
            .collect();
        let merged: HashSet<(u32, u32)> = merges
            .iter()
            .filter_map(|m| self.sheet.first_visible(m))
            .collect();
        for (position, display) in self.displays {
            // A single label may use more of the page without introducing
            // fictitious columns. In a wider grid preserve the existing widths.
            let lone_text = columns.len() == 1
                && display.kind == Kind::Text
                && !self.sheet.style_at(*position, self.styles).alignment.wrap;
            if (display.kind == Kind::Number || lone_text)
                && !merged.contains(position)
                && let Some(width) = widths.get_mut(&position.1)
            {
                let needed = display.width_pt + CELL_INSET_PT + 1.0;
                if display.kind == Kind::Number && needed > self.sheet.columns.size(position.1) {
                    self.report
                        .note_cell(&findings::NUMBER_MAY_OVERFLOW, *position);
                }
                *width = width.max(needed.min(300.0));
            }
        }
        widths
    }

    fn base_scale(&self, rows: &[u32], widths: &HashMap<u32, f64>, page_width: f64) -> f64 {
        let print = &self.sheet.print;
        let Some((across, down)) = print.fit else {
            return print.scale;
        };
        let mut scale = 1.0f64;
        if across > 0 {
            let width: f64 = widths.values().sum();
            scale = scale.min(page_width * f64::from(across) / width.max(1.0));
        }
        if down > 0 {
            let height = print.layout.printable_height_pt() * f64::from(down);
            scale = scale.min(height / self.height_of(rows).max(1.0));
        }
        // Excel does not shrink below ten percent either.
        scale.max(0.1)
    }

    fn height_of(&self, rows: &[u32]) -> f64 {
        rows.iter().map(|r| self.sheet.rows.size(*r)).sum()
    }

    fn column_groups(
        &mut self,
        columns: &[u32],
        titles: &[u32],
        widths: &HashMap<u32, f64>,
        base: f64,
        page_width: f64,
    ) -> Vec<ColumnGroup> {
        let width_of = |list: &[u32]| list.iter().map(|c| widths[c]).sum::<f64>();
        // "Fit to pages" makes Excel ignore manual breaks.
        let breaks: &[u32] = if self.sheet.print.fit.is_some() {
            &[]
        } else {
            &self.sheet.print.column_breaks
        };
        let capacity = page_width / base;
        let mut groups: Vec<Vec<u32>> = Vec::new();
        for part in split_at(columns, breaks) {
            if width_of(&part) <= capacity / MIN_SHRINK {
                groups.push(part);
                continue;
            }
            self.report.note(&findings::SHEET_SPLIT, "cols");
            let mut current: Vec<u32> = Vec::new();
            let mut filled = 0.0;
            for column in part {
                if !current.is_empty() && filled + widths[&column] > capacity {
                    groups.push(std::mem::take(&mut current));
                    filled = 0.0;
                }
                current.push(column);
                filled += widths[&column];
            }
            groups.push(current);
        }
        let title_width = width_of(
            &titles
                .iter()
                .copied()
                .filter(|t| widths.contains_key(t))
                .collect::<Vec<_>>(),
        );
        for group in groups.iter_mut().skip(1) {
            let repeats = titles.last().is_some_and(|t| *t < group[0])
                && titles.iter().all(|t| widths.contains_key(t))
                && width_of(group) + title_width <= capacity / MIN_SHRINK;
            if repeats {
                group.splice(0..0, titles.iter().copied());
            }
        }

        groups
            .into_iter()
            .map(|columns| {
                let fitting = page_width / width_of(&columns).max(1.0);
                if fitting < base {
                    self.report.note(&findings::SHEET_SCALED, "cols");
                }
                let scale = base.min(fitting);
                ColumnGroup {
                    widths: columns.iter().map(|c| widths[c] * scale).collect(),
                    columns,
                    scale,
                }
            })
            .collect()
    }

    fn row_segments(&mut self, rows: &[u32], titles: &[u32], scale: f64) -> Vec<Vec<u32>> {
        let breaks: &[u32] = if self.sheet.print.fit.is_some() {
            &[]
        } else {
            &self.sheet.print.row_breaks
        };
        let mut segments = split_at(rows, breaks);
        let page_height = self.sheet.print.layout.printable_height_pt();
        for segment in &mut segments {
            if titles.last().is_some_and(|last| *last < segment[0]) {
                segment.splice(0..0, titles.iter().copied());
            }
            if !titles.is_empty() && self.height_of(segment) * scale > page_height {
                self.report
                    .note(&findings::TITLES_NOT_REPEATED, "Print_Titles");
            }
        }
        segments
    }

    fn has_visible_cells(&self, rows: &[u32], columns: &[u32]) -> bool {
        rows.iter().any(|&row| {
            columns.iter().any(|&col| {
                self.displays.contains_key(&(row, col))
                    || self
                        .sheet
                        .style_at((row, col), self.styles)
                        .borders
                        .any_visible()
            })
        })
    }

    /// One page: tables for the rows, interrupted where an object does not fit into its cell.
    fn build_page(
        &mut self,
        rows: &[u32],
        group: &ColumnGroup,
        titles: &[u32],
        merges: &[Range],
        floating: Vec<Floating>,
        placed: &mut HashSet<(u32, u32)>,
    ) -> Result<Vec<Block>> {
        let mut in_cells = Objects::new();
        let mut between = Vec::new();
        let mut covered_rows: BTreeSet<u32> = BTreeSet::new();
        for object in floating {
            match self.enclosing_cell(&object, group, rows, merges) {
                Some(cell) => in_cells.entry(cell).or_default().push(object),
                None => {
                    if matches!(object.content, Content::Picture(_)) {
                        let last = object.last_row.max(object.row);
                        covered_rows
                            .extend(rows.iter().filter(|r| (object.row..=last).contains(r)));
                    }
                    between.push(object);
                }
            }
        }
        // The picture itself fills the room of the empty rows it lies on.
        let merged = merge_crossings(rows, merges);
        let rows: Vec<u32> = rows
            .iter()
            .enumerate()
            .filter(|(at, row)| {
                !covered_rows.contains(row)
                    || merged[*at].touched
                    || self.has_visible_cells(&[**row], &group.columns)
            })
            .map(|(_, row)| *row)
            .collect();
        let merged = merge_crossings(&rows, merges);

        between.sort_by_key(|o| (o.row, o.col));
        let mut stops: BTreeMap<usize, Vec<Floating>> = BTreeMap::new();
        for object in between {
            let mut at = rows.partition_point(|r| *r < object.row);
            while at > 0 && merged.get(at).is_some_and(|m| m.crosses_from_above) {
                at -= 1;
            }
            stops.entry(at).or_default().push(object);
        }
        stops.entry(rows.len()).or_default();

        let mut builder = TableBuilder {
            sheet: self.sheet,
            styles: self.styles,
            displays: self.displays,
            merges,
            placed,
            report: self.report,
        };
        let mut blocks = Vec::new();
        let mut start = 0usize;
        for (at, objects) in stops {
            if at > start {
                let grid = Grid {
                    rows: &rows[start..at],
                    columns: &group.columns,
                    widths: &group.widths,
                    scale: group.scale,
                    title_rows: titles,
                };
                *self.cell_budget = self
                    .cell_budget
                    .checked_sub(grid.rows.len() * grid.columns.len())
                    .ok_or_else(too_many_cells)?;
                blocks.push(Block::Table(builder.build(grid, &mut in_cells)));
                start = at;
            }
            for object in objects {
                let before = group.columns.partition_point(|c| *c < object.col);
                let left: f64 = group.widths[..before].iter().sum();
                blocks.extend(object_blocks(object, left, group.scale));
            }
        }
        for object in in_cells.into_values().flatten() {
            blocks.extend(object_blocks(object, 0.0, group.scale));
        }
        Ok(blocks)
    }

    /// The cell that can hold a picture completely, so that it stays next to its text.
    fn enclosing_cell(
        &self,
        object: &Floating,
        group: &ColumnGroup,
        rows: &[u32],
        merges: &[Range],
    ) -> Option<(u32, u32)> {
        let Content::Picture(picture) = &object.content else {
            return None;
        };
        let single = Range {
            top: object.row,
            left: object.col,
            bottom: object.row,
            right: object.col,
        };
        let range = merges
            .iter()
            .find(|m| m.contains(object.row, object.col))
            .unwrap_or(&single);
        let position = self.sheet.first_visible(range)?;
        let (sheet_rows, sheet_columns) = (&self.sheet.rows, &self.sheet.columns);
        let width = sheet_columns.offset(range.right + 1) - sheet_columns.offset(range.left);
        let height = sheet_rows.offset(range.bottom + 1) - sheet_rows.offset(range.top);
        let fits = picture.width_pt <= width - CELL_INSET_PT
            && picture.height_pt <= height + 2.0
            && rows.binary_search(&position.0).is_ok()
            && group.columns.binary_search(&position.1).is_ok();
        fits.then_some(position)
    }
}

fn too_many_cells() -> ConvertError {
    limit("XLSX workbook has more visible cells than the table limit")
}

#[derive(Clone, Copy)]
struct RowMerge {
    /// Some merged range of two or more rows includes this row.
    touched: bool,
    /// A merged range continues from the previous row, so the table cannot be cut here.
    crosses_from_above: bool,
}

fn merge_crossings(rows: &[u32], merges: &[Range]) -> Vec<RowMerge> {
    let mut covering = vec![0i32; rows.len() + 1];
    let mut crossing = vec![0i32; rows.len() + 1];
    for merge in merges {
        let first = rows.partition_point(|r| *r < merge.top);
        let after = rows.partition_point(|r| *r <= merge.bottom);
        if after > first + 1 {
            covering[first] += 1;
            covering[after] -= 1;
            crossing[first + 1] += 1;
            crossing[after] -= 1;
        }
    }
    let (mut covered, mut crossed) = (0, 0);
    covering
        .into_iter()
        .zip(crossing)
        .map(|(cover, cross)| {
            covered += cover;
            crossed += cross;
            RowMerge {
                touched: covered > 0,
                crosses_from_above: crossed > 0,
            }
        })
        .collect()
}

/// Cuts a sorted list before every line at which a new page starts.
fn split_at(lines: &[u32], breaks: &[u32]) -> Vec<Vec<u32>> {
    let mut parts: Vec<Vec<u32>> = Vec::new();
    let mut current: Vec<u32> = Vec::new();
    let mut breaks = breaks.iter().peekable();
    for &line in lines {
        let mut crossed = false;
        while breaks.next_if(|b| **b <= line).is_some() {
            crossed = true;
        }
        if crossed && !current.is_empty() {
            parts.push(std::mem::take(&mut current));
        }
        current.push(line);
    }
    parts.push(current);
    parts
}

/// Visible lines from `start` to the last used one, and whether a blank run was shortened.
fn visible_lines(
    axis: &Axis,
    start: u32,
    used: &BTreeSet<u32>,
    max_blank: usize,
) -> (Vec<u32>, bool) {
    let mut lines = Vec::new();
    let mut shortened = false;
    let mut next = start;
    for &line in used {
        let mut blank = Vec::new();
        while blank.len() <= max_blank
            && next < line
            && let Some(found) = axis.first_visible(next, line - 1)
        {
            blank.push(found);
            next = found + 1;
        }
        if blank.len() > max_blank {
            blank.truncate(1);
            shortened = true;
        }
        lines.extend(blank);
        if !axis.is_hidden(line) {
            lines.push(line);
        }
        next = line + 1;
    }
    (lines, shortened)
}
