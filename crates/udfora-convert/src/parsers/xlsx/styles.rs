//! Cell styles from `styles.xml`, with colours resolved through the workbook theme.

use std::collections::HashMap;

use roxmltree::Node;
use udfora_document::{BorderEdge, BorderStyle, CellBorders, Color, TextStyle, VerticalAlign};

use super::number_format::{Conventions, NumberFormat};
use super::package::{Package, child, elements, integer, is_true, number};
use crate::error::Result;

/// Default palette, indexes 8 to 63. Indexes 0 to 7 repeat the first eight colours.
const PALETTE: [u32; 56] = [
    0x000000, 0xFFFFFF, 0xFF0000, 0x00FF00, 0x0000FF, 0xFFFF00, 0xFF00FF, 0x00FFFF, 0x800000,
    0x008000, 0x000080, 0x808000, 0x800080, 0x008080, 0xC0C0C0, 0x808080, 0x9999FF, 0x993366,
    0xFFFFCC, 0xCCFFFF, 0x660066, 0xFF8080, 0x0066CC, 0xCCCCFF, 0x000080, 0xFF00FF, 0xFFFF00,
    0x00FFFF, 0x800080, 0x800000, 0x008080, 0x0000FF, 0x00CCFF, 0xCCFFFF, 0xCCFFCC, 0xFFFF99,
    0x99CCFF, 0xFF99CC, 0xCC99FF, 0xFFCC99, 0x3366FF, 0x33CCCC, 0x99CC00, 0xFFCC00, 0xFF9900,
    0xFF6600, 0x666699, 0x969696, 0x003366, 0x339966, 0x003300, 0x333300, 0x993300, 0x993366,
    0x333399, 0x333333,
];

pub(super) fn palette_color(index: usize) -> Option<Color> {
    let slot = if index < 8 { index } else { index - 8 };
    PALETTE.get(slot).map(|rgb| {
        let [_, r, g, b] = rgb.to_be_bytes();
        Color::rgb(r, g, b)
    })
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Script {
    Superscript,
    Subscript,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub(super) struct Font {
    pub style: TextStyle,
    pub script: Option<Script>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(super) enum Horizontal {
    /// Numbers right, text left, logical values and errors centred.
    #[default]
    General,
    Left,
    Center,
    Right,
    Justify,
    /// Centred over the empty cells to the right that share this alignment.
    CenterContinuous,
    /// The content is repeated across the width.
    Fill,
}

#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub(super) struct Alignment {
    pub horizontal: Horizontal,
    pub vertical: Option<VerticalAlign>,
    pub wrap: bool,
    pub indent: u32,
    pub rotated: bool,
    pub shrink: bool,
}

#[derive(Debug, Clone, Default)]
pub(super) struct CellStyle {
    pub font: Font,
    pub fill: Option<Color>,
    pub borders: CellBorders,
    pub diagonal_border: bool,
    pub alignment: Alignment,
    format_id: u32,
}

/// How a cell's number format was found.
pub(super) enum FormatSource {
    Known(NumberFormat),
    /// A currency format whose symbol the file leaves to the computer.
    CurrencyWithoutSymbol(NumberFormat),
    /// The file refers to a format it never declares.
    Undeclared,
}

pub(super) struct Styles {
    cells: Vec<CellStyle>,
    codes: HashMap<u32, String>,
    formats: HashMap<u32, FormatSource>,
    default_font: Font,
    indexed_colors: Vec<Color>,
    /// Built-in style names appear in the language of the Excel that saved the file.
    pub turkish_style_names: bool,
    /// Conditional formats can replace a cell's number format, which would change its text.
    pub conditional_number_formats: Vec<bool>,
}

impl Styles {
    pub fn parse(package: &Package<'_>, part: Option<&str>, theme: &Theme) -> Result<Self> {
        let mut styles = Self {
            cells: Vec::new(),
            codes: HashMap::new(),
            formats: HashMap::new(),
            default_font: Font::default(),
            indexed_colors: Vec::new(),
            turkish_style_names: false,
            conditional_number_formats: Vec::new(),
        };
        let text = match part {
            Some(part) => package.text(part)?,
            None => None,
        };
        let Some(text) = text else {
            styles.cells.push(CellStyle::default());
            return Ok(styles);
        };
        let xml = package.parse(text, "styles.xml")?;
        let root = xml.root_element();
        let section = |name: &str| child(root, name).into_iter().flat_map(elements);

        styles.indexed_colors = child(root, "colors")
            .and_then(|c| child(c, "indexedColors"))
            .into_iter()
            .flat_map(elements)
            .map(|c| c.attribute("rgb").and_then(argb).unwrap_or(Color::BLACK))
            .collect();
        let indexed = styles.indexed_colors.clone();
        let colors = Colors::new(theme, &indexed);

        for format in section("numFmts") {
            if let (Some(id), Some(code)) =
                (integer(format, "numFmtId"), format.attribute("formatCode"))
            {
                styles.codes.insert(id, code.to_string());
            }
        }
        let fonts: Vec<Font> = section("fonts").map(|n| colors.font(n)).collect();
        let fills: Vec<Option<Color>> = section("fills").map(|n| colors.fill(n)).collect();
        let borders: Vec<(CellBorders, bool)> =
            section("borders").map(|n| colors.borders(n)).collect();
        styles.default_font = fonts.first().cloned().unwrap_or_default();
        styles.cells = section("cellXfs")
            .map(|xf| {
                let index = |name| integer(xf, name).unwrap_or(0) as usize;
                let (borders, diagonal_border) =
                    borders.get(index("borderId")).copied().unwrap_or_default();
                CellStyle {
                    font: fonts
                        .get(index("fontId"))
                        .unwrap_or(&styles.default_font)
                        .clone(),
                    fill: fills.get(index("fillId")).copied().flatten(),
                    borders,
                    diagonal_border,
                    alignment: child(xf, "alignment").map(alignment).unwrap_or_default(),
                    format_id: integer(xf, "numFmtId").unwrap_or(0),
                }
            })
            .collect();
        if styles.cells.is_empty() {
            styles.cells.push(CellStyle::default());
        }
        styles.turkish_style_names = section("cellStyles").any(|s| {
            matches!(
                s.attribute("name"),
                Some("Virgül" | "Yüzde" | "Köprü" | "Para Birimi" | "ParaBirimi" | "Binlik Ayracı")
            )
        });
        styles.conditional_number_formats = section("dxfs")
            .map(|dxf| child(dxf, "numFmt").is_some())
            .collect();
        Ok(styles)
    }

    /// Whether a format used by some cell style names Turkish as its language.
    pub fn formats_mention_turkish(&self) -> bool {
        self.cells
            .iter()
            .filter_map(|c| self.codes.get(&c.format_id))
            .any(|code| NumberFormat::parse(code, Conventions::Unstated).mentions_turkish())
    }

    pub fn resolve_formats(&mut self, conventions: Conventions) {
        for cell in &self.cells {
            let id = cell.format_id;
            let code = self.codes.get(&id).map(String::as_str);
            self.formats
                .entry(id)
                .or_insert_with(|| resolve_format(id, code, conventions));
        }
    }

    /// Style number `index`, or `None` when the sheet points at a style that does not exist.
    pub fn cell(&self, index: usize) -> Option<&CellStyle> {
        self.cells.get(index)
    }

    pub fn fallback_cell(&self) -> &CellStyle {
        &self.cells[0]
    }

    pub fn format(&self, style: &CellStyle) -> &FormatSource {
        self.formats
            .get(&style.format_id)
            .unwrap_or(&FormatSource::Undeclared)
    }

    /// Palette that replaces the default one, if the workbook brings its own.
    pub fn indexed_colors(&self) -> &[Color] {
        &self.indexed_colors
    }

    pub fn default_font(&self) -> &Font {
        &self.default_font
    }
}

fn resolve_format(id: u32, code: Option<&str>, conventions: Conventions) -> FormatSource {
    // Excel shows these two ids in the computer's own date order. Files that spell the code out
    // still mean the regional date as long as they repeat the US pattern from the standard.
    if matches!(id, 14 | 22)
        && code.is_none_or(|c| {
            let c = c.to_ascii_lowercase();
            c.starts_with("m/d/yy") || c.starts_with("mm-dd-yy") || c.starts_with("mm/dd/yy")
        })
    {
        return FormatSource::Known(NumberFormat::regional_date(id == 22, conventions));
    }
    if let Some(code) = code {
        return FormatSource::Known(NumberFormat::parse(code, conventions));
    }
    if let Some(format) = NumberFormat::builtin(id, conventions) {
        return FormatSource::Known(format);
    }
    // Ids 5 to 8, 42 and 44 carry a currency symbol, but which one is up to the computer.
    let same_without_symbol = match id {
        5 => 37,
        6 => 38,
        7 => 39,
        8 => 40,
        42 => 41,
        44 => 43,
        _ => return FormatSource::Undeclared,
    };
    match NumberFormat::builtin(same_without_symbol, conventions) {
        Some(format) => FormatSource::CurrencyWithoutSymbol(format),
        None => FormatSource::Undeclared,
    }
}

fn alignment(node: Node<'_, '_>) -> Alignment {
    let horizontal = match node.attribute("horizontal") {
        Some("left") => Horizontal::Left,
        Some("center") => Horizontal::Center,
        Some("right") => Horizontal::Right,
        Some("justify" | "distributed") => Horizontal::Justify,
        Some("centerContinuous") => Horizontal::CenterContinuous,
        Some("fill") => Horizontal::Fill,
        _ => Horizontal::General,
    };
    Alignment {
        horizontal,
        vertical: match node.attribute("vertical") {
            Some("top" | "justify") => Some(VerticalAlign::Top),
            Some("center" | "distributed") => Some(VerticalAlign::Center),
            Some("bottom") => Some(VerticalAlign::Bottom),
            _ => None,
        },
        // Justified text always wraps in Excel, whatever the flag says.
        wrap: is_true(node, "wrapText") || horizontal == Horizontal::Justify,
        // Excel allows 250 levels; the cap keeps a hostile value from producing absurd indents.
        indent: integer(node, "indent").unwrap_or(0).min(250),
        rotated: integer(node, "textRotation").is_some_and(|r| r != 0),
        shrink: is_true(node, "shrinkToFit"),
    }
}

#[derive(Debug, Default)]
pub(super) struct Theme {
    pub name: String,
    colors: Vec<Color>,
}

impl Theme {
    pub fn parse(package: &Package<'_>, part: Option<&str>) -> Result<Self> {
        let Some(text) = part.map(|p| package.text(p)).transpose()?.flatten() else {
            return Ok(Self::default());
        };
        let xml = package.parse(text, "theme")?;
        let root = xml.root_element();
        let scheme = child(root, "themeElements").and_then(|e| child(e, "clrScheme"));
        let mut colors: Vec<Color> = scheme
            .into_iter()
            .flat_map(elements)
            .map(|slot| {
                elements(slot)
                    .next()
                    .and_then(|c| c.attribute("lastClr").or_else(|| c.attribute("val")))
                    .and_then(argb)
                    .unwrap_or(Color::BLACK)
            })
            .collect();
        // Sheets number the light colour of each pair first, the theme lists the dark one first.
        if colors.len() >= 4 {
            colors.swap(0, 1);
            colors.swap(2, 3);
        }
        Ok(Self {
            name: root.attribute("name").unwrap_or_default().to_string(),
            colors,
        })
    }

    /// Colour of a drawing, given directly or by the name of its theme slot.
    pub fn drawing_color(&self, fill: Node<'_, '_>) -> Option<Color> {
        if let Some(rgb) = child(fill, "srgbClr").and_then(|c| c.attribute("val")) {
            return argb(rgb);
        }
        let index = match child(fill, "schemeClr")?.attribute("val")? {
            "bg1" | "lt1" => 0,
            "tx1" | "dk1" => 1,
            "bg2" | "lt2" => 2,
            "tx2" | "dk2" => 3,
            "hlink" => 10,
            "folHlink" => 11,
            name => {
                let accent: usize = name.strip_prefix("accent")?.parse().ok()?;
                (1..=6).contains(&accent).then_some(accent + 3)?
            }
        };
        self.color(index, 0.0)
    }

    pub fn color(&self, index: usize, tint: f64) -> Option<Color> {
        self.colors.get(index).map(|c| tinted(*c, tint))
    }
}

pub(super) struct Colors<'a> {
    theme: &'a Theme,
    indexed: &'a [Color],
}

impl<'a> Colors<'a> {
    pub fn new(theme: &'a Theme, indexed: &'a [Color]) -> Self {
        Self { theme, indexed }
    }

    pub fn color(&self, node: Node<'_, '_>) -> Option<Color> {
        let tint = number(node, "tint").unwrap_or(0.0);
        if let Some(rgb) = node.attribute("rgb") {
            return argb(rgb).map(|c| tinted(c, tint));
        }
        if let Some(theme) = integer(node, "theme") {
            return self.theme.color(theme as usize, tint);
        }
        let index = integer(node, "indexed")? as usize;
        self.indexed
            .get(index)
            .copied()
            .or_else(|| palette_color(index))
            .map(|c| tinted(c, tint))
    }

    /// Reads `<font>` and the `<rPr>` of rich text, which name the font differently.
    pub fn font(&self, node: Node<'_, '_>) -> Font {
        let value = |name: &str| child(node, name).map(|n| n.attribute("val"));
        let flag = |name: &str| {
            Some(value(name).is_some_and(|v| !matches!(v, Some("0" | "false" | "none"))))
        };
        Font {
            style: TextStyle {
                font_family: value("name")
                    .or_else(|| value("rFont"))
                    .flatten()
                    .map(str::to_string),
                font_size_pt: child(node, "sz")
                    .and_then(|n| number(n, "val"))
                    .filter(|s| (1.0..=409.0).contains(s)),
                bold: flag("b"),
                italic: flag("i"),
                underline: flag("u"),
                strikethrough: flag("strike"),
                foreground: child(node, "color").and_then(|c| self.color(c)),
                background: None,
            },
            script: match value("vertAlign").flatten() {
                Some("superscript") => Some(Script::Superscript),
                Some("subscript") => Some(Script::Subscript),
                _ => None,
            },
        }
    }

    fn fill(&self, node: Node<'_, '_>) -> Option<Color> {
        if let Some(gradient) = child(node, "gradientFill") {
            return elements(gradient)
                .find_map(|stop| child(stop, "color"))
                .and_then(|c| self.color(c));
        }
        let pattern = child(node, "patternFill")?;
        let color = |name: &str| child(pattern, name).and_then(|c| self.color(c));
        // Share of the pattern colour in the area; the rest shows the background colour.
        let share = match pattern.attribute("patternType")? {
            "none" => return None,
            "solid" => return color("fgColor"),
            "gray0625" => 0.0625,
            "gray125" => 0.125,
            "lightGray" => 0.25,
            "darkGray" => 0.75,
            _ => 0.5,
        };
        let front = color("fgColor").unwrap_or(Color::BLACK);
        let back = color("bgColor").unwrap_or(Color::WHITE);
        let mix =
            |f: u8, b: u8| (f64::from(f) * share + f64::from(b) * (1.0 - share)).round() as u8;
        Some(Color::rgb(
            mix(front.r, back.r),
            mix(front.g, back.g),
            mix(front.b, back.b),
        ))
    }

    fn borders(&self, node: Node<'_, '_>) -> (CellBorders, bool) {
        let edge = |names: [&str; 2]| {
            names
                .into_iter()
                .find_map(|n| child(node, n))
                .and_then(|e| self.edge(e))
        };
        let borders = CellBorders {
            top: edge(["top", "top"]),
            right: edge(["right", "end"]),
            bottom: edge(["bottom", "bottom"]),
            left: edge(["left", "start"]),
        };
        let diagonal = (is_true(node, "diagonalUp") || is_true(node, "diagonalDown"))
            && edge(["diagonal", "diagonal"]).is_some();
        (borders, diagonal)
    }

    fn edge(&self, node: Node<'_, '_>) -> Option<BorderEdge> {
        let (style, width_pt) = match node.attribute("style")? {
            "none" => return None,
            "hair" => (BorderStyle::Dotted, 0.5),
            "dotted" => (BorderStyle::Dotted, 0.75),
            "dashed" | "dashDot" | "dashDotDot" => (BorderStyle::Dashed, 0.75),
            "mediumDashed" | "mediumDashDot" | "mediumDashDotDot" | "slantDashDot" => {
                (BorderStyle::Dashed, 1.5)
            }
            "medium" => (BorderStyle::Single, 1.5),
            "thick" => (BorderStyle::Thick, 2.25),
            "double" => (BorderStyle::Double, 2.25),
            _ => (BorderStyle::Single, 0.75),
        };
        Some(BorderEdge {
            style,
            width_pt,
            color: child(node, "color")
                .and_then(|c| self.color(c))
                .unwrap_or(Color::BLACK),
        })
    }
}

/// `AARRGGBB`; Excel ignores the alpha byte and tools write both 00 and FF there.
fn argb(text: &str) -> Option<Color> {
    let digits = text.trim();
    // `Color::from_hex` slices by byte, so anything but plain hex must not reach it.
    if !digits.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    Color::from_hex(if digits.len() == 8 {
        &digits[2..]
    } else {
        digits
    })
}

/// Applies a theme tint: the lightness moves towards black (negative) or white (positive).
fn tinted(color: Color, tint: f64) -> Color {
    if tint == 0.0 {
        return color;
    }
    let tint = tint.clamp(-1.0, 1.0);
    let [r, g, b] = [color.r, color.g, color.b].map(|c| f64::from(c) / 255.0);
    let (max, min) = (r.max(g).max(b), r.min(g).min(b));
    let lightness = (max + min) / 2.0;
    let target = if tint < 0.0 {
        lightness * (1.0 + tint)
    } else {
        lightness * (1.0 - tint) + tint
    };
    // With hue and saturation fixed, every channel scales with the chroma available at the
    // new lightness, so the full HSL round trip is not needed.
    let range = |l: f64| 1.0 - (2.0 * l - 1.0).abs();
    let scale = if range(lightness) > 0.0 {
        range(target) / range(lightness)
    } else {
        0.0
    };
    let channel = |c: f64| {
        (((c - lightness) * scale + target) * 255.0)
            .round()
            .clamp(0.0, 255.0)
    };
    Color::rgb(channel(r) as u8, channel(g) as u8, channel(b) as u8)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tint_changes_lightness_only() {
        assert_eq!(tinted(Color::BLACK, 0.5), Color::rgb(128, 128, 128));
        assert_eq!(tinted(Color::WHITE, -0.25), Color::rgb(191, 191, 191));
        assert_eq!(
            tinted(Color::rgb(68, 114, 196), 0.0),
            Color::rgb(68, 114, 196)
        );
        // Excel's "Blue, Accent 1, Lighter 80%" for the 2013 theme.
        let light = tinted(Color::rgb(68, 114, 196), 0.799_981_688_894_314_4);
        assert_eq!(light, Color::rgb(218, 227, 243));
    }

    #[test]
    fn palette_starts_at_eight_and_ends_at_sixty_three() {
        assert_eq!(palette_color(8), Some(Color::BLACK));
        assert_eq!(palette_color(2), Some(Color::rgb(255, 0, 0)));
        assert_eq!(palette_color(63), Some(Color::rgb(0x33, 0x33, 0x33)));
        assert_eq!(palette_color(64), None);
    }
}
