// time.rs - Time parsing and validation
// Parses MM:SS or SS format into seconds, validates time ranges
// Open/Closed: Can extend with new time formats without modifying existing code

use crate::errors::{Result, ScutError};

/// Parses time string in format "MM:SS" or "SS" into total seconds
///
/// # Arguments
/// * `time_str` - Time string like "1:23" (83s) or "45" (45s)
///
/// # Returns
/// * `Ok(u32)` - Total seconds
/// * `Err(ScutError)` - If format is invalid or seconds > 59
pub fn parse_time(time_str: &str) -> Result<u32> {
    let time_str = time_str.trim();

    if time_str.is_empty() {
        return Err(ScutError::InvalidTimeFormat(
            "Time string cannot be empty".to_string(),
        ));
    }

    let parts: Vec<&str> = time_str.split(':').collect();

    match parts.len() {
        1 => {
            // Format: "SS"
            parts[0].parse::<u32>().map_err(|_| {
                ScutError::InvalidTimeFormat(format!("Invalid seconds value: '{}'", parts[0]))
            })
        }
        2 => {
            // Format: "MM:SS"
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

/// Validates that start time is less than end time
///
/// # Arguments
/// * `start_seconds` - Start time in seconds
/// * `end_seconds` - End time in seconds
///
/// # Returns
/// * `Ok(())` - If range is valid
/// * `Err(ScutError)` - If start >= end
pub fn validate_time_range(start_seconds: u32, end_seconds: u32) -> Result<()> {
    if start_seconds >= end_seconds {
        return Err(ScutError::InvalidTimeRange {
            start: start_seconds,
            end: end_seconds,
        });
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_parse_time_basic() {
        assert_eq!(parse_time("1:30").unwrap(), 90);
    }

    #[test]
    fn test_validate_range_basic() {
        assert!(validate_time_range(0, 100).is_ok());
        assert!(validate_time_range(100, 50).is_err());
    }
}
