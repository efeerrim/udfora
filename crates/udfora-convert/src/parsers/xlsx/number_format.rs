//! Renders numeric values the way Excel displays them for a given number format code.
//!
//! A code that cannot be rendered with certainty is never approximated quietly: the result
//! carries an [`Exactness`] that the caller turns into a diagnostic.

mod code;

use udfora_document::Color;

use super::calendar::{self, Moment};
use super::decimal::{Decimal, nearest_fraction};
use code::{Section, Slot, Token, Unit};

/// Excel refuses longer codes; the cap also bounds the text one cell can expand to.
const MAX_CODE_CHARS: usize = 255;

/// Regional conventions that decide separators, date order and the language of names.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Conventions {
    Turkish,
    English,
    /// The file does not say. English separators are used and the caller reports it.
    Unstated,
}

impl Conventions {
    fn decimal_separator(self) -> char {
        if self == Self::Turkish { ',' } else { '.' }
    }

    fn group_separator(self) -> char {
        if self == Self::Turkish { '.' } else { ',' }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Default)]
pub(super) enum Exactness {
    #[default]
    Exact,
    /// Same value, but spacing, fill characters or the sign placement may differ from Excel.
    Approximate,
    /// Excel shows `#####` because the serial number is not a valid date or time.
    InvalidDate,
    /// The code uses a feature this renderer does not know; the text is the plain value.
    Unsupported,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub(super) struct Rendered {
    pub text: String,
    pub color: Option<Color>,
    pub exactness: Exactness,
    /// The text would look different under other regional settings.
    pub region_dependent: bool,
    /// Excel shows fewer digits than the cell stores (General format only).
    pub rounded: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub(super) enum TextDisplay {
    AsIs,
    Wrapped {
        prefix: String,
        suffix: String,
    },
    /// The section has no `@`, so Excel shows only these literals instead of the text.
    Replaced(String),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Language {
    Turkish,
    English,
    Other,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Sign {
    /// Excel puts a minus in front of negative values.
    Automatic,
    /// The section exists for negatives; its own literals or colour show the sign.
    ShownBySection,
    /// Conditional section where Excel's sign rule is undocumented: keep the minus and say so.
    Uncertain,
}

#[derive(Debug, Clone, PartialEq)]
pub(super) struct NumberFormat {
    numeric: Vec<Section>,
    text: Option<Section>,
    conventions: Conventions,
    names_turkish: bool,
}

impl NumberFormat {
    pub fn general(conventions: Conventions) -> Self {
        Self {
            numeric: Vec::new(),
            text: None,
            conventions,
            names_turkish: false,
        }
    }

    /// Resolves a built-in format id that the file uses without declaring its code.
    ///
    /// `None` means the id is reserved for a regional variant this renderer cannot know.
    pub fn builtin(id: u32, conventions: Conventions) -> Option<Self> {
        let turkish = conventions == Conventions::Turkish;
        // Turkish Excel shows its own variant of these ids: the percent sign comes first, dates
        // use dots, hours have two digits and negative amounts a minus instead of parentheses.
        let regional = matches!(id, 9 | 10 | 15..=17 | 20 | 21 | 37..=41 | 43);
        let code = match id {
            0 => return Some(Self::general(conventions)),
            1 => "0",
            2 => "0.00",
            3 => "#,##0",
            4 => "#,##0.00",
            9 if turkish => "%0",
            9 => "0%",
            10 if turkish => "%0.00",
            10 => "0.00%",
            11 => "0.00E+00",
            12 => "# ?/?",
            13 => "# ??/??",
            14 => return Some(Self::regional_date(false, conventions)),
            15 if turkish => "dd\\.mmm\\.yy",
            15 => "d-mmm-yy",
            16 if turkish => "dd\\.mmm",
            16 => "d-mmm",
            17 if turkish => "mmm\\.yy",
            17 => "mmm-yy",
            18 => "h:mm AM/PM",
            19 => "h:mm:ss AM/PM",
            20 if turkish => "hh:mm",
            20 => "h:mm",
            21 if turkish => "hh:mm:ss",
            21 => "h:mm:ss",
            22 => return Some(Self::regional_date(true, conventions)),
            37 if turkish => "#,##0;-#,##0",
            37 => "#,##0_);(#,##0)",
            38 if turkish => "#,##0;[Red]-#,##0",
            38 => "#,##0_);[Red](#,##0)",
            39 if turkish => "#,##0.00;-#,##0.00",
            39 => "#,##0.00_);(#,##0.00)",
            40 if turkish => "#,##0.00;[Red]-#,##0.00",
            40 => "#,##0.00_);[Red](#,##0.00)",
            41 if turkish => "#,##0;-#,##0;\"-\"",
            41 => "_(* #,##0_);_(* (#,##0);_(* \"-\"_);_(@_)",
            43 if turkish => "#,##0.00;-#,##0.00;\"-\"",
            43 => "_(* #,##0.00_);_(* (#,##0.00);_(* \"-\"??_);_(@_)",
            45 => "mm:ss",
            46 => "[h]:mm:ss",
            47 => "mm:ss.0",
            48 => "##0.0E+0",
            49 => "@",
            _ => return None,
        };
        let mut format = Self::parse(code, conventions);
        for section in &mut format.numeric {
            section.region_dependent |= regional;
        }
        Some(format)
    }

    /// The short date whose order Excel takes from the computer, not from the file.
    pub fn regional_date(with_time: bool, conventions: Conventions) -> Self {
        // Without a stated region 1/5/2024 could be read as January or May, so the only
        // order that cannot be misread is used.
        let code = match (conventions, with_time) {
            (Conventions::Turkish, false) => "dd.mm.yyyy",
            (Conventions::Turkish, true) => "dd.mm.yyyy hh:mm",
            (Conventions::English, false) => "m/d/yyyy",
            (Conventions::English, true) => "m/d/yyyy h:mm",
            (Conventions::Unstated, false) => "yyyy\\-mm\\-dd",
            (Conventions::Unstated, true) => "yyyy\\-mm\\-dd hh:mm",
        };
        let mut format = Self::parse(code, conventions);
        for section in &mut format.numeric {
            section.region_dependent = true;
        }
        format
    }

    pub fn parse(code: &str, conventions: Conventions) -> Self {
        let mut format = Self::general(conventions);
        if code.trim().is_empty() {
            return format;
        }
        if code.chars().count() > MAX_CODE_CHARS {
            format.numeric.push(Section::unsupported());
            return format;
        }

        let mut sections: Vec<Section> = code::split_sections(code)
            .iter()
            .map(|part| code::parse_section(part, conventions))
            .collect();
        format.names_turkish = sections
            .iter()
            .any(|s| s.language == Some(Language::Turkish));
        if sections.len() > 4 {
            format.numeric.push(Section::unsupported());
            return format;
        }
        if sections.len() == 4 || sections.last().is_some_and(|s| s.has(&Token::Text)) {
            format.text = sections.pop();
        }
        format.numeric = sections;
        format
    }

    /// The code names Turkish (`[$-41F]`, `[$₺-41F]`), which is evidence for Turkish conventions.
    pub fn mentions_turkish(&self) -> bool {
        self.names_turkish
    }

    pub fn text_color(&self) -> Option<Color> {
        self.text.as_ref().and_then(|s| s.color)
    }

    pub fn text_display(&self) -> TextDisplay {
        let Some(section) = &self.text else {
            return TextDisplay::AsIs;
        };
        let literal = |tokens: &[Token]| -> String {
            tokens.iter().filter_map(Token::literal_text).collect()
        };
        match section.tokens.iter().position(|t| *t == Token::Text) {
            None => TextDisplay::Replaced(literal(&section.tokens).trim().to_string()),
            Some(at) => {
                let prefix = literal(&section.tokens[..at]).trim_start().to_string();
                let suffix = literal(&section.tokens[at + 1..]).trim_end().to_string();
                if prefix.is_empty() && suffix.is_empty() {
                    TextDisplay::AsIs
                } else {
                    TextDisplay::Wrapped { prefix, suffix }
                }
            }
        }
    }

    pub fn render(&self, value: f64, date1904: bool) -> Rendered {
        // -0.0 is stored by some tools; Excel has no negative zero.
        let value = if value == 0.0 { 0.0 } else { value };
        if self.numeric.is_empty() {
            return self.render_general(value);
        }
        let Some((section, sign)) = self.select(value) else {
            return self.fallback(value, Exactness::Unsupported);
        };
        if section.exactness == Exactness::Unsupported {
            return self.fallback(value, Exactness::Unsupported);
        }
        if section.has_date() {
            return self.render_moment(section, value, date1904);
        }

        let mut rounded = false;
        let body = if section.has(&Token::General) {
            let (general, lost_digits) = Decimal::from_f64(value.abs()).to_general();
            rounded = lost_digits;
            Some(
                section
                    .tokens
                    .iter()
                    .filter_map(|t| match t {
                        Token::General => Some(self.localize(&general)),
                        other => other.literal_text(),
                    })
                    .collect(),
            )
        } else {
            self.render_decimal(section, value.abs())
        };
        let Some(body) = body else {
            return self.fallback(value, Exactness::Unsupported);
        };

        let body = body.trim();
        let negative = value < 0.0 && sign != Sign::ShownBySection && !body.is_empty();
        let sign_exactness = if negative && sign == Sign::Uncertain {
            Exactness::Approximate
        } else {
            Exactness::Exact
        };
        let has_separators = section
            .tokens
            .iter()
            .any(|t| matches!(t, Token::Point | Token::Comma | Token::General));
        Rendered {
            text: format!("{}{body}", if negative { "-" } else { "" }),
            color: section.color,
            exactness: section.exactness.max(sign_exactness),
            region_dependent: section.region_dependent
                || has_separators && body.contains(['.', ',']),
            rounded,
        }
    }

    fn render_moment(&self, section: &Section, value: f64, date1904: bool) -> Rendered {
        let serial = if date1904 && value >= 0.0 {
            value + calendar::OFFSET_1904
        } else {
            value
        };
        let Some(moment) = Moment::from_serial(serial, section.time_resolution_ms()) else {
            return self.fallback(value, Exactness::InvalidDate);
        };
        match self.render_date(section, &moment) {
            Some((text, regional)) => Rendered {
                text: text.trim().to_string(),
                color: section.color,
                exactness: section.exactness,
                region_dependent: section.region_dependent || regional,
                rounded: false,
            },
            None => self.fallback(value, Exactness::Unsupported),
        }
    }

    fn render_general(&self, value: f64) -> Rendered {
        let (general, rounded) = Decimal::from_f64(value.abs()).to_general();
        let sign = if value < 0.0 { "-" } else { "" };
        Rendered {
            region_dependent: general.contains('.'),
            text: format!("{sign}{}", self.localize(&general)),
            rounded,
            ..Rendered::default()
        }
    }

    fn fallback(&self, value: f64, exactness: Exactness) -> Rendered {
        Rendered {
            exactness,
            ..self.render_general(value)
        }
    }

    fn localize(&self, plain: &str) -> String {
        plain.replace('.', &self.conventions.decimal_separator().to_string())
    }

    fn select(&self, value: f64) -> Option<(&Section, Sign)> {
        let first = self.numeric.first()?;
        let count = self.numeric.len();
        if self.numeric.iter().all(|s| s.condition.is_none()) {
            return Some(if count == 1 {
                (first, Sign::Automatic)
            } else if value < 0.0 {
                (&self.numeric[1], Sign::ShownBySection)
            } else if value == 0.0 && count == 3 {
                (&self.numeric[2], Sign::Automatic)
            } else {
                (first, Sign::Automatic)
            });
        }

        let first_holds = match first.condition {
            Some(c) => c.holds(value),
            None if count == 3 => value > 0.0,
            None => value >= 0.0,
        };
        if first_holds {
            return Some(match first.condition {
                Some(c) if c.accepts_only_negatives() => (first, Sign::ShownBySection),
                _ => (first, Sign::Automatic),
            });
        }
        let second = self.numeric.get(1)?;
        let (second_holds, only_negatives) = match second.condition {
            Some(c) => (c.holds(value), c.accepts_only_negatives()),
            None => (
                count == 2 || value < 0.0,
                first.condition.is_none_or(|c| c.accepts_every_positive()),
            ),
        };
        if second_holds {
            return Some(if only_negatives {
                (second, Sign::ShownBySection)
            } else {
                (second, Sign::Uncertain)
            });
        }
        self.numeric
            .get(2)
            .filter(|third| third.condition.is_none())
            .map(|third| (third, Sign::Uncertain))
    }

    fn render_decimal(&self, section: &Section, magnitude: f64) -> Option<String> {
        if !section.has_slot() {
            return section.tokens.iter().map(Token::literal_text).collect();
        }
        if section.has(&Token::Slash) {
            return render_fraction(&section.tokens, magnitude);
        }
        let plan = Plan::new(&section.tokens)?;
        let group = plan.grouped.then(|| self.conventions.group_separator());
        let decimals = count_slots(plan.fraction);
        let mut value = Decimal::from_f64(magnitude).shifted(plan.shift);

        let mut exponent = 0i32;
        if plan.exponent.is_some() && !value.is_zero() {
            // `##0.0E+0` keeps the exponent at multiples of the number of integer slots.
            let period = count_slots(plan.integer).max(1) as i32;
            exponent = (value.point() - 1).div_euclid(period) * period;
            value = value.shifted(-exponent).rounded(decimals as i32);
            if value.point() > period {
                value = value.shifted(-period);
                exponent += period;
            }
        }
        let value = value.rounded(decimals as i32);

        let mut out = fill_integer(plan.integer, &value.integer_digits(), group)?;
        if plan.has_point {
            out.push(self.conventions.decimal_separator());
            out.push_str(&fill_decimals(
                plan.fraction,
                &value.fraction_digits(decimals),
            )?);
        }
        if let Some((always_signed, tokens)) = plan.exponent {
            out.push('E');
            if exponent < 0 {
                out.push('-');
            } else if always_signed {
                out.push('+');
            }
            let digits = exponent.unsigned_abs().to_string();
            out.push_str(&fill_integer(tokens, &digits, None)?);
        }
        Some(out)
    }

    /// Returns the text and whether it depends on a region the code does not name.
    fn render_date(&self, section: &Section, moment: &Moment) -> Option<(String, bool)> {
        let language = section.language.unwrap_or(match self.conventions {
            Conventions::Turkish => Language::Turkish,
            Conventions::English | Conventions::Unstated => Language::English,
        });
        let names = match language {
            Language::Turkish => Some(&calendar::TURKISH),
            Language::English => Some(&calendar::ENGLISH),
            Language::Other => None,
        };
        let twelve_hour = section
            .tokens
            .iter()
            .any(|t| matches!(t, Token::AmPm { .. }));
        let mut out = String::new();
        let mut regional = false;
        for token in &section.tokens {
            match token {
                Token::Year(1 | 2) => out.push_str(&pad(moment.year % 100, 2)),
                Token::Year(_) => out.push_str(&pad(moment.year, 4)),
                Token::Month(n @ (1 | 2)) => out.push_str(&pad(moment.month, *n)),
                Token::Day(n @ (1 | 2)) => out.push_str(&pad(moment.day, *n)),
                Token::Month(n) => {
                    regional |= section.language.is_none();
                    let index = moment.month as usize - 1;
                    match n {
                        3 => out.push_str(names?.months_short[index]),
                        5 => out.extend(names?.months[index].chars().next()),
                        _ => out.push_str(names?.months[index]),
                    }
                }
                Token::Day(n) => {
                    regional |= section.language.is_none();
                    let list = if *n == 3 {
                        &names?.days_short
                    } else {
                        &names?.days
                    };
                    out.push_str(list[moment.weekday]);
                }
                Token::Clock(Unit::Hour, n) => {
                    let hour = match (twelve_hour, moment.hour % 12) {
                        (false, _) => moment.hour,
                        (true, 0) => 12,
                        (true, h) => h,
                    };
                    out.push_str(&pad(hour, (*n).min(2)));
                }
                Token::Clock(Unit::Minute, n) => out.push_str(&pad(moment.minute, (*n).min(2))),
                Token::Clock(Unit::Second, n) => out.push_str(&pad(moment.second, (*n).min(2))),
                Token::Elapsed(unit, n) => {
                    let total = match unit {
                        Unit::Hour => moment.total_seconds / 3600,
                        Unit::Minute => moment.total_seconds / 60,
                        Unit::Second => moment.total_seconds,
                    };
                    out.push_str(&format!("{total:0width$}", width = *n));
                }
                Token::SubSecond(n) => {
                    regional = true;
                    out.push(self.conventions.decimal_separator());
                    out.push_str(pad(moment.millisecond, 3).get(..*n)?);
                }
                Token::AmPm { short } => {
                    let half = usize::from(moment.hour >= 12);
                    if *short {
                        out.push_str(["A", "P"][half]);
                    } else {
                        regional |= section.language.is_none();
                        out.push_str(names?.day_halves[half]);
                    }
                }
                // A bare slash is the regional date separator, not a literal.
                Token::Slash => {
                    regional |= section.language.is_none();
                    out.push(if language == Language::Turkish {
                        '.'
                    } else {
                        '/'
                    });
                }
                other => out.push_str(&other.literal_text()?),
            }
        }
        Some((out, regional))
    }
}

fn pad(value: u32, width: usize) -> String {
    format!("{value:0width$}")
}

/// A decimal section split into the parts that are filled with digits independently.
struct Plan<'t> {
    integer: &'t [Token],
    has_point: bool,
    fraction: &'t [Token],
    exponent: Option<(bool, &'t [Token])>,
    grouped: bool,
    /// Power of ten applied before display: `%` adds two, a scaling comma removes three.
    shift: i32,
}

impl<'t> Plan<'t> {
    fn new(tokens: &'t [Token]) -> Option<Self> {
        let is_exponent = |t: &Token| matches!(t, Token::Exponent { .. });
        let points = tokens.iter().filter(|t| **t == Token::Point).count();
        let exponents = tokens.iter().filter(|t| is_exponent(t)).count();
        if points > 1 || exponents > 1 {
            return None;
        }
        let (mantissa, exponent) = match tokens.iter().position(is_exponent) {
            Some(at) => {
                let signed = tokens[at]
                    == Token::Exponent {
                        always_signed: true,
                    };
                (&tokens[..at], Some((signed, &tokens[at + 1..])))
            }
            None => (tokens, None),
        };
        if let Some((_, digits)) = exponent
            && (count_slots(digits) == 0
                || digits.contains(&Token::Comma)
                || digits.contains(&Token::Point))
        {
            return None;
        }
        let point = mantissa.iter().position(|t| *t == Token::Point);
        let (integer, fraction) = match point {
            Some(at) => (&mantissa[..at], &mantissa[at + 1..]),
            None => mantissa.split_at(mantissa.len()),
        };

        let mut grouped = false;
        let mut thousands = 0i32;
        for (region, is_integer) in [(integer, true), (fraction, false)] {
            let commas = region
                .iter()
                .enumerate()
                .filter(|(_, t)| **t == Token::Comma);
            for (at, _) in commas {
                let last_slot = region.iter().rposition(Token::is_slot)?;
                if at > last_slot {
                    let adjacent = region[last_slot + 1..at].iter().all(|t| *t == Token::Comma);
                    if !adjacent {
                        return None;
                    }
                    thousands += 1;
                } else if is_integer && region[..at].iter().any(Token::is_slot) {
                    grouped = true;
                } else {
                    return None;
                }
            }
        }
        let percents = tokens.iter().filter(|t| **t == Token::Percent).count() as i32;
        Some(Self {
            integer,
            has_point: point.is_some(),
            fraction,
            exponent,
            grouped,
            shift: percents * 2 - thousands * 3,
        })
    }
}

fn count_slots(tokens: &[Token]) -> usize {
    tokens.iter().filter(|t| t.is_slot()).count()
}

/// Places digits right-aligned into the slots; the leftmost slot takes all surplus digits.
fn fill_integer(tokens: &[Token], digits: &str, group: Option<char>) -> Option<String> {
    let first_slot = tokens.iter().position(Token::is_slot);
    let mut pending = digits.trim_start_matches('0').chars().rev();
    let mut reversed: Vec<char> = Vec::new();
    let mut placed = 0usize;
    let mut place = |digit: char, reversed: &mut Vec<char>| {
        if let Some(separator) = group
            && placed > 0
            && placed.is_multiple_of(3)
        {
            reversed.push(separator);
        }
        reversed.push(digit);
        placed += 1;
    };
    if first_slot.is_none() {
        // A code such as `.00` has no integer slot, yet Excel still shows whole units.
        for digit in pending.by_ref() {
            place(digit, &mut reversed);
        }
    }
    for (index, token) in tokens.iter().enumerate().rev() {
        match token {
            Token::Slot(slot) => {
                match (pending.next(), slot) {
                    (Some(digit), _) => place(digit, &mut reversed),
                    (None, Slot::Zero) => place('0', &mut reversed),
                    (None, Slot::Question) => reversed.push(' '),
                    (None, Slot::Hash) => {}
                }
                if first_slot == Some(index) {
                    for digit in pending.by_ref() {
                        place(digit, &mut reversed);
                    }
                }
            }
            Token::Comma => {}
            other => reversed.extend(other.literal_text()?.chars().rev()),
        }
    }
    Some(reversed.into_iter().rev().collect())
}

fn fill_decimals(tokens: &[Token], digits: &str) -> Option<String> {
    let significant = digits.trim_end_matches('0').len();
    let mut out = String::new();
    let mut digits = digits.chars().enumerate();
    for token in tokens {
        match token {
            Token::Slot(slot) => {
                let (index, digit) = digits.next()?;
                match slot {
                    _ if index < significant => out.push(digit),
                    Slot::Zero => out.push('0'),
                    Slot::Question => out.push(' '),
                    Slot::Hash => {}
                }
            }
            Token::Comma => {}
            other => out.push_str(&other.literal_text()?),
        }
    }
    Some(out)
}

/// `# ??/??` and `# ?/8` style sections.
struct FractionPlan<'t> {
    whole: &'t [Token],
    has_whole: bool,
    fixed_denominator: Option<u64>,
    max_denominator: u64,
    suffix: &'t [Token],
}

impl<'t> FractionPlan<'t> {
    fn new(tokens: &'t [Token]) -> Option<Self> {
        let slash = tokens.iter().position(|t| *t == Token::Slash)?;
        let (before, after) = (&tokens[..slash], &tokens[slash + 1..]);
        let numerator = before.iter().rev().take_while(|t| t.is_slot()).count();
        let whole = &before[..before.len() - numerator];

        let fixed_digits: String = match after.first() {
            Some(Token::RawDigit(_)) => after.iter().map_while(Token::denominator_digit).collect(),
            _ => String::new(),
        };
        let length = if fixed_digits.is_empty() {
            after.iter().take_while(|t| t.is_slot()).count()
        } else {
            fixed_digits.len()
        };
        if numerator == 0 || !(1..=7).contains(&length) {
            return None;
        }
        let suffix = &after[length..];
        let is_literal =
            |t: &Token| matches!(t, Token::Literal(_) | Token::Blank | Token::RawDigit(_));
        let valid =
            whole.iter().all(|t| is_literal(t) || t.is_slot()) && suffix.iter().all(is_literal);
        valid.then_some(Self {
            whole,
            has_whole: whole.iter().any(Token::is_slot),
            fixed_denominator: fixed_digits.parse().ok(),
            max_denominator: 10u64.pow(length as u32) - 1,
            suffix,
        })
    }
}

fn render_fraction(tokens: &[Token], magnitude: f64) -> Option<String> {
    let plan = FractionPlan::new(tokens)?;
    // Beyond 2^53 a double has no fractional part left to show.
    if magnitude > 9.0e15 {
        return None;
    }
    let mut whole = magnitude.trunc() as u64;
    let (mut numerator, denominator) = match plan.fixed_denominator {
        Some(d) => ((magnitude.fract() * d as f64).round() as u64, d),
        None => nearest_fraction(magnitude.fract(), plan.max_denominator),
    };
    if numerator == denominator {
        whole += 1;
        numerator = 0;
    }

    let mut out = String::new();
    if plan.has_whole {
        out = fill_integer(plan.whole, &whole.to_string(), None)?;
        if whole == 0 && numerator == 0 && !out.contains('0') {
            out.push('0');
        }
    } else {
        numerator = whole.checked_mul(denominator)?.checked_add(numerator)?;
        out.extend(plan.whole.iter().filter_map(Token::literal_text));
    }
    if numerator > 0 || !plan.has_whole {
        out.push_str(&format!(" {numerator}/{denominator}"));
    }
    out.extend(plan.suffix.iter().filter_map(Token::literal_text));
    // The slots only pad with alignment blanks, which a text cell does not need.
    Some(out.split_whitespace().collect::<Vec<_>>().join(" "))
}

#[cfg(test)]
mod tests;
