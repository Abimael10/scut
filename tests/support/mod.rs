#![allow(dead_code)]

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

static NEXT_DIR: AtomicU64 = AtomicU64::new(0);

/// A temporary directory implemented with the standard library only.
pub struct TempDir {
    path: PathBuf,
}

impl TempDir {
    pub fn new() -> Self {
        for _ in 0..32 {
            let id = NEXT_DIR.fetch_add(1, Ordering::Relaxed);
            let nanos = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map(|duration| duration.as_nanos())
                .unwrap_or(0);
            let name = format!("scut-test-{}-{}-{}", std::process::id(), id, nanos);
            let path = std::env::temp_dir().join(name);
            match fs::create_dir(&path) {
                Ok(()) => return Self { path },
                Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => continue,
                Err(error) => panic!("failed to create temporary directory: {error}"),
            }
        }
        panic!("could not create a unique temporary directory");
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn file(&self, name: &str) -> PathBuf {
        let path = self.path.join(name);
        fs::write(&path, b"placeholder").expect("write placeholder");
        path
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}

pub const MPEG1_BITRATES: [u32; 14] = [
    32, 40, 48, 56, 64, 80, 96, 112, 128, 160, 192, 224, 256, 320,
];
pub const MPEG2_BITRATES: [u32; 14] = [8, 16, 24, 32, 40, 48, 56, 64, 80, 96, 112, 128, 144, 160];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Version {
    V1,
    V2,
    V25,
}

impl Version {
    pub fn sample_rates(self) -> [u32; 3] {
        match self {
            Version::V1 => [44_100, 48_000, 32_000],
            Version::V2 => [22_050, 24_000, 16_000],
            Version::V25 => [11_025, 12_000, 8_000],
        }
    }

    pub fn samples_per_frame(self) -> u32 {
        match self {
            Version::V1 => 1152,
            Version::V2 | Version::V25 => 576,
        }
    }

    pub fn bits(self) -> u32 {
        match self {
            Version::V1 => 0b11,
            Version::V2 => 0b10,
            Version::V25 => 0b00,
        }
    }

    pub fn bitrates(self) -> &'static [u32] {
        match self {
            Version::V1 => &MPEG1_BITRATES,
            Version::V2 | Version::V25 => &MPEG2_BITRATES,
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct FrameSpec {
    pub version: Version,
    pub sample_rate: u32,
    pub bitrate_kbps: u32,
    pub padding: bool,
    pub mono: bool,
}

impl FrameSpec {
    pub fn mpeg1(bitrate_kbps: u32) -> Self {
        Self {
            version: Version::V1,
            sample_rate: 44_100,
            bitrate_kbps,
            padding: false,
            mono: false,
        }
    }

    pub fn bitrate_index(self) -> u32 {
        self.version
            .bitrates()
            .iter()
            .position(|value| *value == self.bitrate_kbps)
            .map(|index| index as u32 + 1)
            .expect("valid bitrate")
    }

    pub fn rate_index(self) -> u32 {
        self.version
            .sample_rates()
            .iter()
            .position(|value| *value == self.sample_rate)
            .map(|index| index as u32)
            .expect("valid sample rate")
    }

    pub fn header(self) -> [u8; 4] {
        let bitrate_index = self.bitrate_index();
        let rate_index = self.rate_index();
        let mut value = 0xFFE0_0000;
        value |= self.version.bits() << 19;
        value |= 0b01 << 17;
        value |= 1 << 16;
        value |= bitrate_index << 12;
        value |= rate_index << 10;
        if self.padding {
            value |= 1 << 9;
        }
        if self.mono {
            value |= 0b11 << 6;
        }
        value.to_be_bytes()
    }

    pub fn frame_len(self) -> usize {
        let samples = self.version.samples_per_frame() as usize;
        let bytes = (samples / 8) * self.bitrate_kbps as usize * 1000 / self.sample_rate as usize;
        bytes + usize::from(self.padding)
    }

    pub fn samples(self) -> u32 {
        self.version.samples_per_frame()
    }
}

pub fn make_frame(spec: FrameSpec, fill: u8) -> Vec<u8> {
    let length = spec.frame_len();
    assert!(length >= 4, "frame must hold a header");
    let mut frame = vec![fill; length];
    frame[..4].copy_from_slice(&spec.header());
    frame
}

pub fn cbr_stream(
    version: Version,
    sample_rate: u32,
    bitrate_kbps: u32,
    frames: usize,
    mono: bool,
) -> Vec<u8> {
    assert!(frames <= 1_000_000, "test stream is too large");
    let spec = FrameSpec {
        version,
        sample_rate,
        bitrate_kbps,
        padding: false,
        mono,
    };
    let mut stream = Vec::with_capacity(spec.frame_len() * frames);
    for index in 0..frames {
        stream.extend_from_slice(&make_frame(spec, index as u8));
    }
    stream
}

pub fn vbr_stream(version: Version, sample_rate: u32, bitrates: &[u32], mono: bool) -> Vec<u8> {
    assert!(!bitrates.is_empty(), "need at least one frame");
    assert!(bitrates.len() <= 1_000_000, "test stream is too large");
    let mut stream = Vec::new();
    for (index, bitrate) in bitrates.iter().enumerate() {
        let spec = FrameSpec {
            version,
            sample_rate,
            bitrate_kbps: *bitrate,
            padding: index % 3 == 0,
            mono,
        };
        stream.extend_from_slice(&make_frame(spec, index as u8));
    }
    stream
}

pub fn id3v2_tag(payload_len: usize) -> Vec<u8> {
    let mut tag = Vec::with_capacity(10 + payload_len);
    tag.extend_from_slice(b"ID3");
    tag.extend_from_slice(&[4, 0, 0]);
    tag.extend_from_slice(&syncsafe(payload_len));
    tag.extend(std::iter::repeat_n(0xAA, payload_len));
    tag
}

pub fn id3v2_tag_with_footer(payload_len: usize) -> Vec<u8> {
    let mut tag = id3v2_tag(payload_len);
    tag[5] = 0x10;
    tag.extend_from_slice(b"3DI");
    tag.extend_from_slice(&[4, 0, 0x10]);
    tag.extend_from_slice(&syncsafe(payload_len));
    tag
}

pub fn id3v1_tag() -> Vec<u8> {
    let mut tag = vec![0u8; 128];
    tag[..3].copy_from_slice(b"TAG");
    tag[3..18].copy_from_slice(b"scut test title");
    tag[33..49].copy_from_slice(b"scut test artist");
    tag
}

pub fn syncsafe(value: usize) -> [u8; 4] {
    assert!(value < (1 << 28), "syncsafe value is too large");
    [
        ((value >> 21) & 0x7F) as u8,
        ((value >> 14) & 0x7F) as u8,
        ((value >> 7) & 0x7F) as u8,
        (value & 0x7F) as u8,
    ]
}

pub fn xing_offset(spec: FrameSpec) -> usize {
    let side_info = match (spec.version, spec.mono) {
        (Version::V1, false) => 32,
        (Version::V1, true) => 17,
        (Version::V2 | Version::V25, false) => 17,
        (Version::V2 | Version::V25, true) => 9,
    };
    4 + side_info
}

pub fn vbr_frame(
    spec: FrameSpec,
    magic: &[u8; 4],
    frames: u32,
    bytes: u32,
    quality: u32,
) -> Vec<u8> {
    let mut frame = vec![0u8; spec.frame_len()];
    frame[..4].copy_from_slice(&spec.header());
    let offset = xing_offset(spec);
    let mut block = Vec::with_capacity(120);
    block.extend_from_slice(magic);
    block.extend_from_slice(&0x000F_u32.to_be_bytes());
    block.extend_from_slice(&frames.to_be_bytes());
    block.extend_from_slice(&bytes.to_be_bytes());
    for index in 0..100 {
        block.push(((index * 255) / 99) as u8);
    }
    block.extend_from_slice(&quality.to_be_bytes());
    let end = offset + block.len();
    assert!(end <= frame.len(), "frame is too small for a VBR header");
    frame[offset..end].copy_from_slice(&block);
    frame
}

pub fn xing_frame(spec: FrameSpec, frames: u32, bytes: u32, quality: u32) -> Vec<u8> {
    vbr_frame(spec, b"Xing", frames, bytes, quality)
}

pub fn info_frame(spec: FrameSpec, frames: u32, bytes: u32, quality: u32) -> Vec<u8> {
    vbr_frame(spec, b"Info", frames, bytes, quality)
}

pub fn vbri_frame(spec: FrameSpec) -> Vec<u8> {
    let mut frame = make_frame(spec, 0);
    assert!(frame.len() >= 64, "frame is too small for a VBRI header");
    frame[36..40].copy_from_slice(b"VBRI");
    frame[40..44].copy_from_slice(&1_u32.to_be_bytes());
    frame
}

pub fn stream_with_tags(audio: &[u8], id3v2: Option<&[u8]>, id3v1: Option<&[u8]>) -> Vec<u8> {
    let mut stream = Vec::new();
    if let Some(tag) = id3v2 {
        stream.extend_from_slice(tag);
    }
    stream.extend_from_slice(audio);
    if let Some(tag) = id3v1 {
        stream.extend_from_slice(tag);
    }
    stream
}
