// main.rs - Application entry point
// Orchestrates all modules following Dependency Inversion
// Each module is independent; main.rs provides the glue

mod audio;
mod cli;
mod errors;
mod time;

#[cfg(test)]
mod tests;

use audio::{check_ffmpeg, generate_output_path, validate_input_file, AudioCutter};
use cli::Args;
use errors::ScutError;
use std::process;
use time::{parse_time, validate_time_range};

fn main() {
    if let Err(e) = run() {
        eprintln!("Error: {}", e);
        process::exit(1);
    }
}

/// Main application logic
fn run() -> Result<(), ScutError> {
    // 1. Check if ffmpeg is available
    check_ffmpeg()?;

    // 2. Parse CLI arguments (cli module)
    let args = Args::parse_args();

    // 3. Validate input file exists (audio module)
    validate_input_file(&args.input)?;

    // 4. Parse time strings to seconds (time module)
    let start_seconds = parse_time(&args.start)?;
    let end_seconds = parse_time(&args.end)?;

    // 5. Validate time range (time module)
    validate_time_range(start_seconds, end_seconds)?;

    // 6. Generate output path (audio module)
    let output_path = generate_output_path(args.output.as_deref(), &args.input);

    // 7. Create audio cutter and execute (audio module)
    println!(
        "Cutting '{}' from {}s to {}s...",
        args.input, start_seconds, end_seconds
    );

    let cutter = AudioCutter::new(&args.input, &output_path, start_seconds, end_seconds);
    cutter.cut()?;

    println!("Success! Output saved to: {}", output_path);

    Ok(())
}

#[cfg(test)]
mod integration_tests {
    use super::*;

    #[test]
    fn test_main_logic_flow() {
        // This validates the overall structure compiles and types align
        let result = parse_time("1:30");
        assert!(result.is_ok());
    }
}
