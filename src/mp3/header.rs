use crate::{Error, Result};

pub(crate) const MAX_FRAME_LEN: usize = 2048;

const MPEG1_LAYER3_BITRATES: [u32; 14] = [
    32, 40, 48, 56, 64, 80, 96, 112, 128, 160, 192, 224, 256, 320,
];
const MPEG2_LAYER3_BITRATES: [u32; 14] =
    [8, 16, 24, 32, 40, 48, 56, 64, 80, 96, 112, 128, 144, 160];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MpegVersion {
    V1,
    V2,
    V25,
}

impl MpegVersion {
    pub fn sample_rates(self) -> [u32; 3] {
        match self {
            MpegVersion::V1 => [44_100, 48_000, 32_000],
            MpegVersion::V2 => [22_050, 24_000, 16_000],
            MpegVersion::V25 => [11_025, 12_000, 8_000],
        }
    }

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

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ChannelMode {
    Stereo,
    JointStereo,
    DualChannel,
    Mono,
}

impl ChannelMode {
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

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FrameHeader {
    pub version: MpegVersion,
    pub sample_rate: u32,
    pub bitrate_kbps: u32,
    pub padding: bool,
    pub channel_mode: ChannelMode,
    pub has_crc: bool,
    pub frame_len: u32,
    pub samples_per_frame: u32,
    bitrate_index: u8,
    rate_index: u8,
}

impl FrameHeader {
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
            bitrate_index: bitrate_index as u8,
            rate_index: rate_index as u8,
        })
    }

    pub fn side_info_len(self) -> usize {
        match (self.version, self.channel_mode.is_mono()) {
            (MpegVersion::V1, false) => 32,
            (MpegVersion::V1, true) => 17,
            (MpegVersion::V2 | MpegVersion::V25, false) => 17,
            (MpegVersion::V2 | MpegVersion::V25, true) => 9,
        }
    }

    pub fn to_bytes(self) -> [u8; 4] {
        let version_bits = match self.version {
            MpegVersion::V1 => 0b11,
            MpegVersion::V2 => 0b10,
            MpegVersion::V25 => 0b00,
        };
        let bitrate_index = u32::from(self.bitrate_index);
        let rate_index = u32::from(self.rate_index);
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

#[cfg(test)]
mod tests {
    use super::*;

    const MPEG1_RATES: [u32; 3] = [44_100, 48_000, 32_000];
    const MPEG2_RATES: [u32; 3] = [22_050, 24_000, 16_000];
    const MPEG25_RATES: [u32; 3] = [11_025, 12_000, 8_000];
    const MPEG1_BITRATES: [u32; 14] = [
        32, 40, 48, 56, 64, 80, 96, 112, 128, 160, 192, 224, 256, 320,
    ];
    const MPEG2_BITRATES: [u32; 14] = [8, 16, 24, 32, 40, 48, 56, 64, 80, 96, 112, 128, 144, 160];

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
        let versions: [(u32, MpegVersion, &[u32], &[u32]); 3] = [
            (0b11, MpegVersion::V1, &MPEG1_RATES, &MPEG1_BITRATES),
            (0b10, MpegVersion::V2, &MPEG2_RATES, &MPEG2_BITRATES),
            (0, MpegVersion::V25, &MPEG25_RATES, &MPEG2_BITRATES),
        ];
        for (bits, version, rates, bitrates) in versions {
            for (rate_index, rate) in rates.iter().enumerate() {
                for (bitrate_index, bitrate) in bitrates.iter().enumerate() {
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
    fn known_frame_lengths_match_the_specification() {
        let header = FrameHeader::parse(&raw(0b11, 9, 0, false)).expect("128 kbps at 44.1 kHz");
        assert_eq!(header.frame_len as usize, 417);

        let mut word = u32::from_be_bytes(raw(0b11, 9, 0, false));
        word |= 1 << 9;
        let header = FrameHeader::parse(&word.to_be_bytes()).expect("padded frame");
        assert_eq!(header.frame_len as usize, 418);

        let header = FrameHeader::parse(&raw(0b10, 8, 0, false)).expect("64 kbps at 22.05 kHz");
        assert_eq!(header.sample_rate, 22_050);
        assert_eq!(header.bitrate_kbps, 64);
        assert_eq!(header.frame_len as usize, 208);
    }

    #[test]
    fn padding_mono_and_crc_are_recognized() {
        let mut word = u32::from_be_bytes(raw(0b11, 9, 0, true));
        word |= 1 << 9;
        let header = FrameHeader::parse(&word.to_be_bytes()).expect("valid header");
        assert!(header.padding);
        assert!(header.channel_mode.is_mono());
        assert_eq!(header.frame_len as usize, 417 + 1);
        assert_eq!(header.side_info_len(), 17);

        let mut word = u32::from_be_bytes(raw(0b11, 9, 0, false));
        word &= !(1 << 16);
        let header = FrameHeader::parse(&word.to_be_bytes()).expect("valid header");
        assert!(header.has_crc);
        assert_eq!(header.side_info_len(), 32);
    }

    #[test]
    fn headers_round_trip_through_bytes() {
        for bits in [0b11, 0b10, 0] {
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
