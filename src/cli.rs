//! Command-line parsing, time parsing, and UTC timestamp formatting.
//!
//! Everything here uses only the Rust standard library.

use std::ffi::OsString;
use std::time::{SystemTime, UNIX_EPOCH};

/// One-line usage summary shared by help and usage errors.
pub const USAGE: &str = "Usage: scut [OPTIONS] --input <FILE> --start <START> --end <END>";

/// Static help text.
pub const HELP: &str = "\
Cut MP3 files without re-encoding

Usage: scut [OPTIONS] --input <FILE> --start <START> --end <END>

Options:
  -i, --input <FILE>   Input MP3 file
  -s, --start <START>  Start time (MM:SS or seconds)
  -e, --end <END>      End time (MM:SS or seconds)
  -o, --output <FILE>  Output file
  -h, --help           Print help
  -V, --version        Print version
";

/// Version line printed by `--version`.
pub const VERSION: &str = concat!("scut ", env!("CARGO_PKG_VERSION"));

/// Parsed command-line arguments for a normal run.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CliArgs {
    pub input: OsString,
    pub start: String,
    pub end: String,
    pub output: Option<OsString>,
}

/// What the command line asked the program to do.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ParseOutcome {
    Run(CliArgs),
    Help,
    Version,
}

/// Parses arguments without the program name.
///
/// Supports `--flag value`, `--flag=value`, `-f value`, `-fvalue`, `-h`,
/// `--help`, `-V`, `--version`, and `--` as the end-of-options marker.
pub fn parse_args<I>(args: I) -> Result<ParseOutcome, String>
where
    I: IntoIterator<Item = OsString>,
{
    let mut slots = Slots::default();
    let mut iterator = args.into_iter();
    while let Some(argument) = iterator.next() {
        let text = argument.to_str();
        match text {
            Some("--") => {
                if let Some(extra) = iterator.next() {
                    return Err(format!(
                        "unexpected argument '{}' found",
                        extra.to_string_lossy()
                    ));
                }
                break;
            }
            Some("-h") | Some("--help") => return Ok(ParseOutcome::Help),
            Some("-V") | Some("--version") => return Ok(ParseOutcome::Version),
            Some(text) if text.starts_with("--") => parse_long(text, &mut iterator, &mut slots)?,
            Some(text) if text.starts_with('-') && text.len() > 1 => {
                parse_short(text, &mut iterator, &mut slots)?
            }
            _ => {
                return Err(format!(
                    "unexpected argument '{}' found",
                    argument.to_string_lossy()
                ));
            }
        }
    }
    slots.finish()
}

#[derive(Default)]
struct Slots {
    input: Option<OsString>,
    start: Option<String>,
    end: Option<String>,
    output: Option<OsString>,
}

impl Slots {
    fn finish(self) -> Result<ParseOutcome, String> {
        let mut missing = Vec::new();
        if self.input.is_none() {
            missing.push("--input <FILE>");
        }
        if self.start.is_none() {
            missing.push("--start <START>");
        }
        if self.end.is_none() {
            missing.push("--end <END>");
        }
        if !missing.is_empty() {
            let mut message = String::from("the following required arguments were not provided:");
            for item in missing {
                message.push_str("\n  ");
                message.push_str(item);
            }
            return Err(message);
        }
        Ok(ParseOutcome::Run(CliArgs {
            input: self.input.expect("checked above"),
            start: self.start.expect("checked above"),
            end: self.end.expect("checked above"),
            output: self.output,
        }))
    }

    fn set_input(&mut self, value: OsString) -> Result<(), String> {
        set_once(&mut self.input, value, "--input <FILE>")
    }

    fn set_start(&mut self, value: String) -> Result<(), String> {
        set_once(&mut self.start, value, "--start <START>")
    }

    fn set_end(&mut self, value: String) -> Result<(), String> {
        set_once(&mut self.end, value, "--end <END>")
    }

    fn set_output(&mut self, value: OsString) -> Result<(), String> {
        set_once(&mut self.output, value, "--output <FILE>")
    }
}

fn set_once<T>(slot: &mut Option<T>, value: T, name: &str) -> Result<(), String> {
    if slot.is_some() {
        return Err(format!(
            "the argument '{name}' cannot be used multiple times"
        ));
    }
    *slot = Some(value);
    Ok(())
}

fn parse_long<I>(text: &str, iterator: &mut I, slots: &mut Slots) -> Result<(), String>
where
    I: Iterator<Item = OsString>,
{
    let (name, inline) = match text.split_once('=') {
        Some((name, value)) => (name, Some(value)),
        None => (text, None),
    };
    match name {
        "--input" => slots.set_input(take_os(inline, iterator, "--input <FILE>")?),
        "--start" => slots.set_start(take_string(inline, iterator, "--start <START>")?),
        "--end" => slots.set_end(take_string(inline, iterator, "--end <END>")?),
        "--output" => slots.set_output(take_os(inline, iterator, "--output <FILE>")?),
        _ => Err(format!("unexpected argument '{text}' found")),
    }
}

fn parse_short<I>(text: &str, iterator: &mut I, slots: &mut Slots) -> Result<(), String>
where
    I: Iterator<Item = OsString>,
{
    let mut characters = text.char_indices();
    characters.next();
    let (index, flag) = characters
        .next()
        .ok_or_else(|| format!("unexpected argument '{text}' found"))?;
    let rest = &text[index + flag.len_utf8()..];
    match flag {
        'i' => slots.set_input(take_attached_os(rest, iterator, "--input <FILE>")?),
        's' => slots.set_start(take_attached_string(rest, iterator, "--start <START>")?),
        'e' => slots.set_end(take_attached_string(rest, iterator, "--end <END>")?),
        'o' => slots.set_output(take_attached_os(rest, iterator, "--output <FILE>")?),
        _ => Err(format!("unexpected argument '-{flag}' found")),
    }
}

fn take_os<I>(inline: Option<&str>, iterator: &mut I, name: &str) -> Result<OsString, String>
where
    I: Iterator<Item = OsString>,
{
    match inline {
        Some(value) => Ok(OsString::from(value)),
        None => iterator
            .next()
            .ok_or_else(|| format!("a value is required for '{name}' but none was supplied")),
    }
}

fn take_string<I>(inline: Option<&str>, iterator: &mut I, name: &str) -> Result<String, String>
where
    I: Iterator<Item = OsString>,
{
    let value = take_os(inline, iterator, name)?;
    value
        .into_string()
        .map_err(|_| format!("invalid UTF-8 value for '{name}'"))
}

fn take_attached_os<I>(rest: &str, iterator: &mut I, name: &str) -> Result<OsString, String>
where
    I: Iterator<Item = OsString>,
{
    if rest.is_empty() {
        return take_os(None, iterator, name);
    }
    let value = rest.strip_prefix('=').unwrap_or(rest);
    Ok(OsString::from(value))
}

fn take_attached_string<I>(rest: &str, iterator: &mut I, name: &str) -> Result<String, String>
where
    I: Iterator<Item = OsString>,
{
    let value = take_attached_os(rest, iterator, name)?;
    value
        .into_string()
        .map_err(|_| format!("invalid UTF-8 value for '{name}'"))
}

/// Parses `MM:SS` or a whole number of seconds.
pub fn parse_time(value: &str) -> Result<u32, String> {
    let value = value.trim();
    if value.is_empty() {
        return Err("Invalid time format: Time string cannot be empty".to_string());
    }
    match value.split(':').collect::<Vec<_>>().as_slice() {
        [seconds] => seconds
            .parse()
            .map_err(|_| format!("Invalid time format: Invalid seconds value: '{seconds}'")),
        [minutes, seconds] => {
            let minutes: u32 = minutes
                .parse()
                .map_err(|_| format!("Invalid time format: Invalid minutes value: '{minutes}'"))?;
            let seconds: u32 = seconds
                .parse()
                .map_err(|_| format!("Invalid time format: Invalid seconds value: '{seconds}'"))?;
            if seconds >= 60 {
                return Err(format!(
                    "Invalid time format: Seconds must be 0-59, got {seconds}"
                ));
            }
            minutes
                .checked_mul(60)
                .and_then(|total| total.checked_add(seconds))
                .ok_or_else(|| format!("Invalid time format: Time value is too large: '{value}'"))
        }
        _ => Err(format!(
            "Invalid time format: Expected format 'MM:SS' or 'SS', got '{value}'"
        )),
    }
}

/// Rejects a start time that is not before the end time.
pub fn validate_time_range(start_seconds: u32, end_seconds: u32) -> Result<(), String> {
    if start_seconds >= end_seconds {
        return Err(format!(
            "Invalid time range: start ({}s) must be less than end ({}s)",
            start_seconds, end_seconds
        ));
    }
    Ok(())
}

/// Formats the current UTC time as `YYYYMMDD_HHMMSS`.
pub fn format_utc_timestamp(now: SystemTime) -> String {
    let seconds = now
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_secs())
        .unwrap_or(0);
    format_utc_seconds(seconds)
}

fn format_utc_seconds(seconds: u64) -> String {
    let days = seconds / 86_400;
    let remainder = seconds % 86_400;
    let hour = remainder / 3_600;
    let minute = (remainder % 3_600) / 60;
    let second = remainder % 60;
    let (year, month, day) = civil_from_days(days);
    format!("{year:04}{month:02}{day:02}_{hour:02}{minute:02}{second:02}")
}

fn civil_from_days(days: u64) -> (i64, u32, u32) {
    let z = days as i64 + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let day_of_era = z - era * 146_097;
    let year_of_era =
        (day_of_era - day_of_era / 1_460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
    let year = year_of_era + era * 400;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let month_prime = (5 * day_of_year + 2) / 153;
    let day = day_of_year - (153 * month_prime + 2) / 5 + 1;
    let month = if month_prime < 10 {
        month_prime + 3
    } else {
        month_prime - 9
    };
    let adjusted_year = if month <= 2 { year + 1 } else { year };
    (adjusted_year, month as u32, day as u32)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    fn parse(args: &[&str]) -> Result<ParseOutcome, String> {
        parse_args(args.iter().map(OsString::from))
    }

    fn run(args: &[&str]) -> CliArgs {
        match parse(args).expect("valid arguments") {
            ParseOutcome::Run(arguments) => arguments,
            other => panic!("expected a run, got {other:?}"),
        }
    }

    #[test]
    fn long_short_and_equals_forms_agree() {
        let expected = CliArgs {
            input: OsString::from("input.mp3"),
            start: "1:00".to_string(),
            end: "2:00".to_string(),
            output: Some(OsString::from("out.mp3")),
        };
        assert_eq!(
            run(&[
                "--input",
                "input.mp3",
                "--start",
                "1:00",
                "--end",
                "2:00",
                "--output",
                "out.mp3",
            ]),
            expected
        );
        assert_eq!(
            run(&[
                "-i",
                "input.mp3",
                "-s",
                "1:00",
                "-e",
                "2:00",
                "-o",
                "out.mp3",
            ]),
            expected
        );
        assert_eq!(
            run(&[
                "--input=input.mp3",
                "--start=1:00",
                "--end=2:00",
                "--output=out.mp3",
            ]),
            expected
        );
        assert_eq!(
            run(&["-iinput.mp3", "-s1:00", "-e2:00", "-oout.mp3"]),
            expected
        );
    }

    #[test]
    fn help_and_version_win_over_required_arguments() {
        assert_eq!(parse(&["--help"]).unwrap(), ParseOutcome::Help);
        assert_eq!(parse(&["-h"]).unwrap(), ParseOutcome::Help);
        assert_eq!(parse(&["--version"]).unwrap(), ParseOutcome::Version);
        assert_eq!(parse(&["-V"]).unwrap(), ParseOutcome::Version);
    }

    #[test]
    fn missing_required_arguments_are_all_reported() {
        let message = parse(&[]).expect_err("missing arguments");
        assert!(message.contains("--input"));
        assert!(message.contains("--start"));
        assert!(message.contains("--end"));
        assert!(message.starts_with("the following required arguments"));
    }

    #[test]
    fn duplicate_options_are_rejected() {
        let message = parse(&["-i", "a.mp3", "--input", "b.mp3"]).expect_err("duplicate");
        assert!(message.contains("cannot be used multiple times"));
    }

    #[test]
    fn missing_values_and_unknown_arguments_are_rejected() {
        assert!(parse(&["--input"])
            .expect_err("missing value")
            .contains("value is required"));
        assert!(parse(&["--nope"])
            .expect_err("unknown")
            .contains("unexpected argument"));
        assert!(parse(&["positional"])
            .expect_err("positional")
            .contains("unexpected argument"));
        assert!(parse(&["--", "extra"])
            .expect_err("after marker")
            .contains("unexpected argument"));
    }

    #[test]
    fn times_accept_both_formats_and_trim_space() {
        assert_eq!(parse_time("30").unwrap(), 30);
        assert_eq!(parse_time("1:15").unwrap(), 75);
        assert_eq!(parse_time(" 0:30 ").unwrap(), 30);
        assert_eq!(parse_time("00:00").unwrap(), 0);
        assert_eq!(parse_time("4294967295").unwrap(), u32::MAX);
    }

    #[test]
    fn invalid_times_keep_the_existing_messages() {
        assert!(parse_time("")
            .unwrap_err()
            .contains("Time string cannot be empty"));
        assert!(parse_time("1:2:3")
            .unwrap_err()
            .contains("Expected format 'MM:SS' or 'SS'"));
        assert!(parse_time("abc")
            .unwrap_err()
            .contains("Invalid seconds value: 'abc'"));
        assert!(parse_time("1:60")
            .unwrap_err()
            .contains("Seconds must be 0-59, got 60"));
        assert!(parse_time("4294967295:1")
            .unwrap_err()
            .contains("Time value is too large"));
    }

    #[test]
    fn utc_timestamps_match_known_instants() {
        let stamp = |seconds| format_utc_timestamp(UNIX_EPOCH + Duration::from_secs(seconds));
        assert_eq!(stamp(0), "19700101_000000");
        assert_eq!(stamp(1_704_067_200), "20240101_000000");
        assert_eq!(stamp(1_709_210_096), "20240229_123456");
        assert_eq!(stamp(951_782_400), "20000229_000000");
    }
}
