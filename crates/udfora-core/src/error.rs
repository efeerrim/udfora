use thiserror::Error;

pub type Result<T> = std::result::Result<T, CoreError>;

#[derive(Debug, Error)]
pub enum CoreError {
    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),

    #[error("security limit exceeded: {0}")]
    SecurityLimitExceeded(String),

    #[error("unsafe archive entry rejected: {0}")]
    UnsafeArchiveEntry(String),

    #[error("malformed archive: {0}")]
    MalformedArchive(String),

    #[error("output file already exists and overwrite was not authorized")]
    OutputAlreadyExists,

    #[error("refusing to overwrite the source input document")]
    OutputMatchesInput,

    #[error("unsupported or unrecognized document format: {0}")]
    UnsupportedFormat(String),

    #[error("invalid input: {0}")]
    InvalidInput(String),
}
