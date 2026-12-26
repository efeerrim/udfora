use thiserror::Error;
use udfora_core::CoreError;
use udfora_document::ModelError;

pub type Result<T> = std::result::Result<T, UdfError>;

#[derive(Debug, Error)]
pub enum UdfError {
    #[error(transparent)]
    Core(#[from] CoreError),

    #[error(transparent)]
    Model(#[from] ModelError),

    #[error("missing required content.xml at UDF archive root")]
    MissingContentXml,

    #[error("invalid XML in {entry}: {message}")]
    InvalidXml { entry: String, message: String },

    #[error("unsupported UDF XML structure: {0}")]
    UnsupportedStructure(String),

    #[error("non-numeric UTF-16 span attribute")]
    NonNumericSpan,

    #[error(
        "invalid UTF-16 offset range: startOffset={start}, length={length}, pool_utf16_len={pool_len}"
    )]
    InvalidOffset {
        start: usize,
        length: usize,
        pool_len: usize,
    },

    #[error("character encoding error: {0}")]
    Encoding(String),

    #[error("XML serialization error: {0}")]
    Serialization(String),

    #[error("archive write error: {0}")]
    ArchiveWrite(String),
}
