//! One still HEVC photo in a HEIF container. The decoder returns the primary image only,
//! so verify that this is a single photo before handing it the compressed data.
use std::collections::BTreeSet;

use image::{DynamicImage, GrayAlphaImage, GrayImage, RgbImage, RgbaImage, metadata::Orientation};
use udfora_core::{
    CoreError, Diagnostic, DiagnosticCategory, DiagnosticCollector, DiagnosticSeverity,
    SecurityLimits,
};
use zune_heic::HeifDecoder;
use zune_heic::zune_core::{bytestream::ZCursor, colorspace::ColorSpace, options::DecoderOptions};

use super::{PageGeometry, check_pixels, damaged_image, flatten, limit_exceeded, tiff_container};
use crate::error::{ConvertError, Result};

fn invalid() -> ConvertError {
    damaged_image(
        "invalid or incomplete HEIC/HEIF data",
        "geçersiz veya eksik HEIC/HEIF verisi",
    )
}

fn unsupported() -> ConvertError {
    CoreError::UnsupportedFormat("HEIC/HEIF requires one still HEVC photo".into()).into()
}

pub(super) fn decode(
    bytes: &[u8],
    limits: &SecurityLimits,
    diagnostics: &mut DiagnosticCollector,
) -> Result<(PageGeometry, RgbImage)> {
    if bytes.len() > limits.max_image_bytes {
        return Err(limit_exceeded(
            "HEIF image exceeds the input image byte limit".into(),
        ));
    }
    let properties = inspect(bytes, limits)?;
    let options = DecoderOptions::default()
        .hvec_set_use_videotoolbox(false)
        .set_num_threads(1)
        .set_max_width(limits.max_image_dimension as usize)
        .set_max_height(limits.max_image_dimension as usize)
        .set_hevc_max_mdat_size(bytes.len());
    let mut decoder = HeifDecoder::new_with_options(ZCursor::new(bytes), options);
    decoder.decode_headers().map_err(|_| invalid())?;
    let width = u32::try_from(decoder.width().ok_or_else(invalid)?).map_err(|_| invalid())?;
    let height = u32::try_from(decoder.height().ok_or_else(invalid)?).map_err(|_| invalid())?;
    check_pixels(width, height, limits)?;

    // HEIF item transforms have already been applied by zune. Some cameras also
    // write the same rotation in Exif. Never apply it twice.
    let exif = decoder.exif_data().map(Vec::as_slice);
    let density = exif.and_then(tiff_container::exif_density);
    let orientation = if properties.has_transform {
        Orientation::NoTransforms
    } else {
        exif.and_then(Orientation::from_exif_chunk)
            .unwrap_or(Orientation::NoTransforms)
    };
    if properties.nonstandard_color || decoder.icc_data().is_some() {
        diagnostics.push(Diagnostic::new(
            "image.heif_color_conversion",
            DiagnosticSeverity::Warning,
            DiagnosticCategory::Fidelity,
            "pages[0]",
            "The HEIF photo uses a color profile or extra precision. The UDF contains an 8-bit RGB image. Check colors against the original.",
            "HEIF fotoğrafında renk profili veya yüksek renk derinliği var. UDF içindeki görsel 8 bit RGB olarak kaydedildi. Renkleri aslıyla karşılaştırın.",
        ));
    }
    let space = decoder.colorspace().ok_or_else(invalid)?;
    let expected = u64::from(width) * u64::from(height) * (space.num_components() as u64);
    if decoder.output_buffer_size().map(|n| n as u64) != Some(expected) {
        return Err(invalid());
    }
    let pixels = decoder.decode().map_err(|_| invalid())?;
    if pixels.len() as u64 != expected {
        return Err(invalid());
    }
    let mut image = match space {
        ColorSpace::RGB => RgbImage::from_raw(width, height, pixels).map(DynamicImage::ImageRgb8),
        ColorSpace::Luma => {
            GrayImage::from_raw(width, height, pixels).map(DynamicImage::ImageLuma8)
        }
        ColorSpace::RGBA | ColorSpace::LumaA => {
            // Recover straight alpha so the shared white-paper compositor can be used.
            let mut pixels = pixels;
            if decoder.is_alpha_premultiplied() {
                for pixel in pixels.chunks_exact_mut(space.num_components()) {
                    if let Some((&mut a, colors)) = pixel.split_last_mut()
                        && a > 0
                    {
                        for value in colors {
                            *value = ((u16::from(*value) * 255 + u16::from(a) / 2) / u16::from(a))
                                .min(255) as u8;
                        }
                    }
                }
            }
            if space == ColorSpace::RGBA {
                RgbaImage::from_raw(width, height, pixels).map(DynamicImage::ImageRgba8)
            } else {
                GrayAlphaImage::from_raw(width, height, pixels).map(DynamicImage::ImageLumaA8)
            }
        }
        _ => return Err(unsupported()),
    }
    .ok_or_else(invalid)?;
    image.apply_orientation(orientation);
    let geometry = PageGeometry::new((width, height), density, orientation);
    Ok((geometry, flatten(image)))
}

#[derive(Default)]
struct Properties {
    has_transform: bool,
    nonstandard_color: bool,
}

/// BMFF lengths include the header. Each call consumes a complete box, and the caller only
/// enters known containers at fixed depths. No tree or copy of the metadata is needed.
fn next_box<'a>(input: &mut &'a [u8]) -> Result<(&'a [u8], &'a [u8])> {
    let n = number(input, 4)?;
    let kind = take(input, 4)?;
    let payload_size = match n {
        0 => input.len(),
        1 => number(input, 8)?.checked_sub(16).ok_or_else(invalid)?,
        _ => n.checked_sub(8).ok_or_else(invalid)?,
    };
    Ok((kind, take(input, payload_size)?))
}

fn take<'a>(input: &mut &'a [u8], n: usize) -> Result<&'a [u8]> {
    let (slice, rest) = input.split_at_checked(n).ok_or_else(invalid)?;
    *input = rest;
    Ok(slice)
}

fn number(input: &mut &[u8], n: usize) -> Result<usize> {
    if n > 8 {
        return Err(invalid());
    }
    let value = take(input, n)?
        .iter()
        .fold(0u64, |v, b| v << 8 | u64::from(*b));
    usize::try_from(value).map_err(|_| invalid())
}

fn inspect(mut input: &[u8], limits: &SecurityLimits) -> Result<Properties> {
    let size = input.len();
    let mut metadata = None;
    while !input.is_empty() {
        let (kind, data) = next_box(&mut input)?;
        match kind {
            b"moov" | b"moof" => return Err(unsupported()),
            b"meta" if metadata.is_none() => metadata = Some(data),
            b"meta" => return Err(invalid()),
            _ => {}
        }
    }
    let mut meta = metadata.ok_or_else(invalid)?;
    take(&mut meta, 4)?;
    let mut pictures = BTreeSet::new();
    let mut auxiliary = BTreeSet::new();
    let mut primary = None;
    let mut properties = None;
    let mut locations = false;
    while !meta.is_empty() {
        let (kind, mut data) = next_box(&mut meta)?;
        match kind {
            b"pitm" if primary.is_none() => {
                let v = take(&mut data, 4)?[0];
                primary = Some(number(&mut data, if v == 0 { 2 } else { 4 })?);
            }
            b"iinf" if pictures.is_empty() => {
                let v = take(&mut data, 4)?[0];
                let count = number(&mut data, if v == 0 { 2 } else { 4 })?;
                check_count(count, limits)?;
                for _ in 0..count {
                    let (kind, mut entry) = next_box(&mut data)?;
                    if kind != b"infe" {
                        return Err(invalid());
                    }
                    let version = take(&mut entry, 4)?[0];
                    let id = number(
                        &mut entry,
                        match version {
                            2 => 2,
                            3 => 4,
                            _ => return Err(unsupported()),
                        },
                    )?;
                    if number(&mut entry, 2)? != 0 {
                        return Err(unsupported());
                    }
                    match take(&mut entry, 4)? {
                        b"hvc1" | b"grid" if pictures.insert(id) => {}
                        b"Exif" | b"mime" | b"uri " => {}
                        _ => return Err(unsupported()),
                    }
                }
                if !data.is_empty() {
                    return Err(invalid());
                }
            }
            b"iref" => {
                let version = take(&mut data, 4)?[0];
                let width = if version == 0 { 2 } else { 4 };
                while !data.is_empty() {
                    let (ty, mut reference) = next_box(&mut data)?;
                    let from = number(&mut reference, width)?;
                    let count = number(&mut reference, 2)?;
                    check_count(count, limits)?;
                    if matches!(ty, b"thmb" | b"auxl") {
                        auxiliary.insert(from);
                    }
                    for _ in 0..count {
                        let to = number(&mut reference, width)?;
                        if ty == b"dimg" {
                            auxiliary.insert(to);
                        }
                    }
                    check_count(auxiliary.len(), limits)?;
                }
            }
            b"iloc" if !locations => {
                check_locations(data, size, limits)?;
                locations = true;
            }
            b"iprp" if properties.is_none() => properties = Some(read_properties(data, limits)?),
            b"iloc" | b"iinf" | b"pitm" | b"iprp" => return Err(invalid()),
            _ => {}
        }
    }
    let primary = primary.ok_or_else(invalid)?;
    if !locations || !pictures.contains(&primary) {
        return Err(invalid());
    }
    // A tile, thumbnail or alpha plane is part of a photo. Other photos must not vanish.
    if pictures.difference(&auxiliary).copied().ne([primary]) {
        return Err(unsupported());
    }
    properties.ok_or_else(invalid)
}

fn check_count(n: usize, limits: &SecurityLimits) -> Result<()> {
    if n > limits.max_archive_entries {
        return Err(limit_exceeded(
            "HEIF item count exceeds the container limit".into(),
        ));
    }
    Ok(())
}

/// Check declared image and Exif extents against the real input before decoder allocation.
fn check_locations(mut data: &[u8], size: usize, limits: &SecurityLimits) -> Result<()> {
    let version = take(&mut data, 4)?[0];
    if version > 2 {
        return Err(unsupported());
    }
    let widths = take(&mut data, 2)?;
    let (offset, length) = ((widths[0] >> 4) as usize, (widths[0] & 15) as usize);
    let base_width = (widths[1] >> 4) as usize;
    let index = if version == 0 {
        0
    } else {
        (widths[1] & 15) as usize
    };
    let id_width = if version < 2 { 2 } else { 4 };
    let count = number(&mut data, id_width)?;
    check_count(count, limits)?;
    let mut total = 0usize;
    for _ in 0..count {
        take(&mut data, id_width)?;
        if version != 0 && number(&mut data, 2)? > 1 {
            return Err(unsupported());
        }
        if number(&mut data, 2)? != 0 {
            return Err(unsupported());
        }
        let base = number(&mut data, base_width)?;
        let extents = number(&mut data, 2)?;
        check_count(extents, limits)?;
        for _ in 0..extents {
            take(&mut data, index)?;
            let start = number(&mut data, offset)?;
            let len = number(&mut data, length)?;
            if base.saturating_add(start).saturating_add(len) > size {
                return Err(invalid());
            }
            total = total.saturating_add(len);
            if total > limits.max_image_bytes {
                return Err(limit_exceeded(
                    "HEIF image data exceeds the image byte limit".into(),
                ));
            }
        }
    }
    if !data.is_empty() {
        return Err(invalid());
    }
    Ok(())
}

fn read_properties(mut data: &[u8], limits: &SecurityLimits) -> Result<Properties> {
    let mut properties = Properties::default();
    let mut dimensions = false;
    while !data.is_empty() {
        let (kind, mut items) = next_box(&mut data)?;
        if kind != b"ipco" {
            continue;
        }
        while !items.is_empty() {
            let (kind, mut item) = next_box(&mut items)?;
            match kind {
                b"ispe" => {
                    take(&mut item, 4)?;
                    let (w, h) = (number(&mut item, 4)? as u32, number(&mut item, 4)? as u32);
                    check_pixels(w, h, limits)?;
                    dimensions = true;
                }
                b"irot" | b"imir" => properties.has_transform = true,
                b"hvcC" => {
                    let header = take(&mut item, 19)?;
                    properties.nonstandard_color |= header[17] & 7 != 0 || header[18] & 7 != 0;
                }
                b"colr" if item.starts_with(b"nclx") => {
                    take(&mut item, 4)?;
                    let primaries = number(&mut item, 2)?;
                    let transfer = number(&mut item, 2)?;
                    properties.nonstandard_color |=
                        !matches!(primaries, 1 | 2 | 6) || !matches!(transfer, 1 | 2 | 6 | 13);
                }
                _ => {}
            }
        }
    }
    if !dimensions {
        return Err(invalid());
    }
    Ok(properties)
}
