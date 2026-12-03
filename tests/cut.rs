mod support;

use std::fs;
use std::path::{Path, PathBuf};

use scut::{cut, inspect, Error};
use support::{cbr_stream, xing_frame, FrameSpec, TempDir, Version};

const FRAME_LEN: usize = 417;
const FRAME_SAMPLES: f64 = 1152.0;

fn fixture(dir: &TempDir, frames: usize) -> (PathBuf, Vec<u8>) {
    let bytes = cbr_stream(Version::V1, 44_100, 128, frames, false);
    let path = dir.path().join("input.mp3");
    fs::write(&path, &bytes).expect("write input");
    (path, bytes)
}

fn output(dir: &TempDir, name: &str) -> PathBuf {
    dir.path().join(name)
}

fn temporary_files(dir: &Path) -> Vec<PathBuf> {
    fs::read_dir(dir)
        .expect("read directory")
        .filter_map(|entry| entry.ok().map(|entry| entry.path()))
        .filter(|path| {
            path.file_name()
                .and_then(|name| name.to_str())
                .is_some_and(|name| name.contains(".scut-"))
        })
        .collect()
}

#[test]
fn cut_keeps_whole_frames_byte_for_byte() {
    let dir = TempDir::new();
    let (input, bytes) = fixture(&dir, 100);
    let out = output(&dir, "cut.mp3");
    let result = cut(&input, &out, 1, 2).expect("valid cut");
    assert_eq!(result.frame_count, 38);
    assert!((result.duration_seconds - 38.0 * FRAME_SAMPLES / 44_100.0).abs() < 1e-9);
    let actual = fs::read(&out).expect("read output");
    let expected = &bytes[39 * FRAME_LEN..77 * FRAME_LEN];
    assert_eq!(actual.len(), expected.len());
    assert_eq!(actual, expected);
}

#[test]
fn output_duration_differs_from_the_request_by_less_than_a_frame() {
    let dir = TempDir::new();
    let (input, _) = fixture(&dir, 200);
    let out = output(&dir, "cut.mp3");
    let result = cut(&input, &out, 1, 3).expect("valid cut");
    assert!((result.duration_seconds - 2.0).abs() < FRAME_SAMPLES / 44_100.0);
}

#[test]
fn repeated_cuts_are_byte_identical() {
    let dir = TempDir::new();
    let (input, _) = fixture(&dir, 100);
    let first = output(&dir, "first.mp3");
    let second = output(&dir, "second.mp3");
    cut(&input, &first, 0, 1).expect("first cut");
    cut(&input, &second, 0, 1).expect("second cut");
    assert_eq!(
        fs::read(&first).expect("read first"),
        fs::read(&second).expect("read second")
    );
}

#[test]
fn cutting_does_not_modify_the_input() {
    let dir = TempDir::new();
    let (input, before) = fixture(&dir, 50);
    cut(&input, &output(&dir, "cut.mp3"), 0, 1).expect("valid cut");
    assert_eq!(fs::read(&input).expect("read input"), before);
}

#[test]
fn zero_start_includes_the_first_frame() {
    let dir = TempDir::new();
    let (input, bytes) = fixture(&dir, 100);
    let out = output(&dir, "cut.mp3");
    let result = cut(&input, &out, 0, 1).expect("valid cut");
    assert_eq!(result.frame_count, 39);
    assert_eq!(
        fs::read(&out).expect("read output"),
        &bytes[..39 * FRAME_LEN]
    );
}

#[test]
fn ranges_outside_the_audio_are_rejected() {
    let dir = TempDir::new();
    let (input, _) = fixture(&dir, 10);
    let out = output(&dir, "cut.mp3");
    let beyond = cut(&input, &out, 0, 1).expect_err("end past duration");
    assert!(matches!(beyond, Error::InvalidRange(_)));
    assert!(beyond.to_string().contains("end (1s)"));
    assert!(beyond.to_string().contains("exceeds the audio duration"));
    assert!(beyond.to_string().contains("0.26s"));

    let late = cut(&input, &out, 5, 6).expect_err("start past duration");
    assert!(late.to_string().contains("start (5s)"));
    assert!(late.to_string().contains("at or beyond the audio duration"));
    assert!(late.to_string().contains("0.26s"));

    let reversed = cut(&input, &out, 2, 1).expect_err("reversed range");
    assert!(reversed.to_string().contains("must be less than"));

    assert!(!out.exists());
    assert!(temporary_files(dir.path()).is_empty());
}

#[test]
fn an_existing_output_is_replaced_only_by_a_successful_cut() {
    let dir = TempDir::new();
    let (input, bytes) = fixture(&dir, 100);
    let out = output(&dir, "cut.mp3");
    fs::write(&out, b"old output").expect("write old output");

    cut(&input, &out, 0, 1).expect("valid cut");
    assert_eq!(
        fs::read(&out).expect("read output"),
        &bytes[..39 * FRAME_LEN]
    );

    fs::write(&out, b"keep me").expect("restore output");
    let error = cut(&input, &out, 0, 100).expect_err("end past duration");
    assert!(matches!(error, Error::InvalidRange(_)));
    assert_eq!(fs::read(&out).expect("read output"), b"keep me");
    assert!(temporary_files(dir.path()).is_empty());
}

#[test]
fn output_that_resolves_to_the_input_is_rejected() {
    let dir = TempDir::new();
    let (input, before) = fixture(&dir, 20);

    let error = cut(&input, &input, 0, 1).expect_err("same path");
    assert!(matches!(error, Error::OutputConflict(_)));
    assert!(error.to_string().contains("resolves to the input"));
    assert_eq!(fs::read(&input).expect("read input"), before);

    let alias = dir.path().join("sub").join("..").join("input.mp3");
    fs::create_dir(dir.path().join("sub")).expect("create subdirectory");
    let error = cut(&input, &alias, 0, 1).expect_err("relative alias");
    assert!(matches!(error, Error::OutputConflict(_)));
    assert_eq!(fs::read(&input).expect("read input"), before);
}

#[cfg(unix)]
#[test]
fn symlink_aliases_are_rejected() {
    use std::os::unix::fs::symlink;

    let dir = TempDir::new();
    let (input, before) = fixture(&dir, 20);

    let link = dir.path().join("link.mp3");
    symlink(&input, &link).expect("create output symlink");
    let error = cut(&input, &link, 0, 1).expect_err("output symlink");
    assert!(matches!(error, Error::OutputConflict(_)));
    assert_eq!(fs::read(&input).expect("read input"), before);

    let input_link = dir.path().join("input-link.mp3");
    symlink(&input, &input_link).expect("create input symlink");
    let error = cut(&input_link, &input, 0, 1).expect_err("input symlink");
    assert!(matches!(error, Error::OutputConflict(_)));
    assert_eq!(fs::read(&input).expect("read input"), before);
}

#[test]
fn a_new_output_path_is_allowed() {
    let dir = TempDir::new();
    let (input, bytes) = fixture(&dir, 50);
    let out = output(&dir, "new.mp3");
    cut(&input, &out, 0, 1).expect("valid cut");
    assert_eq!(
        fs::read(&out).expect("read output"),
        &bytes[..39 * FRAME_LEN]
    );
    assert!(temporary_files(dir.path()).is_empty());
}

#[test]
fn a_commit_failure_leaves_no_temporary_file() {
    let dir = TempDir::new();
    let (input, _) = fixture(&dir, 50);
    let out = output(&dir, "folder.mp3");
    fs::create_dir(&out).expect("create output directory");

    let error = cut(&input, &out, 0, 1).expect_err("rename over directory fails");
    assert!(matches!(error, Error::Write { .. }));
    assert!(out.is_dir());
    assert!(temporary_files(dir.path()).is_empty());
}

#[test]
fn scan_handles_buffer_boundaries_and_a_trailing_metadata_frame() {
    let dir = TempDir::new();
    let spec = FrameSpec::mpeg1(128);
    let audio = cbr_stream(Version::V1, 44_100, 128, 200, false);
    let mut bytes = support::id3v2_tag(65_336 - 10);
    bytes.extend_from_slice(&xing_frame(spec, 200, 5000, 77));
    bytes.extend_from_slice(&audio);
    bytes.extend_from_slice(&xing_frame(spec, 1, 500, 0));
    let input = dir.path().join("boundary.mp3");
    fs::write(&input, &bytes).expect("write input");

    let info = inspect(&input).expect("index boundary stream");
    assert_eq!(info.frame_count, 201);
    assert!(info.has_vbr_header);

    let out = output(&dir, "boundary-cut.mp3");
    let result = cut(&input, &out, 1, 2).expect("cut boundary stream");
    assert_eq!(result.frame_count, 38);
    let expected = &audio[39 * FRAME_LEN..77 * FRAME_LEN];
    let actual = fs::read(&out).expect("read output");
    assert_eq!(&actual[actual.len() - expected.len()..], expected);
}

#[test]
fn empty_paths_are_errors() {
    let dir = TempDir::new();
    let (input, _) = fixture(&dir, 10);
    let out = output(&dir, "cut.mp3");
    assert!(matches!(
        cut(Path::new(""), &out, 0, 1),
        Err(Error::Read { .. })
    ));
    assert!(matches!(
        cut(&input, Path::new(""), 0, 1),
        Err(Error::Write { .. })
    ));
}

#[test]
fn missing_input_is_a_read_error() {
    let dir = TempDir::new();
    let missing = dir.path().join("missing.mp3");
    assert!(matches!(
        cut(&missing, &output(&dir, "cut.mp3"), 0, 1),
        Err(Error::Read { .. })
    ));
}
