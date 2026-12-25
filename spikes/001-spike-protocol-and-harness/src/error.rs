//! Harness error type.

use std::fmt;
use std::io;
use std::path::PathBuf;

/// Errors from the harness library and its binaries.
#[derive(Debug)]
pub enum Error {
    /// I/O on a named path failed.
    Io { path: PathBuf, source: io::Error },
    /// An I/O failure not tied to one path, such as a child process pipe.
    Process { what: String, source: io::Error },
    /// A results file already exists; results are never overwritten.
    ResultsExist(PathBuf),
    /// Another heavy job holds the lock.
    HeavyLockHeld(PathBuf),
    /// The host check found busy processes and the run was not allowed to proceed.
    BusyHost(String),
    /// A downloaded archive failed its byte-count or digest pin.
    PinMismatch {
        what: &'static str,
        expected: String,
        actual: String,
    },
    /// An archive entry was refused by safe extraction.
    UnsafeArchiveEntry { entry: String, reason: &'static str },
    /// Download failed.
    Http(String),
    /// A JSON record could not be encoded or decoded.
    Json(String),
    /// Arrow rejected data or a schema.
    Arrow(String),
    /// LDBC files do not match the declared layout or schema.
    Layout(String),
    /// Invalid command-line or generator arguments.
    Usage(String),
}

impl Error {
    pub fn io(path: impl Into<PathBuf>) -> impl FnOnce(io::Error) -> Error {
        let path = path.into();
        move |source| Error::Io { path, source }
    }

    pub fn process(what: impl Into<String>) -> impl FnOnce(io::Error) -> Error {
        let what = what.into();
        move |source| Error::Process { what, source }
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::Io { path, source } => write!(f, "{}: {source}", path.display()),
            Error::Process { what, source } => write!(f, "{what}: {source}"),
            Error::ResultsExist(path) => {
                write!(
                    f,
                    "{} already exists; results are never overwritten",
                    path.display()
                )
            }
            Error::HeavyLockHeld(path) => {
                write!(f, "another heavy job holds {}", path.display())
            }
            Error::BusyHost(detail) => write!(f, "host is busy: {detail}"),
            Error::PinMismatch {
                what,
                expected,
                actual,
            } => {
                write!(f, "{what} mismatch: expected {expected}, got {actual}")
            }
            Error::UnsafeArchiveEntry { entry, reason } => {
                write!(f, "refused archive entry {entry:?}: {reason}")
            }
            Error::Http(msg) => write!(f, "download failed: {msg}"),
            Error::Json(msg) => write!(f, "JSON: {msg}"),
            Error::Arrow(msg) => write!(f, "Arrow: {msg}"),
            Error::Layout(msg) => write!(f, "LDBC layout: {msg}"),
            Error::Usage(msg) => write!(f, "{msg}"),
        }
    }
}

impl std::error::Error for Error {}

impl From<arrow_schema::ArrowError> for Error {
    fn from(e: arrow_schema::ArrowError) -> Self {
        Error::Arrow(e.to_string())
    }
}

impl From<serde_json::Error> for Error {
    fn from(e: serde_json::Error) -> Self {
        Error::Json(e.to_string())
    }
}

/// Harness result type.
pub type Result<T> = std::result::Result<T, Error>;
