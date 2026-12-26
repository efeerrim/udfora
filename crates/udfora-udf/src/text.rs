//! Turns document text into text that UYAP Document Editor v5.4.20 can load and show.
//!
//! The editor reads `content.xml` with JDOM, which rejects every UTF-16 surrogate. One emoji is
//! enough to make the whole file unreadable, so characters above U+FFFF are written in a readable
//! form instead: a compatibility equivalent (`𝐱` becomes `x`) or a Turkish name in brackets
//! (`💊` becomes `[hap]`). Only characters without either are counted as unreadable.

use unicode_normalization::UnicodeNormalization;

use crate::emoji_tr::EMOJI_NAMES_TR;

const ZERO_WIDTH_JOINER: char = '\u{200D}';

/// Text for the UDF text pool together with what had to change.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct UyapText {
    pub text: String,
    /// Control and invisible format characters that XML 1.0 or the editor cannot hold.
    pub removed_invisible: usize,
    /// Soft hyphens: the editor draws them as visible hyphens in the middle of a word.
    pub removed_soft_hyphens: usize,
    /// Characters above U+FFFF written as an equivalent or as a bracketed name.
    pub transcribed: usize,
    /// Characters above U+FFFF without a readable form, written as `[U+XXXXX]`.
    pub unreadable: usize,
}

/// Rewrites `input` so that the official editor can load it. Line ends become `\n`.
pub fn to_uyap_text(input: &str) -> UyapText {
    let mut out = UyapText {
        text: String::with_capacity(input.len()),
        ..UyapText::default()
    };
    let mut chars = input.chars().peekable();
    // True while the previous visible character was replaced by a bracketed emoji name.
    let mut after_emoji = false;

    while let Some(ch) = chars.next() {
        let code = ch as u32;
        match ch {
            // XML parsers normalise line ends, which would shift every following offset.
            '\r' => {
                if chars.peek() != Some(&'\n') {
                    out.text.push('\n');
                }
            }
            // Vertical tab, form feed, NEL and the Unicode separators all start a new line.
            '\u{B}' | '\u{C}' | '\u{85}' | '\u{2028}' | '\u{2029}' => out.text.push('\n'),
            '\u{AD}' => out.removed_soft_hyphens += 1,
            // U+FFFC marks an image in the text pool; as text it carries nothing.
            '\u{FFFC}' | '\u{FFFE}' | '\u{FFFF}' => out.removed_invisible += 1,
            '\t' | '\n' => out.text.push(ch),
            _ if code < 0x20 => out.removed_invisible += 1,
            '\u{FE0F}' | ZERO_WIDTH_JOINER if after_emoji => continue,
            _ if code <= 0xFFFF => out.text.push(ch),
            _ => {
                let joined = after_emoji;
                after_emoji = push_supplementary(ch, joined, &mut chars, &mut out);
                continue;
            }
        }
        after_emoji = false;
    }
    out
}

/// Writes one character above U+FFFF. Returns whether an emoji name was written.
fn push_supplementary(
    ch: char,
    after_emoji: bool,
    chars: &mut std::iter::Peekable<std::str::Chars<'_>>,
    out: &mut UyapText,
) -> bool {
    let code = ch as u32;
    if let Some(first) = regional_letter(ch) {
        out.transcribed += 1;
        match chars.peek().copied().and_then(regional_letter) {
            Some(second) => {
                chars.next();
                out.transcribed += 1;
                out.text.push_str(&format!("[bayrak: {first}{second}]"));
                return true;
            }
            None => out.text.push(first),
        }
        return false;
    }
    match code {
        // Skin tone after an emoji: the person stays, only the shade is dropped.
        0x1F3FB..=0x1F3FF if after_emoji => {
            out.transcribed += 1;
            return true;
        }
        // Invisible tag characters and ideographic variation selectors.
        0xE0000..=0xE01EF => {
            out.removed_invisible += 1;
            return after_emoji;
        }
        _ => {}
    }
    if let Ok(index) = EMOJI_NAMES_TR.binary_search_by_key(&code, |(c, _)| *c) {
        out.transcribed += 1;
        out.text.push('[');
        out.text.push_str(EMOJI_NAMES_TR[index].1);
        out.text.push(']');
        return true;
    }
    let compatible: String = std::iter::once(ch).nfkc().collect();
    if compatible.chars().all(|c| c as u32 <= 0xFFFF) {
        out.transcribed += 1;
        out.text.push_str(&compatible);
    } else {
        out.unreadable += 1;
        out.text.push_str(&format!("[U+{code:X}]"));
    }
    false
}

fn regional_letter(ch: char) -> Option<char> {
    let offset = (ch as u32).checked_sub(0x1F1E6)?;
    (offset < 26).then(|| char::from(b'A' + offset as u8))
}

/// Text for an XML attribute (style, field or font name): one line, only storable characters.
pub(crate) fn to_uyap_attribute(input: &str) -> String {
    to_uyap_text(input)
        .text
        .replace(['\n', '\t'], " ")
        .trim()
        .to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn emoji_become_turkish_names_and_never_question_marks() {
        let out = to_uyap_text("Günde 2 💊 al, 🩺 kontrol 👍🏽 bitti");
        assert_eq!(
            out.text,
            "Günde 2 [hap] al, [stetoskop] kontrol [baş parmak yukarıda] bitti"
        );
        assert_eq!((out.transcribed, out.unreadable), (4, 0));
    }

    #[test]
    fn mathematical_letters_and_digits_keep_their_value() {
        let out = to_uyap_text("𝐱 = 𝟏𝟐,𝟓 mg/𝑑𝐿");
        assert_eq!(out.text, "x = 12,5 mg/dL");
        assert_eq!(out.unreadable, 0);
    }

    #[test]
    fn flags_and_joined_emoji_stay_readable() {
        assert_eq!(to_uyap_text("🇹🇷 bayrağı").text, "[bayrak: TR] bayrağı");
        assert_eq!(to_uyap_text("👨\u{200D}👩").text, "[erkek][kadın]");
        // The joiner is meaningful in normal text, for example in Persian names.
        assert_eq!(to_uyap_text("a\u{200D}b").text, "a\u{200D}b");
    }

    #[test]
    fn characters_without_a_readable_form_are_counted_as_unreadable() {
        let out = to_uyap_text("ad: \u{20BB7}\u{F0001}");
        assert_eq!(out.text, "ad: [U+20BB7][U+F0001]");
        assert_eq!(out.unreadable, 2);
    }

    #[test]
    fn control_characters_soft_hyphens_and_carriage_returns_do_not_reach_the_pool() {
        let out = to_uyap_text("A\u{0}\u{1F}\r\nmah\u{AD}keme\rB\u{FFFC}\u{B}C\u{2028}D");
        assert_eq!(out.text, "A\nmahkeme\nB\nC\nD");
        assert_eq!((out.removed_invisible, out.removed_soft_hyphens), (3, 1));
        assert_eq!(to_uyap_attribute(" Stil\n\u{1}Adı "), "Stil Adı");
    }

    #[test]
    fn emoji_names_are_sorted_and_storable() {
        assert!(EMOJI_NAMES_TR.windows(2).all(|w| w[0].0 < w[1].0));
        for (_, name) in EMOJI_NAMES_TR {
            assert_eq!(to_uyap_text(name).text, *name);
        }
    }
}
