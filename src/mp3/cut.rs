use std::fs::File;
use std::io::{self, BufReader, BufWriter, Read, Seek, SeekFrom, Write};
use std::path::Path;

use super::index::{AudioFrame, Mp3Index};
use crate::{Error, Result};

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
/// frame whose start time is at or after `end_seconds`. See the crate docs for
/// the exact half-open selection rule.
///
/// # Errors
///
/// Returns [`Error::InvalidRange`] when the times are not usable for the input
/// duration, and the parser errors from [`super::inspect`] for unsupported or
/// malformed input.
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
    let index = Mp3Index::build(input)?;
    let plan = CutPlan::build(&index, start_seconds, end_seconds)?;
    write_frames(input, output, &plan)?;
    Ok(CutResult {
        duration_seconds: plan.samples as f64 / index.sample_rate as f64,
        frame_count: plan.frame_count,
    })
}

#[derive(Debug, Clone, Copy)]
struct CutPlan {
    first_offset: u64,
    end_offset: u64,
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

fn write_frames(input: &Path, output: &Path, plan: &CutPlan) -> Result<()> {
    assert!(
        plan.end_offset > plan.first_offset,
        "plan has bytes to copy"
    );
    let length = plan.end_offset - plan.first_offset;
    let file = File::open(input).map_err(|source| Error::Read {
        path: input.to_path_buf(),
        source,
    })?;
    let mut reader = BufReader::with_capacity(64 * 1024, file);
    let out = File::create(output).map_err(|source| Error::Write {
        path: output.to_path_buf(),
        source,
    })?;
    let mut writer = BufWriter::with_capacity(64 * 1024, out);
    reader
        .seek(SeekFrom::Start(plan.first_offset))
        .map_err(|source| Error::Read {
            path: input.to_path_buf(),
            source,
        })?;
    let copied =
        io::copy(&mut reader.take(length), &mut writer).map_err(|source| Error::Write {
            path: output.to_path_buf(),
            source,
        })?;
    if copied != length {
        return Err(Error::Internal(format!(
            "copied {copied} bytes, expected {length}"
        )));
    }
    writer.flush().map_err(|source| Error::Write {
        path: output.to_path_buf(),
        source,
    })?;
    Ok(())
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
}
