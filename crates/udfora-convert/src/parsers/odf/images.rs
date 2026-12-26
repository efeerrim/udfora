//! Loads embedded pictures under the shared image limits.

use std::collections::HashMap;
use std::io::Cursor;

use image::{DynamicImage, ImageDecoder, ImageFormat, ImageReader, Limits};
use sha2::{Digest, Sha256};
use udfora_core::{CoreError, SafeZipArchive, SecurityLimits};
use udfora_document::{Document, ImageResource};

use crate::error::Result;

/// LibreOffice uses 96 DPI for pictures that do not state a resolution.
const DEFAULT_DPI: f64 = 96.0;
const MAX_DECODE_BYTES: u64 = 512 * 1024 * 1024;

#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub(super) struct ImageTransform {
    /// Crop lengths in points: top, right, bottom, left.
    pub(super) crop_pt: Option<[f64; 4]>,
    /// Clockwise quarter turns.
    pub(super) quarter_turns: u8,
    pub(super) flip_horizontal: bool,
    pub(super) flip_vertical: bool,
}

#[derive(Debug, Clone)]
pub(super) struct LoadedImage {
    pub(super) resource_id: String,
    pub(super) natural_width_pt: f64,
    pub(super) natural_height_pt: f64,
    /// A requested crop does not fit the picture and was not applied.
    pub(super) crop_ignored: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum ImageSource {
    Package(String),
    External,
}

#[derive(Default)]
pub(super) struct ImageStore {
    total_bytes: usize,
    loaded: HashMap<String, Option<LoadedImage>>,
}

/// Classifies `xlink:href` of a picture. Paths that leave the package are rejected outright.
pub(super) fn classify_href(href: &str) -> Result<ImageSource> {
    let trimmed = href.trim();
    let has_scheme = trimmed.split_once(':').is_some_and(|(scheme, _)| {
        scheme.len() > 1
            && scheme
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '-' | '.'))
    });
    if has_scheme {
        return Ok(ImageSource::External);
    }
    let decoded = percent_decode(trimmed);
    let unsafe_path = decoded.starts_with('/')
        || decoded.contains(['\\', ':'])
        || decoded.chars().any(char::is_control)
        || decoded.split('/').any(|part| part == "..");
    if unsafe_path {
        return Err(CoreError::UnsafeArchiveEntry(
            "a picture reference points outside the document package".to_string(),
        )
        .into());
    }
    Ok(ImageSource::Package(
        decoded.trim_start_matches("./").to_string(),
    ))
}

fn percent_decode(raw: &str) -> String {
    let bytes = raw.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        let hex = (bytes[i] == b'%')
            .then(|| raw.get(i + 1..i + 3))
            .flatten()
            .and_then(|h| u8::from_str_radix(h, 16).ok());
        match hex {
            Some(b) => {
                out.push(b);
                i += 3;
            }
            None => {
                out.push(bytes[i]);
                i += 1;
            }
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

impl ImageStore {
    /// Returns `None` when the entry is missing, damaged or in an unreadable format.
    pub(super) fn load_entry(
        &mut self,
        archive: &SafeZipArchive,
        entry: &str,
        transform: ImageTransform,
        limits: &SecurityLimits,
        doc: &mut Document,
    ) -> Result<Option<LoadedImage>> {
        let key = format!("{entry}\u{0}{transform:?}");
        if let Some(hit) = self.loaded.get(&key) {
            return Ok(hit.clone());
        }
        let loaded = match archive.get_bytes(entry) {
            Some(raw) => self.load_bytes(raw, transform, limits, doc)?,
            None => None,
        };
        self.loaded.insert(key, loaded.clone());
        Ok(loaded)
    }

    pub(super) fn load_bytes(
        &mut self,
        raw: &[u8],
        transform: ImageTransform,
        limits: &SecurityLimits,
        doc: &mut Document,
    ) -> Result<Option<LoadedImage>> {
        if raw.len() > limits.max_image_bytes {
            return Err(limit_error("an embedded picture is too large"));
        }
        let Ok(format) = image::guess_format(raw) else {
            return Ok(None);
        };
        let Some((mut picture, is_cmyk)) = decode(raw, format, limits)? else {
            return Ok(None);
        };

        let (dpi_x, dpi_y) = resolution(raw, format);
        let mut natural_width_pt = f64::from(picture.width()) * 72.0 / dpi_x;
        let mut natural_height_pt = f64::from(picture.height()) * 72.0 / dpi_y;
        let mut crop_ignored = false;
        let mut changed = is_cmyk;

        if let Some(crop) = transform.crop_pt {
            match crop_rect(&picture, crop, natural_width_pt, natural_height_pt) {
                Some((x, y, w, h)) => {
                    natural_width_pt *= f64::from(w) / f64::from(picture.width());
                    natural_height_pt *= f64::from(h) / f64::from(picture.height());
                    picture = picture.crop_imm(x, y, w, h);
                    changed = true;
                }
                None => crop_ignored = true,
            }
        }
        if transform.flip_horizontal {
            picture = picture.fliph();
            changed = true;
        }
        if transform.flip_vertical {
            picture = picture.flipv();
            changed = true;
        }
        picture = match transform.quarter_turns % 4 {
            1 => picture.rotate90(),
            2 => picture.rotate180(),
            3 => picture.rotate270(),
            _ => picture,
        };
        changed |= !transform.quarter_turns.is_multiple_of(4);

        let keep_original = !changed && matches!(format, ImageFormat::Png | ImageFormat::Jpeg);
        let (media_type, bytes) = if keep_original {
            (format.to_mime_type(), raw.to_vec())
        } else {
            let mut png = Cursor::new(Vec::new());
            if picture.write_to(&mut png, ImageFormat::Png).is_err() {
                return Ok(None);
            }
            (ImageFormat::Png.to_mime_type(), png.into_inner())
        };

        let sha256_hex = Sha256::digest(&bytes)
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect::<String>();
        if !doc.resources.iter().any(|r| r.sha256_hex == sha256_hex) {
            self.total_bytes = self.total_bytes.saturating_add(bytes.len());
            if bytes.len() > limits.max_image_bytes
                || self.total_bytes > limits.max_total_image_bytes
            {
                return Err(limit_error("the embedded pictures are too large in total"));
            }
        }
        let resource_id = doc.add_resource_dedup(ImageResource {
            id: format!("img_{}", doc.resources.len() + 1),
            sha256_hex,
            media_type: media_type.to_string(),
            bytes,
            pixel_width: picture.width(),
            pixel_height: picture.height(),
        });
        Ok(Some(LoadedImage {
            resource_id,
            natural_width_pt,
            natural_height_pt,
            crop_ignored,
        }))
    }
}

fn limit_error(message: &str) -> crate::error::ConvertError {
    CoreError::SecurityLimitExceeded(message.to_string()).into()
}

/// Decodes completely, so that a truncated picture is reported instead of shown as an empty frame.
fn decode(
    raw: &[u8],
    format: ImageFormat,
    limits: &SecurityLimits,
) -> Result<Option<(DynamicImage, bool)>> {
    let Ok((width, height)) = ImageReader::with_format(Cursor::new(raw), format).into_dimensions()
    else {
        return Ok(None);
    };
    if width == 0 || height == 0 {
        return Ok(None);
    }
    if width > limits.max_image_dimension
        || height > limits.max_image_dimension
        || u64::from(width) * u64::from(height) > limits.max_image_pixels
    {
        return Err(limit_error("an embedded picture has too many pixels"));
    }
    let mut decode_limits = Limits::default();
    decode_limits.max_image_width = Some(limits.max_image_dimension);
    decode_limits.max_image_height = Some(limits.max_image_dimension);
    decode_limits.max_alloc = Some(
        limits
            .max_image_pixels
            .saturating_mul(8)
            .min(MAX_DECODE_BYTES),
    );
    let mut reader = ImageReader::with_format(Cursor::new(raw), format);
    reader.limits(decode_limits);
    let Ok(decoder) = reader.into_decoder() else {
        return Ok(None);
    };
    // UYAP's Java image reader cannot open CMYK pictures, so these must be re-encoded.
    let is_cmyk = matches!(
        decoder.original_color_type(),
        image::ExtendedColorType::Cmyk8 | image::ExtendedColorType::Cmyk16
    );
    Ok(DynamicImage::from_decoder(decoder)
        .ok()
        .map(|picture| (picture, is_cmyk)))
}

fn crop_rect(
    picture: &DynamicImage,
    [top, right, bottom, left]: [f64; 4],
    natural_width_pt: f64,
    natural_height_pt: f64,
) -> Option<(u32, u32, u32, u32)> {
    let (w, h) = (f64::from(picture.width()), f64::from(picture.height()));
    let edge = |crop: f64, natural: f64, pixels: f64| (crop.max(0.0) / natural * pixels).round();
    let x = edge(left, natural_width_pt, w);
    let y = edge(top, natural_height_pt, h);
    let crop_w = w - x - edge(right, natural_width_pt, w);
    let crop_h = h - y - edge(bottom, natural_height_pt, h);
    (crop_w >= 1.0 && crop_h >= 1.0).then_some((x as u32, y as u32, crop_w as u32, crop_h as u32))
}

/// Horizontal and vertical resolution stated in the file header.
fn resolution(raw: &[u8], format: ImageFormat) -> (f64, f64) {
    let stated = match format {
        ImageFormat::Png => png_resolution(raw),
        ImageFormat::Jpeg => jfif_resolution(raw),
        _ => None,
    };
    stated
        .filter(|(x, y)| (10.0..=4_800.0).contains(x) && (10.0..=4_800.0).contains(y))
        .unwrap_or((DEFAULT_DPI, DEFAULT_DPI))
}

fn png_resolution(raw: &[u8]) -> Option<(f64, f64)> {
    let mut pos = 8usize;
    loop {
        let len = u32::from_be_bytes(raw.get(pos..pos + 4)?.try_into().ok()?) as usize;
        match raw.get(pos + 4..pos + 8)? {
            b"pHYs" => {
                let data = raw.get(pos + 8..pos + 17)?;
                let x = u32::from_be_bytes(data[..4].try_into().ok()?);
                let y = u32::from_be_bytes(data[4..8].try_into().ok()?);
                // Unit 1 is "pixels per metre".
                return (data[8] == 1).then_some((f64::from(x) * 0.0254, f64::from(y) * 0.0254));
            }
            b"IDAT" | b"IEND" => return None,
            _ => pos = pos.checked_add(len)?.checked_add(12)?,
        }
    }
}

fn jfif_resolution(raw: &[u8]) -> Option<(f64, f64)> {
    if raw.get(2..4)? != [0xFF, 0xE0] || raw.get(6..11)? != b"JFIF\0" {
        return None;
    }
    let density = raw.get(13..18)?;
    let x = f64::from(u16::from_be_bytes([density[1], density[2]]));
    let y = f64::from(u16::from_be_bytes([density[3], density[4]]));
    match density[0] {
        1 => Some((x, y)),
        2 => Some((x * 2.54, y * 2.54)),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn picture_references_never_leave_the_package() {
        assert_eq!(
            classify_href("./Pictures/a%20b.png").unwrap(),
            ImageSource::Package("Pictures/a b.png".to_string())
        );
        for external in [
            "https://example.com/a.png",
            "file:///etc/passwd",
            "ftp://x/y",
        ] {
            assert_eq!(classify_href(external).unwrap(), ImageSource::External);
        }
        for hostile in [
            "../secret.png",
            "Pictures/../../secret.png",
            "%2e%2e/secret.png",
            "/etc/passwd",
            "C:\\secret.png",
            "..\\secret.png",
        ] {
            assert!(classify_href(hostile).is_err(), "{hostile}");
        }
    }
}
