use std::fmt;
use std::io;
use std::path::PathBuf;

#[derive(Debug)]
pub enum Error {
    Read { path: PathBuf, source: io::Error },
    Write { path: PathBuf, source: io::Error },
    InvalidMp3(String),
    UnsupportedFormat(String),
    UnsupportedVbr(String),
    InvalidRange(String),
    OutputConflict(String),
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
