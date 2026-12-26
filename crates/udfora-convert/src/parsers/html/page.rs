//! Page size and margins from `@page` rules and the page body.

use std::collections::HashMap;

use udfora_document::{PageLayout, PageMargins, PageOrientation};

use super::css::{PageRule, Stylesheet};
use super::style::{BOTTOM, LEFT, Length, RIGHT, Style, TOP, parse_length};

/// Body margins at least this wide (1 cm) are meant as page margins, not as browser spacing.
const MIN_PAGE_MARGIN_PT: f64 = 28.3;
const PAGE_SIDE_PT: std::ops::RangeInclusive<f64> = 72.0..=14_400.0;

pub(super) struct Pages {
    default: PageLayout,
    named: HashMap<String, PageLayout>,
}

impl Pages {
    pub(super) fn new(sheet: &Stylesheet, body: &Style) -> Self {
        let mut default = PageLayout::default();
        let mut has_margins = false;
        for rule in sheet.pages.iter().filter(|p| p.name.is_empty()) {
            has_margins |= apply(&mut default, rule);
        }
        add_body_margins(&mut default, body, has_margins);
        let mut named: HashMap<String, PageLayout> = HashMap::new();
        for rule in sheet.pages.iter().filter(|p| !p.name.is_empty()) {
            let layout = named
                .entry(rule.name.clone())
                .or_insert_with(|| default.clone());
            apply(layout, rule);
        }
        for layout in named.values_mut().chain(std::iter::once(&mut default)) {
            make_usable(layout);
        }
        Self { default, named }
    }

    pub(super) fn default_layout(&self) -> &PageLayout {
        &self.default
    }

    pub(super) fn named(&self, name: &str) -> Option<&PageLayout> {
        self.named.get(name)
    }
}

/// Applies one `@page` rule; returns whether it set any margin.
fn apply(layout: &mut PageLayout, rule: &PageRule) -> bool {
    let mut has_margins = false;
    for declaration in &rule.declarations {
        let value = declaration.value.to_ascii_lowercase();
        let points = |text: &str, full: f64| match parse_length(text, 12.0)? {
            Length::Points(pt) => Some(pt.max(0.0)),
            percent => Some(percent.resolve(full).max(0.0)),
        };
        match declaration.name.as_str() {
            "size" => apply_size(layout, &value),
            "margin" => {
                let sides: Vec<Option<f64>> = value
                    .split_ascii_whitespace()
                    .map(|v| points(v, layout.width_pt))
                    .collect();
                let Some(sides) = sides.into_iter().collect::<Option<Vec<f64>>>() else {
                    continue;
                };
                let [top, right, bottom, left] = match sides.as_slice() {
                    [all] => [*all; 4],
                    [vertical, horizontal] => [*vertical, *horizontal, *vertical, *horizontal],
                    [top, horizontal, bottom] => [*top, *horizontal, *bottom, *horizontal],
                    [top, right, bottom, left] => [*top, *right, *bottom, *left],
                    _ => continue,
                };
                layout.margins = PageMargins {
                    top_pt: top,
                    right_pt: right,
                    bottom_pt: bottom,
                    left_pt: left,
                };
                has_margins = true;
            }
            name => {
                let side = match name {
                    "margin-top" => &mut layout.margins.top_pt,
                    "margin-right" => &mut layout.margins.right_pt,
                    "margin-bottom" => &mut layout.margins.bottom_pt,
                    "margin-left" => &mut layout.margins.left_pt,
                    _ => continue,
                };
                if let Some(pt) = points(&value, layout.width_pt) {
                    *side = pt;
                    has_margins = true;
                }
            }
        }
    }
    has_margins
}

fn apply_size(layout: &mut PageLayout, value: &str) {
    let mut lengths = Vec::new();
    let mut orientation = None;
    for word in value.split_ascii_whitespace() {
        let named = match word {
            "a3" => Some((841.89, 1190.55)),
            "a4" => Some((595.28, 841.89)),
            "a5" => Some((419.53, 595.28)),
            "b4" | "jis-b4" => Some((708.66, 1000.63)),
            "b5" | "jis-b5" => Some((498.9, 708.66)),
            "letter" => Some((612.0, 792.0)),
            "legal" => Some((612.0, 1008.0)),
            "ledger" => Some((792.0, 1224.0)),
            _ => None,
        };
        if let Some((width, height)) = named {
            lengths = vec![width, height];
        } else if word == "landscape" || word == "portrait" {
            orientation = Some(word == "landscape");
        } else if let Some(Length::Points(pt)) = parse_length(word, 12.0) {
            lengths.push(pt);
        }
    }
    let (mut width, mut height) = match lengths.as_slice() {
        [] => (layout.width_pt, layout.height_pt),
        [side] => (*side, *side),
        [width, height, ..] => (*width, *height),
    };
    if orientation.is_some_and(|landscape| landscape != (width > height)) {
        (width, height) = (height, width);
    }
    if PAGE_SIDE_PT.contains(&width) && PAGE_SIDE_PT.contains(&height) {
        (layout.width_pt, layout.height_pt) = (width, height);
    }
}

fn add_body_margins(layout: &mut PageLayout, body: &Style, has_page_margins: bool) {
    let width = layout.width_pt;
    let space = |side: usize| {
        let (margin, by_author) = body.margin(side, width);
        let margin = if by_author { margin.max(0.0) } else { 0.0 };
        margin + body.author_padding(side).unwrap_or(0.0)
    };
    let sides = [
        (TOP, &mut layout.margins.top_pt),
        (RIGHT, &mut layout.margins.right_pt),
        (BOTTOM, &mut layout.margins.bottom_pt),
        (LEFT, &mut layout.margins.left_pt),
    ];
    for (side, margin) in sides {
        let extra = space(side);
        if extra >= MIN_PAGE_MARGIN_PT {
            *margin = if has_page_margins {
                *margin + extra
            } else {
                extra
            };
        }
    }
}

fn make_usable(layout: &mut PageLayout) {
    layout.orientation = if layout.width_pt > layout.height_pt {
        PageOrientation::Landscape
    } else {
        PageOrientation::Portrait
    };
    let margins = &layout.margins;
    let fits = margins.left_pt + margins.right_pt <= layout.width_pt * 0.8
        && margins.top_pt + margins.bottom_pt <= layout.height_pt * 0.8;
    if !fits {
        layout.margins = PageMargins::default();
    }
}
