use thiserror::Error;

/// Engine-level failure. Validation problems are reported through
/// [`crate::CompatibilityReport`] instead; thiserror variants cover
/// operational failures (IO, media probing, ffmpeg execution).
#[derive(Debug, Error)]
pub enum EngineError {
    #[error("io: {0}")]
    Io(#[from] std::io::Error),

    #[error("json: {0}")]
    Json(#[from] serde_json::Error),

    #[error("artifact: {0}")]
    Artifact(String),

    #[error("media: {0}")]
    Media(String),

    #[error("export: {0}")]
    Export(String),

    #[error("unsupported: {0}")]
    Unsupported(String),
}

pub type Result<T> = std::result::Result<T, EngineError>;
