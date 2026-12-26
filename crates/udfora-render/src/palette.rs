//! Keep text resolution on long reports without turning photographs into posterized images.
use std::collections::HashMap;

use crate::{RenderError, Result};

type Color = [u8; 3];

/// Keep the exact palette in scan order, or let the caller use RGB.
pub(super) fn indexed_png(image: &image::RgbImage) -> Result<Option<Vec<u8>>> {
    let mut palette = Vec::<Color>::new();
    let mut indices = HashMap::new();
    let mut pixels = Vec::new();
    for pixel in image.pixels() {
        let color = pixel.0;
        if let Some(&index) = indices.get(&color) {
            pixels.push(index);
        } else {
            let Ok(index) = u8::try_from(palette.len()) else {
                return Ok(None);
            };
            palette.push(color);
            indices.insert(color, index);
            pixels.push(index);
        }
    }
    let mut output = Vec::new();
    let encode = || -> std::result::Result<(), png::EncodingError> {
        let mut encoder = png::Encoder::new(&mut output, image.width(), image.height());
        encoder.set_color(png::ColorType::Indexed);
        encoder.set_depth(png::BitDepth::Eight);
        encoder.set_palette(palette.into_flattened());
        let mut writer = encoder.write_header()?;
        writer.write_image_data(&pixels)?;
        writer.finish()
    };
    encode().map_err(|e| RenderError::EncodeFailed(e.to_string()))?;
    Ok(Some(output))
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::{Rgb, RgbImage};

    #[test]
    fn exact_palette_preserves_all_256_gray_levels() {
        let gray = RgbImage::from_fn(256, 1, |x, _| Rgb([x as u8; 3]));
        let png = indexed_png(&gray).unwrap().unwrap();
        assert_eq!(indexed_png(&gray).unwrap().unwrap(), png);
        assert_eq!(image::load_from_memory(&png).unwrap().to_rgb8(), gray);
    }

    #[test]
    fn palette_is_deterministic_bounded_and_refuses_wide_color_gamuts() {
        let text = RgbImage::from_fn(256, 2, |x, y| Rgb([x as u8, y as u8, 24]));
        // A one-level channel change could erase a fine mark. Preserve all 512 colors.
        assert!(indexed_png(&text).unwrap().is_none());
        let png = crate::compact::encode(text.clone(), true, false).unwrap();
        assert_eq!(png[0].png[25], 2);
        assert_eq!(
            image::load_from_memory(&png[0].png).unwrap().to_rgb8(),
            text
        );
        assert_eq!(
            crate::compact::encode(text, true, false).unwrap()[0].png,
            png[0].png
        );
        let photo = RgbImage::from_fn(32, 32, |x, y| Rgb([(x * 8) as u8, (y * 8) as u8, 24]));
        assert!(indexed_png(&photo).unwrap().is_none());
    }
}
