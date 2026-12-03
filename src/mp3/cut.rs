use std::ffi::{OsStr, OsString};
use std::fs::{self, File, OpenOptions};
use std::io::{self, BufReader, BufWriter, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use super::index::Mp3Index;
use super::tags::{VbrHeaderKind, ID3V1_LEN};
use crate::{Error, Result};

const TEMP_NAME_ATTEMPTS: u64 = 64;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CutResult {
    pub duration_seconds: f64,
    pub frame_count: usize,
}

/// Cuts whole MP3 frames without decoding. The first frame starts at or after
/// `start_seconds`; the range ends before the first frame at or after `end_seconds`.
/// ID3v2/ID3v1 tags are copied unchanged; a Xing/Info header is rewritten.
/// Output is written to a temporary file and renamed only after success.
pub fn cut(input: &Path, output: &Path, start_seconds: u32, end_seconds: u32) -> Result<CutResult> {
    if start_seconds >= end_seconds {
        return Err(Error::InvalidRange(format!(
            "Invalid time range: start ({}s) must be less than end ({}s)",
            start_seconds, end_seconds
        )));
    }
    ensure_distinct_paths(input, output)?;
    let index = Mp3Index::build(input)?;
    let plan = CutPlan::build(&index, start_seconds, end_seconds)?;
    write_output(input, output, &index, &plan)?;
    Ok(CutResult {
        duration_seconds: plan.samples as f64 / index.sample_rate as f64,
        frame_count: plan.frame_count(),
    })
}

#[derive(Debug, Clone, Copy)]
struct CutPlan {
    first: usize,
    end: usize,
    samples: u64,
}

impl CutPlan {
    fn build(index: &Mp3Index, start_seconds: u32, end_seconds: u32) -> Result<Self> {
        let start_sample = seconds_to_samples(start_seconds, index.sample_rate)?;
        let end_sample = seconds_to_samples(end_seconds, index.sample_rate)?;
        let duration = index.duration_seconds();
        if start_sample >= index.total_samples {
            return Err(Error::InvalidRange(format!(
                "Invalid time range: start ({}s) is at or beyond the audio duration ({:.2}s)",
                start_seconds, duration
            )));
        }
        if end_sample > index.total_samples {
            return Err(Error::InvalidRange(format!(
                "Invalid time range: end ({}s) exceeds the audio duration ({:.2}s)",
                end_seconds, duration
            )));
        }
        let first = index
            .frames
            .partition_point(|frame| frame.start_sample < start_sample);
        let end = index
            .frames
            .partition_point(|frame| frame.start_sample < end_sample);
        if first >= end {
            return Err(Error::InvalidRange(
                "Invalid time range: the requested range contains no whole MP3 frame".to_string(),
            ));
        }
        let samples = index.samples_at(end - 1) - index.frames[first].start_sample;
        Ok(Self {
            first,
            end,
            samples,
        })
    }

    fn frame_count(self) -> usize {
        self.end - self.first
    }

    fn first_offset(self, index: &Mp3Index) -> u64 {
        index.frames[self.first].offset
    }

    fn end_offset(self, index: &Mp3Index) -> u64 {
        let last = index.frames[self.end - 1];
        last.offset + u64::from(last.len)
    }

    fn audio_bytes(self, index: &Mp3Index) -> u64 {
        self.end_offset(index) - self.first_offset(index)
    }
}

fn seconds_to_samples(seconds: u32, sample_rate: u32) -> Result<u64> {
    u64::from(seconds)
        .checked_mul(u64::from(sample_rate))
        .ok_or_else(|| {
            Error::InvalidRange(format!(
                "Invalid time range: {seconds}s is too large to process"
            ))
        })
}

fn ensure_distinct_paths(input: &Path, output: &Path) -> Result<()> {
    let resolved_input = fs::canonicalize(input).map_err(|source| Error::Read {
        path: input.to_path_buf(),
        source,
    })?;
    let resolved_output = resolve_output_target(output)?;
    if resolved_input == resolved_output {
        return Err(Error::OutputConflict(format!(
            "Output path '{}' resolves to the input file '{}'; choose a different output path",
            output.display(),
            input.display()
        )));
    }
    Ok(())
}

fn resolve_output_target(path: &Path) -> Result<PathBuf> {
    match fs::canonicalize(path) {
        Ok(resolved) => Ok(resolved),
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            let file_name = path.file_name().ok_or_else(|| Error::Write {
                path: path.to_path_buf(),
                source: io::Error::new(io::ErrorKind::InvalidInput, "output path has no file name"),
            })?;
            let parent = path
                .parent()
                .filter(|parent| !parent.as_os_str().is_empty())
                .unwrap_or_else(|| Path::new("."));
            let resolved_parent = fs::canonicalize(parent).map_err(|source| Error::Write {
                path: path.to_path_buf(),
                source,
            })?;
            Ok(resolved_parent.join(file_name))
        }
        Err(source) => Err(Error::Write {
            path: path.to_path_buf(),
            source,
        }),
    }
}

fn write_output(input: &Path, output: &Path, index: &Mp3Index, plan: &CutPlan) -> Result<()> {
    let file = File::open(input).map_err(|source| Error::Read {
        path: input.to_path_buf(),
        source,
    })?;
    let mut reader = BufReader::with_capacity(64 * 1024, file);
    let temp = TempOutput::create(output)?;
    let mut writer = BufWriter::with_capacity(
        64 * 1024,
        File::create(&temp.path).map_err(|source| Error::Write {
            path: temp.path.clone(),
            source,
        })?,
    );

    copy_range(&mut reader, &mut writer, 0, index.id3v2_len, input, output)?;
    if let Some(vbr) = index.vbr_frame.as_ref() {
        let metadata = build_metadata_frame(index, vbr.kind, vbr.quality, plan)?;
        writer.write_all(&metadata).map_err(|source| Error::Write {
            path: output.to_path_buf(),
            source,
        })?;
    }
    copy_range(
        &mut reader,
        &mut writer,
        plan.first_offset(index),
        plan.audio_bytes(index),
        input,
        output,
    )?;
    if index.id3v1 {
        copy_range(
            &mut reader,
            &mut writer,
            index.file_len - ID3V1_LEN,
            ID3V1_LEN,
            input,
            output,
        )?;
    }
    writer.flush().map_err(|source| Error::Write {
        path: output.to_path_buf(),
        source,
    })?;
    drop(writer);
    temp.commit(output)
}

struct TempOutput {
    path: PathBuf,
    committed: bool,
}

impl TempOutput {
    fn create(output: &Path) -> Result<Self> {
        let file_name = output.file_name().ok_or_else(|| Error::Write {
            path: output.to_path_buf(),
            source: io::Error::new(io::ErrorKind::InvalidInput, "output path has no file name"),
        })?;
        let parent = output
            .parent()
            .filter(|parent| !parent.as_os_str().is_empty())
            .unwrap_or_else(|| Path::new("."));
        for attempt in 0..TEMP_NAME_ATTEMPTS {
            let path = parent.join(temp_file_name(file_name, attempt));
            match OpenOptions::new().write(true).create_new(true).open(&path) {
                Ok(_) => {
                    return Ok(Self {
                        path,
                        committed: false,
                    })
                }
                Err(error) if error.kind() == io::ErrorKind::AlreadyExists => continue,
                Err(source) => {
                    return Err(Error::Write {
                        path: output.to_path_buf(),
                        source,
                    });
                }
            }
        }
        Err(Error::Write {
            path: output.to_path_buf(),
            source: io::Error::new(
                io::ErrorKind::AlreadyExists,
                "could not create a unique temporary output file",
            ),
        })
    }

    fn commit(mut self, output: &Path) -> Result<()> {
        fs::rename(&self.path, output).map_err(|source| Error::Write {
            path: output.to_path_buf(),
            source,
        })?;
        self.committed = true;
        Ok(())
    }
}

impl Drop for TempOutput {
    fn drop(&mut self) {
        if self.committed {
            return;
        }
        let _ = fs::remove_file(&self.path);
    }
}

fn temp_file_name(file_name: &OsStr, attempt: u64) -> OsString {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_nanos())
        .unwrap_or(0);
    let mut name = OsString::from(".");
    name.push(file_name);
    name.push(format!(
        ".scut-{}-{nanos}-{attempt}.tmp",
        std::process::id()
    ));
    name
}

fn copy_range(
    reader: &mut BufReader<File>,
    writer: &mut BufWriter<File>,
    offset: u64,
    length: u64,
    input: &Path,
    output: &Path,
) -> Result<()> {
    if length == 0 {
        return Ok(());
    }
    reader
        .seek(SeekFrom::Start(offset))
        .map_err(|source| Error::Read {
            path: input.to_path_buf(),
            source,
        })?;
    let copied =
        io::copy(&mut reader.by_ref().take(length), writer).map_err(|source| Error::Write {
            path: output.to_path_buf(),
            source,
        })?;
    if copied != length {
        return Err(Error::Internal(format!(
            "copied {copied} bytes, expected {length}"
        )));
    }
    Ok(())
}

fn build_metadata_frame(
    index: &Mp3Index,
    kind: VbrHeaderKind,
    quality: Option<u32>,
    plan: &CutPlan,
) -> Result<Vec<u8>> {
    let header = index
        .vbr_frame
        .as_ref()
        .ok_or_else(|| Error::Internal("VBR metadata frame is missing".to_string()))?
        .header;
    let frame_count = u32::try_from(plan.frame_count()).map_err(|_| {
        Error::UnsupportedFormat("too many frames for a VBR metadata header".to_string())
    })?;
    let total_bytes = u64::from(header.frame_len)
        .checked_add(plan.audio_bytes(index))
        .ok_or_else(|| Error::UnsupportedFormat("output size overflow".to_string()))?;
    let byte_count = u32::try_from(total_bytes).map_err(|_| {
        Error::UnsupportedFormat("output is too large for a VBR metadata header".to_string())
    })?;
    let toc = build_toc(index, plan, u64::from(header.frame_len), total_bytes);
    let mut block = Vec::with_capacity(120);
    block.extend_from_slice(kind.magic());
    block.extend_from_slice(&0x000F_u32.to_be_bytes());
    block.extend_from_slice(&frame_count.to_be_bytes());
    block.extend_from_slice(&byte_count.to_be_bytes());
    block.extend_from_slice(&toc);
    block.extend_from_slice(&quality.unwrap_or(0).to_be_bytes());

    let frame_len = header.frame_len as usize;
    let mut frame = vec![0u8; frame_len];
    frame[..4].copy_from_slice(&header.to_bytes());
    let offset = 4 + header.side_info_len();
    let end = offset + block.len();
    if end > frame_len {
        return Err(Error::UnsupportedFormat(
            "the VBR metadata frame is too small for its header".to_string(),
        ));
    }
    frame[offset..end].copy_from_slice(&block);
    Ok(frame)
}

fn build_toc(index: &Mp3Index, plan: &CutPlan, metadata_len: u64, total_bytes: u64) -> [u8; 100] {
    let count = plan.frame_count() as u64;
    let mut result = [0u8; 100];
    let base = plan.first_offset(index);
    for entry in 1..100_u64 {
        let target = (entry * count / 100).min(count - 1) as usize;
        let offset = metadata_len.saturating_add(index.frames[plan.first + target].offset - base);
        let value = offset.saturating_mul(256) / total_bytes;
        result[entry as usize] = value.min(255) as u8;
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mp3::index::AudioFrame;

    fn frame(start_sample: u64) -> AudioFrame {
        AudioFrame {
            offset: start_sample / 2,
            start_sample,
            len: 417,
        }
    }

    fn frames() -> Vec<AudioFrame> {
        vec![frame(0), frame(1152), frame(2304), frame(3456)]
    }

    fn select_range(
        frames: &[AudioFrame],
        start_sample: u64,
        end_sample: u64,
    ) -> Option<(usize, usize)> {
        let first = frames.partition_point(|frame| frame.start_sample < start_sample);
        let end = frames.partition_point(|frame| frame.start_sample < end_sample);
        if first < end {
            Some((first, end))
        } else {
            None
        }
    }

    #[test]
    fn exact_frame_boundaries_select_one_frame() {
        assert_eq!(select_range(&frames(), 0, 1152), Some((0, 1)));
        assert_eq!(select_range(&frames(), 1152, 2304), Some((1, 2)));
        assert_eq!(select_range(&frames(), 2304, 3456), Some((2, 3)));
    }

    #[test]
    fn between_frame_times_select_the_next_frame() {
        assert_eq!(select_range(&frames(), 1, 1153), Some((1, 2)));
        assert_eq!(select_range(&frames(), 1153, 2305), Some((2, 3)));
    }

    #[test]
    fn ranges_shorter_than_a_frame_are_empty() {
        assert_eq!(select_range(&frames(), 1, 1152), None);
        assert_eq!(select_range(&frames(), 1153, 2304), None);
    }

    #[test]
    fn start_at_zero_and_full_range_are_supported() {
        assert_eq!(select_range(&frames(), 0, 1152), Some((0, 1)));
        assert_eq!(select_range(&frames(), 0, 4608), Some((0, 4)));
    }

    #[test]
    fn start_at_or_beyond_the_end_selects_nothing() {
        assert_eq!(select_range(&frames(), 4608, 4608), None);
        assert_eq!(select_range(&frames(), 5000, 6000), None);
    }

    #[test]
    fn seconds_convert_to_samples() {
        assert_eq!(seconds_to_samples(0, 44_100).unwrap(), 0);
        assert_eq!(seconds_to_samples(2, 44_100).unwrap(), 88_200);
        assert!(seconds_to_samples(u32::MAX, 48_000).is_ok());
    }
}
