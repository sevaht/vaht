//! What a log line records, written once.
//!
//! A duration is always recorded as a whole number of milliseconds, in a field
//! whose name ends in `_milliseconds`, through [`milliseconds`] (General E9).

use std::time::Duration;

/// Returns `duration` as the whole milliseconds a log field records.
pub(crate) fn milliseconds(duration: Duration) -> u64 {
    u64::try_from(duration.as_millis()).unwrap_or(u64::MAX)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_duration_is_whole_milliseconds_rounded_down() {
        assert_eq!(milliseconds(Duration::from_micros(2_999)), 2);
        assert_eq!(milliseconds(Duration::from_secs(3)), 3_000);
    }

    #[test]
    fn a_duration_too_long_for_the_field_is_the_largest_it_holds() {
        assert_eq!(milliseconds(Duration::MAX), u64::MAX);
    }
}
