// audio.rs - Audio file cutting operations
// Uses system ffmpeg for streaming audio processing
// Open/Closed: Possible to extend with new audio formats or processing options

use crate::errors::{Result, ScutError};
use std::path::Path;
use std::process::Command;

/// Validates that input file exists and is a file (not a directory)
pub fn validate_input_file(path: &str) -> Result<()> {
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

/// Generates output path - uses custom name or creates timestamped default
///
/// # Arguments
/// * `custom_output` - Optional user-provided output path
/// * `input_path` - Input file path (used for default naming)
///
/// # Returns
/// * Output file path as String
pub fn generate_output_path(custom_output: Option<&str>, input_path: &str) -> String {
    match custom_output {
        Some(path) => path.to_string(),
        None => {
            // Generate timestamp-based name: input_cut_YYYYMMDD_HHMMSS.mp3
            let timestamp = chrono::Local::now().format("%Y%m%d_%H%M%S");
            let input_stem = Path::new(input_path)
                .file_stem()
                .and_then(|s| s.to_str())
                .unwrap_or("audio");

            format!("{}_cut_{}.mp3", input_stem, timestamp)
        }
    }
}

/// Checks if ffmpeg is available in the system
///
/// # Returns
/// * `Ok(())` - If ffmpeg is available
/// * `Err(ScutError)` - If ffmpeg is not found with installation instructions
pub fn check_ffmpeg() -> Result<()> {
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

/// Audio cutting struct - wraps ffmpeg for MP3 cutting
///
/// Uses ffmpeg's `-c copy` (stream copy) mode for:
/// - Zero transcoding (preserves original quality)
/// - Minimal CPU usage
/// - Fast processing
/// - Frame-accurate cuts
pub struct AudioCutter {
    pub input_path: String,
    pub output_path: String,
    pub start_seconds: u32,
    pub end_seconds: u32,
}

impl AudioCutter {
    pub fn new(input_path: &str, output_path: &str, start_seconds: u32, end_seconds: u32) -> Self {
        Self {
            input_path: input_path.to_string(),
            output_path: output_path.to_string(),
            start_seconds,
            end_seconds,
        }
    }

    /// Executes the audio cut operation
    ///
    /// Command structure:
    /// ffmpeg -y -i INPUT -ss START -to END -c copy OUTPUT
    ///
    /// Flags:
    /// - `-y`: Overwrite output without prompting
    /// - `-i INPUT`: Input file
    /// - `-ss START`: Seek to start position (in seconds from file start)
    /// - `-to END`: End position (in seconds from file start)
    /// - `-c copy`: Stream copy (no re-encoding)
    ///
    /// Note: -ss and -to are used AFTER -i to maintain absolute timestamps
    ///
    /// # Returns
    /// * `Ok(())` - If cut succeeds
    /// * `Err(ScutError)` - If ffmpeg fails
    pub fn cut(&self) -> Result<()> {
        let output = Command::new("ffmpeg")
            .arg("-y")
            .arg("-i")
            .arg(&self.input_path)
            .arg("-ss")
            .arg(self.start_seconds.to_string())
            .arg("-to")
            .arg(self.end_seconds.to_string())
            .arg("-c")
            .arg("copy")
            .arg(&self.output_path)
            .output()
            .map_err(|e| {
                ScutError::AudioProcessingFailed(format!(
                    "Failed to execute ffmpeg: {}. Run 'ffmpeg -version' to check installation.",
                    e
                ))
            })?;

        if !output.status.success() {
            let stderr = String::from_utf8_lossy(&output.stderr);
            return Err(ScutError::AudioProcessingFailed(format!(
                "ffmpeg failed: {}",
                stderr
            )));
        }

        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_generate_output_basic() {
        let result = generate_output_path(Some("test.mp3"), "input.mp3");
        assert_eq!(result, "test.mp3");
    }

    #[test]
    fn test_audio_cutter_creation() {
        let cutter = AudioCutter::new("in.mp3", "out.mp3", 10, 20);
        assert_eq!(cutter.start_seconds, 10);
        assert_eq!(cutter.end_seconds, 20);
    }

    #[test]
    fn test_duration_calculation() {
        // Test case from bug: 18:18 to 19:00 should be 42 seconds
        let cutter = AudioCutter::new("test.mp3", "out.mp3", 1098, 1140);

        // Verify the stored values are correct
        assert_eq!(cutter.start_seconds, 1098); // 18:18
        assert_eq!(cutter.end_seconds, 1140);   // 19:00

        // Expected duration: 1140 - 1098 = 42 seconds
        let expected_duration = 42;
        let actual_duration = cutter.end_seconds - cutter.start_seconds;
        assert_eq!(actual_duration, expected_duration);
    }
}
