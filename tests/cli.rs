mod support;

use std::ffi::OsString;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use scut::inspect;
use support::{cbr_stream, vbri_frame, FrameSpec, TempDir, Version};

const LONG_FRAMES: usize = 1000;

struct Fixture {
    dir: TempDir,
    input: PathBuf,
}

impl Fixture {
    fn new(stem: &str, version: Version, rate: u32, bitrate: u32, frames: usize) -> Self {
        let dir = TempDir::new();
        let input = dir.path().join(stem);
        fs::write(&input, cbr_stream(version, rate, bitrate, frames, false)).expect("write input");
        Self { dir, input }
    }

    fn long(stem: &str) -> Self {
        Self::new(stem, Version::V25, 8_000, 8, LONG_FRAMES)
    }

    fn short(stem: &str) -> Self {
        Self::new(stem, Version::V1, 44_100, 128, 100)
    }

    fn dir(&self) -> &Path {
        self.dir.path()
    }

    fn output(&self, name: &str) -> PathBuf {
        self.dir.path().join(name)
    }

    fn command(&self) -> Command {
        Command::new(env!("CARGO_BIN_EXE_scut"))
    }

    fn cut(&self, start: &str, end: &str) -> Output {
        self.command()
            .arg("-i")
            .arg(&self.input)
            .args(["-s", start, "-e", end])
            .arg("-o")
            .arg(self.output("out.mp3"))
            .output()
            .expect("run scut")
    }
}

fn stdout(output: &Output) -> String {
    String::from_utf8_lossy(&output.stdout).into_owned()
}

fn stderr(output: &Output) -> String {
    String::from_utf8_lossy(&output.stderr).into_owned()
}

fn assert_ok(output: &Output) -> String {
    assert_eq!(output.status.code(), Some(0), "stderr: {}", stderr(output));
    stdout(output)
}

fn assert_error(output: &Output, code: i32, expected: &str) -> String {
    assert_eq!(
        output.status.code(),
        Some(code),
        "stderr: {}",
        stderr(output)
    );
    let text = stderr(output);
    assert!(text.contains(expected), "missing {expected:?} in {text}");
    text
}

#[test]
fn help_and_version_work_with_an_empty_path() {
    for flag in ["--help", "-h"] {
        let output = Command::new(env!("CARGO_BIN_EXE_scut"))
            .env("PATH", "")
            .arg(flag)
            .output()
            .expect("run scut");
        assert_ok(&output);
        assert!(stdout(&output).contains("Usage:"));
    }
    for flag in ["--version", "-V"] {
        let output = Command::new(env!("CARGO_BIN_EXE_scut"))
            .env("PATH", "")
            .arg(flag)
            .output()
            .expect("run scut");
        assert_ok(&output);
        assert!(stdout(&output).contains("scut 0.1.0"));
    }
}

#[test]
fn native_cut_works_with_an_empty_path() {
    let fixture = Fixture::short("empty_path.mp3");
    let output = fixture
        .command()
        .env("PATH", "")
        .arg("-i")
        .arg(&fixture.input)
        .args(["-s", "0", "-e", "1", "-o"])
        .arg(fixture.output("cut.mp3"))
        .output()
        .expect("run scut");
    let text = assert_ok(&output);
    assert!(text.contains("Success! Output saved to:"));
    let info = inspect(&fixture.output("cut.mp3")).expect("inspect output");
    assert_eq!(info.frame_count, 39);
}

#[test]
fn long_short_equals_and_attached_flags_agree() {
    let fixture = Fixture::long("input.mp3");
    let input = fixture.input.to_str().expect("utf-8 path");
    let first = fixture.output("first.mp3");
    let second = fixture.output("second.mp3");
    let third = fixture.output("third.mp3");
    let fourth = fixture.output("fourth.mp3");

    let long = fixture
        .command()
        .args([
            "--input", input, "--start", "0:30", "--end", "1:00", "--output",
        ])
        .arg(&first)
        .output()
        .expect("run scut");
    let text = assert_ok(&long);
    assert!(text.contains(&format!("Cutting '{input}' from 30s to 60s...")));
    assert!(text.contains(&format!("Success! Output saved to: {}", first.display())));

    let short = fixture
        .command()
        .args(["-i", input, "-s", "0:30", "-e", "1:00", "-o"])
        .arg(&second)
        .output()
        .expect("run scut");
    assert_ok(&short);

    let equals = fixture
        .command()
        .arg(format!("--input={input}"))
        .args(["--start=0:30", "--end=1:00"])
        .arg(format!("--output={}", third.display()))
        .output()
        .expect("run scut");
    assert_ok(&equals);

    let mut attached_input = OsString::from("-i");
    attached_input.push(&fixture.input);
    let attached = fixture
        .command()
        .arg(attached_input)
        .args(["-s0:30", "-e1:00", "-o"])
        .arg(&fourth)
        .output()
        .expect("run scut");
    assert_ok(&attached);

    let expected = fs::read(&first).expect("read first");
    for path in [&second, &third, &fourth] {
        assert_eq!(fs::read(path).expect("read output"), expected);
    }
}

#[test]
fn time_formats_and_space_trimming_are_supported() {
    let fixture = Fixture::long("input.mp3");
    for (start, end, expected_start) in [
        ("0:30", "1:00", 30),
        ("00:30", "01:00", 30),
        ("0", "60", 0),
        (" 0:30 ", " 1:00 ", 30),
    ] {
        let output = fixture.cut(start, end);
        let text = assert_ok(&output);
        assert!(
            text.contains(&format!("from {expected_start}s to 60s")),
            "{text}"
        );
    }
}

#[test]
fn invalid_times_and_ranges_exit_with_code_one() {
    let fixture = Fixture::long("input.mp3");
    for (start, end, message) in [
        ("", "1:00", "Time string cannot be empty"),
        ("1:2:3", "2:00", "Expected format 'MM:SS' or 'SS'"),
        ("abc", "1:00", "Invalid seconds value: 'abc'"),
        ("1:abc", "2:00", "Invalid seconds value: 'abc'"),
        ("abc:30", "2:00", "Invalid minutes value: 'abc'"),
        ("1:60", "10:00", "Seconds must be 0-59, got 60"),
        ("5:99", "10:00", "Seconds must be 0-59, got 99"),
        ("4294967295:1", "10:00", "Time value is too large"),
        ("1:00", "1:00", "Invalid time range: start (60s)"),
        ("2:00", "1:00", "Invalid time range: start (120s)"),
        ("2:00", "3:00", "at or beyond the audio duration"),
        ("0:00", "100", "exceeds the audio duration"),
    ] {
        let output = fixture.cut(start, end);
        assert_error(&output, 1, message);
    }
}

#[test]
fn usage_errors_exit_with_code_two() {
    let fixture = Fixture::long("input.mp3");
    let input = fixture.input.to_str().expect("utf-8 path");
    let cases: &[(&[&str], &str)] = &[
        (&[], "--input"),
        (&["--input", "song.mp3", "--start", "1:00"], "--end"),
        (&["--input", "song.mp3", "--end", "2:00"], "--start"),
        (&["--start", "1:00", "--end", "2:00"], "--input"),
    ];
    for (args, missing) in cases {
        let output = fixture.command().args(*args).output().expect("run scut");
        let text = assert_error(&output, 2, "error:");
        assert!(text.contains(missing), "missing {missing:?} in {text}");
    }
    let unknown = fixture.command().arg("--nope").output().expect("run scut");
    assert_error(&unknown, 2, "unexpected argument");

    let duplicate = fixture
        .command()
        .args(["-i", input, "--input", input, "-s", "0", "-e", "1"])
        .output()
        .expect("run scut");
    assert_error(&duplicate, 2, "cannot be used multiple times");

    let missing_value = fixture.command().arg("--input").output().expect("run scut");
    assert_error(&missing_value, 2, "value is required");

    let positional = fixture.command().arg("extra").output().expect("run scut");
    assert_error(&positional, 2, "unexpected argument");
}

#[test]
fn input_validation_keeps_the_existing_messages() {
    let fixture = Fixture::long("input.mp3");
    let missing = fixture.dir().join("missing.mp3");
    let output = fixture
        .command()
        .arg("-i")
        .arg(&missing)
        .args(["-s", "0", "-e", "1"])
        .output()
        .expect("run scut");
    assert_error(
        &output,
        1,
        &format!("File not found: {}", missing.display()),
    );

    let directory = fixture.dir().join("folder.mp3");
    fs::create_dir(&directory).expect("create directory");
    let output = fixture
        .command()
        .arg("-i")
        .arg(&directory)
        .args(["-s", "0", "-e", "1"])
        .output()
        .expect("run scut");
    let text = assert_error(&output, 1, "is a directory, not a file");
    assert!(text.contains("Example:"));
}

#[test]
fn unsupported_and_malformed_inputs_are_reported() {
    let fixture = Fixture::short("input.mp3");
    let output_path = fixture.output("cut.mp3");

    let text_file = fixture.dir().join("notes.txt");
    fs::write(&text_file, b"this is not an mp3").expect("write text");
    let output = fixture
        .command()
        .arg("-i")
        .arg(&text_file)
        .args(["-s", "0", "-e", "1", "-o"])
        .arg(&output_path)
        .output()
        .expect("run scut");
    assert_error(&output, 1, "Invalid MP3");

    let layer2 = fixture.dir().join("layer2.mp3");
    let mut bytes = vec![0xFF, 0xFD, 0x90, 0x00];
    bytes.extend(std::iter::repeat_n(0u8, 500));
    fs::write(&layer2, bytes).expect("write layer2");
    let output = fixture
        .command()
        .arg("-i")
        .arg(&layer2)
        .args(["-s", "0", "-e", "1", "-o"])
        .arg(&output_path)
        .output()
        .expect("run scut");
    assert_error(&output, 1, "Unsupported format");

    let vbri = fixture.dir().join("vbri.mp3");
    let mut bytes = vbri_frame(FrameSpec::mpeg1(128));
    bytes.extend_from_slice(&cbr_stream(Version::V1, 44_100, 128, 100, false));
    fs::write(&vbri, bytes).expect("write vbri");
    let output = fixture
        .command()
        .arg("-i")
        .arg(&vbri)
        .args(["-s", "0", "-e", "1", "-o"])
        .arg(&output_path)
        .output()
        .expect("run scut");
    assert_error(&output, 1, "Unsupported VBR");

    let truncated = fixture.dir().join("truncated.mp3");
    let bytes = cbr_stream(Version::V1, 44_100, 128, 10, false);
    fs::write(&truncated, &bytes[..bytes.len() - 10]).expect("write truncated");
    let output = fixture
        .command()
        .arg("-i")
        .arg(&truncated)
        .args(["-s", "0", "-e", "1", "-o"])
        .arg(&output_path)
        .output()
        .expect("run scut");
    assert_error(&output, 1, "Invalid MP3");
    assert!(!output_path.exists());
}

#[test]
fn default_output_name_is_utc_shaped_and_written_in_the_current_directory() {
    let fixture = Fixture::long("long_recording.mp3");
    let output = fixture
        .command()
        .current_dir(fixture.dir())
        .args(["-i", "long_recording.mp3", "-s", "0", "-e", "1"])
        .output()
        .expect("run scut");
    let text = assert_ok(&output);
    let entries: Vec<PathBuf> = fs::read_dir(fixture.dir())
        .expect("read directory")
        .filter_map(|entry| entry.ok().map(|entry| entry.path()))
        .collect();
    let generated: Vec<&PathBuf> = entries
        .iter()
        .filter(|path| {
            path.file_name()
                .and_then(|name| name.to_str())
                .is_some_and(|name| name.starts_with("long_recording_cut_"))
        })
        .collect();
    assert_eq!(generated.len(), 1, "{entries:?}");
    let name = generated[0]
        .file_name()
        .and_then(|name| name.to_str())
        .expect("name");
    assert!(name.ends_with(".mp3"), "{name}");
    let stamp = &name["long_recording_cut_".len()..name.len() - 4];
    assert_eq!(stamp.len(), 15, "{name}");
    assert_eq!(&stamp[8..9], "_", "{name}");
    assert!(stamp[..8].chars().all(|c| c.is_ascii_digit()), "{name}");
    assert!(stamp[9..].chars().all(|c| c.is_ascii_digit()), "{name}");
    assert!(text.contains(&format!("Success! Output saved to: {name}")));
    assert!(inspect(generated[0]).is_ok());
}

#[test]
fn output_aliasing_the_input_is_rejected() {
    let fixture = Fixture::short("input.mp3");
    let before = fs::read(&fixture.input).expect("read input");
    let output = fixture
        .command()
        .arg("-i")
        .arg(&fixture.input)
        .args(["-s", "0", "-e", "1", "-o"])
        .arg(&fixture.input)
        .output()
        .expect("run scut");
    let text = assert_error(&output, 1, "resolves to the input");
    assert!(text.contains("choose a different output path"));
    assert_eq!(fs::read(&fixture.input).expect("read input"), before);
}

#[test]
fn output_write_errors_are_reported() {
    let fixture = Fixture::short("input.mp3");
    let directory = fixture.output("folder.mp3");
    fs::create_dir(&directory).expect("create output directory");
    let output = fixture
        .command()
        .arg("-i")
        .arg(&fixture.input)
        .args(["-s", "0", "-e", "1", "-o"])
        .arg(&directory)
        .output()
        .expect("run scut");
    assert_error(&output, 1, "Failed to write");
    assert!(directory.is_dir());
}
