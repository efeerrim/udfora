//! Reads one worksheet part into a sparse model without interpreting or laying it out.

use std::collections::BTreeMap;

use roxmltree::Node;
use udfora_document::{PageLayout, PageMargins, PageOrientation};

use super::calendar::serial_from_iso;
use super::findings::{self, Report};
use super::package::{
    Package, attribute, child, decode_escapes, elements, integer, invalid, is_true, limit, number,
    relation_id,
};
use super::refs::{Axis, MAX_COLUMNS, MAX_ROWS, Range, Span, parse_cell};
use super::styles::{CellStyle, Colors, Font, Styles};
use crate::error::Result;

const POINTS_PER_INCH: f64 = 72.0;
const POINTS_PER_PIXEL: f64 = 0.75;
/// Excel allows at most 1026 manual breaks in each direction.
const MAX_MANUAL_BREAKS: usize = 1026;

#[derive(Debug, Clone, PartialEq)]
pub(super) struct Run {
    pub text: String,
    /// `None` uses the font of the cell.
    pub font: Option<Font>,
}

pub(super) type RichText = Vec<Run>;

#[derive(Debug, Clone, PartialEq)]
pub(super) enum Value {
    Blank,
    Number(f64),
    Shared(usize),
    Text(RichText),
    Bool(bool),
    /// Always the English code (`#N/A`); Excel translates it on screen.
    ErrorCode(String),
    /// The formula has no stored result, and formulas are never evaluated here.
    MissingResult,
    /// The stored value contradicts its declared type.
    Unreadable(String),
    /// A picture or data card placed in the cell; only an error code is stored next to it.
    EmbeddedObject,
}

#[derive(Debug, Clone, PartialEq)]
pub(super) struct Cell {
    pub style: usize,
    pub value: Value,
}

#[derive(Debug, Clone, PartialEq)]
pub(super) struct Link {
    pub range: Range,
    pub relation: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub(super) struct HeaderFooterCodes {
    pub header: String,
    pub footer: String,
}

#[derive(Debug, Clone)]
pub(super) struct PrintSetup {
    pub layout: PageLayout,
    pub scale: f64,
    /// Pages across and down; zero means as many as needed.
    pub fit: Option<(u32, u32)>,
    pub gridlines: bool,
    pub prints_comments: bool,
    pub odd: HeaderFooterCodes,
    pub first: Option<HeaderFooterCodes>,
    pub even: Option<HeaderFooterCodes>,
    /// Zero-based index of the first row after each manual break.
    pub row_breaks: Vec<u32>,
    pub column_breaks: Vec<u32>,
}

pub(super) struct Sheet {
    pub cells: BTreeMap<(u32, u32), Cell>,
    pub rows: Axis,
    pub columns: Axis,
    /// Heights the user fixed by hand; automatic heights are left to the output.
    pub fixed_heights: BTreeMap<u32, f64>,
    row_styles: BTreeMap<u32, usize>,
    column_styles: Vec<(u32, u32, usize)>,
    pub merges: Vec<Range>,
    pub links: Vec<Link>,
    pub print: PrintSetup,
    pub show_zeros: bool,
    pub has_formulas: bool,
    /// Relationship ids of drawing parts.
    pub drawings: Vec<String>,
}

impl Sheet {
    pub fn style_at<'s>(&self, (row, col): (u32, u32), styles: &'s Styles) -> &'s CellStyle {
        self.cells
            .get(&(row, col))
            .map(|c| c.style)
            .or_else(|| self.inherited_style(row, col))
            .and_then(|index| styles.cell(index))
            .unwrap_or_else(|| styles.fallback_cell())
    }

    /// First visible cell of a merged range, where its content appears.
    pub fn first_visible(&self, range: &Range) -> Option<(u32, u32)> {
        Some((
            self.rows.first_visible(range.top, range.bottom)?,
            self.columns.first_visible(range.left, range.right)?,
        ))
    }

    /// Style of a cell the file does not store: its row wins over its column.
    fn inherited_style(&self, row: u32, col: u32) -> Option<usize> {
        self.row_styles.get(&row).copied().or_else(|| {
            let started = self
                .column_styles
                .partition_point(|(first, _, _)| *first <= col);
            let (_, last, style) = self.column_styles[started.checked_sub(1)?];
            (col <= last).then_some(style)
        })
    }

    pub fn parse(
        package: &Package<'_>,
        part: &str,
        styles: &Styles,
        colors: &Colors<'_>,
        date1904: bool,
        report: &mut Report<'_>,
    ) -> Result<Self> {
        let text = package
            .text(part)?
            .ok_or_else(|| invalid(format!("missing worksheet part {part}")))?;
        let xml = package.parse(text, part)?;
        let root = xml.root_element();
        note_special_content(root, styles, report);

        let format = child(root, "sheetFormatPr");
        let digit_px = max_digit_width_px(styles.default_font());
        let default_width_px = match format.and_then(|f| number(f, "defaultColWidth")) {
            Some(chars) => width_px(chars, digit_px),
            None => {
                let base = format.and_then(|f| integer(f, "baseColWidth")).unwrap_or(8);
                // Excel pads the default column and rounds it up to a multiple of eight pixels.
                let padded =
                    f64::from(base.min(255)) * digit_px + 2.0 * (digit_px / 4.0).ceil() + 1.0;
                (padded / 8.0).ceil() * 8.0
            }
        };
        let hidden_by_default = format.is_some_and(|f| is_true(f, "zeroHeight"));
        let default_height = match format.and_then(|f| number(f, "defaultRowHeight")) {
            _ if hidden_by_default => 0.0,
            Some(height) => height.clamp(0.0, 409.5),
            None => 15.0,
        };

        let mut column_styles = Vec::new();
        let mut column_spans = Vec::new();
        for col in child(root, "cols").into_iter().flat_map(elements) {
            let (Some(min), Some(max)) = (integer(col, "min"), integer(col, "max")) else {
                continue;
            };
            let max = max.min(MAX_COLUMNS);
            if min == 0 || min > max {
                return Err(invalid("invalid column range"));
            }
            let width = number(col, "width").map_or(default_width_px, |w| width_px(w, digit_px));
            let hidden = is_true(col, "hidden");
            column_spans.push(Span {
                start: min - 1,
                end: max,
                size_pt: if hidden {
                    0.0
                } else {
                    width * POINTS_PER_PIXEL
                },
            });
            if let Some(style) = integer(col, "style") {
                column_styles.push((min - 1, max - 1, style as usize));
            }
        }

        column_styles.sort_unstable();
        let mut sheet = Self {
            cells: BTreeMap::new(),
            rows: Axis::new(default_height, Vec::new())?,
            columns: Axis::new(default_width_px * POINTS_PER_PIXEL, column_spans)?,
            fixed_heights: BTreeMap::new(),
            row_styles: BTreeMap::new(),
            column_styles,
            merges: Vec::new(),
            links: Vec::new(),
            print: print_setup(root, report)?,
            show_zeros: child(root, "sheetViews")
                .into_iter()
                .flat_map(elements)
                .next()
                .is_none_or(|v| v.attribute("showZeros").is_none() || is_true(v, "showZeros")),
            has_formulas: false,
            drawings: elements(root)
                .filter(|n| n.tag_name().name() == "drawing")
                .filter_map(|n| relation_id(n, "id").map(str::to_string))
                .collect(),
        };
        if let Some(data) = child(root, "sheetData") {
            sheet.parse_rows(data, colors, default_height, date1904, report)?;
        }
        for merge in child(root, "mergeCells").into_iter().flat_map(elements) {
            let range = merge.attribute("ref").and_then(Range::parse);
            let range = range.ok_or_else(|| invalid("invalid merged range"))?;
            if !range.is_single_cell() {
                sheet.merges.push(range);
            }
        }
        for link in child(root, "hyperlinks").into_iter().flat_map(elements) {
            let Some(range) = link.attribute("ref").and_then(Range::parse) else {
                report.note(&findings::LINK_DROPPED, "hyperlinks");
                continue;
            };
            sheet.links.push(Link {
                range,
                relation: relation_id(link, "id").map(str::to_string),
            });
        }
        Ok(sheet)
    }

    fn parse_rows(
        &mut self,
        data: Node<'_, '_>,
        colors: &Colors<'_>,
        default_height: f64,
        date1904: bool,
        report: &mut Report<'_>,
    ) -> Result<()> {
        let mut spans = Vec::new();
        let mut next_row = 0u32;
        for node in elements(data).filter(|n| n.tag_name().name() == "row") {
            let row = match node.attribute("r") {
                Some(r) => r
                    .trim()
                    .parse::<u32>()
                    .ok()
                    .and_then(|r| r.checked_sub(1))
                    .ok_or_else(|| invalid("invalid row number"))?,
                None => next_row,
            };
            if row >= MAX_ROWS {
                return Err(invalid("row number is outside the sheet"));
            }
            next_row = row + 1;

            let height = number(node, "ht").map(|h| h.clamp(0.0, 409.5));
            let hidden = is_true(node, "hidden");
            // A listed row is visible even when `zeroHeight` hides the unlisted ones.
            let size_pt = match height {
                _ if hidden => 0.0,
                Some(height) => height,
                None if default_height > 0.0 => default_height,
                None => 15.0,
            };
            spans.push(Span {
                start: row,
                end: row + 1,
                size_pt,
            });
            if is_true(node, "customHeight") && size_pt > 0.0 {
                self.fixed_heights.insert(row, size_pt);
            }
            if is_true(node, "customFormat")
                && let Some(style) = integer(node, "s")
            {
                self.row_styles.insert(row, style as usize);
            }

            let mut next_col = 0u32;
            for cell in elements(node).filter(|n| n.tag_name().name() == "c") {
                let position = match cell.attribute("r") {
                    Some(name) => {
                        parse_cell(name).ok_or_else(|| invalid("invalid cell reference"))?
                    }
                    None => (row, next_col),
                };
                if position.0 != row || position.1 >= MAX_COLUMNS {
                    return Err(invalid("cell reference does not match its row"));
                }
                next_col = position.1 + 1;
                self.has_formulas |= child(cell, "f").is_some();
                let parsed = Cell {
                    style: integer(cell, "s").unwrap_or(0) as usize,
                    value: parse_value(cell, colors, date1904, position, report),
                };
                if self.cells.insert(position, parsed).is_some() {
                    return Err(invalid("the same cell is stored twice"));
                }
            }
        }
        self.rows = Axis::new(default_height, spans)?;
        Ok(())
    }
}

/// Width in pixels of the widest digit of the default font, the unit of column widths.
fn max_digit_width_px(font: &Font) -> f64 {
    let size_px = font.style.font_size_pt.unwrap_or(11.0) / POINTS_PER_PIXEL;
    let family = font.style.font_family.as_deref().unwrap_or("Calibri");
    let digit_em = match family.to_ascii_lowercase().as_str() {
        f if f.starts_with("arial")
            || f.starts_with("helvetica")
            || f.contains("liberation sans") =>
        {
            0.556
        }
        f if f.starts_with("verdana") => 0.636,
        f if f.starts_with("tahoma") || f.starts_with("segoe") => 0.546,
        f if f.starts_with("courier") => 0.6,
        f if f.starts_with("times") || f.starts_with("cambria") => 0.5,
        _ => 0.507,
    };
    (size_px * digit_em).round().max(1.0)
}

fn width_px(chars: f64, digit_px: f64) -> f64 {
    let chars = chars.clamp(0.0, 255.0);
    ((256.0 * chars + (128.0 / digit_px).trunc()) / 256.0 * digit_px).trunc()
}

fn parse_value(
    cell: Node<'_, '_>,
    colors: &Colors<'_>,
    date1904: bool,
    position: (u32, u32),
    report: &mut Report<'_>,
) -> Value {
    let kind = cell.attribute("t").unwrap_or("n");
    let formula = child(cell, "f");
    if formula.and_then(|f| f.text()).is_some_and(|f| {
        f.trim_start()
            .to_ascii_uppercase()
            .starts_with("HYPERLINK(")
    }) {
        report.note_cell(&findings::LINK_DROPPED, position);
    }
    if kind == "inlineStr" {
        return child(cell, "is").map_or(Value::Blank, |is| Value::Text(rich_text(is, colors)));
    }
    let raw = child(cell, "v").map(collect_text);
    let raw = match raw {
        // An empty string is a legitimate formula result; an empty number is not.
        Some(text) if text.is_empty() && kind == "str" => return Value::Blank,
        Some(text) if !text.trim().is_empty() || kind == "str" => text,
        _ if formula.is_some() => return Value::MissingResult,
        _ => return Value::Blank,
    };
    let trimmed = raw.trim();
    match kind {
        "s" => match trimmed.parse() {
            Ok(index) => Value::Shared(index),
            Err(_) => Value::Unreadable(raw),
        },
        "str" => Value::Text(vec![Run {
            text: decode_escapes(&raw),
            font: None,
        }]),
        "b" => match trimmed {
            "1" | "true" => Value::Bool(true),
            "0" | "false" => Value::Bool(false),
            _ => Value::Unreadable(raw),
        },
        "e" if cell.attribute("vm").is_some() => Value::EmbeddedObject,
        "e" => Value::ErrorCode(trimmed.to_string()),
        "d" => match serial_from_iso(trimmed, date1904) {
            Some(serial) => Value::Number(serial),
            None => Value::Unreadable(raw),
        },
        "n" => match trimmed.parse::<f64>() {
            Ok(value) if value.is_finite() => {
                if has_lost_digits(trimmed) {
                    report.note_cell(&findings::DIGITS_BEYOND_EXCEL, position);
                }
                Value::Number(value)
            }
            _ => Value::Unreadable(raw),
        },
        _ => Value::Unreadable(raw),
    }
}

/// Long identification numbers stored as numbers: Excel keeps 15 digits and shows zeros for the
/// rest, so the number on screen is not the number in the file.
fn has_lost_digits(number: &str) -> bool {
    let digits = number.trim_start_matches(['-', '+', '0']);
    digits.bytes().all(|b| b.is_ascii_digit()) && digits.trim_end_matches('0').len() > 15
}

pub(super) fn collect_text(node: Node<'_, '_>) -> String {
    node.children().filter_map(|n| n.text()).collect()
}

/// Reads `<si>` and `<is>`: either one plain `<t>` or a list of formatted runs.
pub(super) fn rich_text(node: Node<'_, '_>, colors: &Colors<'_>) -> RichText {
    let mut runs = Vec::new();
    for part in elements(node) {
        let (text, font) = match part.tag_name().name() {
            "t" => (Some(part), None),
            "r" => (
                child(part, "t"),
                child(part, "rPr").map(|properties| colors.font(properties)),
            ),
            // `rPh` holds East Asian reading aids, which are not part of the text.
            _ => continue,
        };
        let text = text.map(collect_text).unwrap_or_default();
        if !text.is_empty() {
            runs.push(Run {
                text: decode_escapes(&text),
                font,
            });
        }
    }
    runs
}

/// Reports everything in the sheet that this parser does not turn into output.
fn note_special_content(root: Node<'_, '_>, styles: &Styles, report: &mut Report<'_>) {
    for node in elements(root) {
        match node.tag_name().name() {
            "sheetData" | "dimension" | "sheetFormatPr" | "cols" | "sheetCalcPr"
            | "sheetProtection" | "protectedRanges" | "scenarios" | "autoFilter" | "sortState"
            | "dataConsolidate" | "customSheetViews" | "mergeCells" | "phoneticPr"
            | "dataValidations" | "hyperlinks" | "pageMargins" | "pageSetup" | "headerFooter"
            | "rowBreaks" | "colBreaks" | "customProperties" | "cellWatches" | "ignoredErrors"
            | "smartTags" | "drawing" | "webPublishItems" | "sheetPr" | "legacyDrawing" => {}
            "sheetViews" => {
                if let Some(view) = elements(node).next() {
                    if is_true(view, "showFormulas") {
                        report.note(&findings::FORMULA_VIEW, "sheetView");
                    }
                    if is_true(view, "rightToLeft") {
                        report.note(&findings::RIGHT_TO_LEFT, "sheetView");
                    }
                }
            }
            "conditionalFormatting" => note_conditional_format(node, styles, report),
            "printOptions" => {
                if is_true(node, "headings") {
                    report.note(&findings::ROW_COLUMN_HEADINGS, "printOptions");
                }
                if is_true(node, "horizontalCentered") || is_true(node, "verticalCentered") {
                    report.note(&findings::PAGE_CENTERING, "printOptions");
                }
            }
            "legacyDrawingHF" | "drawingHF" => {
                report.note(&findings::HEADER_PICTURE, "headerFooter");
            }
            "picture" => report.note(&findings::SHEET_BACKGROUND, "picture"),
            "oleObjects" | "controls" => note_embedded(node, report),
            "tableParts" => {
                if elements(node).next().is_some() {
                    report.note(&findings::TABLE_STYLE, "tableParts");
                }
            }
            "AlternateContent" => {
                for inner in node.descendants().filter(Node::is_element) {
                    if matches!(inner.tag_name().name(), "oleObjects" | "controls") {
                        note_embedded(inner, report);
                    }
                }
            }
            "extLst" => {
                for inner in node.descendants().filter(Node::is_element) {
                    match inner.tag_name().name() {
                        "sparklineGroup" => report.note(&findings::SPARKLINE, "extLst"),
                        "conditionalFormatting" => note_conditional_format(inner, styles, report),
                        _ => {}
                    }
                }
            }
            _ => report.note(&findings::UNKNOWN_SHEET_PART, "worksheet"),
        }
    }
}

fn note_embedded(node: Node<'_, '_>, report: &mut Report<'_>) {
    let finding = if node.tag_name().name() == "controls" {
        &findings::FORM_CONTROL
    } else {
        &findings::EMBEDDED_OBJECT
    };
    if elements(node).next().is_some() {
        report.note(finding, "worksheet");
    }
}

fn note_conditional_format(node: Node<'_, '_>, styles: &Styles, report: &mut Report<'_>) {
    let mut rules = elements(node)
        .filter(|n| n.tag_name().name() == "cfRule")
        .peekable();
    if rules.peek().is_none() {
        return;
    }
    let location = attribute(node, "sqref")
        .and_then(|s| s.split_whitespace().next())
        .and_then(Range::parse)
        .map(|r| super::refs::cell_name(r.top, r.left));
    let location = location.as_deref().unwrap_or("conditionalFormatting");
    let changes_text = rules.any(|rule| {
        let by_index = integer(rule, "dxfId")
            .and_then(|i| styles.conditional_number_formats.get(i as usize))
            .copied()
            .unwrap_or(false);
        by_index || child(rule, "dxf").is_some_and(|dxf| child(dxf, "numFmt").is_some())
    });
    report.note(
        if changes_text {
            &findings::CONDITIONAL_NUMBER_FORMAT
        } else {
            &findings::CONDITIONAL_FORMAT
        },
        location,
    );
}

fn print_setup(root: Node<'_, '_>, report: &mut Report<'_>) -> Result<PrintSetup> {
    let margin = |name: &str, default: f64| {
        child(root, "pageMargins")
            .and_then(|m| number(m, name))
            .filter(|v| (0.0..=50.0).contains(v))
            .unwrap_or(default)
            * POINTS_PER_INCH
    };
    let setup = child(root, "pageSetup");
    let (short, long) = match setup {
        // The standard makes Letter the default of a present but silent `paperSize`.
        Some(node) => paper_size(node).unwrap_or_else(|| {
            report.note(&findings::UNKNOWN_PAPER, "pageSetup");
            A4
        }),
        None => A4,
    };
    let orientation = match setup.and_then(|s| s.attribute("orientation")) {
        Some("landscape") => PageOrientation::Landscape,
        _ => PageOrientation::Portrait,
    };
    let (width_pt, height_pt) = match orientation {
        PageOrientation::Portrait => (short, long),
        PageOrientation::Landscape => (long, short),
    };
    let mut layout = PageLayout {
        width_pt,
        height_pt,
        orientation,
        margins: PageMargins {
            top_pt: margin("top", 0.75),
            right_pt: margin("right", 0.7),
            bottom_pt: margin("bottom", 0.75),
            left_pt: margin("left", 0.7),
        },
        header_offset_pt: margin("header", 0.3),
        footer_offset_pt: margin("footer", 0.3),
        ..PageLayout::default()
    };
    if layout.margins.left_pt + layout.margins.right_pt > width_pt - 72.0
        || layout.margins.top_pt + layout.margins.bottom_pt > height_pt - 72.0
    {
        report.note(&findings::IMPOSSIBLE_MARGINS, "pageMargins");
        layout.margins = PageMargins::default();
    }

    let fits = child(root, "sheetPr")
        .and_then(|p| child(p, "pageSetUpPr"))
        .is_some_and(|p| is_true(p, "fitToPage"));
    let pages = |name: &str| setup.and_then(|s| integer(s, name)).unwrap_or(1);
    let options = child(root, "printOptions");
    let headers = child(root, "headerFooter");
    let codes = |header: &str, footer: &str| {
        let text = |name: &str| {
            headers
                .and_then(|h| child(h, name))
                .map(|n| decode_escapes(&collect_text(n)))
                .unwrap_or_default()
        };
        HeaderFooterCodes {
            header: text(header),
            footer: text(footer),
        }
    };
    let flag = |name: &str| headers.is_some_and(|h| is_true(h, name));
    Ok(PrintSetup {
        layout,
        scale: setup
            .and_then(|s| number(s, "scale"))
            .map_or(1.0, |s| (s / 100.0).clamp(0.1, 4.0)),
        fit: fits.then(|| (pages("fitToWidth"), pages("fitToHeight"))),
        gridlines: options.is_some_and(|o| is_true(o, "gridLines")),
        prints_comments: setup
            .and_then(|s| s.attribute("cellComments"))
            .is_some_and(|c| c != "none"),
        odd: codes("oddHeader", "oddFooter"),
        first: flag("differentFirst").then(|| codes("firstHeader", "firstFooter")),
        even: flag("differentOddEven").then(|| codes("evenHeader", "evenFooter")),
        row_breaks: manual_breaks(root, "rowBreaks")?,
        column_breaks: manual_breaks(root, "colBreaks")?,
    })
}

fn manual_breaks(root: Node<'_, '_>, name: &str) -> Result<Vec<u32>> {
    let mut breaks: Vec<u32> = child(root, name)
        .into_iter()
        .flat_map(elements)
        .filter(|b| is_true(*b, "man"))
        .filter_map(|b| integer(b, "id"))
        .filter(|id| *id > 0)
        .collect();
    if breaks.len() > MAX_MANUAL_BREAKS {
        return Err(limit("XLSX sheet has too many manual page breaks"));
    }
    breaks.sort_unstable();
    breaks.dedup();
    Ok(breaks)
}

const A4: (f64, f64) = (595.28, 841.89);

/// Short and long side in points for the `paperSize` codes in common use.
fn paper_size(setup: Node<'_, '_>) -> Option<(f64, f64)> {
    let explicit = |name: &str| setup.attribute(name).and_then(length_pt);
    if let (Some(width), Some(height)) = (explicit("paperWidth"), explicit("paperHeight")) {
        return Some((width.min(height), width.max(height)));
    }
    let mm = |w: f64, h: f64| (w / 25.4 * POINTS_PER_INCH, h / 25.4 * POINTS_PER_INCH);
    Some(match integer(setup, "paperSize").unwrap_or(1) {
        1 | 2 => (612.0, 792.0),
        3 | 4 => (792.0, 1224.0),
        5 => (612.0, 1008.0),
        6 => (396.0, 612.0),
        7 => (522.0, 756.0),
        8 => mm(297.0, 420.0),
        9 | 10 => A4,
        11 => mm(148.0, 210.0),
        12 => mm(257.0, 364.0),
        13 => mm(182.0, 257.0),
        14 => (612.0, 936.0),
        15 => mm(215.0, 275.0),
        27 => mm(110.0, 220.0),
        28 => mm(162.0, 229.0),
        34 => mm(176.0, 250.0),
        66 => mm(420.0, 594.0),
        70 => mm(105.0, 148.0),
        _ => return None,
    })
}

fn length_pt(text: &str) -> Option<f64> {
    let text = text.trim();
    let unit_at = text.find(|c: char| c.is_ascii_alphabetic())?;
    let value: f64 = text[..unit_at].trim().parse().ok()?;
    let per_unit = match &text[unit_at..] {
        "mm" => POINTS_PER_INCH / 25.4,
        "cm" => POINTS_PER_INCH / 2.54,
        "in" => POINTS_PER_INCH,
        "pt" => 1.0,
        _ => return None,
    };
    Some(value * per_unit).filter(|v| (72.0..=5000.0).contains(v))
}
