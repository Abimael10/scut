use std::fs::File;
use std::io::{BufReader, Read, Seek, SeekFrom};
use std::path::Path;

use super::header::{FrameHeader, MAX_FRAME_LEN};
use super::tags::{self, VbrHeaderKind};
use crate::{Error, Result};

const MIN_FRAME_LEN: u64 = 24;

/// Summary information about a parsed MP3 file.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Mp3Info {
    /// Audible duration in seconds, excluding tags and metadata frames.
    pub duration_seconds: f64,
    /// Number of audible frames, excluding a Xing/Info metadata frame.
    pub frame_count: usize,
    /// Sampling rate in hertz.
    pub sample_rate: u32,
    /// Whether the stream starts with a Xing or Info metadata frame.
    pub has_vbr_header: bool,
}

/// One MPEG Layer III frame in the input stream.
#[derive(Debug, Clone, Copy)]
#[allow(dead_code)] // Consumed by the cut planner in the next slice.
pub(crate) struct AudioFrame {
    pub offset: u64,
    pub len: u32,
    pub start_sample: u64,
    pub samples: u32,
    pub header: FrameHeader,
    pub metadata: bool,
}

/// A fully scanned MP3 stream.
#[derive(Debug)]
#[allow(dead_code)] // Consumed by the cut planner in the next slice.
pub(crate) struct Mp3Index {
    pub file_len: u64,
    pub id3v2_len: u64,
    pub id3v1: bool,
    pub frames: Vec<AudioFrame>,
    pub sample_rate: u32,
    pub total_samples: u64,
    pub vbr: Option<VbrHeaderKind>,
}

impl Mp3Index {
    pub(crate) fn build(path: &Path) -> Result<Self> {
        let file = File::open(path).map_err(|source| Error::Read {
            path: path.to_path_buf(),
            source,
        })?;
        let file_len = file
            .metadata()
            .map_err(|source| Error::Read {
                path: path.to_path_buf(),
                source,
            })?
            .len();
        if file_len < 4 {
            return Err(Error::InvalidMp3(
                "file is too small to contain an MPEG frame".to_string(),
            ));
        }
        let mut reader = BufReader::with_capacity(64 * 1024, file);
        let id3v2_len = tags::id3v2_len(&mut reader, file_len)?;
        let id3v1 = tags::has_id3v1(&mut reader, file_len)?;
        let audio_end = if id3v1 {
            file_len - tags::ID3V1_LEN
        } else {
            file_len
        };
        let audio_start = tags::find_audio_start(&mut reader, id3v2_len, audio_end)?;
        let mut scan = Scan::new(&mut reader, audio_start, audio_end);
        scan.run()?;
        if scan.frames.is_empty() {
            return Err(Error::InvalidMp3(
                "no MPEG Layer III frames found".to_string(),
            ));
        }
        let sample_rate = scan.sample_rate.ok_or_else(|| {
            Error::InvalidMp3("no audible MPEG Layer III frames found".to_string())
        })?;
        if scan.total_samples == 0 {
            return Err(Error::InvalidMp3(
                "the stream contains no audible frames".to_string(),
            ));
        }
        Ok(Self {
            file_len,
            id3v2_len,
            id3v1,
            frames: scan.frames,
            sample_rate,
            total_samples: scan.total_samples,
            vbr: scan.vbr,
        })
    }

    pub(crate) fn duration_seconds(&self) -> f64 {
        assert!(self.sample_rate > 0, "sample rate must be known");
        self.total_samples as f64 / self.sample_rate as f64
    }

    #[allow(dead_code)] // Consumed by the cut planner in the next slice.
    pub(crate) fn audio_end(&self) -> u64 {
        if self.id3v1 {
            self.file_len - tags::ID3V1_LEN
        } else {
            self.file_len
        }
    }
}

/// Parses an MP3 file and returns its frame-derived duration.
///
/// # Errors
///
/// Returns [`Error::UnsupportedFormat`] for non-Layer III or free-format
/// streams, [`Error::UnsupportedVbr`] for VBRI metadata, and
/// [`Error::InvalidMp3`] for malformed or truncated input.
pub fn inspect(path: &Path) -> Result<Mp3Info> {
    let index = Mp3Index::build(path)?;
    let frame_count = index.frames.iter().filter(|frame| !frame.metadata).count();
    assert!(frame_count > 0, "a built index has audible frames");
    Ok(Mp3Info {
        duration_seconds: index.duration_seconds(),
        frame_count,
        sample_rate: index.sample_rate,
        has_vbr_header: index.vbr.is_some(),
    })
}

struct Scan<'a> {
    reader: &'a mut BufReader<File>,
    position: u64,
    audio_end: u64,
    frames: Vec<AudioFrame>,
    sample_rate: Option<u32>,
    total_samples: u64,
    vbr: Option<VbrHeaderKind>,
}

impl<'a> Scan<'a> {
    fn new(reader: &'a mut BufReader<File>, start: u64, audio_end: u64) -> Self {
        let estimate = usize::try_from((audio_end - start) / 417 + 1).unwrap_or(0);
        Self {
            reader,
            position: start,
            audio_end,
            frames: Vec::with_capacity(estimate),
            sample_rate: None,
            total_samples: 0,
            vbr: None,
        }
    }

    fn run(&mut self) -> Result<()> {
        let span = self.audio_end - self.position;
        let max_frames = span / MIN_FRAME_LEN + 2;
        for _ in 0..max_frames {
            if self.position >= self.audio_end {
                break;
            }
            self.scan_one()?;
        }
        if self.position != self.audio_end {
            return Err(Error::InvalidMp3(
                "frame scan did not reach the end of the audio data".to_string(),
            ));
        }
        Ok(())
    }

    fn scan_one(&mut self) -> Result<()> {
        let offset = self.position;
        let remaining = self.audio_end - offset;
        if remaining < 4 {
            return Err(Error::InvalidMp3(format!(
                "truncated frame header at offset {offset}"
            )));
        }
        let mut bytes = [0u8; 4];
        read_at(self.reader, offset, &mut bytes)?;
        let header = FrameHeader::parse(&bytes).map_err(|error| match error {
            Error::InvalidMp3(message) => {
                Error::InvalidMp3(format!("{message} at offset {offset}"))
            }
            Error::UnsupportedFormat(message) => {
                Error::UnsupportedFormat(format!("{message} at offset {offset}"))
            }
            other => other,
        })?;
        let frame_len = u64::from(header.frame_len);
        if frame_len > remaining {
            return Err(Error::InvalidMp3(format!(
                "truncated frame at offset {offset}: needs {frame_len} bytes, {remaining} remain"
            )));
        }
        self.check_sample_rate(&header, offset)?;
        let first = self.frames.is_empty();
        let kind = if first {
            let prefix_len = usize::try_from(frame_len.min(256)).unwrap_or(256);
            let mut prefix = vec![0u8; prefix_len];
            read_at(self.reader, offset, &mut prefix)?;
            tags::detect_vbr(&prefix, &header)?
        } else {
            None
        };
        if let Some(kind) = kind {
            self.vbr = Some(kind);
        }
        let metadata = kind.is_some();
        let start_sample = self.total_samples;
        if metadata {
            assert!(
                self.frames.is_empty(),
                "only the first frame may be metadata"
            );
        } else {
            self.total_samples = self
                .total_samples
                .checked_add(u64::from(header.samples_per_frame))
                .ok_or_else(|| Error::InvalidMp3("sample count overflow".to_string()))?;
        }
        self.frames.push(AudioFrame {
            offset,
            len: header.frame_len,
            start_sample,
            samples: if metadata {
                0
            } else {
                header.samples_per_frame
            },
            header,
            metadata,
        });
        self.position = offset + frame_len;
        Ok(())
    }

    fn check_sample_rate(&mut self, header: &FrameHeader, offset: u64) -> Result<()> {
        match self.sample_rate {
            None => {
                self.sample_rate = Some(header.sample_rate);
                Ok(())
            }
            Some(rate) if rate == header.sample_rate => Ok(()),
            Some(rate) => Err(Error::InvalidMp3(format!(
                "inconsistent sample rate at offset {offset}: expected {rate} Hz, found {} Hz",
                header.sample_rate
            ))),
        }
    }
}

fn read_at(reader: &mut BufReader<File>, offset: u64, buffer: &mut [u8]) -> Result<()> {
    assert!(!buffer.is_empty(), "read buffer must not be empty");
    assert!(
        buffer.len() <= MAX_FRAME_LEN + 4,
        "read buffer is too large"
    );
    reader
        .seek(SeekFrom::Start(offset))
        .map_err(|error| Error::Internal(format!("seek to {offset} failed: {error}")))?;
    reader
        .read_exact(buffer)
        .map_err(|error| Error::Internal(format!("read at {offset} failed: {error}")))
}
