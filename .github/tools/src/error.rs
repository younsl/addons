use std::io;
use std::path::PathBuf;

pub type Result<T> = std::result::Result<T, Error>;

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("{program} could not be started: {source}")]
    Spawn { program: String, source: io::Error },
    #[error("{program} failed: {detail}")]
    Command { program: String, detail: String },
    #[error("{}: {source}", path.display())]
    Io { path: PathBuf, source: io::Error },
    #[error("{context}: {source}")]
    Json {
        context: String,
        source: serde_json::Error,
    },
    #[error("GHCR refused a pull token for {0}")]
    TokenRefused(String),
    #[error("GHCR lookup for {image} failed (HTTP {status})")]
    Lookup { image: String, status: String },
    #[error("{field} not found in {file}")]
    MissingField { field: &'static str, file: String },
    #[error("nothing to release matches {0}")]
    UnknownSelection(String),
    #[error("{0} produced no report: {1}")]
    NoReport(&'static str, String),
    #[error("vulnerable lockfiles: {}", .0.join(", "))]
    Vulnerable(Vec<String>),
    #[error("HOME is not set")]
    NoHome,
}

impl Error {
    pub fn io(path: impl Into<PathBuf>) -> impl FnOnce(io::Error) -> Self {
        let path = path.into();
        move |source| Self::Io { path, source }
    }

    pub fn json(context: impl Into<String>) -> impl FnOnce(serde_json::Error) -> Self {
        let context = context.into();
        move |source| Self::Json { context, source }
    }
}
