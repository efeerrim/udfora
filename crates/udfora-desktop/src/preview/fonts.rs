//! Maps document fonts to installed ones and measures text with the same shaper that draws it.

use std::collections::HashMap;
use std::sync::{Mutex, OnceLock, PoisonError};

use iced::advanced::graphics::text as graphics_text;
use iced::advanced::text::{self, Paragraph as _, Shaping, Wrapping};
use iced::alignment;
use iced::font::{Family, Font, Style, Weight};
use iced::{Pixels, Size};

use super::layout::{FontKey, TextMeasure};

/// Free families with the same character widths as the fonts common in Turkish legal documents.
const METRIC_TWINS: [(&str, &[&str]); 8] = [
    (
        "times new roman",
        &["Liberation Serif", "Tinos", "Nimbus Roman"],
    ),
    ("times", &["Liberation Serif", "Tinos", "Nimbus Roman"]),
    ("arial", &["Liberation Sans", "Arimo", "Nimbus Sans"]),
    ("helvetica", &["Liberation Sans", "Arimo", "Nimbus Sans"]),
    (
        "courier new",
        &["Liberation Mono", "Cousine", "Nimbus Mono PS"],
    ),
    ("calibri", &["Carlito"]),
    ("cambria", &["Caladea"]),
    ("georgia", &["Gelasio"]),
];

/// The installed font closest to the one a document asks for.
pub fn installed_font(key: &FontKey) -> Font {
    Font {
        family: installed_family(&key.family),
        weight: if key.bold {
            Weight::Bold
        } else {
            Weight::Normal
        },
        style: if key.italic {
            Style::Italic
        } else {
            Style::Normal
        },
        ..Font::DEFAULT
    }
}

fn installed_family(name: &str) -> Family {
    static RESOLVED: OnceLock<Mutex<HashMap<String, Family>>> = OnceLock::new();
    const MAX_REMEMBERED: usize = 512;

    let wanted = name.trim().to_lowercase();
    let resolved = RESOLVED.get_or_init(Mutex::default);
    if let Some(family) = resolved
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .get(&wanted)
    {
        return *family;
    }

    let twins = METRIC_TWINS
        .iter()
        .find(|(family, _)| *family == wanted)
        .map_or(&[][..], |(_, twins)| twins);
    let family = std::iter::once(wanted.as_str())
        .chain(twins.iter().copied())
        .find_map(find_installed)
        .unwrap_or_else(|| generic_family(&wanted));

    let mut resolved = resolved.lock().unwrap_or_else(PoisonError::into_inner);
    if resolved.len() < MAX_REMEMBERED {
        resolved.insert(wanted, family);
    }
    family
}

/// Iced needs `'static` family names. Only names of installed fonts are kept, each one once, so a
/// document cannot grow this list.
fn find_installed(name: &str) -> Option<Family> {
    static INSTALLED: OnceLock<HashMap<String, &'static str>> = OnceLock::new();
    INSTALLED
        .get_or_init(|| {
            let mut system = graphics_text::font_system()
                .write()
                .unwrap_or_else(PoisonError::into_inner);
            let mut names: HashMap<String, &'static str> = HashMap::new();
            for face in system.raw().db().faces() {
                for (family, _) in &face.families {
                    names
                        .entry(family.to_lowercase())
                        .or_insert_with(|| Box::leak(family.clone().into_boxed_str()));
                }
            }
            names
        })
        .get(&name.to_lowercase())
        .map(|family| Family::Name(family))
}

fn generic_family(name: &str) -> Family {
    let has = |parts: &[&str]| parts.iter().any(|p| name.contains(p));
    if has(&["courier", "mono", "consol"]) {
        Family::Monospace
    } else if !has(&["sans"])
        && has(&[
            "times", "roman", "serif", "georgia", "garamond", "cambria", "palatino", "book",
        ])
    {
        Family::Serif
    } else {
        Family::SansSerif
    }
}

/// Measures words with the text engine of the user interface and remembers their widths.
#[derive(Default)]
pub struct ShapedMeasure {
    widths: HashMap<FontKey, HashMap<String, f32>>,
    remembered: usize,
}

impl ShapedMeasure {
    const SAMPLE_PT: f32 = 64.0;
    const MAX_REMEMBERED: usize = 60_000;

    fn shape(text: &str, font: &FontKey) -> f32 {
        graphics_text::Paragraph::with_text(text::Text {
            content: text,
            bounds: Size::INFINITE,
            size: Pixels(Self::SAMPLE_PT),
            line_height: text::LineHeight::default(),
            font: installed_font(font),
            align_x: text::Alignment::Default,
            align_y: alignment::Vertical::Top,
            shaping: Shaping::Advanced,
            wrapping: Wrapping::None,
        })
        .min_width()
            / Self::SAMPLE_PT
    }
}

impl TextMeasure for ShapedMeasure {
    fn advance(&mut self, text: &str, font: &FontKey) -> f32 {
        if let Some(width) = self.widths.get(font).and_then(|words| words.get(text)) {
            return *width;
        }
        // A trailing space has no width of its own in a shaped paragraph.
        let width = if text == " " {
            Self::shape("n n", font) - Self::shape("nn", font)
        } else {
            Self::shape(text, font)
        };
        if self.remembered < Self::MAX_REMEMBERED {
            self.remembered += 1;
            self.widths
                .entry(font.clone())
                .or_default()
                .insert(text.to_string(), width);
        }
        width
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key(family: &str, bold: bool) -> FontKey {
        FontKey {
            family: family.into(),
            bold,
            italic: false,
        }
    }

    #[test]
    fn unknown_fonts_fall_back_to_a_generic_family_of_the_same_kind() {
        assert_eq!(generic_family("some serif"), Family::Serif);
        assert_eq!(generic_family("other sans serif"), Family::SansSerif);
        assert_eq!(generic_family("courier 10"), Family::Monospace);
        assert_eq!(
            installed_family("No Such Font 4711"),
            installed_family("no such font 4711 ")
        );
    }

    #[test]
    fn measured_widths_grow_with_the_text_and_are_stable() {
        let mut measure = ShapedMeasure::default();
        let font = key("Times New Roman", false);
        let one = measure.advance("İstanbul", &font);
        assert!(one > 0.0);
        assert_eq!(measure.advance("İstanbul", &font), one);
        assert!(measure.advance("İstanbul Adliyesi", &font) > one);
        assert!(measure.advance(" ", &font) > 0.0);
    }
}
