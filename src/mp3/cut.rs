use std::ffi::{OsStr, OsString};
use std::fs::{self, File, OpenOptions};
use std::io::{self, BufReader, BufWriter, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use super::index::{AudioFrame, Mp3Index};
use super::tags::{VbrHeader, ID3V1_LEN};
use crate::{Error, Result};

/// Temporary filename attempts before giving up on a unique name.
const TEMP_NAME_ATTEMPTS: u64 = 64;

/// Summary of a completed cut.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CutResult {
    /// Duration of the copied frames in seconds.
    pub duration_seconds: f64,
    /// Number of audible frames in the output.
    pub frame_count: usize,
}

/// Cuts a frame-aligned range from an MP3 file without re-encoding.
///
/// The first copied frame is the first audible frame whose start time is at or
/// after `start_seconds`; the last copied frame is the one before the first
/// frame whose start time is at or after `end_seconds`.
///
/// ID3v2 and ID3v1 tags are copied unchanged. A Xing or Info header is
/// rewritten for the selected frames. The output is written to a temporary
/// file beside the destination and renamed into place only after the cut
/// succeeds, so the destination is never left partially written.
///
/// An output path that resolves to the input file is rejected, including
/// relative paths and symlinks.
///
/// # Errors
///
/// Returns [`Error::InvalidRange`] when the times are not usable for the input
/// duration, [`Error::OutputConflict`] when the output resolves to the input,
/// and the parser errors from [`super::inspect`] for unsupported or malformed
/// input.
///
/// # Examples
///
/// ```no_run
/// use std::path::Path;
///
/// let result = scut::cut(Path::new("input.mp3"), Path::new("output.mp3"), 10, 20)?;
/// println!("cut {} frames", result.frame_count);
/// # Ok::<(), scut::Error>(())
/// ```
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
        frame_count: plan.frame_count,
    })
}

#[derive(Debug, Clone, Copy)]
struct CutPlan {
    first_offset: u64,
    end_offset: u64,
    frames_start: usize,
    frames_end: usize,
    frame_count: usize,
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
        let (first, end) =
            select_range(&index.frames, start_sample, end_sample).ok_or_else(|| {
                Error::InvalidRange(
                    "Invalid time range: the requested range contains no whole MP3 frame"
                        .to_string(),
                )
            })?;
        let first_frame = index.frames[first];
        let last_frame = index.frames[end - 1];
        assert!(!first_frame.metadata, "selection starts on an audio frame");
        assert!(!last_frame.metadata, "selection ends on an audio frame");
        assert!(first < end, "selection is not empty");
        assert!(last_frame.len > 0, "frames have a positive length");
        let samples: u64 = index.frames[first..end]
            .iter()
            .map(|frame| u64::from(frame.samples))
            .sum();
        assert!(samples > 0, "a selected range has audible samples");
        Ok(Self {
            first_offset: first_frame.offset,
            end_offset: last_frame.offset + u64::from(last_frame.len),
            frames_start: first,
            frames_end: end,
            frame_count: end - first,
            samples,
        })
    }
}

/// Selects `[first, end)` over audible frames using sample positions.
fn select_range(
    frames: &[AudioFrame],
    start_sample: u64,
    end_sample: u64,
) -> Option<(usize, usize)> {
    let first = frames
        .iter()
        .position(|frame| !frame.metadata && frame.start_sample >= start_sample)?;
    let end = frames
        .iter()
        .position(|frame| !frame.metadata && frame.start_sample >= end_sample)
        .unwrap_or(frames.len());
    if first < end {
        Some((first, end))
    } else {
        None
    }
}

fn seconds_to_samples(seconds: u32, sample_rate: u32) -> Result<u64> {
    assert!(sample_rate > 0, "sample rate must be positive");
    u64::from(seconds)
        .checked_mul(u64::from(sample_rate))
        .ok_or_else(|| {
            Error::InvalidRange(format!(
                "Invalid time range: {seconds}s is too large to process"
            ))
        })
}

/// Rejects an output path that resolves to the input file.
fn ensure_distinct_paths(input: &Path, output: &Path) -> Result<()> {
    assert!(!input.as_os_str().is_empty(), "input path is not empty");
    assert!(!output.as_os_str().is_empty(), "output path is not empty");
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

/// Resolves an output path, including a not-yet-existing final component.
fn resolve_output_target(path: &Path) -> Result<PathBuf> {
    assert!(!path.as_os_str().is_empty(), "output path is not empty");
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
    assert!(
        plan.frames_end > plan.frames_start,
        "plan has frames to copy"
    );
    assert!(
        plan.end_offset <= index.audio_end(),
        "plan stays inside the audio data"
    );
    let file = File::open(input).map_err(|source| Error::Read {
        path: input.to_path_buf(),
        source,
    })?;
    let mut reader = BufReader::with_capacity(64 * 1024, file);
    let mut destination = TempOutput::create(output)?;

    copy_range(
        &mut reader,
        destination.writer(),
        0,
        index.id3v2_len,
        input,
        output,
    )?;
    if let Some(vbr) = index.vbr {
        let selected = &index.frames[plan.frames_start..plan.frames_end];
        let audio_bytes: u64 = selected.iter().map(|frame| u64::from(frame.len)).sum();
        assert!(audio_bytes > 0, "selected audio has bytes");
        let metadata = build_metadata_frame(index, vbr, selected, audio_bytes)?;
        destination
            .writer()
            .write_all(&metadata)
            .map_err(|source| Error::Write {
                path: output.to_path_buf(),
                source,
            })?;
    }
    copy_range(
        &mut reader,
        destination.writer(),
        plan.first_offset,
        plan.end_offset - plan.first_offset,
        input,
        output,
    )?;
    if index.id3v1 {
        assert!(index.file_len >= ID3V1_LEN, "ID3v1 tag fits in the file");
        copy_range(
            &mut reader,
            destination.writer(),
            index.file_len - ID3V1_LEN,
            ID3V1_LEN,
            input,
            output,
        )?;
    }
    destination.commit(output)
}

/// A same-directory temporary file that replaces its destination on commit.
struct TempOutput {
    path: PathBuf,
    writer: Option<BufWriter<File>>,
    committed: bool,
}

impl TempOutput {
    fn create(output: &Path) -> Result<Self> {
        assert!(!output.as_os_str().is_empty(), "output path is not empty");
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
                Ok(file) => {
                    return Ok(Self {
                        path,
                        writer: Some(BufWriter::with_capacity(64 * 1024, file)),
                        committed: false,
                    });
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

    fn writer(&mut self) -> &mut BufWriter<File> {
        self.writer
            .as_mut()
            .expect("temporary writer is available until commit")
    }

    fn commit(mut self, output: &Path) -> Result<()> {
        assert!(self.writer.is_some(), "commit happens once");
        let mut writer = self.writer.take().expect("checked above");
        writer.flush().map_err(|source| Error::Write {
            path: output.to_path_buf(),
            source,
        })?;
        drop(writer);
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
        drop(self.writer.take());
        // Best-effort cleanup; a failed cut never touches the destination.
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
    assert!(length > 0, "copy length must be positive");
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
    vbr: VbrHeader,
    selected: &[AudioFrame],
    audio_bytes: u64,
) -> Result<Vec<u8>> {
    assert!(!selected.is_empty(), "metadata describes selected frames");
    let mut header = index
        .frames
        .first()
        .filter(|frame| frame.metadata)
        .map(|frame| frame.header)
        .ok_or_else(|| Error::Internal("VBR metadata frame is missing".to_string()))?;
    header.has_crc = false;
    let frame_count = u32::try_from(selected.len()).map_err(|_| {
        Error::UnsupportedFormat("too many frames for a VBR metadata header".to_string())
    })?;
    let total_bytes = u64::from(header.frame_len)
        .checked_add(audio_bytes)
        .ok_or_else(|| Error::UnsupportedFormat("output size overflow".to_string()))?;
    let byte_count = u32::try_from(total_bytes).map_err(|_| {
        Error::UnsupportedFormat("output is too large for a VBR metadata header".to_string())
    })?;
    let toc = build_toc(selected, u64::from(header.frame_len), u64::from(byte_count));
    let mut block = Vec::with_capacity(120);
    block.extend_from_slice(vbr.kind.magic());
    block.extend_from_slice(&0x000F_u32.to_be_bytes());
    block.extend_from_slice(&frame_count.to_be_bytes());
    block.extend_from_slice(&byte_count.to_be_bytes());
    block.extend_from_slice(&toc);
    block.extend_from_slice(&vbr.quality.unwrap_or(0).to_be_bytes());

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

fn build_toc(selected: &[AudioFrame], metadata_len: u64, total_bytes: u64) -> [u8; 100] {
    assert!(!selected.is_empty(), "seek table needs frames");
    assert!(total_bytes > 0, "seek table needs bytes");
    assert!(metadata_len > 0, "metadata frame has a length");
    let count = selected.len() as u64;
    let mut result = [0u8; 100];
    let mut prefix = 0u64;
    let mut cursor = 0usize;
    for entry in 0..100_u64 {
        if entry == 0 {
            result[0] = 0;
            continue;
        }
        let target = usize::try_from((entry * count / 100).min(count - 1)).unwrap_or(0);
        while cursor < target {
            prefix += u64::from(selected[cursor].len);
            cursor += 1;
        }
        let offset = metadata_len.saturating_add(prefix);
        let value = offset.saturating_mul(256) / total_bytes;
        result[entry as usize] = value.min(255) as u8;
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mp3::FrameHeader;

    fn frame(start_sample: u64) -> AudioFrame {
        let header = FrameHeader::parse(&[0xFF, 0xFB, 0x90, 0x00]).expect("valid header");
        AudioFrame {
            offset: start_sample / 2,
            len: header.frame_len,
            start_sample,
            samples: header.samples_per_frame,
            header,
            metadata: false,
        }
    }

    fn frames() -> Vec<AudioFrame> {
        vec![frame(0), frame(1152), frame(2304), frame(3456)]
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
    fn metadata_frames_are_never_selected() {
        let mut list = vec![frame(0)];
        list[0].metadata = true;
        list[0].samples = 0;
        list.extend([frame(0), frame(1152), frame(2304)]);
        assert_eq!(select_range(&list, 0, 1152), Some((1, 2)));
        assert_eq!(select_range(&list, 0, 4608), Some((1, 4)));
    }

    #[test]
    fn seconds_convert_to_samples() {
        assert_eq!(seconds_to_samples(0, 44_100).unwrap(), 0);
        assert_eq!(seconds_to_samples(2, 44_100).unwrap(), 88_200);
        assert!(seconds_to_samples(u32::MAX, 48_000).is_ok());
    }

    #[test]
    fn seek_table_starts_at_zero_and_increases() {
        let selected = frames();
        let total = 417 * 5;
        let toc = build_toc(&selected, 417, total);
        assert_eq!(toc[0], 0);
        assert!(toc[99] > toc[1]);
        assert!(toc.windows(2).all(|pair| pair[0] <= pair[1]));
    }
}
