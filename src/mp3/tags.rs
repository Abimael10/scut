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

impl VbrHeaderKind {
    pub(crate) fn magic(self) -> &'static [u8; 4] {
        match self {
            VbrHeaderKind::Xing => b"Xing",
            VbrHeaderKind::Info => b"Info",
        }
    }
}

/// Fields parsed from a Xing or Info metadata block.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct VbrHeader {
    pub kind: VbrHeaderKind,
    pub frames: Option<u32>,
    pub bytes: Option<u32>,
    pub toc: Option<[u8; 100]>,
    pub quality: Option<u32>,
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

/// Detects and parses a Xing/Info or VBRI header inside the first audio frame.
pub(crate) fn detect_vbr(frame: &[u8], header: &FrameHeader) -> Result<Option<VbrHeader>> {
    if find_magic(frame, b"VBRI").is_some() {
        return Err(Error::UnsupportedVbr(
            "VBRI headers are not supported".to_string(),
        ));
    }
    let crc_len = if header.has_crc { 2 } else { 0 };
    let expected = 4 + crc_len + header.side_info_len();
    let annotated = if expected + 4 <= frame.len() {
        magic_kind(&frame[expected..expected + 4]).map(|kind| (expected, kind))
    } else {
        None
    };
    let (offset, kind) = match annotated {
        Some(found) => found,
        None => match find_vbr_magic(frame) {
            Some(found) => found,
            None => return Ok(None),
        },
    };
    parse_vbr_block(&frame[offset..], kind).map(Some)
}

fn parse_vbr_block(block: &[u8], kind: VbrHeaderKind) -> Result<VbrHeader> {
    if block.len() < 8 {
        return Err(Error::InvalidMp3(
            "truncated VBR metadata header".to_string(),
        ));
    }
    let flags = u32::from_be_bytes([block[4], block[5], block[6], block[7]]);
    if flags & !0x000F != 0 {
        return Err(Error::InvalidMp3(format!(
            "unsupported VBR metadata flags 0x{flags:04x}"
        )));
    }
    let mut cursor = 8usize;
    let frames = if flags & 0x01 != 0 {
        Some(take_u32(block, &mut cursor)?)
    } else {
        None
    };
    let bytes = if flags & 0x02 != 0 {
        Some(take_u32(block, &mut cursor)?)
    } else {
        None
    };
    let toc = if flags & 0x04 != 0 {
        Some(take_toc(block, &mut cursor)?)
    } else {
        None
    };
    let quality = if flags & 0x08 != 0 {
        Some(take_u32(block, &mut cursor)?)
    } else {
        None
    };
    Ok(VbrHeader {
        kind,
        frames,
        bytes,
        toc,
        quality,
    })
}

fn take_u32(block: &[u8], cursor: &mut usize) -> Result<u32> {
    let end = cursor
        .checked_add(4)
        .ok_or_else(|| Error::InvalidMp3("VBR header offset overflow".to_string()))?;
    if end > block.len() {
        return Err(Error::InvalidMp3(
            "truncated VBR metadata field".to_string(),
        ));
    }
    let value = u32::from_be_bytes([
        block[*cursor],
        block[*cursor + 1],
        block[*cursor + 2],
        block[*cursor + 3],
    ]);
    *cursor = end;
    Ok(value)
}

fn take_toc(block: &[u8], cursor: &mut usize) -> Result<[u8; 100]> {
    let end = cursor
        .checked_add(100)
        .ok_or_else(|| Error::InvalidMp3("VBR header offset overflow".to_string()))?;
    if end > block.len() {
        return Err(Error::InvalidMp3("truncated VBR seek table".to_string()));
    }
    let mut toc = [0u8; 100];
    toc.copy_from_slice(&block[*cursor..end]);
    *cursor = end;
    Ok(toc)
}

fn find_vbr_magic(frame: &[u8]) -> Option<(usize, VbrHeaderKind)> {
    let limit = frame.len().min(64);
    for offset in 0..limit.saturating_sub(3) {
        if let Some(kind) = magic_kind(&frame[offset..offset + 4]) {
            return Some((offset, kind));
        }
    }
    None
}

fn find_magic(frame: &[u8], magic: &[u8; 4]) -> Option<usize> {
    let limit = frame.len().min(128);
    for offset in 0..limit.saturating_sub(3) {
        if &frame[offset..offset + 4] == magic {
            return Some(offset);
        }
    }
    None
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

#[cfg(test)]
mod tests {
    use super::*;

    fn header() -> FrameHeader {
        FrameHeader::parse(&[0xFF, 0xFB, 0x90, 0x00]).expect("valid header")
    }

    fn frame_with_block(block: &[u8]) -> Vec<u8> {
        let header = header();
        let mut frame = vec![0u8; header.frame_len as usize];
        frame[..4].copy_from_slice(&header.to_bytes());
        let offset = 4 + header.side_info_len();
        frame[offset..offset + block.len()].copy_from_slice(block);
        frame
    }

    fn xing_block(flags: u32) -> Vec<u8> {
        let mut block = Vec::new();
        block.extend_from_slice(b"Xing");
        block.extend_from_slice(&flags.to_be_bytes());
        if flags & 1 != 0 {
            block.extend_from_slice(&42_u32.to_be_bytes());
        }
        if flags & 2 != 0 {
            block.extend_from_slice(&99_999_u32.to_be_bytes());
        }
        if flags & 4 != 0 {
            block.extend((0..100).map(|value| value as u8));
        }
        if flags & 8 != 0 {
            block.extend_from_slice(&77_u32.to_be_bytes());
        }
        block
    }

    #[test]
    fn xing_fields_are_parsed() {
        let frame = frame_with_block(&xing_block(0x000F));
        let parsed = detect_vbr(&frame, &header())
            .expect("valid Xing")
            .expect("Xing header");
        assert_eq!(parsed.kind, VbrHeaderKind::Xing);
        assert_eq!(parsed.frames, Some(42));
        assert_eq!(parsed.bytes, Some(99_999));
        assert_eq!(parsed.quality, Some(77));
        let toc = parsed.toc.expect("seek table");
        assert_eq!(toc[0], 0);
        assert_eq!(toc[99], 99);
    }

    #[test]
    fn missing_optional_fields_are_reported_as_absent() {
        let frame = frame_with_block(&xing_block(0));
        let parsed = detect_vbr(&frame, &header())
            .expect("valid Xing")
            .expect("Xing header");
        assert_eq!(parsed.frames, None);
        assert_eq!(parsed.bytes, None);
        assert_eq!(parsed.toc, None);
        assert_eq!(parsed.quality, None);
    }

    #[test]
    fn info_headers_are_recognized() {
        let mut block = xing_block(1);
        block[..4].copy_from_slice(b"Info");
        let parsed = detect_vbr(&frame_with_block(&block), &header())
            .expect("valid Info")
            .expect("Info header");
        assert_eq!(parsed.kind, VbrHeaderKind::Info);
    }

    #[test]
    fn truncated_and_unknown_headers_are_rejected() {
        assert!(matches!(
            parse_vbr_block(&xing_block(1)[..8], VbrHeaderKind::Xing),
            Err(Error::InvalidMp3(_))
        ));
        let unknown = frame_with_block(&xing_block(0x0010));
        assert!(matches!(
            detect_vbr(&unknown, &header()),
            Err(Error::InvalidMp3(_))
        ));
    }

    #[test]
    fn vbri_is_rejected_even_when_well_formed() {
        let mut frame = frame_with_block(&xing_block(0));
        frame[36..40].copy_from_slice(b"VBRI");
        assert!(matches!(
            detect_vbr(&frame, &header()),
            Err(Error::UnsupportedVbr(_))
        ));
    }
}
