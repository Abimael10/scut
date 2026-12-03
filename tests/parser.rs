mod support;

use std::fs;
use std::path::PathBuf;

use scut::{inspect, Error};
use support::{
    cbr_stream, id3v1_tag, id3v2_tag, id3v2_tag_with_footer, info_frame, stream_with_tags,
    syncsafe, vbr_stream, vbri_frame, xing_frame, FrameSpec, TempDir, Version,
};

fn write_file(dir: &TempDir, name: &str, bytes: &[u8]) -> PathBuf {
    let path = dir.path().join(name);
    fs::write(&path, bytes).expect("write fixture");
    path
}

fn close(actual: f64, expected: f64) {
    assert!(
        (actual - expected).abs() < 1e-9,
        "expected {expected}, got {actual}"
    );
}

#[test]
fn frame_counts_drive_duration() {
    let dir = TempDir::new();

    let audio = cbr_stream(Version::V1, 44_100, 128, 100, false);
    let path = write_file(&dir, "cbr.mp3", &audio);
    let info = inspect(&path).expect("valid CBR stream");
    assert_eq!(info.frame_count, 100);
    assert_eq!(info.sample_rate, 44_100);
    assert!(!info.has_vbr_header);
    close(info.duration_seconds, 100.0 * 1152.0 / 44_100.0);

    let audio = vbr_stream(Version::V1, 44_100, &[128, 192, 320, 128, 96], false);
    let path = write_file(&dir, "vbr.mp3", &audio);
    let info = inspect(&path).expect("valid VBR stream");
    assert_eq!(info.frame_count, 5);
    assert_eq!(info.sample_rate, 44_100);
    close(info.duration_seconds, 5.0 * 1152.0 / 44_100.0);

    for (name, version, rate, bitrate) in [
        ("mpeg2.mp3", Version::V2, 22_050, 64),
        ("mpeg25.mp3", Version::V25, 11_025, 32),
    ] {
        let audio = cbr_stream(version, rate, bitrate, 10, false);
        let path = write_file(&dir, name, &audio);
        let info = inspect(&path).expect("valid stream");
        assert_eq!(info.frame_count, 10);
        assert_eq!(info.sample_rate, rate);
        close(info.duration_seconds, 10.0 * 576.0 / rate as f64);
    }
}

#[test]
fn tags_and_padding_are_skipped() {
    let dir = TempDir::new();

    let audio = cbr_stream(Version::V1, 44_100, 192, 20, false);
    let id3v2 = id3v2_tag(500);
    let id3v1 = id3v1_tag();
    let bytes = stream_with_tags(&audio, Some(&id3v2), Some(&id3v1));
    let path = write_file(&dir, "tagged.mp3", &bytes);
    let info = inspect(&path).expect("tagged stream");
    assert_eq!(info.frame_count, 20);
    close(info.duration_seconds, 20.0 * 1152.0 / 44_100.0);

    let mut bytes = id3v2_tag(100);
    bytes.extend(std::iter::repeat_n(0u8, 300));
    bytes.extend_from_slice(&cbr_stream(Version::V1, 44_100, 128, 5, false));
    let path = write_file(&dir, "padded.mp3", &bytes);
    let info = inspect(&path).expect("padded stream");
    assert_eq!(info.frame_count, 5);
}

fn id3v2_header(major: u8, flags: u8, size: usize) -> Vec<u8> {
    let mut tag = vec![b'I', b'D', b'3', major, 0, flags];
    tag.extend_from_slice(&syncsafe(size));
    tag
}

#[test]
fn id3v2_footer_flag_is_version_specific() {
    let dir = TempDir::new();
    let audio = cbr_stream(Version::V1, 44_100, 128, 10, false);

    let mut v23 = id3v2_header(3, 0x10, 0);
    v23.extend_from_slice(&audio);
    let path = write_file(&dir, "v23-flag.mp3", &v23);
    assert_eq!(
        inspect(&path)
            .expect("v2.3 flag is not a footer")
            .frame_count,
        10
    );

    let mut v24 = id3v2_tag_with_footer(20);
    v24.extend_from_slice(&audio);
    let path = write_file(&dir, "v24-footer.mp3", &v24);
    assert_eq!(inspect(&path).expect("valid v2.4 footer").frame_count, 10);

    let mut missing = id3v2_header(4, 0x10, 0);
    missing.extend_from_slice(&audio);
    let path = write_file(&dir, "v24-missing.mp3", &missing);
    assert!(matches!(inspect(&path), Err(Error::InvalidMp3(_))));

    let mut wrong_magic = id3v2_tag_with_footer(20);
    let footer = wrong_magic.len() - 10;
    wrong_magic[footer] = b'X';
    wrong_magic.extend_from_slice(&audio);
    let path = write_file(&dir, "v24-magic.mp3", &wrong_magic);
    assert!(matches!(inspect(&path), Err(Error::InvalidMp3(_))));

    let mut wrong_size = id3v2_tag_with_footer(20);
    let footer = wrong_size.len() - 10;
    wrong_size[footer + 6..footer + 10].copy_from_slice(&syncsafe(21));
    wrong_size.extend_from_slice(&audio);
    let path = write_file(&dir, "v24-size.mp3", &wrong_size);
    assert!(matches!(inspect(&path), Err(Error::InvalidMp3(_))));
}

#[test]
fn vbr_metadata_is_only_detected_at_the_specified_offset() {
    let dir = TempDir::new();
    let spec = FrameSpec::mpeg1(128);
    let audio = cbr_stream(Version::V1, 44_100, 128, 10, false);

    for (name, header, magic) in [
        ("xing.mp3", xing_frame(spec, 10, 5000, 77), b"Xing"),
        ("info.mp3", info_frame(spec, 10, 5000, 77), b"Info"),
    ] {
        assert_eq!(&header[36..40], magic);
        let mut bytes = header;
        bytes.extend_from_slice(&audio);
        let path = write_file(&dir, name, &bytes);
        let info = inspect(&path).expect("stream with a VBR header");
        assert_eq!(info.frame_count, 10, "{name}");
        assert!(info.has_vbr_header, "{name}");
        close(info.duration_seconds, 10.0 * 1152.0 / 44_100.0);
    }

    let audio = cbr_stream(Version::V1, 44_100, 128, 9, false);
    for magic in [b"Xing", b"Info"] {
        let mut false_positive = cbr_stream(Version::V1, 44_100, 128, 1, false);
        false_positive[50..54].copy_from_slice(magic);
        false_positive[54..58].copy_from_slice(&0_u32.to_be_bytes());
        false_positive.extend_from_slice(&audio);
        let name = format!("false-{}.mp3", String::from_utf8_lossy(magic));
        let path = write_file(&dir, &name, &false_positive);
        let info = inspect(&path).expect("payload magic is ordinary audio");
        assert_eq!(info.frame_count, 10, "{name}");
        assert!(!info.has_vbr_header, "{name}");
    }

    let mut false_vbri = cbr_stream(Version::V1, 44_100, 128, 1, false);
    false_vbri[50..54].copy_from_slice(b"VBRI");
    false_vbri.extend_from_slice(&audio);
    let path = write_file(&dir, "false-vbri.mp3", &false_vbri);
    let info = inspect(&path).expect("VBRI in payload is ordinary audio");
    assert_eq!(info.frame_count, 10);
    assert!(!info.has_vbr_header);

    let mut vbri = vbri_frame(spec);
    vbri.extend_from_slice(&audio);
    let path = write_file(&dir, "real-vbri.mp3", &vbri);
    assert!(matches!(inspect(&path), Err(Error::UnsupportedVbr(_))));

    let mut crc = xing_frame(spec, 10, 5000, 77);
    crc[1] &= 0xFE;
    assert_eq!(&crc[36..40], b"Xing");
    crc.extend_from_slice(&audio);
    let path = write_file(&dir, "crc-xing.mp3", &crc);
    let info = inspect(&path).expect("CRC-protected Xing");
    assert_eq!(info.frame_count, 9);
    assert!(info.has_vbr_header);
}

#[test]
fn leading_padding_false_sync_is_skipped() {
    let dir = TempDir::new();
    let audio = cbr_stream(Version::V1, 44_100, 128, 20, false);
    let mut padding = vec![0u8; 300];
    padding[50..54].copy_from_slice(&FrameSpec::mpeg1(128).header());
    let mut bytes = id3v2_tag(100);
    bytes.extend_from_slice(&padding);
    bytes.extend_from_slice(&audio);
    let path = write_file(&dir, "false-sync.mp3", &bytes);
    let info = inspect(&path).expect("false sync in padding is skipped");
    assert_eq!(info.frame_count, 20);

    let one = write_file(
        &dir,
        "one-frame.mp3",
        &cbr_stream(Version::V1, 44_100, 128, 1, false),
    );
    assert_eq!(inspect(&one).expect("one frame").frame_count, 1);

    let mut lone = id3v2_tag(100);
    lone.extend_from_slice(&padding);
    let path = write_file(&dir, "lone-sync.mp3", &lone);
    assert!(matches!(inspect(&path), Err(Error::InvalidMp3(_))));
}

#[test]
fn invalid_inputs_are_rejected() {
    let dir = TempDir::new();
    let audio = cbr_stream(Version::V1, 44_100, 128, 5, false);

    let empty = write_file(&dir, "empty.mp3", &[]);
    assert!(matches!(inspect(&empty), Err(Error::InvalidMp3(_))));

    let tag_only = write_file(&dir, "tag-only.mp3", &id3v2_tag(100));
    assert!(matches!(inspect(&tag_only), Err(Error::InvalidMp3(_))));

    let tag = id3v2_tag(100);
    let truncated_tag = write_file(&dir, "truncated-tag.mp3", &tag[..50]);
    assert!(matches!(
        inspect(&truncated_tag),
        Err(Error::InvalidMp3(message)) if message.contains("ID3v2")
    ));

    let truncated = write_file(&dir, "truncated-frame.mp3", &audio[..audio.len() - 10]);
    assert!(matches!(
        inspect(&truncated),
        Err(Error::InvalidMp3(message)) if message.contains("truncated")
    ));

    let mut trailing = audio.clone();
    trailing.extend_from_slice(&[0, 0, 0, 0]);
    let trailing = write_file(&dir, "trailing.mp3", &trailing);
    assert!(matches!(inspect(&trailing), Err(Error::InvalidMp3(_))));

    let mut mixed = audio.clone();
    mixed.extend_from_slice(&cbr_stream(Version::V2, 22_050, 64, 2, false));
    let mixed = write_file(&dir, "mixed-rate.mp3", &mixed);
    assert!(matches!(
        inspect(&mixed),
        Err(Error::InvalidMp3(message)) if message.contains("sample rate")
    ));

    let cases: [(&str, [u8; 4]); 3] = [
        ("layer2.mp3", [0xFF, 0xFD, 0x90, 0x00]),
        ("free.mp3", [0xFF, 0xFB, 0x00, 0x00]),
        ("reserved-layer.mp3", [0xFF, 0xF9, 0x90, 0x00]),
    ];
    for (name, header) in cases {
        let mut bytes = header.to_vec();
        bytes.extend(std::iter::repeat_n(0u8, 500));
        let path = write_file(&dir, name, &bytes);
        let error = inspect(&path).expect_err("unsupported input");
        match name {
            "free.mp3" => assert!(matches!(error, Error::UnsupportedFormat(_))),
            "layer2.mp3" => assert!(matches!(error, Error::UnsupportedFormat(_))),
            _ => assert!(matches!(error, Error::InvalidMp3(_))),
        }
    }

    let missing = dir.path().join("missing.mp3");
    assert!(matches!(inspect(&missing), Err(Error::Read { .. })));
}

#[test]
fn malformed_sweep_never_panics() {
    let dir = TempDir::new();
    let mut stream = id3v2_tag(30);
    stream.extend_from_slice(&xing_frame(FrameSpec::mpeg1(128), 5, 2000, 0));
    stream.extend_from_slice(&cbr_stream(Version::V1, 44_100, 128, 5, false));
    stream.extend_from_slice(&id3v1_tag());
    for cut in (0..=stream.len()).step_by(37) {
        let path = write_file(&dir, "sweep.mp3", &stream[..cut]);
        let _ = inspect(&path);
    }
    let mut state = 0x1234_5678_u32;
    for index in 0..40 {
        let length = 4 + (index * 13) % 512;
        let mut bytes = vec![0u8; length];
        for byte in &mut bytes {
            state ^= state << 13;
            state ^= state >> 17;
            state ^= state << 5;
            *byte = state as u8;
        }
        let path = write_file(&dir, "random.mp3", &bytes);
        let _ = inspect(&path);
    }
}
