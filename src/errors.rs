// errors.rs - Error handling

use std::fmt;

#[derive(Debug, Clone, PartialEq)]
pub enum ScutError {
    InvalidTimeFormat(String),
    InvalidTimeRange { start: u32, end: u32 },
    FileNotFound(String),
    InvalidInput(String),
    AudioProcessingFailed(String),
}

impl fmt::Display for ScutError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ScutError::InvalidTimeFormat(msg) => {
                write!(f, "Invalid time format: {}", msg)
            }
            ScutError::InvalidTimeRange { start, end } => {
                write!(
                    f,
                    "Invalid time range: start ({}s) must be less than end ({}s)",
                    start, end
                )
            }
            ScutError::FileNotFound(path) => {
                write!(f, "File not found: {}", path)
            }
            ScutError::InvalidInput(msg) => {
                write!(f, "{}", msg)
            }
            ScutError::AudioProcessingFailed(msg) => {
                write!(f, "Audio processing failed: {}", msg)
            }
        }
    }
}

impl std::error::Error for ScutError {}

pub type Result<T> = std::result::Result<T, ScutError>;
