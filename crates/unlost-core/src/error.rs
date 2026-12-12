use std::path::PathBuf;

/// An error that stops a whole operation.
///
/// Problems with individual files (unreadable, missing, damaged) do not stop an
/// operation; they are recorded in its report instead.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("{}: {source}", .path.display())]
    Io {
        path: PathBuf,
        #[source]
        source: std::io::Error,
    },

    #[error("not found or not a folder: {}", .0.display())]
    NotAFolder(PathBuf),

    #[error("No original files were selected. Check the source and file filters.")]
    NoOriginals,

    #[error("invalid pattern `{pattern}`: {message}")]
    Pattern { pattern: String, message: String },

    #[error("cannot use manifest {}: {message}", .path.display())]
    Manifest { path: PathBuf, message: String },

    #[error("{0}")]
    Invalid(String),

    #[error("cancelled")]
    Cancelled,
}

pub type Result<T, E = Error> = std::result::Result<T, E>;

impl Error {
    pub(crate) fn io(path: impl Into<PathBuf>, source: std::io::Error) -> Self {
        Error::Io {
            path: path.into(),
            source,
        }
    }

    /// The error message without the file path, for per-file report entries that
    /// already show the path.
    pub fn short_message(&self) -> String {
        match self {
            Error::Io { source, .. } => source.to_string(),
            other => other.to_string(),
        }
    }
}
