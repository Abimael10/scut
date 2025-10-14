// audio_tests.rs - Audio processing tests

#[cfg(test)]
mod tests {
    use crate::audio::{generate_output_path, validate_input_file, AudioCutter};
    use crate::errors::ScutError;
    use std::fs::File;
    use tempfile::TempDir;

    #[test]
    fn test_validate_input_file_exists() {
        let temp_dir = TempDir::new().unwrap();
        let file_path = temp_dir.path().join("test.mp3");
        File::create(&file_path).unwrap();

        let result = validate_input_file(file_path.to_str().unwrap());
        assert!(result.is_ok());
    }

    #[test]
    fn test_validate_input_file_not_exists() {
        let result = validate_input_file("/nonexistent/file.mp3");
        assert!(matches!(result, Err(ScutError::FileNotFound(_))));
    }

    #[test]
    fn test_generate_output_path_with_custom() {
        let result = generate_output_path(Some("custom.mp3"), "input.mp3");
        assert_eq!(result, "custom.mp3");
    }

    #[test]
    fn test_generate_output_path_default() {
        let result = generate_output_path(None, "long_recording.mp3");
        // Should contain timestamp pattern
        assert!(result.starts_with("long_recording_cut_"));
        assert!(result.ends_with(".mp3"));
    }

    #[test]
    fn test_generate_output_path_with_directory() {
        let result = generate_output_path(Some("clips/intro.mp3"), "podcast.mp3");
        assert_eq!(result, "clips/intro.mp3");
    }

    #[test]
    fn test_audio_cutter_parameters() {
        let cutter = AudioCutter::new("test.mp3", "out.mp3", 30, 120);

        assert_eq!(cutter.input_path, "test.mp3");
        assert_eq!(cutter.output_path, "out.mp3");
        assert_eq!(cutter.start_seconds, 30);
        assert_eq!(cutter.end_seconds, 120);
    }
}
