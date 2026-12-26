use std::collections::{BTreeMap, HashMap, VecDeque};
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use lopdf::{
    DecompressError, Dictionary, Document as LopdfDoc, LoadOptions, Object, ObjectId, Stream,
};
use udfora_core::{
    ConversionMode, CoreError, Diagnostic, DiagnosticCategory, DiagnosticCollector,
    DiagnosticSeverity, SecurityLimits, SourceFormat,
};
use udfora_document::{
    Block, Document, Inline, PageOrientation, Paragraph, TextRun, UnsupportedElement,
};
use udfora_render::{HayroPdfRenderer, RenderError, compute_uyap_safe_dpi};

use crate::print_check::PrintCheck;

#[cfg(test)]
#[path = "../../../../tests/regression/print_glyph.rs"]
mod print_glyph;

use self::tokens::Operand;
use super::raster;
use crate::error::{ConvertError, Result};

/// Parses a PDF into the intermediate document model using the explicitly requested mode.
///
/// Never silently falls back from `Editable` to `VisualPreservation`.
pub fn parse_pdf_bytes(
    bytes: &[u8],
    mode: ConversionMode,
    visual_dpi: u16,
    limits: &SecurityLimits,
    diagnostics: &mut DiagnosticCollector,
) -> Result<Document> {
    parse_pdf_bytes_with_options(bytes, mode, visual_dpi, false, limits, None, diagnostics)
}

pub fn parse_pdf_bytes_with_options(
    bytes: &[u8],
    mode: ConversionMode,
    visual_dpi: u16,
    adaptive_uyap_dpi: bool,
    limits: &SecurityLimits,
    cancel_flag: Option<&Arc<AtomicBool>>,
    diagnostics: &mut DiagnosticCollector,
) -> Result<Document> {
    let options = crate::ConversionOptions {
        mode,
        visual_dpi,
        adaptive_visual_dpi: adaptive_uyap_dpi,
        limits: limits.clone(),
        cancel: cancel_flag.cloned(),
        ..Default::default()
    };
    parse_pdf_for_source(bytes, None, &options, diagnostics)
}

pub(crate) fn parse_pdf_for_source(
    bytes: &[u8],
    check: Option<PrintCheck>,
    options: &crate::ConversionOptions,
    diagnostics: &mut DiagnosticCollector,
) -> Result<Document> {
    let mode = options.mode;
    let visual_dpi = options.visual_dpi;
    let adaptive_uyap_dpi = options.adaptive_visual_dpi;
    let limits = &options.limits;
    let cancel_flag = options.cancel.as_ref();
    ensure_not_cancelled(cancel_flag)?;

    if bytes.len() as u64 > limits.max_compressed_bytes {
        return Err(CoreError::SecurityLimitExceeded(format!(
            "PDF size {} exceeds limit {}",
            bytes.len(),
            limits.max_compressed_bytes
        ))
        .into());
    }

    let load_opts = LoadOptions {
        max_decompressed_size: Some(limits.max_entry_bytes as usize),
        ..Default::default()
    };
    let pdf = LopdfDoc::load_mem_with_options(bytes, load_opts)
        .map_err(|e| ConvertError::InvalidPdf(format!("failed to parse PDF structure: {e}")))?;
    if pdf.is_encrypted() {
        return Err(ConvertError::EncryptedDocument);
    }

    match mode {
        ConversionMode::Editable => parse_pdf_editable(&pdf, limits, cancel_flag, diagnostics),
        ConversionMode::VisualPreservation => {
            let page_ids = pdf.get_pages();
            let expected_pages = page_ids.len();
            if expected_pages == 0 {
                return Err(ConvertError::InvalidPdf("no readable pages".into()));
            }
            if expected_pages > limits.max_pdf_pages {
                return Err(
                    CoreError::SecurityLimitExceeded("PDF page limit exceeded".into()).into(),
                );
            }
            report_document_features(&pdf, mode, diagnostics);
            if let Some(mut check) = check {
                // Only local Office exports need this comparison. Image cropping in a
                // user-supplied PDF is part of that PDF's intended page appearance.
                let mut budget = ContentBudget::new();
                let mut saw_image = false;
                for (number, page_id) in page_ids {
                    ensure_not_cancelled(cancel_flag)?;
                    let page = PageInterpreter::scan(&pdf, number, page_id, &mut budget)?;
                    if page.unreadable {
                        return Err(ConvertError::ValidationFailed(
                            "pdf.page_content_unreadable".into(),
                        ));
                    }
                    if page.unverified_print_glyph {
                        // Text extraction alone cannot establish that the printout contains ink
                        // for this character. Never offer a degraded output for a missing glyph.
                        return Err(ConvertError::ValidationFailed(
                            "office.print_glyph_unverified".into(),
                        ));
                    }
                    match &mut check {
                        PrintCheck::Office { require_images } => {
                            saw_image |= !page.images.is_empty();
                            if *require_images && page.clipped_image {
                                diagnostics.push(Diagnostic::new(
                                    "docx.print_image_clipped",
                                    DiagnosticSeverity::Error,
                                    DiagnosticCategory::Fidelity,
                                    format!("pages[{number}]"),
                                    format!("The local printout clips an image on page {number}. Check the picture size, header and footer in a copy of the source."),
                                    format!("Yerel baskıda {number}. sayfada bir görsel kesiliyor. Kaynağın bir kopyasında görsel boyutunu, üstbilgiyi ve altbilgiyi kontrol edin."),
                                ));
                            }
                        }
                        PrintCheck::Spreadsheet(check) => {
                            for line in &page.lines {
                                check.observe(line);
                            }
                            if page.clipped_text {
                                diagnostics.push(Diagnostic::new(
                                    "spreadsheet.print_clipped",
                                    DiagnosticSeverity::Error,
                                    DiagnosticCategory::Fidelity,
                                    format!("pages[{number}]"),
                                    format!("The print area clips text on page {number}. Widen the cells or adjust the print area and try again."),
                                    format!("{number}. sayfada yazdırma alanı metni kesiyor. Hücreleri genişletin veya yazdırma alanını ayarlayıp yeniden deneyin."),
                                ));
                            }
                        }
                    }
                }
                match check {
                    PrintCheck::Spreadsheet(check) => check.report(diagnostics),
                    PrintCheck::Office {
                        require_images: true,
                    } if !saw_image => {
                        return Err(ConvertError::ValidationFailed(
                            "docx.print_image_unverified".into(),
                        ));
                    }
                    PrintCheck::Office { .. } => {}
                }
            }
            let rgb_dpi = adaptive_uyap_dpi.then(|| adaptive_pdf_dpi(&pdf, visual_dpi).1);
            // Drop `LopdfDoc` BEFORE invoking `hayro` so both PDF object graphs never coexist in RAM.
            drop(pdf);
            parse_pdf_visual_preservation(
                bytes,
                expected_pages,
                visual_dpi,
                rgb_dpi,
                limits,
                cancel_flag,
                diagnostics,
            )
        }
    }
}

fn parse_pdf_editable(
    pdf: &LopdfDoc,
    limits: &SecurityLimits,
    cancel_flag: Option<&Arc<AtomicBool>>,
    diagnostics: &mut DiagnosticCollector,
) -> Result<Document> {
    let page_ids = pdf.get_pages();
    if page_ids.is_empty() {
        return Err(ConvertError::InvalidPdf("no readable pages".into()));
    }
    if page_ids.len() > limits.max_pdf_pages {
        return Err(CoreError::SecurityLimitExceeded(format!(
            "PDF page count {} exceeds limit {}",
            page_ids.len(),
            limits.max_pdf_pages
        ))
        .into());
    }

    let mut doc = Document::default();
    doc.metadata.source_format = Some(SourceFormat::Pdf);

    let mut budget = ContentBudget::new();
    let mut pages: Vec<(u32, PageContent)> = Vec::with_capacity(page_ids.len());
    let mut page_sizes = Vec::with_capacity(page_ids.len());
    for (&number, &page_id) in &page_ids {
        ensure_not_cancelled(cancel_flag)?;
        page_sizes.extend(extract_effective_page_dimensions_pt(pdf, page_id));
        pages.push((
            number,
            PageInterpreter::scan(pdf, number, page_id, &mut budget)?,
        ));
    }
    report_document_features(pdf, ConversionMode::Editable, diagnostics);
    if pages.iter().all(|(_, p)| p.lines.is_empty()) {
        // A broken stream or a missing appearance is not evidence of a scan.
        if let Some(problem) = diagnostics
            .items()
            .iter()
            .find(|d| d.severity == DiagnosticSeverity::Error)
        {
            return Err(ConvertError::ValidationFailed(problem.code.clone()));
        }
        if pages.iter().any(|(_, p)| p.unreadable) {
            return Err(ConvertError::ValidationFailed(
                "pdf.page_content_unreadable".into(),
            ));
        }
        // Explicit failure: NEVER silently switch to image-based visual mode.
        return Err(ConvertError::EditableModeRequiresTextLayer);
    }

    if let Some(&(w, h)) = page_sizes.first() {
        doc.page_layout.width_pt = w;
        doc.page_layout.height_pt = h;
        doc.page_layout.orientation = if w > h {
            PageOrientation::Landscape
        } else {
            PageOrientation::Portrait
        };
        if page_sizes.iter().any(|&(pw, ph)| (pw > ph) != (w > h)) {
            diagnostics.push(Diagnostic::new(
                "pdf.mixed_page_orientations",
                DiagnosticSeverity::Warning,
                DiagnosticCategory::Compatibility,
                "properties.pageFormat",
                "Source PDF mixes portrait and landscape pages; UDF uses a single document-wide orientation.",
                "Kaynak PDF dikey ve yatay sayfaları bir arada içeriyor; UDF belge genelinde tek bir yönelim kullanır.",
            ));
        }
    }

    let roles = classify_images(&pages);
    let losses = PageLosses::collect(pdf, &page_ids, &pages, &roles);
    losses.report(diagnostics);

    let total = pages.len();
    for (idx, (number, page)) in pages.into_iter().enumerate() {
        doc.body
            .extend(page.lines.iter().map(|line| text_paragraph(line)));
        if let Some(what) = losses.lost_visuals(number) {
            doc.body.push(Block::Unsupported(UnsupportedElement {
                source_tag: "pdf:page-graphics".to_string(),
                reason: format!("{what} on PDF page {number}"),
                fallback_text: None,
            }));
        }
        if idx + 1 < total {
            doc.body.push(Block::PageBreak);
        }
    }

    diagnostics.push(Diagnostic::new(
        "pdf.editable_best_effort_text",
        DiagnosticSeverity::Warning,
        DiagnosticCategory::Compatibility,
        "document",
        "PDF editable mode extracts the embedded text layer into paragraphs; complex PDF tables, columns, images, and vector layout are not reconstructed. Use Visual Preservation when exact visual appearance is required.",
        "PDF düzenlenebilir modu gömülü metin katmanını paragraflara çıkarır; karmaşık PDF tabloları, sütunlar, görseller ve vektörel düzen yeniden oluşturulmaz. Tam görsel aynılık gerekiyorsa Görsel Koruma kullanın.",
    ));

    Ok(doc)
}

fn text_paragraph(line: &str) -> Block {
    let mut paragraph = Paragraph::from_text("");
    paragraph.inlines.clear();
    for (i, part) in line.split('\t').enumerate() {
        if i > 0 {
            paragraph.inlines.push(Inline::Tab);
        }
        if !part.is_empty() {
            paragraph
                .inlines
                .push(Inline::TextRun(TextRun::plain(part)));
        }
    }
    Block::Paragraph(paragraph)
}

fn ensure_not_cancelled(cancel_flag: Option<&Arc<AtomicBool>>) -> Result<()> {
    match cancel_flag {
        Some(flag) if flag.load(Ordering::Relaxed) => Err(ConvertError::Cancelled),
        _ => Ok(()),
    }
}

// ---------------------------------------------------------------------------------------------
// What editable mode loses
// ---------------------------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq)]
enum ImageRole {
    /// Outside the visible page, or painted at zero size.
    Decoration,
    /// A small image at the head of the page. Dropping it is a formatting loss.
    Letterhead,
    /// Everything else, including stamps, signatures, barcodes, check boxes and scans.
    Content,
}

/// Distinguishes small header images from other content for the loss report. Both block writing.
///
/// Size alone cannot tell a logo from a stamp or a wet signature, so the rule is strict: only a
/// small image that lies entirely in the top fifth of the page counts as letterhead, and only on
/// the first page or when the same image sits at the same spot on another page. Small images
/// elsewhere, such as initials at the foot of every page, are content.
fn classify_images(pages: &[(u32, PageContent)]) -> Vec<Vec<ImageRole>> {
    const LETTERHEAD_BOTTOM: f64 = 0.22;
    const LETTERHEAD_MAX_AREA: f64 = 0.05;
    let is_head = |i: &PaintedImage| {
        i.is_visible() && i.bottom <= LETTERHEAD_BOTTOM && i.area() <= LETTERHEAD_MAX_AREA
    };
    let mut head_images: HashMap<ObjectId, Vec<(usize, PaintedImage)>> = HashMap::new();
    for (idx, (_, page)) in pages.iter().enumerate() {
        for image in page.images.iter().filter(|i| is_head(i)) {
            if let Some(id) = image.object {
                let places = head_images.entry(id).or_default();
                // Two places are enough to answer "is it repeated here on another page".
                if places.len() < 2 || !places.iter().any(|(_, p)| p.same_place(image)) {
                    places.push((idx, *image));
                }
            }
        }
    }

    pages
        .iter()
        .enumerate()
        .map(|(idx, (_, page))| {
            page.images
                .iter()
                .map(|image| {
                    // A single row of samples can paint a full-sized barcode.
                    if !image.is_visible() {
                        return ImageRole::Decoration;
                    }
                    let repeated = || {
                        image
                            .object
                            .and_then(|id| head_images.get(&id))
                            .is_some_and(|places| {
                                places
                                    .iter()
                                    .any(|(p, other)| *p != idx && other.same_place(image))
                            })
                    };
                    if is_head(image) && (idx == 0 || repeated()) {
                        ImageRole::Letterhead
                    } else {
                        ImageRole::Content
                    }
                })
                .collect()
        })
        .collect()
}

/// Page numbers per kind of loss.
#[derive(Default)]
struct PageLosses {
    scanned: Vec<u32>,
    drawn_only: Vec<u32>,
    drawings: Vec<u32>,
    hidden_text: Vec<u32>,
    ambiguous_order: Vec<u32>,
    content_images: Vec<u32>,
    content_image_count: usize,
    letterhead: Vec<u32>,
    decoration: Vec<u32>,
    tables: Vec<u32>,
    drawn_annotations: Vec<u32>,
    markup_annotations: Vec<u32>,
    unknown_text: Vec<u32>,
    unknown_glyph_count: usize,
    guessed_text: Vec<u32>,
    unreadable: Vec<u32>,
}

impl PageLosses {
    fn collect(
        pdf: &LopdfDoc,
        page_ids: &BTreeMap<u32, ObjectId>,
        pages: &[(u32, PageContent)],
        roles: &[Vec<ImageRole>],
    ) -> Self {
        let mut losses = Self::default();
        for ((number, page), roles) in pages.iter().zip(roles) {
            let count = |role: ImageRole| roles.iter().filter(|r| **r == role).count();
            let content = count(ImageRole::Content);
            let has_text = !page.lines.is_empty();
            let note = |list: &mut Vec<u32>, applies: bool| {
                if applies {
                    list.push(*number);
                }
            };

            let has_picture = content > 0 || (!has_text && count(ImageRole::Letterhead) > 0);
            note(&mut losses.scanned, !has_text && has_picture);
            note(
                &mut losses.drawn_only,
                !has_text && !has_picture && page.painted_graphics,
            );
            note(&mut losses.drawings, has_text && page.painted_graphics);
            note(&mut losses.hidden_text, page.hidden_text);
            note(&mut losses.ambiguous_order, page.ambiguous_order);
            note(&mut losses.content_images, has_text && content > 0);
            if has_text {
                losses.content_image_count += content;
            }
            note(
                &mut losses.letterhead,
                has_text && count(ImageRole::Letterhead) > 0,
            );
            note(
                &mut losses.decoration,
                count(ImageRole::Decoration) > 0 && content == 0,
            );

            let tabbed_lines = page.lines.iter().filter(|l| l.contains('\t')).count();
            note(
                &mut losses.tables,
                has_text && (tabbed_lines >= 2 || page.vertical_rules >= 2 || page.boxes >= 2),
            );
            note(&mut losses.unknown_text, page.unknown_glyphs > 0);
            losses.unknown_glyph_count += page.unknown_glyphs;
            note(
                &mut losses.guessed_text,
                page.guessed_glyphs > 0 && page.unknown_glyphs == 0,
            );
            note(&mut losses.unreadable, page.unreadable);

            let annotations = page_ids
                .get(number)
                .map_or(AnnotationKinds::default(), |id| annotation_kinds(pdf, *id));
            note(&mut losses.drawn_annotations, annotations.drawn);
            note(&mut losses.markup_annotations, annotations.markup);
        }
        losses
    }

    /// What the reader of this page would miss, for the placeholder in the document model.
    fn lost_visuals(&self, page: u32) -> Option<&'static str> {
        [
            (&self.scanned, "scanned page"),
            (&self.drawn_only, "drawing without text"),
            (&self.drawings, "vector graphics"),
            (&self.hidden_text, "text of uncertain visibility"),
            (&self.content_images, "embedded image(s)"),
            (&self.letterhead, "letterhead image"),
        ]
        .into_iter()
        .find_map(|(pages, what)| pages.binary_search(&page).is_ok().then_some(what))
    }

    fn report(&self, diagnostics: &mut DiagnosticCollector) {
        use DiagnosticCategory::Fidelity;
        use DiagnosticSeverity::{Error, Info, Warning};
        let mut push = |code: &str, severity, category, pages: &[u32], en: String, tr: String| {
            if !pages.is_empty() {
                let location = format!("pages[{}]", pages[0] - 1);
                diagnostics.push(Diagnostic::new(code, severity, category, location, en, tr));
            }
        };
        let list = |pages: &[u32]| format_pages(pages);

        push(
            "pdf.page_image_only",
            Error,
            Fidelity,
            &self.scanned,
            format!(
                "PDF page(s) {} are scans without a text layer; editable mode would lose them completely. Visual Preservation keeps these pages as images.",
                list(&self.scanned)
            ),
            format!(
                "PDF'nin {} numaralı sayfa(lar)ı metin katmanı olmayan taranmış sayfa; düzenlenebilir mod bu sayfaları tümüyle kaybeder. Görsel Koruma bu sayfaları görüntü olarak saklar.",
                list(&self.scanned)
            ),
        );
        push(
            "pdf.page_drawing_only",
            Error,
            Fidelity,
            &self.drawn_only,
            format!(
                "PDF page(s) {} contain only drawn shapes (possibly text converted to outlines) and no text layer; editable mode would lose them. Visual Preservation keeps these pages as images.",
                list(&self.drawn_only)
            ),
            format!(
                "PDF'nin {} numaralı sayfa(lar)ında yalnızca çizimler (belki çizgiye dönüştürülmüş metin) var, metin katmanı yok; düzenlenebilir mod bunları kaybeder. Görsel Koruma bu sayfaları görüntü olarak saklar.",
                list(&self.drawn_only)
            ),
        );
        push(
            "pdf.vector_graphics_omitted",
            Error,
            Fidelity,
            &self.drawings,
            format!(
                "Editable text would omit marks or drawings on PDF pages {}. Use Visual Preservation to keep them.",
                list(&self.drawings)
            ),
            format!(
                "Düzenlenebilir metinde PDF’nin {} numaralı sayfalarındaki işaret veya çizimler kaybolur. Bunları korumak için Görsel Koruma’yı seçin.",
                list(&self.drawings)
            ),
        );
        push(
            "pdf.text_order_unverified",
            Error,
            Fidelity,
            &self.ambiguous_order,
            format!(
                "Text on PDF pages {} overlaps, changes direction or returns to an earlier line. Visual Preservation keeps values next to their labels.",
                list(&self.ambiguous_order)
            ),
            format!(
                "PDF’nin {} numaralı sayfalarında metinler çakışıyor, yön değiştiriyor veya önceki satıra dönüyor. Değerleri etiketlerinin yanında tutmak için Görsel Koruma’yı seçin.",
                list(&self.ambiguous_order)
            ),
        );
        push(
            "pdf.text_visibility_unverified",
            Error,
            Fidelity,
            &self.hidden_text,
            format!(
                "The visible text on PDF pages {} may differ from the text layer. Uncertain hidden text was excluded. Use Visual Preservation.",
                list(&self.hidden_text)
            ),
            format!(
                "PDF’nin {} numaralı sayfalarında görünen yazı ile metin katmanı farklı olabilir. Gizli olabilecek yazılar çıkarıldı. Görsel Koruma’yı seçin.",
                list(&self.hidden_text)
            ),
        );
        push(
            "pdf.embedded_images_omitted",
            Error,
            Fidelity,
            &self.content_images,
            format!(
                "{} image(s) on PDF page(s) {} (such as stamps, signatures, figures or scans) cannot be carried over in editable mode. Use Visual Preservation to keep them.",
                self.content_image_count,
                list(&self.content_images)
            ),
            format!(
                "Sayfa {} üzerinde toplam {} görsel var. Düzenlenebilir modda bu görseller kaybolur. Görsel Koruma bunları sayfayla birlikte saklar.",
                list(&self.content_images),
                self.content_image_count
            ),
        );
        push(
            "pdf.letterhead_images_omitted",
            Error,
            Fidelity,
            &self.letterhead,
            format!(
                "Editable mode would omit a small image at the top of PDF page(s) {}. It could be a logo, stamp, barcode or signature. Visual Preservation keeps the image.",
                list(&self.letterhead)
            ),
            format!(
                "Sayfa {} üst kısmında küçük bir görsel var. Bu bir logo, kaşe, barkod veya imza olabilir. Düzenlenebilir mod bu görseli aktaramaz. Görsel Koruma ile korunur.",
                list(&self.letterhead)
            ),
        );
        push(
            "pdf.decorative_images_omitted",
            Info,
            Fidelity,
            &self.decoration,
            format!(
                "Images outside the visible area on PDF pages {} were left out.",
                list(&self.decoration)
            ),
            format!(
                "PDF’nin {} numaralı sayfalarında görünür alanın dışındaki görseller aktarılmadı.",
                list(&self.decoration)
            ),
        );
        push(
            "pdf.table_or_column_layout_unreconstructed",
            Warning,
            Fidelity,
            &self.tables,
            format!(
                "PDF page(s) {} seem to contain tables, boxes or columns. Editable mode keeps their text but cannot rebuild the table borders. Use Visual Preservation for visual fidelity.",
                list(&self.tables)
            ),
            format!(
                "PDF'nin {} numaralı sayfa(lar)ında tablo, kutu veya sütun düzeni olduğu görülüyor. Düzenlenebilir mod metni korur ancak tablo çizgilerini yeniden oluşturamaz. Görsel aynılık için Görsel Koruma kullanın.",
                list(&self.tables)
            ),
        );
        push(
            "pdf.drawn_annotations_omitted",
            Error,
            Fidelity,
            &self.drawn_annotations,
            format!(
                "PDF page(s) {} carry stamps, text boxes or drawings added as annotations; editable mode cannot carry them over. Use Visual Preservation to keep them.",
                list(&self.drawn_annotations)
            ),
            format!(
                "PDF'nin {} numaralı sayfa(lar)ında açıklama olarak eklenmiş kaşe, metin kutusu veya çizim var; düzenlenebilir mod bunları aktaramıyor. Korumak için Görsel Koruma kullanın.",
                list(&self.drawn_annotations)
            ),
        );
        push(
            "pdf.annotations_not_extracted",
            Error,
            Fidelity,
            &self.markup_annotations,
            format!(
                "Notes, highlights or strike-through marks on PDF page(s) {} are not carried over in editable mode.",
                list(&self.markup_annotations)
            ),
            format!(
                "PDF'nin {} numaralı sayfa(lar)ındaki notlar, vurgulamalar veya üstü çizili işaretler düzenlenebilir modda aktarılmaz.",
                list(&self.markup_annotations)
            ),
        );
        push(
            "pdf.text_not_decodable",
            Error,
            Fidelity,
            &self.unknown_text,
            format!(
                "{} character(s) on PDF page(s) {} use a font without a usable character table and appear as \u{FFFD}. Use Visual Preservation to keep the text as it looks.",
                self.unknown_glyph_count,
                list(&self.unknown_text)
            ),
            format!(
                "PDF'nin {} numaralı sayfa(lar)ındaki {} karakterin yazı tipinde kullanılabilir karakter tablosu yok; bunlar \u{FFFD} olarak görünür. Metni göründüğü gibi korumak için Görsel Koruma kullanın.",
                list(&self.unknown_text),
                self.unknown_glyph_count
            ),
        );
        push(
            "pdf.text_encoding_uncertain",
            Error,
            Fidelity,
            &self.guessed_text,
            format!(
                "A font on PDF page(s) {} hides which letters its codes stand for, so the extracted text may contain wrong characters. Visual Preservation keeps the original page image.",
                list(&self.guessed_text)
            ),
            format!(
                "PDF'nin {} numaralı sayfa(lar)ındaki bir yazı tipi kodların hangi harflere karşılık geldiğini belirtmiyor; çıkarılan metinde yanlış karakterler olabilir. Görsel Koruma özgün sayfa görüntüsünü korur.",
                list(&self.guessed_text)
            ),
        );
        push(
            "pdf.page_content_unreadable",
            Error,
            Fidelity,
            &self.unreadable,
            format!(
                "Part of the content of PDF page(s) {} is missing or damaged in the file, so text may be missing. Open the PDF in a reader and print it to a new PDF, then try again.",
                list(&self.unreadable)
            ),
            format!(
                "PDF'nin {} numaralı sayfa(lar)ındaki içeriğin bir bölümü dosyada eksik veya bozuk; metin eksik olabilir. PDF'yi bir okuyucuda açıp yeni bir PDF olarak yazdırın ve yeniden deneyin.",
                list(&self.unreadable)
            ),
        );
    }
}

/// Formats sorted page numbers as "1, 3-5, 9", shortened after a dozen groups.
fn format_pages(pages: &[u32]) -> String {
    const MAX_GROUPS: usize = 12;
    let mut groups: Vec<(u32, u32)> = Vec::new();
    for &page in pages {
        match groups.last_mut() {
            Some((_, last)) if *last + 1 == page => *last = page,
            _ => groups.push((page, page)),
        }
    }
    let mut text = groups
        .iter()
        .take(MAX_GROUPS)
        .map(|&(first, last)| match last - first {
            0 => first.to_string(),
            1 => format!("{first}, {last}"),
            _ => format!("{first}-{last}"),
        })
        .collect::<Vec<_>>()
        .join(", ");
    if groups.len() > MAX_GROUPS {
        text.push_str(", ...");
    }
    text
}

// ---------------------------------------------------------------------------------------------
// Annotations, forms and document structure
// ---------------------------------------------------------------------------------------------

#[derive(Default, Clone, Copy)]
struct AnnotationKinds {
    /// Adds visible content of its own: stamps, text boxes, ink.
    drawn: bool,
    /// Marks up or comments on content that is already on the page.
    markup: bool,
    missing_appearance: bool,
    link_action: bool,
}

// A renderer can paint a normal appearance stream. It cannot safely infer
// the appearance of an annotation from field values or drawing instructions.
fn has_normal_appearance(pdf: &LopdfDoc, item: &Dictionary) -> bool {
    let Ok(normal) = item
        .get_deref(b"AP", pdf)
        .and_then(Object::as_dict)
        .and_then(|ap| ap.get_deref(b"N", pdf))
    else {
        return false;
    };
    let active = match normal {
        Object::Dictionary(states) => item
            .get_deref(b"AS", pdf)
            .and_then(Object::as_name)
            .and_then(|key| states.get_deref(key, pdf))
            .ok(),
        _ => Some(normal),
    };
    active.and_then(|o| o.as_stream().ok()).is_some_and(|s| {
        !s.content.is_empty() && array_of(pdf, &s.dict, b"BBox").is_some_and(|v| v.len() == 4)
    })
}

fn requests_visible_border(pdf: &LopdfDoc, annotation: &Dictionary, default_width: f64) -> bool {
    if let Ok(style) = annotation.get_deref(b"BS", pdf).and_then(Object::as_dict) {
        return style
            .get(b"W")
            .ok()
            .and_then(|o| object_number(pdf, o))
            .is_none_or(|w| w > 0.0);
    }
    array_of(pdf, annotation, b"Border")
        .and_then(|v| v.get(2))
        .and_then(|v| object_number(pdf, v))
        .unwrap_or(default_width)
        > 0.0
}

fn annotation_kinds(pdf: &LopdfDoc, page_id: ObjectId) -> AnnotationKinds {
    const HIDDEN_OR_NO_VIEW: i64 = 0b10_0010;
    let mut kinds = AnnotationKinds::default();
    let Ok(list) = pdf
        .get_dictionary(page_id)
        .and_then(|page| page.get_deref(b"Annots", pdf))
        .and_then(Object::as_array)
    else {
        return kinds;
    };
    for annotation in list {
        let Some(annotation) = pdf
            .dereference(annotation)
            .ok()
            .and_then(|(_, o)| o.as_dict().ok())
        else {
            continue;
        };
        let flags = annotation
            .get_deref(b"F", pdf)
            .and_then(Object::as_i64)
            .unwrap_or(0);
        if flags & HIDDEN_OR_NO_VIEW != 0 {
            continue;
        }
        let kind = annotation
            .get_deref(b"Subtype", pdf)
            .and_then(Object::as_name);
        if matches!(kind, Ok(b"Link"))
            && (annotation.has(b"Dest") || annotation.has(b"A") || annotation.has(b"AA"))
        {
            kinds.link_action = true;
        }
        match kind {
            Ok(b"Popup" | b"PrinterMark" | b"TrapNet") => continue,
            // A missing Link /Border defaults to [0 0 1]. Only an explicit zero hides it.
            Ok(b"Link")
                if !annotation.has(b"AP") && !requests_visible_border(pdf, annotation, 1.0) =>
            {
                continue;
            }
            Ok(b"Widget") => {
                let decorated = annotation
                    .get_deref(b"MK", pdf)
                    .and_then(Object::as_dict)
                    .is_ok_and(|mk| {
                        [b"CA".as_slice(), b"BC", b"BG", b"I"]
                            .iter()
                            .any(|key| mk.has(key))
                    });
                if !annotation.get_deref(b"V", pdf).is_ok_and(is_filled_value)
                    && !decorated
                    && !annotation.has(b"AP")
                    && !requests_visible_border(pdf, annotation, 0.0)
                {
                    continue;
                }
                kinds.drawn = true;
            }
            Ok(b"Text" | b"Highlight" | b"Underline" | b"Squiggly" | b"StrikeOut" | b"Caret") => {
                kinds.markup = true
            }
            _ => kinds.drawn = true,
        }
        kinds.missing_appearance |= !has_normal_appearance(pdf, annotation);
    }
    kinds
}

#[derive(Default)]
struct FormFields {
    filled: usize,
    empty: usize,
    signed: usize,
    unverified: bool,
}

impl FormFields {
    const MAX_FIELDS: usize = 20_000;
    const MAX_DEPTH: usize = 32;

    fn collect(pdf: &LopdfDoc, form: &Dictionary) -> Self {
        let mut fields = Self::default();
        let mut visited = 0usize;
        let stale = matches!(
            form.get_deref(b"NeedAppearances", pdf),
            Ok(Object::Boolean(true))
        );
        // (field, inherited type, whether an ancestor holds a value, depth)
        let mut pending: Vec<(&Object, Option<&[u8]>, bool, usize)> = Vec::new();
        if let Some(roots) = array_of(pdf, form, b"Fields") {
            pending.extend(roots.iter().map(|f| (f, None, false, 0)));
        }
        while let Some((field, kind, has_value, depth)) = pending.pop() {
            visited += 1;
            if visited > Self::MAX_FIELDS {
                fields.unverified = true;
                break;
            }
            let Some(field) = pdf
                .dereference(field)
                .ok()
                .and_then(|(_, o)| o.as_dict().ok())
            else {
                continue;
            };
            let kind = field
                .get_deref(b"FT", pdf)
                .and_then(Object::as_name)
                .ok()
                .or(kind);
            let has_value = has_value || field.get_deref(b"V", pdf).is_ok_and(is_filled_value);
            if let Some(kids) = array_of(pdf, field, b"Kids").filter(|k| !k.is_empty()) {
                if depth >= Self::MAX_DEPTH || kids.len() + pending.len() > Self::MAX_FIELDS {
                    fields.unverified = true;
                    break;
                }
                pending.extend(kids.iter().map(|k| (k, kind, has_value, depth + 1)));
                continue;
            }
            match (kind, has_value) {
                (Some(b"Sig"), true) => fields.signed += 1,
                (Some(b"Sig"), false) => {}
                (_, true) => {
                    fields.filled += 1;
                    fields.unverified |= stale || !has_normal_appearance(pdf, field);
                }
                (_, false) => fields.empty += 1,
            }
        }
        fields
    }
}

fn array_of<'a>(pdf: &'a LopdfDoc, dict: &'a Dictionary, key: &[u8]) -> Option<&'a [Object]> {
    let array = dict.get_deref(key, pdf).and_then(Object::as_array).ok()?;
    Some(array)
}

fn is_filled_value(value: &Object) -> bool {
    match value {
        Object::String(bytes, _) => bytes
            .iter()
            .any(|b| !matches!(b, 0 | 0xFE | 0xFF) && !b.is_ascii_whitespace()),
        Object::Name(name) => name != b"Off",
        Object::Array(items) => !items.is_empty(),
        Object::Null => false,
        _ => true,
    }
}

/// Reports what concerns the whole file: forms, electronic signatures and missing pages.
fn report_document_features(
    pdf: &LopdfDoc,
    mode: ConversionMode,
    diagnostics: &mut DiagnosticCollector,
) {
    let editable = mode == ConversionMode::Editable;
    let mut push = |code: &str, severity, category, location: &str, en: String, tr: String| {
        diagnostics.push(Diagnostic::new(code, severity, category, location, en, tr));
    };
    let Ok(catalog) = pdf.catalog() else { return };

    let pages = pdf.get_pages();
    let found = pages.len() as i64;
    let declared = catalog
        .get_deref(b"Pages", pdf)
        .and_then(Object::as_dict)
        .and_then(|tree| tree.get_deref(b"Count", pdf))
        .and_then(Object::as_i64)
        .unwrap_or(found);
    if declared != found {
        push(
            "pdf.pages_missing",
            DiagnosticSeverity::Error,
            DiagnosticCategory::Fidelity,
            "document",
            format!(
                "The PDF declares {declared} pages but the page tree contains {found}. Check the source file."
            ),
            format!(
                "PDF {declared} sayfa olduğunu belirtiyor ancak yalnızca {found} sayfa bulunabildi; dosya bozuk veya eksik."
            ),
        );
    } else if pdf.xref_recovery == Some(lopdf::xref::XrefRecovery::Reconstructed) {
        push(
            "pdf.structure_repaired",
            DiagnosticSeverity::Error,
            DiagnosticCategory::Fidelity,
            "document",
            "The PDF's internal index was damaged and had to be rebuilt. Check that no page or text is missing.".to_string(),
            "PDF'nin iç dizini bozuktu ve yeniden oluşturuldu. Sayfa veya metin eksiği olmadığını kontrol edin.".to_string(),
        );
    }

    let form = catalog
        .get_deref(b"AcroForm", pdf)
        .and_then(Object::as_dict)
        .ok();
    let fields = form
        .map(|form| FormFields::collect(pdf, form))
        .unwrap_or_default();
    let mut missing_appearance = fields.unverified;
    let mut has_links = false;
    for id in pages.values() {
        let kinds = annotation_kinds(pdf, *id);
        missing_appearance |= kinds.missing_appearance;
        has_links |= kinds.link_action;
    }
    if has_links {
        push(
            "pdf.link_action_omitted",
            DiagnosticSeverity::Warning,
            DiagnosticCategory::Compatibility,
            "document",
            "PDF link actions and destinations are not transferred. Use the original PDF to follow links.".into(),
            "PDF bağlantılarının hedefleri ve eylemleri aktarılmadı. Bağlantıları açmak için özgün PDF’yi kullanın.".into(),
        );
    }
    if missing_appearance {
        push(
            "pdf.appearance_unverified",
            DiagnosticSeverity::Error,
            DiagnosticCategory::Fidelity,
            "document",
            "The PDF lacks a reliable drawing for a form value or annotation. Print to a new PDF with all marks visible and verify it before converting.".into(),
            "PDF’de bir form değeri veya işaretleme için güvenilir çizim bulunamadı. Tüm işaretler görünürken yeni bir PDF’ye yazdırın ve dönüştürmeden önce kontrol edin.".into(),
        );
    }
    let Some(form) = form else { return };
    if fields.signed > 0 {
        push(
            "pdf.signature_not_transferred",
            DiagnosticSeverity::Warning,
            DiagnosticCategory::Signature,
            "catalog.AcroForm",
            format!(
                "The PDF carries {} electronic signature(s). They are valid only for the original PDF and do not apply to the UDF; keep the original.",
                fields.signed
            ),
            format!(
                "PDF'de {} elektronik imza var. İmzalar yalnızca özgün PDF için geçerlidir, UDF dosyasını kapsamaz; özgün dosyayı saklayın.",
                fields.signed
            ),
        );
    }
    if form.has(b"XFA") {
        push(
            "pdf.xfa_form",
            DiagnosticSeverity::Error,
            DiagnosticCategory::Fidelity,
            "catalog.AcroForm.XFA",
            "The PDF is an Adobe XFA form; its real content may be missing from the pages. Open it in Adobe Reader, print it to a new PDF and convert that.".to_string(),
            "PDF bir Adobe XFA formu; asıl içeriği sayfalarda bulunmayabilir. Adobe Reader'da açıp yeni bir PDF olarak yazdırın ve onu dönüştürün.".to_string(),
        );
    }
    if editable && fields.filled + fields.empty > 0 {
        let filled = fields.filled > 0;
        push(
            "pdf.form_fields_not_extracted",
            if filled {
                DiagnosticSeverity::Error
            } else {
                DiagnosticSeverity::Warning
            },
            DiagnosticCategory::Fidelity,
            "catalog.AcroForm",
            format!(
                "The PDF has {} form field(s), {} of them filled in; field contents are not part of the page text and are lost in editable mode. Use Visual Preservation to keep them.",
                fields.filled + fields.empty,
                fields.filled
            ),
            format!(
                "PDF'de {} form alanı var, bunların {} tanesi doldurulmuş; alan içerikleri sayfa metninin parçası olmadığı için düzenlenebilir modda kaybolur. Korumak için Görsel Koruma kullanın.",
                fields.filled + fields.empty,
                fields.filled
            ),
        );
    }
}

pub(crate) fn adaptive_pdf_dpi(pdf: &LopdfDoc, requested: u16) -> (usize, u16) {
    let pages = pdf.get_pages();
    let area = pages
        .values()
        .map(|id| {
            let (w, h) = extract_effective_page_dimensions_pt(pdf, *id).unwrap_or((595.28, 841.89));
            w * h
        })
        .sum::<f64>();
    let side = (area / pages.len().max(1) as f64).sqrt();
    (
        pages.len(),
        compute_uyap_safe_dpi(pages.len(), requested, side, side),
    )
}

fn parse_pdf_visual_preservation(
    bytes: &[u8],
    expected_pages: usize,
    visual_dpi: u16,
    rgb_dpi: Option<u16>,
    limits: &SecurityLimits,
    cancel_flag: Option<&Arc<AtomicBool>>,
    diagnostics: &mut DiagnosticCollector,
) -> Result<Document> {
    ensure_not_cancelled(cancel_flag)?;
    let rendered = HayroPdfRenderer
        .render_for_uyap(
            bytes,
            visual_dpi,
            rgb_dpi,
            limits,
            cancel_flag.map(Arc::as_ref),
        )
        .map_err(|e| match e {
            RenderError::Cancelled => ConvertError::Cancelled,
            other => ConvertError::Render(other),
        })?;
    let rendered_pages = rendered.pages;
    if rendered_pages.len() != expected_pages {
        return Err(ConvertError::InvalidPdf(format!(
            "page tree and renderer disagree about page count ({} / {})",
            expected_pages,
            rendered_pages.len()
        )));
    }
    let dpi = rendered.dpi;
    if dpi < visual_dpi {
        diagnostics.push(Diagnostic::new(
            "visual_mode.adaptive_dpi_applied", DiagnosticSeverity::Info, DiagnosticCategory::Visual, "document",
            format!("The {expected_pages} pages use {dpi} DPI instead of {visual_dpi} to limit UYAP Editor memory use. Check small print before filing."),
            format!("UYAP Editörü’nün bellek kullanımını sınırlamak için {expected_pages} sayfanın çözünürlüğü {visual_dpi} DPI’dan {dpi} DPI’a düşürüldü. Küçük yazıları kontrol edin."),
        ));
    }
    let split = rendered_pages.iter().filter(|p| p.bands.len() > 1).count();
    if split > 0 {
        diagnostics.push(Diagnostic::new(
            "visual_mode.white_space", DiagnosticSeverity::Info, DiagnosticCategory::Visual, "document",
            format!("On {split} page(s), completely white rows between images are represented by paragraph spacing at {dpi} DPI. Check alignment in UYAP Editor."),
            format!("{split} sayfada görüntüler arasındaki tamamen beyaz satırlar {dpi} DPI’da paragraf boşluğuyla temsil edildi. Hizalamayı UYAP Editörü’nde kontrol edin."),
        ));
    }
    ensure_not_cancelled(cancel_flag)?;

    let mut doc = Document::default();
    doc.metadata.source_format = Some(SourceFormat::Pdf);

    if let Some(first) = rendered_pages.first() {
        doc.metadata.rendered_dpi = Some(dpi);
        let landscape = first.width_pt > first.height_pt;
        if rendered_pages
            .iter()
            .any(|p| (p.width_pt > p.height_pt) != landscape)
        {
            raster::warn_mixed_orientation(diagnostics);
        }
        doc.page_layout = raster::visual_page_layout(landscape);
    }

    let printable_w = doc.page_layout.printable_width_pt();
    let printable_h = doc.page_layout.printable_height_pt();
    let total_pages = rendered_pages.len();
    let mut est_b64_total = 0usize;

    for (idx, page) in rendered_pages.into_iter().enumerate() {
        ensure_not_cancelled(cancel_flag)?;
        // Fit strictly inside printable area while maintaining exact original page proportions.
        let scale = (printable_w / page.width_pt.max(1.0))
            .min(printable_h / page.height_pt.max(1.0))
            .min(1.0);
        let size_pt = (
            (page.width_pt * scale).floor().max(1.0),
            (page.height_pt * scale).floor().max(1.0),
        );
        // Round *boundaries*, not each strip independently. Swing adds two points
        // per extra image paragraph in 5.4.20. Consume only available white space.
        let position = |y: u32| (f64::from(y) * size_pt.1 / f64::from(page.pixel_height)).round();
        let mut previous_end = 0.0;
        for band in page.bands {
            let b64_len = band.png.len().div_ceil(3).saturating_mul(4);
            est_b64_total = est_b64_total.saturating_add(b64_len);
            if est_b64_total.saturating_add(65_536) > limits.max_xml_bytes {
                return Err(CoreError::SecurityLimitExceeded(format!(
                    "Base64-expanded visual PDF payload exceeds max_xml_bytes ({})",
                    limits.max_xml_bytes
                ))
                .into());
            }
            let start = position(band.top);
            let end = position(band.top + band.height);
            let gap = (start - previous_end - 2.0_f64).max(0.0);
            let height = end - start;
            if height < 1.0 {
                return Err(ConvertError::ValidationFailed(
                    "visual_mode.band_too_small".into(),
                ));
            }
            let image = raster::PageImage {
                bytes: band.png,
                media_type: "image/png",
                px: (page.pixel_width, band.height),
            };
            raster::push_image_band(&mut doc, idx, (size_pt.0, height), image, gap);
            previous_end = end;
        }
        if idx + 1 < total_pages {
            doc.body.push(Block::PageBreak);
        }
    }

    raster::push_visual_mode_notices(diagnostics);
    Ok(doc)
}

// ---------------------------------------------------------------------------------------------
// Page geometry
// ---------------------------------------------------------------------------------------------

/// Visible page rectangle and rotation, used to place painted objects on the upright page.
#[derive(Debug, Clone, Copy)]
struct PageBox {
    left: f64,
    bottom: f64,
    width: f64,
    height: f64,
    quarter_turns: i64,
}

impl PageBox {
    const A4: Self = Self {
        left: 0.0,
        bottom: 0.0,
        width: 595.28,
        height: 841.89,
        quarter_turns: 0,
    };

    fn of(pdf: &LopdfDoc, page_id: ObjectId) -> Option<Self> {
        let rect: Vec<f64> = get_inherited_attr(pdf, page_id, b"CropBox")
            .or_else(|| get_inherited_attr(pdf, page_id, b"MediaBox"))
            .and_then(|o| pdf.dereference(o).ok())
            .and_then(|(_, o)| o.as_array().ok())?
            .iter()
            .filter_map(|o| object_number(pdf, o))
            .collect();
        let [x0, y0, x1, y1] = rect[..] else {
            return None;
        };
        let (width, height) = ((x1 - x0).abs(), (y1 - y0).abs());
        if width <= 0.0 || height <= 0.0 {
            return None;
        }
        let degrees = get_inherited_attr(pdf, page_id, b"Rotate")
            .and_then(|o| object_number(pdf, o))
            .unwrap_or(0.0);
        Some(Self {
            left: x0.min(x1),
            bottom: y0.min(y1),
            width,
            height,
            quarter_turns: (degrees as i64).rem_euclid(360) / 90,
        })
    }

    fn upright_size(&self) -> (f64, f64) {
        if self.quarter_turns % 2 == 1 {
            (self.height, self.width)
        } else {
            (self.width, self.height)
        }
    }

    /// Fractions of the upright page, origin at the top left.
    fn upright(&self, x: f64, y: f64) -> (f64, f64) {
        let u = (x - self.left) / self.width;
        let v = 1.0 - (y - self.bottom) / self.height;
        match self.quarter_turns {
            1 => (1.0 - v, u),
            2 => (1.0 - u, 1.0 - v),
            3 => (v, 1.0 - u),
            _ => (u, v),
        }
    }
}

fn extract_effective_page_dimensions_pt(pdf: &LopdfDoc, page_id: ObjectId) -> Option<(f64, f64)> {
    PageBox::of(pdf, page_id).map(|b| b.upright_size())
}

fn get_inherited_attr<'a>(pdf: &'a LopdfDoc, page_id: ObjectId, key: &[u8]) -> Option<&'a Object> {
    let mut current_id = Some(page_id);
    for _ in 0..16 {
        let id = current_id?;
        let dict = pdf.get_dictionary(id).ok()?;
        if let Ok(obj) = dict.get(key) {
            return Some(obj);
        }
        current_id = dict.get(b"Parent").ok().and_then(|o| o.as_reference().ok());
    }
    None
}

// ---------------------------------------------------------------------------------------------
// Page interpreter
// ---------------------------------------------------------------------------------------------

/// Everything editable mode needs to know about one page: its text in reading order as written by
/// the producer, and what else the page paints that text extraction would lose.
#[derive(Default)]
struct PageContent {
    lines: Vec<String>,
    images: Vec<PaintedImage>,
    painted_graphics: bool,
    hidden_text: bool,
    clipped_text: bool,
    clipped_image: bool,
    unverified_print_glyph: bool,
    ambiguous_order: bool,
    vertical_rules: usize,
    boxes: usize,
    unknown_glyphs: usize,
    guessed_glyphs: usize,
    /// Content streams or drawing objects that are missing, damaged or in an unknown encoding.
    unreadable: bool,
}

/// An image as it appears on the page, in fractions of the upright page (origin top left).
#[derive(Debug, Clone, Copy)]
struct PaintedImage {
    object: Option<ObjectId>,
    left: f64,
    top: f64,
    right: f64,
    bottom: f64,
}

impl PaintedImage {
    fn area(&self) -> f64 {
        (self.right - self.left) * (self.bottom - self.top)
    }

    fn is_visible(&self) -> bool {
        self.right.min(1.0) > self.left.max(0.0) && self.bottom.min(1.0) > self.top.max(0.0)
    }

    fn same_place(&self, other: &Self) -> bool {
        let near = |a: f64, b: f64| (a - b).abs() < 0.02;
        near(self.left, other.left)
            && near(self.top, other.top)
            && near(self.right, other.right)
            && near(self.bottom, other.bottom)
    }
}

/// Affine matrix `[a b c d e f]` acting on row vectors, as in the PDF specification.
#[derive(Debug, Clone, Copy)]
struct Matrix([f64; 6]);

impl Matrix {
    const IDENTITY: Self = Self([1.0, 0.0, 0.0, 1.0, 0.0, 0.0]);

    fn translate(x: f64, y: f64) -> Self {
        Self([1.0, 0.0, 0.0, 1.0, x, y])
    }

    /// `self` first, then `next`.
    fn then(self, next: Self) -> Self {
        let ([a, b, c, d, e, f], n) = (self.0, next.0);
        Self([
            a * n[0] + b * n[2],
            a * n[1] + b * n[3],
            c * n[0] + d * n[2],
            c * n[1] + d * n[3],
            e * n[0] + f * n[2] + n[4],
            e * n[1] + f * n[3] + n[5],
        ])
    }

    fn apply(self, x: f64, y: f64) -> (f64, f64) {
        let m = self.0;
        (x * m[0] + y * m[2] + m[4], x * m[1] + y * m[3] + m[5])
    }
}

/// Joins glyphs into lines by their position. Producers split words into kerned pieces and place
/// words without space characters, so only geometry tells where a word or line ends.
#[derive(Default)]
struct LineBuilder {
    lines: Vec<String>,
    current: String,
    last: Option<PenPosition>,
    ambiguous_order: bool,
}

#[derive(Clone, Copy)]
struct PenPosition {
    end: (f64, f64),
    direction: (f64, f64),
    size: f64,
}

impl LineBuilder {
    fn push(&mut self, text: &str, start: (f64, f64), pen: PenPosition) {
        if let Some(last) = self.last {
            let (dx, dy) = (start.0 - last.end.0, start.1 - last.end.1);
            let (ux, uy) = pen.direction;
            let along = dx * ux + dy * uy;
            let across = (dx * uy - dy * ux).abs();
            let (small, large) = (pen.size.min(last.size), pen.size.max(last.size));
            let turned = ux * last.direction.0 + uy * last.direction.1 < 0.98;
            // A second value at the same origin or the next column restarting at
            // the top of the page cannot safely be read as a continuation.
            self.ambiguous_order |= turned
                || (along < -large && across < 0.5 * small)
                || (dy * ux - dx * uy > 0.8 * large);
            // Superscripts stay on their line; a baseline shift beyond them starts a new one.
            if turned || across > 0.5 * large || across > 0.8 * small || along < -large {
                self.break_line();
            } else if along < -0.15 * large
                && let Some((composed, accent_first)) = self.compose_accent(text)
            {
                self.current.pop();
                self.current.push(composed);
                if accent_first {
                    self.last = Some(pen);
                }
                return;
            } else if along > 2.0 * large {
                self.current.push('\t');
            } else if along > 0.1 * large
                && !self.current.ends_with(char::is_whitespace)
                && !text.starts_with(char::is_whitespace)
            {
                self.current.push(' ');
            }
        }
        self.current.push_str(text);
        self.last = Some(pen);
    }

    /// Combines a letter with an accent drawn over it as a separate glyph, as TeX does for
    /// letters its fonts lack. The flag tells whether the accent came first.
    fn compose_accent(&self, text: &str) -> Option<(char, bool)> {
        /// Accent, base letters, and the composed letters in the same order.
        const ACCENTS: [(char, &str, &str); 8] = [
            ('˘', "gGaA", "ğĞăĂ"),
            ('˙', "IzZ", "İżŻ"),
            ('¸', "sScC", "şŞçÇ"),
            ('¨', "uUoOaAeEiıI", "üÜöÖäÄëËïïÏ"),
            ('ˆ', "aAiıIuUeEoO", "âÂîîÎûÛêÊôÔ"),
            ('´', "aAeEiıIoOuU", "áÁéÉííÍóÓúÚ"),
            ('`', "aAeEiıIoOuU", "àÀèÈììÌòÒùÙ"),
            ('˜', "nNaAoO", "ñÑãÃõÕ"),
        ];
        let mut chars = text.chars();
        let (second, None) = (chars.next()?, chars.next()) else {
            return None;
        };
        let first = self.current.chars().next_back()?;
        ACCENTS.iter().find_map(|&(accent, bases, composed)| {
            let base = match (first == accent, second == accent) {
                (true, false) => second,
                (false, true) => first,
                _ => return None,
            };
            let at = bases.chars().position(|b| b == base)?;
            Some((composed.chars().nth(at)?, first == accent))
        })
    }

    fn break_line(&mut self) {
        let line = std::mem::take(&mut self.current);
        if !line.trim().is_empty() {
            self.lines.push(line.trim_end().to_string());
        }
        self.last = None;
    }
}

#[derive(Clone)]
struct GraphicsState<'a> {
    ctm: Matrix,
    font: Option<Rc<fonts::Font<'a>>>,
    size: f64,
    char_spacing: f64,
    word_spacing: f64,
    horizontal_scale: f64,
    leading: f64,
    rise: f64,
    visibility: TextVisibility,
}

#[derive(Clone, Copy, Default)]
struct TextVisibility {
    render_mode: u8,
    fill_space: DeviceColor,
    stroke_space: DeviceColor,
    fill: [f64; 3],
    stroke: [f64; 3],
    fill_alpha: Option<f64>,
    stroke_alpha: Option<f64>,
    clip: Option<ClipRect>,
}

#[derive(Clone, Copy, Default)]
enum DeviceColor {
    #[default]
    Gray,
    Rgb,
    Cmyk,
    Unknown,
}

impl DeviceColor {
    fn components(self, op: &tokens::Operator<'_>) -> Option<[f64; 3]> {
        match self {
            Self::Gray => first_number(op).map(|g| [g; 3]),
            Self::Rgb => op.numbers::<3>(),
            Self::Cmyk => op
                .numbers::<4>()
                .map(|[c, m, y, k]| [c, m, y].map(|v| (1.0 - v) * (1.0 - k))),
            Self::Unknown => None,
        }
    }
}

impl TextVisibility {
    fn set_color(&mut self, op: &tokens::Operator<'_>) {
        let stroke = op.name[0].is_ascii_uppercase();
        let space = if stroke {
            &mut self.stroke_space
        } else {
            &mut self.fill_space
        };
        *space = match op.name {
            b"g" | b"G" => DeviceColor::Gray,
            b"rg" | b"RG" => DeviceColor::Rgb,
            b"k" | b"K" => DeviceColor::Cmyk,
            b"cs" | b"CS" => match op.operands.back() {
                Some(Operand::Name(name)) => match name.as_slice() {
                    b"DeviceGray" => DeviceColor::Gray,
                    b"DeviceRGB" => DeviceColor::Rgb,
                    b"DeviceCMYK" => DeviceColor::Cmyk,
                    _ => DeviceColor::Unknown,
                },
                _ => DeviceColor::Unknown,
            },
            _ => *space,
        };
        let color = if matches!(op.name, b"cs" | b"CS") {
            [0.0; 3] // Device color spaces start with black.
        } else {
            space
                .components(op)
                .unwrap_or([1.0; 3])
                .map(|v| v.clamp(0.0, 1.0))
        };
        if stroke {
            self.stroke = color;
        } else {
            self.fill = color;
        }
    }

    fn paints(self, position: (f64, f64), backgrounds: &VecDeque<(ClipRect, [f64; 3])>) -> bool {
        let background = backgrounds
            .iter()
            .rev()
            .find(|(rect, _)| rect.contains(position))
            .map_or([1.0; 3], |(_, color)| *color);
        let visible = |color: [f64; 3], alpha: Option<f64>| {
            let opacity = alpha.unwrap_or(1.0).clamp(0.0, 1.0);
            color
                .into_iter()
                .zip(background)
                .any(|(a, b)| (a - b).abs() * opacity > 0.02)
        };
        let fill = matches!(self.render_mode, 0 | 2 | 4 | 6)
            && !matches!(self.fill_space, DeviceColor::Unknown)
            && visible(self.fill, self.fill_alpha);
        let stroke = matches!(self.render_mode, 1 | 2 | 5 | 6)
            && !matches!(self.stroke_space, DeviceColor::Unknown)
            && visible(self.stroke, self.stroke_alpha);
        fill || stroke
    }

    fn intersect(&mut self, bounds: Option<ClipRect>) {
        // A non-rectangular clipping path cannot be reconstructed by text extraction.
        let next = bounds.unwrap_or_default();
        self.clip = Some(self.clip.map_or(next, |old| old.intersect(next)));
    }
}

#[derive(Clone, Copy, Default)]
struct ClipRect {
    x0: f64,
    y0: f64,
    x1: f64,
    y1: f64,
}

impl ClipRect {
    fn contains(self, (x, y): (f64, f64)) -> bool {
        (self.x0..self.x1).contains(&x) && (self.y0..self.y1).contains(&y)
    }

    fn intersect(self, other: Self) -> Self {
        Self {
            x0: self.x0.max(other.x0),
            y0: self.y0.max(other.y0),
            x1: self.x1.min(other.x1),
            y1: self.y1.min(other.y1),
        }
    }
}

/// Tells whether character spacing is part of the lettering, as in a widely set heading.
///
/// Some producers also use it to place two words without a space character: `(]a)` with a wide
/// spacing reads "] a". Only three or more letters in a row count as lettering, so that single
/// digits set apart never merge into one number.
fn is_letterspaced(state: &GraphicsState<'_>, items: &[Operand]) -> bool {
    let Some(font) = &state.font else {
        return false;
    };
    let mut letters = 0;
    let mut found = false;
    for item in items {
        match item {
            Operand::Text(bytes) => font.for_each_glyph(bytes, |glyph, _| {
                if glyph.text.chars().all(char::is_alphabetic) {
                    letters += 1;
                    found |= letters >= 3;
                } else {
                    letters = 0;
                }
            }),
            Operand::Number(adjust)
                if (adjust / 1000.0 * state.size).abs() > 0.5 * state.char_spacing.abs() =>
            {
                letters = 0;
            }
            _ => {}
        }
    }
    found
}

/// An open marked-content section.
enum MarkedContent {
    Plain,
    Optional,
    /// Check the producer's alternate text against the glyphs. Never substitute it for them.
    ActualText {
        text: String,
        consumed: usize,
    },
}

/// Decoded content a document may make us interpret. Forms painted inside forms multiply work
/// without making the file bigger, so repeated runs are charged as well.
struct ContentBudget {
    document: usize,
}

impl ContentBudget {
    const PER_PAGE: usize = 48 * 1024 * 1024;
    const PER_DOCUMENT: usize = 512 * 1024 * 1024;

    fn new() -> Self {
        Self {
            document: Self::PER_DOCUMENT,
        }
    }
}

struct PageInterpreter<'a, 'b> {
    pdf: &'a LopdfDoc,
    budget: &'b mut ContentBudget,
    page_budget: usize,
    page_number: u32,
    page_box: PageBox,
    fonts: HashMap<*const Dictionary, Rc<fonts::Font<'a>>>,
    forms: HashMap<ObjectId, Rc<Vec<u8>>>,
    active_forms: Vec<ObjectId>,
    marked_content: Vec<MarkedContent>,
    /// Recent solid rectangles distinguish white table headings from white on paper.
    backgrounds: VecDeque<(ClipRect, [f64; 3])>,
    // Covering a line with a filled rectangle after drawing it must not expose
    // the original words in an editable review copy.
    glyphs: Vec<PaintedGlyph>,
    covered: Vec<bool>,
    text: LineBuilder,
    out: PageContent,
}

struct PaintedGlyph {
    center: (f64, f64),
    height: f64,
    line: usize,
}

impl<'a> PageInterpreter<'a, '_> {
    /// Real files nest a handful of forms; every save operator needs a restore.
    const MAX_FORM_DEPTH: usize = 16;
    const MAX_SAVED_STATES: usize = 4_096;
    const MAX_IMAGES_PER_PAGE: usize = 50_000;
    const MAX_GLYPHS_PER_PAGE: usize = 131_072;

    fn scan(
        pdf: &'a LopdfDoc,
        page_number: u32,
        page_id: ObjectId,
        budget: &mut ContentBudget,
    ) -> Result<PageContent> {
        let mut interpreter = PageInterpreter {
            pdf,
            budget,
            page_budget: ContentBudget::PER_PAGE,
            page_number,
            page_box: PageBox::of(pdf, page_id).unwrap_or(PageBox::A4),
            fonts: HashMap::new(),
            forms: HashMap::new(),
            active_forms: Vec::new(),
            marked_content: Vec::new(),
            backgrounds: VecDeque::new(),
            glyphs: Vec::new(),
            covered: Vec::new(),
            text: LineBuilder::default(),
            out: PageContent::default(),
        };
        let mut content = Vec::new();
        for id in pdf.get_page_contents(page_id) {
            match pdf.get_object(id).and_then(Object::as_stream) {
                Ok(stream) => {
                    content.extend_from_slice(&interpreter.decode_stream(stream)?);
                    content.push(b'\n');
                }
                Err(_) => interpreter.out.unreadable = true,
            }
        }
        let resources = get_inherited_attr(pdf, page_id, b"Resources")
            .and_then(|o| pdf.dereference(o).ok())
            .and_then(|(_, o)| o.as_dict().ok());
        interpreter.run(
            &content,
            resources,
            Matrix::IDENTITY,
            TextVisibility::default(),
        )?;
        interpreter.out.hidden_text |= !interpreter.marked_content.is_empty();
        interpreter.text.break_line();
        let mut page = interpreter.out;
        page.ambiguous_order |= interpreter.text.ambiguous_order;
        page.lines = interpreter
            .text
            .lines
            .into_iter()
            .enumerate()
            .filter_map(|(i, line)| {
                (!interpreter.covered.get(i).copied().unwrap_or(false)).then_some(line)
            })
            .collect();
        Ok(page)
    }

    fn cover_text(&mut self, rect: ClipRect) -> Result<()> {
        if self.glyphs.is_empty() || rect.y1 <= rect.y0 || rect.x1 <= rect.x0 {
            return Ok(());
        }
        // Charge every comparison; many small paths must not cause unbounded work.
        self.charge(self.glyphs.len())?;
        for glyph in &self.glyphs {
            if rect.y1 - rect.y0 >= glyph.height * 0.6 && rect.contains(glyph.center) {
                self.out.hidden_text = true;
                self.covered.resize(self.text.lines.len() + 1, false);
                self.covered[glyph.line] = true;
            }
        }
        Ok(())
    }

    fn limit_error(&self, what: &str) -> ConvertError {
        CoreError::SecurityLimitExceeded(format!("PDF page {}: {what}", self.page_number)).into()
    }

    fn decode_stream(&mut self, stream: &Stream) -> Result<Vec<u8>> {
        match stream.decompressed_content_with_limit(ContentBudget::PER_PAGE) {
            Ok(data) => {
                self.out.unreadable |= flate_was_cut_off(stream, &data);
                Ok(data)
            }
            Err(lopdf::Error::Decompress(DecompressError::MemoryLimitExceeded { limit })) => {
                Err(self.limit_error(&format!("content stream exceeds {limit} bytes")))
            }
            Err(_) => {
                self.out.unreadable = true;
                Ok(Vec::new())
            }
        }
    }

    fn charge(&mut self, bytes: usize) -> Result<()> {
        // A floor keeps millions of empty forms from being free.
        let cost = bytes.max(64);
        match (
            self.page_budget.checked_sub(cost),
            self.budget.document.checked_sub(cost),
        ) {
            (Some(page), Some(document)) => {
                self.page_budget = page;
                self.budget.document = document;
                Ok(())
            }
            _ => Err(self.limit_error("page content is too large to process")),
        }
    }

    fn run(
        &mut self,
        content: &[u8],
        resources: Option<&'a Dictionary>,
        base: Matrix,
        visibility: TextVisibility,
    ) -> Result<()> {
        self.charge(content.len())?;
        let mut state = GraphicsState {
            ctm: base,
            font: None,
            size: 0.0,
            char_spacing: 0.0,
            word_spacing: 0.0,
            horizontal_scale: 1.0,
            leading: 0.0,
            rise: 0.0,
            visibility,
        };
        let mut saved: Vec<GraphicsState<'a>> = Vec::new();
        let (mut text, mut line) = (Matrix::IDENTITY, Matrix::IDENTITY);
        let mut path = PathStats::default();

        let mut tokenizer = tokens::Tokenizer::new(content);
        while let Some(op) = tokenizer.next_operator() {
            match op.name {
                b"q" => {
                    if saved.len() == Self::MAX_SAVED_STATES {
                        return Err(self.limit_error("too many nested graphics states"));
                    }
                    saved.push(state.clone());
                }
                b"Q" => {
                    if let Some(previous) = saved.pop() {
                        state = previous;
                    }
                }
                b"cm" => {
                    if let Some(m) = op.numbers::<6>() {
                        state.ctm = Matrix(m).then(state.ctm);
                    }
                }

                b"BT" => (text, line) = (Matrix::IDENTITY, Matrix::IDENTITY),
                b"Tr" => state.visibility.render_mode = first_number(&op).unwrap_or(3.0) as u8,
                b"g" | b"G" | b"rg" | b"RG" | b"k" | b"K" | b"cs" | b"CS" | b"sc" | b"SC"
                | b"scn" | b"SCN" => {
                    state.visibility.set_color(&op);
                }
                b"gs" => {
                    if let Some(Operand::Name(name)) = op.operands.back()
                        && let Some((_, object)) = resource(self.pdf, resources, b"ExtGState", name)
                        && let Ok(gs) = object.as_dict()
                    {
                        let alpha = |key| gs.get(key).ok().and_then(|v| object_number(self.pdf, v));
                        if let Some(a) = alpha(b"ca") {
                            state.visibility.fill_alpha = Some(a);
                        }
                        if let Some(a) = alpha(b"CA") {
                            state.visibility.stroke_alpha = Some(a);
                        }
                    }
                }
                b"Tf" => {
                    if let (Some(Operand::Name(name)), Some([size])) =
                        (op.operands.iter().rev().nth(1), op.numbers::<1>())
                    {
                        state.font = self.font(resources, name)?;
                        state.size = size;
                    }
                }
                b"Tc" => state.char_spacing = first_number(&op).unwrap_or(state.char_spacing),
                b"Tw" => state.word_spacing = first_number(&op).unwrap_or(state.word_spacing),
                b"Tz" => {
                    state.horizontal_scale =
                        first_number(&op).map_or(state.horizontal_scale, |v| v / 100.0);
                }
                b"TL" => state.leading = first_number(&op).unwrap_or(state.leading),
                b"Ts" => state.rise = first_number(&op).unwrap_or(state.rise),
                b"Td" | b"TD" => {
                    if let Some([x, y]) = op.numbers::<2>() {
                        if op.name == b"TD" {
                            state.leading = -y;
                        }
                        line = Matrix::translate(x, y).then(line);
                        text = line;
                    }
                }
                b"Tm" => {
                    if let Some(m) = op.numbers::<6>() {
                        line = Matrix(m);
                        text = line;
                    }
                }
                b"T*" => {
                    line = Matrix::translate(0.0, -state.leading).then(line);
                    text = line;
                }
                b"Tj" | b"TJ" => {
                    if let Some(operand) = op.operands.back() {
                        self.show(&state, &mut text, operand)?;
                    }
                }
                b"'" | b"\"" => {
                    if op.name == b"\""
                        && let (Some(word), Some(char)) = (
                            op.operands.front().and_then(Operand::number),
                            op.operands.get(1).and_then(Operand::number),
                        )
                    {
                        (state.word_spacing, state.char_spacing) = (word, char);
                    }
                    line = Matrix::translate(0.0, -state.leading).then(line);
                    text = line;
                    if let Some(operand) = op.operands.back() {
                        self.show(&state, &mut text, operand)?;
                    }
                }

                b"Do" => {
                    if let Some(Operand::Name(name)) = op.operands.back() {
                        self.paint_object(resources, name, state.ctm, state.visibility)?;
                    }
                }
                b"BI" => self.paint_image(None, state.ctm, state.visibility.clip)?,

                b"BMC" | b"BDC" => self.open_marked_content(&op, resources)?,
                b"EMC" => {
                    if let Some(MarkedContent::ActualText { text, consumed }) =
                        self.marked_content.pop()
                    {
                        self.out.hidden_text |= consumed != text.len();
                    }
                }

                b"m" => path.move_to(op.numbers::<2>(), state.ctm),
                b"l" => path.line_to(op.numbers::<2>(), state.ctm),
                b"c" | b"v" | b"y" => path.segments += 1,
                b"re" => path.rectangle(op.numbers::<4>(), state.ctm),
                b"sh" => self.out.painted_graphics = true,
                b"W" | b"W*" => state
                    .visibility
                    .intersect(path.rectangle.filter(|_| path.segments == 4)),
                b"S" | b"s" | b"f" | b"F" | b"f*" | b"B" | b"B*" | b"b" | b"b*" => {
                    let stroked = !matches!(op.name, b"f" | b"F" | b"f*");
                    if !matches!(op.name, b"S" | b"s")
                        && path.segments == 4
                        && state.visibility.fill_alpha.unwrap_or(1.0) > 0.0
                        && let Some(rect) = path.rectangle
                    {
                        if self.backgrounds.len() == 64 {
                            self.backgrounds.pop_front();
                        }
                        let rect = state
                            .visibility
                            .clip
                            .map_or(rect, |clip| rect.intersect(clip));
                        self.cover_text(rect)?;
                        self.backgrounds.push_back((rect, state.visibility.fill));
                    }
                    std::mem::take(&mut path).paint(stroked, &mut self.out);
                }
                b"n" => path = PathStats::default(),
                _ => {}
            }
        }
        Ok(())
    }

    fn open_marked_content(
        &mut self,
        op: &tokens::Operator<'_>,
        resources: Option<&'a Dictionary>,
    ) -> Result<()> {
        if self.marked_content.len() == Self::MAX_SAVED_STATES {
            return Err(self.limit_error("too many nested marked-content sections"));
        }
        // Leave layer visibility to the renderer. In particular, text on a switched-off
        // layer must never appear in a review copy of an editable document.
        if matches!(op.operands.front(), Some(Operand::Name(name)) if name == b"OC") {
            self.marked_content.push(MarkedContent::Optional);
            self.out.hidden_text = true;
            return Ok(());
        }
        let raw = match op.operands.back() {
            Some(Operand::Dictionary(entries)) => entries
                .iter()
                .find(|(key, _)| key == b"ActualText")
                .and_then(|(_, value)| match value {
                    Operand::Text(bytes) => Some(bytes.as_slice()),
                    _ => None,
                }),
            Some(Operand::Name(name)) if op.name == b"BDC" => {
                resource(self.pdf, resources, b"Properties", name)
                    .and_then(|(_, o)| o.as_dict().ok())
                    .and_then(|d| d.get_deref(b"ActualText", self.pdf).ok())
                    .and_then(|o| o.as_str().ok())
            }
            _ => None,
        };
        let text = raw
            .map(|bytes| Object::String(bytes.to_vec(), lopdf::StringFormat::Literal))
            .and_then(|o| lopdf::decode_text_string(&o).ok())
            // Word marks line-end hyphens as soft hyphens; the visible glyph is the better text.
            .filter(|t| t.chars().any(|c| c != '\u{AD}' && !c.is_control()));
        self.marked_content.push(match text {
            Some(text) => MarkedContent::ActualText { text, consumed: 0 },
            None => MarkedContent::Plain,
        });
        Ok(())
    }

    fn font(
        &mut self,
        resources: Option<&'a Dictionary>,
        name: &[u8],
    ) -> Result<Option<Rc<fonts::Font<'a>>>> {
        let Some(dict) =
            resource(self.pdf, resources, b"Font", name).and_then(|(_, o)| o.as_dict().ok())
        else {
            return Ok(None);
        };
        // The address identifies the dictionary: the document is borrowed for the whole scan.
        let key = std::ptr::from_ref(dict);
        if let Some(font) = self.fonts.get(&key) {
            return Ok(Some(Rc::clone(font)));
        }
        let font = Rc::new(fonts::Font::load(self.pdf, dict)?);
        self.fonts.insert(key, Rc::clone(&font));
        Ok(Some(font))
    }

    fn show(
        &mut self,
        state: &GraphicsState<'a>,
        text: &mut Matrix,
        operand: &Operand,
    ) -> Result<()> {
        let items = match operand {
            Operand::Array(items) => items.as_slice(),
            single => std::slice::from_ref(single),
        };
        let letterspaced = is_letterspaced(state, items);
        for item in items {
            match item {
                Operand::Number(adjust) => {
                    let shift = -adjust / 1000.0 * state.size * state.horizontal_scale;
                    *text = Matrix::translate(shift, 0.0).then(*text);
                }
                Operand::Text(bytes) => {
                    let Some(font) = &state.font else {
                        self.out.unknown_glyphs += bytes.len();
                        continue;
                    };
                    font.for_each_glyph(bytes, |glyph, is_space| {
                        if self.glyphs.len() <= Self::MAX_GLYPHS_PER_PAGE {
                            self.show_glyph(state, text, glyph, is_space, letterspaced);
                        }
                    });
                    if self.glyphs.len() > Self::MAX_GLYPHS_PER_PAGE {
                        return Err(self.limit_error("too many glyphs for text visibility checks"));
                    }
                }
                _ => {}
            }
        }
        Ok(())
    }

    fn show_glyph(
        &mut self,
        state: &GraphicsState<'a>,
        text: &mut Matrix,
        glyph: &fonts::Glyph,
        is_space: bool,
        letterspaced: bool,
    ) {
        let to_page = text.then(state.ctm);
        let start = to_page.apply(0.0, state.rise);
        let spacing = state.char_spacing + if is_space { state.word_spacing } else { 0.0 };
        let advance = (glyph.width * state.size + spacing) * state.horizontal_scale;
        let ink = if letterspaced {
            advance
        } else {
            advance - state.char_spacing * state.horizontal_scale
        };
        let end = to_page.apply(ink, state.rise);
        *text = Matrix::translate(advance, 0.0).then(*text);

        for section in &mut self.marked_content {
            match section {
                MarkedContent::Optional => return,
                MarkedContent::ActualText { text, consumed } => {
                    if text[*consumed..].starts_with(glyph.text.as_ref()) {
                        *consumed += glyph.text.len();
                    } else {
                        self.out.hidden_text = true;
                    }
                }
                MarkedContent::Plain => {}
            }
        }
        // Negative spacing can take a space back completely, so that no gap is visible.
        let shown = if is_space
            && glyph.width > 0.0
            && glyph.width * state.size + spacing < 0.05 * state.size
        {
            ""
        } else {
            &*glyph.text
        };

        let [a, b, c, d, ..] = to_page.0;
        let length = a.hypot(b);
        // A clip can include the pen origin but none of the next digit. Exclude
        // letter spacing from the estimate of where the ink itself is drawn.
        let glyph_width = glyph.width * state.size * state.horizontal_scale;
        let center = to_page.apply(glyph_width * 0.5, state.rise + state.size * 0.35);
        let on_page = |point: (f64, f64)| {
            let (u, v) = self.page_box.upright(point.0, point.1);
            (0.0..=1.0).contains(&u)
                && (0.0..=1.0).contains(&v)
                && state
                    .visibility
                    .clip
                    .is_none_or(|clip| clip.contains(point))
        };
        // A nominal font size is meaningless without the text matrix and CTM.
        // Below one page unit, or almost parallel axes, require visual review.
        let em_width = length * (state.size * state.horizontal_scale).abs();
        let em_height = ((a * d - b * c) * state.size).abs() / length;
        let clipped = !on_page(center);
        if !is_space
            && (!on_page(start)
                || clipped
                || !state.visibility.paints(center, &self.backgrounds)
                || !em_width.is_finite()
                || !em_height.is_finite()
                || em_width < 1.0
                || em_height < 1.0)
        {
            self.out.hidden_text = true;
            self.out.clipped_text |= clipped;
            return;
        }
        self.out.unverified_print_glyph |= glyph.reserved_print_code;
        if length > 0.0 && length.is_finite() {
            let sign = if state.size < 0.0 { -1.0 } else { 1.0 };
            let height = (c.hypot(d) * state.size.abs()).max(0.1);
            let forward = [a, b, -a, -b][self.page_box.quarter_turns as usize];
            self.out.ambiguous_order |=
                forward * sign * state.horizontal_scale.signum() < 0.98 * length;
            self.text.push(
                shown,
                start,
                PenPosition {
                    end,
                    direction: (a / length * sign, b / length * sign),
                    size: height,
                },
            );
            if !is_space && !shown.trim().is_empty() {
                self.glyphs.push(PaintedGlyph {
                    center,
                    height,
                    line: self.text.lines.len(),
                });
            }
        } else {
            self.text.current.push_str(shown);
        }
        match glyph.certainty {
            fonts::Certainty::Known => {}
            fonts::Certainty::Guessed => self.out.guessed_glyphs += 1,
            fonts::Certainty::Unknown => self.out.unknown_glyphs += 1,
        }
    }

    fn paint_object(
        &mut self,
        resources: Option<&'a Dictionary>,
        name: &[u8],
        ctm: Matrix,
        visibility: TextVisibility,
    ) -> Result<()> {
        let Some((id, stream)) = resource(self.pdf, resources, b"XObject", name)
            .and_then(|(id, o)| Some((id, o.as_stream().ok()?)))
        else {
            self.out.unreadable = true;
            return Ok(());
        };
        let dict = &stream.dict;
        if dict.has(b"OC") {
            self.out.hidden_text = true;
            return Ok(());
        }
        match dict
            .get_deref(b"Subtype", self.pdf)
            .and_then(Object::as_name)
        {
            Ok(b"Image") => self.paint_image(id, ctm, visibility.clip),
            Ok(b"Form") => self.paint_form(id, stream, resources, ctm, visibility),
            _ => {
                self.out.unreadable = true;
                Ok(())
            }
        }
    }

    fn paint_form(
        &mut self,
        id: Option<ObjectId>,
        stream: &'a Stream,
        parent_resources: Option<&'a Dictionary>,
        ctm: Matrix,
        visibility: TextVisibility,
    ) -> Result<()> {
        // Streams are always indirect objects, so a form without an id cannot be painted.
        let Some(id) = id else {
            self.out.unreadable = true;
            return Ok(());
        };
        if self.active_forms.contains(&id) || self.active_forms.len() >= Self::MAX_FORM_DEPTH {
            return Err(
                self.limit_error("form objects are nested too deeply or contain themselves")
            );
        }
        let content = match self.forms.get(&id) {
            Some(content) => Rc::clone(content),
            None => {
                let content = Rc::new(self.decode_stream(stream)?);
                self.forms.insert(id, Rc::clone(&content));
                content
            }
        };
        let matrix = stream
            .dict
            .get_deref(b"Matrix", self.pdf)
            .and_then(Object::as_array)
            .ok()
            .and_then(|m| {
                let values: Vec<f64> = m
                    .iter()
                    .filter_map(|o| object_number(self.pdf, o))
                    .collect();
                values.try_into().ok().map(Matrix)
            })
            .unwrap_or(Matrix::IDENTITY);
        let resources = stream
            .dict
            .get_deref(b"Resources", self.pdf)
            .and_then(Object::as_dict)
            .ok()
            .or(parent_resources);

        let ctm = matrix.then(ctm);
        let mut visibility = visibility;
        let mut bounds = PathStats::default();
        if let Some([x0, y0, x1, y1]) = array_of(self.pdf, &stream.dict, b"BBox")
            && let [Some(x), Some(y), Some(right), Some(top)] =
                [x0, y0, x1, y1].map(|n| object_number(self.pdf, n))
        {
            bounds.rectangle(Some([x, y, right - x, top - y]), ctm);
        }
        visibility.intersect(bounds.rectangle);
        self.active_forms.push(id);
        let result = self.run(&content, resources, ctm, visibility);
        self.active_forms.pop();
        result
    }

    fn paint_image(
        &mut self,
        object: Option<ObjectId>,
        ctm: Matrix,
        clip: Option<ClipRect>,
    ) -> Result<()> {
        if self.out.images.len() == Self::MAX_IMAGES_PER_PAGE {
            return Err(self.limit_error("too many images"));
        }
        let corners =
            [(0.0, 0.0), (1.0, 0.0), (0.0, 1.0), (1.0, 1.0)].map(|(x, y)| ctm.apply(x, y));
        // Compare in PDF page coordinates before rotation and normalization.
        // Allow sub-point rounding of the independent image and clip matrices.
        let page = ClipRect {
            x0: self.page_box.left,
            y0: self.page_box.bottom,
            x1: self.page_box.left + self.page_box.width,
            y1: self.page_box.bottom + self.page_box.height,
        };
        let area = clip.map_or(page, |bounds| page.intersect(bounds));
        self.out.clipped_image |= corners.iter().any(|&(x, y)| {
            !(area.x0 - 0.5..=area.x1 + 0.5).contains(&x)
                || !(area.y0 - 0.5..=area.y1 + 0.5).contains(&y)
        });
        let corners = corners.map(|(x, y)| self.page_box.upright(x, y));
        let min = |f: fn(&(f64, f64)) -> f64| corners.iter().map(f).fold(f64::INFINITY, f64::min);
        let max =
            |f: fn(&(f64, f64)) -> f64| corners.iter().map(f).fold(f64::NEG_INFINITY, f64::max);
        self.out.images.push(PaintedImage {
            object,
            left: min(|c| c.0),
            top: min(|c| c.1),
            right: max(|c| c.0),
            bottom: max(|c| c.1),
        });
        Ok(())
    }
}

fn first_number(op: &tokens::Operator<'_>) -> Option<f64> {
    op.numbers::<1>().map(|[v]| v)
}

/// Shape statistics of the path under construction, in page space.
#[derive(Default)]
struct PathStats {
    segments: usize,
    rectangle: Option<ClipRect>,
    vertical_rules: usize,
    thin_columns: usize,
    boxes: usize,
    at: Option<(f64, f64)>,
}

impl PathStats {
    fn move_to(&mut self, to: Option<[f64; 2]>, ctm: Matrix) {
        self.at = to.map(|[x, y]| ctm.apply(x, y));
    }

    fn line_to(&mut self, to: Option<[f64; 2]>, ctm: Matrix) {
        self.segments += 1;
        let to = to.map(|[x, y]| ctm.apply(x, y));
        if let (Some(from), Some(to)) = (self.at, to)
            && (from.0 - to.0).abs() < 1.0
            && (from.1 - to.1).abs() > 8.0
        {
            self.vertical_rules += 1;
        }
        self.at = to;
    }

    fn rectangle(&mut self, rect: Option<[f64; 4]>, ctm: Matrix) {
        self.segments += 4;
        let Some([x, y, w, h]) = rect else { return };
        let (from, to) = (ctm.apply(x, y), ctm.apply(x + w, y + h));
        let [a, b, c, d, ..] = ctm.0;
        if (b == 0.0 && c == 0.0) || (a == 0.0 && d == 0.0) {
            self.rectangle = Some(ClipRect {
                x0: from.0.min(to.0),
                y0: from.1.min(to.1),
                x1: from.0.max(to.0),
                y1: from.1.max(to.1),
            });
        }
        let (w, h) = ((from.0 - to.0).abs(), (from.1 - to.1).abs());
        if w < 3.0 && h > 8.0 {
            self.thin_columns += 1;
        } else if w > 10.0 && h > 8.0 {
            self.boxes += 1;
        }
    }

    fn paint(self, stroked: bool, page: &mut PageContent) {
        // Even a single thin horizontal fill can strike out a decision or a value.
        page.painted_graphics |= self.segments > 0;
        page.vertical_rules += self.thin_columns;
        if stroked {
            page.vertical_rules += self.vertical_rules;
            page.boxes += self.boxes;
        }
    }
}

/// Looks up a named resource and follows references; also returns the object's own id.
fn resource<'a>(
    pdf: &'a LopdfDoc,
    resources: Option<&'a Dictionary>,
    category: &[u8],
    name: &[u8],
) -> Option<(Option<ObjectId>, &'a Object)> {
    let entry = resources?
        .get_deref(category, pdf)
        .and_then(Object::as_dict)
        .ok()?
        .get(name)
        .ok()?;
    pdf.dereference(entry).ok()
}

fn object_number(pdf: &LopdfDoc, object: &Object) -> Option<f64> {
    let value = match pdf.dereference(object).ok()?.1 {
        Object::Integer(v) => *v as f64,
        Object::Real(v) => *v,
        _ => return None,
    };
    value.is_finite().then_some(value)
}

/// `lopdf` returns whatever it could inflate from a damaged stream. The zlib checksum tells a cut
/// off page from a complete one.
fn flate_was_cut_off(stream: &Stream, decoded: &[u8]) -> bool {
    let plain_flate = stream
        .filters()
        .is_ok_and(|f| matches!(f.as_slice(), [b"FlateDecode" | b"Fl"]))
        && !stream.dict.has(b"DecodeParms");
    if !plain_flate {
        return false;
    }
    let (mut a, mut b) = (1u32, 0u32);
    for chunk in decoded.chunks(5_552) {
        for &byte in chunk {
            a += u32::from(byte);
            b += a;
        }
        a %= 65_521;
        b %= 65_521;
    }
    let checksum = (b << 16 | a).to_be_bytes();
    // Line breaks before `endstream` may be counted into the stream length.
    let tail = &stream.content[stream.content.len().saturating_sub(12)..];
    !tail.windows(4).any(|w| w == checksum)
}

// ---------------------------------------------------------------------------------------------
// Content stream tokens
// ---------------------------------------------------------------------------------------------

/// Streaming tokenizer for PDF content streams. Unlike `lopdf::content::Content::decode` it keeps
/// one operator in memory at a time, so a hostile page cannot expand into millions of objects.
mod tokens {
    use std::collections::VecDeque;

    /// No PDF operator takes more operands; older leftovers are dropped.
    const MAX_OPERANDS: usize = 64;
    const MAX_NESTING: usize = 32;

    #[derive(Debug, Clone, PartialEq)]
    pub enum Operand {
        Number(f64),
        Name(Vec<u8>),
        Text(Vec<u8>),
        Array(Vec<Operand>),
        Dictionary(Vec<(Vec<u8>, Operand)>),
        /// Booleans and anything else no operator here needs.
        Other,
    }

    impl Operand {
        pub fn number(&self) -> Option<f64> {
            match self {
                Self::Number(v) => Some(*v),
                _ => None,
            }
        }
    }

    pub struct Operator<'a> {
        pub name: &'a [u8],
        pub operands: VecDeque<Operand>,
    }

    impl Operator<'_> {
        /// The last `N` operands as numbers, or `None` if there are fewer.
        pub fn numbers<const N: usize>(&self) -> Option<[f64; N]> {
            let first = self.operands.len().checked_sub(N)?;
            let mut out = [0.0; N];
            for (slot, operand) in out.iter_mut().zip(self.operands.iter().skip(first)) {
                *slot = operand.number().filter(|v| v.is_finite())?;
            }
            Some(out)
        }
    }

    pub struct Tokenizer<'a> {
        data: &'a [u8],
        pos: usize,
    }

    fn is_space(b: u8) -> bool {
        matches!(b, 0 | b'\t' | b'\n' | 0x0C | b'\r' | b' ')
    }

    fn is_delimiter(b: u8) -> bool {
        matches!(
            b,
            b'(' | b')' | b'<' | b'>' | b'[' | b']' | b'{' | b'}' | b'/' | b'%'
        )
    }

    enum Token<'a> {
        Operand(Operand),
        Keyword(&'a [u8]),
        CloseArray,
        CloseDictionary,
    }

    impl<'a> Tokenizer<'a> {
        pub fn new(data: &'a [u8]) -> Self {
            Self { data, pos: 0 }
        }

        pub fn next_operator(&mut self) -> Option<Operator<'a>> {
            let mut operands = VecDeque::new();
            loop {
                match self.token(0)? {
                    Token::Operand(operand) => {
                        if operands.len() == MAX_OPERANDS {
                            operands.pop_front();
                        }
                        operands.push_back(operand);
                    }
                    Token::Keyword(b"BI") => {
                        self.inline_image();
                        return Some(Operator {
                            name: b"BI",
                            operands: VecDeque::new(),
                        });
                    }
                    Token::Keyword(name) => return Some(Operator { name, operands }),
                    Token::CloseArray | Token::CloseDictionary => {}
                }
            }
        }

        fn peek(&self) -> Option<u8> {
            self.data.get(self.pos).copied()
        }

        fn skip_blank(&mut self) {
            while let Some(b) = self.peek() {
                if b == b'%' {
                    while self.peek().is_some_and(|b| b != b'\n' && b != b'\r') {
                        self.pos += 1;
                    }
                } else if is_space(b) {
                    self.pos += 1;
                } else {
                    break;
                }
            }
        }

        fn regular_run(&mut self) -> &'a [u8] {
            let start = self.pos;
            while self
                .peek()
                .is_some_and(|b| !is_space(b) && !is_delimiter(b))
            {
                self.pos += 1;
            }
            &self.data[start..self.pos]
        }

        fn token(&mut self, depth: usize) -> Option<Token<'a>> {
            self.skip_blank();
            let first = self.peek()?;
            let next = self.data.get(self.pos + 1).copied();
            let operand = match first {
                b'/' => {
                    self.pos += 1;
                    Operand::Name(unescape_name(self.regular_run()))
                }
                b'(' => Operand::Text(self.literal_string()),
                b'<' if next == Some(b'<') => {
                    self.pos += 2;
                    Operand::Dictionary(self.dictionary(depth)?)
                }
                b'<' => Operand::Text(self.hex_string()),
                b'>' if next == Some(b'>') => {
                    self.pos += 2;
                    return Some(Token::CloseDictionary);
                }
                b'[' => {
                    self.pos += 1;
                    let mut items = Vec::new();
                    // Deeper brackets are flattened into this array instead of recursing.
                    while let Some(token) = (depth < MAX_NESTING)
                        .then(|| self.token(depth + 1))
                        .flatten()
                    {
                        match token {
                            Token::Operand(item) => items.push(item),
                            Token::CloseArray => break,
                            // An operator inside an array means the bracket was never closed.
                            Token::Keyword(name) => {
                                self.pos -= name.len();
                                break;
                            }
                            Token::CloseDictionary => {}
                        }
                    }
                    Operand::Array(items)
                }
                b']' => {
                    self.pos += 1;
                    return Some(Token::CloseArray);
                }
                b')' | b'>' | b'{' | b'}' => {
                    self.pos += 1;
                    Operand::Other
                }
                _ => {
                    let run = self.regular_run();
                    match run {
                        b"true" | b"false" | b"null" => Operand::Other,
                        _ => match parse_number(run) {
                            Some(v) => Operand::Number(v),
                            None => return Some(Token::Keyword(run)),
                        },
                    }
                }
            };
            Some(Token::Operand(operand))
        }

        fn dictionary(&mut self, depth: usize) -> Option<Vec<(Vec<u8>, Operand)>> {
            let mut entries = Vec::new();
            let mut key: Option<Vec<u8>> = None;
            if depth >= MAX_NESTING {
                return Some(entries);
            }
            loop {
                match self.token(depth + 1)? {
                    Token::CloseDictionary => break,
                    Token::Operand(value) => match (key.take(), value) {
                        (Some(name), value) => entries.push((name, value)),
                        (None, Operand::Name(name)) => key = Some(name),
                        (None, _) => {}
                    },
                    Token::CloseArray | Token::Keyword(_) => {}
                }
            }
            Some(entries)
        }

        fn literal_string(&mut self) -> Vec<u8> {
            self.pos += 1;
            let mut out = Vec::new();
            let mut open = 1usize;
            while let Some(b) = self.peek() {
                self.pos += 1;
                match b {
                    b'(' => open += 1,
                    b')' => {
                        open -= 1;
                        if open == 0 {
                            break;
                        }
                    }
                    b'\\' => {
                        self.escape(&mut out);
                        continue;
                    }
                    _ => {}
                }
                out.push(b);
            }
            out
        }

        fn escape(&mut self, out: &mut Vec<u8>) {
            let Some(b) = self.peek() else { return };
            self.pos += 1;
            match b {
                b'n' => out.push(b'\n'),
                b'r' => out.push(b'\r'),
                b't' => out.push(b'\t'),
                b'b' => out.push(8),
                b'f' => out.push(12),
                b'\r' => {
                    if self.peek() == Some(b'\n') {
                        self.pos += 1;
                    }
                }
                b'\n' => {}
                b'0'..=b'7' => {
                    let mut value = u32::from(b - b'0');
                    for _ in 0..2 {
                        match self.peek() {
                            Some(d @ b'0'..=b'7') => {
                                value = value * 8 + u32::from(d - b'0');
                                self.pos += 1;
                            }
                            _ => break,
                        }
                    }
                    out.push(value as u8);
                }
                other => out.push(other),
            }
        }

        fn hex_string(&mut self) -> Vec<u8> {
            self.pos += 1;
            let mut out = Vec::new();
            let mut high: Option<u8> = None;
            while let Some(b) = self.peek() {
                self.pos += 1;
                if b == b'>' {
                    break;
                }
                let Some(digit) = (b as char).to_digit(16) else {
                    continue;
                };
                match high.take() {
                    Some(h) => out.push(h << 4 | digit as u8),
                    None => high = Some(digit as u8),
                }
            }
            out.extend(high.map(|h| h << 4));
            out
        }

        /// Skip inline image bytes, using pixel dimensions for unfiltered data.
        fn inline_image(&mut self) {
            let (mut width, mut height) = (0.0, 0.0);
            let mut bits = 1.0;
            let mut components = Some(1.0);
            let mut filtered = false;
            let mut key: Option<Vec<u8>> = None;
            while let Some(token) = self.token(0) {
                let value = match token {
                    Token::Keyword(b"ID") => break,
                    // Not an image header after all; the caller continues with this operator.
                    Token::Keyword(name) => {
                        self.pos -= name.len();
                        return;
                    }
                    Token::Operand(value) => value,
                    _ => continue,
                };
                let Some(name) = key.take() else {
                    if let Operand::Name(name) = value {
                        key = Some(name);
                    }
                    continue;
                };
                match (name.as_slice(), &value) {
                    (b"W" | b"Width", Operand::Number(v)) => width = *v,
                    (b"H" | b"Height", Operand::Number(v)) => height = *v,
                    (b"BPC" | b"BitsPerComponent", Operand::Number(v)) => bits = *v,
                    (b"F" | b"Filter", _) => filtered = true,
                    (b"CS" | b"ColorSpace", Operand::Name(space)) => {
                        components = match space.as_slice() {
                            b"G" | b"DeviceGray" => Some(1.0),
                            b"RGB" | b"DeviceRGB" => Some(3.0),
                            b"CMYK" | b"DeviceCMYK" => Some(4.0),
                            _ => None,
                        };
                    }
                    (b"CS" | b"ColorSpace", _) => components = None,
                    _ => {}
                }
            }
            self.pos += 1;
            let raw_len = components
                .filter(|_| !filtered)
                .map(|c| (width * bits * c / 8.0).ceil() * height)
                .filter(|v| (1.0..1e9).contains(v))
                .map(|v| v as usize);
            self.skip_image_data(raw_len);
        }

        fn skip_image_data(&mut self, raw_len: Option<usize>) {
            if let Some(end) = raw_len.and_then(|len| self.pos.checked_add(len))
                && let Some(rest) = self.data.get(end..)
                && let Some(blank) = rest.iter().take(3).position(|b| !is_space(*b))
                && rest[blank..].starts_with(b"EI")
            {
                self.pos = end + blank + 2;
                return;
            }
            // Compressed data may contain "EI" by chance; what follows a real one is plain text.
            let ends_here = |at: usize| {
                let after = &self.data[at + 2..self.data.len().min(at + 18)];
                is_space(self.data[at - 1])
                    && self.data[at..].starts_with(b"EI")
                    && after.first().is_none_or(|b| is_space(*b))
                    && after
                        .iter()
                        .all(|&b| is_space(b) || (0x20..0x7F).contains(&b))
            };
            self.pos = (self.pos.max(1)..self.data.len().saturating_sub(1))
                .find(|&at| ends_here(at))
                .map_or(self.data.len(), |at| at + 2);
        }
    }

    fn parse_number(run: &[u8]) -> Option<f64> {
        if !matches!(run.first()?, b'0'..=b'9' | b'+' | b'-' | b'.') {
            return None;
        }
        let text = std::str::from_utf8(run).ok()?;
        // Some producers write "--5" or "12.-3"; readers use the leading valid part.
        text.parse().ok().or_else(|| {
            let digits = text.trim_start_matches(['-', '+']);
            let end = digits
                .find(|c: char| !c.is_ascii_digit() && c != '.')
                .unwrap_or(digits.len());
            let value = digits[..end].parse::<f64>().ok()?;
            Some(if text.starts_with('-') { -value } else { value })
        })
    }

    pub fn unescape_name(raw: &[u8]) -> Vec<u8> {
        let mut out = Vec::with_capacity(raw.len());
        let mut i = 0;
        while i < raw.len() {
            let hex = |at: usize| raw.get(at).and_then(|b| (*b as char).to_digit(16));
            if raw[i] == b'#'
                && let (Some(h), Some(l)) = (hex(i + 1), hex(i + 2))
            {
                out.push((h << 4 | l) as u8);
                i += 3;
            } else {
                out.push(raw[i]);
                i += 1;
            }
        }
        out
    }
}

// ---------------------------------------------------------------------------------------------
// Fonts
// ---------------------------------------------------------------------------------------------

/// Turns character codes into text and advance widths.
///
/// `lopdf` quietly falls back to `StandardEncoding` and drops codes it cannot map, which yields
/// plausible but wrong text. Here every code carries how sure its text is, so the caller can
/// refuse a page instead of losing letters.
mod fonts {
    use std::cell::RefCell;
    use std::collections::HashMap;
    use std::rc::Rc;

    use lopdf::{DecompressError, Dictionary, Document as LopdfDoc, Encoding, Error, Object};
    use udfora_core::CoreError;

    use super::object_number;
    use crate::error::Result;

    /// Real ToUnicode maps and font programs stay far below this.
    const MAX_FONT_STREAM_BYTES: usize = 8 * 1024 * 1024;

    #[derive(Debug, Clone, Copy, PartialEq)]
    pub enum Certainty {
        Known,
        /// The font hides its own table; the letter is what the standard table would give.
        Guessed,
        Unknown,
    }

    #[derive(Debug, Clone)]
    pub struct Glyph {
        pub text: Rc<str>,
        pub reserved_print_code: bool,
        /// Advance in text space units (1.0 is the font size).
        pub width: f64,
        pub certainty: Certainty,
    }

    pub struct Font<'a> {
        kind: Kind<'a>,
    }

    enum Kind<'a> {
        /// One byte per code, resolved up front.
        Simple(Vec<Glyph>),
        Composite(Box<Composite<'a>>),
    }

    struct Composite<'a> {
        map: CompositeMap<'a>,
        widths: HashMap<u32, f64>,
        width_ranges: Vec<(u32, u32, f64)>,
        default_width: f64,
        symbols: SymbolSet,
        cache: RefCell<HashMap<u16, Glyph>>,
    }

    enum CompositeMap<'a> {
        ToUnicode(Encoding<'a>),
        /// Predefined `Uni...` CMaps, whose codes are UTF-16 already.
        Utf16,
        Missing,
    }

    impl<'a> Font<'a> {
        pub fn load(pdf: &'a LopdfDoc, dict: &'a Dictionary) -> Result<Self> {
            let subtype = name_of(pdf, dict, b"Subtype").unwrap_or_default();
            let kind = if subtype == b"Type0" {
                Kind::Composite(Box::new(Composite::load(pdf, dict)?))
            } else {
                Kind::Simple(load_simple(pdf, dict, subtype)?)
            };
            Ok(Self { kind })
        }

        /// Calls `show` for every code in `bytes`; the flag marks a single-byte space, the only
        /// code word spacing applies to.
        pub fn for_each_glyph(&self, bytes: &[u8], mut show: impl FnMut(&Glyph, bool)) {
            match &self.kind {
                Kind::Simple(glyphs) => {
                    for &code in bytes {
                        show(&glyphs[usize::from(code)], code == b' ');
                    }
                }
                Kind::Composite(font) => {
                    for pair in bytes.chunks(2) {
                        let code = pair.iter().fold(0u16, |v, &b| v << 8 | u16::from(b));
                        show(&font.glyph(code), false);
                    }
                }
            }
        }
    }

    // -- Composite fonts -----------------------------------------------------------------------

    impl<'a> Composite<'a> {
        fn load(pdf: &'a LopdfDoc, dict: &'a Dictionary) -> Result<Self> {
            let cmap_name = name_of(pdf, dict, b"Encoding").unwrap_or_default();
            let map = match checked(dict.get_font_encoding_with_limit(pdf, MAX_FONT_STREAM_BYTES))?
            {
                Some(encoding @ Encoding::UnicodeMapEncoding(_)) => {
                    CompositeMap::ToUnicode(encoding)
                }
                _ if cmap_name.starts_with(b"Uni")
                    && [&b"UCS2"[..], b"UTF16"]
                        .iter()
                        .any(|kind| cmap_name.windows(kind.len()).any(|w| w == *kind)) =>
                {
                    CompositeMap::Utf16
                }
                _ => CompositeMap::Missing,
            };
            let mut font = Self {
                map,
                widths: HashMap::new(),
                width_ranges: Vec::new(),
                default_width: 1.0,
                symbols: SymbolSet::of(pdf, dict),
                cache: RefCell::default(),
            };
            let descendant = dict
                .get_deref(b"DescendantFonts", pdf)
                .and_then(Object::as_array)
                .ok()
                .and_then(|a| a.first())
                .and_then(|o| pdf.dereference(o).ok())
                .and_then(|(_, o)| o.as_dict().ok());
            if let Some(descendant) = descendant {
                font.read_widths(pdf, descendant);
            }
            Ok(font)
        }

        fn read_widths(&mut self, pdf: &LopdfDoc, descendant: &Dictionary) {
            if let Some(width) = descendant
                .get(b"DW")
                .ok()
                .and_then(|o| object_number(pdf, o))
            {
                self.default_width = width / 1000.0;
            }
            let Ok(list) = descendant.get_deref(b"W", pdf).and_then(Object::as_array) else {
                return;
            };
            let number = |o: Option<&Object>| o.and_then(|o| object_number(pdf, o));
            let mut i = 0;
            while let Some(first) = number(list.get(i)) {
                let first = first as u32;
                let run = list
                    .get(i + 1)
                    .and_then(|o| pdf.dereference(o).ok())
                    .and_then(|(_, o)| o.as_array().ok());
                if let Some(run) = run {
                    for (cid, width) in (first..).zip(run) {
                        if let Some(width) = object_number(pdf, width) {
                            self.widths.insert(cid, width / 1000.0);
                        }
                    }
                    i += 2;
                } else {
                    let (Some(last), Some(width)) =
                        (number(list.get(i + 1)), number(list.get(i + 2)))
                    else {
                        return;
                    };
                    self.width_ranges.push((first, last as u32, width / 1000.0));
                    i += 3;
                }
            }
        }

        fn glyph(&self, code: u16) -> Glyph {
            if let Some(glyph) = self.cache.borrow().get(&code) {
                return glyph.clone();
            }
            let text = match &self.map {
                CompositeMap::ToUnicode(map) => {
                    LopdfDoc::decode_text(map, &code.to_be_bytes()).unwrap_or_default()
                }
                CompositeMap::Utf16 => String::from_utf16_lossy(&[code]),
                CompositeMap::Missing => String::new(),
            };
            let cid = u32::from(code);
            let width = self.widths.get(&cid).copied().or_else(|| {
                self.width_ranges
                    .iter()
                    .find(|(first, last, _)| (*first..=*last).contains(&cid))
                    .map(|(_, _, width)| *width)
            });
            let glyph = resolved(
                text,
                width.unwrap_or(self.default_width),
                Certainty::Known,
                self.symbols,
            );
            self.cache.borrow_mut().insert(code, glyph.clone());
            glyph
        }
    }

    // -- Simple fonts --------------------------------------------------------------------------

    fn load_simple(pdf: &LopdfDoc, dict: &Dictionary, subtype: &[u8]) -> Result<Vec<Glyph>> {
        let to_unicode = to_unicode_table(pdf, dict)?;
        let (names, base) = encoding_names(pdf, dict)?;
        let widths = SimpleWidths::load(pdf, dict, subtype);
        let symbols = SymbolSet::of(pdf, dict);
        // In LibreOffice's single-byte TrueType subsets, code 00 can point to
        // .notdef even when ToUnicode maps it to the original character. This
        // is specific to local exports. A zero byte in a CID is entirely normal.
        let check_zero = subtype == b"TrueType"
            && !dict.has(b"Encoding")
            && dict.has(b"ToUnicode")
            && dict
                .get_deref(b"FirstChar", pdf)
                .and_then(Object::as_i64)
                .ok()
                == Some(0);
        Ok((0u8..=255)
            .map(|code| {
                let at = usize::from(code);
                let (text, certainty) = if !to_unicode[at].is_empty() {
                    (to_unicode[at].clone(), Certainty::Known)
                } else if let Some(name) = names.get(&code) {
                    (glyph_name_text(name).unwrap_or_default(), Certainty::Known)
                } else {
                    base[at].clone()
                };
                let width = widths.width(code, &text);
                let mut glyph = resolved(text, width, certainty, symbols);
                glyph.reserved_print_code = check_zero && code == 0;
                glyph
            })
            .collect())
    }

    fn to_unicode_table(pdf: &LopdfDoc, dict: &Dictionary) -> Result<Vec<String>> {
        let mut table = vec![String::new(); 256];
        let Ok(stream) = dict.get(b"ToUnicode") else {
            return Ok(table);
        };
        // Presented as a composite font so that lopdf returns the bare map, without merging in
        // its StandardEncoding fallback.
        let mut probe = font_probe(b"Type0");
        probe.set("ToUnicode", stream.clone());
        if let Some(map @ Encoding::UnicodeMapEncoding(_)) =
            checked(probe.get_font_encoding_with_limit(pdf, MAX_FONT_STREAM_BYTES))?
        {
            for (code, slot) in (0u8..=255).zip(&mut table) {
                let text = LopdfDoc::decode_text(&map, &[code]).unwrap_or_default();
                if !text.contains('\u{FFFD}') {
                    *slot = text;
                }
            }
        }
        Ok(table)
    }

    type NamedCodes = HashMap<u8, Vec<u8>>;
    type BaseTable = Vec<(String, Certainty)>;

    /// Glyph names from `/Differences` and the table for every other code.
    fn encoding_names(pdf: &LopdfDoc, dict: &Dictionary) -> Result<(NamedCodes, BaseTable)> {
        let mut names = NamedCodes::new();
        let mut base_name: Option<Vec<u8>> = None;
        match dict.get_deref(b"Encoding", pdf) {
            Ok(Object::Name(name)) => base_name = Some(name.clone()),
            Ok(Object::Dictionary(encoding)) => {
                base_name = name_of(pdf, encoding, b"BaseEncoding").map(<[u8]>::to_vec);
                if let Ok(list) = encoding
                    .get_deref(b"Differences", pdf)
                    .and_then(Object::as_array)
                {
                    let mut code = 0u8;
                    for item in list {
                        match item {
                            Object::Integer(start) => code = *start as u8,
                            Object::Name(name) => {
                                names.insert(code, name.clone());
                                code = code.wrapping_add(1);
                            }
                            _ => {}
                        }
                    }
                }
            }
            _ => {}
        }

        if let Some(name) = base_name
            && matches!(
                name.as_slice(),
                b"StandardEncoding"
                    | b"MacRomanEncoding"
                    | b"WinAnsiEncoding"
                    | b"MacExpertEncoding"
            )
        {
            return Ok((names, named_table(&name, Certainty::Known)));
        }

        let descriptor = dict
            .get_deref(b"FontDescriptor", pdf)
            .and_then(Object::as_dict)
            .ok();
        let program = |key: &[u8]| descriptor.is_some_and(|d| d.has(key));
        if program(b"FontFile")
            && let Some((builtin, standard)) = type1_encoding(pdf, descriptor)?
        {
            for (code, name) in builtin {
                names.entry(code).or_insert(name);
            }
            let rest = if standard {
                named_table(b"StandardEncoding", Certainty::Known)
            } else {
                vec![(String::new(), Certainty::Unknown); 256]
            };
            return Ok((names, rest));
        }

        let base_font = name_of(pdf, dict, b"BaseFont").unwrap_or_default();
        let is_symbol_font = [&b"Symbol"[..], b"Dingbats", b"Wingdings", b"Webdings"]
            .iter()
            .any(|kind| base_font.windows(kind.len()).any(|w| w == *kind));
        let base = if is_symbol_font {
            vec![(String::new(), Certainty::Unknown); 256]
        } else if program(b"FontFile2") {
            named_table(b"MacRomanEncoding", Certainty::Guessed)
        } else if program(b"FontFile") || program(b"FontFile3") {
            named_table(b"StandardEncoding", Certainty::Guessed)
        } else {
            named_table(b"StandardEncoding", Certainty::Known)
        };
        Ok((names, base))
    }

    fn named_table(encoding: &[u8], certainty: Certainty) -> BaseTable {
        let mut probe = font_probe(b"Type1");
        probe.set("Encoding", Object::Name(encoding.to_vec()));
        let pdf = LopdfDoc::new();
        let Ok(encoding) = probe.get_font_encoding(&pdf) else {
            return vec![(String::new(), Certainty::Unknown); 256];
        };
        (0u8..=255)
            .map(|code| {
                let text = LopdfDoc::decode_text(&encoding, &[code]).unwrap_or_default();
                (text, certainty)
            })
            .collect()
    }

    /// Built-in encoding of an embedded Type 1 program: named codes, or `true` when the program
    /// declares `StandardEncoding`.
    fn type1_encoding(
        pdf: &LopdfDoc,
        descriptor: Option<&Dictionary>,
    ) -> Result<Option<(NamedCodes, bool)>> {
        let Some(stream) = descriptor
            .and_then(|d| d.get_deref(b"FontFile", pdf).ok())
            .and_then(|o| o.as_stream().ok())
        else {
            return Ok(None);
        };
        let Some(program) = checked(stream.decompressed_content_with_limit(MAX_FONT_STREAM_BYTES))?
        else {
            return Ok(None);
        };
        let find =
            |data: &[u8], needle: &[u8]| data.windows(needle.len()).position(|w| w == needle);
        let clear_text = &program[..find(&program, b"eexec").unwrap_or(program.len())];
        let Some(at) = find(clear_text, b"/Encoding") else {
            return Ok(None);
        };
        let section = &clear_text[at + b"/Encoding".len()..];
        if section.trim_ascii_start().starts_with(b"StandardEncoding") {
            return Ok(Some((NamedCodes::new(), true)));
        }
        let mut names = NamedCodes::new();
        let words: Vec<&[u8]> = section
            .split(|b| b.is_ascii_whitespace())
            .filter(|w| !w.is_empty())
            .take_while(|w| !matches!(*w, b"def" | b"readonly"))
            .collect();
        for entry in words.windows(3) {
            if entry[0] == b"dup"
                && let Some(code) = std::str::from_utf8(entry[1])
                    .ok()
                    .and_then(|v| v.parse().ok())
                && let Some(name) = entry[2].strip_prefix(b"/")
            {
                names.insert(code, name.to_vec());
            }
        }
        Ok((!names.is_empty()).then_some((names, false)))
    }

    /// Text for a PostScript glyph name (Adobe Glyph List plus the `uniXXXX` conventions).
    fn glyph_name_text(name: &[u8]) -> Option<String> {
        let name = name
            .split(|&b| b == b'.')
            .next()
            .filter(|n| !n.is_empty())?;
        if name.contains(&b'_') {
            return name.split(|&b| b == b'_').map(glyph_name_text).collect();
        }
        let hex = |digits: &[u8]| {
            u32::from_str_radix(std::str::from_utf8(digits).ok()?, 16)
                .ok()
                .and_then(char::from_u32)
        };
        if let Some(digits) = name.strip_prefix(b"uni")
            && digits.len() >= 4
            && digits.len() % 4 == 0
        {
            return digits.chunks(4).map(hex).collect();
        }
        if let Some(digits) = name.strip_prefix(b"u")
            && (4..=6).contains(&digits.len())
            && let Some(c) = hex(digits)
        {
            return Some(c.to_string());
        }
        match name {
            b"nbspace" | b"nonbreakingspace" => return Some("\u{A0}".to_string()),
            b"sfthyphen" | b"softhyphen" => return Some("\u{AD}".to_string()),
            _ => {}
        }
        let mut probe = font_probe(b"Type1");
        let mut encoding = Dictionary::new();
        encoding.set(
            "Differences",
            Object::Array(vec![Object::Integer(1), Object::Name(name.to_vec())]),
        );
        probe.set("Encoding", encoding);
        let pdf = LopdfDoc::new();
        let text = LopdfDoc::decode_text(&probe.get_font_encoding(&pdf).ok()?, &[1]).ok()?;
        (!text.is_empty()).then_some(text)
    }

    struct SimpleWidths {
        first: i64,
        widths: Vec<Option<f64>>,
        missing: Option<f64>,
        monospaced: bool,
    }

    impl SimpleWidths {
        fn load(pdf: &LopdfDoc, dict: &Dictionary, subtype: &[u8]) -> Self {
            // Type 3 widths are in glyph space; every other font uses thousandths.
            let unit = if subtype == b"Type3" {
                dict.get_deref(b"FontMatrix", pdf)
                    .and_then(Object::as_array)
                    .ok()
                    .and_then(|m| object_number(pdf, m.first()?))
                    .unwrap_or(0.001)
            } else {
                0.001
            };
            let widths = dict
                .get_deref(b"Widths", pdf)
                .and_then(Object::as_array)
                .map(|list| {
                    list.iter()
                        .take(256)
                        .map(|w| object_number(pdf, w).map(|w| w * unit))
                        .collect()
                })
                .unwrap_or_default();
            let first = dict
                .get_deref(b"FirstChar", pdf)
                .and_then(Object::as_i64)
                .unwrap_or(0);
            let missing = dict
                .get_deref(b"FontDescriptor", pdf)
                .and_then(Object::as_dict)
                .ok()
                .and_then(|d| object_number(pdf, d.get(b"MissingWidth").ok()?))
                .map(|w| w * unit);
            let monospaced = name_of(pdf, dict, b"BaseFont")
                .is_some_and(|n| n.windows(7).any(|w| w == b"Courier"));
            Self {
                first,
                widths,
                missing,
                monospaced,
            }
        }

        fn width(&self, code: u8, text: &str) -> f64 {
            if !self.widths.is_empty() {
                return usize::try_from(i64::from(code) - self.first)
                    .ok()
                    .and_then(|i| self.widths.get(i).copied().flatten())
                    .or(self.missing)
                    .unwrap_or(0.0);
            }
            // The 14 standard fonts may omit widths; Helvetica-like averages keep word gaps right.
            match text.chars().next() {
                _ if self.monospaced => 0.6,
                Some(' ' | 'i' | 'ı' | 'l' | 'j' | 't' | 'f' | 'I' | '.' | ',' | ':' | ';') => {
                    0.28
                }
                Some('m' | 'w' | 'M' | 'W') => 0.83,
                Some(c) if c.is_uppercase() => 0.69,
                _ => 0.55,
            }
        }
    }

    // -- Helpers -------------------------------------------------------------------------------

    fn font_probe(subtype: &[u8]) -> Dictionary {
        let mut probe = Dictionary::new();
        probe.set("Type", Object::Name(b"Font".to_vec()));
        probe.set("Subtype", Object::Name(subtype.to_vec()));
        probe
    }

    fn name_of<'a>(pdf: &'a LopdfDoc, dict: &'a Dictionary, key: &[u8]) -> Option<&'a [u8]> {
        dict.get_deref(key, pdf).and_then(Object::as_name).ok()
    }

    /// Bombs stop the conversion; every other font defect only costs the text its certainty.
    fn checked<T>(result: lopdf::Result<T>) -> Result<Option<T>> {
        match result {
            Ok(value) => Ok(Some(value)),
            Err(Error::Decompress(DecompressError::MemoryLimitExceeded { limit })) => {
                Err(CoreError::SecurityLimitExceeded(format!(
                    "PDF font data exceeds {limit} bytes after decompression"
                ))
                .into())
            }
            Err(_) => Ok(None),
        }
    }

    /// Symbol fonts whose private-use codes have a well-known meaning.
    #[derive(Debug, Clone, Copy, PartialEq)]
    enum SymbolSet {
        None,
        Symbol,
        Wingdings,
    }

    impl SymbolSet {
        fn of(pdf: &LopdfDoc, dict: &Dictionary) -> Self {
            let name = name_of(pdf, dict, b"BaseFont").unwrap_or_default();
            let contains = |part: &[u8]| name.windows(part.len()).any(|w| w == part);
            // Wingdings 2 and 3 use other tables.
            if contains(b"Wingdings") && !contains(b"Wingdings2") && !contains(b"Wingdings3") {
                Self::Wingdings
            } else if contains(b"Symbol") {
                Self::Symbol
            } else {
                Self::None
            }
        }

        /// Word exports bullets and check boxes as private-use codes that no UYAP font can show.
        fn readable(self, c: char) -> char {
            match (self, c) {
                (_, c) if c.is_control() => ' ',
                (Self::Symbol, '\u{F0B7}') => '•',
                (Self::Wingdings, '\u{F0A7}') => '▪',
                (Self::Wingdings, '\u{F0D8}') => '➢',
                (Self::Wingdings, '\u{F0FB}') => '✗',
                (Self::Wingdings, '\u{F0FC}') => '✓',
                (Self::Wingdings, '\u{F0FD}') => '☒',
                (Self::Wingdings, '\u{F0FE}') => '☑',
                (Self::Wingdings, '\u{F0A8}' | '\u{F06F}') => '☐',
                (_, c) => c,
            }
        }
    }

    fn resolved(text: String, width: f64, certainty: Certainty, symbols: SymbolSet) -> Glyph {
        let unknown = text.is_empty() || text.contains('\u{FFFD}');
        let text: String = if unknown {
            "\u{FFFD}".to_string()
        } else {
            text.chars().map(|c| symbols.readable(c)).collect()
        };
        Glyph {
            text: expand_ligatures(text).into(),
            reserved_print_code: false,
            width: if width.is_finite() { width } else { 0.0 },
            certainty: if unknown {
                Certainty::Unknown
            } else {
                certainty
            },
        }
    }

    fn expand_ligatures(text: String) -> String {
        if !text.contains(|c| ('\u{FB00}'..='\u{FB04}').contains(&c)) {
            return text;
        }
        ["ff", "fi", "fl", "ffi", "ffl"]
            .iter()
            .zip('\u{FB00}'..='\u{FB04}')
            .fold(text, |t, (plain, ligature)| t.replace(ligature, plain))
    }
}
