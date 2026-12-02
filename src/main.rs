use std::env;
use std::ffi::OsStr;
use std::path::{Path, PathBuf};
use std::process;
use std::time::SystemTime;

use scut::cli::{self, CliArgs, ParseOutcome};
use scut::cut;

enum ExitError {
    Usage(String),
    Runtime(String),
}

fn main() {
    if let Err(error) = run() {
        match error {
            ExitError::Usage(message) => {
                eprintln!("error: {message}");
                eprintln!();
                eprintln!("{}", cli::USAGE);
                eprintln!();
                eprintln!("For more information, try '--help'.");
                process::exit(2);
            }
            ExitError::Runtime(message) => {
                eprintln!("Error: {message}");
                process::exit(1);
            }
        }
    }
}

fn run() -> Result<(), ExitError> {
    let outcome = cli::parse_args(env::args_os().skip(1)).map_err(ExitError::Usage)?;
    let args = match outcome {
        ParseOutcome::Help => {
            print!("{}", cli::HELP);
            return Ok(());
        }
        ParseOutcome::Version => {
            println!("{}", cli::VERSION);
            return Ok(());
        }
        ParseOutcome::Run(args) => args,
    };
    cut_from_args(&args)
}

fn cut_from_args(args: &CliArgs) -> Result<(), ExitError> {
    let input = Path::new(&args.input);
    validate_input_file(input).map_err(ExitError::Runtime)?;
    let start_seconds = cli::parse_time(&args.start).map_err(ExitError::Runtime)?;
    let end_seconds = cli::parse_time(&args.end).map_err(ExitError::Runtime)?;
    cli::validate_time_range(start_seconds, end_seconds).map_err(ExitError::Runtime)?;
    let output = generate_output_path(args.output.as_deref(), &args.input);
    println!(
        "Cutting '{}' from {}s to {}s...",
        input.display(),
        start_seconds,
        end_seconds
    );
    cut(input, &output, start_seconds, end_seconds)
        .map_err(|error| ExitError::Runtime(error.to_string()))?;
    println!("Success! Output saved to: {}", output.display());
    Ok(())
}

fn validate_input_file(path: &Path) -> Result<(), String> {
    if !path.exists() {
        return Err(format!("File not found: {}", path.display()));
    }
    if path.is_dir() {
        return Err(format!(
            "'{}' is a directory, not a file. Please specify the path to an MP3 file.\nExample: {}/your_audio.mp3",
            path.display(),
            path.display()
        ));
    }
    Ok(())
}

fn generate_output_path(custom_output: Option<&OsStr>, input: &OsStr) -> PathBuf {
    if let Some(path) = custom_output {
        return PathBuf::from(path);
    }
    let timestamp = cli::format_utc_timestamp(SystemTime::now());
    let stem = Path::new(input)
        .file_stem()
        .and_then(OsStr::to_str)
        .unwrap_or("audio");
    PathBuf::from(format!("{}_cut_{}.mp3", stem, timestamp))
}
