use hayro::hayro_interpret::InterpreterSettings;
use hayro::hayro_syntax::Pdf;
use hayro::vello_cpu::color::palette::css::WHITE;
use hayro::{PixmapSettings, RenderCache, RenderSettings, render};
use thiserror::Error;
use udfora_core::SecurityLimits;

mod compact;
mod palette;
mod preview;

pub use compact::{PageBand, VisualPage, VisualPages};
pub use preview::{
    DifferenceRegion, MAX_DIFFERENCE_REGIONS, PREVIEW_DETAIL_MAX_PX, PREVIEW_MAX_PX,
    PageComparison, PagePixels, PdfPreview, PreviewEngine, PreviewPage, PreviewTile,
    compare_page_pixels, decode_preview_image_rgba, preview_image_size, render_pdf_page_rgba,
};

#[derive(Debug, Error)]
pub enum RenderError {
    #[error("rendering cancelled")]
    Cancelled,
    #[error("failed to parse PDF for rendering: {0}")]
    InvalidPdf(String),

    #[error("security limit exceeded during rendering: {0}")]
    LimitExceeded(String),

    #[error("failed to encode rendered page image: {0}")]
    EncodeFailed(String),

    #[error("image comparison error: {0}")]
    CompareFailed(String),
}

pub type Result<T> = std::result::Result<T, RenderError>;

#[derive(Debug, Clone)]
pub struct RenderedPage {
    pub page_index: usize,
    /// Original PDF page dimensions in PostScript points (1/72 inch).
    pub width_pt: f64,
    pub height_pt: f64,
    /// Pixel dimensions of the rasterized PNG bitmap.
    pub pixel_width: u32,
    pub pixel_height: u32,
    pub png_bytes: Vec<u8>,
}

#[derive(Debug, Clone, Copy)]
pub struct PdfRenderOptions {
    /// Target rasterization resolution in DPI (72..=300; default 150).
    pub dpi: u16,
}

impl Default for PdfRenderOptions {
    fn default() -> Self {
        Self { dpi: 150 }
    }
}

/// Pluggable PDF rasterization backend trait so future high-fidelity engines (e.g. pdfium-render)
/// can be added without modifying conversion callers.
pub trait PdfRenderer {
    fn render_pdf_pages(
        &self,
        pdf_bytes: &[u8],
        options: PdfRenderOptions,
        limits: &SecurityLimits,
    ) -> Result<Vec<RenderedPage>>;
}

/// Leave space for XML, Java object overhead and encoded copies. The official editor
/// exhausted its 200 MiB heap with 114 MiB of decoded pages in the 50-page fixture.
pub const TARGET_RGB_HEAP_BYTES: u64 = 80 * 1024 * 1024;

pub fn compute_uyap_safe_dpi(
    page_count: usize,
    requested_dpi: u16,
    page_w_pt: f64,
    page_h_pt: f64,
) -> u16 {
    let clamped = requested_dpi.clamp(72, 300);
    if page_count == 0 {
        return clamped;
    }
    let area_sq_in = (page_w_pt.max(72.0) / 72.0) * (page_h_pt.max(72.0) / 72.0);
    let max_dpi_sq = TARGET_RGB_HEAP_BYTES as f64 / (page_count as f64 * area_sq_in * 3.0);
    let max_safe_dpi = (max_dpi_sq.sqrt().floor() as u16).clamp(72, 300);
    clamped.min(max_safe_dpi)
}

/// Pure-Rust, zero-unsafe CPU PDF renderer powered by `hayro` (Apache-2.0 OR MIT).
#[derive(Debug, Default, Clone, Copy)]
pub struct HayroPdfRenderer;

impl PdfRenderer for HayroPdfRenderer {
    fn render_pdf_pages(
        &self,
        pdf_bytes: &[u8],
        options: PdfRenderOptions,
        limits: &SecurityLimits,
    ) -> Result<Vec<RenderedPage>> {
        self.render_controlled(pdf_bytes, options, limits, false, None)
    }
}

impl HayroPdfRenderer {
    pub fn render_controlled(
        &self,
        pdf_bytes: &[u8],
        options: PdfRenderOptions,
        limits: &SecurityLimits,
        adaptive: bool,
        cancel: Option<&std::sync::atomic::AtomicBool>,
    ) -> Result<Vec<RenderedPage>> {
        let rendered = self.render_pass(pdf_bytes, options, limits, adaptive, false, cancel)?;
        rendered
            .into_iter()
            .enumerate()
            .map(|(page_index, mut page)| {
                let band = page
                    .bands
                    .pop()
                    .ok_or_else(|| RenderError::EncodeFailed("missing page".into()))?;
                Ok(RenderedPage {
                    page_index,
                    width_pt: page.width_pt,
                    height_pt: page.height_pt,
                    pixel_width: page.pixel_width,
                    pixel_height: page.pixel_height,
                    png_bytes: band.png,
                })
            })
            .collect()
    }

    /// Try a lossless, memory-accounted page layout before reducing small print to
    /// the conservative full RGB resolution. An exact DPI request skips this path.
    pub fn render_for_uyap(
        &self,
        pdf_bytes: &[u8],
        requested: u16,
        adaptive_rgb_dpi: Option<u16>,
        limits: &SecurityLimits,
        cancel: Option<&std::sync::atomic::AtomicBool>,
    ) -> Result<VisualPages> {
        let dpi = adaptive_rgb_dpi.unwrap_or(requested).clamp(72, 300);
        let candidate = requested.clamp(72, 96);
        if dpi < candidate {
            let trial = self.render_pass(
                pdf_bytes,
                PdfRenderOptions { dpi: candidate },
                limits,
                true,
                true,
                cancel,
            );
            match trial {
                Ok(pages) => {
                    return Ok(VisualPages {
                        dpi: candidate,
                        pages,
                    });
                }
                // Only retry a budget failure at lower resolution. A renderer error,
                // malformed input or cancellation cannot authorize a different result.
                Err(RenderError::LimitExceeded(_)) => (),
                Err(error) => return Err(error),
            }
        }
        let pages = self.render_pass(
            pdf_bytes,
            PdfRenderOptions { dpi },
            limits,
            adaptive_rgb_dpi.is_some(),
            false,
            cancel,
        )?;
        Ok(VisualPages { dpi, pages })
    }

    fn render_pass(
        &self,
        pdf_bytes: &[u8],
        options: PdfRenderOptions,
        limits: &SecurityLimits,
        adaptive: bool,
        compact: bool,
        cancel: Option<&std::sync::atomic::AtomicBool>,
    ) -> Result<Vec<VisualPage>> {
        if pdf_bytes.len() as u64 > limits.max_compressed_bytes {
            return Err(RenderError::LimitExceeded(format!(
                "PDF size {} exceeds limit {}",
                pdf_bytes.len(),
                limits.max_compressed_bytes
            )));
        }

        let pdf =
            Pdf::new(pdf_bytes.to_vec()).map_err(|e| RenderError::InvalidPdf(format!("{e:?}")))?;

        let pages = pdf.pages();
        if pages.len() > limits.max_pdf_pages {
            return Err(RenderError::LimitExceeded(format!(
                "PDF page count {} exceeds configured limit {}",
                pages.len(),
                limits.max_pdf_pages
            )));
        }

        let clamped_dpi = options.dpi.clamp(72, 300);
        let scale = (clamped_dpi as f32) / 72.0;

        let interpreter_settings = InterpreterSettings::default();
        let render_settings = RenderSettings::default();
        let mut cache = RenderCache::new();
        let mut rendered = Vec::with_capacity(pages.len());
        let mut total_png_bytes = 0usize;
        let mut decoded_bytes = 0u64;
        let use_palette = compact
            || adaptive
                && clamped_dpi == 72
                && pages
                    .iter()
                    .map(|p| {
                        let (w, h) = p.render_dimensions();
                        f64::from(w) * f64::from(h) * 3.0
                    })
                    .sum::<f64>()
                    > TARGET_RGB_HEAP_BYTES as f64;

        for (idx, page) in pages.iter().enumerate() {
            if cancel.is_some_and(|flag| flag.load(std::sync::atomic::Ordering::Relaxed)) {
                return Err(RenderError::Cancelled);
            }
            if idx > 0 && idx % 2 == 0 {
                // Reset cache frequently to bound peak RAM on multi-dozen-page high-DPI PDFs.
                cache = RenderCache::new();
            }
            let (width_pt, height_pt) = page.render_dimensions();
            if !width_pt.is_finite()
                || !height_pt.is_finite()
                || width_pt <= 0.0
                || height_pt <= 0.0
            {
                return Err(RenderError::InvalidPdf(format!(
                    "page {} has invalid dimensions ({width_pt}x{height_pt} pt)",
                    idx + 1
                )));
            }
            let est_w = (width_pt * scale).ceil();
            let est_h = (height_pt * scale).ceil();
            if !est_w.is_finite()
                || !est_h.is_finite()
                || est_w < 1.0
                || est_h < 1.0
                || est_w > limits.max_image_dimension as f32
                || est_h > limits.max_image_dimension as f32
                || est_w > u16::MAX as f32
                || est_h > u16::MAX as f32
            {
                return Err(RenderError::LimitExceeded(format!(
                    "rendered PDF page {} ({est_w}x{est_h} px at {clamped_dpi} DPI) exceeds dimension limit {}",
                    idx + 1,
                    limits.max_image_dimension
                )));
            }
            let est_w_u64 = est_w as u64;
            let est_h_u64 = est_h as u64;
            if est_w_u64.saturating_mul(est_h_u64) > limits.max_image_pixels {
                return Err(RenderError::LimitExceeded(format!(
                    "rendered PDF page {} ({est_w_u64}x{est_h_u64} px at {clamped_dpi} DPI) exceeds pixel limit {}",
                    idx + 1,
                    limits.max_image_pixels
                )));
            }

            let pixmap_settings = PixmapSettings {
                x_scale: scale,
                y_scale: scale,
                bg_color: WHITE,
            };

            let pixmap = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                render(
                    page,
                    &cache,
                    &interpreter_settings,
                    &render_settings,
                    &pixmap_settings,
                )
            }))
            .map_err(|_| {
                RenderError::InvalidPdf(format!(
                    "PDF renderer panicked while rendering page {}",
                    idx + 1
                ))
            })?;
            let pixel_width = u32::from(pixmap.width());
            let pixel_height = u32::from(pixmap.height());
            // Encode opaque white-background page as 24-bit RGB PNG (drops unused alpha channel):
            // reduces official UYAP Editor JVM BufferedImage heap by 25% and shrinks UDF size ~20-30%.
            let mut rgb_raw =
                Vec::with_capacity((pixel_width as usize) * (pixel_height as usize) * 3);
            for px in pixmap.data() {
                rgb_raw.push(px.r);
                rgb_raw.push(px.g);
                rgb_raw.push(px.b);
            }
            let rgb_img = image::RgbImage::from_raw(pixel_width, pixel_height, rgb_raw)
                .ok_or_else(|| RenderError::EncodeFailed("RGB buffer size mismatch".to_string()))?;
            drop(pixmap);
            let bands = compact::encode(rgb_img, use_palette, compact)?;
            for band in &bands {
                decoded_bytes = decoded_bytes.saturating_add(band.heap_bytes(pixel_width));
                if compact && decoded_bytes > TARGET_RGB_HEAP_BYTES {
                    return Err(RenderError::LimitExceeded(
                        "compact page memory budget".into(),
                    ));
                }
                if band.png.len() > limits.max_image_bytes {
                    return Err(RenderError::LimitExceeded(format!(
                        "rendered PDF page {} PNG ({} bytes) exceeded single-image limit ({} bytes)",
                        idx + 1,
                        band.png.len(),
                        limits.max_image_bytes
                    )));
                }
                total_png_bytes = total_png_bytes.saturating_add(band.png.len());
                if total_png_bytes > limits.max_total_image_bytes {
                    return Err(RenderError::LimitExceeded(format!(
                        "total rendered PNG payload ({total_png_bytes} bytes) exceeded budget ({} bytes)",
                        limits.max_total_image_bytes
                    )));
                }
            }
            rendered.push(VisualPage {
                width_pt: f64::from(width_pt),
                height_pt: f64::from(height_pt),
                pixel_width,
                pixel_height,
                bands,
            });
        }

        Ok(rendered)
    }
}

#[derive(Debug, Clone, Copy)]
pub struct ImageDiffMetrics {
    pub width: u32,
    pub height: u32,
    pub changed_pixel_ratio: f64,
    pub normalized_rmse: f64,
}

/// Computes pixel-level visual difference metrics between two rendered PNG images
/// under strict decode and dimension bounds.
pub fn compare_png_images(
    expected_png: &[u8],
    actual_png: &[u8],
    limits: &SecurityLimits,
) -> Result<ImageDiffMetrics> {
    let a = decode_bounded_rgba(expected_png, "expected", limits)?;
    let b = decode_bounded_rgba(actual_png, "actual", limits)?;

    if a.dimensions() != b.dimensions() {
        return Err(RenderError::CompareFailed(format!(
            "dimension mismatch: {:?} vs {:?}",
            a.dimensions(),
            b.dimensions()
        )));
    }

    let (w, h) = a.dimensions();
    let total_pixels = (w as usize).saturating_mul(h as usize).max(1);
    let mut changed_pixels = 0usize;
    let mut sq_sum = 0f64;

    for (pa, pb) in a.pixels().zip(b.pixels()) {
        let mut diff = false;
        for c in 0..4 {
            let d = (pa[c] as i32 - pb[c] as i32).abs();
            if d > 2 {
                diff = true;
            }
            sq_sum += (d as f64 / 255.0).powi(2);
        }
        if diff {
            changed_pixels += 1;
        }
    }

    Ok(ImageDiffMetrics {
        width: w,
        height: h,
        changed_pixel_ratio: (changed_pixels as f64) / (total_pixels as f64),
        normalized_rmse: (sq_sum / ((total_pixels * 4) as f64)).sqrt(),
    })
}

fn decode_bounded_rgba(
    png_bytes: &[u8],
    label: &str,
    limits: &SecurityLimits,
) -> Result<image::RgbaImage> {
    if png_bytes.len() > limits.max_image_bytes {
        return Err(RenderError::LimitExceeded(format!(
            "{label} PNG ({} bytes) exceeded single-image limit ({} bytes)",
            png_bytes.len(),
            limits.max_image_bytes
        )));
    }

    let mut img_limits = image::Limits::default();
    img_limits.max_image_width = Some(limits.max_image_dimension);
    img_limits.max_image_height = Some(limits.max_image_dimension);
    img_limits.max_alloc = Some((limits.max_image_pixels.saturating_mul(4)).min(512 * 1024 * 1024));

    let mut reader = image::ImageReader::new(std::io::Cursor::new(png_bytes));
    reader.set_format(image::ImageFormat::Png);
    reader.limits(img_limits.clone());

    let (w, h) = reader
        .into_dimensions()
        .map_err(|e| RenderError::CompareFailed(format!("{label} PNG header error: {e}")))?;
    if w > limits.max_image_dimension
        || h > limits.max_image_dimension
        || (w as u64).saturating_mul(h as u64) > limits.max_image_pixels
    {
        return Err(RenderError::LimitExceeded(format!(
            "{label} PNG dimensions ({w}x{h}) exceeded safety limit"
        )));
    }

    let mut decoder = image::ImageReader::new(std::io::Cursor::new(png_bytes));
    decoder.set_format(image::ImageFormat::Png);
    decoder.limits(img_limits);
    decoder
        .decode()
        .map(|img| img.to_rgba8())
        .map_err(|e| RenderError::CompareFailed(format!("{label} PNG decode error: {e}")))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    fn solid_png(w: u32, h: u32, rgba: [u8; 4]) -> Vec<u8> {
        let img = image::RgbaImage::from_pixel(w, h, image::Rgba(rgba));
        let mut buf = Cursor::new(Vec::new());
        img.write_to(&mut buf, image::ImageFormat::Png).unwrap();
        buf.into_inner()
    }

    #[test]
    fn compare_png_images_detects_identical_and_different_bitmaps() {
        let a = solid_png(16, 16, [255, 255, 255, 255]);
        let b = solid_png(16, 16, [255, 255, 255, 255]);
        let c = solid_png(16, 16, [0, 0, 0, 255]);
        let limits = SecurityLimits::default();

        let same = compare_png_images(&a, &b, &limits).unwrap();
        assert_eq!(same.changed_pixel_ratio, 0.0);
        assert_eq!(same.normalized_rmse, 0.0);

        let diff = compare_png_images(&a, &c, &limits).unwrap();
        assert_eq!(diff.changed_pixel_ratio, 1.0);
        assert!(diff.normalized_rmse > 0.8);
    }

    #[test]
    fn compare_png_images_enforces_dimension_limits() {
        let a = solid_png(32, 32, [255, 255, 255, 255]);
        let limits = SecurityLimits {
            max_image_dimension: 16,
            ..SecurityLimits::default()
        };
        assert!(compare_png_images(&a, &a, &limits).is_err());
    }
}
