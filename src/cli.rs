// cli.rs - Command-line argument parsing
// Uses clap derive API for argument definitions
// Returns plain data structure, not the main logic

use clap::Parser;

/// A fast, precise MP3 cutting tool for low-end hardware
///
/// scut cuts MP3 files with frame-accurate precision using minimal resources.
/// It leverages ffmpeg for audio processing without loading files into memory.
#[derive(Parser, Debug)]
#[command(name = "scut")]
#[command(author = "scut contributors")]
#[command(version = "0.1.0")]
#[command(about = "Cut MP3 files precisely and efficiently", long_about = None)]
pub struct Args {
    /// Input MP3 file path
    #[arg(short, long, value_name = "FILE")]
    pub input: String,

    /// Start time in MM:SS or SS format (e.g., "1:23" or "83")
    #[arg(short, long)]
    pub start: String,

    /// End time in MM:SS or SS format (e.g., "5:45" or "345")
    #[arg(short, long)]
    pub end: String,

    /// Output file path (optional, defaults to timestamped name)
    #[arg(short, long, value_name = "FILE")]
    pub output: Option<String>,
}

impl Args {
    /// Parses command-line arguments
    pub fn parse_args() -> Self {
        Args::parse()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_args_structure() {
        let args = Args {
            input: "test.mp3".to_string(),
            start: "1:00".to_string(),
            end: "2:00".to_string(),
            output: None,
        };

        assert_eq!(args.input, "test.mp3");
        assert_eq!(args.start, "1:00");
    }
}
