//! Switches that make vaht misbehave on purpose, for tests and for hardware.
//!
//! The hooks exist so the claim that matters most about rendering, that a
//! stall in the GPU driver delays nothing but the picture, can be tried
//! instead of hoped for: a test or a person asks vaht to stall its
//! rendering and then watches whether input and clients keep up. They are
//! off unless vaht starts with [`DebugHooks::VARIABLE`] set, so a stall
//! cannot be asked for by accident or by a program that finds the socket.

use std::time::Duration;

use crate::log_fields;

/// Which deliberate misbehaviors are allowed, and which one is waiting.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct DebugHooks {
    /// Whether requests for a hook are honored.
    is_enabled: bool,
    /// How long the next frame is to stall for, once asked.
    stall: Option<Duration>,
}

impl DebugHooks {
    /// The environment variable that turns the hooks on when set to `1`.
    pub(crate) const VARIABLE: &'static str = "VAHT_DEBUG_HOOKS";

    /// The longest a stall may be asked for.
    ///
    /// It is long enough to outlast any driver lock seen, short enough that a
    /// typo cannot hang vaht.
    pub(crate) const LONGEST_STALL: Duration = Duration::from_secs(30);

    /// Reads whether the hooks are allowed from the environment.
    pub(crate) fn from_environment() -> Self {
        Self::new(std::env::var_os(Self::VARIABLE).is_some_and(|value| value == "1"))
    }

    /// Creates hooks that are allowed or not.
    pub(crate) const fn new(is_enabled: bool) -> Self {
        Self {
            is_enabled,
            stall: None,
        }
    }

    /// Asks for the next frame to stall for `duration`.
    ///
    /// # Errors
    ///
    /// Returns what is wrong if the hooks are off or `duration` is longer
    /// than [`Self::LONGEST_STALL`].
    pub(crate) fn ask_for_stall(&mut self, duration: Duration) -> Result<(), String> {
        if !self.is_enabled {
            return Err(format!(
                "debug hooks are off: start vaht with {}=1 to allow them",
                Self::VARIABLE
            ));
        }
        if duration > Self::LONGEST_STALL {
            return Err(format!(
                "a stall may last at most {} milliseconds",
                log_fields::milliseconds(Self::LONGEST_STALL)
            ));
        }
        self.stall = Some(duration);
        Ok(())
    }

    /// Takes the stall that was asked for, if any: it happens once.
    pub(crate) const fn take_stall(&mut self) -> Option<Duration> {
        self.stall.take()
    }

    /// Sleeps for the stall that was asked for, if any.
    ///
    /// It holds the frame being drawn up the way a driver lock would.
    pub(crate) fn stall_if_asked(&mut self) {
        if let Some(stall) = self.take_stall() {
            Self::stall_for(stall);
        }
    }

    /// Sleeps for `stall` as a driver lock would hold up the frame being
    /// drawn, logging when it begins and ends.
    pub(crate) fn stall_for(stall: Duration) {
        tracing::warn!(
            stall_milliseconds = log_fields::milliseconds(stall),
            "render stall begun"
        );
        std::thread::sleep(stall);
        tracing::warn!("render stall ended");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_stall_is_refused_while_the_hooks_are_off() {
        let mut hooks = DebugHooks::new(false);
        let refusal = hooks.ask_for_stall(Duration::from_millis(100));
        assert!(refusal.is_err_and(|message| message.contains(DebugHooks::VARIABLE)));
        assert_eq!(hooks.take_stall(), None);
    }

    #[test]
    fn a_stall_that_was_asked_for_happens_once() {
        let mut hooks = DebugHooks::new(true);
        hooks
            .ask_for_stall(Duration::from_millis(300))
            .expect("the test's stall is within the limit");
        assert_eq!(hooks.take_stall(), Some(Duration::from_millis(300)));
        assert_eq!(hooks.take_stall(), None);
    }

    #[test]
    fn a_stall_longer_than_the_longest_is_refused() {
        let mut hooks = DebugHooks::new(true);
        let too_long = DebugHooks::LONGEST_STALL + Duration::from_millis(1);
        assert!(hooks.ask_for_stall(too_long).is_err());
        assert_eq!(hooks.take_stall(), None);
    }
}
