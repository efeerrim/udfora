use std::collections::HashSet;

use thiserror::Error;
use udfora_core::SecurityLimits;

use crate::model::{Block, Document, Inline, PageLayout};
use crate::table::Table;

#[derive(Debug, Error)]
pub enum ModelError {
    #[error("invalid page geometry: {0}")]
    InvalidPageLayout(String),

    #[error("invalid table structure: {0}")]
    InvalidTable(String),

    #[error("invalid image reference or dimensions: {0}")]
    InvalidImage(String),

    #[error("invalid measurement value: {0}")]
    InvalidMeasurement(String),

    #[error("model limit exceeded: {0}")]
    LimitExceeded(String),
}

pub fn validate_document_invariants(
    doc: &Document,
    limits: &SecurityLimits,
) -> Result<(), ModelError> {
    validate_page_layout(&doc.page_layout)?;

    let mut resource_ids = HashSet::with_capacity(doc.resources.len());
    for res in &doc.resources {
        if res.id.is_empty() {
            return Err(ModelError::InvalidImage("empty resource id".to_string()));
        }
        if !resource_ids.insert(res.id.as_str()) {
            return Err(ModelError::InvalidImage(format!(
                "duplicate resource id '{}'",
                res.id
            )));
        }
    }

    for h in &doc.headers {
        validate_blocks(&h.blocks, &resource_ids, limits, 0)?;
    }
    validate_blocks(&doc.body, &resource_ids, limits, 0)?;
    for f in &doc.footers {
        validate_blocks(&f.blocks, &resource_ids, limits, 0)?;
    }

    Ok(())
}

fn validate_page_layout(layout: &PageLayout) -> Result<(), ModelError> {
    let vals = [
        layout.width_pt,
        layout.height_pt,
        layout.margins.top_pt,
        layout.margins.right_pt,
        layout.margins.bottom_pt,
        layout.margins.left_pt,
        layout.header_offset_pt,
        layout.footer_offset_pt,
    ];
    if vals.iter().any(|v| !v.is_finite()) {
        return Err(ModelError::InvalidPageLayout(
            "non-finite page geometry value".to_string(),
        ));
    }
    if layout.width_pt <= 0.0 || layout.height_pt <= 0.0 {
        return Err(ModelError::InvalidPageLayout(
            "page dimensions must be positive".to_string(),
        ));
    }
    if layout.margins.top_pt < 0.0
        || layout.margins.right_pt < 0.0
        || layout.margins.bottom_pt < 0.0
        || layout.margins.left_pt < 0.0
    {
        return Err(ModelError::InvalidPageLayout(
            "page margins must be non-negative".to_string(),
        ));
    }
    if layout.margins.left_pt + layout.margins.right_pt >= layout.width_pt {
        return Err(ModelError::InvalidPageLayout(
            "horizontal margins exceed page width".to_string(),
        ));
    }
    if layout.margins.top_pt + layout.margins.bottom_pt >= layout.height_pt {
        return Err(ModelError::InvalidPageLayout(
            "vertical margins exceed page height".to_string(),
        ));
    }
    Ok(())
}

fn validate_blocks(
    blocks: &[Block],
    resources: &HashSet<&str>,
    limits: &SecurityLimits,
    depth: usize,
) -> Result<(), ModelError> {
    if depth > 32 {
        return Err(ModelError::LimitExceeded(
            "table nesting depth exceeded safety bound (32)".to_string(),
        ));
    }
    for block in blocks {
        match block {
            Block::Paragraph(p) => {
                for val in [
                    p.style.left_indent_pt,
                    p.style.right_indent_pt,
                    p.style.first_line_indent_pt,
                    p.style.hanging_indent_pt,
                    p.style.space_before_pt,
                    p.style.space_after_pt,
                ]
                .into_iter()
                .flatten()
                {
                    if !val.is_finite() {
                        return Err(ModelError::InvalidMeasurement(
                            "non-finite paragraph spacing or indent".to_string(),
                        ));
                    }
                }
                for inline in &p.inlines {
                    if let Inline::Image(img) = inline {
                        if !img.width_pt.is_finite()
                            || !img.height_pt.is_finite()
                            || img.width_pt <= 0.0
                            || img.height_pt <= 0.0
                        {
                            return Err(ModelError::InvalidImage(
                                "image dimensions must be finite and positive".to_string(),
                            ));
                        }
                        if !resources.contains(img.resource_id.as_str()) {
                            return Err(ModelError::InvalidImage(format!(
                                "image references missing resource '{}'",
                                img.resource_id
                            )));
                        }
                    }
                }
            }
            Block::Table(t) => validate_table(t, resources, limits, depth)?,
            Block::SectionBreak(layout) => validate_page_layout(layout)?,
            Block::PageBreak | Block::Unsupported(_) => {}
        }
    }
    Ok(())
}

fn validate_table(
    table: &Table,
    resources: &HashSet<&str>,
    limits: &SecurityLimits,
    depth: usize,
) -> Result<(), ModelError> {
    if table.column_count == 0 && !table.rows.is_empty() {
        return Err(ModelError::InvalidTable(
            "non-empty table has column_count = 0".to_string(),
        ));
    }
    if table.column_count > limits.max_table_columns {
        return Err(ModelError::LimitExceeded(format!(
            "table column_count {} exceeds security limit {}",
            table.column_count, limits.max_table_columns
        )));
    }

    let mut occupied = HashSet::new();
    let row_count = table.rows.len();

    for (ri, row) in table.rows.iter().enumerate() {
        if let Some(h) = row.height_pt
            && (!h.is_finite() || h < 0.0)
        {
            return Err(ModelError::InvalidTable(
                "invalid negative or non-finite row height".to_string(),
            ));
        }
        for cell in &row.cells {
            if cell.row_span == 0 || cell.col_span == 0 {
                return Err(ModelError::InvalidTable(
                    "cell row_span and col_span must be >= 1".to_string(),
                ));
            }
            if cell.row_span > limits.max_table_cells || cell.col_span > limits.max_table_columns {
                return Err(ModelError::LimitExceeded(
                    "cell span exceeds safe bounds".to_string(),
                ));
            }
            if cell.grid_row != ri {
                return Err(ModelError::InvalidTable(format!(
                    "cell grid_row {} does not match row index {}",
                    cell.grid_row, ri
                )));
            }
            let row_end = cell.grid_row.checked_add(cell.row_span).ok_or_else(|| {
                ModelError::InvalidTable("cell row_span integer overflow".to_string())
            })?;
            let col_end = cell.grid_col.checked_add(cell.col_span).ok_or_else(|| {
                ModelError::InvalidTable("cell col_span integer overflow".to_string())
            })?;
            if row_end > row_count {
                return Err(ModelError::InvalidTable(format!(
                    "cell at ({},{}) row_span {} exceeds table row count {}",
                    cell.grid_row, cell.grid_col, cell.row_span, row_count
                )));
            }
            if col_end > table.column_count {
                return Err(ModelError::InvalidTable(format!(
                    "cell at ({},{}) col_span {} exceeds table column_count {}",
                    cell.grid_row, cell.grid_col, cell.col_span, table.column_count
                )));
            }

            for r in cell.grid_row..row_end {
                for c in cell.grid_col..col_end {
                    if occupied.len() >= limits.max_table_cells {
                        return Err(ModelError::LimitExceeded(
                            "table cell occupancy exceeded security limit".to_string(),
                        ));
                    }
                    if !occupied.insert((r, c)) {
                        return Err(ModelError::InvalidTable(format!(
                            "overlapping merged table cells at grid ({r},{c})"
                        )));
                    }
                }
            }

            validate_blocks(&cell.blocks, resources, limits, depth + 1)?;
        }
    }

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::Paragraph;
    use crate::table::{TableCell, TableRow};

    #[test]
    fn detects_overlapping_merged_cells() {
        let mut doc = Document::default();
        let c1 = TableCell {
            row_span: 2,
            col_span: 1,
            ..TableCell::new(0, 0, vec![Block::Paragraph(Paragraph::from_text("A"))])
        };
        let c2 = TableCell::new(0, 1, vec![Block::Paragraph(Paragraph::from_text("B"))]);
        // Overlaps (1,0) covered by c1's rowspan
        let c3 = TableCell::new(1, 0, vec![Block::Paragraph(Paragraph::from_text("C"))]);
        let table = Table {
            name: None,
            column_count: 2,
            column_widths: vec![],
            default_borders: Default::default(),
            default_padding: Default::default(),
            rows: vec![
                TableRow {
                    name: None,
                    is_header: false,
                    height_pt: None,
                    cells: vec![c1, c2],
                },
                TableRow {
                    name: None,
                    is_header: false,
                    height_pt: None,
                    cells: vec![c3],
                },
            ],
        };
        doc.body.push(Block::Table(table));

        let err = validate_document_invariants(&doc, &SecurityLimits::default()).unwrap_err();
        assert!(matches!(err, ModelError::InvalidTable(_)));
    }
}
