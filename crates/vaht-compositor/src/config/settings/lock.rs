//! `[lock]`: what happens while the session is locked, and the screens
//! nobody looks at.
//!
//! A locked session's screens go to sleep a while after the last input,
//! as `wlopm --off` puts them: the outputs stay connected, so nothing is
//! rearranged, and any input wakes them. The input that wakes them is,
//! by default, only that: the lock screen does not get it. And while
//! locked, an output switched off at its button (which looks the same as
//! one unplugged) does not make vaht light another one: the outputs are
//! set up again at the first input, or when the session is unlocked.

use std::time::Duration;

/// What happens while the session is locked.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, serde::Deserialize, serde::Serialize, schemars::JsonSchema,
)]
#[serde(default, deny_unknown_fields)]
pub(crate) struct LockSettings {
    /// Whether the screens go to sleep while the session is locked and
    /// nobody uses it.
    pub(crate) screens_off: bool,
    /// How long after the last input the screens go to sleep, in seconds.
    pub(crate) screens_off_after_seconds: LockedSeconds,
    /// Whether the key press or click that wakes sleeping screens, while
    /// locked, does only that.
    ///
    /// It does not reach the lock screen.
    pub(crate) swallow_waking_input: bool,
    /// Whether, while locked, an output connecting or going away leaves the
    /// other outputs as they are.
    ///
    /// Switching one off at its button looks the same. They stay until the
    /// first input or the unlock, rather than lighting another.
    pub(crate) hold_outputs: bool,
}

impl Default for LockSettings {
    fn default() -> Self {
        Self {
            screens_off: true,
            screens_off_after_seconds: LockedSeconds(60),
            swallow_waking_input: true,
            hold_outputs: true,
        }
    }
}

impl LockSettings {
    /// Returns how long after the last input a locked session's screens
    /// go to sleep; none if they do not.
    pub(crate) fn screens_off_after(self) -> Option<Duration> {
        self.screens_off
            .then(|| Duration::from_secs(u64::from(self.screens_off_after_seconds.0)))
    }
}

/// A number of seconds: from 1 to 3600 (an hour).
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Deserialize, serde::Serialize)]
#[serde(try_from = "u32")]
pub(crate) struct LockedSeconds(u32);

impl LockedSeconds {
    /// The longest wait: an hour; longer, and locking would save nothing.
    const MAX: u32 = 3600;
}

impl schemars::JsonSchema for LockedSeconds {
    fn schema_name() -> std::borrow::Cow<'static, str> {
        "LockedSeconds".into()
    }

    fn json_schema(_generator: &mut schemars::SchemaGenerator) -> schemars::Schema {
        crate::config::schema::bounded_integer(1, i64::from(Self::MAX))
    }
}

impl TryFrom<u32> for LockedSeconds {
    type Error = String;

    fn try_from(seconds: u32) -> Result<Self, String> {
        (1..=Self::MAX)
            .contains(&seconds)
            .then_some(Self(seconds))
            .ok_or_else(|| format!("the wait is from 1 to {} seconds, not {seconds}", Self::MAX))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn locked_screens_sleep_after_a_minute_by_default() {
        assert_eq!(
            LockSettings::default().screens_off_after(),
            Some(Duration::from_secs(60))
        );
    }

    #[test]
    fn screens_turned_off_never_sleep_whatever_the_wait() {
        let settings = LockSettings {
            screens_off: false,
            ..LockSettings::default()
        };
        assert_eq!(settings.screens_off_after(), None);
    }

    #[test]
    fn the_wait_is_from_a_second_to_an_hour() {
        assert!(LockedSeconds::try_from(0).is_err());
        assert!(LockedSeconds::try_from(1).is_ok());
        assert!(LockedSeconds::try_from(3600).is_ok());
        assert!(LockedSeconds::try_from(3601).is_err());
    }
}
