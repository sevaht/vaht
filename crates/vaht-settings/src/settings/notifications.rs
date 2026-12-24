//! What the buttons that install or remove vaht's notification appearance
//! decide.

use crate::notification_appearance::NotificationDaemon;

/// The notification daemons there are, and what the last press did.
#[derive(Debug, Default)]
pub(crate) struct Notifications {
    /// A button for each; none without a daemon, which hides them.
    daemons: Vec<NotificationDaemon>,
    /// Why the last press did nothing.
    failure: Option<String>,
}

impl Notifications {
    /// What the search box is matched against.
    const SEARCHED: &str = "notifications dunst mako appearance";

    /// Returns the buttons for `daemons`.
    pub(crate) const fn new(daemons: Vec<NotificationDaemon>) -> Self {
        Self {
            daemons,
            failure: None,
        }
    }

    /// Returns the daemons, each a button.
    pub(crate) fn daemons(&self) -> &[NotificationDaemon] {
        &self.daemons
    }

    /// Returns whether the buttons are shown while the search box holds
    /// `search`: there is a daemon, and the search asks for nothing else.
    pub(crate) fn is_shown(&self, search: &str) -> bool {
        !self.daemons.is_empty() && Self::SEARCHED.contains(&search.trim().to_lowercase())
    }

    /// Returns why the last press did nothing, if it did.
    pub(crate) fn failure(&self) -> Option<&str> {
        self.failure.as_deref()
    }

    /// Installs the appearance of the daemon at `at`, or removes it if it is
    /// installed; returns the daemon, to have it read its settings again.
    pub(crate) fn toggle(&mut self, at: usize) -> Option<&NotificationDaemon> {
        let daemon = self.daemons.get(at)?;
        self.failure = daemon.toggle().err().map(|error| format!("{error:#}"));
        Some(daemon)
    }
}

/// Returns what the button of `daemon` says: what pressing it does.
pub(crate) fn button_words(daemon: &NotificationDaemon) -> String {
    let verb = if daemon.is_installed() {
        "Remove"
    } else {
        "Install"
    };
    format!("{verb} vaht's {} appearance", daemon.name())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dunst::DunstAppearance;
    use crate::mako::MakoAppearance;

    #[test]
    fn each_daemons_button_installs_then_offers_to_remove() {
        let root =
            tempfile::tempdir().expect("the system's temporary directory takes new directories");
        let mut notifications = Notifications::new(vec![
            NotificationDaemon::Dunst(DunstAppearance::new(root.path(), [])),
            NotificationDaemon::Mako(MakoAppearance::new(root.path(), root.path())),
        ]);
        for at in 0..notifications.daemons().len() {
            let name = notifications.daemons()[at].name();
            assert_eq!(
                button_words(&notifications.daemons()[at]),
                format!("Install vaht's {name} appearance")
            );
            let daemon = notifications.toggle(at).expect("a daemon");
            assert!(daemon.is_installed(), "{name}");
            assert_eq!(
                button_words(daemon),
                format!("Remove vaht's {name} appearance")
            );
            let daemon = notifications.toggle(at).expect("a daemon");
            assert!(!daemon.is_installed(), "{name}");
            assert_eq!(notifications.failure(), None);
        }
    }

    #[test]
    fn the_buttons_are_shown_for_a_search_that_names_them() {
        let root =
            tempfile::tempdir().expect("the system's temporary directory takes new directories");
        let notifications = Notifications::new(vec![NotificationDaemon::Mako(
            MakoAppearance::new(root.path(), root.path()),
        )]);
        assert!(notifications.is_shown(""));
        assert!(notifications.is_shown(" Mako "));
        assert!(!notifications.is_shown("focus"));
        assert!(!Notifications::default().is_shown(""), "no daemon");
    }
}
