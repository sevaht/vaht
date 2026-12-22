//! The terminal, web browser and screen locker vaht starts for the person
//! (02 §7).
//!
//! Each is [`ProgramChoice::Auto`], which vaht finds on the machine (see
//! [`crate::program_finder::ProgramFinder`]), or a command line the person
//! gives.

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
