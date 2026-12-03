use std::fs::File;
use std::io::{BufReader, Read, Seek, SeekFrom};
use std::path::Path;

use super::header::FrameHeader;
use super::tags::{self, VbrHeaderKind};
use crate::{Error, Result};

const MIN_FRAME_LEN: u64 = 24;
const FIRST_FRAME_MAX: u64 = 4096;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Mp3Info {
    pub duration_seconds: f64,
    pub frame_count: usize,
    pub sample_rate: u32,
    pub has_vbr_header: bool,
}

#[derive(Debug, Clone, Copy)]
pub(crate) struct AudioFrame {
    pub offset: u64,
    pub start_sample: u64,
    pub len: u32,
}

pub(crate) struct VbrFrame {
    pub header: FrameHeader,
    pub kind: VbrHeaderKind,
    pub quality: Option<u32>,
}

pub(crate) struct Mp3Index {
    pub file_len: u64,
    pub id3v2_len: u64,
    pub id3v1: bool,
    pub frames: Vec<AudioFrame>,
    pub sample_rate: u32,
    pub total_samples: u64,
    pub vbr_frame: Option<VbrFrame>,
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
            vbr_frame: scan.vbr_frame,
        })
    }

    pub(crate) fn duration_seconds(&self) -> f64 {
        self.total_samples as f64 / self.sample_rate as f64
    }

    pub(crate) fn samples_at(&self, index: usize) -> u64 {
        if index + 1 < self.frames.len() {
            self.frames[index + 1].start_sample
        } else {
            self.total_samples
        }
    }
}

pub fn inspect(path: &Path) -> Result<Mp3Info> {
    let index = Mp3Index::build(path)?;
    Ok(Mp3Info {
        duration_seconds: index.duration_seconds(),
        frame_count: index.frames.len(),
        sample_rate: index.sample_rate,
        has_vbr_header: index.vbr_frame.is_some(),
    })
}

struct Scan<'a> {
    reader: &'a mut BufReader<File>,
    position: u64,
    audio_end: u64,
    frames: Vec<AudioFrame>,
    sample_rate: Option<u32>,
    total_samples: u64,
    vbr_frame: Option<VbrFrame>,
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
            vbr_frame: None,
        }
    }

    fn run(&mut self) -> Result<()> {
        let span = self.audio_end - self.position;
        let max_frames = span / MIN_FRAME_LEN + 2;
        self.reader
            .seek(SeekFrom::Start(self.position))
            .map_err(|error| {
                Error::Internal(format!("seek to {} failed: {error}", self.position))
            })?;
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
        self.reader
            .read_exact(&mut bytes)
            .map_err(|error| Error::Internal(format!("read at {offset} failed: {error}")))?;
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
        let first = self.frames.is_empty() && self.vbr_frame.is_none();
        let mut vbr = None;
        if first {
            let prefix_len =
                usize::try_from(frame_len.min(FIRST_FRAME_MAX)).unwrap_or(FIRST_FRAME_MAX as usize);
            let mut prefix = vec![0u8; prefix_len];
            prefix[..4].copy_from_slice(&bytes);
            self.reader
                .read_exact(&mut prefix[4..])
                .map_err(|error| Error::Internal(format!("read at {offset} failed: {error}")))?;
            let skip = frame_len - prefix_len as u64;
            if skip > 0 {
                self.reader.seek_relative(skip as i64).map_err(|error| {
                    Error::Internal(format!("skip to {} failed: {error}", offset + frame_len))
                })?;
            }
            if let Some(parsed) = tags::detect_vbr(&prefix, &header)? {
                vbr = Some(VbrFrame {
                    header,
                    kind: parsed.kind,
                    quality: parsed.quality,
                });
            }
            self.position = offset + frame_len;
        } else {
            let skip = frame_len - 4;
            self.reader.seek_relative(skip as i64).map_err(|error| {
                Error::Internal(format!("skip to {} failed: {error}", offset + frame_len))
            })?;
            self.position = offset + frame_len;
        }
        if let Some(frame) = vbr {
            self.vbr_frame = Some(frame);
            return Ok(());
        }
        self.total_samples = self
            .total_samples
            .checked_add(u64::from(header.samples_per_frame))
            .ok_or_else(|| Error::InvalidMp3("sample count overflow".to_string()))?;
        self.frames.push(AudioFrame {
            offset,
            start_sample: self.total_samples - u64::from(header.samples_per_frame),
            len: header.frame_len,
        });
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
