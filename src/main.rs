use clap::Parser;
use std::path::Path;
use std::process::{self, Command};

type Result<T> = std::result::Result<T, String>;

#[derive(Parser)]
#[command(name = "scut", version, about = "Cut MP3 files without re-encoding")]
struct Args {
    /// Input MP3 file
    #[arg(short, long, value_name = "FILE")]
    input: String,

    /// Start time (MM:SS or seconds)
    #[arg(short, long)]
    start: String,

    /// End time (MM:SS or seconds)
    #[arg(short, long)]
    end: String,

    /// Output file
    #[arg(short, long, value_name = "FILE")]
    output: Option<String>,
}

fn parse_time(value: &str) -> Result<u32> {
    let value = value.trim();

    if value.is_empty() {
        return Err("Invalid time format: Time string cannot be empty".to_string());
    }

    match value.split(':').collect::<Vec<_>>().as_slice() {
        [seconds] => seconds
            .parse()
            .map_err(|_| format!("Invalid time format: Invalid seconds value: '{}'", seconds)),
        [minutes, seconds] => {
            let minutes: u32 = minutes.parse().map_err(|_| {
                format!("Invalid time format: Invalid minutes value: '{}'", minutes)
            })?;
            let seconds: u32 = seconds.parse().map_err(|_| {
                format!("Invalid time format: Invalid seconds value: '{}'", seconds)
            })?;

            if seconds >= 60 {
                return Err(format!(
                    "Invalid time format: Seconds must be 0-59, got {}",
                    seconds
                ));
            }

            Ok(minutes * 60 + seconds)
        }
        _ => Err(format!(
            "Invalid time format: Expected format 'MM:SS' or 'SS', got '{}'",
            value
        )),
    }
}

fn validate_time_range(start: u32, end: u32) -> Result<()> {
    if start >= end {
        return Err(format!(
            "Invalid time range: start ({}s) must be less than end ({}s)",
            start, end
        ));
    }
    Ok(())
}

fn validate_input_file(path: &str) -> Result<()> {
    let path_obj = Path::new(path);

    if !path_obj.exists() {
        return Err(format!("File not found: {}", path));
    }

    if path_obj.is_dir() {
        return Err(format!(
            "'{}' is a directory, not a file. Please specify the path to an MP3 file.\nExample: {}/your_audio.mp3",
            path, path
        ));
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
        _ => Err("Audio processing failed: ffmpeg not found. Install it:\n\
             Ubuntu/Debian: sudo apt install ffmpeg\n\
             macOS: brew install ffmpeg\n\
             Arch: sudo pacman -S ffmpeg\n\
             Or download from: https://ffmpeg.org/download.html"
            .to_string()),
    }
}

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
            format!(
                "Audio processing failed: Failed to execute ffmpeg: {}. Run 'ffmpeg -version' to check installation.",
                e
            )
        })?;

    if !result.status.success() {
        let stderr = String::from_utf8_lossy(&result.stderr);
        return Err(format!(
            "Audio processing failed: ffmpeg failed: {}",
            stderr
        ));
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
