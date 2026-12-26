//! Blocking work and the threads it runs on.

use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use iced::Task;
use iced::futures::channel::oneshot;
use udfora_convert::{
    ConversionOptions, ConversionRecommendation, ConversionResult, ConvertError, convert_file,
    convert_file_auto,
};
use udfora_core::io_safe::read_file_bounded;
use udfora_core::{
    ConversionMode, Diagnostic, OverwritePolicy, SecurityLimits, SourceFormat, default_output_path,
};
use udfora_document::{Block, Document, Inline, Paragraph};
use udfora_platform::udf_digest;
use udfora_validate::ValidationReport;

use crate::text::{Failure, FailureKind, ModeChoice};

/// A report describes one particular archive. A later file at the same path may be
/// completely different, even when it is also a valid UDF.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Output {
    pub path: PathBuf,
    digest: [u8; 32],
}

impl Output {
    fn new(path: PathBuf, bytes: &[u8]) -> Self {
        Self {
            path,
            digest: udf_digest(bytes),
        }
    }

    #[cfg(test)]
    pub fn from_fixture(path: &Path) -> Self {
        Self::new(path.to_path_buf(), &std::fs::read(path).unwrap())
    }

    pub fn read(&self, limits: &SecurityLimits) -> Result<Vec<u8>, Failure> {
        if !self
            .path
            .symlink_metadata()
            .is_ok_and(|meta| meta.is_file())
        {
            return Err(Failure::new(FailureKind::OutputChanged));
        }
        let bytes = read_file_bounded(&self.path, limits.max_compressed_bytes)
            .map_err(|_| Failure::new(FailureKind::OutputChanged))?;
        if udf_digest(&bytes) != self.digest {
            return Err(Failure::new(FailureKind::OutputChanged));
        }
        Ok(bytes)
    }

    pub fn open(&self) -> Result<(), Failure> {
        udfora_platform::open_verified_udf(&self.path, &self.digest).map_err(|e| {
            use udfora_platform::PlatformError;
            Failure::new(match e {
                PlatformError::NotUdfFile(_)
                | PlatformError::MissingFile(_)
                | PlatformError::OutputChanged => FailureKind::OutputChanged,
                PlatformError::NoUdfAssociation => FailureKind::NoViewer,
                _ => FailureKind::OpenFailed,
            })
        })
    }

    pub fn open_folder(&self) -> Result<(), Failure> {
        let directory = self
            .path
            .parent()
            .ok_or_else(|| Failure::new(FailureKind::FolderOpenFailed))?;
        udfora_platform::open_output_folder(directory)
            .map_err(|_| Failure::new(FailureKind::FolderOpenFailed))
    }
}

/// Deeply nested documents need more room than a thread gets by default.
const STACK_BYTES: usize = 8 * 1024 * 1024;
const MAX_OUTLINE_ENTRIES: usize = 400;
const MAX_OUTLINE_CHARS: usize = 300;

/// Runs `work` on a thread of its own and never on the thread that draws the window. If the thread
/// cannot start or breaks down, `on_failure` supplies the result.
pub fn blocking<T, Message>(
    work: impl FnOnce() -> T + Send + 'static,
    on_failure: impl FnOnce(Failure) -> T + Send + 'static,
    to_message: impl Fn(T) -> Message + Send + 'static,
) -> Task<Message>
where
    T: Send + 'static,
    Message: Send + 'static,
{
    Task::perform(on_own_thread(work, on_failure), to_message)
}

async fn on_own_thread<T: Send + 'static>(
    work: impl FnOnce() -> T + Send + 'static,
    on_failure: impl FnOnce(Failure) -> T,
) -> T {
    let (sender, receiver) = oneshot::channel();
    let started = std::thread::Builder::new()
        .name("udfora-job".to_owned())
        .stack_size(STACK_BYTES)
        .spawn(move || {
            let result = catch_unwind(AssertUnwindSafe(work));
            // The window may be gone by now; then nobody needs the result.
            let _ = sender.send(result.ok());
        });
    let problem = match started {
        Ok(_) => match receiver.await {
            Ok(Some(result)) => return result,
            Ok(None) | Err(_) => "worker.stopped".to_owned(),
        },
        Err(error) => format!("worker.start ({:?})", error.kind()),
    };
    on_failure(Failure::with_detail(FailureKind::Internal, problem))
}

/// One line of the text structure Udfora read from a source document.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum OutlineEntry {
    Text(String),
    Table {
        rows: usize,
        columns: usize,
    },
    TableRow(String),
    Image,
    PageBreak,
    Unsupported(String),
    /// The structure continues, the list does not.
    More,
}

/// What a conversion produced, or would have produced if it had not been refused.
#[derive(Debug, Clone)]
pub struct Report {
    pub format: SourceFormat,
    pub mode: ConversionMode,
    /// Present when Udfora chose the mode.
    pub recommendation: Option<ConversionRecommendation>,
    /// `None` when the result failed validation and nothing was written.
    pub output: Option<Output>,
    pub output_bytes: u64,
    pub rendered_dpi: Option<u16>,
    pub validation: ValidationReport,
    pub diagnostics: Vec<Diagnostic>,
    pub outline: Vec<OutlineEntry>,
}

impl Report {
    fn new(result: ConversionResult, recommendation: Option<ConversionRecommendation>) -> Self {
        Self {
            format: result.source_format,
            mode: result.mode,
            recommendation,
            output: result
                .output_path
                .map(|path| Output::new(path, &result.udf_bytes)),
            output_bytes: result.output_bytes_len as u64,
            rendered_dpi: result.rendered_dpi,
            validation: result.validation,
            diagnostics: result.diagnostics,
            outline: outline(&result.intermediate_document),
        }
    }
}

#[derive(Debug, Clone)]
pub enum ConversionOutcome {
    Completed(Arc<Report>),
    /// The result failed validation. Nothing was written; the report says why.
    Refused(Arc<Report>),
    Failed(Failure),
    Cancelled,
}

#[derive(Debug, Clone)]
pub struct ConversionRequest {
    pub input: PathBuf,
    /// `None` writes next to the source under the default name.
    pub output: Option<PathBuf>,
    pub mode: ModeChoice,
    pub dpi: u16,
    pub number_copies: bool,
    pub cancel: Arc<AtomicBool>,
}

impl ConversionRequest {
    fn options(&self) -> ConversionOptions {
        ConversionOptions {
            mode: self.mode.explicit().unwrap_or(ConversionMode::Editable),
            overwrite: OverwritePolicy::Forbid,
            visual_dpi: self.dpi,
            cancel: Some(self.cancel.clone()),
            ..ConversionOptions::default()
        }
    }

    /// Blocks. Must run on a background thread.
    pub fn run(self) -> ConversionOutcome {
        if self.cancel.load(Ordering::Relaxed) {
            return ConversionOutcome::Cancelled;
        }
        let options = self.options();
        let destination = match self.destination() {
            Ok(path) => path,
            Err(error) => return ConversionOutcome::Failed(error),
        };
        let output = destination.as_deref();
        let converted = if self.mode == ModeChoice::Automatic {
            convert_file_auto(&self.input, output, &options)
                .map(|o| Report::new(o.result, Some(o.recommendation)))
        } else {
            convert_file(&self.input, output, &options).map(|r| Report::new(r, None))
        };
        match converted {
            Ok(report) => ConversionOutcome::Completed(Arc::new(report)),
            Err(ConvertError::Cancelled) => ConversionOutcome::Cancelled,
            Err(error @ ConvertError::ValidationFailed(_)) => {
                let failure = Failure::from(&error);
                // Re-running a rejected automatic print check can start Calc
                // twice more without producing any additional diagnostics.
                if matches!(
                    failure.kind,
                    FailureKind::PreviewUnverified
                        | FailureKind::LayoutUnverified
                        | FailureKind::ImagePrint
                        | FailureKind::GlyphPrint
                ) || (self.mode == ModeChoice::Automatic
                    && failure.kind == FailureKind::SpreadsheetPrint)
                {
                    return ConversionOutcome::Failed(failure);
                }
                match self.refused_report(&options) {
                    Ok(report) => ConversionOutcome::Refused(Arc::new(report)),
                    Err(ConvertError::Cancelled) => ConversionOutcome::Cancelled,
                    Err(_) => ConversionOutcome::Failed(failure),
                }
            }
            Err(error) => ConversionOutcome::Failed(self.explain(&error)),
        }
    }

    /// A chosen destination that goes away must never be recreated or silently replaced by
    /// the source directory. The engine is still the final authority on atomic no-clobber.
    pub(crate) fn destination(&self) -> Result<Option<PathBuf>, Failure> {
        if let Some(output) = &self.output
            && !output.parent().is_some_and(|p| {
                p.is_dir() && p.canonicalize().is_ok_and(|canonical| canonical == p)
            })
        {
            return Err(Failure::new(FailureKind::OutputFolder));
        }
        if self.number_copies {
            let base = self
                .output
                .clone()
                .unwrap_or_else(|| default_output_path(&self.input));
            if base.symlink_metadata().is_ok() {
                let free =
                    free_name(&base).ok_or_else(|| Failure::new(FailureKind::NameExhausted))?;
                return Ok(Some(free));
            }
        }
        Ok(self.output.clone())
    }

    /// Repeats a refused conversion in memory, because the error does not carry its diagnostics.
    fn refused_report(&self, options: &ConversionOptions) -> Result<Report, ConvertError> {
        let bytes = read_file_bounded(&self.input, options.limits.max_compressed_bytes)?;
        let extension = self.input.extension().and_then(|e| e.to_str());
        let mut options = options.clone();
        let mut recommendation = None;
        if self.mode == ModeChoice::Automatic {
            let chosen =
                udfora_convert::recommend_conversion_with_options(&bytes, extension, &options)?;
            options.mode = chosen.recommended_mode;
            recommendation = Some(chosen);
        }
        let result = udfora_convert::convert_bytes_with_hint(&bytes, extension, &options)?;
        Ok(Report::new(result, recommendation))
    }

    /// The engine reports "permission denied" without saying for which of the two files.
    fn explain(&self, error: &ConvertError) -> Failure {
        let mut failure = Failure::from(error);
        if failure.kind == FailureKind::ReadDenied && std::fs::File::open(&self.input).is_ok() {
            failure.kind = FailureKind::WriteDenied;
        }
        failure
    }
}

/// Looks into a document and says which mode fits, without converting it.
pub fn inspect(
    path: &Path,
    dpi: u16,
    cancel: Arc<AtomicBool>,
) -> Result<Option<ConversionRecommendation>, Failure> {
    let options = ConversionOptions {
        visual_dpi: dpi,
        cancel: Some(cancel),
        ..ConversionOptions::default()
    };
    let limits = &options.limits;
    let bytes =
        read_file_bounded(path, limits.max_compressed_bytes).map_err(|e| Failure::from(&e))?;
    let extension = path.extension().and_then(|e| e.to_str());
    // An extension alone cannot tell whether guessing the mode would start Writer or Calc.
    let format = udfora_core::detect_format_from_bytes_with_hint(&bytes, extension, limits)
        .map_err(|e| Failure::from(&e))?;
    if matches!(format, SourceFormat::Doc | SourceFormat::Xls) {
        return Ok(None);
    }
    udfora_convert::recommend_conversion_with_options(&bytes, extension, &options)
        .map(Some)
        .map_err(|e| Failure::from(&e))
}

/// The first free name next to `path`: `karar (2).udf`, `karar (3).udf` and so on.
fn free_name(path: &Path) -> Option<PathBuf> {
    let stem = path.file_stem()?;
    (2..1000)
        .map(|n| {
            let mut name = stem.to_os_string();
            name.push(format!(" ({n}).udf"));
            path.with_file_name(name)
        })
        .find(|candidate| {
            std::fs::symlink_metadata(candidate)
                .is_err_and(|e| e.kind() == std::io::ErrorKind::NotFound)
        })
}

fn outline(document: &Document) -> Vec<OutlineEntry> {
    let mut entries = Vec::new();
    for block in &document.body {
        if entries.len() >= MAX_OUTLINE_ENTRIES {
            entries.truncate(MAX_OUTLINE_ENTRIES);
            entries.push(OutlineEntry::More);
            break;
        }
        match block {
            Block::Paragraph(paragraph) => outline_paragraph(paragraph, &mut entries),
            Block::Table(table) => {
                entries.push(OutlineEntry::Table {
                    rows: table.rows.len(),
                    columns: table.column_count,
                });
                for row in table.rows.iter().take(MAX_OUTLINE_ENTRIES) {
                    let mut line = String::new();
                    for cell in &row.cells {
                        if !line.is_empty() {
                            line.push_str("  |  ");
                        }
                        for block in &cell.blocks {
                            if let Block::Paragraph(p) = block {
                                line.push_str(p.plain_text().trim());
                                line.push(' ');
                            }
                        }
                        if line.len() > 4 * MAX_OUTLINE_CHARS {
                            break;
                        }
                    }
                    entries.push(OutlineEntry::TableRow(shortened(&line)));
                }
            }
            Block::PageBreak | Block::SectionBreak(_) => entries.push(OutlineEntry::PageBreak),
            Block::Unsupported(element) => {
                let text = element
                    .fallback_text
                    .as_deref()
                    .unwrap_or(&element.source_tag);
                entries.push(OutlineEntry::Unsupported(shortened(text)));
            }
        }
    }
    entries
}

fn outline_paragraph(paragraph: &Paragraph, entries: &mut Vec<OutlineEntry>) {
    let text = shortened(&paragraph.plain_text());
    if !text.is_empty() {
        entries.push(OutlineEntry::Text(text));
    }
    for inline in &paragraph.inlines {
        if matches!(inline, Inline::Image(_)) {
            entries.push(OutlineEntry::Image);
        }
    }
}

fn shortened(text: &str) -> String {
    let words = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if words.chars().count() <= MAX_OUTLINE_CHARS {
        return words;
    }
    let mut cut: String = words.chars().take(MAX_OUTLINE_CHARS).collect();
    cut.push('…');
    cut
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use std::io::Write;
    use std::sync::atomic::Ordering;

    pub fn docx(paragraphs: &[&str]) -> Vec<u8> {
        let body: String = paragraphs
            .iter()
            .map(|p| format!("<w:p><w:r><w:t>{p}</w:t></w:r></w:p>"))
            .collect();
        let document = format!(
            r#"<?xml version="1.0" encoding="UTF-8"?><w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:body>{body}</w:body></w:document>"#
        );
        let types = r#"<?xml version="1.0" encoding="UTF-8"?><Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Override PartName="/word/document.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml"/></Types>"#;
        let mut zip = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
        for (name, content) in [
            ("[Content_Types].xml", types),
            ("word/document.xml", &document),
        ] {
            zip.start_file(name, zip::write::SimpleFileOptions::default())
                .unwrap();
            zip.write_all(content.as_bytes()).unwrap();
        }
        zip.finish().unwrap().into_inner()
    }

    /// One page with a grey rectangle.
    pub fn pdf_without_text() -> Vec<u8> {
        let content = "0.4 g 100 300 200 100 re f";
        let objects = [
            "<< /Type /Catalog /Pages 2 0 R >>".to_owned(),
            "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_owned(),
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 595 842] /Contents 4 0 R /Resources << >> >>"
                .to_owned(),
            format!("<< /Length {} >>\nstream\n{content}\nendstream", content.len()),
        ];
        let mut out = "%PDF-1.4\n".to_owned();
        let mut offsets = Vec::new();
        for (index, object) in objects.iter().enumerate() {
            offsets.push(out.len());
            out += &format!("{} 0 obj\n{object}\nendobj\n", index + 1);
        }
        let xref = out.len();
        out += "xref\n0 5\n0000000000 65535 f \n";
        for offset in offsets {
            out += &format!("{offset:010} 00000 n \n");
        }
        out += &format!("trailer\n<< /Size 5 /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n");
        out.into_bytes()
    }

    pub fn request(input: PathBuf, mode: ModeChoice) -> ConversionRequest {
        ConversionRequest {
            input,
            output: None,
            mode,
            dpi: 150,
            number_copies: false,
            cancel: Arc::default(),
        }
    }

    fn file(dir: &tempfile::TempDir, name: &str, bytes: &[u8]) -> PathBuf {
        let path = dir.path().join(name);
        std::fs::write(&path, bytes).unwrap();
        path
    }

    #[test]
    fn automatic_mode_explains_its_choice_and_an_explicit_mode_is_kept() {
        let dir = tempfile::tempdir().unwrap();
        let input = file(&dir, "a.docx", &docx(&["Davacı vekili", "İşbu dilekçe"]));
        let ConversionOutcome::Completed(report) =
            request(input.clone(), ModeChoice::Automatic).run()
        else {
            panic!("expected a result");
        };
        let recommendation = report.recommendation.as_ref().unwrap();
        assert_eq!(recommendation.recommended_mode, report.mode);
        assert!(!recommendation.reasons_tr.is_empty());
        assert_eq!(
            report.outline[0],
            OutlineEntry::Text("Davacı vekili".into())
        );
        assert!(report.output.as_ref().unwrap().path.exists());

        // A page without text needs the visual mode, and only Automatic may choose it.
        let scan = file(&dir, "tarama.pdf", &pdf_without_text());
        let ConversionOutcome::Failed(failure) = request(scan.clone(), ModeChoice::Editable).run()
        else {
            panic!("expected a failure");
        };
        assert_eq!(failure.kind, FailureKind::NeedsTextLayer);
        assert!(!scan.with_extension("udf").exists());
        let ConversionOutcome::Completed(report) = request(scan, ModeChoice::Automatic).run()
        else {
            panic!("expected a result");
        };
        assert_eq!(report.mode, ConversionMode::VisualPreservation);
    }

    #[test]
    fn a_refused_result_lists_its_diagnostics_and_writes_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let input = file(&dir, "bozuk.docx", &docx(&["Karar \u{FFFD} metni"]));
        let outcome = request(input, ModeChoice::Editable).run();
        let ConversionOutcome::Refused(report) = outcome else {
            panic!("expected a refusal, got {outcome:?}");
        };
        assert!(report.output.is_none());
        let error = report
            .diagnostics
            .iter()
            .find(|d| d.severity == udfora_core::DiagnosticSeverity::Error)
            .unwrap();
        assert!(!error.message_tr.is_empty() && !error.message_en.is_empty());
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 1);
    }

    #[test]
    fn a_cancelled_conversion_leaves_no_files_behind() {
        let dir = tempfile::tempdir().unwrap();
        let input = file(&dir, "a.docx", &docx(&["Metin"]));
        let request = request(input, ModeChoice::Automatic);
        request.cancel.store(true, Ordering::Relaxed);
        assert!(matches!(request.run(), ConversionOutcome::Cancelled));
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 1);
    }

    #[test]
    fn an_existing_output_is_kept_and_a_free_name_is_offered() {
        let dir = tempfile::tempdir().unwrap();
        let input = file(&dir, "karar.docx", &docx(&["Metin"]));
        let taken = file(&dir, "karar.udf", b"eski");
        let mut request = request(input, ModeChoice::Automatic);
        let ConversionOutcome::Failed(failure) = request.clone().run() else {
            panic!("expected a failure");
        };
        assert_eq!(failure.kind, FailureKind::OutputExists);
        assert_eq!(std::fs::read(&taken).unwrap(), b"eski");

        file(&dir, "karar (2).udf", b"");
        request.number_copies = true;
        assert_eq!(
            request.destination().unwrap(),
            Some(dir.path().join("karar (3).udf"))
        );
        assert!(matches!(request.run(), ConversionOutcome::Completed(_)));
    }

    #[cfg(unix)]
    #[test]
    fn missing_permissions_name_the_right_side() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let input = file(&dir, "a.docx", &docx(&["Metin"]));
        let permit = |path: &Path, mode| {
            std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode)).unwrap();
        };
        permit(&input, 0o000);
        if std::fs::File::open(&input).is_ok() {
            return; // running as root, nothing is denied
        }
        let kind = |input: &Path| match request(input.to_path_buf(), ModeChoice::Automatic).run() {
            ConversionOutcome::Failed(failure) => failure.kind,
            other => panic!("expected a failure, got {other:?}"),
        };
        assert_eq!(kind(&input), FailureKind::ReadDenied);
        permit(&input, 0o600);
        permit(dir.path(), 0o500);
        assert_eq!(kind(&input), FailureKind::WriteDenied);
        permit(dir.path(), 0o700);
    }

    #[test]
    fn the_outline_is_bounded() {
        let long = "çok uzun ".repeat(200);
        let document = Document {
            body: (0..1000)
                .map(|_| Block::Paragraph(Paragraph::from_text(long.as_str())))
                .collect(),
            ..Document::default()
        };
        let entries = outline(&document);
        assert_eq!(entries.len(), MAX_OUTLINE_ENTRIES + 1);
        assert_eq!(entries.last(), Some(&OutlineEntry::More));
        let OutlineEntry::Text(first) = &entries[0] else {
            panic!("expected text");
        };
        assert!(first.chars().count() <= MAX_OUTLINE_CHARS + 1);
    }

    #[test]
    fn work_that_breaks_down_becomes_a_failure_instead_of_a_silent_stop() {
        use iced::futures::executor::block_on;
        assert_eq!(block_on(on_own_thread(|| Ok(1), Err)), Ok(1));
        let broken: Result<u8, Failure> = block_on(on_own_thread(|| panic!("bir hata"), Err));
        let failure = broken.unwrap_err();
        assert_eq!(failure.kind, FailureKind::Internal);
        assert_eq!(failure.technical.as_deref(), Some("worker.stopped"));
    }
}
