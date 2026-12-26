//! Scanned pages and photos: PNG, JPEG, BMP, WebP, HEIC and (multi-page) TIFF.
//!
//! One source page becomes one full-page image on one UDF page. Pixels are only touched when they
//! have to be: a UYAP-safe PNG or JPEG keeps its original bytes, everything else is flattened to a
//! 24-bit RGB PNG.

#[cfg(feature = "heic")]
mod heif;

use std::borrow::Cow;
use std::io::Cursor;

use image::metadata::Orientation;
use image::{DynamicImage, ImageDecoder, ImageError, ImageFormat, ImageReader, RgbImage};
use sha2::{Digest, Sha256};
use udfora_core::{
    CoreError, Diagnostic, DiagnosticCategory, DiagnosticCollector, DiagnosticSeverity,
    SecurityLimits, SourceFormat,
};
use udfora_document::{
    Block, Document, ImageAnchor, ImageElement, ImageResource, Inline, PageLayout, PageMargins,
    PageOrientation, Paragraph, TextAlignment,
};

use crate::error::{ConvertError, Result};
use crate::pipeline::ConversionOptions;

/// Same budget as `udfora_render::compute_uyap_safe_dpi`: decoded 24-bit pixels that official UYAP
/// Editor v5.4.20 can hold in its default `-Xmx200m` heap.
const UYAP_SAFE_IMAGE_HEAP_BYTES: u64 = udfora_render::TARGET_RGB_HEAP_BYTES;
/// Below this resolution body text stops being legible, so pages are never reduced further.
const MIN_ADAPTIVE_DPI: u32 = 72;
/// Attempts at finding a resolution whose encoded pages fit the output size limits.
const MAX_ENCODE_PASSES: usize = 4;

pub fn parse_raster_bytes(
    bytes: &[u8],
    format: SourceFormat,
    options: &ConversionOptions,
    diagnostics: &mut DiagnosticCollector,
) -> Result<Document> {
    options.ensure_not_cancelled()?;
    let limits = &options.limits;
    if bytes.len() as u64 > limits.max_compressed_bytes {
        return Err(limit_exceeded(format!(
            "{} size {} exceeds limit {}",
            format.display_name(),
            bytes.len(),
            limits.max_compressed_bytes
        )));
    }

    let source = match format {
        SourceFormat::Tiff => Source::Tiff(tiff_container::open(bytes, limits, diagnostics)?),
        #[cfg(feature = "heic")]
        SourceFormat::Heic => {
            let (page, pixels) = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                heif::decode(bytes, limits, diagnostics)
            }))
            .map_err(|_| damaged_image("HEIF decoding failed", "HEIF fotoğrafı okunamadı"))??;
            Source::Heic(page, pixels)
        }
        #[cfg(not(feature = "heic"))]
        SourceFormat::Heic => {
            return Err(CoreError::UnsupportedFormat("HEIC/HEIF decoder disabled".into()).into());
        }
        _ => Source::Single(SingleImage::open(bytes, format, limits)?),
    };
    let natural: Vec<PageGeometry> = source.geometry();

    let landscape = natural.first().is_some_and(PageGeometry::is_landscape);
    if natural.iter().any(|p| p.is_landscape() != landscape) {
        warn_mixed_orientation(diagnostics);
    }
    let layout = visual_page_layout(landscape);
    let printable = (layout.printable_width_pt(), layout.printable_height_pt());
    let pages: Vec<PlacedPage> = natural
        .iter()
        .map(|p| PlacedPage {
            px: p.px,
            size_pt: p.display_size_pt(printable),
        })
        .collect();

    let mut dpi_cap = if options.adaptive_visual_dpi {
        uyap_safe_dpi_cap(&pages)
    } else {
        None
    };
    let mut passes = 0;
    let images = loop {
        passes += 1;
        match encode_pages(&source, &pages, dpi_cap, options, diagnostics)? {
            EncodeOutcome::Done(images) => break images,
            EncodeOutcome::TooLarge { fraction_allowed } => {
                let current = dpi_cap.unwrap_or_else(|| highest_dpi(&pages));
                let next = (f64::from(current) * fraction_allowed.sqrt() * 0.92) as u32;
                if !options.adaptive_visual_dpi
                    || passes >= MAX_ENCODE_PASSES
                    || current <= MIN_ADAPTIVE_DPI
                {
                    return Err(limit_exceeded(format!(
                        "page images exceed the output size limit ({} bytes in total); split the {} file or save it at a lower resolution",
                        limits.max_total_image_bytes,
                        format.display_name()
                    )));
                }
                dpi_cap = Some(next.max(MIN_ADAPTIVE_DPI));
            }
        }
    };

    if let Some(dpi) = dpi_cap {
        report_adaptive_dpi(dpi, &pages, diagnostics);
    }

    let mut doc = Document::default();
    doc.metadata.source_format = Some(format);
    doc.page_layout = layout;
    let total = images.len();
    for (idx, (image, page)) in images.into_iter().zip(&pages).enumerate() {
        push_page_image(&mut doc, idx, total, page.size_pt, image);
    }
    push_visual_mode_notices(diagnostics);
    Ok(doc)
}

// ---------------------------------------------------------------------------------------------
// Page assembly shared with the PDF visual path
// ---------------------------------------------------------------------------------------------

/// Final bytes of one page image.
pub(crate) struct PageImage {
    pub bytes: Vec<u8>,
    pub media_type: &'static str,
    pub px: (u32, u32),
}

/// A4 with tight, symmetric 5 mm margins, so full-page images keep their proportions and use the
/// largest legible area without overflowing the page.
pub(crate) fn visual_page_layout(landscape: bool) -> PageLayout {
    const MARGIN_PT: f64 = 14.17;
    let (width_pt, height_pt) = if landscape {
        (841.89, 595.28)
    } else {
        (595.28, 841.89)
    };
    PageLayout {
        media_size_name: "1".to_string(),
        width_pt,
        height_pt,
        orientation: if landscape {
            PageOrientation::Landscape
        } else {
            PageOrientation::Portrait
        },
        margins: PageMargins {
            top_pt: MARGIN_PT,
            right_pt: MARGIN_PT,
            bottom_pt: MARGIN_PT,
            left_pt: MARGIN_PT,
        },
        header_offset_pt: 0.0,
        footer_offset_pt: 0.0,
    }
}

/// Appends page `idx` of `total` as one centred image, followed by a page break unless it is last.
pub(crate) fn push_page_image(
    doc: &mut Document,
    idx: usize,
    total: usize,
    size_pt: (f64, f64),
    image: PageImage,
) {
    push_image_band(doc, idx, size_pt, image, 0.0);
    if idx + 1 < total {
        doc.body.push(Block::PageBreak);
    }
}

pub(crate) fn push_image_band(
    doc: &mut Document,
    idx: usize,
    size_pt: (f64, f64),
    image: PageImage,
    space_before: f64,
) {
    let sha = format!("{:x}", Sha256::digest(&image.bytes));
    let resource_id = doc.add_resource_dedup(ImageResource {
        id: format!("page-{}-{}", idx + 1, &sha[..12]),
        sha256_hex: sha,
        media_type: image.media_type.to_string(),
        bytes: image.bytes,
        pixel_width: image.px.0,
        pixel_height: image.px.1,
    });
    let mut para = Paragraph {
        style_name: Some("hvl-default".to_string()),
        inlines: vec![Inline::Image(ImageElement {
            resource_id,
            width_pt: size_pt.0,
            height_pt: size_pt.1,
            anchor: ImageAnchor::Inline,
            alt_text: Some(format!("Page {}", idx + 1)),
        })],
        ..Default::default()
    };
    para.style.alignment = Some(TextAlignment::Center);
    para.style.space_before_pt = (space_before > 0.0).then_some(space_before);
    doc.body.push(Block::Paragraph(para));
}

pub(crate) fn warn_mixed_orientation(diagnostics: &mut DiagnosticCollector) {
    diagnostics.push(Diagnostic::new(
        "visual_mode.mixed_orientation",
        DiagnosticSeverity::Warning,
        DiagnosticCategory::Compatibility,
        "properties.pageFormat",
        "The source mixes portrait and landscape pages; all visual pages are fit inside the document-wide orientation without clipping.",
        "Kaynak dikey ve yatay sayfaları bir arada içeriyor; tüm görsel sayfalar kırpılmadan belge geneli yönelime sığdırıldı.",
    ));
}

pub(crate) fn push_visual_mode_notices(diagnostics: &mut DiagnosticCollector) {
    diagnostics.push(Diagnostic::new(
        "visual_mode.editability_lost",
        DiagnosticSeverity::Warning,
        DiagnosticCategory::Fidelity,
        "document",
        "Visual preservation mode embeds every page as an image: its text cannot be edited or searched in the resulting UDF.",
        "Görsel koruma modu her sayfayı görsel olarak gömer: üretilen UDF dosyasında metin düzenlenemez ve aranamaz.",
    ));
    diagnostics.push(Diagnostic::new(
        "visual_mode.uyap_unverified",
        DiagnosticSeverity::Warning,
        DiagnosticCategory::Visual,
        "document",
        "Visual preservation UDF rendering (full-page embedded image scaling and page breaks) has only been smoke-tested on synthetic fixtures in UYAP Editor v5.4.20; visually verify complex filings before submission.",
        "Görsel koruma UDF görünümü (tam sayfa gömülü görsel ölçekleme ve sayfa sonları) UYAP Editör v5.4.20'de yalnızca sentetik örneklerle denendi; karmaşık belgeleri göndermeden önce görsel olarak doğrulayın.",
    ));
}

// ---------------------------------------------------------------------------------------------
// Geometry and resolution
// ---------------------------------------------------------------------------------------------

/// Pixel density read from the file. `absolute` is false when only the pixel aspect ratio is known.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Density {
    x: f64,
    y: f64,
    absolute: bool,
}

impl Density {
    fn new(x: f64, y: f64, absolute: bool) -> Option<Self> {
        let ratio = x / y;
        // Fax rows are up to twice as tall as wide; anything beyond 3:1 is a broken header.
        (x.is_finite() && y.is_finite() && x > 0.0 && (1.0 / 3.0..=3.0).contains(&ratio))
            .then_some(Self { x, y, absolute })
    }

    fn swapped(self) -> Self {
        Self {
            x: self.y,
            y: self.x,
            absolute: self.absolute,
        }
    }
}

/// Upright pixel size (orientation already applied) and density of one source page.
#[derive(Debug, Clone, Copy)]
struct PageGeometry {
    px: (u32, u32),
    density: Option<Density>,
}

impl PageGeometry {
    fn new(px: (u32, u32), density: Option<Density>, orientation: Orientation) -> Self {
        if swaps_axes(orientation) {
            Self {
                px: (px.1, px.0),
                density: density.map(Density::swapped),
            }
        } else {
            Self { px, density }
        }
    }

    /// Size with square pixels restored; the unit is points when the density is trustworthy.
    fn physical(&self) -> (f64, f64) {
        let (w, h) = (f64::from(self.px.0), f64::from(self.px.1));
        match self.density {
            Some(d) => (w / d.x * 72.0, h / d.y * 72.0),
            None => (w, h),
        }
    }

    fn is_landscape(&self) -> bool {
        let (w, h) = self.physical();
        w > h
    }

    /// Uses the embedded density when it describes a believable sheet, otherwise fits the page.
    /// Never exceeds the printable area and never changes the proportions.
    fn display_size_pt(&self, printable: (f64, f64)) -> (f64, f64) {
        let (w, h) = self.physical();
        let believable = self.density.is_some_and(|d| {
            d.absolute
                && (50.0..=2400.0).contains(&d.x)
                && (50.0..=2400.0).contains(&d.y)
                && w.max(h) >= 72.0
        });
        let fit = (printable.0 / w).min(printable.1 / h);
        let scale = if believable { fit.min(1.0) } else { fit };
        ((w * scale).max(1.0), (h * scale).max(1.0))
    }
}

/// A page with its final size on paper.
struct PlacedPage {
    px: (u32, u32),
    size_pt: (f64, f64),
}

impl PlacedPage {
    fn dpi(&self) -> f64 {
        let x = f64::from(self.px.0) / self.size_pt.0;
        let y = f64::from(self.px.1) / self.size_pt.1;
        x.max(y) * 72.0
    }

    /// Pixel size after limiting each axis to `cap`; fax pages have different axis resolutions.
    fn px_at(&self, cap: Option<u32>) -> (u32, u32) {
        let Some(cap) = cap else { return self.px };
        let axis = |px: u32, pt: f64| {
            let wanted = (pt / 72.0 * f64::from(cap)).round().max(1.0);
            px.min(wanted as u32)
        };
        (
            axis(self.px.0, self.size_pt.0),
            axis(self.px.1, self.size_pt.1),
        )
    }
}

fn highest_dpi(pages: &[PlacedPage]) -> u32 {
    pages
        .iter()
        .map(|p| p.dpi().ceil().min(20_000.0) as u32)
        .max()
        .unwrap_or(MIN_ADAPTIVE_DPI)
}

fn uyap_heap_bytes(pages: &[PlacedPage], cap: Option<u32>) -> u64 {
    pages
        .iter()
        .map(|p| {
            let (w, h) = p.px_at(cap);
            u64::from(w) * u64::from(h) * 3
        })
        .fold(0, u64::saturating_add)
}

/// Highest resolution cap that keeps all decoded pages inside UYAP Editor's heap, or `None` when
/// the original pixels already fit.
fn uyap_safe_dpi_cap(pages: &[PlacedPage]) -> Option<u32> {
    if uyap_heap_bytes(pages, None) <= UYAP_SAFE_IMAGE_HEAP_BYTES {
        return None;
    }
    let (mut fits, mut too_high) = (MIN_ADAPTIVE_DPI, highest_dpi(pages) + 1);
    while fits + 1 < too_high {
        let mid = fits + (too_high - fits) / 2;
        if uyap_heap_bytes(pages, Some(mid)) <= UYAP_SAFE_IMAGE_HEAP_BYTES {
            fits = mid;
        } else {
            too_high = mid;
        }
    }
    Some(fits)
}

fn report_adaptive_dpi(dpi: u32, pages: &[PlacedPage], diagnostics: &mut DiagnosticCollector) {
    let reduced = pages.iter().filter(|p| p.px_at(Some(dpi)) != p.px).count();
    if reduced == 0 {
        return;
    }
    let total = pages.len();
    let from = highest_dpi(pages);
    diagnostics.push(Diagnostic::new(
        "visual_mode.adaptive_dpi_applied",
        DiagnosticSeverity::Info,
        DiagnosticCategory::Visual,
        "document",
        format!(
            "Reduced {reduced} of {total} page image(s) from up to {from} DPI to {dpi} DPI to stay within official UYAP Editor v5.4.20's default memory (-Xmx200m) and the UDF size limit. The source file was not changed."
        ),
        format!(
            "UDF dosyası resmi UYAP Editör v5.4.20'nin varsayılan belleğini (-Xmx200m) ve UDF boyut sınırını aşmasın diye {total} sayfa görselinden {reduced} tanesi {from} DPI yerine {dpi} DPI çözünürlükle gömüldü. Kaynak dosya değiştirilmedi."
        ),
    ));
}

// ---------------------------------------------------------------------------------------------
// Decoding and encoding
// ---------------------------------------------------------------------------------------------

enum Source<'a> {
    Single(SingleImage<'a>),
    Tiff(tiff_container::TiffDocument<'a>),
    #[cfg(feature = "heic")]
    Heic(PageGeometry, RgbImage),
}

impl Source<'_> {
    fn geometry(&self) -> Vec<PageGeometry> {
        match self {
            Self::Single(image) => vec![image.geometry],
            Self::Tiff(tiff) => tiff.geometry(),
            #[cfg(feature = "heic")]
            Self::Heic(page, _) => vec![*page],
        }
    }

    /// Upright, opaque RGB pixels of one page.
    fn decode(
        &self,
        idx: usize,
        diagnostics: &mut DiagnosticCollector,
    ) -> Result<Cow<'_, RgbImage>> {
        match self {
            Self::Single(image) => image.decode().map(Cow::Owned),
            Self::Tiff(tiff) => tiff.decode(idx, diagnostics).map(Cow::Owned),
            #[cfg(feature = "heic")]
            Self::Heic(_, pixels) => Ok(Cow::Borrowed(pixels)),
        }
    }

    /// Original bytes and media type when UYAP Editor can display them unchanged.
    fn original(&self) -> Option<(&[u8], &'static str)> {
        match self {
            Self::Single(image) => image.uyap_safe_as.map(|media| (image.bytes, media)),
            _ => None,
        }
    }
}

enum EncodeOutcome {
    Done(Vec<PageImage>),
    /// `fraction_allowed`: estimated share of the encoded bytes that would still fit.
    TooLarge {
        fraction_allowed: f64,
    },
}

fn encode_pages(
    source: &Source<'_>,
    pages: &[PlacedPage],
    dpi_cap: Option<u32>,
    options: &ConversionOptions,
    diagnostics: &mut DiagnosticCollector,
) -> Result<EncodeOutcome> {
    let limits = &options.limits;
    // Images are stored as Base64 inside content.xml, so both ceilings apply.
    let total_allowed = limits
        .max_total_image_bytes
        .min(limits.max_xml_bytes.saturating_sub(65_536) / 4 * 3);
    let mut page_diagnostics = DiagnosticCollector::new(limits.max_diagnostics);
    let mut images = Vec::with_capacity(pages.len());
    let mut total_bytes = 0usize;

    for (idx, page) in pages.iter().enumerate() {
        options.ensure_not_cancelled()?;
        // Decoded even when the original bytes are kept: a damaged file must fail here.
        let pixels = source.decode(idx, &mut page_diagnostics)?;
        let px = page.px_at(dpi_cap);
        let image = match source.original() {
            Some((bytes, media_type)) if px == page.px => PageImage {
                bytes: bytes.to_vec(),
                media_type,
                px,
            },
            _ => {
                let pixels = if px == page.px {
                    pixels
                } else {
                    Cow::Owned(image::imageops::resize(
                        pixels.as_ref(),
                        px.0,
                        px.1,
                        image::imageops::FilterType::Lanczos3,
                    ))
                };
                PageImage {
                    bytes: encode_png(&pixels)?,
                    media_type: "image/png",
                    px,
                }
            }
        };

        let len = image.bytes.len();
        total_bytes = total_bytes.saturating_add(len);
        if len > limits.max_image_bytes || total_bytes > total_allowed {
            let expected_total = total_bytes as f64 * pages.len() as f64 / (idx + 1) as f64;
            let fraction_allowed = (limits.max_image_bytes as f64 / len as f64)
                .min(total_allowed as f64 / expected_total)
                .min(1.0);
            return Ok(EncodeOutcome::TooLarge { fraction_allowed });
        }
        images.push(image);
    }
    diagnostics.extend(page_diagnostics.into_vec());
    Ok(EncodeOutcome::Done(images))
}

fn encode_png(pixels: &RgbImage) -> Result<Vec<u8>> {
    let mut out = Cursor::new(Vec::new());
    pixels
        .write_to(&mut out, ImageFormat::Png)
        .map_err(|e| ConvertError::InvalidDocument(format!("page image encoding failed: {e}")))?;
    Ok(out.into_inner())
}

/// Composites transparency over white paper and drops extra precision.
fn flatten(image: DynamicImage) -> RgbImage {
    if !image.color().has_alpha() {
        return image.into_rgb8();
    }
    let rgba = image.into_rgba8();
    RgbImage::from_fn(rgba.width(), rgba.height(), |x, y| {
        let [r, g, b, a] = rgba.get_pixel(x, y).0;
        image::Rgb([r, g, b].map(|c| over_white(c, a)))
    })
}

fn over_white(channel: u8, alpha: u8) -> u8 {
    let (c, a) = (u32::from(channel), u32::from(alpha));
    ((c * a + 255 * (255 - a) + 127) / 255) as u8
}

fn swaps_axes(orientation: Orientation) -> bool {
    matches!(
        orientation,
        Orientation::Rotate90
            | Orientation::Rotate270
            | Orientation::Rotate90FlipH
            | Orientation::Rotate270FlipH
    )
}

fn check_pixels(width: u32, height: u32, limits: &SecurityLimits) -> Result<()> {
    if width == 0 || height == 0 {
        return Err(damaged_image(
            "the image has no pixels",
            "görselde piksel yok",
        ));
    }
    if width > limits.max_image_dimension
        || height > limits.max_image_dimension
        || u64::from(width) * u64::from(height) > limits.max_image_pixels
    {
        return Err(limit_exceeded(format!(
            "image of {width}x{height} px exceeds the limit of {} px per side or {} px in total",
            limits.max_image_dimension, limits.max_image_pixels
        )));
    }
    Ok(())
}

fn limit_exceeded(message: String) -> ConvertError {
    CoreError::SecurityLimitExceeded(message).into()
}

/// Errors reach the user as one string, so both languages travel together.
fn bilingual(en: impl std::fmt::Display, tr: impl std::fmt::Display) -> ConvertError {
    ConvertError::InvalidDocument(format!("{en} / {tr}"))
}

fn damaged_image(en: impl std::fmt::Display, tr: impl std::fmt::Display) -> ConvertError {
    bilingual(
        format!("the image file is damaged or incomplete: {en}"),
        format!("görsel dosyası bozuk veya eksik: {tr}"),
    )
}

// ---------------------------------------------------------------------------------------------
// PNG, JPEG, BMP, WEBP
// ---------------------------------------------------------------------------------------------

struct SingleImage<'a> {
    bytes: &'a [u8],
    format: ImageFormat,
    limits: image::Limits,
    orientation: Orientation,
    geometry: PageGeometry,
    /// Media type under which the original bytes can be embedded unchanged.
    uyap_safe_as: Option<&'static str>,
}

/// Run the same bounded header checks before recommending a single still image.
pub(crate) fn check_still_image(
    bytes: &[u8],
    format: SourceFormat,
    limits: &SecurityLimits,
) -> Result<()> {
    SingleImage::open(bytes, format, limits).map(|_| ())
}

impl<'a> SingleImage<'a> {
    fn open(bytes: &'a [u8], source_format: SourceFormat, limits: &SecurityLimits) -> Result<Self> {
        let format = match source_format {
            SourceFormat::Png => ImageFormat::Png,
            SourceFormat::Jpeg => ImageFormat::Jpeg,
            SourceFormat::Bmp => ImageFormat::Bmp,
            SourceFormat::Webp => ImageFormat::WebP,
            other => {
                return Err(CoreError::UnsupportedFormat(format!(
                    "{} is not a single-image format",
                    other.display_name()
                ))
                .into());
            }
        };

        let mut facts = match format {
            ImageFormat::Png => png_facts(bytes),
            ImageFormat::Jpeg => jpeg_facts(bytes)?,
            ImageFormat::Bmp => bmp_facts(bytes),
            _ => FileFacts {
                animated: webp_is_animated(bytes),
                ..FileFacts::default()
            },
        };

        if facts.animated {
            return Err(ConvertError::UnsupportedModeForFormat {
                format: source_format.display_name().into(),
                mode: "visual".into(),
                reason: "Export animation frames as separate still images. / Kareleri ayrı görseller olarak dışa aktarın.".into(),
            });
        }

        let mut image_limits = image::Limits::default();
        image_limits.max_image_width = Some(limits.max_image_dimension);
        image_limits.max_image_height = Some(limits.max_image_dimension);
        // Eight bytes per pixel covers 16-bit RGBA, the largest layout these formats decode to.
        image_limits.max_alloc = Some(limits.max_image_pixels.saturating_mul(8));

        let mut decoder = open_decoder(bytes, format, &image_limits)?;
        let (width, height) = decoder.dimensions();
        check_pixels(width, height, limits)?;
        let orientation = decoder.orientation().unwrap_or(Orientation::NoTransforms);
        if facts.density.is_none_or(|d| !d.absolute)
            && let Ok(Some(exif)) = decoder.exif_metadata()
        {
            facts.density = tiff_container::exif_density(&exif).or(facts.density);
        }

        Ok(Self {
            bytes,
            format,
            limits: image_limits,
            orientation,
            geometry: PageGeometry::new((width, height), facts.density, orientation),
            uyap_safe_as: facts
                .uyap_safe_as
                .filter(|_| orientation == Orientation::NoTransforms),
        })
    }

    fn decode(&self) -> Result<RgbImage> {
        let decoder = open_decoder(self.bytes, self.format, &self.limits)?;
        let mut image = DynamicImage::from_decoder(decoder).map_err(image_error)?;
        image.apply_orientation(self.orientation);
        Ok(flatten(image))
    }
}

fn open_decoder<'a>(
    bytes: &'a [u8],
    format: ImageFormat,
    limits: &image::Limits,
) -> Result<impl ImageDecoder + 'a> {
    let mut reader = ImageReader::with_format(Cursor::new(bytes), format);
    reader.limits(limits.clone());
    reader.into_decoder().map_err(image_error)
}

fn image_error(err: ImageError) -> ConvertError {
    match err {
        ImageError::Limits(e) => limit_exceeded(format!("image decoding refused: {e}")),
        e => damaged_image(&e, "içeriği okunamadı"),
    }
}

/// Header facts that the `image` crate does not expose.
#[derive(Default)]
struct FileFacts {
    density: Option<Density>,
    animated: bool,
    uyap_safe_as: Option<&'static str>,
}

fn be_u32(bytes: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_be_bytes(bytes.get(at..at + 4)?.try_into().ok()?))
}

fn be_u16(bytes: &[u8], at: usize) -> Option<u16> {
    Some(u16::from_be_bytes(bytes.get(at..at + 2)?.try_into().ok()?))
}

fn png_facts(bytes: &[u8]) -> FileFacts {
    let mut facts = FileFacts::default();
    let (mut bit_depth, mut color_type, mut transparent) = (0u8, 0u8, false);
    let mut pos = 8usize;
    while let Some(len) = be_u32(bytes, pos) {
        let Some(kind) = bytes.get(pos + 4..pos + 8) else {
            break;
        };
        let body_start = pos + 8;
        let Some(body) = body_start
            .checked_add(len as usize)
            .and_then(|end| bytes.get(body_start..end))
        else {
            break;
        };
        match kind {
            b"IHDR" if body.len() >= 13 => (bit_depth, color_type) = (body[8], body[9]),
            b"pHYs" if body.len() >= 9 => {
                if let (Some(x), Some(y)) = (be_u32(body, 0), be_u32(body, 4)) {
                    let per_metre = body[8] == 1;
                    let to_dpi = if per_metre { 0.0254 } else { 1.0 };
                    facts.density =
                        Density::new(f64::from(x) * to_dpi, f64::from(y) * to_dpi, per_metre);
                }
            }
            b"tRNS" => transparent = true,
            b"acTL" => facts.animated = true,
            _ => {}
        }
        pos = body_start + body.len() + 4;
    }
    // Gray, RGB and palette without transparency: opaque in Java ImageIO at 8 bits or less.
    if matches!(color_type, 0 | 2 | 3) && (1..=8).contains(&bit_depth) && !transparent {
        facts.uyap_safe_as = Some("image/png");
    }
    facts
}

/// Frame header of a JPEG stream and whether the stream runs to its end marker.
struct JpegStream<'a> {
    sof: u8,
    precision: u8,
    width: u32,
    height: u32,
    components: u8,
    app0: Option<&'a [u8]>,
    complete: bool,
}

/// Walks the marker segments. Decoders paint missing scan data grey without an error, so the end
/// marker is the only sign that a page was not cut off.
fn walk_jpeg(bytes: &[u8]) -> Option<JpegStream<'_>> {
    if !bytes.starts_with(&[0xFF, 0xD8]) {
        return None;
    }
    let mut stream = JpegStream {
        sof: 0,
        precision: 0,
        width: 0,
        height: 0,
        components: 0,
        app0: None,
        complete: false,
    };
    let mut pos = 2usize;
    loop {
        // Skips entropy-coded data, stuffed zeros, restart markers and fill bytes alike.
        let marker = loop {
            let Some(skipped) = bytes
                .get(pos..)
                .and_then(|r| r.iter().position(|&b| b == 0xFF))
            else {
                return (stream.sof != 0).then_some(stream);
            };
            pos += skipped + 1;
            match bytes.get(pos) {
                Some(0x00 | 0x01 | 0xD0..=0xD8) => pos += 1,
                Some(0xFF) => {}
                Some(&m) => {
                    pos += 1;
                    break m;
                }
                None => return (stream.sof != 0).then_some(stream),
            }
        };
        if marker == 0xD9 {
            stream.complete = true;
            return (stream.sof != 0).then_some(stream);
        }
        let Some(len) = be_u16(bytes, pos).map(usize::from).filter(|&l| l >= 2) else {
            return (stream.sof != 0).then_some(stream);
        };
        let body = bytes.get(pos + 2..pos + len).unwrap_or_default();
        match marker {
            0xC0..=0xCF if !matches!(marker, 0xC4 | 0xC8 | 0xCC) && body.len() >= 6 => {
                stream.sof = marker;
                stream.precision = body[0];
                stream.height = u32::from(be_u16(body, 1)?);
                stream.width = u32::from(be_u16(body, 3)?);
                stream.components = body[5];
            }
            0xE0 if stream.app0.is_none() => stream.app0 = Some(body),
            _ => {}
        }
        pos += len;
    }
}

fn jpeg_facts(bytes: &[u8]) -> Result<FileFacts> {
    let Some(stream) = walk_jpeg(bytes) else {
        return Err(damaged_image(
            "no JPEG frame header was found",
            "JPEG çerçeve başlığı bulunamadı",
        ));
    };
    if !stream.complete {
        return Err(damaged_image(
            "the JPEG data ends before its end marker, so part of the picture is missing",
            "JPEG verisi bitiş işaretinden önce kesiliyor, yani görselin bir bölümü yok",
        ));
    }
    let density = stream
        .app0
        .filter(|b| b.len() >= 12 && b.starts_with(b"JFIF\0"))
        .and_then(|b| {
            let (x, y) = (f64::from(be_u16(b, 8)?), f64::from(be_u16(b, 10)?));
            match b[7] {
                1 => Density::new(x, y, true),
                2 => Density::new(x * 2.54, y * 2.54, true),
                _ => Density::new(x, y, false),
            }
        });
    // Java ImageIO, which UYAP Editor uses, rejects or miscolours CMYK, 12-bit and arithmetic JPEG.
    let uyap_safe = matches!(stream.sof, 0xC0..=0xC2)
        && stream.precision == 8
        && matches!(stream.components, 1 | 3);
    Ok(FileFacts {
        density,
        animated: false,
        uyap_safe_as: uyap_safe.then_some("image/jpeg"),
    })
}

fn bmp_facts(bytes: &[u8]) -> FileFacts {
    let le_u32 = |at: usize| Some(u32::from_le_bytes(bytes.get(at..at + 4)?.try_into().ok()?));
    let density = le_u32(14).filter(|&header| header >= 40).and_then(|_| {
        let (x, y) = (f64::from(le_u32(38)?), f64::from(le_u32(42)?));
        Density::new(x * 0.0254, y * 0.0254, true)
    });
    FileFacts {
        density,
        ..FileFacts::default()
    }
}

fn webp_is_animated(bytes: &[u8]) -> bool {
    image::codecs::webp::WebPDecoder::new(Cursor::new(bytes)).is_ok_and(|d| d.has_animation())
}

// ---------------------------------------------------------------------------------------------
// CCITT fax compression
// ---------------------------------------------------------------------------------------------

/// ITU-T T.4 and T.6 (Group 3 and 4) decoder. Scanned court and hospital files use these codes all
/// the time, and the `tiff` 0.9 crate does not implement them.
mod ccitt {
    use std::sync::LazyLock;

    #[derive(Debug, Clone, Copy, PartialEq)]
    pub enum Scheme {
        /// TIFF compression 2: one-dimensional rows, each starting on a byte boundary.
        ModifiedHuffman,
        /// TIFF compression 3, optionally with two-dimensional rows.
        Group3 { two_dimensional: bool },
        /// TIFF compression 4.
        Group4,
    }

    pub struct Bitmap {
        /// Rows padded to whole bytes, most significant bit first; 1 is a "black" run.
        pub rows: Vec<u8>,
        /// Rows that could not be read and repeat the row above.
        pub damaged_rows: usize,
    }

    /// First row that could not be decoded.
    #[derive(Debug, PartialEq)]
    pub struct Damaged {
        pub row: usize,
    }

    // Codes for runs 0-63 followed by the make-up codes for 64, 128, ... 1728.
    const WHITE_CODES: &str = "\
        00110101 000111 0111 1000 1011 1100 1110 1111 10011 10100 00111 01000 001000 000011 110100 \
        110101 101010 101011 0100111 0001100 0001000 0010111 0000011 0000100 0101000 0101011 0010011 \
        0100100 0011000 00000010 00000011 00011010 00011011 00010010 00010011 00010100 00010101 \
        00010110 00010111 00101000 00101001 00101010 00101011 00101100 00101101 00000100 00000101 \
        00001010 00001011 01010010 01010011 01010100 01010101 00100100 00100101 01011000 01011001 \
        01011010 01011011 01001010 01001011 00110010 00110011 00110100 11011 10010 010111 0110111 \
        00110110 00110111 01100100 01100101 01101000 01100111 011001100 011001101 011010010 \
        011010011 011010100 011010101 011010110 011010111 011011000 011011001 011011010 011011011 \
        010011000 010011001 010011010 011000 010011011";
    const BLACK_CODES: &str = "\
        0000110111 010 11 10 011 0011 0010 00011 000101 000100 0000100 0000101 0000111 00000100 \
        00000111 000011000 0000010111 0000011000 0000001000 00001100111 00001101000 00001101100 \
        00000110111 00000101000 00000010111 00000011000 000011001010 000011001011 000011001100 \
        000011001101 000001101000 000001101001 000001101010 000001101011 000011010010 000011010011 \
        000011010100 000011010101 000011010110 000011010111 000001101100 000001101101 000011011010 \
        000011011011 000001010100 000001010101 000001010110 000001010111 000001100100 000001100101 \
        000001010010 000001010011 000000100100 000000110111 000000111000 000000100111 000000101000 \
        000001011000 000001011001 000000101011 000000101100 000001011010 000001100110 000001100111 \
        0000001111 000011001000 000011001001 000001011011 000000110011 000000110100 000000110101 \
        0000001101100 0000001101101 0000001001010 0000001001011 0000001001100 0000001001101 \
        0000001110010 0000001110011 0000001110100 0000001110101 0000001110110 0000001110111 \
        0000001010010 0000001010011 0000001010100 0000001010101 0000001011010 0000001011011 \
        0000001100100 0000001100101";
    // Make-up codes for 1792, 1856, ... 2560, shared by both colours.
    const LONG_MAKEUP_CODES: &str = "\
        00000001000 00000001100 00000001101 000000010010 000000010011 000000010100 000000010101 \
        000000010110 000000010111 000000011100 000000011101 000000011110 000000011111";

    const LOOKUP_BITS: u32 = 13;
    const INVALID: u16 = 0;
    /// Rows lost in transmission are tolerated up to this share of the strip.
    const MAX_DAMAGED_SHARE: usize = 10;

    /// Maps the next 13 bits to `length << 12 | run`.
    type RunTable = Vec<u16>;

    static WHITE_RUNS: LazyLock<RunTable> = LazyLock::new(|| build_table(WHITE_CODES));
    static BLACK_RUNS: LazyLock<RunTable> = LazyLock::new(|| build_table(BLACK_CODES));

    fn build_table(codes: &str) -> RunTable {
        let mut table = vec![INVALID; 1 << LOOKUP_BITS];
        let runs = (0..64).chain((64..=1728).step_by(64));
        let long_runs = (1792..=2560).step_by(64);
        let all = codes
            .split(' ')
            .zip(runs)
            .chain(LONG_MAKEUP_CODES.split(' ').zip(long_runs));
        for (code, run) in all {
            let length = code.len() as u32;
            let value = code
                .bytes()
                .fold(0usize, |v, b| v << 1 | usize::from(b == b'1'));
            let free_bits = LOOKUP_BITS - length;
            let first = value << free_bits;
            table[first..first + (1 << free_bits)].fill((length as u16) << 12 | run as u16);
        }
        table
    }

    struct Bits<'a> {
        data: &'a [u8],
        pos: usize,
    }

    impl Bits<'_> {
        /// Next `count` (at most 24) bits; reads as zero past the end.
        fn peek(&self, count: u32) -> u32 {
            let first = self.pos / 8;
            let word = (0..4).fold(0u32, |w, i| {
                w << 8 | u32::from(self.data.get(first + i).copied().unwrap_or(0))
            });
            (word << (self.pos % 8)) >> (32 - count)
        }

        fn skip(&mut self, count: u32) -> Option<()> {
            self.pos += count as usize;
            (self.pos <= self.data.len() * 8).then_some(())
        }

        fn at_end(&self) -> bool {
            self.pos >= self.data.len() * 8
        }

        /// Consumes fill bits plus an end-of-line code (eleven or more zeros and a one).
        fn take_eol(&mut self) -> bool {
            if self.peek(11) != 0 {
                return false;
            }
            let mut pos = self.pos + 11;
            while pos < self.data.len() * 8 {
                if self.data[pos / 8] >> (7 - pos % 8) & 1 == 1 {
                    self.pos = pos + 1;
                    return true;
                }
                pos += 1;
            }
            false
        }

        /// Moves to the next end-of-line code without consuming it.
        fn seek_eol(&mut self) -> bool {
            while !self.at_end() {
                if self.peek(12) == 1 {
                    return true;
                }
                self.pos += 1;
            }
            false
        }

        fn run(&mut self, black: bool) -> Option<usize> {
            let table: &RunTable = if black { &BLACK_RUNS } else { &WHITE_RUNS };
            let mut total = 0usize;
            loop {
                let entry = table[self.peek(LOOKUP_BITS) as usize];
                if entry == INVALID {
                    return None;
                }
                self.skip(u32::from(entry >> 12))?;
                let run = usize::from(entry & 0x0FFF);
                total += run;
                if run < 64 {
                    return Some(total);
                }
            }
        }
    }

    /// Columns where the colour changes, starting from white. Zero-length runs cancel out, so the
    /// list only holds real changing elements as T.4 defines them for reference rows.
    type Changes = Vec<usize>;

    fn push_change(row: &mut Changes, column: usize) {
        if row.last() == Some(&column) {
            row.pop();
        } else {
            row.push(column);
        }
    }

    pub fn decode(
        data: &[u8],
        width: usize,
        rows: usize,
        scheme: Scheme,
    ) -> Result<Bitmap, Damaged> {
        let stride = width.div_ceil(8);
        let mut bitmap = Bitmap {
            rows: vec![0; stride * rows],
            damaged_rows: 0,
        };
        let mut bits = Bits { data, pos: 0 };
        let mut reference = Changes::new();
        // After a damaged row, two-dimensional rows are unusable until the next plain row.
        let mut reference_lost = false;

        for (row, out) in bitmap.rows.chunks_exact_mut(stride).enumerate() {
            let decoded = match scheme {
                Scheme::ModifiedHuffman => {
                    bits.pos = bits.pos.next_multiple_of(8);
                    row_1d(&mut bits, width)
                }
                Scheme::Group4 => row_2d(&mut bits, width, &reference),
                Scheme::Group3 { two_dimensional } => {
                    let has_eol = bits.take_eol();
                    let plain = !two_dimensional || (bits.peek(1) == 1 && bits.skip(1).is_some());
                    if two_dimensional && !plain {
                        bits.pos += 1;
                    }
                    if has_eol && bits.peek(12) == 1 {
                        // Consecutive end-of-line codes: the sender finished early.
                        None
                    } else if plain {
                        row_1d(&mut bits, width)
                    } else if reference_lost {
                        None
                    } else {
                        row_2d(&mut bits, width, &reference)
                    }
                }
            };
            match decoded {
                Some(changes) => {
                    reference = changes;
                    reference_lost = false;
                }
                None => {
                    let can_resync = matches!(scheme, Scheme::Group3 { .. }) && bits.seek_eol();
                    bitmap.damaged_rows += if can_resync { 1 } else { rows - row };
                    if bitmap.damaged_rows * MAX_DAMAGED_SHARE > rows {
                        return Err(Damaged { row });
                    }
                    if !can_resync {
                        break;
                    }
                    reference_lost = true;
                }
            }
            paint(out, width, &reference);
        }
        Ok(bitmap)
    }

    fn row_1d(bits: &mut Bits<'_>, width: usize) -> Option<Changes> {
        let mut changes = Changes::new();
        let (mut column, mut black) = (0usize, false);
        while column < width {
            column += bits.run(black)?;
            if column > width {
                return None;
            }
            if column < width {
                push_change(&mut changes, column);
            }
            black = !black;
        }
        Some(changes)
    }

    fn row_2d(bits: &mut Bits<'_>, width: usize, reference: &[usize]) -> Option<Changes> {
        let mut changes = Changes::new();
        // `None` is the imaginary white element before the first column.
        let mut a0: Option<usize> = None;
        let mut black = false;
        let mut idx = 0usize;
        while a0.is_none_or(|a| a < width) {
            // b1: first change right of a0 whose new colour is the opposite of the current one.
            let right_of_a0 = |c: usize| a0.is_none_or(|a| c > a);
            while idx > 0 && right_of_a0(reference[idx - 1]) {
                idx -= 1;
            }
            while idx < reference.len() && (!right_of_a0(reference[idx]) || (idx % 2 == 1) != black)
            {
                idx += 1;
            }
            let b1 = reference.get(idx).copied().unwrap_or(width);
            let b2 = reference.get(idx + 1).copied().unwrap_or(width);

            let window = bits.peek(7);
            let (length, offset) = match window {
                _ if window >> 6 == 0b1 => (1, 0),
                _ if window >> 4 == 0b011 => (3, 1),
                _ if window >> 4 == 0b010 => (3, -1),
                _ if window >> 4 == 0b001 => {
                    bits.skip(3)?;
                    let first = a0.unwrap_or(0) + bits.run(black)?;
                    let second = first + bits.run(!black)?;
                    if second > width {
                        return None;
                    }
                    for column in [first, second] {
                        if column < width {
                            push_change(&mut changes, column);
                        }
                    }
                    a0 = Some(second);
                    continue;
                }
                _ if window >> 3 == 0b0001 => {
                    bits.skip(4)?;
                    a0 = Some(b2);
                    continue;
                }
                _ if window >> 1 == 0b000011 => (6, 2),
                _ if window >> 1 == 0b000010 => (6, -2),
                0b0000011 => (7, 3),
                0b0000010 => (7, -3),
                // End of block, uncompressed mode or noise.
                _ => return None,
            };
            bits.skip(length)?;
            let a1 = b1.checked_add_signed(offset)?;
            if a1 > width || a0.is_some_and(|a| a1 < a) {
                return None;
            }
            if a1 < width {
                push_change(&mut changes, a1);
            }
            a0 = Some(a1);
            black = !black;
        }
        Some(changes)
    }

    fn paint(out: &mut [u8], width: usize, changes: &[usize]) {
        for run in changes.chunks(2) {
            let end = run.get(1).copied().unwrap_or(width);
            for column in run[0]..end {
                out[column / 8] |= 0x80 >> (column % 8);
            }
        }
    }
}

// ---------------------------------------------------------------------------------------------
// TIFF container
// ---------------------------------------------------------------------------------------------

/// Reads every page of a TIFF file. The directory walk, sample layouts and colour conversion live
/// here; the `tiff` crate only serves as the LZW, Deflate, PackBits and JPEG codec because version
/// 0.9 has no palette, fax, gray+alpha or subsampled layouts and reads one image at a time.
mod tiff_container {
    use std::borrow::Cow;
    use std::collections::{BTreeMap, HashSet};
    use std::io::Cursor;
    use std::panic::{AssertUnwindSafe, catch_unwind};

    use image::metadata::Orientation;
    use image::{DynamicImage, RgbImage};
    use udfora_core::{
        Diagnostic, DiagnosticCategory, DiagnosticCollector, DiagnosticSeverity, SecurityLimits,
    };

    use super::{
        Density, PageGeometry, bilingual, ccitt, check_pixels, limit_exceeded, over_white,
        walk_jpeg,
    };
    use crate::error::{ConvertError, Result};

    mod tag {
        pub const NEW_SUBFILE_TYPE: u16 = 254;
        pub const WIDTH: u16 = 256;
        pub const HEIGHT: u16 = 257;
        pub const BITS_PER_SAMPLE: u16 = 258;
        pub const COMPRESSION: u16 = 259;
        pub const PHOTOMETRIC: u16 = 262;
        pub const FILL_ORDER: u16 = 266;
        pub const STRIP_OFFSETS: u16 = 273;
        pub const ORIENTATION: u16 = 274;
        pub const SAMPLES_PER_PIXEL: u16 = 277;
        pub const ROWS_PER_STRIP: u16 = 278;
        pub const STRIP_BYTE_COUNTS: u16 = 279;
        pub const X_RESOLUTION: u16 = 282;
        pub const Y_RESOLUTION: u16 = 283;
        pub const PLANAR_CONFIGURATION: u16 = 284;
        pub const T4_OPTIONS: u16 = 292;
        pub const RESOLUTION_UNIT: u16 = 296;
        pub const PREDICTOR: u16 = 317;
        pub const COLOR_MAP: u16 = 320;
        pub const TILE_WIDTH: u16 = 322;
        pub const TILE_HEIGHT: u16 = 323;
        pub const TILE_OFFSETS: u16 = 324;
        pub const TILE_BYTE_COUNTS: u16 = 325;
        pub const EXTRA_SAMPLES: u16 = 338;
        pub const SAMPLE_FORMAT: u16 = 339;
        pub const JPEG_TABLES: u16 = 347;
    }

    const MAX_DIRECTORY_ENTRIES: u64 = 4_096;
    /// 32 Mpx in 256x1 px tiles stays below this; real files need a few thousand.
    const MAX_CHUNKS: usize = 200_000;
    const MAX_SAMPLES_PER_PIXEL: usize = 8;

    fn damaged(
        page: usize,
        en: impl std::fmt::Display,
        tr: impl std::fmt::Display,
    ) -> ConvertError {
        bilingual(
            format!("TIFF page {page} is damaged or incomplete: {en}"),
            format!("{page}. TIFF sayfası bozuk veya eksik: {tr}"),
        )
    }

    fn unsupported(
        page: usize,
        en: impl std::fmt::Display,
        tr: impl std::fmt::Display,
    ) -> ConvertError {
        bilingual(
            format!(
                "TIFF page {page} uses {en}, which Udfora cannot read; nothing was converted. Save the file as PDF, PNG or LZW/Group 4 TIFF and try again."
            ),
            format!(
                "{page}. TIFF sayfası {tr} kullanıyor; Udfora bunu okuyamadığı için dosya dönüştürülmedi. Dosyayı PDF, PNG veya LZW/Group 4 TIFF olarak kaydedip yeniden deneyin."
            ),
        )
    }

    fn compression_name(code: u16) -> &'static str {
        match code {
            1 => "uncompressed",
            2 => "CCITT Modified Huffman",
            3 => "CCITT Group 3",
            4 => "CCITT Group 4",
            5 => "LZW",
            6 => "old-style JPEG",
            7 => "JPEG",
            8 | 32946 => "Deflate",
            9 | 10 | 34661 => "JBIG",
            32771 => "CCITT RLE (word-aligned)",
            32773 => "PackBits",
            33003 | 33005 | 34712 => "JPEG 2000",
            34676 | 34677 => "SGI LogLuv",
            34887 => "LERC",
            34925 => "LZMA",
            50000 => "Zstandard",
            50001 => "WebP",
            50002 | 52546 => "JPEG XL",
            _ => "unknown",
        }
    }

    // -- Byte access ---------------------------------------------------------------------------

    #[derive(Clone, Copy)]
    struct File<'a> {
        data: &'a [u8],
        big_endian: bool,
        big_tiff: bool,
    }

    impl<'a> File<'a> {
        fn new(data: &'a [u8]) -> Option<(Self, u64)> {
            let big_endian = match data.get(..2)? {
                b"II" => false,
                b"MM" => true,
                _ => return None,
            };
            let mut file = Self {
                data,
                big_endian,
                big_tiff: false,
            };
            match file.uint(2, 2)? {
                42 => Some((file, file.uint(4, 4)?)),
                43 if file.uint(4, 2)? == 8 => {
                    file.big_tiff = true;
                    Some((file, file.uint(8, 8)?))
                }
                _ => None,
            }
        }

        fn slice(&self, at: u64, len: u64) -> Option<&'a [u8]> {
            let start = usize::try_from(at).ok()?;
            let end = start.checked_add(usize::try_from(len).ok()?)?;
            self.data.get(start..end)
        }

        fn uint(&self, at: u64, size: u64) -> Option<u64> {
            Some(read_uint(self.slice(at, size)?, self.big_endian))
        }
    }

    fn read_uint(bytes: &[u8], big_endian: bool) -> u64 {
        let push = |v: u64, b: &u8| v << 8 | u64::from(*b);
        if big_endian {
            bytes.iter().fold(0, push)
        } else {
            bytes.iter().rev().fold(0, push)
        }
    }

    // -- Directories ---------------------------------------------------------------------------

    struct Entry<'a> {
        kind: u16,
        payload: &'a [u8],
    }

    struct Directory<'a> {
        file: File<'a>,
        entries: BTreeMap<u16, Entry<'a>>,
    }

    impl<'a> Directory<'a> {
        /// Returns the directory at `offset` and the offset of the next one (0 for the last).
        fn read(file: File<'a>, offset: u64, page: usize) -> Result<(Self, u64)> {
            let broken = || {
                damaged(
                    page,
                    "its page directory lies outside the file",
                    "sayfa dizini dosyanın dışında kalıyor",
                )
            };
            let (count_size, entry_size, inline) = if file.big_tiff {
                (8, 20, 8)
            } else {
                (2, 12, 4)
            };
            let count = file.uint(offset, count_size).ok_or_else(broken)?;
            if count > MAX_DIRECTORY_ENTRIES {
                return Err(limit_exceeded(format!(
                    "TIFF page {page} declares {count} directory entries (limit {MAX_DIRECTORY_ENTRIES})"
                )));
            }
            let table = offset + count_size;
            let mut entries = BTreeMap::new();
            for i in 0..count {
                let at = table + i * entry_size;
                let id = file.uint(at, 2).ok_or_else(broken)? as u16;
                let kind = file.uint(at + 2, 2).ok_or_else(broken)? as u16;
                let values = file.uint(at + 4, inline).ok_or_else(broken)?;
                let Some(size) = type_size(kind).and_then(|s| values.checked_mul(s)) else {
                    continue;
                };
                let value_at = at + 4 + inline;
                let payload = if size <= inline {
                    file.slice(value_at, size)
                } else {
                    file.uint(value_at, inline)
                        .and_then(|target| file.slice(target, size))
                };
                // A tag pointing outside the file only matters if the page needs it.
                if let Some(payload) = payload {
                    entries.insert(id, Entry { kind, payload });
                }
            }
            let next = file
                .uint(table + count * entry_size, inline)
                .unwrap_or_default();
            Ok((Self { file, entries }, next))
        }

        /// Unsigned integer values of a tag, refusing lists longer than `max`.
        fn uints(&self, id: u16, max: usize) -> Option<Vec<u64>> {
            let entry = self.entries.get(&id)?;
            if !matches!(entry.kind, 1 | 3 | 4 | 13 | 16) {
                return None;
            }
            let size = type_size(entry.kind)? as usize;
            if entry.payload.len() / size > max {
                return None;
            }
            Some(
                entry
                    .payload
                    .chunks_exact(size)
                    .map(|b| read_uint(b, self.file.big_endian))
                    .collect(),
            )
        }

        fn uint(&self, id: u16) -> Option<u64> {
            self.uints(id, usize::MAX)?.first().copied()
        }

        fn u16_or(&self, id: u16, default: u16) -> u16 {
            self.uint(id)
                .and_then(|v| u16::try_from(v).ok())
                .unwrap_or(default)
        }

        fn rational(&self, id: u16) -> Option<f64> {
            let entry = self.entries.get(&id).filter(|e| e.kind == 5)?;
            let numerator = read_uint(entry.payload.get(..4)?, self.file.big_endian);
            let denominator = read_uint(entry.payload.get(4..8)?, self.file.big_endian);
            (denominator != 0).then(|| numerator as f64 / denominator as f64)
        }

        fn density(&self) -> Option<Density> {
            let (x, y) = (
                self.rational(tag::X_RESOLUTION)?,
                self.rational(tag::Y_RESOLUTION)?,
            );
            match self.u16_or(tag::RESOLUTION_UNIT, 2) {
                2 => Density::new(x, y, true),
                3 => Density::new(x * 2.54, y * 2.54, true),
                _ => Density::new(x, y, false),
            }
        }
    }

    fn type_size(kind: u16) -> Option<u64> {
        match kind {
            1 | 2 | 6 | 7 => Some(1),
            3 | 8 => Some(2),
            4 | 9 | 11 | 13 => Some(4),
            5 | 10 | 12 | 16..=18 => Some(8),
            _ => None,
        }
    }

    /// Density stored in an EXIF block, which is a small TIFF file of its own.
    pub fn exif_density(exif: &[u8]) -> Option<Density> {
        let exif = exif.strip_prefix(b"Exif\0\0").unwrap_or(exif);
        let (file, offset) = File::new(exif)?;
        Directory::read(file, offset, 1).ok()?.0.density()
    }

    // -- Pages ---------------------------------------------------------------------------------

    #[derive(Debug, Clone, Copy, PartialEq)]
    enum Ink {
        Gray { zero_is_white: bool },
        Rgb,
        Palette,
        Cmyk,
    }

    impl Ink {
        fn channels(self) -> usize {
            match self {
                Self::Gray { .. } | Self::Palette => 1,
                Self::Rgb => 3,
                Self::Cmyk => 4,
            }
        }
    }

    #[derive(Debug, Clone, Copy, PartialEq)]
    enum Alpha {
        Premultiplied,
        Straight,
    }

    struct Page<'a> {
        /// 1-based number shown to the user.
        number: usize,
        width: usize,
        height: usize,
        bits: u16,
        samples: usize,
        planar: bool,
        compression: u16,
        photometric: u16,
        predictor: u16,
        lsb_first: bool,
        t4_options: u16,
        ink: Ink,
        alpha: Option<Alpha>,
        color_map: Vec<u64>,
        jpeg_tables: Option<&'a [u8]>,
        orientation: Orientation,
        density: Option<Density>,
        chunk_width: usize,
        chunk_height: usize,
        tiled: bool,
        chunks: Vec<&'a [u8]>,
        file: File<'a>,
    }

    pub struct TiffDocument<'a> {
        pages: Vec<Page<'a>>,
    }

    pub fn open<'a>(
        bytes: &'a [u8],
        limits: &SecurityLimits,
        diagnostics: &mut DiagnosticCollector,
    ) -> Result<TiffDocument<'a>> {
        let Some((file, mut offset)) = File::new(bytes) else {
            return Err(damaged(
                1,
                "the TIFF header is invalid",
                "TIFF başlığı geçersiz",
            ));
        };
        let mut seen = HashSet::new();
        let mut pages: Vec<Page<'a>> = Vec::new();
        let mut thumbnails = 0usize;
        while offset != 0 {
            if !seen.insert(offset) {
                return Err(limit_exceeded(
                    "TIFF page directories point back at each other in a loop".to_string(),
                ));
            }
            if seen.len() > limits.max_pdf_pages {
                return Err(limit_exceeded(format!(
                    "TIFF page count exceeds limit {}",
                    limits.max_pdf_pages
                )));
            }
            let number = pages.len() + 1;
            let (directory, next) = Directory::read(file, offset, number)?;
            if is_thumbnail(&directory, pages.last()) {
                thumbnails += 1;
            } else {
                pages.push(Page::new(&directory, number, limits, diagnostics)?);
            }
            offset = next;
        }
        if pages.is_empty() {
            return Err(damaged(1, "the file has no pages", "dosyada sayfa yok"));
        }
        if thumbnails > 0 {
            diagnostics.push(Diagnostic::new(
                "tiff.thumbnails_skipped",
                DiagnosticSeverity::Info,
                DiagnosticCategory::Fidelity,
                "document",
                format!(
                    "{thumbnails} reduced-size preview or mask image(s) stored next to full pages were not added as pages."
                ),
                format!(
                    "Tam sayfaların yanında saklanan {thumbnails} küçültülmüş önizleme veya maske görseli ayrı sayfa olarak eklenmedi."
                ),
            ));
        }
        Ok(TiffDocument { pages })
    }

    /// A directory flagged as reduced-size or mask is skipped only when it really is a smaller or
    /// equal-shaped companion of the page before it; some scanners set the flag on real pages.
    fn is_thumbnail(directory: &Directory<'_>, previous: Option<&Page<'_>>) -> bool {
        let flags = directory.uint(tag::NEW_SUBFILE_TYPE).unwrap_or(0);
        let (Some(page), Some(w), Some(h)) = (
            previous,
            directory.uint(tag::WIDTH),
            directory.uint(tag::HEIGHT),
        ) else {
            return false;
        };
        let (pw, ph) = (page.width as f64, page.height as f64);
        let (w, h) = (w as f64, h as f64);
        let same_shape = h > 0.0 && ((w / h) / (pw / ph) - 1.0).abs() < 0.05;
        let reduced = flags & 1 != 0 && w < pw && h < ph;
        let mask = flags & 4 != 0;
        same_shape && (reduced || mask)
    }

    impl<'a> Page<'a> {
        fn new(
            directory: &Directory<'a>,
            number: usize,
            limits: &SecurityLimits,
            diagnostics: &mut DiagnosticCollector,
        ) -> Result<Self> {
            let missing = |name: &str| {
                damaged(
                    number,
                    format!("the {name} tag is missing or invalid"),
                    format!("{name} etiketi eksik veya geçersiz"),
                )
            };
            let size = |id: u16, name: &str| {
                directory
                    .uint(id)
                    .and_then(|v| u32::try_from(v).ok())
                    .ok_or_else(|| missing(name))
            };
            let (width, height) = (
                size(tag::WIDTH, "ImageWidth")?,
                size(tag::HEIGHT, "ImageLength")?,
            );
            check_pixels(width, height, limits)?;

            let compression = directory.u16_or(tag::COMPRESSION, 1);
            if !matches!(compression, 1..=5 | 7 | 8 | 32773 | 32946) {
                let name = compression_name(compression);
                return Err(unsupported(
                    number,
                    format!("{name} compression (code {compression})"),
                    format!("{name} sıkıştırması (kod {compression})"),
                ));
            }
            let fax = matches!(compression, 2..=4);

            let samples = usize::from(directory.u16_or(tag::SAMPLES_PER_PIXEL, 1));
            if samples == 0 || samples > MAX_SAMPLES_PER_PIXEL {
                return Err(unsupported(
                    number,
                    format!("{samples} samples per pixel"),
                    format!("piksel başına {samples} örnek"),
                ));
            }
            let depths = directory
                .uints(tag::BITS_PER_SAMPLE, MAX_SAMPLES_PER_PIXEL)
                .unwrap_or_else(|| vec![1]);
            let bits = depths[0] as u16;
            if depths.iter().any(|&d| d != depths[0]) || !matches!(bits, 1 | 2 | 4 | 8 | 16) {
                return Err(unsupported(
                    number,
                    format!("a bit depth of {depths:?}"),
                    format!("{depths:?} bit derinliği"),
                ));
            }
            let formats = directory
                .uints(tag::SAMPLE_FORMAT, MAX_SAMPLES_PER_PIXEL)
                .unwrap_or_default();
            if formats.iter().any(|&f| f != 1 && f != 4) {
                return Err(unsupported(
                    number,
                    "signed or floating-point samples",
                    "işaretli veya kayan noktalı örnek değerleri",
                ));
            }
            if (fax && (bits != 1 || samples != 1)) || (compression == 7 && bits != 8) {
                return Err(damaged(
                    number,
                    "its bit depth does not match its compression",
                    "bit derinliği sıkıştırma türüyle uyuşmuyor",
                ));
            }

            let photometric = match directory.uint(tag::PHOTOMETRIC) {
                Some(value) => value as u16,
                // libtiff reads fax pages without this tag as black on white as well.
                None if fax => 0,
                None => return Err(missing("PhotometricInterpretation")),
            };
            let ink = match photometric {
                0 | 1 => Ink::Gray {
                    zero_is_white: photometric == 0,
                },
                2 => Ink::Rgb,
                3 if bits <= 8 && compression != 7 => Ink::Palette,
                5 => Ink::Cmyk,
                // The JPEG codec already converts YCbCr to RGB.
                6 if compression == 7 => Ink::Rgb,
                other => {
                    return Err(unsupported(
                        number,
                        format!(
                            "colour model {other} with {} data",
                            compression_name(compression)
                        ),
                        format!(
                            "{} verisiyle {other} numaralı renk modelini",
                            compression_name(compression)
                        ),
                    ));
                }
            };
            if samples < ink.channels() {
                return Err(missing("SamplesPerPixel"));
            }
            let color_map = if ink == Ink::Palette {
                directory
                    .uints(tag::COLOR_MAP, 3 << 8)
                    .filter(|m| m.len() == 3 << bits)
                    .ok_or_else(|| missing("ColorMap"))?
            } else {
                Vec::new()
            };

            let extra = directory
                .uints(tag::EXTRA_SAMPLES, MAX_SAMPLES_PER_PIXEL)
                .unwrap_or_default();
            let alpha = (samples > ink.channels() && compression != 7)
                .then(|| match extra.first() {
                    Some(1) => Some(Alpha::Premultiplied),
                    Some(2) => Some(Alpha::Straight),
                    _ => None,
                })
                .flatten();
            if samples > ink.channels() + usize::from(alpha.is_some()) {
                diagnostics.push(Diagnostic::new(
                    "tiff.extra_channel_ignored",
                    DiagnosticSeverity::Warning,
                    DiagnosticCategory::Fidelity,
                    format!("pages[{}]", number - 1),
                    format!(
                        "TIFF page {number} stores extra channels besides colour and transparency (for example spot colours); they were not converted. Compare the page with the original."
                    ),
                    format!(
                        "{number}. TIFF sayfası renk ve saydamlık dışında ek kanallar (örneğin özel baskı renkleri) içeriyor; bunlar dönüştürülmedi. Sayfayı özgün belgeyle karşılaştırın."
                    ),
                ));
            }

            let planar = directory.u16_or(tag::PLANAR_CONFIGURATION, 1) == 2 && samples > 1;
            if planar && compression == 7 {
                return Err(unsupported(
                    number,
                    "JPEG data split into colour planes",
                    "renk düzlemlerine ayrılmış JPEG verisi",
                ));
            }
            let predictor = directory.u16_or(tag::PREDICTOR, 1);
            if !matches!(predictor, 1 | 2) || (predictor == 2 && bits < 8) {
                return Err(unsupported(
                    number,
                    format!("predictor {predictor} with {bits}-bit samples"),
                    format!("{bits} bit örneklerle {predictor} numaralı öngörücüyü"),
                ));
            }

            let tiled = directory.entries.contains_key(&tag::TILE_OFFSETS);
            let (chunk_width, chunk_height) = if tiled {
                (
                    size(tag::TILE_WIDTH, "TileWidth")?,
                    size(tag::TILE_HEIGHT, "TileLength")?,
                )
            } else {
                let rows = directory
                    .uint(tag::ROWS_PER_STRIP)
                    .filter(|&r| r > 0)
                    .map_or(height, |r| r.min(u64::from(height)) as u32);
                (width, rows)
            };
            if chunk_width == 0
                || chunk_height == 0
                || u64::from(chunk_width) * u64::from(chunk_height) > limits.max_image_pixels
            {
                return Err(missing("TileWidth/TileLength"));
            }
            let planes = if planar { samples } else { 1 };
            let count = (width.div_ceil(chunk_width) as usize)
                * (height.div_ceil(chunk_height) as usize)
                * planes;
            if count > MAX_CHUNKS {
                return Err(limit_exceeded(format!(
                    "TIFF page {number} is split into {count} pieces (limit {MAX_CHUNKS})"
                )));
            }
            let chunks = chunk_data(directory, tiled, count).ok_or_else(|| {
                damaged(
                    number,
                    "part of its image data lies outside the file",
                    "görsel verisinin bir bölümü dosyanın dışında kalıyor",
                )
            })?;

            Ok(Self {
                number,
                width: width as usize,
                height: height as usize,
                bits,
                samples,
                planar,
                compression,
                photometric,
                predictor,
                lsb_first: directory.u16_or(tag::FILL_ORDER, 1) == 2,
                t4_options: directory.u16_or(tag::T4_OPTIONS, 0),
                ink,
                alpha,
                color_map,
                jpeg_tables: directory.entries.get(&tag::JPEG_TABLES).map(|e| e.payload),
                orientation: Orientation::from_exif(directory.u16_or(tag::ORIENTATION, 1) as u8)
                    .unwrap_or(Orientation::NoTransforms),
                density: directory.density(),
                chunk_width: chunk_width as usize,
                chunk_height: chunk_height as usize,
                tiled,
                chunks,
                file: directory.file,
            })
        }
    }

    /// Slices of the compressed strips or tiles, or `None` when any of them is not in the file.
    fn chunk_data<'a>(
        directory: &Directory<'a>,
        tiled: bool,
        count: usize,
    ) -> Option<Vec<&'a [u8]>> {
        let (offsets_tag, counts_tag) = if tiled {
            (tag::TILE_OFFSETS, tag::TILE_BYTE_COUNTS)
        } else {
            (tag::STRIP_OFFSETS, tag::STRIP_BYTE_COUNTS)
        };
        let file = directory.file;
        let offsets = directory.uints(offsets_tag, MAX_CHUNKS * MAX_SAMPLES_PER_PIXEL)?;
        let lengths = directory
            .uints(counts_tag, MAX_CHUNKS * MAX_SAMPLES_PER_PIXEL)
            .unwrap_or_default();
        if offsets.len() < count {
            return None;
        }
        offsets[..count]
            .iter()
            .enumerate()
            .map(|(i, &offset)| match lengths.get(i) {
                Some(&len) if len > 0 => file.slice(offset, len),
                // Old single-strip writers leave the length out; the data then runs to the end.
                _ if count == 1 => {
                    file.slice(offset, (file.data.len() as u64).checked_sub(offset)?)
                }
                _ => None,
            })
            .collect()
    }

    // -- Pixels --------------------------------------------------------------------------------

    impl TiffDocument<'_> {
        pub fn geometry(&self) -> Vec<PageGeometry> {
            self.pages
                .iter()
                .map(|p| {
                    PageGeometry::new((p.width as u32, p.height as u32), p.density, p.orientation)
                })
                .collect()
        }

        pub fn decode(
            &self,
            idx: usize,
            diagnostics: &mut DiagnosticCollector,
        ) -> Result<RgbImage> {
            let page = &self.pages[idx];
            let mut image = DynamicImage::ImageRgb8(page.to_rgb(&page.samples(diagnostics)?)?);
            image.apply_orientation(page.orientation);
            Ok(image.into_rgb8())
        }
    }

    impl Page<'_> {
        /// Channels copied out of the file: colour plus transparency, without unknown extras.
        fn kept_channels(&self) -> usize {
            self.ink.channels() + usize::from(self.alpha.is_some())
        }

        /// 8-bit interleaved samples of the whole page; palette indices stay as they are.
        fn samples(&self, diagnostics: &mut DiagnosticCollector) -> Result<Vec<u8>> {
            let kept = self.kept_channels();
            let mut out = vec![0u8; self.width * self.height * kept];
            let across = self.width.div_ceil(self.chunk_width);
            let down = self.height.div_ceil(self.chunk_height);
            let mut damaged_rows = 0usize;

            for (i, data) in self.chunks.iter().enumerate() {
                let (plane, position) = (i / (across * down), i % (across * down));
                let (cx, cy) = (
                    position % across * self.chunk_width,
                    position / across * self.chunk_height,
                );
                let visible_rows = self.chunk_height.min(self.height - cy);
                let visible_columns = self.chunk_width.min(self.width - cx);
                let stored_rows = if self.tiled {
                    self.chunk_height
                } else {
                    visible_rows
                };
                let stored_samples = if self.planar { 1 } else { self.samples };

                let raw = self.decompress(data, stored_rows, stored_samples, &mut damaged_rows)?;
                let stride =
                    (self.chunk_width * stored_samples * usize::from(self.bits)).div_ceil(8);
                let targets = if self.planar {
                    plane..plane + 1
                } else {
                    0..kept
                };

                for (row, line) in raw.chunks_exact(stride).take(visible_rows).enumerate() {
                    let start = ((cy + row) * self.width + cx) * kept;
                    for (column, pixel) in out[start..start + visible_columns * kept]
                        .chunks_exact_mut(kept)
                        .enumerate()
                    {
                        for target in targets.clone().filter(|&t| t < kept) {
                            let sample = if self.planar { 0 } else { target };
                            pixel[target] = self.sample(line, column * stored_samples + sample);
                        }
                    }
                }
            }
            if damaged_rows > 0 {
                self.report_damaged_rows(damaged_rows, diagnostics);
            }
            Ok(out)
        }

        /// One sample scaled to 8 bits.
        fn sample(&self, line: &[u8], idx: usize) -> u8 {
            match self.bits {
                8 => line[idx],
                16 if self.file.big_endian => line[idx * 2],
                16 => line[idx * 2 + 1],
                bits => {
                    let bits = usize::from(bits);
                    let position = idx * bits;
                    let max = (1u8 << bits) - 1;
                    let value = line[position / 8] >> (8 - bits - position % 8) & max;
                    if self.ink == Ink::Palette {
                        value
                    } else {
                        value * (255 / max)
                    }
                }
            }
        }

        fn to_rgb(&self, samples: &[u8]) -> Result<RgbImage> {
            let kept = self.kept_channels();
            // Some writers store 8-bit values in the 16-bit colour table.
            let map_shift = if self.color_map.iter().any(|&v| v > 255) {
                8
            } else {
                0
            };
            let entries = self.color_map.len() / 3;
            let mut out = Vec::with_capacity(self.width * self.height * 3);
            for px in samples.chunks_exact(kept) {
                let rgb = match self.ink {
                    Ink::Gray { zero_is_white } => {
                        let v = if zero_is_white { 255 - px[0] } else { px[0] };
                        [v; 3]
                    }
                    Ink::Rgb => [px[0], px[1], px[2]],
                    Ink::Palette => {
                        let entry = usize::from(px[0]);
                        [0, 1, 2].map(|c| (self.color_map[c * entries + entry] >> map_shift) as u8)
                    }
                    Ink::Cmyk => {
                        let key = 255 - u16::from(px[3]);
                        [0, 1, 2].map(|c| ((255 - u16::from(px[c])) * key / 255) as u8)
                    }
                };
                out.extend(match self.alpha {
                    None => rgb,
                    Some(Alpha::Straight) => rgb.map(|c| over_white(c, px[kept - 1])),
                    Some(Alpha::Premultiplied) => rgb.map(|c| c.saturating_add(255 - px[kept - 1])),
                });
            }
            RgbImage::from_raw(self.width as u32, self.height as u32, out).ok_or_else(|| {
                damaged(
                    self.number,
                    "its pixel data does not match its size",
                    "piksel verisi sayfa boyutuyla uyuşmuyor",
                )
            })
        }

        fn report_damaged_rows(&self, rows: usize, diagnostics: &mut DiagnosticCollector) {
            // One bad line in a hundred is ordinary fax noise; more can hide text.
            let severity = if rows * 100 > self.height {
                DiagnosticSeverity::Error
            } else {
                DiagnosticSeverity::Warning
            };
            let (number, height) = (self.number, self.height);
            diagnostics.push(Diagnostic::new(
                "tiff.fax_rows_damaged",
                severity,
                DiagnosticCategory::Fidelity,
                format!("pages[{}]", number - 1),
                format!(
                    "{rows} of {height} scan lines on TIFF page {number} are damaged in the source fax and could not be recovered. Compare the page with the original."
                ),
                format!(
                    "{number}. TIFF sayfasındaki {height} tarama satırından {rows} tanesi kaynak faksta bozuk ve kurtarılamadı. Sayfayı özgün belgeyle karşılaştırın."
                ),
            ));
        }

        // -- Codecs ----------------------------------------------------------------------------

        /// Expands one strip or tile to `rows` packed rows with predictor and byte order resolved.
        fn decompress(
            &self,
            data: &[u8],
            rows: usize,
            samples: usize,
            damaged_rows: &mut usize,
        ) -> Result<Vec<u8>> {
            let stride = (self.chunk_width * samples * usize::from(self.bits)).div_ceil(8);
            let expected = stride * rows;
            let name = compression_name(self.compression);
            let broken = || {
                damaged(
                    self.number,
                    format!("its {name} data cannot be decoded completely"),
                    format!("{name} verisi eksiksiz çözülemiyor"),
                )
            };
            // The bit order flag describes the stored bytes, except inside JPEG streams.
            let data: Cow<'_, [u8]> = if self.lsb_first && self.compression != 7 {
                data.iter().map(|b| b.reverse_bits()).collect()
            } else {
                data.into()
            };

            let mut raw = match self.compression {
                1 => data.get(..expected).ok_or_else(broken)?.to_vec(),
                2..=4 => {
                    let scheme = match self.compression {
                        2 => ccitt::Scheme::ModifiedHuffman,
                        3 => ccitt::Scheme::Group3 {
                            two_dimensional: self.t4_options & 1 != 0,
                        },
                        _ => ccitt::Scheme::Group4,
                    };
                    let bitmap = ccitt::decode(&data, self.chunk_width, rows, scheme)
                        .map_err(|_| broken())?;
                    *damaged_rows += bitmap.damaged_rows;
                    bitmap.rows
                }
                7 => self.decode_jpeg(&data, rows).ok_or_else(broken)?,
                code => {
                    let codec = CodecJob {
                        compression: code,
                        photometric: 1,
                        samples: 1,
                        width: stride,
                        height: rows,
                        jpeg_tables: None,
                    };
                    codec.run(&data).ok_or_else(broken)?
                }
            };
            if raw.len() < expected {
                return Err(broken());
            }
            if self.predictor == 2 && self.compression != 7 {
                for line in raw.chunks_exact_mut(stride) {
                    undo_predictor(line, samples, self.bits, self.file.big_endian);
                }
            }
            Ok(raw)
        }

        fn decode_jpeg(&self, data: &[u8], rows: usize) -> Option<Vec<u8>> {
            let frame = walk_jpeg(data)?;
            // A mismatching frame would shear the picture; an oversized one is a memory bomb.
            if !frame.complete
                || frame.precision != 8
                || frame.width as usize != self.chunk_width
                || usize::from(frame.components) != self.samples
                || (frame.height as usize) < rows
                || frame.height as usize > self.chunk_height.next_multiple_of(16)
            {
                return None;
            }
            let mut raw = CodecJob {
                compression: 7,
                photometric: self.photometric,
                samples: self.samples,
                width: self.chunk_width,
                height: rows,
                jpeg_tables: self.jpeg_tables,
            }
            .run(data)?;
            if self.ink == Ink::Cmyk {
                // The codec returns Adobe-style inverted ink; TIFF stores plain ink amounts.
                raw.iter_mut().for_each(|v| *v = 255 - *v);
            }
            Some(raw)
        }
    }

    fn undo_predictor(line: &mut [u8], samples: usize, bits: u16, big_endian: bool) {
        if bits == 8 {
            for i in samples..line.len() {
                line[i] = line[i].wrapping_add(line[i - samples]);
            }
            return;
        }
        let read = |b: &[u8]| read_uint(b, big_endian) as u16;
        for i in (samples * 2..line.len()).step_by(2) {
            let left = i - samples * 2;
            let sum = read(&line[i..i + 2]).wrapping_add(read(&line[left..left + 2]));
            let bytes = if big_endian {
                sum.to_be_bytes()
            } else {
                sum.to_le_bytes()
            };
            line[i..i + 2].copy_from_slice(&bytes);
        }
    }

    /// Runs one compressed strip through the `tiff` crate by wrapping it in a one-strip TIFF whose
    /// size is known, so output length and memory use never depend on the untrusted data.
    struct CodecJob<'a> {
        compression: u16,
        photometric: u16,
        samples: usize,
        width: usize,
        height: usize,
        jpeg_tables: Option<&'a [u8]>,
    }

    impl CodecJob<'_> {
        fn run(&self, data: &[u8]) -> Option<Vec<u8>> {
            let wrapped = self.wrap(data)?;
            let decode = || {
                let decoder = tiff::decoder::Decoder::new(Cursor::new(&wrapped)).ok()?;
                let mut limits = tiff::decoder::Limits::default();
                limits.decoding_buffer_size = self.width * self.height * self.samples;
                limits.intermediate_buffer_size = data.len().max(1);
                match decoder.with_limits(limits).read_image().ok()? {
                    tiff::decoder::DecodingResult::U8(pixels) => Some(pixels),
                    _ => None,
                }
            };
            // The codecs parse hostile bytes; a panic in them must stay an ordinary failure.
            catch_unwind(AssertUnwindSafe(decode)).ok().flatten()
        }

        fn wrap(&self, data: &[u8]) -> Option<Vec<u8>> {
            const SHORT: u16 = 3;
            const LONG: u16 = 4;
            const UNDEFINED: u16 = 7;
            let tables = self.jpeg_tables.unwrap_or_default();
            let data_at = 8u32;
            let tables_at = data_at + u32::try_from(data.len()).ok()?;
            let directory_at = (tables_at + u32::try_from(tables.len()).ok()?).next_multiple_of(2);

            let mut entries: Vec<(u16, u16, u32, u32)> = vec![
                (tag::WIDTH, LONG, 1, u32::try_from(self.width).ok()?),
                (tag::HEIGHT, LONG, 1, u32::try_from(self.height).ok()?),
                (tag::BITS_PER_SAMPLE, SHORT, 1, 8),
                (tag::COMPRESSION, SHORT, 1, u32::from(self.compression)),
                (tag::PHOTOMETRIC, SHORT, 1, u32::from(self.photometric)),
                (tag::STRIP_OFFSETS, LONG, 1, data_at),
                (tag::SAMPLES_PER_PIXEL, SHORT, 1, self.samples as u32),
                (
                    tag::ROWS_PER_STRIP,
                    LONG,
                    1,
                    u32::try_from(self.height).ok()?,
                ),
                (tag::STRIP_BYTE_COUNTS, LONG, 1, data.len() as u32),
            ];
            if tables.len() > 4 {
                entries.push((tag::JPEG_TABLES, UNDEFINED, tables.len() as u32, tables_at));
            }

            let mut out = Vec::with_capacity(directory_at as usize + 6 + entries.len() * 12);
            out.extend(b"II*\0");
            out.extend(directory_at.to_le_bytes());
            out.extend(data);
            out.extend(tables);
            out.resize(directory_at as usize, 0);
            out.extend((entries.len() as u16).to_le_bytes());
            for (id, kind, count, value) in entries {
                out.extend(id.to_le_bytes());
                out.extend(kind.to_le_bytes());
                out.extend(count.to_le_bytes());
                out.extend(value.to_le_bytes());
            }
            out.extend([0; 4]);
            Some(out)
        }
    }
}
