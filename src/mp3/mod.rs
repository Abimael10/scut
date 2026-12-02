//! MPEG Layer III parsing and frame indexing.

mod cut;
mod header;
mod index;
mod tags;

pub use cut::{cut, CutResult};
pub use header::{ChannelMode, FrameHeader, MpegVersion};
pub use index::{inspect, Mp3Info};
