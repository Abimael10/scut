// time_tests.rs
// These tests define the expected behavior of the time parsing module

#[cfg(test)]
mod tests {
    use crate::errors::ScutError;
    use crate::time::{parse_time, validate_time_range};

    #[test]
    fn test_parse_valid_time_minutes_seconds() {
        assert_eq!(parse_time("1:23").unwrap(), 83);
        assert_eq!(parse_time("0:30").unwrap(), 30);
        assert_eq!(parse_time("10:45").unwrap(), 645);
    }

    #[test]
    fn test_parse_valid_time_only_seconds() {
        assert_eq!(parse_time("45").unwrap(), 45);
        assert_eq!(parse_time("120").unwrap(), 120);
    }

    #[test]
    fn test_parse_valid_time_with_leading_zeros() {
        assert_eq!(parse_time("01:05").unwrap(), 65);
        assert_eq!(parse_time("00:30").unwrap(), 30);
    }

    #[test]
    fn test_parse_time_zero() {
        assert_eq!(parse_time("0:00").unwrap(), 0);
        assert_eq!(parse_time("0").unwrap(), 0);
    }

    #[test]
    fn test_parse_invalid_format() {
        assert!(matches!(
            parse_time("1:2:3"),
            Err(ScutError::InvalidTimeFormat(_))
        ));
        assert!(matches!(
            parse_time("abc"),
            Err(ScutError::InvalidTimeFormat(_))
        ));
        assert!(matches!(
            parse_time("1:abc"),
            Err(ScutError::InvalidTimeFormat(_))
        ));
        assert!(matches!(
            parse_time(""),
            Err(ScutError::InvalidTimeFormat(_))
        ));
    }

    #[test]
    fn test_parse_invalid_seconds_range() {
        assert!(matches!(
            parse_time("1:60"),
            Err(ScutError::InvalidTimeFormat(_))
        ));
        assert!(matches!(
            parse_time("5:99"),
            Err(ScutError::InvalidTimeFormat(_))
        ));
    }

    #[test]
    fn test_validate_time_range_valid() {
        assert!(validate_time_range(0, 100).is_ok());
        assert!(validate_time_range(30, 60).is_ok());
        assert!(validate_time_range(0, 1).is_ok());
    }

    #[test]
    fn test_validate_time_range_invalid() {
        let result = validate_time_range(100, 50);
        assert!(matches!(result, Err(ScutError::InvalidTimeRange { .. })));

        let result = validate_time_range(50, 50);
        assert!(matches!(result, Err(ScutError::InvalidTimeRange { .. })));
    }

    #[test]
    fn test_validate_time_range_zero_start() {
        assert!(validate_time_range(0, 1).is_ok());
    }
}
