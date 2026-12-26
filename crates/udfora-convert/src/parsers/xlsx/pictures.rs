//! Decoding and deduplication of embedded pictures.

use std::collections::HashMap;
use std::io::Cursor;

use image::metadata::Orientation;
use image::{DynamicImage, ImageDecoder, ImageFormat, ImageReader};
use sha2::{Digest, Sha256};
use udfora_core::SecurityLimits;
use udfora_document::ImageResource;

use super::package::{Package, limit};
use crate::error::Result;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub(super) struct Transform {
    /// Left, top, right and bottom share to cut away, in thousandths of a percent.
    pub crop: [u32; 4],
    pub quarter_turns: u8,
    pub flip_horizontal: bool,
    pub flip_vertical: bool,
}

#[derive(Debug, Clone)]
pub(super) struct Picture {
    pub id: String,
    pub width: u32,
    pub height: u32,
}

#[derive(Default)]
pub(super) struct PictureStore {
    pub resources: Vec<ImageResource>,
    loaded: HashMap<(String, Transform), Option<Picture>>,
    stored_bytes: usize,
    decoded_pixels: u64,
}

impl PictureStore {
    /// Returns `None` for missing, damaged or unknown pictures; exceeding a limit is an error.
    pub fn load(
        &mut self,
        package: &Package<'_>,
        part: &str,
        transform: Transform,
    ) -> Result<Option<Picture>> {
        let key = (part.to_string(), transform);
        if let Some(known) = self.loaded.get(&key) {
            return Ok(known.clone());
        }
        let picture = match package.bytes(part) {
            Some(raw) => self.decode(raw, transform, package.limits)?,
            None => None,
        };
        self.loaded.insert(key, picture.clone());
        Ok(picture)
    }

    fn decode(
        &mut self,
        raw: &[u8],
        transform: Transform,
        limits: &SecurityLimits,
    ) -> Result<Option<Picture>> {
        if raw.len() > limits.max_image_bytes {
            return Err(limit("XLSX picture exceeds the size limit"));
        }
        let Ok(format) = image::guess_format(raw) else {
            return Ok(None);
        };
        let Ok((width, height)) =
            ImageReader::with_format(Cursor::new(raw), format).into_dimensions()
        else {
            return Ok(None);
        };
        let pixels = u64::from(width) * u64::from(height);
        self.decoded_pixels = self.decoded_pixels.saturating_add(pixels);
        if width > limits.max_image_dimension
            || height > limits.max_image_dimension
            || pixels > limits.max_image_pixels
            || self.decoded_pixels > limits.max_image_pixels.saturating_mul(8)
        {
            return Err(limit("XLSX picture dimensions exceed the limit"));
        }

        // Decoding everything once proves that the picture is complete: a truncated file would
        // otherwise be copied and only fail later, inside the UYAP editor.
        let Some((image, orientation)) = decode_image(raw, format, limits) else {
            return Ok(None);
        };
        // A picture that Excel itself turned must not be turned again by its camera tag.
        let orientation = if transform.quarter_turns == 0 {
            orientation
        } else {
            Orientation::NoTransforms
        };
        let untouched =
            transform == Transform::default() && orientation == Orientation::NoTransforms;
        let (bytes, media_type, width, height) = match format {
            ImageFormat::Png if untouched => (raw.to_vec(), "image/png", width, height),
            ImageFormat::Jpeg if untouched => (raw.to_vec(), "image/jpeg", width, height),
            _ => {
                let image = apply(image, transform, orientation);
                let mut png = Cursor::new(Vec::new());
                if image.write_to(&mut png, ImageFormat::Png).is_err() {
                    return Ok(None);
                }
                (png.into_inner(), "image/png", image.width(), image.height())
            }
        };

        let sha256_hex: String = Sha256::digest(&bytes)
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect();
        if let Some(same) = self.resources.iter().find(|r| r.sha256_hex == sha256_hex) {
            return Ok(Some(Picture {
                id: same.id.clone(),
                width,
                height,
            }));
        }
        self.stored_bytes = self.stored_bytes.saturating_add(bytes.len());
        if bytes.len() > limits.max_image_bytes || self.stored_bytes > limits.max_total_image_bytes
        {
            return Err(limit("XLSX pictures exceed the total size limit"));
        }
        let id = format!("xlsx-picture-{}", self.resources.len() + 1);
        self.resources.push(ImageResource {
            id: id.clone(),
            sha256_hex,
            media_type: media_type.to_string(),
            bytes,
            pixel_width: width,
            pixel_height: height,
        });
        Ok(Some(Picture { id, width, height }))
    }
}

fn decode_image(
    raw: &[u8],
    format: ImageFormat,
    limits: &SecurityLimits,
) -> Option<(DynamicImage, Orientation)> {
    let mut reader = ImageReader::with_format(Cursor::new(raw), format);
    let mut decode_limits = image::Limits::default();
    decode_limits.max_image_width = Some(limits.max_image_dimension);
    decode_limits.max_image_height = Some(limits.max_image_dimension);
    decode_limits.max_alloc = Some(limits.max_image_pixels.saturating_mul(8).min(512 << 20));
    reader.limits(decode_limits);
    let mut decoder = reader.into_decoder().ok()?;
    let orientation = decoder.orientation().unwrap_or(Orientation::NoTransforms);
    let image = DynamicImage::from_decoder(decoder).ok()?;
    Some((image, orientation))
}

fn apply(mut image: DynamicImage, transform: Transform, orientation: Orientation) -> DynamicImage {
    image.apply_orientation(orientation);
    if transform.crop != [0; 4] {
        let [left, top, right, bottom] = transform.crop.map(|c| f64::from(c) / 100_000.0);
        let cut = |size: u32, before: f64, after: f64| {
            let start = ((f64::from(size) * before).round() as u32).min(size - 1);
            let kept = (f64::from(size) * (1.0 - before - after)).round().max(1.0) as u32;
            (start, kept.min(size - start))
        };
        let (x, width) = cut(image.width(), left, right);
        let (y, height) = cut(image.height(), top, bottom);
        image = image.crop_imm(x, y, width, height);
    }
    if transform.flip_horizontal {
        image = image.fliph();
    }
    if transform.flip_vertical {
        image = image.flipv();
    }
    match transform.quarter_turns {
        1 => image.rotate90(),
        2 => image.rotate180(),
        3 => image.rotate270(),
        _ => image,
    }
}
