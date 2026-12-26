use serde::{Deserialize, Serialize};

/// RGBA color represented independently of platform or XML format conventions.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Color {
    pub r: u8,
    pub g: u8,
    pub b: u8,
    pub a: u8,
}

impl Color {
    pub const BLACK: Self = Self {
        r: 0,
        g: 0,
        b: 0,
        a: 255,
    };

    pub const WHITE: Self = Self {
        r: 255,
        g: 255,
        b: 255,
        a: 255,
    };

    pub const fn rgb(r: u8, g: u8, b: u8) -> Self {
        Self { r, g, b, a: 255 }
    }

    /// Parses 6-digit hex color strings such as `"FF00AA"` or `"#FF00AA"`.
    pub fn from_hex(hex: &str) -> Option<Self> {
        let s = hex.trim().trim_start_matches('#');
        if s.len() != 6 || !s.is_ascii() {
            return None;
        }
        let r = u8::from_str_radix(&s[0..2], 16).ok()?;
        let g = u8::from_str_radix(&s[2..4], 16).ok()?;
        let b = u8::from_str_radix(&s[4..6], 16).ok()?;
        Some(Self::rgb(r, g, b))
    }

    /// Converts to Java Swing `Color.getRGB()` signed 32-bit ARGB integer used in UDF XML.
    pub fn to_java_argb(self) -> i32 {
        let u = ((self.a as u32) << 24)
            | ((self.r as u32) << 16)
            | ((self.g as u32) << 8)
            | (self.b as u32);
        u as i32
    }

    /// Parses Java Swing `Color.getRGB()` signed 32-bit ARGB integer.
    pub fn from_java_argb(argb: i32) -> Self {
        let u = argb as u32;
        Self {
            a: ((u >> 24) & 0xFF) as u8,
            r: ((u >> 16) & 0xFF) as u8,
            g: ((u >> 8) & 0xFF) as u8,
            b: (u & 0xFF) as u8,
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct TextStyle {
    pub font_family: Option<String>,
    pub font_size_pt: Option<f64>,
    pub bold: Option<bool>,
    pub italic: Option<bool>,
    pub underline: Option<bool>,
    pub strikethrough: Option<bool>,
    pub foreground: Option<Color>,
    pub background: Option<Color>,
}

impl TextStyle {
    /// Applies non-`None` overrides from `child` onto `self`.
    pub fn merge_over(&self, child: &Self) -> Self {
        Self {
            font_family: child
                .font_family
                .clone()
                .or_else(|| self.font_family.clone()),
            font_size_pt: child.font_size_pt.or(self.font_size_pt),
            bold: child.bold.or(self.bold),
            italic: child.italic.or(self.italic),
            underline: child.underline.or(self.underline),
            strikethrough: child.strikethrough.or(self.strikethrough),
            foreground: child.foreground.or(self.foreground),
            background: child.background.or(self.background),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TextAlignment {
    #[default]
    Left,
    Center,
    Right,
    Justify,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LineSpacing {
    /// Relative multiplier where `1.0` is single spacing and `1.5` is 1.5x spacing.
    Multiplier(f64),
    /// Fixed spacing in points.
    ExactPt(f64),
    /// Minimum spacing in points.
    AtLeastPt(f64),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ListKind {
    Bulleted,
    Numbered,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ListItem {
    pub kind: ListKind,
    pub level: u8,
    pub list_id: String,
    pub marker_style: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TabAlignment {
    Left,
    Center,
    Right,
    Decimal,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TabLeader {
    None,
    Dot,
    Dash,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TabStop {
    pub position_pt: f64,
    pub alignment: TabAlignment,
    pub leader: TabLeader,
}

impl TabStop {
    /// The same tab stop measured from a point `offset_pt` further right, or `None` if it does not
    /// lie to the right of that point.
    pub fn shifted(&self, offset_pt: f64) -> Option<Self> {
        let position_pt = self.position_pt - offset_pt;
        (position_pt > 0.5).then_some(Self {
            position_pt,
            ..*self
        })
    }
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct ParagraphStyle {
    pub alignment: Option<TextAlignment>,
    pub left_indent_pt: Option<f64>,
    pub right_indent_pt: Option<f64>,
    pub first_line_indent_pt: Option<f64>,
    pub hanging_indent_pt: Option<f64>,
    pub space_before_pt: Option<f64>,
    pub space_after_pt: Option<f64>,
    pub line_spacing: Option<LineSpacing>,
    pub page_break_before: bool,
    pub keep_with_next: bool,
    pub list: Option<ListItem>,
    pub tabs: Vec<TabStop>,
}

impl ParagraphStyle {
    pub fn merge_over(&self, child: &Self) -> Self {
        Self {
            alignment: child.alignment.or(self.alignment),
            left_indent_pt: child.left_indent_pt.or(self.left_indent_pt),
            right_indent_pt: child.right_indent_pt.or(self.right_indent_pt),
            first_line_indent_pt: child.first_line_indent_pt.or(self.first_line_indent_pt),
            hanging_indent_pt: child.hanging_indent_pt.or(self.hanging_indent_pt),
            space_before_pt: child.space_before_pt.or(self.space_before_pt),
            space_after_pt: child.space_after_pt.or(self.space_after_pt),
            line_spacing: child.line_spacing.or(self.line_spacing),
            page_break_before: self.page_break_before || child.page_break_before,
            keep_with_next: self.keep_with_next || child.keep_with_next,
            list: child.list.clone().or_else(|| self.list.clone()),
            tabs: if child.tabs.is_empty() {
                self.tabs.clone()
            } else {
                child.tabs.clone()
            },
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct StyleDefinition {
    pub name: String,
    pub description: Option<String>,
    pub based_on: Option<String>,
    pub text: TextStyle,
    pub paragraph: ParagraphStyle,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hex_colors_from_hostile_input_never_panic() {
        assert_eq!(Color::from_hex("#1F4E79"), Some(Color::rgb(31, 78, 121)));
        // Six bytes, but the first character boundary is at byte three.
        for bad in ["€€", "auto", "", "12345", "çöşğ", "GG0000"] {
            assert_eq!(Color::from_hex(bad), None, "{bad}");
        }
    }
}
