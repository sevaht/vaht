//! What a log line records, written once.
//!
//! A duration is always recorded as a whole number of milliseconds, in a field
//! whose name ends in `_milliseconds`, through [`milliseconds`]; an error is
//! recorded with its causes, through [`error_chain`] (General E9).

use std::time::Duration;

/// Returns `duration` as the whole milliseconds a log field records.
pub(crate) fn milliseconds(duration: Duration) -> u64 {
    u64::try_from(duration.as_millis()).unwrap_or(u64::MAX)
}

/// Returns `error` and each cause under it, as `error: cause: cause`, as a
/// log field records an error.
pub(crate) fn error_chain(error: &dyn std::error::Error) -> String {
    let mut text = error.to_string();
    let mut cause = error.source();
    while let Some(next) = cause {
        text.push_str(": ");
        text.push_str(&next.to_string());
        cause = next.source();
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Debug, thiserror::Error)]
    #[error("the outer failure")]
    struct Outer(#[source] Inner);

    #[derive(Debug, thiserror::Error)]
    #[error("the inner cause")]
    struct Inner;

    #[test]
    fn an_error_is_recorded_with_each_cause_under_it() {
        assert_eq!(
            error_chain(&Outer(Inner)),
            "the outer failure: the inner cause"
        );
        assert_eq!(error_chain(&Inner), "the inner cause");
    }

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
