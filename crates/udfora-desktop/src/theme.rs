//! Colours and measures from `docs/DESIGN.md`.

use iced::widget::{container, text_input};
use iced::{Border, Color, Theme, color};

pub const SMALL: f32 = 12.0;
pub const BODY: f32 = 13.0;
pub const LEAD: f32 = 15.0;
pub const TITLE: f32 = 18.0;
pub const DISPLAY: f32 = 26.0;

/// Controls are slightly rounded, panels and pages are not.
pub const CONTROL_RADIUS: f32 = 4.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ThemePreference {
    #[default]
    System,
    Light,
    Dark,
}

impl ThemePreference {
    pub const ALL: [Self; 3] = [Self::System, Self::Light, Self::Dark];

    pub fn palette(self, system_is_dark: bool) -> Palette {
        match self {
            Self::Light => LIGHT,
            Self::Dark => DARK,
            Self::System if system_is_dark => DARK,
            Self::System => LIGHT,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Palette {
    pub canvas: Color,
    pub surface: Color,
    pub well: Color,
    /// Separates areas; carries no meaning.
    pub hairline: Color,
    /// Outlines of controls, at least 3:1 against everything they sit on.
    pub outline: Color,
    pub text: Color,
    pub text_muted: Color,
    pub accent: Color,
    pub on_accent: Color,
    pub success: Color,
    pub warning: Color,
    pub error: Color,
}

pub const LIGHT: Palette = Palette {
    canvas: color!(0xF7F6F2),
    surface: color!(0xFFFFFF),
    well: color!(0xEFEDE7),
    hairline: color!(0xD6D2C8),
    outline: color!(0x736E63),
    text: color!(0x17191C),
    text_muted: color!(0x4C515A),
    accent: color!(0x1E4E79),
    on_accent: color!(0xFFFFFF),
    success: color!(0x166534),
    warning: color!(0x854D0E),
    error: color!(0x991B1B),
};

pub const DARK: Palette = Palette {
    canvas: color!(0x121417),
    surface: color!(0x1A1D22),
    well: color!(0x22262D),
    hairline: color!(0x343A44),
    outline: color!(0x7B8595),
    text: color!(0xF3F2EE),
    text_muted: color!(0xB4B9C2),
    accent: color!(0x5B9BD5),
    on_accent: color!(0x121417),
    success: color!(0x4ADE80),
    warning: color!(0xFACC15),
    error: color!(0xF87171),
};

impl Palette {
    /// Behind the selected option of a group. The solid accent is kept for the main action.
    pub fn selection(self) -> Color {
        mix(self.surface, self.accent, 0.1)
    }

    pub fn iced_theme(self) -> Theme {
        Theme::custom(
            "Udfora",
            iced::theme::Palette {
                background: self.canvas,
                text: self.text,
                primary: self.accent,
                success: self.success,
                warning: self.warning,
                danger: self.error,
            },
        )
    }

    pub fn area(self, background: Color) -> impl Fn(&Theme) -> container::Style {
        move |_| container::Style {
            text_color: Some(self.text),
            background: Some(background.into()),
            ..container::Style::default()
        }
    }

    pub fn input(self) -> impl Fn(&Theme, text_input::Status) -> text_input::Style {
        move |_, status| {
            let focused = matches!(status, text_input::Status::Focused { .. });
            text_input::Style {
                background: self.surface.into(),
                border: Border {
                    color: if focused { self.accent } else { self.outline },
                    width: if focused { 2.0 } else { 1.0 },
                    radius: CONTROL_RADIUS.into(),
                },
                icon: self.text_muted,
                placeholder: self.text_muted,
                value: self.text,
                selection: Color {
                    a: 0.3,
                    ..self.accent
                },
            }
        }
    }
}

pub fn mix(a: Color, b: Color, amount: f32) -> Color {
    let blend = |a: f32, b: f32| a + (b - a) * amount;
    Color::from_rgb(blend(a.r, b.r), blend(a.g, b.g), blend(a.b, b.b))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn contrast(a: Color, b: Color) -> f32 {
        let (a, b) = (a.relative_luminance(), b.relative_luminance());
        (a.max(b) + 0.05) / (a.min(b) + 0.05)
    }

    #[test]
    fn text_and_control_outlines_are_readable_in_both_themes() {
        for p in [LIGHT, DARK] {
            for background in [p.canvas, p.surface, p.well] {
                for ink in [
                    p.text,
                    p.text_muted,
                    p.accent,
                    p.success,
                    p.warning,
                    p.error,
                ] {
                    let ratio = contrast(ink, background);
                    assert!(ratio >= 4.5, "{ink:?} on {background:?}: {ratio}");
                }
                assert!(contrast(p.outline, background) >= 3.0, "{background:?}");
            }
            assert!(contrast(p.on_accent, p.accent) >= 4.5);
            assert!(contrast(p.accent, p.selection()) >= 4.5);
        }
    }

    #[test]
    fn the_system_preference_follows_the_desktop() {
        assert_eq!(ThemePreference::System.palette(true), DARK);
        assert_eq!(ThemePreference::System.palette(false), LIGHT);
        assert_eq!(ThemePreference::Light.palette(true), LIGHT);
        assert_eq!(ThemePreference::Dark.palette(false), DARK);
    }
}
