mod support;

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
fn long_flags_cut_and_report_progress() {
    let fixture = Fixture::long("input.mp3");
    let out = fixture.output("cut.mp3");
    let output = fixture
        .command()
        .arg("--input")
        .arg(&fixture.input)
        .args(["--start", "0:30", "--end", "1:00", "--output"])
        .arg(&out)
        .output()
        .expect("run scut");
    let text = assert_ok(&output);
    assert!(text.contains("from 30s to 60s"), "{text}");
    assert!(
        text.contains(&format!("Success! Output saved to: {}", out.display())),
        "{text}"
    );
    let info = inspect(&out).expect("inspect output");
    assert!((info.duration_seconds - 30.0).abs() < 576.0 / 8000.0);
}

#[test]
fn invalid_times_and_ranges_exit_with_code_one() {
    let fixture = Fixture::long("input.mp3");
    for (start, end, message) in [
        ("", "1:00", "Time string cannot be empty"),
        ("2:00", "1:00", "must be less than"),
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
    let cases: &[(&[&str], &str)] = &[
        (&[], "--input"),
        (&["--nope"], "unexpected argument"),
        (
            &["-i", "a.mp3", "--input", "b.mp3"],
            "cannot be used multiple times",
        ),
    ];
    for (args, message) in cases {
        let output = fixture.command().args(*args).output().expect("run scut");
        assert_error(&output, 2, message);
    }
    let missing_value = fixture.command().arg("--input").output().expect("run scut");
    assert_error(&missing_value, 2, "value is required");
}

#[test]
fn input_errors_exit_with_code_one() {
    let fixture = Fixture::short("input.mp3");
    let output_path = fixture.output("cut.mp3");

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
