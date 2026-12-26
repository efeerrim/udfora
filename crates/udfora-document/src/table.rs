use serde::{Deserialize, Serialize};

use crate::model::Block;
use crate::style::Color;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BorderStyle {
    #[default]
    None,
    Single,
    Double,
    Dashed,
    Dotted,
    Thick,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct BorderEdge {
    pub style: BorderStyle,
    pub width_pt: f64,
    pub color: Color,
}

impl Default for BorderEdge {
    fn default() -> Self {
        Self {
            style: BorderStyle::None,
            width_pt: 0.0,
            color: Color::BLACK,
        }
    }
}

impl BorderEdge {
    pub fn single(width_pt: f64, color: Color) -> Self {
        Self {
            style: BorderStyle::Single,
            width_pt,
            color,
        }
    }

    pub fn is_visible(&self) -> bool {
        self.style != BorderStyle::None && self.width_pt > 0.0
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
pub struct CellBorders {
    pub top: Option<BorderEdge>,
    pub right: Option<BorderEdge>,
    pub bottom: Option<BorderEdge>,
    pub left: Option<BorderEdge>,
}

impl CellBorders {
    pub fn all(edge: BorderEdge) -> Self {
        Self {
            top: Some(edge),
            right: Some(edge),
            bottom: Some(edge),
            left: Some(edge),
        }
    }

    pub fn none() -> Self {
        let edge = BorderEdge::default();
        Self::all(edge)
    }

    pub fn any_visible(&self) -> bool {
        [self.top, self.right, self.bottom, self.left]
            .into_iter()
            .flatten()
            .any(|e| e.is_visible())
    }

    pub fn all_visible(&self) -> bool {
        [self.top, self.right, self.bottom, self.left]
            .into_iter()
            .all(|e| e.is_some_and(|edge| edge.is_visible()))
    }

    pub fn is_asymmetric(&self) -> bool {
        let vis = [
            self.top.is_some_and(|e| e.is_visible()),
            self.right.is_some_and(|e| e.is_visible()),
            self.bottom.is_some_and(|e| e.is_visible()),
            self.left.is_some_and(|e| e.is_visible()),
        ];
        vis.iter().any(|&v| v) && !vis.iter().all(|&v| v)
    }

    pub fn effective_with_fallback(&self, fallback: &Self) -> Self {
        Self {
            top: self.top.or(fallback.top),
            right: self.right.or(fallback.right),
            bottom: self.bottom.or(fallback.bottom),
            left: self.left.or(fallback.left),
        }
    }

    /// Encodes visible borders using the bitmask verified against official UYAP Document Editor v5.4.20:
    /// - bit 0 (`1`): borderSpec enable flag (`spec=1` = none; when bit 0 is 0, UYAP draws all 4 sides)
    /// - bit 1 (`2`): top
    /// - bit 2 (`4`): right
    /// - bit 3 (`8`): bottom
    /// - bit 4 (`16`): left
    ///
    /// Example: all 4 sides = `31`, top+bottom = `11`, left+right = `21`, none = `1`.
    pub fn bitmask(&self) -> u32 {
        let mut mask = 1u32;
        if self.top.is_some_and(|e| e.is_visible()) {
            mask |= 2;
        }
        if self.right.is_some_and(|e| e.is_visible()) {
            mask |= 4;
        }
        if self.bottom.is_some_and(|e| e.is_visible()) {
            mask |= 8;
        }
        if self.left.is_some_and(|e| e.is_visible()) {
            mask |= 16;
        }
        mask
    }

    pub fn has_any_explicit_side(&self) -> bool {
        self.top.is_some() || self.right.is_some() || self.bottom.is_some() || self.left.is_some()
    }

    pub fn has_mixed_visible_styles(&self) -> bool {
        let mut first: Option<BorderEdge> = None;
        for edge in [self.top, self.right, self.bottom, self.left]
            .into_iter()
            .flatten()
        {
            if !edge.is_visible() {
                continue;
            }
            if let Some(ref f) = first {
                if f.style != edge.style
                    || f.color != edge.color
                    || (f.width_pt - edge.width_pt).abs() > 0.1
                {
                    return true;
                }
            } else {
                first = Some(edge);
            }
        }
        false
    }

    pub fn first_visible_edge(&self) -> Option<BorderEdge> {
        [self.top, self.right, self.bottom, self.left]
            .into_iter()
            .flatten()
            .find(|e| e.is_visible())
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
pub struct CellPadding {
    pub top_pt: Option<f64>,
    pub right_pt: Option<f64>,
    pub bottom_pt: Option<f64>,
    pub left_pt: Option<f64>,
}

impl CellPadding {
    pub fn has_any(&self) -> bool {
        [self.top_pt, self.right_pt, self.bottom_pt, self.left_pt]
            .into_iter()
            .flatten()
            .any(|v| v > 0.0)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum VerticalAlign {
    #[default]
    Top,
    Center,
    Bottom,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ColumnWidth {
    Points(f64),
    Percent(f64),
    Auto,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TableCell {
    pub grid_row: usize,
    pub grid_col: usize,
    pub row_span: usize,
    pub col_span: usize,
    pub borders: CellBorders,
    pub padding: CellPadding,
    pub vertical_align: VerticalAlign,
    pub background: Option<Color>,
    /// Supports paragraphs, nested tables, page breaks, or unsupported blocks.
    pub blocks: Vec<Block>,
}

impl TableCell {
    pub fn new(grid_row: usize, grid_col: usize, blocks: Vec<Block>) -> Self {
        Self {
            grid_row,
            grid_col,
            row_span: 1,
            col_span: 1,
            borders: CellBorders::default(),
            padding: CellPadding::default(),
            vertical_align: VerticalAlign::Top,
            background: None,
            blocks,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TableRow {
    pub name: Option<String>,
    pub is_header: bool,
    pub height_pt: Option<f64>,
    pub cells: Vec<TableCell>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Table {
    pub name: Option<String>,
    pub column_count: usize,
    pub column_widths: Vec<ColumnWidth>,
    pub default_borders: CellBorders,
    pub default_padding: CellPadding,
    pub rows: Vec<TableRow>,
}

impl Table {
    pub fn has_nested_tables(&self) -> bool {
        self.rows.iter().any(|row| {
            row.cells
                .iter()
                .any(|cell| cell.blocks.iter().any(|b| matches!(b, Block::Table(_))))
        })
    }

    pub fn merged_cell_count(&self) -> usize {
        self.rows
            .iter()
            .flat_map(|r| r.cells.iter())
            .filter(|c| c.row_span > 1 || c.col_span > 1)
            .count()
    }
}
