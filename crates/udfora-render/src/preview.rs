//! Bounded on-screen page previews. Nothing here depends on a UI toolkit: callers receive plain
//! RGBA8 pixels that were decoded under [`SecurityLimits`].

use hayro::hayro_interpret::InterpreterSettings;
use hayro::hayro_syntax::Pdf;
use hayro::vello_cpu::color::palette::css::WHITE;
use hayro::{PixmapSettings, RenderCache, RenderSettings, render};
use image::ImageDecoder;
use image::metadata::Orientation;
use udfora_core::{Locale, SecurityLimits};

use crate::{RenderError, Result};

/// Longest pixel edge of a normal preview page. It is also the largest texture tile handed out.
pub const PREVIEW_MAX_PX: u32 = 1500;
/// Longest pixel edge of a page rendered for reading at high zoom. Always split into tiles.
pub const PREVIEW_DETAIL_MAX_PX: u32 = 3000;

const PREVIEW_MIN_PX: u32 = 240;
/// Tiles share this many pixels with their right and lower neighbour so that scaled tiles never
/// show a gap between them.
const TILE_OVERLAP_PX: u32 = 2;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PreviewEngine {
    HayroPdf,
    RasterDecode,
    LibreOfficeOffline,
    UdfEmbeddedPageImage,
    UdforaUdfApproxLayout,
}

impl PreviewEngine {
    pub fn label(self, locale: Locale) -> &'static str {
        match (self, locale) {
            (Self::HayroPdf, Locale::Tr) => "Hayro PDF motoru (resmi UYAP Editör değil)",
            (Self::HayroPdf, Locale::En) => "Hayro PDF engine (not the official UYAP Editor)",
            (Self::RasterDecode, Locale::Tr) => "Yerel görsel çözücü (resmi UYAP Editör değil)",
            (Self::RasterDecode, Locale::En) => {
                "Local image decoder (not the official UYAP Editor)"
            }
            (Self::LibreOfficeOffline, Locale::Tr) => {
                "Yerel LibreOffice ve Hayro (resmi UYAP Editör değil)"
            }
            (Self::LibreOfficeOffline, Locale::En) => {
                "Local LibreOffice and Hayro (not the official UYAP Editor)"
            }
            (Self::UdfEmbeddedPageImage, Locale::Tr) => {
                "UDF içindeki sayfa görseli (resmi UYAP Editör değil)"
            }
            (Self::UdfEmbeddedPageImage, Locale::En) => {
                "Page image stored in the UDF (not the official UYAP Editor)"
            }
            (Self::UdforaUdfApproxLayout, Locale::Tr) => {
                "Udfora yaklaşık sayfa düzeni (resmi UYAP Editör değil)"
            }
            (Self::UdforaUdfApproxLayout, Locale::En) => {
                "Udfora approximate page layout (not the official UYAP Editor)"
            }
        }
    }
}

#[derive(Debug, Clone)]
pub struct PreviewPage {
    pub page_index: usize,
    pub total_pages: usize,
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
    pub engine: PreviewEngine,
}

/// One rectangular part of a [`PreviewPage`], positioned in page pixels.
#[derive(Debug, Clone)]
pub struct PreviewTile {
    pub x: u32,
    pub y: u32,
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

impl PreviewPage {
    /// Splits the page into tiles whose edges never exceed [`PREVIEW_MAX_PX`]. A page that already
    /// fits is moved, not copied.
    pub fn into_tiles(self) -> Vec<PreviewTile> {
        if self.width <= PREVIEW_MAX_PX && self.height <= PREVIEW_MAX_PX {
            return vec![PreviewTile {
                x: 0,
                y: 0,
                width: self.width,
                height: self.height,
                rgba: self.rgba,
            }];
        }
        let step = PREVIEW_MAX_PX - TILE_OVERLAP_PX;
        let stride = self.width as usize * 4;
        let mut tiles = Vec::new();
        let mut y = 0;
        loop {
            let tile_h = PREVIEW_MAX_PX.min(self.height - y);
            let mut x = 0;
            loop {
                let tile_w = PREVIEW_MAX_PX.min(self.width - x);
                let mut rgba = Vec::with_capacity(tile_w as usize * tile_h as usize * 4);
                for row in y..y + tile_h {
                    let start = row as usize * stride + x as usize * 4;
                    rgba.extend_from_slice(&self.rgba[start..start + tile_w as usize * 4]);
                }
                tiles.push(PreviewTile {
                    x,
                    y,
                    width: tile_w,
                    height: tile_h,
                    rgba,
                });
                if x + tile_w >= self.width {
                    break;
                }
                x += step;
            }
            if y + tile_h >= self.height {
                break;
            }
            y += step;
        }
        tiles
    }
}

/// A PDF that stays parsed while the user turns pages.
pub struct PdfPreview {
    pdf: Pdf,
    engine: PreviewEngine,
}

impl std::fmt::Debug for PdfPreview {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PdfPreview")
            .field("pages", &self.page_count())
            .field("engine", &self.engine)
            .finish()
    }
}

impl PdfPreview {
    /// `engine` names who produced the PDF: [`PreviewEngine::HayroPdf`] for a source PDF,
    /// [`PreviewEngine::LibreOfficeOffline`] for pages exported by a local LibreOffice.
    pub fn open(bytes: Vec<u8>, engine: PreviewEngine, limits: &SecurityLimits) -> Result<Self> {
        if bytes.len() as u64 > limits.max_compressed_bytes {
            return Err(RenderError::LimitExceeded(
                "PDF size exceeds configured limit".to_string(),
            ));
        }
        let pdf = std::panic::catch_unwind(move || Pdf::new(bytes))
            .map_err(|_| RenderError::InvalidPdf("PDF parser panicked".to_string()))?
            .map_err(|e| RenderError::InvalidPdf(format!("{e:?}")))?;
        let pages = pdf.pages().len();
        if pages > limits.max_pdf_pages {
            return Err(RenderError::LimitExceeded(format!(
                "PDF page count {pages} exceeds configured limit {}",
                limits.max_pdf_pages
            )));
        }
        Ok(Self { pdf, engine })
    }

    pub fn page_count(&self) -> usize {
        self.pdf.pages().len()
    }

    pub fn engine(&self) -> PreviewEngine {
        self.engine
    }

    /// Displayed page size in points, after the page's own rotation. `None` for a missing page or
    /// a page whose box is empty or not finite.
    pub fn page_size_pt(&self, page_index: usize) -> Option<(f32, f32)> {
        let (w, h) = self.pdf.pages().get(page_index)?.render_dimensions();
        (w.is_finite() && h.is_finite() && w > 0.0 && h > 0.0).then_some((w, h))
    }

    /// Renders one page so that its longest edge is close to `max_px`
    /// (clamped to [`PREVIEW_DETAIL_MAX_PX`]).
    pub fn render_page(&self, page_index: usize, max_px: u32) -> Result<PreviewPage> {
        let total_pages = self.page_count();
        let page = self.pdf.pages().get(page_index).ok_or_else(|| {
            RenderError::InvalidPdf(format!(
                "page index {page_index} out of range (total pages: {total_pages})"
            ))
        })?;
        let (w_pt, h_pt) = self
            .page_size_pt(page_index)
            .ok_or_else(|| RenderError::InvalidPdf("invalid page dimensions".to_string()))?;

        let target = max_px.clamp(PREVIEW_MIN_PX, PREVIEW_DETAIL_MAX_PX) as f32;
        let scale = target / w_pt.max(h_pt);
        if w_pt * scale < 1.0 || h_pt * scale < 1.0 {
            return Err(RenderError::InvalidPdf(
                "page is too narrow to draw".to_string(),
            ));
        }

        let cache = RenderCache::new();
        let pixmap = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            render(
                page,
                &cache,
                &InterpreterSettings::default(),
                &RenderSettings::default(),
                &PixmapSettings {
                    x_scale: scale,
                    y_scale: scale,
                    bg_color: WHITE,
                },
            )
        }))
        .map_err(|_| RenderError::InvalidPdf("PDF renderer panicked during preview".to_string()))?;

        let width = u32::from(pixmap.width());
        let height = u32::from(pixmap.height());
        let mut rgba = Vec::with_capacity(width as usize * height as usize * 4);
        for px in pixmap.data() {
            rgba.extend_from_slice(&[px.r, px.g, px.b, px.a]);
        }
        Ok(PreviewPage {
            page_index,
            total_pages,
            width,
            height,
            rgba,
            engine: self.engine,
        })
    }
}

/// Renders a single PDF page directly to RGBA8 pixels without an intermediate PNG. Parses the
/// whole file every time; use [`PdfPreview`] when more than one page is needed.
pub fn render_pdf_page_rgba(
    pdf_bytes: &[u8],
    page_index: usize,
    max_height_px: u32,
    limits: &SecurityLimits,
) -> Result<PreviewPage> {
    PdfPreview::open(pdf_bytes.to_vec(), PreviewEngine::HayroPdf, limits)?
        .render_page(page_index, max_height_px.min(PREVIEW_MAX_PX))
}

fn image_error(error: image::ImageError) -> RenderError {
    match error {
        image::ImageError::Limits(e) => RenderError::LimitExceeded(format!("preview image: {e}")),
        e => RenderError::CompareFailed(format!("preview decode failed: {e}")),
    }
}

/// Opens an image under strict [`SecurityLimits`] and reads how it has to be turned for display.
fn open_image<'a>(
    raw_bytes: &'a [u8],
    engine: PreviewEngine,
    limits: &SecurityLimits,
) -> Result<(impl ImageDecoder + 'a, Orientation)> {
    if raw_bytes.len() > limits.max_image_bytes {
        return Err(RenderError::LimitExceeded(
            "preview image exceeds single-image limit".to_string(),
        ));
    }
    let max_alloc = (limits.max_image_pixels.saturating_mul(4)).min(512 * 1024 * 1024);
    let mut img_limits = image::Limits::default();
    img_limits.max_image_width = Some(limits.max_image_dimension);
    img_limits.max_image_height = Some(limits.max_image_dimension);
    img_limits.max_alloc = Some(max_alloc);

    let format = image::guess_format(raw_bytes).map_err(image_error)?;
    let mut reader = image::ImageReader::with_format(std::io::Cursor::new(raw_bytes), format);
    reader.limits(img_limits);
    let mut decoder = reader.into_decoder().map_err(image_error)?;
    let (w, h) = decoder.dimensions();
    if u64::from(w) * u64::from(h) > limits.max_image_pixels || decoder.total_bytes() > max_alloc {
        return Err(RenderError::LimitExceeded(format!(
            "preview image has too many pixels ({w}x{h})"
        )));
    }
    let orientation = if engine == PreviewEngine::RasterDecode {
        decoder.orientation().unwrap_or(Orientation::NoTransforms)
    } else {
        Orientation::NoTransforms
    };
    Ok((decoder, orientation))
}

/// Pixel size of an image as [`decode_preview_image_rgba`] would show it at full resolution.
pub fn preview_image_size(
    raw_bytes: &[u8],
    engine: PreviewEngine,
    limits: &SecurityLimits,
) -> Result<(u32, u32)> {
    let (decoder, orientation) = open_image(raw_bytes, engine, limits)?;
    let (w, h) = decoder.dimensions();
    Ok(match orientation {
        Orientation::Rotate90
        | Orientation::Rotate270
        | Orientation::Rotate90FlipH
        | Orientation::Rotate270FlipH => (h, w),
        _ => (w, h),
    })
}

/// Decodes a PNG, JPEG, GIF, BMP or WebP image under strict [`SecurityLimits`] and scales it down
/// until its longest edge is at most `max_px` (clamped to [`PREVIEW_DETAIL_MAX_PX`]).
///
/// A source photo ([`PreviewEngine::RasterDecode`]) is shown upright according to its EXIF
/// orientation, as image viewers do. Images stored in a UDF are shown as stored.
pub fn decode_preview_image_rgba(
    raw_bytes: &[u8],
    page_index: usize,
    total_pages: usize,
    max_px: u32,
    engine: PreviewEngine,
    limits: &SecurityLimits,
) -> Result<PreviewPage> {
    let (decoder, orientation) = open_image(raw_bytes, engine, limits)?;
    let mut decoded = image::DynamicImage::from_decoder(decoder).map_err(image_error)?;
    let cap = max_px.clamp(PREVIEW_MIN_PX, PREVIEW_DETAIL_MAX_PX);
    if decoded.width() > cap || decoded.height() > cap {
        decoded = decoded.resize(cap, cap, image::imageops::FilterType::Triangle);
    }
    decoded.apply_orientation(orientation);
    let rgba_img = decoded.into_rgba8();
    let (width, height) = rgba_img.dimensions();
    Ok(PreviewPage {
        page_index,
        total_pages,
        width,
        height,
        rgba: rgba_img.into_raw(),
        engine,
    })
}

/// Borrowed RGBA8 pixels of a page image.
#[derive(Debug, Clone, Copy)]
pub struct PagePixels<'a> {
    pub width: u32,
    pub height: u32,
    pub rgba: &'a [u8],
}

/// A differing area in page-relative coordinates (`0.0..=1.0` on both axes).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DifferenceRegion {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
}

#[derive(Debug, Clone, PartialEq)]
pub enum PageComparison {
    /// The two pages do not have the same proportions, so their pixels cannot be matched.
    ShapeDiffers,
    Compared {
        /// Share of the page area that differs visibly (`0.0..=1.0`).
        changed_ratio: f64,
        /// Differing areas, largest first, at most [`MAX_DIFFERENCE_REGIONS`].
        regions: Vec<DifferenceRegion>,
    },
}

pub const MAX_DIFFERENCE_REGIONS: usize = 24;

const COMPARE_CELL_PX: usize = 10;
const COMPARE_WIDTH_PX: usize = 60 * COMPARE_CELL_PX;
/// Mean luminance difference (of 255) from which a cell counts as different.
const COMPARE_CELL_THRESHOLD: f32 = 18.0;

/// Compares two images of the same page that may have different resolutions. Both are reduced to a
/// common small size first, so anti-aliasing is ignored while missing words, lines and stamps are
/// found. This says nothing about how the official UYAP Editor draws the page.
pub fn compare_page_pixels(a: PagePixels<'_>, b: PagePixels<'_>) -> PageComparison {
    let ratio = |p: PagePixels<'_>| f64::from(p.width) / f64::from(p.height.max(1));
    let usable = |p: PagePixels<'_>| {
        p.width > 0 && p.height > 0 && p.rgba.len() == p.width as usize * p.height as usize * 4
    };
    if !usable(a) || !usable(b) || (ratio(a) / ratio(b) - 1.0).abs() > 0.02 {
        return PageComparison::ShapeDiffers;
    }

    let rows = ((COMPARE_WIDTH_PX as f64 / ratio(a) / COMPARE_CELL_PX as f64).round() as usize)
        .clamp(1, 600);
    let cols = COMPARE_WIDTH_PX / COMPARE_CELL_PX;
    let (w, h) = (COMPARE_WIDTH_PX, rows * COMPARE_CELL_PX);
    let la = soften(&shrink_luminance(a, w, h), w, h);
    let lb = soften(&shrink_luminance(b, w, h), w, h);

    let changed: Vec<bool> = (0..cols * rows)
        .map(|index| {
            let corner = (
                index % cols * COMPARE_CELL_PX,
                index / cols * COMPARE_CELL_PX,
            );
            cell_difference(&la, &lb, w, h, corner) > COMPARE_CELL_THRESHOLD
        })
        .collect();

    let changed_cells = changed.iter().filter(|c| **c).count();
    PageComparison::Compared {
        changed_ratio: changed_cells as f64 / changed.len() as f64,
        regions: connected_regions(changed, cols, rows),
    }
}

/// Mean luminance difference of one cell for the best alignment within one pixel. Two renderers
/// never put glyphs on exactly the same fraction of a pixel.
fn cell_difference(a: &[f32], b: &[f32], w: usize, h: usize, (x0, y0): (usize, usize)) -> f32 {
    let mut best = f32::MAX;
    for dy in 0..3 {
        for dx in 0..3 {
            let mut sum = 0.0;
            for y in y0..y0 + COMPARE_CELL_PX {
                let other_row = (y + dy).saturating_sub(1).min(h - 1) * w;
                for x in x0..x0 + COMPARE_CELL_PX {
                    let other = other_row + (x + dx).saturating_sub(1).min(w - 1);
                    sum += (a[y * w + x] - b[other]).abs();
                }
            }
            best = best.min(sum);
        }
    }
    best / (COMPARE_CELL_PX * COMPARE_CELL_PX) as f32
}

/// Averages every sample with its neighbours. A hairline that lands half a pixel further in the
/// other image would otherwise count as a difference.
fn soften(samples: &[f32], w: usize, h: usize) -> Vec<f32> {
    let mut out = Vec::with_capacity(samples.len());
    for y in 0..h {
        let rows = y.saturating_sub(1)..(y + 2).min(h);
        for x in 0..w {
            let columns = x.saturating_sub(1)..(x + 2).min(w);
            let count = rows.len() * columns.len();
            let sum: f32 = rows
                .clone()
                .flat_map(|row| &samples[row * w + columns.start..row * w + columns.end])
                .sum();
            out.push(sum / count as f32);
        }
    }
    out
}

/// Area-averages the image to `w` x `h` luminance samples, on a white background.
fn shrink_luminance(p: PagePixels<'_>, w: usize, h: usize) -> Vec<f32> {
    let (sw, sh) = (p.width as usize, p.height as usize);
    let span = |i: usize, n: usize, source: usize| {
        let start = (i * source / n).min(source - 1);
        (start, ((i + 1) * source / n).clamp(start + 1, source))
    };
    let mut out = Vec::with_capacity(w * h);
    for y in 0..h {
        let (y0, y1) = span(y, h, sh);
        for x in 0..w {
            let (x0, x1) = span(x, w, sw);
            let mut sum = 0.0f32;
            for sy in y0..y1 {
                let start = (sy * sw + x0) * 4;
                for px in p.rgba[start..start + (x1 - x0) * 4].as_chunks::<4>().0 {
                    let alpha = f32::from(px[3]) / 255.0;
                    let luma = 0.299 * f32::from(px[0])
                        + 0.587 * f32::from(px[1])
                        + 0.114 * f32::from(px[2]);
                    sum += luma * alpha + 255.0 * (1.0 - alpha);
                }
            }
            out.push(sum / ((y1 - y0) * (x1 - x0)) as f32);
        }
    }
    out
}

/// Groups neighbouring changed cells (diagonals included) into bounding boxes.
fn connected_regions(mut changed: Vec<bool>, cols: usize, rows: usize) -> Vec<DifferenceRegion> {
    let mut boxes: Vec<(usize, usize, usize, usize)> = Vec::new();
    let mut stack = Vec::new();
    for start in 0..changed.len() {
        if !changed[start] {
            continue;
        }
        changed[start] = false;
        stack.push(start);
        let (mut x0, mut y0, mut x1, mut y1) = (cols, rows, 0, 0);
        while let Some(index) = stack.pop() {
            let (x, y) = (index % cols, index / cols);
            (x0, y0, x1, y1) = (x0.min(x), y0.min(y), x1.max(x), y1.max(y));
            for ny in y.saturating_sub(1)..=(y + 1).min(rows - 1) {
                for nx in x.saturating_sub(1)..=(x + 1).min(cols - 1) {
                    let neighbour = ny * cols + nx;
                    if changed[neighbour] {
                        changed[neighbour] = false;
                        stack.push(neighbour);
                    }
                }
            }
        }
        boxes.push((x0, y0, x1 + 1, y1 + 1));
    }
    boxes.sort_by_key(|(x0, y0, x1, y1)| std::cmp::Reverse((x1 - x0) * (y1 - y0)));
    boxes.truncate(MAX_DIFFERENCE_REGIONS);
    boxes
        .into_iter()
        .map(|(x0, y0, x1, y1)| DifferenceRegion {
            x: x0 as f32 / cols as f32,
            y: y0 as f32 / rows as f32,
            width: (x1 - x0) as f32 / cols as f32,
            height: (y1 - y0) as f32 / rows as f32,
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    /// A PDF whose pages are `sizes`, each with a black square in the lower left corner.
    fn pdf_with_pages(sizes: &[(u32, u32)]) -> Vec<u8> {
        let mut objects = vec!["<< /Type /Catalog /Pages 2 0 R >>".to_string()];
        let kids: Vec<String> = (0..sizes.len())
            .map(|i| format!("{} 0 R", 3 + i * 2))
            .collect();
        objects.push(format!(
            "<< /Type /Pages /Kids [{}] /Count {} >>",
            kids.join(" "),
            sizes.len()
        ));
        for (i, (w, h)) in sizes.iter().enumerate() {
            objects.push(format!(
                "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 {w} {h}] /Contents {} 0 R >>",
                4 + i * 2
            ));
            let content = "0 0 0 rg 0 0 72 72 re f";
            objects.push(format!(
                "<< /Length {} >>\nstream\n{content}\nendstream",
                content.len()
            ));
        }
        let mut out = b"%PDF-1.4\n".to_vec();
        let mut offsets = Vec::new();
        for (i, body) in objects.iter().enumerate() {
            offsets.push(out.len());
            out.extend_from_slice(format!("{} 0 obj\n{body}\nendobj\n", i + 1).as_bytes());
        }
        let xref = out.len();
        out.extend_from_slice(
            format!("xref\n0 {}\n0000000000 65535 f \n", objects.len() + 1).as_bytes(),
        );
        for offset in offsets {
            out.extend_from_slice(format!("{offset:010} 00000 n \n").as_bytes());
        }
        out.extend_from_slice(
            format!(
                "trailer << /Size {} /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n",
                objects.len() + 1
            )
            .as_bytes(),
        );
        out
    }

    fn solid(w: u32, h: u32, value: u8) -> Vec<u8> {
        [value, value, value, 255].repeat(w as usize * h as usize)
    }

    fn fill(pixels: &mut [u8], w: u32, x: std::ops::Range<u32>, y: std::ops::Range<u32>) {
        for row in y {
            for col in x.clone() {
                let i = (row as usize * w as usize + col as usize) * 4;
                pixels[i..i + 3].fill(0);
            }
        }
    }

    fn pixels(w: u32, h: u32, rgba: &[u8]) -> PagePixels<'_> {
        PagePixels {
            width: w,
            height: h,
            rgba,
        }
    }

    #[test]
    fn pdf_pages_keep_their_own_size_and_stay_within_the_requested_pixels() {
        let limits = SecurityLimits::default();
        let pdf = PdfPreview::open(
            pdf_with_pages(&[(600, 800), (800, 600)]),
            PreviewEngine::HayroPdf,
            &limits,
        )
        .unwrap();
        assert_eq!(pdf.page_count(), 2);
        assert_eq!(pdf.page_size_pt(1), Some((800.0, 600.0)));
        assert_eq!(pdf.page_size_pt(2), None);

        let first = pdf.render_page(0, 1200).unwrap();
        assert_eq!((first.width, first.height), (900, 1200));
        // The square sits at the bottom left, so the page is upright and its background is white.
        let at = |x: u32, y: u32| first.rgba[((y * first.width + x) * 4) as usize];
        assert_eq!(at(20, 1180), 0);
        assert_eq!(at(20, 20), 255);

        let landscape = pdf.render_page(1, 1200).unwrap();
        assert_eq!((landscape.width, landscape.height), (1200, 900));
        assert!(pdf.render_page(2, 1200).is_err());
    }

    #[test]
    fn hostile_pdf_page_sizes_never_exceed_the_pixel_ceiling() {
        let limits = SecurityLimits::default();
        let pdf = PdfPreview::open(
            pdf_with_pages(&[(2_000_000, 1_000_000), (900_000, 1)]),
            PreviewEngine::HayroPdf,
            &limits,
        )
        .unwrap();
        let huge = pdf.render_page(0, u32::MAX).unwrap();
        assert!(huge.width <= PREVIEW_DETAIL_MAX_PX + 1 && huge.height <= PREVIEW_DETAIL_MAX_PX);
        assert!(pdf.render_page(1, 1500).is_err());
    }

    #[test]
    fn broken_or_oversized_pdfs_are_refused_before_any_page_is_drawn() {
        let limits = SecurityLimits::default();
        let bytes = pdf_with_pages(&[(600, 800), (600, 800), (600, 800)]);
        assert!(render_pdf_page_rgba(b"not a pdf at all", 0, 800, &limits).is_err());

        let two_pages = SecurityLimits {
            max_pdf_pages: 2,
            ..SecurityLimits::default()
        };
        let err = PdfPreview::open(bytes.clone(), PreviewEngine::HayroPdf, &two_pages).unwrap_err();
        assert!(matches!(err, RenderError::LimitExceeded(_)));

        let small = SecurityLimits {
            max_compressed_bytes: 64,
            ..SecurityLimits::default()
        };
        let err = render_pdf_page_rgba(&bytes, 0, 800, &small).unwrap_err();
        assert!(matches!(err, RenderError::LimitExceeded(_)));

        let page = render_pdf_page_rgba(&bytes, 2, u32::MAX, &limits).unwrap();
        assert_eq!(page.total_pages, 3);
        assert_eq!(page.height, PREVIEW_MAX_PX);
    }

    #[test]
    fn tiles_cover_the_page_exactly_and_never_exceed_the_texture_size() {
        let (w, h) = (2121u32, 3000u32);
        let rgba: Vec<u8> = (0..w * h).flat_map(|i| i.to_le_bytes()).collect();
        let page = PreviewPage {
            page_index: 0,
            total_pages: 1,
            width: w,
            height: h,
            rgba: rgba.clone(),
            engine: PreviewEngine::HayroPdf,
        };
        let mut rebuilt = vec![0u8; rgba.len()];
        let tiles = page.into_tiles();
        assert_eq!(tiles.len(), 6);
        for tile in &tiles {
            assert!(tile.width <= PREVIEW_MAX_PX && tile.height <= PREVIEW_MAX_PX);
            for row in 0..tile.height {
                let from = (row * tile.width * 4) as usize;
                let to = (((tile.y + row) * w + tile.x) * 4) as usize;
                let len = (tile.width * 4) as usize;
                rebuilt[to..to + len].copy_from_slice(&tile.rgba[from..from + len]);
            }
        }
        assert!(rebuilt == rgba, "tiles must reproduce every page pixel");
    }

    #[test]
    fn preview_images_are_scaled_down_and_bounded_by_pixel_limits() {
        let img = image::RgbImage::from_pixel(1000, 500, image::Rgb([10, 200, 30]));
        let mut png = Cursor::new(Vec::new());
        img.write_to(&mut png, image::ImageFormat::Png).unwrap();
        let png = png.into_inner();
        let limits = SecurityLimits::default();

        let page = decode_preview_image_rgba(&png, 0, 1, 400, PreviewEngine::RasterDecode, &limits)
            .unwrap();
        assert_eq!((page.width, page.height), (400, 200));
        assert_eq!(
            preview_image_size(&png, PreviewEngine::RasterDecode, &limits).unwrap(),
            (1000, 500)
        );
        assert_eq!(&page.rgba[..4], &[10, 200, 30, 255]);

        let strict = SecurityLimits {
            max_image_pixels: 400_000,
            ..SecurityLimits::default()
        };
        let err = decode_preview_image_rgba(&png, 0, 1, 400, PreviewEngine::RasterDecode, &strict)
            .unwrap_err();
        assert!(matches!(err, RenderError::LimitExceeded(_)));

        let truncated = &png[..png.len() / 2];
        assert!(
            decode_preview_image_rgba(truncated, 0, 1, 400, PreviewEngine::RasterDecode, &limits)
                .is_err()
        );
    }

    /// Inserts an EXIF block with one orientation tag right after the JPEG start marker.
    fn jpeg_with_orientation(w: u32, h: u32, orientation: u8) -> Vec<u8> {
        let img = image::RgbImage::from_fn(w, h, |x, _| {
            image::Rgb(if x < w / 2 { [0; 3] } else { [255; 3] })
        });
        let mut jpeg = Cursor::new(Vec::new());
        img.write_to(&mut jpeg, image::ImageFormat::Jpeg).unwrap();
        let jpeg = jpeg.into_inner();
        let mut exif = b"Exif\0\0MM\0*\0\0\0\x08\0\x01\x01\x12\0\x03\0\0\0\x01".to_vec();
        exif.extend_from_slice(&[0, orientation, 0, 0, 0, 0, 0, 0]);
        let mut out = vec![0xFF, 0xD8, 0xFF, 0xE1];
        out.extend_from_slice(&(exif.len() as u16 + 2).to_be_bytes());
        out.extend_from_slice(&exif);
        out.extend_from_slice(&jpeg[2..]);
        out
    }

    #[test]
    fn rotated_photos_are_shown_upright_but_stored_udf_images_are_not_turned() {
        let limits = SecurityLimits::default();
        let jpeg = jpeg_with_orientation(400, 300, 6);
        let decode =
            |engine| decode_preview_image_rgba(&jpeg, 0, 1, 1500, engine, &limits).unwrap();

        let source = decode(PreviewEngine::RasterDecode);
        assert_eq!((source.width, source.height), (300, 400));
        assert_eq!(
            preview_image_size(&jpeg, PreviewEngine::RasterDecode, &limits).unwrap(),
            (300, 400)
        );
        // Orientation 6 turns the picture clockwise, so its dark left half ends up on top.
        assert!(source.rgba[0] < 30);
        assert!(source.rgba[source.rgba.len() - 4] > 220);

        let stored = decode(PreviewEngine::UdfEmbeddedPageImage);
        assert_eq!((stored.width, stored.height), (400, 300));
    }

    #[test]
    fn comparison_ignores_resolution_but_finds_a_missing_word() {
        let (w, h) = (900u32, 1200u32);
        let mut full = solid(w, h, 255);
        fill(&mut full, w, 90..810, 150..160);
        fill(&mut full, w, 90..200, 600..618);
        let mut half = solid(w / 2, h / 2, 255);
        fill(&mut half, w / 2, 45..405, 75..80);
        fill(&mut half, w / 2, 45..100, 300..309);

        let same = compare_page_pixels(pixels(w, h, &full), pixels(w / 2, h / 2, &half));
        assert_eq!(
            same,
            PageComparison::Compared {
                changed_ratio: 0.0,
                regions: Vec::new()
            }
        );

        let mut missing = solid(w, h, 255);
        fill(&mut missing, w, 90..810, 150..160);
        let PageComparison::Compared {
            changed_ratio,
            regions,
        } = compare_page_pixels(pixels(w, h, &full), pixels(w, h, &missing))
        else {
            panic!("pages have the same shape");
        };
        assert!(changed_ratio > 0.0 && changed_ratio < 0.02);
        assert_eq!(regions.len(), 1);
        assert!(regions[0].y > 0.48 && regions[0].y < 0.51);
        assert!(regions[0].x < 0.11 && regions[0].x + regions[0].width > 0.21);
    }

    #[test]
    fn comparison_refuses_pages_with_different_proportions() {
        let portrait = solid(600, 800, 255);
        let landscape = solid(800, 600, 255);
        assert_eq!(
            compare_page_pixels(pixels(600, 800, &portrait), pixels(800, 600, &landscape)),
            PageComparison::ShapeDiffers
        );
        assert_eq!(
            compare_page_pixels(pixels(600, 800, &portrait), pixels(600, 800, &[])),
            PageComparison::ShapeDiffers
        );
    }

    #[test]
    fn every_engine_label_says_it_is_not_the_official_editor() {
        for engine in [
            PreviewEngine::HayroPdf,
            PreviewEngine::RasterDecode,
            PreviewEngine::LibreOfficeOffline,
            PreviewEngine::UdfEmbeddedPageImage,
            PreviewEngine::UdforaUdfApproxLayout,
        ] {
            assert!(engine.label(Locale::Tr).contains("resmi UYAP Editör değil"));
            assert!(
                engine
                    .label(Locale::En)
                    .contains("not the official UYAP Editor")
            );
        }
    }
}
