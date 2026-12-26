//! Parser for number format codes such as `#,##0.00 "TL";[Red]-#,##0.00 "TL"`.

use udfora_document::Color;

use super::{Conventions, Exactness, FractionPlan, Language, Plan};
use crate::parsers::xlsx::styles::palette_color;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Slot {
    Zero,
    Hash,
    Question,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Unit {
    Hour,
    Minute,
    Second,
}

#[derive(Debug, Clone, PartialEq)]
pub(super) enum Token {
    Literal(String),
    /// Unquoted 1-9: shown as typed, or part of a fixed denominator.
    RawDigit(char),
    Blank,
    Slot(Slot),
    Point,
    Comma,
    Percent,
    Slash,
    Exponent {
        always_signed: bool,
    },
    General,
    Text,
    Year(usize),
    Month(usize),
    Day(usize),
    Clock(Unit, usize),
    Elapsed(Unit, usize),
    SubSecond(usize),
    AmPm {
        short: bool,
    },
}

impl Token {
    pub fn is_slot(&self) -> bool {
        matches!(self, Self::Slot(_))
    }

    fn is_time_part(&self) -> bool {
        matches!(
            self,
            Self::Clock(..) | Self::Elapsed(..) | Self::SubSecond(_) | Self::AmPm { .. }
        )
    }

    fn is_date_part(&self) -> bool {
        self.is_time_part() || matches!(self, Self::Year(_) | Self::Month(_) | Self::Day(_))
    }

    pub fn denominator_digit(&self) -> Option<char> {
        match self {
            Self::RawDigit(c) => Some(*c),
            Self::Slot(Slot::Zero) => Some('0'),
            _ => None,
        }
    }

    pub fn literal_text(&self) -> Option<String> {
        match self {
            Self::Literal(s) => Some(s.clone()),
            Self::RawDigit(c) => Some(c.to_string()),
            Self::Blank => Some(" ".to_string()),
            Self::Percent => Some("%".to_string()),
            Self::Slash => Some("/".to_string()),
            Self::Point => Some(".".to_string()),
            Self::Comma => Some(",".to_string()),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Comparison {
    Less,
    LessOrEqual,
    Greater,
    GreaterOrEqual,
    Equal,
    NotEqual,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct Condition {
    comparison: Comparison,
    limit: f64,
}

impl Condition {
    fn parse(tag: &str) -> Option<Self> {
        let (comparison, rest) = [
            ("<=", Comparison::LessOrEqual),
            (">=", Comparison::GreaterOrEqual),
            ("<>", Comparison::NotEqual),
            ("<", Comparison::Less),
            (">", Comparison::Greater),
            ("=", Comparison::Equal),
        ]
        .into_iter()
        .find_map(|(sign, cmp)| tag.strip_prefix(sign).map(|rest| (cmp, rest)))?;
        let limit = rest.trim().parse::<f64>().ok().filter(|v| v.is_finite())?;
        Some(Self { comparison, limit })
    }

    pub fn holds(self, value: f64) -> bool {
        match self.comparison {
            Comparison::Less => value < self.limit,
            Comparison::LessOrEqual => value <= self.limit,
            Comparison::Greater => value > self.limit,
            Comparison::GreaterOrEqual => value >= self.limit,
            Comparison::Equal => value == self.limit,
            Comparison::NotEqual => value != self.limit,
        }
    }

    pub fn accepts_only_negatives(self) -> bool {
        match self.comparison {
            Comparison::Less => self.limit <= 0.0,
            Comparison::LessOrEqual | Comparison::Equal => self.limit < 0.0,
            _ => false,
        }
    }

    pub fn accepts_every_positive(self) -> bool {
        matches!(
            self.comparison,
            Comparison::Greater | Comparison::GreaterOrEqual
        ) && self.limit <= 0.0
    }
}

#[derive(Debug, Clone, PartialEq, Default)]
pub(super) struct Section {
    pub tokens: Vec<Token>,
    pub color: Option<Color>,
    pub condition: Option<Condition>,
    pub language: Option<Language>,
    pub exactness: Exactness,
    /// The code itself was picked by region (built-in dates, "system" date and time).
    pub region_dependent: bool,
}

impl Section {
    pub fn unsupported() -> Self {
        Self {
            exactness: Exactness::Unsupported,
            ..Self::default()
        }
    }

    pub fn has_date(&self) -> bool {
        self.tokens.iter().any(Token::is_date_part)
    }

    pub fn has(&self, token: &Token) -> bool {
        self.tokens.contains(token)
    }

    pub fn has_slot(&self) -> bool {
        self.tokens.iter().any(Token::is_slot)
    }

    /// Whole seconds unless the format shows fractions of them.
    pub fn time_resolution_ms(&self) -> i64 {
        let fraction = self.tokens.iter().find_map(|t| match t {
            Token::SubSecond(n) => Some(*n),
            _ => None,
        });
        match fraction {
            Some(1) => 100,
            Some(2) => 10,
            None if self.tokens.iter().any(Token::is_time_part) => 1000,
            _ => 1,
        }
    }

    /// Rejects combinations whose meaning is not certain instead of guessing.
    fn is_renderable(&self) -> bool {
        let is_exponent = |t: &Token| matches!(t, Token::Exponent { .. });
        let placeholders = self
            .tokens
            .iter()
            .filter(|t| matches!(t, Token::General | Token::Text))
            .count();
        if self.has_date() {
            return placeholders == 0 && !self.has_slot() && !self.tokens.iter().any(is_exponent);
        }
        if placeholders > 0 {
            let scaled = self.has(&Token::General) && self.has(&Token::Percent);
            return placeholders == 1
                && !scaled
                && !self.has_slot()
                && !self.tokens.iter().any(is_exponent);
        }
        if !self.has_slot() {
            return !self.tokens.iter().any(is_exponent);
        }
        if self.has(&Token::Slash) {
            return FractionPlan::new(&self.tokens).is_some();
        }
        Plan::new(&self.tokens).is_some()
    }
}

/// Splits at semicolons that are neither quoted, escaped nor inside brackets.
pub(super) fn split_sections(code: &str) -> Vec<String> {
    let mut sections = Vec::new();
    let mut current = String::new();
    let mut chars = code.chars();
    let mut quoted = false;
    let mut bracketed = false;
    while let Some(ch) = chars.next() {
        if ch == ';' && !quoted && !bracketed {
            sections.push(std::mem::take(&mut current));
            continue;
        }
        current.push(ch);
        match ch {
            '"' if !bracketed => quoted = !quoted,
            '[' if !quoted => bracketed = true,
            ']' if !quoted => bracketed = false,
            '\\' | '_' | '*' if !quoted && !bracketed => current.extend(chars.next()),
            _ => {}
        }
    }
    sections.push(current);
    sections
}

pub(super) fn parse_section(code: &str, conventions: Conventions) -> Section {
    let chars: Vec<char> = code.chars().collect();
    let mut section = Section::default();
    let mut at = 0usize;
    while at < chars.len() {
        let rest = &chars[at..];
        let ch = rest[0];
        let mut used = 1usize;
        match ch {
            '"' => {
                let end = rest[1..].iter().position(|c| *c == '"');
                let text = &rest[1..end.map_or(rest.len(), |e| e + 1)];
                section.tokens.push(Token::Literal(text.iter().collect()));
                used = text.len() + 2;
            }
            '\\' => {
                let escaped = rest.get(1).map(|c| Token::Literal(c.to_string()));
                section.tokens.extend(escaped);
                used = 2;
            }
            '_' => {
                section.tokens.push(Token::Blank);
                used = 2;
            }
            '*' => {
                // Excel repeats the next character to fill the column. A space becomes one gap;
                // any other character has a length that only the column width knows.
                section.tokens.push(Token::Blank);
                if rest.get(1).is_some_and(|c| *c != ' ') {
                    section.exactness = section.exactness.max(Exactness::Approximate);
                }
                used = 2;
            }
            '[' => {
                let end = rest.iter().position(|c| *c == ']').unwrap_or(rest.len());
                let tag: String = rest[1..end].iter().collect();
                used = end + 1;
                if let Some(system) = system_format(&tag, conventions) {
                    let mut replaced = parse_section(system, conventions);
                    replaced.region_dependent = true;
                    return replaced;
                }
                parse_tag(&tag, &mut section);
            }
            '0' => section.tokens.push(Token::Slot(Slot::Zero)),
            '#' => section.tokens.push(Token::Slot(Slot::Hash)),
            '?' => section.tokens.push(Token::Slot(Slot::Question)),
            '1'..='9' => section.tokens.push(Token::RawDigit(ch)),
            '.' => {
                let zeros = rest[1..].iter().take_while(|c| **c == '0').count();
                let after_seconds = matches!(
                    section.tokens.last(),
                    Some(Token::Clock(Unit::Second, _) | Token::Elapsed(Unit::Second, _))
                );
                if after_seconds && zeros > 0 {
                    section.tokens.push(Token::SubSecond(zeros));
                    used += zeros;
                    if zeros > 3 {
                        section.exactness = Exactness::Unsupported;
                    }
                } else {
                    section.tokens.push(Token::Point);
                }
            }
            ',' => section.tokens.push(Token::Comma),
            '%' => section.tokens.push(Token::Percent),
            '/' => section.tokens.push(Token::Slash),
            '@' => section.tokens.push(Token::Text),
            'E' | 'e' if matches!(rest.get(1), Some('+' | '-')) => {
                section.tokens.push(Token::Exponent {
                    always_signed: rest[1] == '+',
                });
                used = 2;
            }
            _ if starts_with(rest, "general") => {
                section.tokens.push(Token::General);
                used = "general".len();
            }
            _ if starts_with(rest, "am/pm") => {
                section.tokens.push(Token::AmPm { short: false });
                used = "am/pm".len();
            }
            _ if starts_with(rest, "a/p") => {
                section.tokens.push(Token::AmPm { short: true });
                used = "a/p".len();
            }
            'y' | 'Y' | 'm' | 'M' | 'd' | 'D' | 'h' | 'H' | 's' | 'S' => {
                used = rest
                    .iter()
                    .take_while(|c| c.eq_ignore_ascii_case(&ch))
                    .count();
                section.tokens.push(match ch.to_ascii_lowercase() {
                    'y' => Token::Year(used),
                    'm' => Token::Month(used),
                    'd' => Token::Day(used),
                    'h' => Token::Clock(Unit::Hour, used),
                    _ => Token::Clock(Unit::Second, used),
                });
            }
            // East Asian era, Buddhist year and weekday codes.
            'e' | 'E' | 'g' | 'G' | 'b' | 'B' | 'a' | 'A' => {
                section.exactness = Exactness::Unsupported;
            }
            other => {
                // Excel rejects unquoted letters; other tools write them and mean the letter.
                if other.is_ascii_alphabetic() {
                    section.exactness = section.exactness.max(Exactness::Approximate);
                }
                section.tokens.push(Token::Literal(other.to_string()));
            }
        }
        at += used;
    }
    resolve_minutes(&mut section.tokens);
    if !section.is_renderable() {
        section.exactness = Exactness::Unsupported;
    }
    section
}

fn starts_with(chars: &[char], word: &str) -> bool {
    chars.len() >= word.len()
        && word
            .chars()
            .zip(chars)
            .all(|(w, c)| c.eq_ignore_ascii_case(&w))
}

/// `[$-F800]` and `[$-F400]` replace whatever follows with the computer's long date and time.
fn system_format(tag: &str, conventions: Conventions) -> Option<&'static str> {
    let tag = tag.strip_prefix('$')?.to_ascii_lowercase();
    match (tag.as_str(), conventions) {
        ("-f800" | "-x-sysdate", Conventions::Turkish) => Some("d mmmm yyyy dddd"),
        ("-f800" | "-x-sysdate", Conventions::English) => Some("dddd, mmmm d, yyyy"),
        ("-f800" | "-x-sysdate", Conventions::Unstated) => Some("yyyy\\-mm\\-dd"),
        ("-f400" | "-x-systime", Conventions::English) => Some("h:mm:ss AM/PM"),
        ("-f400" | "-x-systime", _) => Some("hh:mm:ss"),
        _ => None,
    }
}

fn parse_tag(tag: &str, section: &mut Section) {
    let lower = tag.to_ascii_lowercase();
    if let Some(color) = tag_color(&lower) {
        section.color = Some(color);
    } else if let Some(condition) = Condition::parse(tag) {
        section.condition = Some(condition);
    } else if let Some(currency) = tag.strip_prefix('$') {
        let (symbol, locale) = currency.split_once('-').unwrap_or((currency, ""));
        if !symbol.is_empty() {
            section.tokens.push(Token::Literal(symbol.to_string()));
        }
        match parse_locale(locale) {
            Some(language) => section.language = language.or(section.language),
            None => section.exactness = Exactness::Unsupported,
        }
    } else {
        let unit = match lower.chars().next() {
            Some('h') => Some(Unit::Hour),
            Some('m') => Some(Unit::Minute),
            Some('s') => Some(Unit::Second),
            _ => None,
        };
        match unit {
            Some(unit) if lower.chars().all(|c| lower.starts_with(c)) => {
                section.tokens.push(Token::Elapsed(unit, lower.len()));
            }
            _ => section.exactness = Exactness::Unsupported,
        }
    }
}

/// `Some(None)` means no language was named. `None` means a calendar or digit shape other than
/// the Gregorian and Latin defaults, which would change the shown value.
fn parse_locale(locale: &str) -> Option<Option<Language>> {
    if locale.is_empty() {
        return Some(None);
    }
    if let Ok(code) = u32::from_str_radix(locale, 16) {
        let (digit_shape, calendar) = (code >> 24, (code >> 16) & 0xFF);
        if digit_shape > 1 || calendar > 1 {
            return None;
        }
        return Some(match code & 0x3FF {
            0 => None,
            0x09 => Some(Language::English),
            0x1F => Some(Language::Turkish),
            _ => Some(Language::Other),
        });
    }
    let (name, variant) = locale.split_once(',').unwrap_or((locale, ""));
    if !matches!(variant, "" | "0" | "1") {
        return None;
    }
    let language = name.split('-').next().unwrap_or_default();
    Some(Some(if language.eq_ignore_ascii_case("tr") {
        Language::Turkish
    } else if language.eq_ignore_ascii_case("en") {
        Language::English
    } else {
        Language::Other
    }))
}

fn tag_color(tag: &str) -> Option<Color> {
    Some(match tag {
        "black" => Color::BLACK,
        "white" => Color::WHITE,
        "red" => Color::rgb(255, 0, 0),
        "green" => Color::rgb(0, 255, 0),
        "blue" => Color::rgb(0, 0, 255),
        "yellow" => Color::rgb(255, 255, 0),
        "magenta" => Color::rgb(255, 0, 255),
        "cyan" => Color::rgb(0, 255, 255),
        _ => {
            // `[Color1]` to `[Color56]` address the workbook palette, which starts at index 8.
            let number: usize = tag.strip_prefix("color")?.trim().parse().ok()?;
            return (1..=56)
                .contains(&number)
                .then(|| palette_color(number + 7))
                .flatten();
        }
    })
}

/// `m` means minutes right after hours or right before seconds, otherwise months.
fn resolve_minutes(tokens: &mut [Token]) {
    let parts: Vec<usize> = (0..tokens.len())
        .filter(|i| tokens[*i].is_date_part())
        .collect();
    for (at, &index) in parts.iter().enumerate() {
        let Token::Month(run @ (1 | 2)) = tokens[index] else {
            continue;
        };
        let after_hours = at.checked_sub(1).is_some_and(|before| {
            matches!(
                tokens[parts[before]],
                Token::Clock(Unit::Hour, _) | Token::Elapsed(Unit::Hour, _)
            )
        });
        let before_seconds = parts.get(at + 1).is_some_and(|&next| {
            matches!(
                tokens[next],
                Token::Clock(Unit::Second, _) | Token::Elapsed(Unit::Second, _)
            )
        });
        if after_hours || before_seconds {
            tokens[index] = Token::Clock(Unit::Minute, run);
        }
    }
}
