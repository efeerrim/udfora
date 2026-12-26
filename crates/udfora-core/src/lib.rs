pub mod diagnostics;
pub mod error;
pub mod format;
pub mod i18n;
pub mod io_safe;
pub mod limits;
pub mod zip_safe;

pub use diagnostics::{
    Diagnostic, DiagnosticCategory, DiagnosticCollector, DiagnosticSeverity, sanitize_text_for_log,
};
pub use error::{CoreError, Result};
pub use format::{
    SourceFormat, detect_format_from_bytes, detect_format_from_bytes_with_hint,
    detect_format_from_path,
};
pub use i18n::{ConversionMode, Locale};
pub use io_safe::{OverwritePolicy, default_output_path, redact_path_for_log, write_atomic};
pub use limits::SecurityLimits;
pub use zip_safe::{SafeZipArchive, ZipEntryPolicy};
