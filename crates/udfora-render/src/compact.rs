//! Bound decoded Java image memory without changing painted pixels.
//! Only split across entire rows of pure white, never inside ink or between columns.
use std::ops::Range;

use image::RgbImage;

use crate::{RenderError, Result, palette};

#[derive(Debug)]
pub struct PageBand {
    /// Row in the original full-page bitmap. Leading and trailing margins stay in the image.
    pub top: u32,
    pub height: u32,
    pub png: Vec<u8>,
}

impl PageBand {
    pub(super) fn heap_bytes(&self, width: u32) -> u64 {
        // We only emit 8-bit indexed or opaque RGB. Count repeated occurrences separately.
        let channels = if self.png.get(24..26) == Some(&[8, 3]) {
            1
        } else {
            3
        };
        u64::from(width) * u64::from(self.height) * channels
    }
}

#[derive(Debug)]
pub struct VisualPage {
    pub width_pt: f64,
    pub height_pt: f64,
    pub pixel_width: u32,
    pub pixel_height: u32,
    pub bands: Vec<PageBand>,
}

#[derive(Debug)]
pub struct VisualPages {
    pub dpi: u16,
    pub pages: Vec<VisualPage>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Row {
    White,
    Gray,
    Color,
}

fn row_kind(bytes: &[u8]) -> Row {
    let mut gray = false;
    for rgb in bytes.as_chunks::<3>().0 {
        if rgb[0] != rgb[1] || rgb[1] != rgb[2] {
            return Row::Color;
        }
        gray |= rgb[0] != 255;
    }
    if gray { Row::Gray } else { Row::White }
}

/// Limit the layout to three non-overlapping strips. A wide gap often separates a footer.
/// An additional break after a colored heading allows the text to use a lossless palette.
/// Leave pages with ink against a paper edge intact to avoid positional rounding at that edge.
fn ranges(image: &RgbImage) -> Vec<Range<usize>> {
    let height = image.height() as usize;
    let whole = || std::iter::once(0..height).collect();
    let rows: Vec<_> = image
        .as_raw()
        .chunks_exact(image.width() as usize * 3)
        .map(row_kind)
        .collect();
    let margin = (height / 160).max(4);
    if height < 128
        || rows[..margin]
            .iter()
            .chain(&rows[height - margin..])
            .any(|r| *r != Row::White)
    {
        return whole();
    }
    let mut end = 0;
    let mut colored = false;
    let mut groups = Vec::new();
    let mut widest = 0..0;
    for (y, &row) in rows.iter().enumerate() {
        if row == Row::White {
            continue;
        }
        if end > 0 && y > end {
            if y - end > widest.len() {
                widest = end..y;
            }
            if colored {
                groups.push(end..y);
            }
            colored = false;
        }
        end = y + 1;
        colored |= row == Row::Color;
    }
    if widest.len() < (height / 12).max(12) {
        return whole();
    }
    let top = widest.start;
    let footer = widest.end - 2..height;
    let min_height = height / 40;
    if let Some(gap) = groups
        .into_iter()
        .rev()
        .find(|g| g.start >= min_height && g.end + min_height < top)
    {
        vec![0..gap.start, gap.end..top + 2, footer]
    } else {
        vec![0..top + 2, footer]
    }
}

pub(super) fn encode(image: RgbImage, indexed: bool, split: bool) -> Result<Vec<PageBand>> {
    let height = image.height();
    let spans = if split { ranges(&image) } else { Vec::new() };
    if spans.len() <= 1 {
        return Ok(vec![PageBand {
            top: 0,
            height,
            png: encode_png(&image, indexed)?,
        }]);
    }
    let stride = image.width() as usize * 3;
    spans
        .into_iter()
        .map(|span| {
            let height = span.len() as u32;
            let bytes = &image.as_raw()[span.start * stride..span.end * stride];
            let strip = RgbImage::from_raw(image.width(), height, bytes.to_vec())
                .ok_or_else(|| RenderError::EncodeFailed("RGB band size mismatch".into()))?;
            Ok(PageBand {
                top: span.start as u32,
                height,
                png: encode_png(&strip, indexed)?,
            })
        })
        .collect()
}

fn encode_png(image: &RgbImage, indexed: bool) -> Result<Vec<u8>> {
    if indexed && let Some(bytes) = palette::indexed_png(image)? {
        return Ok(bytes);
    }
    let mut buffer = std::io::Cursor::new(Vec::new());
    image
        .write_to(&mut buffer, image::ImageFormat::Png)
        .map_err(|e| RenderError::EncodeFailed(e.to_string()))?;
    Ok(buffer.into_inner())
}

#[cfg(test)]
#[path = "../../../tests/regression/compact.rs"]
mod tests;
