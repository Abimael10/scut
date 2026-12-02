mod support;

use support::{
    cbr_stream, id3v1_tag, id3v2_tag, id3v2_tag_with_footer, info_frame, make_frame, syncsafe,
    vbr_stream, vbri_frame, xing_frame, xing_offset, FrameSpec, TempDir, Version,
};

fn word(header: [u8; 4]) -> u32 {
    u32::from_be_bytes(header)
}

#[test]
fn frame_headers_match_specs() {
    for version in [Version::V1, Version::V2, Version::V25] {
        for sample_rate in version.sample_rates() {
            for bitrate in version.bitrates() {
                let spec = FrameSpec {
                    version,
                    sample_rate,
                    bitrate_kbps: *bitrate,
                    padding: false,
                    mono: false,
                };
                let value = word(spec.header());
                assert_eq!(value >> 21, 0x7FF, "sync");
                assert_eq!((value >> 19) & 0b11, version.bits(), "version");
                assert_eq!((value >> 17) & 0b11, 0b01, "layer III");
                assert_eq!((value >> 16) & 1, 1, "no CRC");
                assert_eq!((value >> 10) & 0b11, spec.rate_index(), "rate");
                assert_eq!(spec.samples(), version.samples_per_frame());
                assert!(spec.frame_len() > 4);
            }
        }
    }
}

#[test]
fn padding_changes_length_by_one_byte() {
    let plain = FrameSpec::mpeg1(128);
    let padded = FrameSpec {
        padding: true,
        ..plain
    };
    assert_eq!(padded.frame_len(), plain.frame_len() + 1);
    assert_ne!(word(padded.header()) & (1 << 9), 0);
    assert_eq!(word(plain.header()) & (1 << 9), 0);
}

#[test]
fn cbr_stream_is_a_sequence_of_equal_frames() {
    let spec = FrameSpec::mpeg1(128);
    let stream = cbr_stream(Version::V1, 44_100, 128, 10, false);
    assert_eq!(stream.len(), spec.frame_len() * 10);
    for index in 0..10 {
        let start = index * spec.frame_len();
        assert_eq!(stream[start..start + 4], spec.header());
        assert_eq!(stream[start + 4], index as u8);
    }
}

#[test]
fn vbr_stream_contains_varied_frame_lengths() {
    let stream = vbr_stream(Version::V1, 44_100, &[128, 192, 320, 128], false);
    let mut offset = 0;
    let mut lengths = Vec::new();
    for _ in 0..4 {
        let word = word(stream[offset..offset + 4].try_into().unwrap());
        let bitrate_index = ((word >> 12) & 0b1111) as usize;
        let bitrate = support::MPEG1_BITRATES[bitrate_index - 1];
        let padding = (word >> 9) & 1;
        let length = 144 * bitrate as usize * 1000 / 44_100 + padding as usize;
        assert!(length > 4);
        lengths.push(length);
        offset += length;
    }
    assert_eq!(offset, stream.len());
    assert!(lengths.iter().any(|length| *length != lengths[0]));
}

#[test]
fn id3_tags_have_expected_lengths_and_magic() {
    let tag = id3v2_tag(123);
    assert_eq!(tag.len(), 133);
    assert_eq!(&tag[..3], b"ID3");
    assert_eq!(&tag[6..10], &syncsafe(123));
    assert_eq!(tag[10..], vec![0xAA; 123]);

    let footer = id3v2_tag_with_footer(50);
    assert_eq!(footer.len(), 10 + 50 + 10);
    assert_eq!(&footer[footer.len() - 10..footer.len() - 7], b"3DI");

    let v1 = id3v1_tag();
    assert_eq!(v1.len(), 128);
    assert_eq!(&v1[..3], b"TAG");
}

#[test]
fn xing_and_info_headers_land_at_the_side_info_offset() {
    let spec = FrameSpec::mpeg1(128);
    let offset = xing_offset(spec);
    assert_eq!(offset, 36);

    let xing = xing_frame(spec, 12, 5000, 77);
    assert_eq!(&xing[offset..offset + 4], b"Xing");
    assert_eq!(xing.len(), spec.frame_len());
    let frames = u32::from_be_bytes(xing[offset + 8..offset + 12].try_into().unwrap());
    assert_eq!(frames, 12);

    let info = info_frame(spec, 3, 999, 0);
    assert_eq!(&info[offset..offset + 4], b"Info");
}

#[test]
fn vbri_header_is_written_at_offset_36() {
    let frame = vbri_frame(FrameSpec::mpeg1(128));
    assert_eq!(&frame[36..40], b"VBRI");
}

#[test]
fn trimmable_frame_payloads_are_deterministic() {
    let spec = FrameSpec::mpeg1(320);
    let first = make_frame(spec, 7);
    let second = make_frame(spec, 7);
    assert_eq!(first, second);
    assert_eq!(first[4..], vec![7; spec.frame_len() - 4]);
}

#[test]
fn temporary_directories_are_unique_and_cleaned_up() {
    let first = TempDir::new();
    let second = TempDir::new();
    assert_ne!(first.path(), second.path());
    let file = first.file("probe.bin");
    assert!(file.exists());
    let path = first.path().to_path_buf();
    drop(first);
    assert!(!path.exists());
    assert!(second.path().exists());
}
