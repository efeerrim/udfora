//! Cell references, ranges and the sizes of rows and columns. All indexes are zero-based.

use super::package::invalid;
use crate::error::Result;

pub(super) const MAX_ROWS: u32 = 1_048_576;
pub(super) const MAX_COLUMNS: u32 = 16_384;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(super) struct Range {
    pub top: u32,
    pub left: u32,
    pub bottom: u32,
    pub right: u32,
}

impl Range {
    /// Accepts `A1`, `$A$1:$C$9`, `A:C` and `1:9`.
    pub fn parse(text: &str) -> Option<Self> {
        let (first, last) = text.split_once(':').unwrap_or((text, text));
        let (col_a, row_a) = split_reference(first)?;
        let (col_b, row_b) = split_reference(last)?;
        if col_a.is_some() != col_b.is_some() || row_a.is_some() != row_b.is_some() {
            return None;
        }
        // A lone `A` or `5` is not a reference, only `A:A` and `5:5` are.
        if !text.contains(':') && (col_a.is_none() || row_a.is_none()) {
            return None;
        }
        let (left, right) = (col_a.unwrap_or(0), col_b.unwrap_or(MAX_COLUMNS - 1));
        let (top, bottom) = (row_a.unwrap_or(0), row_b.unwrap_or(MAX_ROWS - 1));
        Some(Self {
            top: top.min(bottom),
            left: left.min(right),
            bottom: top.max(bottom),
            right: left.max(right),
        })
    }

    pub fn contains(&self, row: u32, col: u32) -> bool {
        (self.top..=self.bottom).contains(&row) && (self.left..=self.right).contains(&col)
    }

    pub fn is_single_cell(&self) -> bool {
        self.top == self.bottom && self.left == self.right
    }
}

fn split_reference(text: &str) -> Option<(Option<u32>, Option<u32>)> {
    let text = text.trim();
    let text = text.strip_prefix('$').unwrap_or(text);
    let letters = text.bytes().take_while(u8::is_ascii_alphabetic).count();
    let (letters, digits) = text.split_at(letters);
    let digits = digits.strip_prefix('$').unwrap_or(digits);
    if letters.len() > 3 || digits.len() > 7 || (letters.is_empty() && digits.is_empty()) {
        return None;
    }
    let column = match letters {
        "" => None,
        _ => {
            let number = letters.bytes().fold(0u32, |acc, b| {
                acc * 26 + u32::from(b.to_ascii_uppercase() - b'A') + 1
            });
            Some(number - 1).filter(|c| *c < MAX_COLUMNS).map(Some)?
        }
    };
    let row = match digits {
        "" => None,
        _ if digits.bytes().all(|b| b.is_ascii_digit()) => {
            let number: u32 = digits.parse().ok()?;
            Some(number.checked_sub(1).filter(|r| *r < MAX_ROWS)?)
        }
        _ => return None,
    };
    Some((column, row))
}

pub(super) fn parse_cell(text: &str) -> Option<(u32, u32)> {
    Range::parse(text)
        .filter(|r| r.is_single_cell() && !text.contains(':'))
        .map(|r| (r.top, r.left))
}

pub(super) fn cell_name(row: u32, col: u32) -> String {
    let mut letters = Vec::new();
    let mut rest = col + 1;
    while rest > 0 {
        rest -= 1;
        letters.push(char::from(b'A' + (rest % 26) as u8));
        rest /= 26;
    }
    letters.reverse();
    format!("{}{}", letters.into_iter().collect::<String>(), row + 1)
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct Span {
    pub start: u32,
    /// Exclusive.
    pub end: u32,
    /// Zero for hidden rows and columns.
    pub size_pt: f64,
}

/// Sizes along one direction of a sheet, stored sparsely: a million default rows cost nothing.
#[derive(Debug, Clone)]
pub(super) struct Axis {
    default_pt: f64,
    spans: Vec<Span>,
    /// Extra length (against the default) of all spans before the one at the same position.
    extra_before: Vec<f64>,
}

impl Axis {
    pub fn new(default_pt: f64, mut spans: Vec<Span>) -> Result<Self> {
        spans.sort_by_key(|s| s.start);
        if spans.windows(2).any(|w| w[0].end > w[1].start) {
            return Err(invalid("a row or column is described twice in one sheet"));
        }
        let mut total = 0.0;
        let extra_before = spans
            .iter()
            .map(|s| {
                let before = total;
                total += f64::from(s.end - s.start) * (s.size_pt - default_pt);
                before
            })
            .collect();
        Ok(Self {
            default_pt,
            spans,
            extra_before,
        })
    }

    pub fn size(&self, index: u32) -> f64 {
        let after = self.spans.partition_point(|s| s.start <= index);
        match after.checked_sub(1).map(|i| self.spans[i]) {
            Some(span) if index < span.end => span.size_pt,
            _ => self.default_pt,
        }
    }

    pub fn is_hidden(&self, index: u32) -> bool {
        self.size(index) <= 0.0
    }

    /// First line of `first..=last` that is not hidden.
    ///
    /// Works on offsets, because a file can hide hundreds of thousands of rows one by one.
    pub fn first_visible(&self, first: u32, last: u32) -> Option<u32> {
        // Below any real size, above the rounding noise of adding up hidden rows.
        const NOTHING: f64 = 1e-6;
        let start = self.offset(first);
        if self.offset(last + 1) - start < NOTHING {
            return None;
        }
        let (mut low, mut high) = (first, last);
        while low < high {
            let middle = low + (high - low) / 2;
            if self.offset(middle + 1) - start < NOTHING {
                low = middle + 1;
            } else {
                high = middle;
            }
        }
        Some(low)
    }

    /// Distance from the start of the sheet to the start of `index`.
    pub fn offset(&self, index: u32) -> f64 {
        let base = f64::from(index) * self.default_pt;
        let started = self.spans.partition_point(|s| s.start < index);
        match started.checked_sub(1) {
            Some(i) => {
                let span = self.spans[i];
                let covered = f64::from(index.min(span.end) - span.start);
                base + self.extra_before[i] + covered * (span.size_pt - self.default_pt)
            }
            None => base,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn references_are_read_and_out_of_range_ones_refused() {
        assert_eq!(parse_cell("A1"), Some((0, 0)));
        assert_eq!(parse_cell("$XFD$1048576"), Some((1_048_575, 16_383)));
        assert_eq!(cell_name(1_048_575, 16_383), "XFD1048576");
        assert_eq!(cell_name(0, 26), "AA1");
        let columns = Range::parse("$B:$C").unwrap();
        assert_eq!(
            (columns.left, columns.right, columns.bottom),
            (1, 2, MAX_ROWS - 1)
        );
        for bad in [
            "XFE1", "A1048577", "A0", "1A", "A", "7", "A1:B", "", "ABCD1", "A-1",
        ] {
            assert_eq!(Range::parse(bad), None, "{bad}");
        }
    }

    #[test]
    fn axis_offsets_add_up_across_custom_and_hidden_entries() {
        let span = |start, end, size_pt| Span {
            start,
            end,
            size_pt,
        };
        let axis = Axis::new(15.0, vec![span(4, 5, 30.0), span(1, 3, 0.0)]).unwrap();
        assert_eq!(axis.offset(0), 0.0);
        assert_eq!(axis.offset(2), 15.0);
        assert_eq!(axis.offset(4), 30.0);
        assert_eq!(axis.offset(5), 60.0);
        assert_eq!(axis.offset(1_000_000), 60.0 + 999_995.0 * 15.0);
        assert!(axis.is_hidden(1) && !axis.is_hidden(3));
        assert_eq!(axis.first_visible(1, 9), Some(3));
        assert_eq!(axis.first_visible(1, 2), None);
        assert_eq!(axis.first_visible(4, 4), Some(4));
        assert!(Axis::new(15.0, vec![span(0, 3, 1.0), span(2, 4, 1.0)]).is_err());
    }
}
