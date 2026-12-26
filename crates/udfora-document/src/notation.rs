//! Writes notation that UDF has no formatting for as plain Unicode text: symbol fonts, raised and
//! lowered digits, list numbers and capital letters.

/// How a list or note number is written.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NumberFormat {
    Decimal,
    /// `01`, `02` ... `10`
    DecimalZero,
    UpperRoman,
    LowerRoman,
    UpperLetter,
    LowerLetter,
}

/// Formats a list number the way word processors do. Letters repeat after `z`: `aa`, `bb`.
pub fn format_number(value: u32, format: NumberFormat) -> String {
    match format {
        NumberFormat::Decimal => value.to_string(),
        NumberFormat::DecimalZero => format!("{value:02}"),
        NumberFormat::UpperRoman => roman(value),
        NumberFormat::LowerRoman => roman(value).to_ascii_lowercase(),
        NumberFormat::UpperLetter => letters(value),
        NumberFormat::LowerLetter => letters(value).to_ascii_lowercase(),
    }
}

fn roman(value: u32) -> String {
    const PARTS: [(u32, &str); 13] = [
        (1000, "M"),
        (900, "CM"),
        (500, "D"),
        (400, "CD"),
        (100, "C"),
        (90, "XC"),
        (50, "L"),
        (40, "XL"),
        (10, "X"),
        (9, "IX"),
        (5, "V"),
        (4, "IV"),
        (1, "I"),
    ];
    if value == 0 || value >= 5000 {
        return value.to_string();
    }
    let mut rest = value;
    let mut out = String::new();
    for (size, text) in PARTS {
        while rest >= size {
            out.push_str(text);
            rest -= size;
        }
    }
    out
}

fn letters(value: u32) -> String {
    if value == 0 || value > 26 * 20 {
        return value.to_string();
    }
    let index = value - 1;
    let letter = char::from(b'A' + (index % 26) as u8);
    std::iter::repeat_n(letter, (index / 26 + 1) as usize).collect()
}

/// Raised text, or `None` if Unicode has no raised form for one of the characters.
pub fn superscript(text: &str) -> Option<String> {
    text.chars()
        .map(|c| {
            Some(match c {
                '0' => '⁰',
                '1' => '¹',
                '2' => '²',
                '3' => '³',
                '4'..='9' => char::from_u32(0x2070 + (c as u32 - '0' as u32))?,
                '+' => '⁺',
                '-' | '−' | '–' => '⁻',
                '=' => '⁼',
                '(' => '⁽',
                ')' => '⁾',
                'n' => 'ⁿ',
                'i' => 'ⁱ',
                // Already raised or without a baseline of their own.
                'º' | 'ª' | '°' | '*' | '®' | '©' | '™' | '′' | '″' => c,
                _ if c.is_whitespace() => c,
                _ => return None,
            })
        })
        .collect()
}

/// Lowered text, or `None` if Unicode has no lowered form for one of the characters.
pub fn subscript(text: &str) -> Option<String> {
    text.chars()
        .map(|c| {
            Some(match c {
                '0'..='9' => char::from_u32(0x2080 + (c as u32 - '0' as u32))?,
                '+' => '₊',
                '-' | '−' | '–' => '₋',
                '=' => '₌',
                '(' => '₍',
                ')' => '₎',
                _ if c.is_whitespace() => c,
                _ => return None,
            })
        })
        .collect()
}

/// Capital letters with the Turkish rule for `i` and `ı` when `turkish` is set.
pub fn uppercase(text: &str, turkish: bool) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            'i' if turkish => out.push('İ'),
            _ => out.extend(c.to_uppercase()),
        }
    }
    out
}

/// Whether the font draws pictures or Greek letters in place of the ordinary characters.
pub fn is_symbol_font(font: &str) -> bool {
    symbol_table(font).is_some()
}

/// The Unicode character a symbol font draws for `code`.
///
/// Files store the code either directly (`0x20..=0xFF`) or in the private use area
/// (`0xF020..=0xF0FF`). Returns `None` for fonts and codes without a known equivalent.
pub fn symbol_font_char(font: &str, code: u32) -> Option<char> {
    let code = match code {
        0xF000..=0xF0FF => code - 0xF000,
        0..=0xFF => code,
        _ => return None,
    };
    let table = symbol_table(font)?;
    table
        .iter()
        .find_map(|&(first, chars)| chars.chars().nth(code.checked_sub(first)? as usize))
        .filter(|c| *c != MISSING)
}

/// Marks a position without an equivalent in the tables below.
const MISSING: char = '\u{FFFD}';

type SymbolTable = &'static [(u32, &'static str)];

fn symbol_table(font: &str) -> Option<SymbolTable> {
    match font.trim().to_ascii_lowercase().as_str() {
        "symbol" | "symbolmt" | "symbol mt" => Some(SYMBOL),
        "wingdings" => Some(WINGDINGS),
        "wingdings 2" => Some(WINGDINGS_2),
        "webdings" => Some(WEBDINGS),
        _ => None,
    }
}

const SYMBOL: SymbolTable = &[
    (0x20, " !∀#∃%&∋()∗+,−./0123456789:;<=>?"),
    (0x40, "≅ΑΒΧΔΕΦΓΗΙϑΚΛΜΝΟΠΘΡΣΤΥςΩΞΨΖ[∴]⊥_"),
    (0x60, "‾αβχδεφγηιϕκλμνοπθρστυϖωξψζ{|}∼"),
    (0xA0, "€ϒ′≤⁄∞ƒ♣♦♥♠↔←↑→↓°±″≥×∝∂•÷≠≡≈…⏐⎯↵"),
    (0xC0, "ℵℑℜ℘⊗⊕∅∩∪⊃⊇⊄⊂⊆∈∉∠∇®©™∏√⋅¬∧∨⇔⇐⇑⇒⇓"),
    (0xE0, "◊⟨®©™∑⎛⎜⎝⎡⎢⎣⎧⎨⎩⎪\u{FFFD}⟩∫⌠⎮⌡⎞⎟⎠⎤⎥⎦⎫⎬⎭"),
];

const WINGDINGS: SymbolTable = &[
    (0x20, " ✏✂✁👓🔔📖🕯☎✆✉📩📪📫📬📭📁📂📄🗏🗐🗄⌛⌨🖰🖲💻🖴💾🖬✇✍"),
    (0x40, "✍✌👌👍👎☜☞☝☟🖐☺😐☹💣☠🏳🏱✈☼💧❄✞✞✠✠✡☪☯ॐ☸♈♉"),
    (0x60, "♊♋♌♍♎♏♐♑♒♓&&●❍■□□❑❒⬧⧫◆❖⬥⌧⮹⌘❀✿❝❞"),
    (0x80, "⓪①②③④⑤⑥⑦⑧⑨⑩⓿❶❷❸❹❺❻❼❽❾❿"),
    (
        0x9E,
        "·•▪○○○◉◎○▪◻\u{FFFD}✦★✶✴✹✵\u{FFFD}⌖⟡⌑\u{FFFD}✪✰🕐🕑🕒🕓🕔🕕🕖🕗🕘🕙🕚🕛",
    ),
    (
        0xD5,
        "⌫⌦\u{FFFD}➢\u{FFFD}\u{FFFD}\u{FFFD}➲\u{FFFD}\u{FFFD}←→↑↓↖↗↙↘←➔↑↓↖↗↙↘⇦⇨⇧⇩⬄⇳⬁⬀⬃⬂▭▫✗✓☒☑",
    ),
];

const WINGDINGS_2: SymbolTable = &[(0x4F, "✗✓☒☑☒☒"), (0xA3, "□")];

const WEBDINGS: SymbolTable = &[
    (0x61, "✔"),
    (0x63, "□"),
    (0x67, "■"),
    (0x6E, "●"),
    (0x72, "✖"),
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn list_numbers_follow_the_source_document() {
        let label = |value, format| format_number(value, format);
        assert_eq!(label(14, NumberFormat::UpperRoman), "XIV");
        assert_eq!(label(4, NumberFormat::LowerLetter), "d");
        assert_eq!(label(28, NumberFormat::LowerLetter), "bb");
        assert_eq!(label(7, NumberFormat::DecimalZero), "07");
        // Absurd values from hostile files stay short.
        assert_eq!(label(u32::MAX, NumberFormat::UpperLetter), "4294967295");
        assert_eq!(label(u32::MAX, NumberFormat::LowerRoman), "4294967295");
    }

    #[test]
    fn powers_and_formulas_keep_their_value() {
        assert_eq!(superscript("5").as_deref(), Some("⁵"));
        assert_eq!(superscript("-13").as_deref(), Some("⁻¹³"));
        assert_eq!(superscript("0123456789").as_deref(), Some("⁰¹²³⁴⁵⁶⁷⁸⁹"));
        assert_eq!(subscript("2").as_deref(), Some("₂"));
        assert_eq!(superscript("x"), None);
    }

    #[test]
    fn capitals_use_the_turkish_dotted_i() {
        assert_eq!(uppercase("istanbul ılıca", true), "İSTANBUL ILICA");
        assert_eq!(uppercase("title", false), "TITLE");
    }

    #[test]
    fn symbol_fonts_map_to_what_the_reader_saw() {
        for (font, code, expected) in [
            ("Symbol", 0x6D, 'μ'),
            ("Symbol", 0xF0B3, '≥'),
            ("Symbol", 0xF0B7, '•'),
            ("Symbol", 0xF0DE, '⇒'),
            ("Symbol", 0xF0E5, '∑'),
            ("Symbol", 0xF0FE, '⎭'),
            ("Wingdings", 0xF06C, '●'),
            ("Wingdings", 0xF076, '❖'),
            ("Wingdings", 0xF0A7, '▪'),
            ("Wingdings", 0xF0A8, '◻'),
            ("Wingdings", 0xF0D8, '➢'),
            ("Wingdings", 0xF0E0, '→'),
            ("Wingdings", 0xF0FC, '✓'),
            ("Wingdings", 0xF0FE, '☑'),
            ("Wingdings 2", 0xF052, '☑'),
        ] {
            assert_eq!(
                symbol_font_char(font, code),
                Some(expected),
                "{font} {code:X}"
            );
        }
        assert_eq!(symbol_font_char("Wingdings", 0xF0B0), None);
        assert_eq!(symbol_font_char("Arial", 0x6D), None);
        assert_eq!(symbol_font_char("Symbol", 0x1F600), None);
    }
}
