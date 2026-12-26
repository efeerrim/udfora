//! Table layout: places cells on a grid the way browsers do, resolves borders and estimates
//! column widths.

use std::rc::Rc;

use udfora_core::CoreError;
use udfora_document::{
    Block, BorderEdge, CellBorders, CellPadding, Color, ColumnWidth, Inline, Table, TableCell,
    TableRow, VerticalAlign,
};

use super::convert::{Context, Converter};
use super::dom::{Element, NodeId};
use super::flow::Flow;
use super::report;
use super::style::{
    BOTTOM, Backdrop, Display, LEFT, Length, PT_PER_PX, RIGHT, Style, TOP, legacy_length,
};
use crate::error::Result;

/// HTML allows no more columns per cell than this.
const MAX_COL_SPAN: usize = 1000;
/// Raw grid width before unused columns are merged away.
const MAX_GRID_COLUMNS: usize = 8192;

struct SourceRow {
    node: NodeId,
    style: Rc<Style>,
    is_header: bool,
    /// Index of the first row after this row's group; cells cannot span past it.
    group_end: usize,
}

struct SourceCell {
    node: NodeId,
    style: Style,
    row: usize,
    column: usize,
    rows: usize,
    columns: usize,
}

/// What the legacy `border`, `rules` and `cellpadding` attributes ask for.
struct TableHints {
    frame: Option<BorderEdge>,
    inner_vertical: bool,
    inner_horizontal: bool,
    edge: BorderEdge,
    padding: Option<f64>,
}

impl Converter<'_> {
    pub(super) fn table(
        &mut self,
        node: NodeId,
        element: &Element,
        style: &Style,
        context: &Context,
        flow: &mut Flow,
    ) -> Result<()> {
        let line = self.dom.line(node);
        if context.block.left > 1.0
            || matches!(element.attr("align"), Some(a) if !a.trim().eq_ignore_ascii_case("left"))
        {
            self.report.add(report::TABLE_POSITION_LOST, line);
        }

        let mut captions_below = Vec::new();
        let mut column_nodes = Vec::new();
        let mut rows = self.collect_rows(
            node,
            style,
            context,
            flow,
            &mut captions_below,
            &mut column_nodes,
        )?;
        let cells = self.place_cells(&rows, line)?;
        let (cells, column_map, column_count) = self.compress_grid(cells, &mut rows)?;
        if column_count > 0 {
            let widths = self.column_lengths(&column_nodes, &column_map, column_count)?;
            let table = self.build_table(element, style, context, &rows, cells, &widths)?;
            flow.push_table(table, &context.block);
        }
        for caption in captions_below {
            self.caption(caption, style, context, flow)?;
        }
        Ok(())
    }

    fn caption(
        &mut self,
        node: NodeId,
        style: &Style,
        context: &Context,
        flow: &mut Flow,
    ) -> Result<()> {
        flow.finish_line();
        self.element(node, style, context, flow)
    }

    fn collect_rows(
        &mut self,
        table: NodeId,
        table_style: &Style,
        context: &Context,
        flow: &mut Flow,
        captions_below: &mut Vec<NodeId>,
        columns: &mut Vec<NodeId>,
    ) -> Result<Vec<SourceRow>> {
        let dom = self.dom;
        let table_style = Rc::new(table_style.clone());
        let mut head: Vec<SourceRow> = Vec::new();
        let mut foot: Vec<SourceRow> = Vec::new();
        let mut body: Vec<SourceRow> = Vec::new();
        for child in dom.children(table) {
            let Some(element) = dom.element(child) else {
                continue;
            };
            match element.name.as_str() {
                "caption" => {
                    let style = self.styler.compute(child, &table_style, self.report)?;
                    if style.caption_below {
                        captions_below.push(child);
                    } else {
                        self.caption(child, &table_style, context, flow)?;
                    }
                }
                "colgroup" => {
                    let before = columns.len();
                    columns.extend(
                        dom.children(child)
                            .filter(|id| dom.element(*id).is_some_and(|e| e.is_html("col"))),
                    );
                    if columns.len() == before {
                        columns.push(child);
                    }
                }
                "col" => columns.push(child),
                "thead" | "tbody" | "tfoot" => {
                    let style = self.styler.compute(child, &table_style, self.report)?;
                    if style.display == Display::None {
                        self.note_hidden(child);
                        continue;
                    }
                    let style = Rc::new(style);
                    let is_header = element.name == "thead";
                    let mut group = Vec::new();
                    for row in dom.children(child) {
                        if dom.element(row).is_some_and(|e| e.is_html("tr")) {
                            self.collect_row(row, &style, is_header, &mut group)?;
                        }
                    }
                    let target = match element.name.as_str() {
                        "thead" if head.is_empty() => &mut head,
                        "tfoot" if foot.is_empty() => &mut foot,
                        _ => &mut body,
                    };
                    append_group(target, group);
                }
                "tr" => {
                    let mut group = Vec::new();
                    self.collect_row(child, &table_style, false, &mut group)?;
                    append_group(&mut body, group);
                }
                _ => self.element(child, &table_style, context, flow)?,
            }
        }
        append_section(&mut head, body);
        append_section(&mut head, foot);
        Ok(head)
    }

    fn collect_row(
        &mut self,
        node: NodeId,
        group_style: &Rc<Style>,
        is_header: bool,
        rows: &mut Vec<SourceRow>,
    ) -> Result<()> {
        let style = self.styler.compute(node, group_style, self.report)?;
        if style.display == Display::None {
            self.note_hidden(node);
            return Ok(());
        }
        rows.push(SourceRow {
            node,
            style: Rc::new(style),
            is_header,
            group_end: 0,
        });
        Ok(())
    }

    /// The standard's "algorithm for processing rows": every cell takes the first free slot.
    fn place_cells(&mut self, rows: &[SourceRow], line: u32) -> Result<Vec<SourceCell>> {
        let dom = self.dom;
        let mut cells = Vec::new();
        // For each column: number of further rows covered by a cell from above.
        let mut covered: Vec<usize> = Vec::new();
        for (index, row) in rows.iter().enumerate() {
            let mut column = 0;
            for node in dom.children(row.node) {
                let Some(element) = dom.element(node) else {
                    continue;
                };
                if !element.is_html("td") && !element.is_html("th") {
                    continue;
                }
                let style = self.styler.compute(node, &row.style, self.report)?;
                if style.display == Display::None {
                    self.note_hidden(node);
                    continue;
                }
                while covered.get(column).is_some_and(|c| *c > 0) {
                    column += 1;
                }
                let span = |name: &str| {
                    element
                        .attr(name)
                        .and_then(|v| v.trim().parse::<usize>().ok())
                };
                let wanted = span("colspan").filter(|n| *n > 0).unwrap_or(1);
                let columns = wanted.min(MAX_COL_SPAN);
                let free = (column..column + columns)
                    .take_while(|c| covered.get(*c).is_none_or(|n| *n == 0))
                    .count()
                    .max(1);
                let available_rows = row.group_end - index;
                let wanted_rows = match span("rowspan") {
                    Some(0) => available_rows,
                    other => other.unwrap_or(1),
                };
                if free < columns || wanted_rows > available_rows {
                    self.report.add(report::TABLE_SPAN_ADJUSTED, line);
                }
                let row_count = wanted_rows.min(available_rows);
                let end = column + free;
                if end > MAX_GRID_COLUMNS {
                    return Err(CoreError::SecurityLimitExceeded(format!(
                        "HTML table is wider than {MAX_GRID_COLUMNS} columns"
                    ))
                    .into());
                }
                if covered.len() < end {
                    covered.resize(end, 0);
                }
                covered[column..end].fill(row_count);
                cells.push(SourceCell {
                    node,
                    style,
                    row: index,
                    column,
                    rows: row_count,
                    columns: free,
                });
                column = end;
            }
            for count in &mut covered {
                *count = count.saturating_sub(1);
            }
        }
        Ok(cells)
    }

    /// Merges away grid lines at which no cell starts. `colspan="1000"` for "the whole width" and
    /// rows that only continue cells from above are common and carry no information.
    ///
    /// Returns the cells, the new index of every old column and the new column count.
    fn compress_grid(
        &self,
        mut cells: Vec<SourceCell>,
        rows: &mut Vec<SourceRow>,
    ) -> Result<(Vec<SourceCell>, Vec<usize>, usize)> {
        let width = cells.iter().map(|c| c.column + c.columns).max();
        let mut column_starts = vec![false; width.unwrap_or(0)];
        let mut row_starts = vec![false; rows.len()];
        for cell in &cells {
            column_starts[cell.column] = true;
            row_starts[cell.row] = true;
        }
        let columns_before = running_count(&column_starts);
        let rows_before = running_count(&row_starts);
        for cell in &mut cells {
            let end = columns_before[cell.column + cell.columns];
            cell.column = columns_before[cell.column];
            cell.columns = end - cell.column;
            let end = rows_before[cell.row + cell.rows];
            cell.row = rows_before[cell.row];
            cell.rows = end - cell.row;
        }
        let mut keep = row_starts.iter();
        rows.retain(|_| keep.next().copied().unwrap_or(false));

        let column_count = columns_before.last().copied().unwrap_or(0);
        if column_count > self.limits.max_table_columns {
            return Err(CoreError::SecurityLimitExceeded(format!(
                "HTML table has more than {} columns",
                self.limits.max_table_columns
            ))
            .into());
        }
        if rows.len().saturating_mul(column_count) > self.limits.max_table_cells {
            return Err(CoreError::SecurityLimitExceeded(format!(
                "HTML table has more than {} cells",
                self.limits.max_table_cells
            ))
            .into());
        }
        Ok((cells, columns_before, column_count))
    }

    /// Widths given by `<col>` elements for the final columns.
    fn column_lengths(
        &mut self,
        nodes: &[NodeId],
        column_map: &[usize],
        count: usize,
    ) -> Result<Vec<Option<Length>>> {
        let mut lengths: Vec<Option<Length>> = vec![None; count];
        let root = self.styler.root();
        let mut column = 0;
        for node in nodes {
            let Some(element) = self.dom.element(*node) else {
                continue;
            };
            let span = element
                .attr("span")
                .and_then(|v| v.trim().parse::<usize>().ok())
                .unwrap_or(1)
                .clamp(1, MAX_COL_SPAN);
            let width = self.styler.compute(*node, &root, self.report)?.width;
            for _ in 0..span {
                // Columns that were merged away add their width to the one before them.
                let (Some(from), Some(to)) = (column_map.get(column), column_map.get(column + 1))
                else {
                    return Ok(lengths);
                };
                let index = if from < to {
                    *from
                } else {
                    from.saturating_sub(1)
                };
                if let Some(slot) = lengths.get_mut(index) {
                    *slot = match (*slot, width) {
                        (Some(Length::Points(a)), Some(Length::Points(b))) => {
                            Some(Length::Points(a + b))
                        }
                        (Some(Length::Percent(a)), Some(Length::Percent(b))) => {
                            Some(Length::Percent(a + b))
                        }
                        (None, width) if from < to => width,
                        (slot, _) => slot,
                    };
                }
                column += 1;
            }
        }
        Ok(lengths)
    }

    fn build_table(
        &mut self,
        element: &Element,
        style: &Style,
        context: &Context,
        rows: &[SourceRow],
        cells: Vec<SourceCell>,
        column_lengths: &[Option<Length>],
    ) -> Result<Table> {
        let column_count = column_lengths.len();
        let hints = TableHints::new(element);
        let full = context.block.width;
        let mut widths = WidthPlan::new(column_lengths);
        let mut table_rows: Vec<TableRow> = rows
            .iter()
            .map(|row| TableRow {
                name: None,
                is_header: row.is_header,
                height_pt: points(row.style.height),
                cells: Vec::new(),
            })
            .collect();

        for cell in cells {
            let row_style = &rows[cell.row].style;
            let padding = cell_padding(&cell.style, &hints);
            let estimate = match cell.style.width {
                Some(length) => length.resolve(full),
                None => full * cell.columns as f64 / column_count as f64,
            };
            let mut flow = Flow::default();
            let inner = context.cell(&cell.style, estimate.clamp(20.0, full.max(20.0)));
            self.children(cell.node, &cell.style, &inner, &mut flow)?;
            flow.flush_marker(&inner.block);
            let mut blocks = flow.finish();
            widths.add_cell(&cell, &padding, &blocks);
            if blocks.is_empty() {
                blocks.push(Flow::empty_line(&inner.block));
            }

            let edges = CellEdges {
                first_column: cell.column == 0,
                last_column: cell.column + cell.columns == column_count,
                first_row: cell.row == 0,
                last_row: cell.row + cell.rows == rows.len(),
            };
            let borders = resolve_borders(&cell.style, row_style, style, &hints, &edges);
            if cell.rows == 1
                && let Some(height) = points(cell.style.height)
            {
                let row = &mut table_rows[cell.row].height_pt;
                *row = Some(row.map_or(height, |h| h.max(height)));
            }
            let background = match cell.style.backdrop {
                Backdrop::Cell(color) if color != Color::WHITE => Some(color),
                _ => None,
            };
            table_rows[cell.row].cells.push(TableCell {
                grid_row: cell.row,
                grid_col: cell.column,
                row_span: cell.rows,
                col_span: cell.columns,
                borders,
                padding,
                vertical_align: cell.style.cell_align.unwrap_or(VerticalAlign::Center),
                background,
                blocks,
            });
        }
        fill_gaps(&mut table_rows, column_count);

        Ok(Table {
            name: None,
            column_count,
            column_widths: widths.solve(style.width, full),
            default_borders: CellBorders::default(),
            default_padding: CellPadding::default(),
            rows: table_rows,
        })
    }
}

fn append_group(rows: &mut Vec<SourceRow>, mut group: Vec<SourceRow>) {
    let end = rows.len() + group.len();
    for row in &mut group {
        row.group_end = end;
    }
    rows.append(&mut group);
}

fn append_section(rows: &mut Vec<SourceRow>, mut section: Vec<SourceRow>) {
    let offset = rows.len();
    for row in &mut section {
        row.group_end += offset;
    }
    rows.append(&mut section);
}

/// `result[i]` is the number of `true` values before index `i`; one entry longer than the input.
fn running_count(flags: &[bool]) -> Vec<usize> {
    let mut count = 0;
    let mut result = Vec::with_capacity(flags.len() + 1);
    result.push(0);
    for flag in flags {
        count += usize::from(*flag);
        result.push(count);
    }
    result
}

fn points(length: Option<Length>) -> Option<f64> {
    match length {
        Some(Length::Points(pt)) if pt > 0.0 => Some(pt),
        _ => None,
    }
}

impl TableHints {
    fn new(element: &Element) -> Self {
        let color = element
            .attr("bordercolor")
            .and_then(super::colors::parse_legacy_color)
            .unwrap_or(Color::BLACK);
        let width = element.attr("border").map_or(0.0, |v| {
            let v = v.trim();
            // `border` without a number means one pixel.
            v.trim_end_matches("px")
                .trim()
                .parse::<f64>()
                .unwrap_or(1.0)
                * PT_PER_PX
        });
        let has_border = width.is_finite() && width > 0.0;
        let rules = element.attr("rules").map(str::to_ascii_lowercase);
        let (inner_vertical, inner_horizontal) = match rules.as_deref().map(str::trim) {
            Some("none" | "groups") => (false, false),
            Some("rows") => (false, true),
            Some("cols") => (true, false),
            Some("all") => (true, true),
            _ => (has_border, has_border),
        };
        Self {
            frame: has_border.then(|| BorderEdge::single(width.clamp(PT_PER_PX, 6.0), color)),
            inner_vertical,
            inner_horizontal,
            edge: BorderEdge::single(PT_PER_PX, color),
            padding: match element.attr("cellpadding").and_then(legacy_length) {
                Some(Length::Points(pt)) => Some(pt),
                _ => None,
            },
        }
    }
}

struct CellEdges {
    first_column: bool,
    last_column: bool,
    first_row: bool,
    last_row: bool,
}

impl CellEdges {
    fn is_outer(&self, side: usize) -> bool {
        match side {
            TOP => self.first_row,
            RIGHT => self.last_column,
            BOTTOM => self.last_row,
            _ => self.first_column,
        }
    }
}

/// Every cell carries its complete borders: the document model has no separate table frame.
fn resolve_borders(
    cell: &Style,
    row: &Style,
    table: &Style,
    hints: &TableHints,
    edges: &CellEdges,
) -> CellBorders {
    let edge = |side: usize| {
        let outer = edges.is_outer(side);
        let own = cell.border(side);
        let mut edge = if cell.borders[side].style.is_some() {
            own
        } else {
            let hinted = match side {
                TOP | BOTTOM => hints.inner_horizontal,
                _ => hints.inner_vertical,
            };
            if hinted && !(outer && hints.frame.is_none()) {
                hints.edge
            } else {
                own
            }
        };
        if !edge.is_visible() && cell.borders[side].style.is_none() && table.collapse_borders {
            let touches_row = matches!(side, TOP | BOTTOM) || outer;
            if touches_row {
                edge = row.border(side);
            }
        }
        if !edge.is_visible() && outer {
            let frame = table.border(side);
            if table.borders[side].style.is_some() {
                edge = frame;
            } else if let Some(frame) = hints.frame {
                edge = frame;
            }
        }
        Some(edge)
    };
    CellBorders {
        top: edge(TOP),
        right: edge(RIGHT),
        bottom: edge(BOTTOM),
        left: edge(LEFT),
    }
}

/// Padding set by the page. The browser default of one pixel is left to the writer.
fn cell_padding(style: &Style, hints: &TableHints) -> CellPadding {
    let side = |side: usize| style.author_padding(side).or(hints.padding);
    CellPadding {
        top_pt: side(TOP),
        right_pt: side(RIGHT),
        bottom_pt: side(BOTTOM),
        left_pt: side(LEFT),
    }
}

/// Rows may be shorter than the table. UYAP needs a cell in every slot, so the missing ones are
/// added without borders, which is how a browser shows them.
fn fill_gaps(rows: &mut [TableRow], column_count: usize) {
    let mut covered = vec![0usize; column_count];
    for (index, row) in rows.iter_mut().enumerate() {
        for cell in &row.cells {
            covered[cell.grid_col..cell.grid_col + cell.col_span].fill(cell.row_span);
        }
        let mut column = 0;
        while column < column_count {
            let gap = covered[column..].iter().take_while(|c| **c == 0).count();
            if gap > 0 {
                let filler = Block::Paragraph(udfora_document::Paragraph {
                    style_name: Some("hvl-default".to_string()),
                    ..Default::default()
                });
                row.cells.push(TableCell {
                    col_span: gap,
                    borders: CellBorders::none(),
                    ..TableCell::new(index, column, vec![filler])
                });
            }
            column += gap.max(1);
        }
        row.cells.sort_by_key(|c| c.grid_col);
        for count in &mut covered {
            *count = count.saturating_sub(1);
        }
    }
}

// ---- column widths ---------------------------------------------------------------------------

/// Approximates the browser's automatic table layout from estimated text widths.
struct WidthPlan {
    fixed: Vec<Option<Length>>,
    /// Narrowest usable width: the longest word or image of the column.
    min: Vec<f64>,
    /// Width at which nothing in the column wraps.
    max: Vec<f64>,
}

impl WidthPlan {
    fn new(fixed: &[Option<Length>]) -> Self {
        Self {
            fixed: fixed.to_vec(),
            min: vec![4.0; fixed.len()],
            max: vec![4.0; fixed.len()],
        }
    }

    fn add_cell(&mut self, cell: &SourceCell, padding: &CellPadding, blocks: &[Block]) {
        let extra = padding.left_pt.unwrap_or(2.0) + padding.right_pt.unwrap_or(2.0) + 2.0;
        let (min, max) = measure(blocks);
        let range = cell.column..cell.column + cell.columns;
        let share = cell.columns as f64;
        if cell.columns == 1
            && let Some(width) = cell.style.width.filter(|w| w.resolve(1.0) > 0.0)
        {
            let slot = &mut self.fixed[cell.column];
            *slot = match (*slot, width) {
                (Some(Length::Points(a)), Length::Points(b)) => Some(Length::Points(a.max(b))),
                (Some(existing), _) => Some(existing),
                (None, width) => Some(width),
            };
        }
        for column in range {
            self.min[column] = self.min[column].max((min + extra) / share);
            self.max[column] = self.max[column].max((max + extra) / share);
        }
    }

    fn solve(mut self, table_width: Option<Length>, full: f64) -> Vec<ColumnWidth> {
        let count = self.fixed.len();
        let limit = full / 2.0;
        for column in 0..count {
            self.min[column] = self.min[column].min(limit);
            self.max[column] = self.max[column].max(self.min[column]);
        }
        let all_points: Option<Vec<f64>> = self.fixed.iter().map(|w| points(*w)).collect();
        if let (Some(widths), None) = (&all_points, table_width) {
            return widths.iter().map(|w| ColumnWidth::Points(*w)).collect();
        }

        let total = match table_width.map(|w| w.resolve(full)) {
            Some(width) if width > 0.0 => width.min(full.max(1.0) * 2.0),
            _ => {
                let wanted: f64 = (0..count)
                    .map(|c| match self.fixed[c] {
                        Some(Length::Points(pt)) => pt,
                        _ => self.max[c],
                    })
                    .sum();
                let has_percent = self
                    .fixed
                    .iter()
                    .any(|w| matches!(w, Some(Length::Percent(_))));
                if has_percent { full } else { wanted.min(full) }
            }
        };

        let mut widths = vec![0.0; count];
        let mut automatic = Vec::new();
        let mut used = 0.0;
        for column in 0..count {
            match self.fixed[column] {
                Some(length) if length.resolve(total) > 0.0 => {
                    widths[column] = length.resolve(total);
                    used += widths[column];
                }
                _ => automatic.push(column),
            }
        }
        let rest = (total - used).max(0.0);
        let min: f64 = automatic.iter().map(|c| self.min[*c]).sum();
        let max: f64 = automatic.iter().map(|c| self.max[*c]).sum();
        for column in &automatic {
            let (low, high) = (self.min[*column], self.max[*column]);
            widths[*column] = if rest <= min {
                low
            } else if rest >= max {
                rest * high / max
            } else {
                low + (high - low) * (rest - min) / (max - min)
            };
        }
        let sum: f64 = widths.iter().sum();
        let scale = if sum > 0.0 { total / sum } else { 1.0 };
        let is_relative = !matches!(table_width, Some(Length::Points(_)));
        widths
            .into_iter()
            .map(|w| {
                let w = w * scale;
                if is_relative && (total - full).abs() < 0.5 {
                    // Lets a table that fills its container do so whatever its final width is.
                    ColumnWidth::Percent(w / total * 100.0)
                } else {
                    ColumnWidth::Points(w)
                }
            })
            .collect()
    }
}

/// Estimated narrowest and widest line of some blocks, in points.
fn measure(blocks: &[Block]) -> (f64, f64) {
    let (mut min, mut max) = (0.0f64, 0.0f64);
    for block in blocks {
        match block {
            Block::Paragraph(p) => {
                let indent = p.style.left_indent_pt.unwrap_or(0.0)
                    + p.style.right_indent_pt.unwrap_or(0.0)
                    + p.style.first_line_indent_pt.unwrap_or(0.0);
                let default_size = p.default_text_style.font_size_pt.unwrap_or(12.0);
                let (mut word, mut line) = (0.0f64, 0.0f64);
                let mut add_text = |text: &str, size: f64, bold: bool| {
                    for c in text.chars() {
                        let width = char_width(c) * size * if bold { 1.06 } else { 1.0 };
                        word = if c == ' ' { 0.0 } else { word + width };
                        line += width;
                        min = min.max(word + indent);
                        max = max.max(line + indent);
                    }
                };
                let mut images = 0.0f64;
                for inline in &p.inlines {
                    match inline {
                        Inline::TextRun(run) => add_text(
                            &run.text,
                            run.style.font_size_pt.unwrap_or(default_size),
                            run.style.bold == Some(true),
                        ),
                        Inline::Hyperlink(link) => {
                            for run in &link.runs {
                                add_text(
                                    &run.text,
                                    run.style.font_size_pt.unwrap_or(default_size),
                                    run.style.bold == Some(true),
                                );
                            }
                        }
                        Inline::Tab => add_text("    ", default_size, false),
                        Inline::Image(image) => images = images.max(image.width_pt),
                        Inline::Unsupported(u) => {
                            add_text(
                                u.fallback_text.as_deref().unwrap_or_default(),
                                default_size,
                                false,
                            );
                        }
                        Inline::LineBreak => {}
                        Inline::Field(f) => add_text(&f.display_text, default_size, false),
                    }
                }
                min = min.max(images + indent);
                max = max.max(images + indent);
            }
            Block::Table(table) => {
                let points: f64 = table
                    .column_widths
                    .iter()
                    .map(|w| match w {
                        ColumnWidth::Points(pt) => *pt,
                        _ => 40.0,
                    })
                    .sum();
                min = min.max(points);
                max = max.max(points);
            }
            _ => {}
        }
    }
    (min, max)
}

/// Average advance width of a serif font as a fraction of the font size.
fn char_width(c: char) -> f64 {
    match c {
        'i' | 'l' | 'ı' | 'j' | 't' | 'f' | 'I' | '.' | ',' | ';' | ':' | '\'' | '|' | '!' => 0.3,
        ' ' | '\u{A0}' | '-' | '(' | ')' | '/' => 0.3,
        'm' | 'w' | 'M' | 'W' => 0.8,
        c if c.is_uppercase() => 0.68,
        c if c.is_ascii() => 0.5,
        c if (c as u32) >= 0x2E80 => 1.0,
        _ => 0.52,
    }
}
