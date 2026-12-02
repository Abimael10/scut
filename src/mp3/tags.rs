use std::fs::File;
use std::io::{BufReader, Read, Seek, SeekFrom};

use super::header::FrameHeader;
use crate::{Error, Result};

/// Length of a trailing ID3v1 tag in bytes.
pub(crate) const ID3V1_LEN: u64 = 128;
/// Maximum amount of leading padding accepted between a tag and the first frame.
pub(crate) const PADDING_LIMIT: usize = 8192;

/// The kind of VBR metadata header found in the first audio frame.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum VbrHeaderKind {
    /// A Xing header, usually written by LAME for variable bitrate streams.
    Xing,
    /// An Info header, usually written for constant bitrate streams.
    Info,
}

/// Reads the ID3v2 tag length at the start of the file, or zero when absent.
pub(crate) fn id3v2_len(reader: &mut BufReader<File>, file_len: u64) -> Result<u64> {
    if file_len < 3 {
        return Ok(0);
    }
    let probe_len = usize::try_from(file_len.min(10)).unwrap_or(10);
    let mut probe = vec![0u8; probe_len];
    read_at(reader, 0, &mut probe)?;
    if &probe[..3] != b"ID3" {
        return Ok(0);
    }
    if probe.len() < 10 {
        return Err(Error::InvalidMp3("truncated ID3v2 tag header".to_string()));
    }
    let major = probe[3];
    if !(2..=4).contains(&major) {
        return Err(Error::UnsupportedFormat(format!(
            "ID3v2.{major} tags are not supported"
        )));
    }
    if probe[4] == 0xFF {
        return Err(Error::InvalidMp3("invalid ID3v2 revision byte".to_string()));
    }
    if probe[6..10].iter().any(|byte| byte & 0x80 != 0) {
        return Err(Error::InvalidMp3("invalid ID3v2 syncsafe size".to_string()));
    }
    let size = syncsafe_to_u64(&probe[6..10]);
    let has_footer = probe[5] & 0x10 != 0;
    let total = 10_u64
        .checked_add(size)
        .and_then(|value| value.checked_add(if has_footer { 10 } else { 0 }))
        .ok_or_else(|| Error::InvalidMp3("ID3v2 tag size overflow".to_string()))?;
    if total > file_len {
        return Err(Error::InvalidMp3("truncated ID3v2 tag payload".to_string()));
    }
    Ok(total)
}

/// Reports whether the file ends with an ID3v1 tag.
pub(crate) fn has_id3v1(reader: &mut BufReader<File>, file_len: u64) -> Result<bool> {
    if file_len < ID3V1_LEN {
        return Ok(false);
    }
    let mut magic = [0u8; 3];
    read_at(reader, file_len - ID3V1_LEN, &mut magic)?;
    Ok(&magic == b"TAG")
}

/// Finds the offset of the first frame, allowing bounded leading padding.
pub(crate) fn find_audio_start(
    reader: &mut BufReader<File>,
    search_start: u64,
    audio_end: u64,
) -> Result<u64> {
    if search_start >= audio_end {
        return Err(Error::InvalidMp3(
            "no audio frames follow the ID3v2 tag".to_string(),
        ));
    }
    let available = audio_end - search_start;
    let window_len = usize::try_from(available.min(PADDING_LIMIT as u64)).unwrap_or(PADDING_LIMIT);
    let mut window = vec![0u8; window_len];
    read_at(reader, search_start, &mut window)?;
    let mut first_error = None;
    for offset in 0..window_len.saturating_sub(3) {
        if window[offset] != 0xFF {
            continue;
        }
        let end = offset as u64 + search_start;
        match FrameHeader::parse(&window[offset..offset + 4]) {
            Ok(header) => {
                if end + u64::from(header.frame_len) <= audio_end {
                    return Ok(end);
                }
            }
            Err(error) => {
                if first_error.is_none() {
                    first_error = Some(error);
                }
            }
        }
    }
    if let Some(error) = first_error {
        return Err(error);
    }
    Err(Error::InvalidMp3(
        "no MPEG Layer III frame found in the leading audio data".to_string(),
    ))
}

/// Detects a Xing/Info or VBRI header inside the first audio frame.
pub(crate) fn detect_vbr(frame: &[u8], header: &FrameHeader) -> Result<Option<VbrHeaderKind>> {
    let limit = frame.len().min(128);
    for offset in 0..limit.saturating_sub(3) {
        if &frame[offset..offset + 4] == b"VBRI" {
            return Err(Error::UnsupportedVbr(
                "VBRI headers are not supported".to_string(),
            ));
        }
    }
    let crc_len = if header.has_crc { 2 } else { 0 };
    let expected = 4 + crc_len + header.side_info_len();
    if expected + 4 <= frame.len() {
        if let Some(kind) = magic_kind(&frame[expected..expected + 4]) {
            return Ok(Some(kind));
        }
    }
    let search_limit = frame.len().min(64);
    for offset in 0..search_limit.saturating_sub(3) {
        if let Some(kind) = magic_kind(&frame[offset..offset + 4]) {
            return Ok(Some(kind));
        }
    }
    Ok(None)
}

fn magic_kind(bytes: &[u8]) -> Option<VbrHeaderKind> {
    match bytes {
        b"Xing" => Some(VbrHeaderKind::Xing),
        b"Info" => Some(VbrHeaderKind::Info),
        _ => None,
    }
}

pub(crate) fn syncsafe_to_u64(bytes: &[u8]) -> u64 {
    assert!(bytes.len() >= 4, "syncsafe value needs four bytes");
    (u64::from(bytes[0] & 0x7F) << 21)
        | (u64::from(bytes[1] & 0x7F) << 14)
        | (u64::from(bytes[2] & 0x7F) << 7)
        | u64::from(bytes[3] & 0x7F)
}

fn read_at(reader: &mut BufReader<File>, offset: u64, buffer: &mut [u8]) -> Result<()> {
    reader
        .seek(SeekFrom::Start(offset))
        .map_err(|error| Error::Internal(format!("seek to {offset} failed: {error}")))?;
    reader
        .read_exact(buffer)
        .map_err(|error| Error::Internal(format!("read at {offset} failed: {error}")))
}
