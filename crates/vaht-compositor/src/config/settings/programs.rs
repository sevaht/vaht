//! The terminal, web browser and screen locker vaht starts for the person
//! (02 §7), and the notification daemon it starts with the session.
//!
//! Each is [`ProgramChoice::Auto`], which vaht finds on the machine (see
//! [`crate::program_finder::ProgramFinder`]), or a command line the person
//! gives. The notification daemon is a [`NotificationDaemonChoice`]: those two,
//! or none.

use schemars::JsonSchema;

/// A kind of program the person asks for without naming one.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ProgramRole {
    /// A terminal emulator (`terminal`).
    Terminal,
    /// The web browser (`browser`).
    Browser,
    /// A program that locks the session (`lock`).
    ScreenLocker,
}

impl ProgramRole {
    /// Every role, in the order reports list them.
    pub const ALL: [Self; 3] = [Self::Terminal, Self::Browser, Self::ScreenLocker];

    /// Returns the name of the action that starts a program of this role.
    #[must_use]
    pub const fn action_name(self) -> &'static str {
        match self {
            Self::Terminal => "terminal",
            Self::Browser => "browser",
            Self::ScreenLocker => "lock",
        }
    }

    /// Returns the key of `[programs]` that names the role's program.
    #[must_use]
    pub const fn setting_name(self) -> &'static str {
        match self {
            Self::Terminal => "terminal",
            Self::Browser => "browser",
            Self::ScreenLocker => "screen_locker",
        }
    }

    /// Returns the role's name for a person: "terminal", "web browser".
    #[must_use]
    pub const fn description(self) -> &'static str {
        match self {
            Self::Terminal => "terminal",
            Self::Browser => "web browser",
            Self::ScreenLocker => "screen locker",
        }
    }

    /// Returns the programs an automatic choice falls back on, the first
    /// installed one winning.
    ///
    /// A terminal the person names in `$TERMINAL`, or `xdg-terminal-exec`,
    /// and a browser the desktop's defaults name, come before these.
    #[must_use]
    pub const fn candidates(self) -> &'static [&'static str] {
        match self {
            Self::Terminal => &["kitty", "foot", "alacritty", "xterm"],
            Self::Browser => &["brave", "google-chrome-stable", "chromium", "firefox"],
            // Each locks the session with `ext-session-lock`.
            Self::ScreenLocker => &["swaylock", "gtklock", "hyprlock", "waylock"],
        }
    }
}

/// Which program starts for a role: one vaht finds, or one the person names.
#[derive(
    Debug, Clone, PartialEq, Eq, Default, serde::Deserialize, serde::Serialize, JsonSchema,
)]
#[serde(try_from = "String", into = "String")]
#[schemars(with = "String")]
pub enum ProgramChoice {
    /// The program vaht finds installed (`"auto"`).
    #[default]
    Auto,
    /// A command line, run with `sh -c`.
    CommandLine(String),
}

impl ProgramChoice {
    /// The word that asks vaht to find the program.
    const AUTO: &str = "auto";
}

impl TryFrom<String> for ProgramChoice {
    type Error = String;

    fn try_from(text: String) -> Result<Self, String> {
        let text = text.trim();
        if text.is_empty() {
            Err(format!(
                "a program is `\"{}\"` or a command line, not nothing",
                Self::AUTO
            ))
        } else if text == Self::AUTO {
            Ok(Self::Auto)
        } else {
            Ok(Self::CommandLine(text.to_owned()))
        }
    }
}

impl From<ProgramChoice> for String {
    fn from(choice: ProgramChoice) -> Self {
        match choice {
            ProgramChoice::Auto => ProgramChoice::AUTO.to_owned(),
            ProgramChoice::CommandLine(command_line) => command_line,
        }
    }
}

/// Which notification daemon vaht starts with the session, if any.
#[derive(
    Debug, Clone, PartialEq, Eq, Default, serde::Deserialize, serde::Serialize, JsonSchema,
)]
#[serde(try_from = "String", into = "String")]
#[schemars(with = "String")]
pub enum NotificationDaemonChoice {
    /// mako, if it is installed (`"auto"`).
    #[default]
    Auto,
    /// None: the person starts their own, or the bus starts one when needed
    /// (`"none"`).
    NoDaemon,
    /// A command line, run with `sh -c`.
    CommandLine(String),
}

impl NotificationDaemonChoice {
    /// The word that asks vaht to start mako.
    const AUTO: &str = "auto";
    /// The word that asks vaht to start none.
    const NONE: &str = "none";
}

impl TryFrom<String> for NotificationDaemonChoice {
    type Error = String;

    fn try_from(text: String) -> Result<Self, String> {
        let text = text.trim();
        if text.is_empty() {
            Err(format!(
                "the notification daemon is `\"{}\"`, `\"{}\"` or a command line, not nothing",
                Self::AUTO,
                Self::NONE
            ))
        } else if text == Self::AUTO {
            Ok(Self::Auto)
        } else if text == Self::NONE {
            Ok(Self::NoDaemon)
        } else {
            Ok(Self::CommandLine(text.to_owned()))
        }
    }
}

impl From<NotificationDaemonChoice> for String {
    fn from(choice: NotificationDaemonChoice) -> Self {
        match choice {
            NotificationDaemonChoice::Auto => NotificationDaemonChoice::AUTO.to_owned(),
            NotificationDaemonChoice::NoDaemon => NotificationDaemonChoice::NONE.to_owned(),
            NotificationDaemonChoice::CommandLine(command_line) => command_line,
        }
    }
}

/// The program for each role.
#[derive(
    Debug, Clone, PartialEq, Eq, Default, serde::Deserialize, serde::Serialize, JsonSchema,
)]
#[serde(default, deny_unknown_fields)]
pub(crate) struct ProgramSettings {
    /// The terminal the `terminal` action starts.
    ///
    /// `"auto"` is the one `$TERMINAL` names, else `xdg-terminal-exec`, else the
    /// first installed of kitty, foot, alacritty and xterm.
    #[schemars(title = "Terminal")]
    pub(crate) terminal: ProgramChoice,
    /// The web browser the `browser` action starts.
    ///
    /// `"auto"` is the one `$BROWSER` names, else the desktop's default web
    /// browser, else the first installed of brave, google-chrome-stable,
    /// chromium and firefox.
    #[schemars(title = "Web browser")]
    pub(crate) browser: ProgramChoice,
    /// The program the `lock` action starts to lock the session.
    ///
    /// `"auto"` is the first installed of swaylock, gtklock, hyprlock and
    /// waylock.
    #[schemars(title = "Screen locker")]
    pub(crate) screen_locker: ProgramChoice,
    /// The notification daemon vaht starts with the session, before the
    /// `autostart` script.
    ///
    /// `"auto"` is mako, if it is installed: it exits at once if a daemon
    /// already owns notifications, so it never replaces one. `"none"` starts
    /// nothing, for a person who starts their own. Either way, the bus starts
    /// an installed daemon when the first notification is sent, if none runs.
    #[schemars(title = "Notification daemon")]
    pub(crate) notifications: NotificationDaemonChoice,
}

impl ProgramSettings {
    /// Returns what the person chose for `role`.
    pub(crate) const fn choice(&self, role: ProgramRole) -> &ProgramChoice {
        match role {
            ProgramRole::Terminal => &self.terminal,
            ProgramRole::Browser => &self.browser,
            ProgramRole::ScreenLocker => &self.screen_locker,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn auto_and_a_command_line_are_told_apart() {
        assert_eq!(
            ProgramChoice::try_from(" auto ".to_owned()),
            Ok(ProgramChoice::Auto)
        );
        assert_eq!(
            ProgramChoice::try_from("kitty --single-instance".to_owned()),
            Ok(ProgramChoice::CommandLine(
                "kitty --single-instance".to_owned()
            ))
        );
    }

    #[test]
    fn a_notification_daemon_is_auto_none_or_a_command_line() {
        for (text, expected) in [
            (" auto ", NotificationDaemonChoice::Auto),
            ("none", NotificationDaemonChoice::NoDaemon),
            (
                "dunst -conf x",
                NotificationDaemonChoice::CommandLine("dunst -conf x".to_owned()),
            ),
        ] {
            assert_eq!(
                NotificationDaemonChoice::try_from(text.to_owned()),
                Ok(expected)
            );
        }
        let message = NotificationDaemonChoice::try_from(String::new())
            .expect_err("nothing is no notification daemon");
        assert!(message.contains("none"), "{message}");
    }

    #[test]
    fn a_notification_daemon_is_written_as_it_was_read() {
        for text in ["auto", "none", "swaync --style x"] {
            let choice = NotificationDaemonChoice::try_from(text.to_owned()).expect("a choice");
            assert_eq!(String::from(choice), text);
        }
    }

    #[test]
    fn an_empty_choice_is_refused_with_what_to_write() {
        let message = ProgramChoice::try_from("  ".to_owned()).expect_err("nothing is no program");
        assert!(message.contains("auto"), "{message}");
    }

    #[test]
    fn a_choice_is_written_as_it_was_read() {
        for text in ["auto", "foot -e fish"] {
            let choice = ProgramChoice::try_from(text.to_owned()).expect("both texts are programs");
            assert_eq!(String::from(choice), text);
        }
    }
}
