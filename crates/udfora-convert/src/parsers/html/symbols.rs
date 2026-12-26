//! Letters set in a symbol font stand for pictures: `§` in Wingdings is a small square and `a` in
//! Symbol is α. Without the font they would read as wrong text, so they become Unicode characters.

/// Text with every glyph of a symbol font replaced by the character it shows.
pub(super) struct Mapped {
    pub(super) text: String,
    /// Some glyph has no known equivalent and was left as the letter in the file.
    pub(super) is_incomplete: bool,
}

/// Returns `None` when `font` is an ordinary text font and `text` needs no change.
pub(super) fn to_unicode(text: &str, font: Option<&str>) -> Option<Mapped> {
    let table = match font.map(str::to_ascii_lowercase).as_deref() {
        Some("symbol") => symbol,
        Some("wingdings") => wingdings,
        Some("wingdings 2") => wingdings_2,
        Some("webdings") => webdings,
        // Office writes glyphs of its symbol fonts into the private use area.
        _ if text.contains(is_private_glyph) => private_only,
        _ => return None,
    };
    let mut is_incomplete = false;
    let text = text
        .chars()
        .map(|c| {
            let code = match c {
                c if is_private_glyph(c) => u32::from(c) - 0xF000,
                c if c.is_whitespace() || c == '\u{A0}' || u32::from(c) > 0xFF => return c,
                c => u32::from(c),
            };
            table(code, c).unwrap_or_else(|| {
                is_incomplete = true;
                c
            })
        })
        .collect();
    Some(Mapped {
        text,
        is_incomplete,
    })
}

pub(super) fn is_symbol_font(name: &str) -> bool {
    ["symbol", "wingdings", "wingdings 2", "webdings"]
        .iter()
        .any(|font| name.eq_ignore_ascii_case(font))
}

fn is_private_glyph(c: char) -> bool {
    ('\u{F020}'..='\u{F0FF}').contains(&c)
}

fn private_only(code: u32, c: char) -> Option<char> {
    if is_private_glyph(c) {
        symbol(code, c)
    } else {
        Some(c)
    }
}

fn pick(from: u32, glyphs: &str, code: u32) -> Option<char> {
    let index = usize::try_from(code.checked_sub(from)?).ok()?;
    glyphs.chars().nth(index).filter(|c| *c != ' ')
}

fn symbol(code: u32, _: char) -> Option<char> {
    match code {
        0x20 => Some(' '),
        0x21..=0x7E => pick(
            0x21,
            "!∀#∃%&∋()∗+,−./0123456789:;<=>?≅ΑΒΧΔΕΦΓΗΙϑΚΛΜΝΟΠΘΡΣΤΥςΩΞΨΖ[∴]⊥_‾αβχδεφγηιϕκλμνοπθρστυϖωξψζ{|}∼",
            code,
        ),
        0xA1..=0xF2 => pick(
            0xA1,
            "ϒ′≤⁄∞ƒ♣♦♥♠↔←↑→↓°±″≥×∝∂•÷≠≡≈…  ↵ℵℑℜ℘⊗⊕∅∩∪⊃⊇⊄⊂⊆∈∉∠∇®©™∏√⋅¬∧∨⇔⇐⇑⇒⇓◊〈®©™∑           〉∫",
            code,
        ),
        _ => None,
    }
}

fn wingdings(code: u32, _: char) -> Option<char> {
    match code {
        0x20 => Some(' '),
        0x81..=0x8A => pick(0x81, "①②③④⑤⑥⑦⑧⑨⑩", code),
        0x8C..=0x95 => pick(0x8C, "❶❷❸❹❺❻❼❽❾❿", code),
        _ => Some(match code {
            0x22 => '✂',
            0x28 => '☎',
            0x2A => '✉',
            0x3F => '✍',
            0x45 => '☜',
            0x46 => '☞',
            0x47 => '☝',
            0x48 => '☟',
            0x4A => '☺',
            0x4C => '☹',
            0x52 => '☼',
            0x6C | 0x9F => '●',
            0x6D | 0xA1 => '○',
            0x6E => '■',
            0x6F | 0xA8 => '□',
            0x71 => '❑',
            0x72 => '❒',
            0x73..=0x75 | 0x77 => '◆',
            0x76 => '❖',
            0x78 | 0xFD => '☒',
            0x9E => '·',
            0xA4 => '◉',
            0xA5 => '◎',
            0xA7 => '▪',
            0xAB => '★',
            0xAC => '✶',
            0xD8 => '➢',
            0xDF => '←',
            0xE0 | 0xE8 => '→',
            0xE1 => '↑',
            0xE2 => '↓',
            0xEF => '⇦',
            0xF0 => '⇨',
            0xFB => '✗',
            0xFC => '✓',
            0xFE => '☑',
            _ => return None,
        }),
    }
}

fn wingdings_2(code: u32, _: char) -> Option<char> {
    Some(match code {
        0x20 => ' ',
        0x4F => '✗',
        0x50 => '✓',
        0x51 | 0x53 => '☒',
        0x52 => '☑',
        0xA3 => '□',
        _ => return None,
    })
}

fn webdings(code: u32, _: char) -> Option<char> {
    Some(match code {
        0x20 => ' ',
        0x61 => '✓',
        0x63 => '□',
        0x67 => '■',
        0x6E => '●',
        0x72 => '✗',
        _ => return None,
    })
}
