use thiserror::Error;

#[derive(Debug, Error)]
pub enum ForgeError {
    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),

    #[error("JSON error: {0}")]
    Json(#[from] serde_json::Error),

    #[error("Regex error: {0}")]
    Regex(#[from] fancy_regex::Error),

    #[error("HTTP error: {0}")]
    Http(String),

    #[error("ZIP archive error: {0}")]
    Zip(#[from] zip::result::ZipError),

    #[error("Invalid ASAR archive: {0}")]
    InvalidAsar(String),

    #[error("TARGET_NOT_FOUND: {0}")]
    TargetNotFound(String),

    #[error("PATTERN_MISMATCH: {0}")]
    PatternMismatch(String),

    #[error("Integrity verification failed: {0}")]
    IntegrityFailed(String),

    #[error("Backup error: {0}")]
    Backup(String),

    #[error("Platform operation failed: {0}")]
    Platform(String),

    #[error("Release discovery failed: {0}")]
    Release(String),
}

pub type ForgeResult<T> = Result<T, ForgeError>;

impl From<ureq::Error> for ForgeError {
    fn from(err: ureq::Error) -> Self {
        Self::Http(err.to_string())
    }
}

impl From<native_tls::Error> for ForgeError {
    fn from(err: native_tls::Error) -> Self {
        Self::Http(err.to_string())
    }
}
