mod support;

use std::fs;
use std::path::PathBuf;

use scut::{inspect, Error};
use support::{
    cbr_stream, id3v1_tag, id3v2_tag, info_frame, stream_with_tags, vbr_stream, vbri_frame,
    xing_frame, FrameSpec, TempDir, Version,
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
fn cbr_duration_comes_from_frames() {
    let dir = TempDir::new();
    let audio = cbr_stream(Version::V1, 44_100, 128, 100, false);
    let path = write_file(&dir, "cbr.mp3", &audio);
    let info = inspect(&path).expect("valid CBR stream");
    assert_eq!(info.frame_count, 100);
    assert_eq!(info.sample_rate, 44_100);
    assert!(!info.has_vbr_header);
    close(info.duration_seconds, 100.0 * 1152.0 / 44_100.0);
}

#[test]
fn vbr_duration_sums_frame_samples() {
    let dir = TempDir::new();
    let audio = vbr_stream(Version::V1, 44_100, &[128, 192, 320, 128, 96], false);
    let path = write_file(&dir, "vbr.mp3", &audio);
    let info = inspect(&path).expect("valid VBR stream");
    assert_eq!(info.frame_count, 5);
    assert_eq!(info.sample_rate, 44_100);
    close(info.duration_seconds, 5.0 * 1152.0 / 44_100.0);
}

#[test]
fn id3_tags_are_skipped() {
    let dir = TempDir::new();
    let audio = cbr_stream(Version::V1, 44_100, 192, 20, false);
    let id3v2 = id3v2_tag(500);
    let id3v1 = id3v1_tag();
    let bytes = stream_with_tags(&audio, Some(&id3v2), Some(&id3v1));
    let path = write_file(&dir, "tagged.mp3", &bytes);
    let info = inspect(&path).expect("tagged stream");
    assert_eq!(info.frame_count, 20);
    close(info.duration_seconds, 20.0 * 1152.0 / 44_100.0);
}

#[test]
fn xing_and_info_frames_are_not_audible() {
    let dir = TempDir::new();
    let spec = FrameSpec::mpeg1(128);
    let audio = cbr_stream(Version::V1, 44_100, 128, 10, false);
    for (name, header, magic) in [
        ("xing.mp3", xing_frame(spec, 10, 5000, 77), b"Xing"),
        ("info.mp3", info_frame(spec, 10, 5000, 77), b"Info"),
    ] {
        let mut bytes = header;
        bytes.extend_from_slice(&audio);
        let path = write_file(&dir, name, &bytes);
        let info = inspect(&path).expect("stream with a VBR header");
        assert_eq!(info.frame_count, 10, "{name}");
        assert!(info.has_vbr_header, "{name}");
        close(info.duration_seconds, 10.0 * 1152.0 / 44_100.0);
        assert_eq!(&bytes[36..40], magic);
    }
}

#[test]
fn mpeg2_and_mpeg25_sample_counts_are_used() {
    let dir = TempDir::new();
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
fn leading_padding_between_tag_and_audio_is_tolerated() {
    let dir = TempDir::new();
    let mut bytes = id3v2_tag(100);
    bytes.extend(std::iter::repeat_n(0u8, 300));
    bytes.extend_from_slice(&cbr_stream(Version::V1, 44_100, 128, 5, false));
    let path = write_file(&dir, "padded.mp3", &bytes);
    let info = inspect(&path).expect("padded stream");
    assert_eq!(info.frame_count, 5);
}

#[test]
fn vbri_headers_are_rejected() {
    let dir = TempDir::new();
    let mut bytes = vbri_frame(FrameSpec::mpeg1(128));
    bytes.extend_from_slice(&cbr_stream(Version::V1, 44_100, 128, 5, false));
    let path = write_file(&dir, "vbri.mp3", &bytes);
    assert!(matches!(inspect(&path), Err(Error::UnsupportedVbr(_))));
}

#[test]
fn malformed_streams_are_rejected() {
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
}

#[test]
fn unsupported_audio_is_named_in_the_error() {
    let dir = TempDir::new();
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

#[test]
fn missing_input_reports_a_read_error() {
    let dir = TempDir::new();
    let path = dir.path().join("missing.mp3");
    assert!(matches!(inspect(&path), Err(Error::Read { .. })));
}
