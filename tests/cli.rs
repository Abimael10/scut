#![cfg(unix)]

use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use tempfile::TempDir;

const FAKE_FFMPEG: &str = r#"#!/bin/sh
[ "$1" = "-version" ] && exit 0
if [ -n "$SCUT_FAKE_FFMPEG_FAIL" ]; then
  printf '%s\n' "$SCUT_FAKE_FFMPEG_FAIL" >&2
  exit 3
fi
printf '%s\n' "$@" > "${SCUT_FAKE_FFMPEG_LOG:-/dev/null}"
"#;

struct Fake {
    dir: TempDir,
    bin: PathBuf,
    log: PathBuf,
}

impl Fake {
    fn new() -> Self {
        let dir = TempDir::new().unwrap();
        let bin = dir.path().join("bin");
        fs::create_dir(&bin).unwrap();
        let ffmpeg = bin.join("ffmpeg");
        fs::write(&ffmpeg, FAKE_FFMPEG).unwrap();
        fs::set_permissions(&ffmpeg, fs::Permissions::from_mode(0o755)).unwrap();
        let log = dir.path().join("args");
        Self { dir, bin, log }
    }

    fn path(&self) -> &Path {
        self.dir.path()
    }

    fn file(&self, name: &str) -> PathBuf {
        let path = self.path().join(name);
        fs::write(&path, b"placeholder").unwrap();
        path
    }

    fn command(&self) -> Command {
        let mut command = Command::new(env!("CARGO_BIN_EXE_scut"));
        command
            .env("PATH", &self.bin)
            .env("SCUT_FAKE_FFMPEG_LOG", &self.log)
            .env_remove("SCUT_FAKE_FFMPEG_FAIL");
        command
    }

    fn run(&self, args: &[&str]) -> Output {
        self.command().args(args).output().unwrap()
    }

    fn cut(&self, start: &str, end: &str) -> Output {
        let input = self.file("song.mp3");
        let output = self.path().join("out.mp3");
        let input = input.to_str().unwrap();
        let output = output.to_str().unwrap();
        self.command()
            .args(["-i", input, "-s", start, "-e", end, "-o", output])
            .output()
            .unwrap()
    }

    fn args(&self) -> Vec<String> {
        fs::read_to_string(&self.log)
            .unwrap_or_default()
            .lines()
            .map(str::to_string)
            .collect()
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
fn help_and_version() {
    let fake = Fake::new();
    for flag in ["--help", "-h"] {
        let output = fake.run(&[flag]);
        assert_ok(&output);
        assert!(stdout(&output).contains("Usage:"));
    }
    for flag in ["--version", "-V"] {
        let output = fake.run(&[flag]);
        assert_ok(&output);
        assert!(stdout(&output).contains("scut 0.1.0"));
    }
}

#[test]
fn flags_and_exact_command() {
    let fake = Fake::new();
    let input = fake.file("input.mp3");
    let output = fake.path().join("out.mp3");
    let input = input.to_str().unwrap();
    let output = output.to_str().unwrap();

    let long = fake.run(&[
        "--input", input, "--start", "0:30", "--end", "1:00", "--output", output,
    ]);
    let text = assert_ok(&long);
    assert!(text.contains(&format!("Cutting '{input}' from 30s to 60s...")));
    assert!(text.contains(&format!("Success! Output saved to: {output}")));
    let expected = [
        "-y", "-i", input, "-ss", "30", "-to", "60", "-c", "copy", output,
    ];
    let expected: Vec<String> = expected.iter().map(|s| s.to_string()).collect();
    assert_eq!(fake.args(), expected);

    let short = fake.run(&["-i", input, "-s", "30", "-e", "60", "-o", output]);
    assert!(assert_ok(&short).contains("from 30s to 60s"));
    assert_eq!(fake.args()[0], "-y");
    assert_eq!(fake.args()[4], "30");
    assert_eq!(fake.args()[6], "60");

    for (start, end, want_start, want_end) in [
        ("00:30", "01:00", 30, 60),
        ("0", "60", 0, 60),
        (" 0:30 ", " 1:00 ", 30, 60),
    ] {
        let text = assert_ok(&fake.cut(start, end));
        assert!(
            text.contains(&format!("from {want_start}s to {want_end}s")),
            "{text}"
        );
    }
}

#[test]
fn invalid_times_and_ranges() {
    let fake = Fake::new();
    for (start, end, message) in [
        ("", "1:00", "Time string cannot be empty"),
        ("1:2:3", "2:00", "Expected format 'MM:SS' or 'SS'"),
        ("abc", "1:00", "Invalid seconds value: 'abc'"),
        ("1:abc", "2:00", "Invalid seconds value: 'abc'"),
        ("abc:30", "2:00", "Invalid minutes value: 'abc'"),
        ("1:60", "10:00", "Seconds must be 0-59, got 60"),
        ("5:99", "10:00", "Seconds must be 0-59, got 99"),
        ("1:00", "1:00", "Invalid time range: start (60s)"),
        ("2:00", "1:00", "Invalid time range: start (120s)"),
    ] {
        assert_error(&fake.cut(start, end), 1, message);
    }
}

#[test]
fn missing_and_unknown_arguments() {
    let fake = Fake::new();
    let cases: &[(&[&str], &str)] = &[
        (&[], "--input"),
        (&["--input", "song.mp3", "--start", "1:00"], "--end"),
        (&["--input", "song.mp3", "--end", "2:00"], "--start"),
        (&["--start", "1:00", "--end", "2:00"], "--input"),
    ];
    for (args, missing) in cases {
        let text = assert_error(&fake.run(args), 2, "error:");
        assert!(text.contains(missing), "missing {missing:?} in {text}");
    }
    assert_error(&fake.run(&["--nope"]), 2, "unexpected argument");
}

#[test]
fn input_validation() {
    let fake = Fake::new();
    let missing = fake.path().join("missing.mp3");
    assert_error(
        &fake.run(&["-i", missing.to_str().unwrap(), "-s", "0", "-e", "1"]),
        1,
        &format!("File not found: {}", missing.display()),
    );

    let directory = fake.path().join("folder.mp3");
    fs::create_dir(&directory).unwrap();
    let text = assert_error(
        &fake.run(&["-i", directory.to_str().unwrap(), "-s", "0", "-e", "1"]),
        1,
        "is a directory, not a file",
    );
    assert!(text.contains("Example:"));
}

#[test]
fn ffmpeg_errors() {
    let fake = Fake::new();
    let input = fake.file("input.mp3");
    let output = fake.path().join("out.mp3");
    let input = input.to_str().unwrap();
    let output = output.to_str().unwrap();
    let failed = fake
        .command()
        .env("SCUT_FAKE_FFMPEG_FAIL", "encoder exploded")
        .args(["-i", input, "-s", "0", "-e", "1", "-o", output])
        .output()
        .unwrap();
    let text = assert_error(&failed, 1, "Audio processing failed: ffmpeg failed:");
    assert!(text.contains("encoder exploded"));

    let empty = fake.path().join("empty");
    fs::create_dir(&empty).unwrap();
    let missing = fake.path().join("missing.mp3");
    let no_ffmpeg = Command::new(env!("CARGO_BIN_EXE_scut"))
        .env("PATH", &empty)
        .args(["-i", missing.to_str().unwrap(), "-s", "0", "-e", "1"])
        .output()
        .unwrap();
    let text = assert_error(&no_ffmpeg, 1, "ffmpeg not found. Install it:");
    assert!(text.contains("apt install ffmpeg"));
    assert!(!text.contains("File not found"));
}

#[test]
fn default_output_name() {
    let fake = Fake::new();
    let input = fake.file("long_recording.mp3");
    let output = fake
        .command()
        .current_dir(fake.path())
        .args(["-i", input.to_str().unwrap(), "-s", "1", "-e", "2"])
        .output()
        .unwrap();
    let text = assert_ok(&output);
    let args = fake.args();
    let name = args.last().unwrap();
    assert!(
        name.starts_with("long_recording_cut_") && name.ends_with(".mp3"),
        "{name}"
    );
    let stamp = &name["long_recording_cut_".len()..name.len() - 4];
    assert_eq!(stamp.len(), 15, "{name}");
    assert_eq!(&stamp[8..9], "_", "{name}");
    assert!(stamp[..8].chars().all(|c| c.is_ascii_digit()), "{name}");
    assert!(stamp[9..].chars().all(|c| c.is_ascii_digit()), "{name}");
    assert!(text.contains(&format!("Success! Output saved to: {name}")));
}

#[test]
fn real_ffmpeg_cut() {
    if std::env::var_os("SCUT_REAL_FFMPEG").is_none() {
        eprintln!("skipping real ffmpeg test; set SCUT_REAL_FFMPEG=1 to run it");
        return;
    }
    let have = |name: &str| {
        Command::new(name)
            .arg("-version")
            .output()
            .is_ok_and(|output| output.status.success())
    };
    if !have("ffmpeg") || !have("ffprobe") {
        eprintln!("skipping real ffmpeg test; ffmpeg or ffprobe is not installed");
        return;
    }

    let dir = TempDir::new().unwrap();
    let input = dir.path().join("tone.mp3");
    let output = dir.path().join("cut.mp3");
    let tone = Command::new("ffmpeg")
        .args([
            "-f",
            "lavfi",
            "-i",
            "sine=frequency=440:duration=3",
            "-c:a",
            "libmp3lame",
        ])
        .arg(&input)
        .status();
    if !matches!(tone, Ok(status) if status.success()) {
        eprintln!("skipping real ffmpeg test; could not encode an MP3");
        return;
    }

    let input = input.to_str().unwrap();
    let output_path = output.to_str().unwrap();
    let cut = Command::new(env!("CARGO_BIN_EXE_scut"))
        .args(["-i", input, "-s", "1", "-e", "2", "-o", output_path])
        .output()
        .unwrap();
    assert_ok(&cut);

    let probe = Command::new("ffprobe")
        .args([
            "-show_entries",
            "format=duration",
            "-of",
            "default=nw=1:nk=1",
        ])
        .arg(&output)
        .output()
        .unwrap();
    let duration: f64 = stdout(&probe).trim().parse().unwrap();
    let frame = 1152.0 / 44100.0;
    assert!((duration - 1.0).abs() <= frame + 0.005, "{duration}");
}
