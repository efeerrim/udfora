//! Decimal arithmetic on the 15 significant digits that Excel keeps and displays.

/// Excel stores binary doubles but rounds every displayed value from 15 decimal digits, which is
/// why 1.005 shows as 1.01 there while plain binary rounding would print 1.00.
const SIGNIFICANT_DIGITS: usize = 15;

/// The General format never uses more characters than this, not counting the sign.
const GENERAL_WIDTH: i32 = 11;

/// A non-negative number `0.d1d2d3… × 10^point` without leading or trailing zero digits.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Decimal {
    digits: Vec<u8>,
    point: i32,
}

impl Decimal {
    pub fn from_f64(value: f64) -> Self {
        let text = format!("{:.*e}", SIGNIFICANT_DIGITS - 1, value.abs());
        let (mantissa, exponent) = text.split_once('e').unwrap_or(("0", "0"));
        let digits = mantissa
            .bytes()
            .filter(u8::is_ascii_digit)
            .map(|b| b - b'0')
            .collect();
        Self {
            digits,
            point: exponent.parse::<i32>().unwrap_or(0) + 1,
        }
        .normalized()
    }

    fn normalized(mut self) -> Self {
        while self.digits.last() == Some(&0) {
            self.digits.pop();
        }
        if self.digits.is_empty() {
            self.point = 0;
        }
        self
    }

    pub fn is_zero(&self) -> bool {
        self.digits.is_empty()
    }

    /// Number of digits before the decimal point; zero or negative below 0.1.
    pub fn point(&self) -> i32 {
        self.point
    }

    pub fn shifted(mut self, power_of_ten: i32) -> Self {
        if !self.is_zero() {
            self.point += power_of_ten;
        }
        self
    }

    /// Rounds half away from zero to `decimals` places after the point.
    pub fn rounded(mut self, decimals: i32) -> Self {
        let keep = self.point + decimals;
        if keep >= self.digits.len() as i32 {
            return self;
        }
        if keep < 0 {
            return Self {
                digits: Vec::new(),
                point: 0,
            };
        }
        let keep = keep as usize;
        let round_up = self.digits[keep] >= 5;
        self.digits.truncate(keep);
        if round_up {
            let mut carried = true;
            for digit in self.digits.iter_mut().rev() {
                if *digit < 9 {
                    *digit += 1;
                    carried = false;
                    break;
                }
                *digit = 0;
            }
            if carried {
                self.digits.insert(0, 1);
                self.point += 1;
            }
        }
        self.normalized()
    }

    fn digit(&self, index: i32) -> char {
        usize::try_from(index)
            .ok()
            .and_then(|i| self.digits.get(i))
            .map_or('0', |d| char::from(b'0' + d))
    }

    pub fn integer_digits(&self) -> String {
        (0..self.point).map(|i| self.digit(i)).collect()
    }

    pub fn fraction_digits(&self, count: usize) -> String {
        (0..count as i32)
            .map(|i| self.digit(self.point + i))
            .collect()
    }

    fn to_plain(&self) -> String {
        let integer = self.integer_digits();
        let integer = if integer.is_empty() { "0" } else { &integer };
        let decimals = (self.digits.len() as i32 - self.point).max(0) as usize;
        if decimals == 0 {
            integer.to_string()
        } else {
            format!("{integer}.{}", self.fraction_digits(decimals))
        }
    }

    /// Text of the General format, and whether digits stored in the cell are not shown.
    ///
    /// Excel narrows it further when the column is tight; the full 11 characters are kept here
    /// because they are closer to the stored value.
    pub fn to_general(&self) -> (String, bool) {
        if self.is_zero() {
            return ("0".to_string(), false);
        }
        let magnitude = self.point - 1;
        let plain = match magnitude {
            // One character is the point, so ten digits remain for the number itself.
            0..=10 => Some(self.clone().rounded((GENERAL_WIDTH - 2 - magnitude).max(0))),
            -4..=-1 => Some(self.clone().rounded(GENERAL_WIDTH - 2)),
            -9..=-5 if self.to_plain().len() <= GENERAL_WIDTH as usize => Some(self.clone()),
            _ => None,
        };
        if let Some(rounded) = plain
            && rounded.point <= GENERAL_WIDTH
        {
            return (rounded.to_plain(), rounded != *self);
        }

        let scientific = self.clone().shifted(-magnitude).rounded(5);
        let carried = scientific.point - 1;
        let exponent = magnitude + carried;
        let scientific = scientific.shifted(-carried);
        let lost = scientific.digits != self.digits;
        let sign = if exponent < 0 { '-' } else { '+' };
        let text = format!(
            "{}E{sign}{:02}",
            scientific.to_plain(),
            exponent.unsigned_abs()
        );
        (text, lost)
    }
}

/// Last continued-fraction convergent of `value` (0 ≤ value < 1) whose denominator fits.
///
/// Excel does not search for the closest fraction: its documentation shows 0.456 as 1/2 with one
/// digit and 26/57 with two, which are the convergents, although 4/9 and 31/68 are closer.
pub(super) fn nearest_fraction(value: f64, max_denominator: u64) -> (u64, u64) {
    let (mut p_before, mut p) = (0u64, 1u64);
    let (mut q_before, mut q) = (1u64, 0u64);
    let mut rest = value;
    while q < max_denominator {
        let whole = rest.floor();
        let p_next = (whole as u64).saturating_mul(p).saturating_add(p_before);
        let q_next = (whole as u64).saturating_mul(q).saturating_add(q_before);
        if q_next > max_denominator {
            break;
        }
        (p_before, p) = (p, p_next);
        (q_before, q) = (q, q_next);
        if rest - whole < 5e-8 {
            break;
        }
        rest = 1.0 / (rest - whole);
    }
    (p, q.max(1))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn general(value: f64) -> String {
        Decimal::from_f64(value).to_general().0
    }

    #[test]
    fn general_uses_at_most_eleven_characters_like_excel() {
        for (value, expected) in [
            (0.0, "0"),
            (0.1 + 0.2, "0.3"),
            (1234.5, "1234.5"),
            (1_234.567_890_12, "1234.56789"),
            (0.123_456_789_012, "0.123456789"),
            (0.000_123_456_789, "0.000123457"),
            (0.00001, "0.00001"),
            (0.000_012_345_678, "1.23457E-05"),
            (12_345_678_901.0, "12345678901"),
            (123_456_789_012.0, "1.23457E+11"),
            (99_999_999_999.9, "1E+11"),
            (1e11, "1E+11"),
            (9.999_999_9e20, "1E+21"),
        ] {
            assert_eq!(general(value), expected, "{value}");
        }
    }

    #[test]
    fn rounding_works_on_decimal_digits_not_on_binary_noise() {
        for (value, decimals, integer, fraction) in [
            (1.005, 2, "1", "01"),
            (2.675, 2, "2", "68"),
            (0.5, 0, "1", ""),
            (0.4, 0, "", ""),
            (999.995, 2, "1000", "00"),
            (0.004, 2, "", "00"),
        ] {
            let rounded = Decimal::from_f64(value).rounded(decimals);
            assert_eq!(rounded.integer_digits(), integer, "{value}");
            assert_eq!(
                rounded.fraction_digits(decimals as usize),
                fraction,
                "{value}"
            );
        }
    }

    #[test]
    fn fractions_match_the_examples_in_the_excel_documentation() {
        assert_eq!(nearest_fraction(0.456, 9), (1, 2));
        assert_eq!(nearest_fraction(0.456, 99), (26, 57));
        assert_eq!(nearest_fraction(0.456, 999), (57, 125));
        assert_eq!(nearest_fraction(0.25, 9), (1, 4));
        assert_eq!(nearest_fraction(0.0, 9), (0, 1));
        assert_eq!(nearest_fraction(0.999_999, 9), (1, 1));
    }
}
