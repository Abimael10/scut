//! MPEG Layer III parsing and frame indexing.

mod header;
mod index;
mod tags;

pub use header::{ChannelMode, FrameHeader, MpegVersion};
pub use index::{inspect, Mp3Info};
