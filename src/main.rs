use clap::Parser;
use std::fmt;
use std::path::Path;
use std::process::{self, Command};

#[derive(Debug)]
enum ScutError {
    InvalidTimeFormat(String),
    InvalidTimeRange { start: u32, end: u32 },
    FileNotFound(String),
    InvalidInput(String),
    AudioProcessingFailed(String),
}

impl fmt::Display for ScutError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ScutError::InvalidTimeFormat(msg) => {
                write!(f, "Invalid time format: {}", msg)
            }
            ScutError::InvalidTimeRange { start, end } => {
                write!(
                    f,
                    "Invalid time range: start ({}s) must be less than end ({}s)",
                    start, end
                )
            }
            ScutError::FileNotFound(path) => {
                write!(f, "File not found: {}", path)
            }
            ScutError::InvalidInput(msg) => {
                write!(f, "{}", msg)
            }
            ScutError::AudioProcessingFailed(msg) => {
                write!(f, "Audio processing failed: {}", msg)
            }
        }
    }
}

impl std::error::Error for ScutError {}

type Result<T> = std::result::Result<T, ScutError>;

/// A fast, precise MP3 cutting tool for low-end hardware
///
/// scut cuts MP3 files with frame-accurate precision using minimal resources.
/// It leverages ffmpeg for audio processing without loading files into memory.
#[derive(Parser, Debug)]
#[command(name = "scut")]
#[command(author = "scut contributors")]
#[command(version = "0.1.0")]
#[command(about = "Cut MP3 files precisely and efficiently", long_about = None)]
struct Args {
    /// Input MP3 file path
    #[arg(short, long, value_name = "FILE")]
    input: String,

    /// Start time in MM:SS or SS format (e.g., "1:23" or "83")
    #[arg(short, long)]
    start: String,

    /// End time in MM:SS or SS format (e.g., "5:45" or "345")
    #[arg(short, long)]
    end: String,

    /// Output file path (optional, defaults to timestamped name)
    #[arg(short, long, value_name = "FILE")]
    output: Option<String>,
}

fn parse_time(time_str: &str) -> Result<u32> {
    let time_str = time_str.trim();

    if time_str.is_empty() {
        return Err(ScutError::InvalidTimeFormat(
            "Time string cannot be empty".to_string(),
        ));
    }

    let parts: Vec<&str> = time_str.split(':').collect();

    match parts.len() {
        1 => parts[0].parse::<u32>().map_err(|_| {
            ScutError::InvalidTimeFormat(format!("Invalid seconds value: '{}'", parts[0]))
        }),
        2 => {
            let minutes = parts[0].parse::<u32>().map_err(|_| {
                ScutError::InvalidTimeFormat(format!("Invalid minutes value: '{}'", parts[0]))
            })?;

            let seconds = parts[1].parse::<u32>().map_err(|_| {
                ScutError::InvalidTimeFormat(format!("Invalid seconds value: '{}'", parts[1]))
            })?;

            if seconds >= 60 {
                return Err(ScutError::InvalidTimeFormat(format!(
                    "Seconds must be 0-59, got {}",
                    seconds
                )));
            }

            Ok(minutes * 60 + seconds)
        }
        _ => Err(ScutError::InvalidTimeFormat(format!(
            "Expected format 'MM:SS' or 'SS', got '{}'",
            time_str
        ))),
    }
}

fn validate_time_range(start_seconds: u32, end_seconds: u32) -> Result<()> {
    if start_seconds >= end_seconds {
        return Err(ScutError::InvalidTimeRange {
            start: start_seconds,
            end: end_seconds,
        });
    }
    Ok(())
}

fn validate_input_file(path: &str) -> Result<()> {
    let path_obj = Path::new(path);

    if !path_obj.exists() {
        return Err(ScutError::FileNotFound(path.to_string()));
    }

    if path_obj.is_dir() {
        return Err(ScutError::InvalidInput(format!(
            "'{}' is a directory, not a file. Please specify the path to an MP3 file.\nExample: {}/your_audio.mp3",
            path, path
        )));
    }

    Ok(())
}

fn generate_output_path(custom_output: Option<&str>, input_path: &str) -> String {
    match custom_output {
        Some(path) => path.to_string(),
        None => {
            let timestamp = chrono::Local::now().format("%Y%m%d_%H%M%S");
            let input_stem = Path::new(input_path)
                .file_stem()
                .and_then(|s| s.to_str())
                .unwrap_or("audio");

            format!("{}_cut_{}.mp3", input_stem, timestamp)
        }
    }
}

fn check_ffmpeg() -> Result<()> {
    match Command::new("ffmpeg").arg("-version").output() {
        Ok(output) if output.status.success() => Ok(()),
        _ => Err(ScutError::AudioProcessingFailed(
            "ffmpeg not found. Install it:\n\
             Ubuntu/Debian: sudo apt install ffmpeg\n\
             macOS: brew install ffmpeg\n\
             Arch: sudo pacman -S ffmpeg\n\
             Or download from: https://ffmpeg.org/download.html"
                .to_string(),
        )),
    }
}

/// Cuts an audio file with ffmpeg's stream copy mode.
///
/// `-ss` and `-to` follow `-i` so they use absolute timestamps.
fn cut(input: &str, output: &str, start_seconds: u32, end_seconds: u32) -> Result<()> {
    let result = Command::new("ffmpeg")
        .arg("-y")
        .arg("-i")
        .arg(input)
        .arg("-ss")
        .arg(start_seconds.to_string())
        .arg("-to")
        .arg(end_seconds.to_string())
        .arg("-c")
        .arg("copy")
        .arg(output)
        .output()
        .map_err(|e| {
            ScutError::AudioProcessingFailed(format!(
                "Failed to execute ffmpeg: {}. Run 'ffmpeg -version' to check installation.",
                e
            ))
        })?;

    if !result.status.success() {
        let stderr = String::from_utf8_lossy(&result.stderr);
        return Err(ScutError::AudioProcessingFailed(format!(
            "ffmpeg failed: {}",
            stderr
        )));
    }

    Ok(())
}

fn run() -> Result<()> {
    check_ffmpeg()?;

    let args = Args::parse();

    validate_input_file(&args.input)?;

    let start_seconds = parse_time(&args.start)?;
    let end_seconds = parse_time(&args.end)?;
    validate_time_range(start_seconds, end_seconds)?;

    let output_path = generate_output_path(args.output.as_deref(), &args.input);

    println!(
        "Cutting '{}' from {}s to {}s...",
        args.input, start_seconds, end_seconds
    );

    cut(&args.input, &output_path, start_seconds, end_seconds)?;

    println!("Success! Output saved to: {}", output_path);

    Ok(())
}

fn main() {
    if let Err(e) = run() {
        eprintln!("Error: {}", e);
        process::exit(1);
    }
}
