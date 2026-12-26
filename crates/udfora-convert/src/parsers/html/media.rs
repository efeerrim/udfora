//! Images stored inside the document as `data:` URIs or web archive parts.

use sha2::{Digest, Sha256};
use udfora_core::{CoreError, SecurityLimits};
use udfora_document::{Document, ImageResource};

use image::ImageDecoder;
use image::metadata::Orientation;

use super::source::{Source, decode_base64, strip_prefix_ignore_case};
use crate::error::Result;

/// Pixels decoded per document, as a multiple of the per-image limit. A small file can hold
/// thousands of tiny images that each expand to the maximum size.
const DOCUMENT_PIXEL_FACTOR: u64 = 16;

pub(super) enum ImageSource {
    Embedded(Vec<u8>),
    /// Outside the file, or an address that cannot be resolved without leaving it.
    External,
    /// Inside the file but damaged or not an image format we can read.
    Unreadable,
    Unsupported,
}

pub(super) struct Picture {
    pub(super) resource_id: String,
    pub(super) pixel_width: u32,
    pub(super) pixel_height: u32,
}

/// Resolves an image reference without ever touching disk or network.
pub(super) fn locate(reference: &str, source: &Source) -> ImageSource {
    if let Some(part) = source.embedded(reference) {
        return ImageSource::Embedded(part.bytes.clone());
    }
    let compact = reference.trim_start_matches(|c: char| c.is_ascii_whitespace() || c.is_control());
    let Some(data) = strip_prefix_ignore_case(compact, "data:") else {
        return ImageSource::External;
    };
    let Some((header, payload)) = data.split_once(',') else {
        return ImageSource::Unreadable;
    };
    let header = header.to_ascii_lowercase();
    let mut parameters = header.split(';').map(str::trim);
    let media_type = parameters.next().unwrap_or_default();
    if media_type.contains("svg") {
        return ImageSource::Unsupported;
    }
    let bytes = percent_decode(payload);
    if parameters.any(|p| p == "base64") {
        decode_base64(&bytes).map_or(ImageSource::Unreadable, ImageSource::Embedded)
    } else {
        ImageSource::Embedded(bytes)
    }
}

/// Whether an `<object>` holds an inline image rather than a plug-in.
pub(super) fn is_data_image(reference: &str) -> bool {
    strip_prefix_ignore_case(reference.trim_start(), "data:image/").is_some()
}

fn percent_decode(text: &str) -> Vec<u8> {
    let hex = |b: Option<&u8>| b.and_then(|b| (*b as char).to_digit(16));
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut at = 0;
    while at < bytes.len() {
        if bytes[at] == b'%'
            && let (Some(high), Some(low)) = (hex(bytes.get(at + 1)), hex(bytes.get(at + 2)))
        {
            out.push((high * 16 + low) as u8);
            at += 3;
        } else {
            out.push(bytes[at]);
            at += 1;
        }
    }
    out
}

/// Verifies images and stores them once per document within the configured limits.
pub(super) struct Gallery<'a> {
    limits: &'a SecurityLimits,
    pixel_budget: u64,
    total_bytes: usize,
    /// Digest of the source bytes of every image seen so far.
    seen: std::collections::HashMap<[u8; 32], Picture>,
}

pub(super) enum StoreError {
    Unreadable,
    Unsupported,
}

impl<'a> Gallery<'a> {
    pub(super) fn new(limits: &'a SecurityLimits) -> Self {
        Self {
            limits,
            pixel_budget: limits
                .max_image_pixels
                .saturating_mul(DOCUMENT_PIXEL_FACTOR),
            total_bytes: 0,
            seen: std::collections::HashMap::new(),
        }
    }

    /// Exceeding a limit is an `Err`; an image that cannot be used is an inner `StoreError`.
    pub(super) fn store(
        &mut self,
        bytes: Vec<u8>,
        document: &mut Document,
    ) -> Result<std::result::Result<Picture, StoreError>> {
        let digest: [u8; 32] = Sha256::digest(&bytes).into();
        if let Some(known) = self.seen.get(&digest) {
            return Ok(Ok(Picture {
                resource_id: known.resource_id.clone(),
                ..*known
            }));
        }
        if bytes.len() > self.limits.max_image_bytes {
            return Err(limit("an image is larger than the allowed size"));
        }
        let format = match image::guess_format(&bytes) {
            Ok(
                format @ (image::ImageFormat::Png
                | image::ImageFormat::Jpeg
                | image::ImageFormat::Gif
                | image::ImageFormat::Bmp
                | image::ImageFormat::WebP),
            ) => format,
            Ok(_) => return Ok(Err(StoreError::Unsupported)),
            Err(_) => return Ok(Err(StoreError::Unreadable)),
        };

        let reader = || {
            let mut reader =
                image::ImageReader::with_format(std::io::Cursor::new(bytes.as_slice()), format);
            let mut limits = image::Limits::default();
            limits.max_alloc = Some(self.limits.max_image_pixels.saturating_mul(8));
            reader.limits(limits);
            reader
        };
        let Ok((width, height)) = reader().into_dimensions() else {
            return Ok(Err(StoreError::Unreadable));
        };
        let pixels = u64::from(width) * u64::from(height);
        if width > self.limits.max_image_dimension
            || height > self.limits.max_image_dimension
            || pixels > self.limits.max_image_pixels
        {
            return Err(limit("an image has more pixels than allowed"));
        }
        if pixels == 0 {
            return Ok(Err(StoreError::Unreadable));
        }
        self.pixel_budget = self
            .pixel_budget
            .checked_sub(pixels)
            .ok_or_else(|| limit("images have more pixels in total than allowed"))?;

        let decoded = reader().into_decoder().and_then(|mut decoder| {
            let orientation = decoder.orientation().unwrap_or(Orientation::NoTransforms);
            Ok((image::DynamicImage::from_decoder(decoder)?, orientation))
        });
        let Ok((mut picture, orientation)) = decoded else {
            return Ok(Err(StoreError::Unreadable));
        };
        let keep = matches!(format, image::ImageFormat::Png | image::ImageFormat::Jpeg)
            && orientation == Orientation::NoTransforms;
        let (media_type, stored) = if keep {
            (format.to_mime_type(), bytes)
        } else {
            picture.apply_orientation(orientation);
            let mut png = std::io::Cursor::new(Vec::new());
            if picture.write_to(&mut png, image::ImageFormat::Png).is_err() {
                return Ok(Err(StoreError::Unreadable));
            }
            (image::ImageFormat::Png.to_mime_type(), png.into_inner())
        };

        self.total_bytes = self.total_bytes.saturating_add(stored.len());
        if stored.len() > self.limits.max_image_bytes
            || self.total_bytes > self.limits.max_total_image_bytes
        {
            return Err(limit("images are larger in total than allowed"));
        }
        let sha256_hex: String = Sha256::digest(&stored)
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect();
        let (pixel_width, pixel_height) = (picture.width(), picture.height());
        let resource_id = document.add_resource_dedup(ImageResource {
            id: format!("img{}", document.resources.len() + 1),
            sha256_hex,
            media_type: media_type.to_string(),
            bytes: stored,
            pixel_width,
            pixel_height,
        });
        self.seen.insert(
            digest,
            Picture {
                resource_id: resource_id.clone(),
                pixel_width,
                pixel_height,
            },
        );
        Ok(Ok(Picture {
            resource_id,
            pixel_width,
            pixel_height,
        }))
    }
}

fn limit(what: &str) -> crate::error::ConvertError {
    CoreError::SecurityLimitExceeded(format!("HTML document: {what}")).into()
}
