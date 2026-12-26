use thiserror::Error;
use udfora_core::CoreError;
use udfora_document::ModelError;
use udfora_render::RenderError;
use udfora_udf::UdfError;

pub type Result<T> = std::result::Result<T, ConvertError>;

#[derive(Debug, Error)]
pub enum ConvertError {
    #[error(transparent)]
    Core(#[from] CoreError),

    #[error(transparent)]
    Model(#[from] ModelError),

    #[error(transparent)]
    Udf(#[from] UdfError),

    #[error(transparent)]
    Render(#[from] RenderError),

    #[error("invalid or corrupted DOCX document: {0}")]
    InvalidDocx(String),

    #[error("invalid or corrupted PDF document: {0}")]
    InvalidPdf(String),

    #[error("invalid or corrupted source document: {0}")]
    InvalidDocument(String),

    #[error("encrypted or password-protected documents cannot be converted automatically")]
    EncryptedDocument,

    #[error("conversion mode '{mode}' is not available for {format}: {reason}")]
    UnsupportedModeForFormat {
        format: String,
        mode: String,
        reason: String,
    },

    #[error("local visual rendering backend unavailable: {0}")]
    LocalRendererUnavailable(String),

    #[error(
        "document contains no extractable text layer for editable mode; retry explicitly with --mode visual (Udfora never switches modes silently)"
    )]
    EditableModeRequiresTextLayer,

    #[error("input file is already a UDF document; use 'udfora validate' or 'udfora inspect'")]
    InputAlreadyUdf,

    #[error("conversion blocked by validation gate (fail-closed): {0}")]
    ValidationFailed(String),

    #[error("conversion cancelled by user")]
    Cancelled,
}
