mod support;

use std::fs;

use scut::{cut, inspect, Error};
use support::{
    cbr_stream, id3v1_tag, id3v2_tag_with_footer, info_frame, vbri_frame, xing_frame, FrameSpec,
    TempDir, Version,
};

const FRAME_LEN: usize = 417;
const FRAME_SAMPLES: f64 = 1152.0;

fn u32_at(bytes: &[u8], offset: usize) -> u32 {
    u32::from_be_bytes(bytes[offset..offset + 4].try_into().expect("four bytes"))
}

#[test]
fn id3_tags_are_copied_byte_for_byte() {
    let dir = TempDir::new();
    let audio = cbr_stream(Version::V1, 44_100, 128, 100, false);
    let tag = id3v2_tag_with_footer(20_000);
    let trailer = id3v1_tag();
    let mut input = tag.clone();
    input.extend_from_slice(&audio);
    input.extend_from_slice(&trailer);
    let input_path = dir.path().join("input.mp3");
    fs::write(&input_path, &input).expect("write input");

    let out = dir.path().join("cut.mp3");
    let result = cut(&input_path, &out, 1, 2).expect("valid cut");
    assert_eq!(result.frame_count, 38);
    let bytes = fs::read(&out).expect("read output");
    assert_eq!(&bytes[..tag.len()], &tag[..]);
    assert_eq!(&bytes[bytes.len() - trailer.len()..], &trailer[..]);
    assert_eq!(
        &bytes[tag.len()..bytes.len() - trailer.len()],
        &audio[39 * FRAME_LEN..77 * FRAME_LEN]
    );
    let info = inspect(&out).expect("inspect output");
    assert_eq!(info.frame_count, 38);
    assert!((info.duration_seconds - 38.0 * FRAME_SAMPLES / 44_100.0).abs() < 1e-9);
}

#[test]
fn files_without_tags_get_no_tags() {
    let dir = TempDir::new();
    let input = cbr_stream(Version::V1, 44_100, 128, 100, false);
    let input_path = dir.path().join("input.mp3");
    fs::write(&input_path, &input).expect("write input");
    let out = dir.path().join("cut.mp3");
    cut(&input_path, &out, 0, 1).expect("valid cut");
    let bytes = fs::read(&out).expect("read output");
    assert_eq!(bytes, input[..39 * FRAME_LEN]);
    assert!(!inspect(&out).expect("inspect output").has_vbr_header);
}

#[test]
fn xing_and_info_headers_are_rewritten_for_the_output() {
    let dir = TempDir::new();
    let spec = FrameSpec::mpeg1(128);
    let audio = cbr_stream(Version::V1, 44_100, 128, 100, false);
    for (name, metadata, magic) in [
        ("xing", xing_frame(spec, 100, 50_000, 77), b"Xing"),
        ("info", info_frame(spec, 100, 50_000, 77), b"Info"),
    ] {
        let mut input = metadata;
        input.extend_from_slice(&audio);
        let input_path = dir.path().join(format!("{name}.mp3"));
        fs::write(&input_path, &input).expect("write input");
        let out = dir.path().join(format!("{name}-cut.mp3"));
        let result = cut(&input_path, &out, 1, 2).expect("valid cut");
        assert_eq!(result.frame_count, 38);

        let bytes = fs::read(&out).expect("read output");
        assert_eq!(&bytes[36..40], magic);
        assert_eq!(u32_at(&bytes, 40), 0x000F);
        assert_eq!(u32_at(&bytes, 44), 38);
        assert_eq!(u32_at(&bytes, 48), bytes.len() as u32);
        assert_eq!(u32_at(&bytes, 152), 77);
        assert_eq!(bytes[52], 0);
        assert!(bytes[151] > 0);
        assert_eq!(&bytes[FRAME_LEN..], &audio[39 * FRAME_LEN..77 * FRAME_LEN]);

        let info = inspect(&out).expect("inspect output");
        assert!(info.has_vbr_header);
        assert_eq!(info.frame_count, 38);
        assert!((info.duration_seconds - 38.0 * FRAME_SAMPLES / 44_100.0).abs() < 1e-9);
    }
}

#[test]
fn xing_output_can_be_cut_again() {
    let dir = TempDir::new();
    let spec = FrameSpec::mpeg1(128);
    let audio = cbr_stream(Version::V1, 44_100, 128, 200, false);
    let mut input = xing_frame(spec, 200, 90_000, 0);
    input.extend_from_slice(&audio);
    let original = dir.path().join("original.mp3");
    fs::write(&original, &input).expect("write input");
    let middle = dir.path().join("middle.mp3");
    cut(&original, &middle, 1, 3).expect("first cut");
    let again = dir.path().join("again.mp3");
    let result = cut(&middle, &again, 0, 1).expect("second cut");
    assert_eq!(result.frame_count, 39);
    assert!(result.duration_seconds < 1.0 + FRAME_SAMPLES / 44_100.0);
    assert!(inspect(&again).expect("inspect output").has_vbr_header);
}

#[test]
fn vbri_input_is_rejected_before_any_output() {
    let dir = TempDir::new();
    let mut input = vbri_frame(FrameSpec::mpeg1(128));
    input.extend_from_slice(&cbr_stream(Version::V1, 44_100, 128, 20, false));
    let input_path = dir.path().join("vbri.mp3");
    fs::write(&input_path, &input).expect("write input");
    let out = dir.path().join("cut.mp3");
    let error = cut(&input_path, &out, 0, 1).expect_err("VBRI must fail");
    assert!(matches!(error, Error::UnsupportedVbr(_)));
    assert!(!out.exists());
}
