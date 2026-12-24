//! Which events vaht records, changed while it runs (`vaht log-filter`).
//!
//! The filter lives with the logging, which the compositor reaches through
//! [`LogFilterControl`], since logging is set up first.

use std::fmt;
use std::sync::Arc;

/// What can be asked of the log filter.
pub trait LogFilterControl: fmt::Debug + Send + Sync {
    /// Returns the directives in effect.
    fn directives(&self) -> String;

    /// Replaces the filter with `directives`.
    ///
    /// # Errors
    ///
    /// Returns why not, the filter unchanged: the directives are invalid.
    fn set(&self, directives: &str) -> Result<(), String>;

    /// Goes back to the filter vaht started with.
    ///
    /// # Errors
    ///
    /// Returns why not: the logging is gone, as vaht exits.
    fn reset(&self) -> Result<(), String>;
}

/// The log filter, shared.
#[derive(Debug, Clone)]
pub struct LogFilterHandle(Arc<dyn LogFilterControl>);

/// What to do to the log filter.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum FilterChange<'directives> {
    /// Nothing: only read it.
    Keep,
    /// Set it to these directives.
    Set(&'directives str),
    /// Put it back to the one vaht started with.
    Reset,
}

impl<'directives> FilterChange<'directives> {
    /// Makes the change a request asks for: `directives` to set, or `reset`,
    /// or neither to only read the filter.
    ///
    /// # Errors
    ///
    /// Returns why not: both were asked.
    pub(crate) fn asked(directives: Option<&'directives str>, reset: bool) -> Result<Self, String> {
        match (directives, reset) {
            (Some(_), true) => Err("give a filter or reset, not both".to_owned()),
            (Some(directives), false) => Ok(Self::Set(directives)),
            (None, true) => Ok(Self::Reset),
            (None, false) => Ok(Self::Keep),
        }
    }
}

impl LogFilterHandle {
    /// Returns a handle on `control`.
    pub fn new(control: impl LogFilterControl + 'static) -> Self {
        Self(Arc::new(control))
    }

    /// Makes `change` to the filter; returns the filter in effect.
    ///
    /// # Errors
    ///
    /// Returns why not: the directives are not a filter.
    pub(crate) fn change(&self, change: FilterChange<'_>) -> Result<String, String> {
        match change {
            FilterChange::Keep => {}
            FilterChange::Set(directives) => self.0.set(directives)?,
            FilterChange::Reset => self.0.reset()?,
        }
        Ok(self.0.directives())
    }
}

impl PartialEq for LogFilterHandle {
    /// Handles are the same when they reach the same filter.
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
}

impl Eq for LogFilterHandle {}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;

    use super::*;

    /// A filter that remembers what it was set to, refusing "bad".
    #[derive(Debug)]
    struct Remembering(Mutex<String>);

    impl LogFilterControl for Remembering {
        fn directives(&self) -> String {
            self.0.lock().expect("no holder of the lock panics").clone()
        }

        fn set(&self, directives: &str) -> Result<(), String> {
            if directives == "bad" {
                return Err("not a filter".to_owned());
            }
            directives.clone_into(&mut self.0.lock().expect("no holder of the lock panics"));
            Ok(())
        }

        fn reset(&self) -> Result<(), String> {
            "info".clone_into(&mut self.0.lock().expect("no holder of the lock panics"));
            Ok(())
        }
    }

    #[test]
    fn a_filter_is_told_set_and_reset() {
        let handle = LogFilterHandle::new(Remembering(Mutex::new("info".to_owned())));
        assert_eq!(handle.change(FilterChange::Keep), Ok("info".to_owned()));
        assert_eq!(
            handle.change(FilterChange::Set("debug")),
            Ok("debug".to_owned())
        );
        assert_eq!(handle.change(FilterChange::Reset), Ok("info".to_owned()));
    }

    #[test]
    fn a_bad_filter_or_both_at_once_is_refused() {
        let handle = LogFilterHandle::new(Remembering(Mutex::new("info".to_owned())));
        assert_eq!(
            handle.change(FilterChange::Set("bad")),
            Err("not a filter".to_owned())
        );
        assert!(FilterChange::asked(Some("debug"), true).is_err());
        assert_eq!(
            handle.change(FilterChange::Keep),
            Ok("info".to_owned()),
            "unchanged"
        );
    }
}
