use std::fmt;
use std::io;
use std::path::PathBuf;

/// Errors returned by the MP3 engine and the CLI boundary.
#[derive(Debug)]
pub enum Error {
    /// An input file could not be opened or read.
    Read { path: PathBuf, source: io::Error },
    /// An output file could not be written.
    Write { path: PathBuf, source: io::Error },
    /// The input is not a structurally valid MP3 stream.
    InvalidMp3(String),
    /// The input uses a format scut does not support.
    UnsupportedFormat(String),
    /// The input uses a VBR header scut does not support.
    UnsupportedVbr(String),
    /// The requested time range is not usable.
    InvalidRange(String),
    /// The output path conflicts with the input or another path.
    OutputConflict(String),
    /// An unexpected internal failure.
    Internal(String),
}

pub type Result<T> = std::result::Result<T, Error>;

impl fmt::Display for Error {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::Read { path, source } => {
                write!(formatter, "Failed to read '{}': {}", path.display(), source)
            }
            Error::Write { path, source } => {
                write!(
                    formatter,
                    "Failed to write '{}': {}",
                    path.display(),
                    source
                )
            }
            Error::InvalidMp3(message) => write!(formatter, "Invalid MP3: {message}"),
            Error::UnsupportedFormat(message) => write!(formatter, "Unsupported format: {message}"),
            Error::UnsupportedVbr(message) => write!(formatter, "Unsupported VBR: {message}"),
            Error::InvalidRange(message) => formatter.write_str(message),
            Error::OutputConflict(message) => formatter.write_str(message),
            Error::Internal(message) => write!(formatter, "Internal error: {message}"),
        }
    }
}

impl std::error::Error for Error {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Error::Read { source, .. } | Error::Write { source, .. } => Some(source),
            _ => None,
        }
    }
}
