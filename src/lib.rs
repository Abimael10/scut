pub mod cli;
mod error;
mod mp3;
pub use error::{Error, Result};
pub use mp3::{cut, inspect, CutResult, Mp3Info};
