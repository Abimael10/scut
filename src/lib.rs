//! Native MP3 frame editing without decoding or external tools.
//!
//! The engine parses MPEG Layer III frame headers, indexes every frame, and
//! cuts by copying whole frames. It never decodes audio and never invokes an
//! external program.

pub mod cli;
pub mod mp3;

mod error;

pub use error::{Error, Result};
pub use mp3::{cut, inspect, CutResult, Mp3Info};
