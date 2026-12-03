use std::fs::File;
use std::io::{BufReader, Read, Seek, SeekFrom};

use super::header::FrameHeader;
use crate::{Error, Result};

pub(crate) const ID3V1_LEN: u64 = 128;
pub(crate) const PADDING_LIMIT: usize = 8192;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum VbrHeaderKind {
    Xing,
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

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct VbrHeader {
    pub kind: VbrHeaderKind,
    pub quality: Option<u32>,
}

pub(crate) fn id3v2_len(reader: &mut BufReader<File>, file_len: u64) -> Result<u64> {
    if file_len < 3 {
        return Ok(0);
    }
    let probe_len = usize::try_from(file_len.min(10)).unwrap_or(10);
    let mut probe = [0u8; 10];
    read_at(reader, 0, &mut probe[..probe_len])?;
    if &probe[..3] != b"ID3" {
        return Ok(0);
    }
    if probe_len < 10 {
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
    let size = syncsafe_to_u64([probe[6], probe[7], probe[8], probe[9]]);
    let tag_end = 10_u64
        .checked_add(size)
        .ok_or_else(|| Error::InvalidMp3("ID3v2 tag size overflow".to_string()))?;
    let has_footer = major == 4 && probe[5] & 0x10 != 0;
    if !has_footer {
        if tag_end > file_len {
            return Err(Error::InvalidMp3("truncated ID3v2 tag payload".to_string()));
        }
        return Ok(tag_end);
    }
    let total = tag_end
        .checked_add(10)
        .ok_or_else(|| Error::InvalidMp3("ID3v2 tag size overflow".to_string()))?;
    if total > file_len {
        return Err(Error::InvalidMp3("truncated ID3v2 tag footer".to_string()));
    }
    validate_footer(reader, tag_end, size, major)?;
    Ok(total)
}

fn validate_footer(reader: &mut BufReader<File>, offset: u64, size: u64, major: u8) -> Result<()> {
    debug_assert!(offset >= 10, "footer must follow the tag header");
    let mut footer = [0u8; 10];
    read_at(reader, offset, &mut footer)?;
    if &footer[..3] != b"3DI" {
        return Err(Error::InvalidMp3(
            "invalid ID3v2 footer signature".to_string(),
        ));
    }
    if footer[3] != major {
        return Err(Error::InvalidMp3(
            "ID3v2 footer version does not match the header".to_string(),
        ));
    }
    if footer[6..10].iter().any(|byte| byte & 0x80 != 0) {
        return Err(Error::InvalidMp3(
            "invalid ID3v2 footer syncsafe size".to_string(),
        ));
    }
    let footer_size = syncsafe_to_u64([footer[6], footer[7], footer[8], footer[9]]);
    if footer_size != size {
        return Err(Error::InvalidMp3(
            "ID3v2 footer size does not match the header".to_string(),
        ));
    }
    Ok(())
}

pub(crate) fn has_id3v1(reader: &mut BufReader<File>, file_len: u64) -> Result<bool> {
    if file_len < ID3V1_LEN {
        return Ok(false);
    }
    let mut magic = [0u8; 3];
    read_at(reader, file_len - ID3V1_LEN, &mut magic)?;
    Ok(&magic == b"TAG")
}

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
    let mut buffer = [0u8; PADDING_LIMIT];
    let window = &mut buffer[..window_len];
    read_at(reader, search_start, window)?;
    let mut first_error = None;
    for offset in 0..window_len.saturating_sub(3) {
        if window[offset] != 0xFF {
            continue;
        }
        let end = offset as u64 + search_start;
        match FrameHeader::parse(&window[offset..offset + 4]) {
            Ok(header) => {
                let frame_end = end + u64::from(header.frame_len);
                if frame_end <= audio_end
                    && next_frame_confirms(reader, &header, frame_end, audio_end)?
                {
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

fn next_frame_confirms(
    reader: &mut BufReader<File>,
    header: &FrameHeader,
    frame_end: u64,
    audio_end: u64,
) -> Result<bool> {
    debug_assert!(frame_end <= audio_end, "candidate frame must fit");
    if frame_end == audio_end {
        return Ok(true);
    }
    if frame_end + 4 > audio_end {
        return Ok(false);
    }
    let mut bytes = [0u8; 4];
    read_at(reader, frame_end, &mut bytes)?;
    let Ok(next) = FrameHeader::parse(&bytes) else {
        return Ok(false);
    };
    Ok(
        next.sample_rate == header.sample_rate
            && frame_end + u64::from(next.frame_len) <= audio_end,
    )
}

pub(crate) fn detect_vbr(frame: &[u8], header: &FrameHeader) -> Result<Option<VbrHeader>> {
    let vbri_offset = 4 + 32;
    if frame.len() >= vbri_offset + 4 && &frame[vbri_offset..vbri_offset + 4] == b"VBRI" {
        return Err(Error::UnsupportedVbr(
            "VBRI headers are not supported".to_string(),
        ));
    }
    let offset = 4 + header.side_info_len();
    debug_assert!(offset >= 4, "side information follows the frame header");
    if offset + 4 > frame.len() {
        return Ok(None);
    }
    let Some(kind) = magic_kind(&frame[offset..offset + 4]) else {
        return Ok(None);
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
    if flags & 0x01 != 0 {
        cursor += 4;
        require(block, cursor, "truncated VBR metadata field")?;
    }
    if flags & 0x02 != 0 {
        cursor += 4;
        require(block, cursor, "truncated VBR metadata field")?;
    }
    if flags & 0x04 != 0 {
        cursor += 100;
        require(block, cursor, "truncated VBR seek table")?;
    }
    let quality = if flags & 0x08 != 0 {
        cursor += 4;
        require(block, cursor, "truncated VBR metadata field")?;
        Some(u32::from_be_bytes([
            block[cursor - 4],
            block[cursor - 3],
            block[cursor - 2],
            block[cursor - 1],
        ]))
    } else {
        None
    };
    Ok(VbrHeader { kind, quality })
}

fn require(block: &[u8], end: usize, message: &str) -> Result<()> {
    if end > block.len() {
        return Err(Error::InvalidMp3(message.to_string()));
    }
    Ok(())
}

fn magic_kind(bytes: &[u8]) -> Option<VbrHeaderKind> {
    match bytes {
        b"Xing" => Some(VbrHeaderKind::Xing),
        b"Info" => Some(VbrHeaderKind::Info),
        _ => None,
    }
}

pub(crate) fn syncsafe_to_u64(bytes: [u8; 4]) -> u64 {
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

    fn frame_with_header_and_block(header: FrameHeader, block: &[u8]) -> Vec<u8> {
        let offset = 4 + header.side_info_len();
        let mut frame = vec![0u8; header.frame_len as usize];
        assert!(offset + block.len() <= frame.len(), "block fits the frame");
        frame[..4].copy_from_slice(&header.to_bytes());
        frame[offset..offset + block.len()].copy_from_slice(block);
        frame
    }

    fn frame_with_block(block: &[u8]) -> Vec<u8> {
        frame_with_header_and_block(header(), block)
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
    fn all_flag_combinations_parse() {
        for flags in 0..16_u32 {
            let frame = frame_with_block(&xing_block(flags));
            let parsed = detect_vbr(&frame, &header())
                .expect("valid Xing")
                .expect("Xing header");
            assert_eq!(parsed.kind, VbrHeaderKind::Xing, "flags {flags:#x}");
            let quality = (flags & 8 != 0).then_some(77);
            assert_eq!(parsed.quality, quality, "flags {flags:#x}");
        }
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
    fn truncated_blocks_are_rejected() {
        for flags in 0..16_u32 {
            let block = xing_block(flags);
            for cut in 0..block.len() {
                assert!(
                    parse_vbr_block(&block[..cut], VbrHeaderKind::Xing).is_err(),
                    "flags {flags:#x} cut {cut}"
                );
            }
        }
    }

    #[test]
    fn unknown_flags_are_rejected() {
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

    #[test]
    fn xing_in_payload_is_not_detected() {
        let mut frame = frame_with_block(&[]);
        frame[50..54].copy_from_slice(b"Xing");
        frame[54..58].copy_from_slice(&0_u32.to_be_bytes());
        assert!(detect_vbr(&frame, &header()).expect("scan").is_none());
    }

    #[test]
    fn crc_protected_xing_is_detected_at_the_side_info_offset() {
        let mut bytes = header().to_bytes();
        bytes[1] &= 0xFE;
        let header = FrameHeader::parse(&bytes).expect("CRC header");
        assert!(header.has_crc);
        let frame = frame_with_header_and_block(header, &xing_block(0));
        let parsed = detect_vbr(&frame, &header)
            .expect("valid Xing")
            .expect("Xing header");
        assert_eq!(parsed.kind, VbrHeaderKind::Xing);
    }

    #[test]
    fn vbri_in_payload_is_not_rejected() {
        let mut frame = frame_with_block(&[]);
        frame[50..54].copy_from_slice(b"VBRI");
        assert!(detect_vbr(&frame, &header()).expect("scan").is_none());
    }
}
