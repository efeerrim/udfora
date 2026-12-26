//! Apple Pages packages.
//!
//! The document itself is stored in an undocumented format, so the only faithful rendering inside
//! the package is the PDF preview that older Pages versions save on request. A JPEG preview shows
//! one small picture of the first page and is never passed off as the document.

use udfora_core::{
    ConversionMode, Diagnostic, DiagnosticCategory, DiagnosticCollector, DiagnosticSeverity,
    SafeZipArchive, SourceFormat, ZipEntryPolicy,
};
use udfora_document::{Block, Document};
use udfora_render::RenderError;

use crate::error::{ConvertError, Result};
use crate::pipeline::{ConversionOptions, parse_pdf};

pub fn parse_pages_bytes(
    bytes: &[u8],
    options: &ConversionOptions,
    diagnostics: &mut DiagnosticCollector,
) -> Result<Document> {
    options.ensure_not_cancelled()?;
    let archive =
        SafeZipArchive::from_bytes(bytes, &options.limits, ZipEntryPolicy::AllowSubdirectories)?;

    // Password-protected packages keep a verifier next to the encrypted content.
    if archive
        .entry_names()
        .iter()
        .any(|n| matches!(file_name(n), ".iwpv2" | ".iwph"))
    {
        return Err(ConvertError::EncryptedDocument);
    }

    let Some(preview) = archive
        .entry_names()
        .iter()
        .find(|n| is_pdf_preview(n))
        .and_then(|n| archive.get_bytes(n))
    else {
        return Err(missing_preview(&archive));
    };
    if !preview[..preview.len().min(1024)]
        .windows(5)
        .any(|w| w == b"%PDF-")
    {
        return Err(damaged_preview());
    }

    let preview_options = ConversionOptions {
        mode: ConversionMode::VisualPreservation,
        ..options.clone()
    };
    let mut doc = parse_pdf(preview, &preview_options, diagnostics).map_err(|e| match e {
        ConvertError::InvalidPdf(_) | ConvertError::Render(RenderError::InvalidPdf(_)) => {
            damaged_preview()
        }
        other => other,
    })?;
    doc.metadata.source_format = Some(SourceFormat::Pages);

    let pages = doc
        .body
        .iter()
        .filter(|b| matches!(b, Block::Paragraph(_)))
        .count();
    if pages == 0 {
        return Err(damaged_preview());
    }
    diagnostics.push(Diagnostic::new(
        "pages.rendered_from_preview",
        DiagnosticSeverity::Warning,
        DiagnosticCategory::Fidelity,
        "QuickLook/Preview.pdf",
        format!(
            "This output was made from the preview Apple Pages stored inside the file ({pages} page(s)), not from the document itself. The preview can be out of date, leave pages out or have a low resolution. Compare the page count with Pages, or export the document as DOCX or PDF."
        ),
        format!(
            "Bu çıktı belgenin kendisinden değil, Apple Pages'in dosyaya koyduğu önizlemeden ({pages} sayfa) üretildi. Önizleme güncel olmayabilir, bazı sayfaları içermeyebilir veya düşük çözünürlüklü olabilir. Sayfa sayısını Pages ile karşılaştırın ya da belgeyi DOCX veya PDF olarak dışa aktarın."
        ),
    ));
    Ok(doc)
}

fn file_name(path: &str) -> &str {
    path.rsplit('/').next().unwrap_or(path)
}

/// Matches `QuickLook/Preview.pdf` at the root or inside a zipped `Name.pages` folder.
fn is_pdf_preview(name: &str) -> bool {
    let mut parts = name.rsplit('/');
    parts
        .next()
        .is_some_and(|f| f.eq_ignore_ascii_case("Preview.pdf"))
        && parts
            .next()
            .is_some_and(|d| d.eq_ignore_ascii_case("QuickLook"))
}

fn missing_preview(archive: &SafeZipArchive) -> ConvertError {
    let picture_only = archive.entry_names().iter().any(|n| {
        let name = file_name(n).to_ascii_lowercase();
        (name.starts_with("preview") || name.starts_with("thumbnail"))
            && [".jpg", ".jpeg", ".png", ".tiff"]
                .iter()
                .any(|ext| name.ends_with(ext))
    });
    let (en, tr) = if picture_only {
        (
            "This Pages file only contains a small picture of its first page, not the full document.",
            "Bu Pages dosyasında belgenin tamamı değil, yalnızca ilk sayfanın küçük bir resmi var.",
        )
    } else {
        (
            "This Pages file contains no PDF preview, and the Pages format itself is not publicly documented.",
            "Bu Pages dosyasında PDF önizlemesi yok; Pages biçiminin kendisi de herkese açık olarak belgelenmemiş.",
        )
    };
    ConvertError::InvalidDocument(format!(
        "{en} In Apple Pages choose File > Export To > Word or PDF and convert the exported file. / {tr} Apple Pages'te Dosya > Şu Biçimde Dışa Aktar > Word veya PDF seçin ve dışa aktarılan dosyayı dönüştürün."
    ))
}

fn damaged_preview() -> ConvertError {
    ConvertError::InvalidDocument(
        "The PDF preview inside this Pages file is damaged. In Apple Pages choose File > Export To > Word or PDF and convert the exported file. / Bu Pages dosyasındaki PDF önizlemesi bozuk. Apple Pages'te Dosya > Şu Biçimde Dışa Aktar > Word veya PDF seçin ve dışa aktarılan dosyayı dönüştürün."
            .to_string(),
    )
}
