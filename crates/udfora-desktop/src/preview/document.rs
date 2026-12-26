//! Opens the two sides of a preview and turns single pages into something Iced can draw.
//! Everything here is blocking work and runs on a background thread.

use std::collections::BTreeMap;
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::AtomicBool;

use iced::widget::image::Handle;
use udfora_convert::ConversionOptions;
use udfora_convert::external_renderer::convert_via_isolated_libreoffice;
use udfora_convert::parsers::raster::parse_raster_bytes;
use udfora_convert::prepare::prepare_for_local_renderer;
use udfora_core::io_safe::read_file_bounded;
use udfora_core::{
    ConversionMode, DiagnosticCollector, SafeZipArchive, SecurityLimits, SourceFormat,
    ZipEntryPolicy, detect_format_from_bytes_with_hint,
};
use udfora_document::{Block, Document, ImageElement, ImageResource, Inline};
use udfora_render::{
    PageComparison, PagePixels, PdfPreview, PreviewEngine, PreviewPage, compare_page_pixels,
    decode_preview_image_rgba, preview_image_size,
};
use udfora_udf::read_udf_bytes;

use crate::jobs::Output;

use super::fonts::ShapedMeasure;
use super::layout::{PageScene, SceneItem, lay_out};
use crate::text::{Failure, FailureKind};

/// Decoded pictures on one approximate page. Later ones are drawn as frames.
const MAX_SCENE_IMAGE_BYTES: usize = 48 * 1024 * 1024;
/// Resolution for comparing two page images; independent of the zoom on screen.
const COMPARE_PX: u32 = 1200;

/// One image that fills one page.
#[derive(Debug)]
struct PageImage {
    bytes: Vec<u8>,
    width_pt: f32,
    height_pt: f32,
}

#[derive(Debug)]
enum Content {
    Pdf(PdfPreview),
    Images(Vec<PageImage>),
    Scenes {
        pages: Vec<Arc<PageScene>>,
        resources: Vec<ImageResource>,
    },
}

/// A document with drawable pages.
#[derive(Debug)]
pub struct SideDocument {
    engine: PreviewEngine,
    content: Content,
    truncated: bool,
}

/// What opening a source document led to.
#[derive(Debug, Clone)]
pub enum SourceView {
    Pages(Arc<SideDocument>),
    /// Udfora has no page renderer of its own for this format.
    NoRenderer(SourceFormat),
}

#[derive(Debug, Clone)]
pub struct Tile {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
    pub handle: Handle,
}

#[derive(Debug, Clone)]
pub enum Drawing {
    /// Tiles in a coordinate system of `width` x `height` pixels.
    Raster {
        width: f32,
        height: f32,
        tiles: Vec<Tile>,
    },
    /// Positioned text and rules, with the pictures this page uses. A picture that could not be
    /// decoded is missing from the map and drawn as a frame.
    Scene {
        scene: Arc<PageScene>,
        images: BTreeMap<usize, Handle>,
    },
}

#[derive(Debug, Clone)]
pub struct PageContent {
    pub drawing: Drawing,
    pub bytes: usize,
}

impl PageContent {
    fn raster(page: PreviewPage) -> Self {
        let bytes = page.rgba.len();
        let (width, height) = (page.width as f32, page.height as f32);
        let tiles = page
            .into_tiles()
            .into_iter()
            .map(|t| Tile {
                x: t.x as f32,
                y: t.y as f32,
                width: t.width as f32,
                height: t.height as f32,
                handle: Handle::from_rgba(t.width, t.height, t.rgba),
            })
            .collect();
        Self {
            drawing: Drawing::Raster {
                width,
                height,
                tiles,
            },
            bytes,
        }
    }
}

impl SideDocument {
    pub fn engine(&self) -> PreviewEngine {
        self.engine
    }

    /// `true` when the preview stops before the end of the document.
    pub fn is_truncated(&self) -> bool {
        self.truncated
    }

    pub fn page_count(&self) -> usize {
        match &self.content {
            Content::Pdf(pdf) => pdf.page_count(),
            Content::Images(pages) => pages.len(),
            Content::Scenes { pages, .. } => pages.len(),
        }
    }

    /// Whether the pages are pictures of the original pages, so two sides can be compared.
    pub fn has_page_images(&self) -> bool {
        !matches!(self.content, Content::Scenes { .. })
    }

    /// Whether the drawing depends on the requested pixel size.
    pub fn is_resolution_dependent(&self) -> bool {
        self.has_page_images()
    }

    pub fn page_size_pt(&self, page: usize) -> Option<(f32, f32)> {
        match &self.content {
            Content::Pdf(pdf) => pdf.page_size_pt(page),
            Content::Images(pages) => pages.get(page).map(|p| (p.width_pt, p.height_pt)),
            Content::Scenes { pages, .. } => pages.get(page).map(|p| (p.width, p.height)),
        }
    }

    pub fn draw_page(
        &self,
        page: usize,
        max_px: u32,
        limits: &SecurityLimits,
    ) -> Result<PageContent, Failure> {
        let Content::Scenes { pages, resources } = &self.content else {
            return self
                .page_pixels(page, max_px, limits)
                .map(PageContent::raster);
        };
        let scene = pages.get(page).ok_or_else(missing_page)?.clone();
        let mut images = BTreeMap::new();
        let mut bytes = 0usize;
        for item in &scene.items {
            let SceneItem::Image { area, resource } = item else {
                continue;
            };
            if images.contains_key(resource) || bytes > MAX_SCENE_IMAGE_BYTES {
                continue;
            }
            // Twice the size in points is sharp on screen without decoding full scans.
            let target = (area.width.max(area.height) * 2.0) as u32;
            if let Some(source) = resources.get(*resource)
                && let Ok(decoded) = decode_preview_image_rgba(
                    &source.bytes,
                    page,
                    pages.len(),
                    target.min(udfora_render::PREVIEW_MAX_PX),
                    self.engine,
                    limits,
                )
            {
                bytes += decoded.rgba.len();
                images.insert(
                    *resource,
                    Handle::from_rgba(decoded.width, decoded.height, decoded.rgba),
                );
            }
        }
        Ok(PageContent {
            drawing: Drawing::Scene { scene, images },
            bytes: bytes + 1024,
        })
    }

    fn page_pixels(
        &self,
        page: usize,
        max_px: u32,
        limits: &SecurityLimits,
    ) -> Result<PreviewPage, Failure> {
        match &self.content {
            Content::Pdf(pdf) => pdf.render_page(page, max_px).map_err(|e| Failure::from(&e)),
            Content::Images(pages) => {
                let image = pages.get(page).ok_or_else(missing_page)?;
                decode_preview_image_rgba(
                    &image.bytes,
                    page,
                    pages.len(),
                    max_px,
                    self.engine,
                    limits,
                )
                .map_err(|e| Failure::from(&e))
            }
            Content::Scenes { .. } => Err(missing_page()),
        }
    }
}

fn missing_page() -> Failure {
    Failure::with_detail(FailureKind::Internal, "preview.page_out_of_range")
}

/// Compares one page of both sides. Only meaningful when both sides have page images.
pub fn compare_pages(
    source: &SideDocument,
    output: &SideDocument,
    page: usize,
    limits: &SecurityLimits,
) -> Result<PageComparison, Failure> {
    let a = source.page_pixels(page, COMPARE_PX, limits)?;
    let b = output.page_pixels(page, COMPARE_PX, limits)?;
    let pixels = |p: &PreviewPage| (p.width, p.height);
    let ((aw, ah), (bw, bh)) = (pixels(&a), pixels(&b));
    Ok(compare_page_pixels(
        PagePixels {
            width: aw,
            height: ah,
            rgba: &a.rgba,
        },
        PagePixels {
            width: bw,
            height: bh,
            rgba: &b.rgba,
        },
    ))
}

/// Opens the original document for viewing. The file is only read.
pub fn open_source(path: &Path, limits: &SecurityLimits) -> Result<SourceView, Failure> {
    let bytes =
        read_file_bounded(path, limits.max_compressed_bytes).map_err(|e| Failure::from(&e))?;
    let hint = path.extension().and_then(|e| e.to_str());
    let format =
        detect_format_from_bytes_with_hint(&bytes, hint, limits).map_err(|e| Failure::from(&e))?;
    let document = match format {
        SourceFormat::Pdf => open_pdf(bytes, PreviewEngine::HayroPdf, limits)?,
        SourceFormat::Png | SourceFormat::Jpeg | SourceFormat::Bmp | SourceFormat::Webp => {
            let (w, h) = preview_image_size(&bytes, PreviewEngine::RasterDecode, limits)
                .map_err(|e| Failure::from(&e))?;
            SideDocument {
                engine: PreviewEngine::RasterDecode,
                content: Content::Images(vec![PageImage {
                    bytes,
                    // Screen pixels are 1/96 inch, points are 1/72 inch.
                    width_pt: w as f32 * 0.75,
                    height_pt: h as f32 * 0.75,
                }]),
                truncated: false,
            }
        }
        SourceFormat::Tiff | SourceFormat::Heic => open_raster_pages(&bytes, format, limits)?,
        SourceFormat::Pages => match pages_preview_pdf(&bytes, limits)? {
            Some(pdf) => open_pdf(pdf, PreviewEngine::HayroPdf, limits)?,
            None => return Ok(SourceView::NoRenderer(format)),
        },
        _ => return Ok(SourceView::NoRenderer(format)),
    };
    Ok(SourceView::Pages(Arc::new(document)))
}

fn open_pdf(
    bytes: Vec<u8>,
    engine: PreviewEngine,
    limits: &SecurityLimits,
) -> Result<SideDocument, Failure> {
    Ok(SideDocument {
        engine,
        content: Content::Pdf(
            PdfPreview::open(bytes, engine, limits).map_err(|e| Failure::from(&e))?,
        ),
        truncated: false,
    })
}

/// Use the bounded converter for containers that need a separate decoder.
fn open_raster_pages(
    bytes: &[u8],
    format: SourceFormat,
    limits: &SecurityLimits,
) -> Result<SideDocument, Failure> {
    let options = ConversionOptions {
        mode: ConversionMode::VisualPreservation,
        limits: limits.clone(),
        ..ConversionOptions::default()
    };
    let mut diagnostics = DiagnosticCollector::new(limits.max_diagnostics);
    let document = parse_raster_bytes(bytes, format, &options, &mut diagnostics)
        .map_err(|e| Failure::from(&e))?;
    let placed = placed_images(&document.body);
    let sizes: Vec<(String, f32, f32)> = placed
        .iter()
        .map(|i| (i.resource_id.clone(), i.width_pt as f32, i.height_pt as f32))
        .collect();
    Ok(SideDocument {
        engine: PreviewEngine::RasterDecode,
        content: Content::Images(take_page_images(document.resources, sizes)),
        truncated: false,
    })
}

/// Apple Pages files carry a PDF of their pages, written by Pages itself.
fn pages_preview_pdf(bytes: &[u8], limits: &SecurityLimits) -> Result<Option<Vec<u8>>, Failure> {
    let archive = SafeZipArchive::from_bytes(bytes, limits, ZipEntryPolicy::AllowSubdirectories)
        .map_err(|e| Failure::from(&e))?;
    Ok(archive
        .get_bytes("QuickLook/Preview.pdf")
        .map(<[u8]>::to_vec))
}

/// Exports the source to PDF with the isolated local LibreOffice, at the user's request.
pub fn open_source_with_libreoffice(
    path: &Path,
    limits: &SecurityLimits,
    cancel: &Arc<AtomicBool>,
) -> Result<Arc<SideDocument>, Failure> {
    let bytes =
        read_file_bounded(path, limits.max_compressed_bytes).map_err(|e| Failure::from(&e))?;
    let hint = path.extension().and_then(|e| e.to_str());
    let format =
        detect_format_from_bytes_with_hint(&bytes, hint, limits).map_err(|e| Failure::from(&e))?;
    let mut diagnostics = DiagnosticCollector::new(limits.max_diagnostics);
    let prepared = prepare_for_local_renderer(&bytes, format, limits, &mut diagnostics)
        .map_err(|e| Failure::from(&e))?;
    let pdf = convert_via_isolated_libreoffice(&prepared, format, "pdf", limits, Some(cancel))
        .map_err(|e| Failure::from(&e))?;
    open_pdf(pdf, PreviewEngine::LibreOfficeOffline, limits).map(Arc::new)
}

/// Reads a written `.udf` back from disk, so the preview shows the file itself and not what the
/// converter meant to write.
pub fn open_output(
    output: &Output,
    limits: &SecurityLimits,
    cancel: &AtomicBool,
) -> Result<Arc<SideDocument>, Failure> {
    let document = read_udf_bytes(&output.read(limits)?, limits)
        .map_err(|e| Failure::from(&e))?
        .document;
    if let Some(sizes) = full_page_images(&document) {
        return Ok(Arc::new(SideDocument {
            engine: PreviewEngine::UdfEmbeddedPageImage,
            content: Content::Images(take_page_images(document.resources, sizes)),
            truncated: false,
        }));
    }
    let laid = lay_out(&document, &mut ShapedMeasure::default(), cancel)
        .ok_or_else(|| Failure::with_detail(FailureKind::Internal, "preview.layout_cancelled"))?;
    Ok(Arc::new(SideDocument {
        engine: PreviewEngine::UdforaUdfApproxLayout,
        truncated: laid.truncated,
        content: Content::Scenes {
            pages: laid.pages,
            resources: document.resources,
        },
    }))
}

/// Images in reading order, ignoring tables (page images never sit in one).
fn placed_images(blocks: &[Block]) -> Vec<&ImageElement> {
    blocks
        .iter()
        .filter_map(|b| match b {
            Block::Paragraph(p) => Some(&p.inlines),
            _ => None,
        })
        .flatten()
        .filter_map(|i| match i {
            Inline::Image(image) => Some(image),
            _ => None,
        })
        .collect()
}

/// Recognizes a document made in Visual Preservation mode: every page is exactly one image that
/// fills the printable area, and nothing else is on it.
fn full_page_images(document: &Document) -> Option<Vec<(String, f32, f32)>> {
    if !document.headers.is_empty() || !document.footers.is_empty() {
        return None;
    }
    let printable_width = document.page_layout.printable_width_pt();
    let printable_height = document.page_layout.printable_height_pt();
    let mut pages = Vec::new();
    for block in &document.body {
        match block {
            Block::PageBreak => {}
            Block::Paragraph(p) => {
                let mut images = p.inlines.iter().filter_map(|i| match i {
                    Inline::Image(image) => Some(image),
                    _ => None,
                });
                let (Some(image), None) = (images.next(), images.next()) else {
                    if p.plain_text().trim().is_empty() && p.inlines.len() <= 1 {
                        continue;
                    }
                    return None;
                };
                let fills = image.width_pt >= printable_width * 0.9
                    || image.height_pt >= printable_height * 0.9;
                if !fills || !p.plain_text().trim().is_empty() {
                    return None;
                }
                pages.push((
                    image.resource_id.clone(),
                    image.width_pt as f32,
                    image.height_pt as f32,
                ));
            }
            _ => return None,
        }
    }
    (!pages.is_empty()).then_some(pages)
}

fn take_page_images(
    mut resources: Vec<ImageResource>,
    pages: Vec<(String, f32, f32)>,
) -> Vec<PageImage> {
    let mut remaining: BTreeMap<String, usize> = BTreeMap::new();
    for (id, ..) in &pages {
        *remaining.entry(id.clone()).or_default() += 1;
    }
    pages
        .into_iter()
        .filter_map(|(id, width_pt, height_pt)| {
            let resource = resources.iter_mut().find(|r| r.id == id)?;
            let uses = remaining.get_mut(&id)?;
            *uses -= 1;
            // Identical pages share one resource; the bytes are only copied for those.
            let bytes = if *uses == 0 {
                std::mem::take(&mut resource.bytes)
            } else {
                resource.bytes.clone()
            };
            Some(PageImage {
                bytes,
                width_pt: width_pt.max(1.0),
                height_pt: height_pt.max(1.0),
            })
        })
        .collect()
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use std::io::{Cursor, Write};
    use udfora_document::{ImageAnchor, Paragraph};
    use udfora_udf::{UdfWriteOptions, write_udf_bytes};

    /// A white page with grey bars. Faint noise keeps it from looking like a ZIP bomb.
    pub fn png(width: u32, height: u32, shade: u8) -> Vec<u8> {
        let mut raw = Vec::new();
        let mut noise = 0x2545_F491u32;
        for y in 0..height {
            raw.push(0);
            let value = if y % 40 < 8 { shade } else { 252 };
            for _ in 0..width {
                noise ^= noise << 13;
                noise ^= noise >> 17;
                noise ^= noise << 5;
                raw.push(value + (noise & 3) as u8);
            }
        }
        let mut out = b"\x89PNG\r\n\x1a\n".to_vec();
        let mut header = Vec::new();
        header.extend_from_slice(&width.to_be_bytes());
        header.extend_from_slice(&height.to_be_bytes());
        header.extend_from_slice(&[8, 0, 0, 0, 0]);
        for (kind, data) in [
            (b"IHDR", header),
            (b"IDAT", zlib_stored(&raw)),
            (b"IEND", Vec::new()),
        ] {
            out.extend_from_slice(&(data.len() as u32).to_be_bytes());
            let mut chunk = kind.to_vec();
            chunk.extend_from_slice(&data);
            out.extend_from_slice(&chunk);
            out.extend_from_slice(&crc32(&chunk).to_be_bytes());
        }
        out
    }

    fn zlib_stored(raw: &[u8]) -> Vec<u8> {
        let mut out = vec![0x78, 0x01];
        let mut chunks = raw.chunks(65_535).peekable();
        while let Some(chunk) = chunks.next() {
            out.push(u8::from(chunks.peek().is_none()));
            out.extend_from_slice(&(chunk.len() as u16).to_le_bytes());
            out.extend_from_slice(&(!(chunk.len() as u16)).to_le_bytes());
            out.extend_from_slice(chunk);
        }
        let (mut a, mut b) = (1u32, 0u32);
        for byte in raw {
            a = (a + u32::from(*byte)) % 65_521;
            b = (b + a) % 65_521;
        }
        out.extend_from_slice(&((b << 16) | a).to_be_bytes());
        out
    }

    fn crc32(data: &[u8]) -> u32 {
        !data.iter().fold(!0u32, |mut crc, byte| {
            crc ^= u32::from(*byte);
            for _ in 0..8 {
                crc = if crc & 1 == 1 {
                    (crc >> 1) ^ 0xEDB8_8320
                } else {
                    crc >> 1
                };
            }
            crc
        })
    }

    pub fn write_udf(dir: &Path, name: &str, document: &Document) -> std::path::PathBuf {
        let out = write_udf_bytes(document, &UdfWriteOptions::default()).unwrap();
        let path = dir.join(name);
        std::fs::write(&path, out.archive_bytes).unwrap();
        path
    }

    pub fn page_image_document(shades: &[u8]) -> Document {
        let mut document = Document::default();
        let (w, h) = (
            document.page_layout.printable_width_pt(),
            document.page_layout.printable_height_pt(),
        );
        for (index, shade) in shades.iter().enumerate() {
            let id = document.add_resource_dedup(ImageResource {
                id: format!("page-{index}"),
                sha256_hex: format!("{shade:064}"),
                media_type: "image/png".to_string(),
                bytes: png(120, (120.0 * h / w) as u32, *shade),
                pixel_width: 120,
                pixel_height: (120.0 * h / w) as u32,
            });
            if index > 0 {
                document.body.push(Block::PageBreak);
            }
            document.body.push(Block::Paragraph(Paragraph {
                inlines: vec![Inline::Image(ImageElement {
                    resource_id: id,
                    width_pt: w.floor(),
                    height_pt: h.floor(),
                    anchor: ImageAnchor::Inline,
                    alt_text: None,
                })],
                ..Paragraph::default()
            }));
        }
        document
    }

    #[test]
    fn a_visual_udf_is_shown_from_its_own_page_images() {
        let dir = tempfile::tempdir().unwrap();
        let path = write_udf(dir.path(), "v.udf", &page_image_document(&[0, 90, 0]));
        let limits = SecurityLimits::default();
        let side = open_output(
            &Output::from_fixture(&path),
            &limits,
            &AtomicBool::new(false),
        )
        .unwrap();
        assert_eq!(side.engine(), PreviewEngine::UdfEmbeddedPageImage);
        assert_eq!(side.page_count(), 3);
        for page in 0..3 {
            let content = side.draw_page(page, 400, &limits).unwrap();
            assert!(matches!(content.drawing, Drawing::Raster { .. }), "{page}");
        }
        assert!(side.draw_page(3, 400, &limits).is_err());

        let same = compare_pages(&side, &side, 0, &limits).unwrap();
        assert!(
            matches!(same, PageComparison::Compared { changed_ratio, .. } if changed_ratio == 0.0)
        );
    }

    #[test]
    fn an_editable_udf_is_laid_out_and_says_so() {
        let dir = tempfile::tempdir().unwrap();
        let mut document = page_image_document(&[0]);
        document
            .body
            .push(Block::Paragraph(Paragraph::from_text("Ğİ şerhi")));
        let path = write_udf(dir.path(), "e.udf", &document);
        let limits = SecurityLimits::default();
        let side = open_output(
            &Output::from_fixture(&path),
            &limits,
            &AtomicBool::new(false),
        )
        .unwrap();
        assert_eq!(side.engine(), PreviewEngine::UdforaUdfApproxLayout);
        assert!(!side.has_page_images());
        let drawings: Vec<Drawing> = (0..side.page_count())
            .map(|p| side.draw_page(p, 400, &limits).unwrap().drawing)
            .collect();
        let has_text = drawings.iter().any(|d| match d {
            Drawing::Scene { scene, .. } => scene
                .items
                .iter()
                .any(|i| matches!(i, SceneItem::Text(t) if t.text.contains("Ğİ şerhi"))),
            Drawing::Raster { .. } => false,
        });
        assert!(has_text);
        assert!(
            drawings
                .iter()
                .any(|d| matches!(d, Drawing::Scene { images, .. } if images.len() == 1))
        );
    }

    #[test]
    fn heif_preview_respects_rotation_and_decoder_availability() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("Örnek.HEIF");
        std::fs::write(
            &path,
            include_bytes!("../../../../tests/fixtures/rotated.heic"),
        )
        .unwrap();
        let limits = SecurityLimits::default();
        let view = open_source(&path, &limits);
        if !cfg!(feature = "heic") {
            assert_eq!(view.unwrap_err().kind, FailureKind::Heic);
            return;
        }
        let SourceView::Pages(side) = view.unwrap() else {
            panic!("expected a photo");
        };
        assert_eq!(side.engine(), PreviewEngine::RasterDecode);
        assert_eq!(side.page_count(), 1);
        let (width, height) = side.page_size_pt(0).unwrap();
        assert!(height > width);
        let page = side.page_pixels(0, 480, &limits).unwrap();
        assert!(page.height > page.width);
    }

    #[test]
    fn sources_without_a_renderer_are_named_and_broken_ones_fail() {
        let dir = tempfile::tempdir().unwrap();
        let limits = SecurityLimits::default();
        let text = dir.path().join("not.txt");
        std::fs::write(&text, "Sentetik metin").unwrap();
        assert!(matches!(
            open_source(&text, &limits).unwrap(),
            SourceView::NoRenderer(SourceFormat::Txt)
        ));

        let picture = dir.path().join("belge.png");
        std::fs::write(&picture, png(96, 192, 0)).unwrap();
        let SourceView::Pages(side) = open_source(&picture, &limits).unwrap() else {
            panic!("PNG has page images");
        };
        assert_eq!(side.page_size_pt(0), Some((72.0, 144.0)));

        let broken = dir.path().join("bozuk.pdf");
        std::fs::write(&broken, b"%PDF-1.7 truncated").unwrap();
        assert_eq!(
            open_source(&broken, &limits).unwrap_err().kind,
            FailureKind::Damaged
        );
        assert_eq!(
            open_source(&dir.path().join("yok.pdf"), &limits)
                .unwrap_err()
                .kind,
            FailureKind::Missing
        );
    }

    #[test]
    fn a_pages_package_shows_the_pdf_that_pages_stored_in_it() {
        let limits = SecurityLimits::default();
        let package = |entries: &[(&str, &[u8])]| {
            let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
            for (name, content) in entries {
                zip.start_file(*name, zip::write::SimpleFileOptions::default())
                    .unwrap();
                zip.write_all(content).unwrap();
            }
            zip.finish().unwrap().into_inner()
        };
        let index = ("Index/Document.iwa", b"x".as_slice());
        let pdf = crate::jobs::tests::pdf_without_text();
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a.pages");

        std::fs::write(&path, package(&[index, ("QuickLook/Preview.pdf", &pdf)])).unwrap();
        let SourceView::Pages(side) = open_source(&path, &limits).unwrap() else {
            panic!("the stored PDF has pages");
        };
        assert_eq!(side.page_count(), 1);
        assert!(side.has_page_images());

        std::fs::write(&path, package(&[index])).unwrap();
        assert!(matches!(
            open_source(&path, &limits),
            Ok(SourceView::NoRenderer(SourceFormat::Pages))
        ));
    }
}
