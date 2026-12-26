use crate::error::{Result, UdfError};

const INVALID_SENTINEL: u32 = u32::MAX;

/// Returns the number of UTF-16 code units required to encode `s` (matching Java `String.length()`).
pub fn utf16_len(s: &str) -> usize {
    s.encode_utf16().count()
}

/// Compactly maps 0-based UTF-16 code-unit offsets into UTF-8 byte indices of a source string.
///
/// Uses 4 bytes per UTF-16 unit (4x lower RAM than `Vec<Option<usize>>`).
/// Indices that fall inside a UTF-16 surrogate pair store `u32::MAX`, so slicing inside a
/// non-BMP character is reliably detected as an invalid offset.
#[derive(Debug, Clone)]
pub struct Utf16OffsetMap {
    byte_offsets: Vec<u32>,
    total_utf16_units: usize,
}

impl Utf16OffsetMap {
    pub fn new(text: &str) -> Self {
        let total = utf16_len(text);
        let mut byte_offsets = vec![INVALID_SENTINEL; total + 1];
        let mut unit = 0usize;

        for (byte_idx, ch) in text.char_indices() {
            if let Ok(b) = u32::try_from(byte_idx)
                && b != INVALID_SENTINEL
            {
                byte_offsets[unit] = b;
            }
            let width = ch.len_utf16();
            if width == 2 {
                byte_offsets[unit + 1] = INVALID_SENTINEL;
            }
            unit += width;
        }
        if let Ok(end_b) = u32::try_from(text.len())
            && end_b != INVALID_SENTINEL
        {
            byte_offsets[total] = end_b;
        }

        Self {
            byte_offsets,
            total_utf16_units: total,
        }
    }

    pub fn total_utf16_units(&self) -> usize {
        self.total_utf16_units
    }

    pub fn slice<'a>(&self, text: &'a str, start: usize, length: usize) -> Result<&'a str> {
        let end = start.checked_add(length).ok_or(UdfError::InvalidOffset {
            start,
            length,
            pool_len: self.total_utf16_units,
        })?;
        if end > self.total_utf16_units {
            return Err(UdfError::InvalidOffset {
                start,
                length,
                pool_len: self.total_utf16_units,
            });
        }
        let bs = self.byte_offsets[start];
        let be = self.byte_offsets[end];
        if bs == INVALID_SENTINEL || be == INVALID_SENTINEL || be < bs {
            return Err(UdfError::InvalidOffset {
                start,
                length,
                pool_len: self.total_utf16_units,
            });
        }
        Ok(&text[(bs as usize)..(be as usize)])
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    #[test]
    fn maps_turkish_and_non_bmp_correctly() {
        let s = "İSTANBUL ⚖️ Çğıöşü";
        let map = Utf16OffsetMap::new(s);
        assert_eq!(map.slice(s, 0, 8).unwrap(), "İSTANBUL");
        assert_eq!(map.slice(s, 9, 2).unwrap(), "⚖️");

        let non_bmp = "A😀İB";
        let map2 = Utf16OffsetMap::new(non_bmp);
        assert_eq!(map2.total_utf16_units(), 5);
        assert_eq!(map2.slice(non_bmp, 0, 1).unwrap(), "A");
        assert_eq!(map2.slice(non_bmp, 1, 2).unwrap(), "😀");
        assert_eq!(map2.slice(non_bmp, 3, 1).unwrap(), "İ");
        assert_eq!(map2.slice(non_bmp, 4, 1).unwrap(), "B");
        assert!(map2.slice(non_bmp, 2, 1).is_err());
    }

    proptest! {
        #[test]
        fn full_string_roundtrips_utf16_offsets(s in "\\PC{0,120}") {
            let map = Utf16OffsetMap::new(&s);
            let full = map.slice(&s, 0, map.total_utf16_units()).unwrap();
            prop_assert_eq!(full, s.as_str());
        }
    }
}
