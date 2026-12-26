//! ODF style lookup and inheritance (default styles, named styles, automatic styles).

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

use udfora_document::{
    BorderEdge, BorderStyle, CellBorders, CellPadding, Color, LineSpacing, ParagraphStyle,
    TabAlignment, TabLeader, TabStop, TextAlignment, TextStyle, VerticalAlign,
};

use super::xml::{
    FO, LOEXT, Ns, STYLE, SVG, TABLE, TEXT, XNode, attr, attr_is, attr_pt, child, color, elements,
    kind, length_pt, percent,
};

/// Longer parent chains only occur in damaged or hostile files.
const MAX_STYLE_CHAIN: usize = 64;
const DEFAULT_FONT_SIZE_PT: f64 = 12.0;

/// `content.xml` and `styles.xml` have separate automatic styles that may share names.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(super) enum Scope {
    Body,
    Master,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(super) enum Family {
    Text,
    Paragraph,
    Table,
    TableColumn,
    TableRow,
    TableCell,
    Section,
    Graphic,
}

impl Family {
    fn from_attr(value: &str) -> Option<Self> {
        Some(match value {
            "text" => Self::Text,
            "paragraph" => Self::Paragraph,
            "table" => Self::Table,
            "table-column" => Self::TableColumn,
            "table-row" => Self::TableRow,
            "table-cell" => Self::TableCell,
            "section" => Self::Section,
            "graphic" => Self::Graphic,
            _ => return None,
        })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(super) enum Script {
    #[default]
    Normal,
    Super,
    Sub,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(super) enum CaseTransform {
    #[default]
    None,
    Upper,
    Lower,
    Capitalize,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub(super) struct TextState {
    pub(super) style: TextStyle,
    pub(super) hidden: bool,
    pub(super) script: Script,
    pub(super) case: CaseTransform,
    /// Turkish and Azeri need dotted/dotless `i` rules when the case is changed.
    pub(super) turkic: Option<bool>,
    pub(super) effects_dropped: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(super) enum VerticalPosition {
    #[default]
    Automatic,
    Top,
    Middle,
    Bottom,
}

#[derive(Debug, Clone, Default)]
pub(super) struct GraphicProps {
    pub(super) wrap: Option<String>,
    pub(super) flip_horizontal: bool,
    pub(super) flip_vertical: bool,
    /// Crop lengths in points: top, right, bottom, left.
    pub(super) crop_pt: Option<[f64; 4]>,
}

/// Effective properties of one style after applying its whole parent chain.
#[derive(Debug, Clone, Default)]
pub(super) struct Resolved {
    pub(super) text: TextState,
    pub(super) paragraph: ParagraphStyle,
    pub(super) paragraph_background: Option<Color>,
    pub(super) paragraph_border: bool,
    /// The style used by the paragraph itself sets an indent, which then wins over the list level.
    pub(super) own_indent: bool,
    pub(super) break_before: bool,
    pub(super) break_after: bool,
    pub(super) restarts_page_number: bool,
    pub(super) master_page: Option<String>,
    pub(super) list_style: Option<String>,
    pub(super) outline_level: Option<usize>,

    pub(super) borders: CellBorders,
    pub(super) padding: CellPadding,
    pub(super) vertical: VerticalPosition,
    pub(super) background: Option<Color>,
    pub(super) wraps: bool,
    pub(super) align_by_value_type: bool,
    pub(super) cell_effect: bool,
    pub(super) conditional: bool,

    pub(super) width_pt: Option<f64>,
    pub(super) relative_width: Option<f64>,
    pub(super) height_pt: Option<f64>,
    pub(super) optimal_height: bool,
    pub(super) displaced_table: bool,
    pub(super) not_displayed: bool,
    pub(super) column_count: usize,
    pub(super) graphic: GraphicProps,
}

type StyleKey<'a> = (Family, &'a str);

#[derive(Default)]
struct AutomaticStyles<'a> {
    styles: HashMap<StyleKey<'a>, XNode<'a>>,
    lists: HashMap<&'a str, XNode<'a>>,
}

#[derive(Default)]
pub(super) struct StyleSheet<'a> {
    defaults: HashMap<Family, XNode<'a>>,
    common: AutomaticStyles<'a>,
    body: AutomaticStyles<'a>,
    master: AutomaticStyles<'a>,
    outline: Option<XNode<'a>>,
    page_layouts: HashMap<&'a str, XNode<'a>>,
    master_pages: Vec<(&'a str, XNode<'a>)>,
    fonts: HashMap<&'a str, String>,
    cache: RefCell<HashMap<(Scope, Family, String), Rc<Resolved>>>,
}

impl<'a> StyleSheet<'a> {
    pub(super) fn load(content: XNode<'a>, styles: Option<XNode<'a>>) -> Self {
        let mut sheet = Self::default();
        for root in [Some(content), styles].into_iter().flatten() {
            let in_styles_part = kind(root) == (Ns::Office, "document-styles");
            for section in elements(root) {
                match kind(section) {
                    (Ns::Office, "font-face-decls") => sheet.load_fonts(section),
                    (Ns::Office, "styles") => {
                        for node in elements(section) {
                            sheet.load_common(node);
                        }
                    }
                    (Ns::Office, "automatic-styles") => {
                        for node in elements(section) {
                            if kind(node) == (Ns::Style, "page-layout") {
                                if let Some(name) = attr(node, STYLE, "name") {
                                    sheet.page_layouts.insert(name, node);
                                }
                            } else if in_styles_part {
                                insert_style(&mut sheet.master, node);
                            } else {
                                insert_style(&mut sheet.body, node);
                            }
                        }
                    }
                    (Ns::Office, "master-styles") => {
                        for node in elements(section) {
                            if kind(node) == (Ns::Style, "master-page")
                                && let Some(name) = attr(node, STYLE, "name")
                            {
                                sheet.master_pages.push((name, node));
                            }
                        }
                    }
                    _ => {}
                }
            }
        }
        sheet
    }

    fn load_common(&mut self, node: XNode<'a>) {
        match kind(node) {
            (Ns::Style, "default-style") => {
                if let Some(family) = attr(node, STYLE, "family").and_then(Family::from_attr) {
                    self.defaults.insert(family, node);
                }
            }
            (Ns::Text, "outline-style") => self.outline = Some(node),
            _ => insert_style(&mut self.common, node),
        }
    }

    fn load_fonts(&mut self, section: XNode<'a>) {
        for face in elements(section) {
            if let (Some(name), Some(family)) = (
                attr(face, STYLE, "name"),
                attr(face, SVG, "font-family").and_then(first_font_family),
            ) {
                self.fonts.entry(name).or_insert(family);
            }
        }
    }

    pub(super) fn outline_style(&self) -> Option<XNode<'a>> {
        self.outline
    }

    pub(super) fn list_style(&self, scope: Scope, name: &str) -> Option<XNode<'a>> {
        self.automatic(scope)
            .lists
            .get(name)
            .or_else(|| self.common.lists.get(name))
            .copied()
    }

    pub(super) fn page_layout(&self, name: &str) -> Option<XNode<'a>> {
        self.page_layouts.get(name).copied()
    }

    pub(super) fn master_page(&self, name: &str) -> Option<XNode<'a>> {
        self.master_pages
            .iter()
            .find(|(n, _)| *n == name)
            .map(|(_, node)| *node)
    }

    pub(super) fn default_master_page(&self) -> Option<&'a str> {
        self.master_pages
            .iter()
            .find(|(name, _)| matches!(*name, "Standard" | "Default"))
            .or_else(|| self.master_pages.first())
            .map(|(name, _)| *name)
    }

    fn automatic(&self, scope: Scope) -> &AutomaticStyles<'a> {
        match scope {
            Scope::Body => &self.body,
            Scope::Master => &self.master,
        }
    }

    /// The chain from the root ancestor down to `name`.
    fn chain(&self, scope: Scope, family: Family, name: &str) -> Vec<XNode<'a>> {
        let mut chain: Vec<XNode<'a>> = Vec::new();
        let mut next = self
            .automatic(scope)
            .styles
            .get(&(family, name))
            .or_else(|| self.common.styles.get(&(family, name)))
            .copied();
        while let Some(node) = next {
            if chain.len() >= MAX_STYLE_CHAIN || chain.iter().any(|n| n.id() == node.id()) {
                break;
            }
            chain.push(node);
            next = attr(node, STYLE, "parent-style-name").and_then(|parent| {
                let key = (family, parent);
                self.common
                    .styles
                    .get(&key)
                    .or_else(|| self.automatic(scope).styles.get(&key))
                    .copied()
            });
        }
        chain.reverse();
        chain
    }

    pub(super) fn resolve(&self, scope: Scope, family: Family, name: Option<&str>) -> Rc<Resolved> {
        // LibreOffice treats a paragraph without a style name as "Standard".
        let name = name.filter(|n| !n.is_empty()).unwrap_or(match family {
            Family::Paragraph => "Standard",
            Family::TableCell => "Default",
            _ => "",
        });
        let key = (scope, family, name.to_string());
        if let Some(hit) = self.cache.borrow().get(&key) {
            return Rc::clone(hit);
        }
        let mut out = Resolved::default();
        if let Some(node) = self.defaults.get(&family) {
            self.apply(*node, &mut out);
        }
        let chain = self.chain(scope, family, name);
        for node in &chain {
            self.apply(*node, &mut out);
        }
        out.own_indent = chain
            .last()
            .and_then(|n| child(*n, STYLE, "paragraph-properties"))
            .is_some_and(|p| {
                ["margin", "margin-left", "text-indent"]
                    .iter()
                    .any(|a| attr(p, FO, a).is_some())
            });
        let out = Rc::new(out);
        self.cache.borrow_mut().insert(key, Rc::clone(&out));
        out
    }

    /// Applies a character style on top of the current state, as nested `text:span` elements do.
    pub(super) fn apply_text_style(&self, scope: Scope, name: &str, state: &mut TextState) {
        self.apply_text_chain(scope, Family::Text, name, state);
    }

    pub(super) fn apply_text_chain(
        &self,
        scope: Scope,
        family: Family,
        name: &str,
        state: &mut TextState,
    ) {
        for node in self.chain(scope, family, name) {
            if let Some(props) = child(node, STYLE, "text-properties") {
                self.apply_text(props, state);
            }
        }
    }

    fn apply(&self, node: XNode<'a>, out: &mut Resolved) {
        if let Some(name) = attr(node, STYLE, "master-page-name") {
            out.master_page = (!name.is_empty()).then(|| name.to_string());
        }
        if let Some(name) = attr(node, STYLE, "list-style-name") {
            out.list_style = Some(name.to_string());
        }
        if let Some(level) = attr(node, STYLE, "default-outline-level") {
            out.outline_level = level.parse().ok().filter(|l| (1..=10).contains(l));
        }
        for props in elements(node) {
            match kind(props) {
                (Ns::Style, "text-properties") => self.apply_text(props, &mut out.text),
                (Ns::Style, "paragraph-properties") => apply_paragraph(props, out),
                (Ns::Style, "table-cell-properties") => apply_cell(props, out),
                (Ns::Style, "graphic-properties") => apply_graphic(props, out),
                (Ns::Style, "section-properties") => {
                    out.column_count = child(props, STYLE, "columns")
                        .and_then(|c| attr(c, FO, "column-count"))
                        .and_then(|v| v.parse().ok())
                        .unwrap_or(0);
                }
                (
                    Ns::Style,
                    "table-properties" | "table-column-properties" | "table-row-properties",
                ) => apply_table_part(props, out),
                (Ns::Style, "map") => out.conditional = true,
                _ => {}
            }
        }
    }

    fn apply_text(&self, props: XNode<'a>, state: &mut TextState) {
        let style = &mut state.style;
        if let Some(size) = attr(props, FO, "font-size") {
            style.font_size_pt = length_pt(size)
                .or_else(|| {
                    percent(size).map(|p| p * style.font_size_pt.unwrap_or(DEFAULT_FONT_SIZE_PT))
                })
                .filter(|v| (0.5..=1_600.0).contains(v))
                .or(style.font_size_pt);
        }
        let named_font = attr(props, STYLE, "font-name").and_then(|name| {
            self.fonts
                .get(name)
                .cloned()
                .or_else(|| first_font_family(name))
        });
        if let Some(family) =
            named_font.or_else(|| attr(props, FO, "font-family").and_then(first_font_family))
        {
            style.font_family = Some(family);
        }
        if let Some(weight) = attr(props, FO, "font-weight") {
            style.bold = Some(match weight {
                "bold" => true,
                other => other.parse::<u32>().is_ok_and(|w| w >= 600),
            });
        }
        if let Some(slant) = attr(props, FO, "font-style") {
            style.italic = Some(matches!(slant, "italic" | "oblique"));
        }
        if let Some(line) = attr(props, STYLE, "text-underline-style") {
            style.underline = Some(line != "none");
        }
        if let Some(line) = attr(props, STYLE, "text-line-through-style")
            .or_else(|| attr(props, STYLE, "text-line-through-type"))
        {
            style.strikethrough = Some(line != "none");
        }
        if attr_is(props, STYLE, "use-window-font-color", "true") {
            // Automatic color must also undo a color inherited from the paragraph.
            style.foreground = style.foreground.map(|_| Color::BLACK);
        } else if let Some(c) = attr(props, FO, "color").and_then(color) {
            style.foreground = Some(c);
        }
        if let Some(bg) = attr(props, FO, "background-color") {
            style.background = color(bg);
        }
        if let Some(display) = attr(props, TEXT, "display") {
            state.hidden = display == "none";
        }
        if let Some(position) = attr(props, STYLE, "text-position") {
            state.script = script_from(position);
        }
        if let Some(case) = attr(props, FO, "text-transform") {
            state.case = match case {
                "uppercase" => CaseTransform::Upper,
                "lowercase" => CaseTransform::Lower,
                "capitalize" => CaseTransform::Capitalize,
                _ => CaseTransform::None,
            };
        }
        if let Some(language) = attr(props, FO, "language") {
            state.turkic = Some(matches!(language, "tr" | "az"));
        }
        let effect = |ns: &str, name: &str, neutral: &[&str]| {
            attr(props, ns, name).map(|v| !neutral.contains(&v.trim()))
        };
        for found in [
            effect(FO, "font-variant", &["normal"]),
            effect(FO, "letter-spacing", &["normal", "0", "0in", "0cm", "0pt"]),
            effect(FO, "text-shadow", &["none"]),
            effect(STYLE, "text-outline", &["false"]),
        ]
        .into_iter()
        .flatten()
        {
            state.effects_dropped = found;
        }
    }
}

fn insert_style<'a>(target: &mut AutomaticStyles<'a>, node: XNode<'a>) {
    let Some(name) = attr(node, STYLE, "name") else {
        return;
    };
    match kind(node) {
        (Ns::Style, "style") => {
            if let Some(family) = attr(node, STYLE, "family").and_then(Family::from_attr) {
                target.styles.insert((family, name), node);
            }
        }
        (Ns::Text, "list-style") => {
            target.lists.insert(name, node);
        }
        _ => {}
    }
}

fn first_font_family(raw: &str) -> Option<String> {
    let name = raw
        .split(',')
        .next()?
        .trim()
        .trim_matches(['\'', '"'])
        .trim();
    (!name.is_empty()).then(|| name.to_string())
}

fn script_from(position: &str) -> Script {
    match position.split_whitespace().next() {
        Some("super") => Script::Super,
        Some("sub") => Script::Sub,
        Some(raw) => match percent(raw) {
            Some(p) if p > 0.0 => Script::Super,
            Some(p) if p < 0.0 => Script::Sub,
            _ => Script::Normal,
        },
        None => Script::Normal,
    }
}

/// A length, or a percentage of the inherited value.
fn length_or_percent(props: XNode<'_>, name: &str, inherited: Option<f64>) -> Option<f64> {
    let raw = attr(props, FO, name)?;
    length_pt(raw).or_else(|| percent(raw).map(|p| p * inherited.unwrap_or(0.0)))
}

fn apply_paragraph(props: XNode<'_>, out: &mut Resolved) {
    let p = &mut out.paragraph;
    if let Some(align) = attr(props, FO, "text-align") {
        p.alignment = match align {
            "start" | "left" => Some(TextAlignment::Left),
            "end" | "right" => Some(TextAlignment::Right),
            "center" => Some(TextAlignment::Center),
            "justify" => Some(TextAlignment::Justify),
            _ => p.alignment,
        };
    }
    for (name, slot) in [
        ("left", &mut p.left_indent_pt),
        ("right", &mut p.right_indent_pt),
        ("top", &mut p.space_before_pt),
        ("bottom", &mut p.space_after_pt),
    ] {
        if let Some(v) = length_or_percent(props, &format!("margin-{name}"), *slot)
            .or_else(|| length_or_percent(props, "margin", *slot))
        {
            *slot = Some(v);
        }
    }
    if let Some(indent) = attr_pt(props, FO, "text-indent") {
        // A hanging indent stays a negative first line: UYAP v5.4.20 draws that exactly like the
        // source, while its own "Hanging" value moves the following lines to the right.
        p.first_line_indent_pt = (indent.abs() > 0.01).then_some(indent);
    }
    if let Some(raw) = attr(props, FO, "line-height") {
        p.line_spacing = percent(raw)
            .filter(|m| *m > 0.0)
            .map(LineSpacing::Multiplier)
            .or_else(|| {
                length_pt(raw)
                    .filter(|v| *v > 0.0)
                    .map(LineSpacing::ExactPt)
            });
    } else if let Some(v) = attr_pt(props, STYLE, "line-height-at-least").filter(|v| *v > 0.0) {
        p.line_spacing = Some(LineSpacing::AtLeastPt(v));
    }
    if let Some(keep) = attr(props, FO, "keep-with-next") {
        p.keep_with_next = keep == "always";
    }
    if let Some(stops) = child(props, STYLE, "tab-stops") {
        p.tabs = elements(stops).filter_map(tab_stop).collect();
    }
    if let Some(v) = attr(props, FO, "break-before") {
        out.break_before = matches!(v, "page" | "even-page" | "odd-page");
    }
    if let Some(v) = attr(props, FO, "break-after") {
        out.break_after = matches!(v, "page" | "even-page" | "odd-page");
    }
    if let Some(v) = attr(props, STYLE, "page-number") {
        out.restarts_page_number = v.parse::<u32>().is_ok_and(|n| n > 0);
    }
    if let Some(bg) = attr(props, FO, "background-color") {
        out.paragraph_background = color(bg);
    }
    let mut borders = CellBorders {
        top: None,
        right: None,
        bottom: None,
        left: None,
    };
    apply_borders(props, &mut borders);
    if borders.has_any_explicit_side() {
        out.paragraph_border = borders.any_visible();
    }
}

fn tab_stop(node: XNode<'_>) -> Option<TabStop> {
    let position_pt = attr_pt(node, STYLE, "position")?;
    let leader = match attr(node, STYLE, "leader-style") {
        None | Some("none") => TabLeader::None,
        Some("dotted") => TabLeader::Dot,
        Some(_) => match attr(node, STYLE, "leader-text") {
            Some(".") => TabLeader::Dot,
            _ => TabLeader::Dash,
        },
    };
    let alignment = match attr(node, STYLE, "type") {
        Some("center") => TabAlignment::Center,
        Some("right") => TabAlignment::Right,
        Some("char") => TabAlignment::Decimal,
        _ => TabAlignment::Left,
    };
    Some(TabStop {
        position_pt,
        alignment,
        leader,
    })
}

fn apply_cell(props: XNode<'_>, out: &mut Resolved) {
    apply_borders(props, &mut out.borders);
    let all = attr_pt(props, FO, "padding");
    for (name, slot) in [
        ("padding-top", &mut out.padding.top_pt),
        ("padding-right", &mut out.padding.right_pt),
        ("padding-bottom", &mut out.padding.bottom_pt),
        ("padding-left", &mut out.padding.left_pt),
    ] {
        if let Some(v) = attr_pt(props, FO, name).or(all).filter(|v| *v >= 0.0) {
            *slot = Some(v);
        }
    }
    if let Some(v) = attr(props, STYLE, "vertical-align") {
        out.vertical = match v {
            "top" => VerticalPosition::Top,
            "middle" => VerticalPosition::Middle,
            "bottom" => VerticalPosition::Bottom,
            _ => VerticalPosition::Automatic,
        };
    }
    if let Some(bg) = attr(props, FO, "background-color") {
        out.background = color(bg);
    }
    if let Some(v) = attr(props, FO, "wrap-option") {
        out.wraps = v == "wrap";
    }
    if let Some(v) = attr(props, STYLE, "text-align-source") {
        out.align_by_value_type = v == "value-type";
    }
    let rotated = attr(props, STYLE, "rotation-angle")
        .is_some_and(|v| !matches!(v.trim_end_matches("deg").parse::<f64>(), Ok(0.0) | Err(_)));
    let diagonal = ["diagonal-bl-tr", "diagonal-tl-br"]
        .iter()
        .filter_map(|name| attr(props, STYLE, name))
        .any(|v| border_edge(v).is_visible());
    if rotated || diagonal || attr_is(props, STYLE, "direction", "ttb") {
        out.cell_effect = true;
    }
}

fn apply_table_part(props: XNode<'_>, out: &mut Resolved) {
    let relative = |name: &str| {
        attr(props, STYLE, name).and_then(|v| {
            percent(v)
                .or_else(|| v.trim().strip_suffix('*')?.trim().parse::<f64>().ok())
                .filter(|v| v.is_finite() && *v > 0.0)
        })
    };
    if let Some(v) = attr_pt(props, STYLE, "width")
        .or_else(|| attr_pt(props, STYLE, "column-width"))
        .filter(|v| *v > 0.0)
    {
        out.width_pt = Some(v);
    }
    if let Some(v) = relative("rel-width").or_else(|| relative("rel-column-width")) {
        out.relative_width = Some(v);
    }
    if let Some(v) = attr_pt(props, STYLE, "row-height")
        .or_else(|| attr_pt(props, STYLE, "min-row-height"))
        .filter(|v| *v >= 0.0)
    {
        out.height_pt = Some(v);
    }
    if let Some(v) = attr(props, STYLE, "use-optimal-row-height") {
        out.optimal_height = v == "true";
    }
    if let Some(v) = attr(props, FO, "break-before") {
        out.break_before = v == "page";
    }
    if let Some(v) = attr(props, FO, "break-after") {
        out.break_after = v == "page";
    }
    if let Some(v) = attr(props, TABLE, "align") {
        out.displaced_table = matches!(v, "center" | "right")
            || (v == "left" && attr_pt(props, FO, "margin-left").is_some_and(|m| m > 6.0));
    }
    if let Some(v) = attr(props, TABLE, "display") {
        out.not_displayed = v == "false";
    }
}

fn apply_graphic(props: XNode<'_>, out: &mut Resolved) {
    apply_borders(props, &mut out.borders);
    if let Some(v) = attr(props, STYLE, "wrap") {
        out.graphic.wrap = Some(v.to_string());
    }
    if let Some(v) = attr(props, STYLE, "mirror") {
        out.graphic.flip_vertical = v.contains("vertical");
        out.graphic.flip_horizontal = v
            .split_whitespace()
            .any(|p| matches!(p, "horizontal" | "horizontal-on-odd"));
    }
    if let Some(v) = attr(props, FO, "clip") {
        out.graphic.crop_pt = clip_lengths(v);
    }
}

/// Parses `rect(1cm, 0cm, 0cm, 2cm)`; both comma and space separated forms exist.
fn clip_lengths(raw: &str) -> Option<[f64; 4]> {
    let inner = raw.trim().strip_prefix("rect(")?.strip_suffix(')')?;
    let mut sides = [0.0; 4];
    let mut parts = inner
        .split([',', ' '])
        .map(str::trim)
        .filter(|p| !p.is_empty());
    for side in &mut sides {
        let part = parts.next()?;
        *side = if part == "auto" {
            0.0
        } else {
            length_pt(part)?
        };
    }
    sides.iter().any(|v| v.abs() > 0.05).then_some(sides)
}

fn apply_borders(props: XNode<'_>, borders: &mut CellBorders) {
    let all = attr(props, FO, "border");
    for (name, slot) in [
        ("border-top", &mut borders.top),
        ("border-right", &mut borders.right),
        ("border-bottom", &mut borders.bottom),
        ("border-left", &mut borders.left),
    ] {
        if let Some(raw) = attr(props, FO, name).or(all) {
            *slot = Some(border_edge(raw));
        }
    }
}

pub(super) fn border_edge(raw: &str) -> BorderEdge {
    let mut style = BorderStyle::None;
    let mut width_pt = None;
    let mut line_color = Color::BLACK;
    for part in raw.split_whitespace() {
        match part {
            "none" | "hidden" => return BorderEdge::default(),
            "solid" | "groove" | "ridge" | "inset" | "outset" => style = BorderStyle::Single,
            "double" | "double-thin" => style = BorderStyle::Double,
            "dashed" | "fine-dashed" | "dash-dot" | "dash-dot-dot" => style = BorderStyle::Dashed,
            "dotted" => style = BorderStyle::Dotted,
            "thin" => width_pt = Some(0.75),
            "medium" => width_pt = Some(1.5),
            "thick" => width_pt = Some(2.5),
            other => {
                if let Some(c) = color(other) {
                    line_color = c;
                } else if let Some(w) = length_pt(other) {
                    width_pt = Some(w);
                }
            }
        }
    }
    let width_pt = width_pt.unwrap_or(0.75);
    if style == BorderStyle::None || width_pt <= 0.0 {
        return BorderEdge::default();
    }
    BorderEdge {
        style,
        // Hairlines (0.002cm in old OpenOffice files) must stay visible.
        width_pt: width_pt.clamp(0.25, 12.0),
        color: line_color,
    }
}

impl VerticalPosition {
    pub(super) fn resolve(self, automatic: VerticalAlign) -> VerticalAlign {
        match self {
            Self::Automatic => automatic,
            Self::Top => VerticalAlign::Top,
            Self::Middle => VerticalAlign::Center,
            Self::Bottom => VerticalAlign::Bottom,
        }
    }
}

/// Whether an element is hidden by `text:display` or an evaluated condition.
pub(super) fn is_hidden_by_field(node: XNode<'_>) -> bool {
    attr_is(node, TEXT, "is-hidden", "true") || attr_is(node, TEXT, "display", "none")
}

/// Finds a master-page child that newer LibreOffice versions may write in their own namespace.
pub(super) fn master_child<'a>(master: XNode<'a>, local: &str) -> Option<XNode<'a>> {
    child(master, STYLE, local)
        .or_else(|| child(master, LOEXT, local))
        .filter(|n| !attr_is(*n, STYLE, "display", "false"))
}
