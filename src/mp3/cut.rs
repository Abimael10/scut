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

/// Cuts whole frames; tags are copied, Xing/Info is rewritten, output is atomic.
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

    fn audio_bytes(self, index: &Mp3Index) -> u64 {
        let last = index.frames[self.end - 1];
        last.offset + u64::from(last.len) - index.frames[self.first].offset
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

fn read_error(path: &Path, source: io::Error) -> Error {
    Error::Read {
        path: path.to_path_buf(),
        source,
    }
}

fn write_error(path: &Path, source: io::Error) -> Error {
    Error::Write {
        path: path.to_path_buf(),
        source,
    }
}

fn ensure_distinct_paths(input: &Path, output: &Path) -> Result<()> {
    let resolved_input = fs::canonicalize(input).map_err(|source| read_error(input, source))?;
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
            let file_name = path.file_name().ok_or_else(|| {
                write_error(
                    path,
                    io::Error::new(io::ErrorKind::InvalidInput, "output path has no file name"),
                )
            })?;
            let parent = path
                .parent()
                .filter(|parent| !parent.as_os_str().is_empty())
                .unwrap_or_else(|| Path::new("."));
            let resolved_parent =
                fs::canonicalize(parent).map_err(|source| write_error(path, source))?;
            Ok(resolved_parent.join(file_name))
        }
        Err(source) => Err(write_error(path, source)),
    }
}

fn write_output(input: &Path, output: &Path, index: &Mp3Index, plan: &CutPlan) -> Result<()> {
    let file = File::open(input).map_err(|source| read_error(input, source))?;
    let mut reader = BufReader::with_capacity(64 * 1024, file);
    let (temp, file) = TempOutput::create(output)?;
    let mut writer = BufWriter::with_capacity(64 * 1024, file);

    copy_range(&mut reader, &mut writer, 0, index.id3v2_len, input, output)?;
    if let Some(vbr) = index.vbr_frame.as_ref() {
        let metadata = build_metadata_frame(index, vbr.kind, vbr.quality, plan)?;
        writer
            .write_all(&metadata)
            .map_err(|source| write_error(output, source))?;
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
    writer
        .flush()
        .map_err(|source| write_error(output, source))?;
    drop(writer);
    temp.commit(output)
}

struct TempOutput {
    path: PathBuf,
    committed: bool,
}

impl TempOutput {
    fn create(output: &Path) -> Result<(Self, File)> {
        let file_name = output.file_name().ok_or_else(|| {
            write_error(
                output,
                io::Error::new(io::ErrorKind::InvalidInput, "output path has no file name"),
            )
        })?;
        let parent = output
            .parent()
            .filter(|parent| !parent.as_os_str().is_empty())
            .unwrap_or_else(|| Path::new("."));
        for attempt in 0..TEMP_NAME_ATTEMPTS {
            let path = parent.join(temp_file_name(file_name, attempt));
            match OpenOptions::new().write(true).create_new(true).open(&path) {
                Ok(file) => {
                    return Ok((
                        Self {
                            path,
                            committed: false,
                        },
                        file,
                    ))
                }
                Err(error) if error.kind() == io::ErrorKind::AlreadyExists => continue,
                Err(source) => return Err(write_error(output, source)),
            }
        }
        Err(write_error(
            output,
            io::Error::new(
                io::ErrorKind::AlreadyExists,
                "could not create a unique temporary output file",
            ),
        ))
    }

    fn commit(mut self, output: &Path) -> Result<()> {
        fs::rename(&self.path, output).map_err(|source| write_error(output, source))?;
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

fn copy_range<R: Read + Seek, W: Write>(
    reader: &mut R,
    writer: &mut W,
    offset: u64,
    length: u64,
    input: &Path,
    output: &Path,
) -> Result<()> {
    const COPY_BUFFER_LEN: usize = 64 * 1024;

    if length == 0 {
        return Ok(());
    }
    reader
        .seek(SeekFrom::Start(offset))
        .map_err(|source| read_error(input, source))?;
    let mut buffer = [0u8; COPY_BUFFER_LEN];
    let chunks = length.div_ceil(COPY_BUFFER_LEN as u64);
    debug_assert!(chunks > 0, "a non-empty range has at least one chunk");
    for index in 0..chunks {
        let remaining = length - index * COPY_BUFFER_LEN as u64;
        let limit = if remaining < COPY_BUFFER_LEN as u64 {
            remaining as usize
        } else {
            COPY_BUFFER_LEN
        };
        debug_assert!(limit > 0, "each chunk holds at least one byte");
        reader
            .read_exact(&mut buffer[..limit])
            .map_err(|source| read_error(input, source))?;
        writer
            .write_all(&buffer[..limit])
            .map_err(|source| write_error(output, source))?;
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

    struct FailingReader;

    impl Read for FailingReader {
        fn read(&mut self, _buffer: &mut [u8]) -> io::Result<usize> {
            Err(io::Error::other("read failed"))
        }
    }

    impl Seek for FailingReader {
        fn seek(&mut self, _position: SeekFrom) -> io::Result<u64> {
            Ok(0)
        }
    }

    struct FailingWriter;

    impl Write for FailingWriter {
        fn write(&mut self, _buffer: &[u8]) -> io::Result<usize> {
            Err(io::Error::other("write failed"))
        }

        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    #[test]
    fn copy_range_maps_failures_by_operation() {
        let mut writer = Vec::new();
        let read_error = copy_range(
            &mut FailingReader,
            &mut writer,
            0,
            1,
            Path::new("input.mp3"),
            Path::new("output.mp3"),
        )
        .expect_err("read must fail");
        assert!(matches!(read_error, Error::Read { .. }));

        let mut reader = io::Cursor::new(vec![0u8; 4]);
        let write_error = copy_range(
            &mut reader,
            &mut FailingWriter,
            0,
            4,
            Path::new("input.mp3"),
            Path::new("output.mp3"),
        )
        .expect_err("write must fail");
        assert!(matches!(write_error, Error::Write { .. }));
    }
}
