// cli_tests.rs - CLI argument parsing tests

#[cfg(test)]
mod tests {
    use crate::cli::Args;
    use clap::Parser;

    #[test]
    fn test_parse_basic_args() {
        let args = Args::try_parse_from(&[
            "scut", "--input", "test.mp3", "--start", "1:23", "--end", "5:45",
        ])
        .unwrap();

        assert_eq!(args.input, "test.mp3");
        assert_eq!(args.start, "1:23");
        assert_eq!(args.end, "5:45");
        assert!(args.output.is_none());
    }

    #[test]
    fn test_parse_with_output() {
        let args = Args::try_parse_from(&[
            "scut",
            "--input",
            "podcast.mp3",
            "--start",
            "10:00",
            "--end",
            "12:15",
            "--output",
            "intro.mp3",
        ])
        .unwrap();

        assert_eq!(args.input, "podcast.mp3");
        assert_eq!(args.start, "10:00");
        assert_eq!(args.end, "12:15");
        assert_eq!(args.output, Some("intro.mp3".to_string()));
    }

    #[test]
    fn test_parse_short_flags() {
        let args = Args::try_parse_from(&[
            "scut",
            "-i",
            "audio.mp3",
            "-s",
            "0:30",
            "-e",
            "2:00",
            "-o",
            "cut.mp3",
        ])
        .unwrap();

        assert_eq!(args.input, "audio.mp3");
        assert_eq!(args.start, "0:30");
        assert_eq!(args.end, "2:00");
        assert_eq!(args.output, Some("cut.mp3".to_string()));
    }

    #[test]
    fn test_missing_required_args() {
        // Missing --end
        let result = Args::try_parse_from(&["scut", "--input", "test.mp3", "--start", "1:00"]);
        assert!(result.is_err());

        // Missing --start
        let result = Args::try_parse_from(&["scut", "--input", "test.mp3", "--end", "2:00"]);
        assert!(result.is_err());

        // Missing --input
        let result = Args::try_parse_from(&["scut", "--start", "1:00", "--end", "2:00"]);
        assert!(result.is_err());
    }

    #[test]
    fn test_parse_seconds_only_format() {
        let args =
            Args::try_parse_from(&["scut", "-i", "test.mp3", "-s", "30", "-e", "120"]).unwrap();

        assert_eq!(args.start, "30");
        assert_eq!(args.end, "120");
    }
}
