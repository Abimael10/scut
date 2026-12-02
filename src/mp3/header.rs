use std::fmt;

use crate::{Error, Result};

/// Largest frame scut accepts, in bytes.
pub(crate) const MAX_FRAME_LEN: usize = 2048;

const MPEG1_LAYER3_BITRATES: [u32; 14] = [
    32, 40, 48, 56, 64, 80, 96, 112, 128, 160, 192, 224, 256, 320,
];
const MPEG2_LAYER3_BITRATES: [u32; 14] =
    [8, 16, 24, 32, 40, 48, 56, 64, 80, 96, 112, 128, 144, 160];

/// MPEG audio version carried by a frame header.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MpegVersion {
    /// MPEG-1 (32 kHz to 48 kHz, 1152 samples per frame).
    V1,
    /// MPEG-2 (16 kHz to 24 kHz, 576 samples per frame).
    V2,
    /// MPEG-2.5 (8 kHz to 12 kHz, 576 samples per frame).
    V25,
}

impl MpegVersion {
    /// Sample rates supported by this version, in header index order.
    pub fn sample_rates(self) -> [u32; 3] {
        match self {
            MpegVersion::V1 => [44_100, 48_000, 32_000],
            MpegVersion::V2 => [22_050, 24_000, 16_000],
            MpegVersion::V25 => [11_025, 12_000, 8_000],
        }
    }

    /// Number of decoded samples in one Layer III frame.
    pub fn samples_per_frame(self) -> u32 {
        match self {
            MpegVersion::V1 => 1152,
            MpegVersion::V2 | MpegVersion::V25 => 576,
        }
    }

    pub(crate) fn bitrates(self) -> &'static [u32; 14] {
        match self {
            MpegVersion::V1 => &MPEG1_LAYER3_BITRATES,
            MpegVersion::V2 | MpegVersion::V25 => &MPEG2_LAYER3_BITRATES,
        }
    }

    fn from_bits(bits: u32) -> Option<Self> {
        match bits {
            0b11 => Some(MpegVersion::V1),
            0b10 => Some(MpegVersion::V2),
            0b00 => Some(MpegVersion::V25),
            _ => None,
        }
    }
}

/// Channel layout carried by a frame header.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ChannelMode {
    /// Two independent channels.
    Stereo,
    /// Mid/side or intensity joint stereo.
    JointStereo,
    /// Two independently coded channels.
    DualChannel,
    /// A single channel.
    Mono,
}

impl ChannelMode {
    /// Whether this layout has one channel.
    pub fn is_mono(self) -> bool {
        matches!(self, ChannelMode::Mono)
    }

    fn from_bits(bits: u32) -> Self {
        match bits {
            0b00 => ChannelMode::Stereo,
            0b01 => ChannelMode::JointStereo,
            0b10 => ChannelMode::DualChannel,
            _ => ChannelMode::Mono,
        }
    }
}

/// A parsed MPEG Layer III frame header.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FrameHeader {
    /// MPEG version.
    pub version: MpegVersion,
    /// Sampling rate in hertz.
    pub sample_rate: u32,
    /// Nominal bitrate in kilobits per second.
    pub bitrate_kbps: u32,
    /// Whether the frame carries one padding byte.
    pub padding: bool,
    /// Channel layout.
    pub channel_mode: ChannelMode,
    /// Whether a two-byte CRC follows the header.
    pub has_crc: bool,
    /// Total frame size in bytes, including header and optional CRC.
    pub frame_len: u32,
    /// Samples produced by the frame.
    pub samples_per_frame: u32,
}

impl FrameHeader {
    /// Parses a four-byte MPEG Layer III header.
    ///
    /// Returns [`Error::UnsupportedFormat`] for valid MPEG audio that is not
    /// Layer III or uses a free-format bitrate, and [`Error::InvalidMp3`] for
    /// reserved or malformed fields.
    pub fn parse(bytes: &[u8]) -> Result<Self> {
        if bytes.len() < 4 {
            return Err(Error::InvalidMp3(format!(
                "truncated frame header ({} bytes)",
                bytes.len()
            )));
        }
        let word = u32::from_be_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]);
        if word >> 21 != 0x7FF {
            return Err(Error::InvalidMp3("missing MPEG frame sync".to_string()));
        }
        let version_bits = (word >> 19) & 0b11;
        if version_bits == 0b01 {
            return Err(Error::InvalidMp3("reserved MPEG version bits".to_string()));
        }
        let version = MpegVersion::from_bits(version_bits)
            .ok_or_else(|| Error::InvalidMp3("unknown MPEG version".to_string()))?;
        Self::check_layer((word >> 17) & 0b11)?;
        let bitrate_index = (word >> 12) & 0b1111;
        if bitrate_index == 0 {
            return Err(Error::UnsupportedFormat(
                "free-format bitrate is not supported".to_string(),
            ));
        }
        if bitrate_index == 15 {
            return Err(Error::InvalidMp3("invalid bitrate index".to_string()));
        }
        let bitrate_kbps = version.bitrates()[bitrate_index as usize - 1];
        let rate_index = (word >> 10) & 0b11;
        if rate_index == 0b11 {
            return Err(Error::InvalidMp3("reserved sample rate".to_string()));
        }
        let sample_rate = version.sample_rates()[rate_index as usize];
        let padding = ((word >> 9) & 1) == 1;
        let channel_mode = ChannelMode::from_bits((word >> 6) & 0b11);
        let has_crc = ((word >> 16) & 1) == 0;
        let samples_per_frame = version.samples_per_frame();
        let frame_len = Self::frame_len(samples_per_frame, bitrate_kbps, sample_rate, padding);
        if !(4..=MAX_FRAME_LEN).contains(&frame_len) {
            return Err(Error::InvalidMp3(format!(
                "computed frame length {frame_len} is outside the supported range"
            )));
        }
        Ok(Self {
            version,
            sample_rate,
            bitrate_kbps,
            padding,
            channel_mode,
            has_crc,
            frame_len: frame_len as u32,
            samples_per_frame,
        })
    }

    /// Bytes of MPEG side information between the header and the audio payload.
    pub fn side_info_len(self) -> usize {
        match (self.version, self.channel_mode.is_mono()) {
            (MpegVersion::V1, false) => 32,
            (MpegVersion::V1, true) => 17,
            (MpegVersion::V2 | MpegVersion::V25, false) => 17,
            (MpegVersion::V2 | MpegVersion::V25, true) => 9,
        }
    }

    /// Re-encodes this header into its four-byte form.
    ///
    /// The result round-trips through [`FrameHeader::parse`] for every header
    /// produced by this parser.
    pub fn to_bytes(self) -> [u8; 4] {
        let version_bits = match self.version {
            MpegVersion::V1 => 0b11,
            MpegVersion::V2 => 0b10,
            MpegVersion::V25 => 0b00,
        };
        let bitrate_index = self
            .version
            .bitrates()
            .iter()
            .position(|value| *value == self.bitrate_kbps)
            .map(|index| index as u32 + 1)
            .expect("a parsed header has a valid bitrate");
        let rate_index = self
            .version
            .sample_rates()
            .iter()
            .position(|value| *value == self.sample_rate)
            .map(|index| index as u32)
            .expect("a parsed header has a valid sample rate");
        let mode_bits = match self.channel_mode {
            ChannelMode::Stereo => 0b00,
            ChannelMode::JointStereo => 0b01,
            ChannelMode::DualChannel => 0b10,
            ChannelMode::Mono => 0b11,
        };
        let mut word = 0xFFE0_0000;
        word |= version_bits << 19;
        word |= 0b01 << 17;
        if !self.has_crc {
            word |= 1 << 16;
        }
        word |= bitrate_index << 12;
        word |= rate_index << 10;
        if self.padding {
            word |= 1 << 9;
        }
        word |= mode_bits << 6;
        word.to_be_bytes()
    }

    fn check_layer(bits: u32) -> Result<()> {
        match bits {
            0b01 => Ok(()),
            0b00 => Err(Error::InvalidMp3("reserved layer bits".to_string())),
            _ => Err(Error::UnsupportedFormat(
                "only MPEG Layer III is supported".to_string(),
            )),
        }
    }

    fn frame_len(samples: u32, bitrate_kbps: u32, sample_rate: u32, padding: bool) -> usize {
        let bytes = (samples as usize / 8) * bitrate_kbps as usize * 1000 / sample_rate as usize;
        bytes + usize::from(padding)
    }
}

impl fmt::Display for MpegVersion {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            MpegVersion::V1 => formatter.write_str("MPEG-1"),
            MpegVersion::V2 => formatter.write_str("MPEG-2"),
            MpegVersion::V25 => formatter.write_str("MPEG-2.5"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn raw(version: u32, bitrate_index: u32, rate_index: u32, mono: bool) -> [u8; 4] {
        let mut word = 0xFFE0_0000;
        word |= version << 19;
        word |= 0b01 << 17;
        word |= 1 << 16;
        word |= bitrate_index << 12;
        word |= rate_index << 10;
        if mono {
            word |= 0b11 << 6;
        }
        word.to_be_bytes()
    }

    #[test]
    fn every_valid_combination_parses() {
        for (bits, version) in [
            (0b11, MpegVersion::V1),
            (0b10, MpegVersion::V2),
            (0, MpegVersion::V25),
        ] {
            for (rate_index, rate) in version.sample_rates().iter().enumerate() {
                for (bitrate_index, bitrate) in version.bitrates().iter().enumerate() {
                    let bytes = raw(bits, bitrate_index as u32 + 1, rate_index as u32, false);
                    let header = FrameHeader::parse(&bytes).expect("valid header");
                    assert_eq!(header.version, version);
                    assert_eq!(header.sample_rate, *rate);
                    assert_eq!(header.bitrate_kbps, *bitrate);
                    assert_eq!(header.samples_per_frame, version.samples_per_frame());
                    assert_eq!(header.channel_mode, ChannelMode::Stereo);
                    assert!(!header.has_crc);
                    let expected =
                        (version.samples_per_frame() as usize / 8) * *bitrate as usize * 1000
                            / *rate as usize;
                    assert_eq!(header.frame_len as usize, expected);
                }
            }
        }
    }

    #[test]
    fn padding_and_mono_are_recognized() {
        let mut word = u32::from_be_bytes(raw(0b11, 9, 0, true));
        word |= 1 << 9;
        let header = FrameHeader::parse(&word.to_be_bytes()).expect("valid header");
        assert!(header.padding);
        assert!(header.channel_mode.is_mono());
        assert_eq!(header.frame_len as usize, 417 + 1);
        assert_eq!(header.side_info_len(), 17);
    }

    #[test]
    fn crc_bit_is_recorded() {
        let mut word = u32::from_be_bytes(raw(0b11, 9, 0, false));
        word &= !(1 << 16);
        let header = FrameHeader::parse(&word.to_be_bytes()).expect("valid header");
        assert!(header.has_crc);
        assert_eq!(header.side_info_len(), 32);
    }

    #[test]
    fn headers_round_trip_through_bytes() {
        for (bits, _version) in [
            (0b11, MpegVersion::V1),
            (0b10, MpegVersion::V2),
            (0, MpegVersion::V25),
        ] {
            for rate_index in 0..3 {
                for bitrate_index in 1..=14 {
                    for mono in [false, true] {
                        let bytes = raw(bits, bitrate_index, rate_index, mono);
                        let header = FrameHeader::parse(&bytes).expect("valid header");
                        assert_eq!(header.to_bytes(), bytes);
                    }
                }
            }
        }
    }

    #[test]
    fn malformed_and_unsupported_headers_are_rejected() {
        let cases: [(&[u8], bool); 8] = [
            (&[0xFF, 0xFB], true),
            (&[0, 0, 0, 0], true),
            (&raw(0b01, 9, 0, false), true),
            (&raw(0b00, 9, 3, false), true),
            (&raw(0b11, 0, 0, false), false),
            (&raw(0b11, 15, 0, false), true),
            (&raw(0b11, 9, 3, false), true),
            (&[0xFF, 0xFD, 0x90, 0x00], false),
        ];
        for (bytes, invalid) in cases {
            let result = FrameHeader::parse(bytes);
            if invalid {
                assert!(matches!(result, Err(Error::InvalidMp3(_))), "{bytes:?}");
            } else {
                assert!(
                    matches!(result, Err(Error::UnsupportedFormat(_))),
                    "{bytes:?}"
                );
            }
        }
    }
}
