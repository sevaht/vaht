//! The command dialog: a vaht command to type and run, as Fluxbox's
//! `CommandDialog` runs Fluxbox commands.

use crate::commander::{CommandError, Commander, IpcCommander};
use crate::history::Recall;
use crate::prompt::{Finish, Prompt};
use crate::{DialogError, EditKey, LineDialog, Outcome};

/// The command dialog.
pub struct CommandDialog {
    /// The command being typed, and those run before; vaht completes it.
    prompt: Prompt,
    /// The window's title: what the dialog is, or why vaht refused the
    /// last command.
    title: String,
    /// Runs what is typed.
    commander: Box<dyn Commander>,
}

impl CommandDialog {
    /// The window's application id, which rules match.
    pub const APP_ID: &str = "vaht-command";

    /// The window's title while no command was refused.
    const TITLE: &str = "vaht Command";

    /// The name the history is kept under.
    const HISTORY: &str = "command_history";

    /// Returns a command dialog that runs and completes what is typed through
    /// vaht.
    ///
    /// Its history is kept where vaht keeps it.
    #[must_use]
    pub fn new() -> Self {
        Self::with_parts(Recall::kept_as(Self::HISTORY), IpcCommander)
    }

    /// Returns a command dialog with no history file, that runs and
    /// completes what is typed with `commander`.
    #[must_use]
    pub fn with_commander(commander: impl Commander + 'static) -> Self {
        Self::with_parts(Recall::default(), commander)
    }

    /// Returns a command dialog of these parts.
    fn with_parts(recall: Recall, commander: impl Commander + 'static) -> Self {
        Self {
            prompt: Prompt::new(recall),
            title: Self::TITLE.to_owned(),
            commander: Box::new(commander),
        }
    }

    /// Runs the line, unless it is blank, and remembers it once vaht has
    /// run it. A command vaht refuses leaves the dialog open, the line as it
    /// was, and the reason in the title.
    fn run(&mut self) -> Result<Outcome, DialogError> {
        let command = self.prompt.text().trim().to_owned();
        if command.is_empty() {
            return Ok(Outcome::Close);
        }
        match self.commander.run(&command, None) {
            Ok(()) => self.prompt.remember(&command).map(|()| Outcome::Close),
            Err(CommandError::Refused(reason)) => {
                self.title = format!("{}: {reason}", Self::TITLE);
                Ok(Outcome::Open)
            }
            Err(error @ (CommandError::Unreachable(_) | CommandError::Unexpected(_))) => {
                Err(error.into())
            }
        }
    }
}

impl Default for CommandDialog {
    fn default() -> Self {
        Self::new()
    }
}

impl std::fmt::Debug for CommandDialog {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("CommandDialog")
            .field("prompt", &self.prompt)
            .field("title", &self.title)
            .finish_non_exhaustive()
    }
}

impl LineDialog for CommandDialog {
    fn title(&self) -> &str {
        &self.title
    }

    fn app_id(&self) -> &str {
        Self::APP_ID
    }

    fn text(&self) -> &str {
        self.prompt.text()
    }

    fn cursor(&self) -> usize {
        self.prompt.cursor()
    }

    fn edit(&mut self, text: &str, cursor: usize) {
        self.prompt.edit(text, cursor);
    }

    fn press(&mut self, key: EditKey) -> Result<Outcome, DialogError> {
        let commander = &mut self.commander;
        let finish = self.prompt.press(key, |before, word| {
            commander.complete(&format!("{before}{word}"))
        });
        match finish {
            Some(Finish::Accept) => self.run(),
            Some(Finish::Cancel) => Ok(Outcome::Close),
            None => Ok(Outcome::Open),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Refuses `dance` as vaht does, and runs anything else.
    struct Picky;

    impl Commander for Picky {
        fn run(&mut self, command: &str, _: Option<u64>) -> Result<(), CommandError> {
            if command == "dance" {
                Err(CommandError::Refused("unknown action `dance`".to_owned()))
            } else {
                Ok(())
            }
        }

        /// Completes as vaht would, from three actions and two profiles.
        fn complete(&mut self, line: &str) -> Vec<String> {
            let (names, word) = match line.rsplit_once(' ') {
                Some(("apply-profile", word)) => (vec!["office", "single"], word),
                Some(_) => (Vec::new(), ""),
                None => (vec!["apply-profile", "maximize", "minimize"], line),
            };
            names
                .into_iter()
                .filter(|name| name.starts_with(word))
                .map(str::to_owned)
                .collect()
        }
    }

    /// Types `text` and presses Return.
    fn enter(dialog: &mut CommandDialog, text: &str) -> Outcome {
        dialog.edit(text, text.len());
        dialog
            .press(EditKey::Accept)
            .expect("Picky runs or refuses, and keeps no history")
    }

    #[test]
    fn a_command_vaht_runs_closes_the_dialog() {
        let mut dialog = CommandDialog::with_commander(Picky);
        assert_eq!(enter(&mut dialog, "workspace 2"), Outcome::Close);
    }

    #[test]
    fn a_refused_command_keeps_the_dialog_open_and_says_why() {
        let mut dialog = CommandDialog::with_commander(Picky);
        assert_eq!(enter(&mut dialog, "dance"), Outcome::Open);
        assert_eq!(dialog.title(), "vaht Command: unknown action `dance`");
        assert_eq!(dialog.text(), "dance", "the line stays, to fix");
    }

    /// Presses `key` in `dialog`, and returns the line.
    fn press(dialog: &mut CommandDialog, key: EditKey) -> String {
        dialog.press(key).expect("the dialog stays");
        dialog.text().to_owned()
    }

    #[test]
    fn tab_completes_the_action_then_its_argument_from_vaht() {
        let mut dialog = CommandDialog::with_commander(Picky);
        dialog.edit("m", 1);
        assert_eq!(
            press(&mut dialog, EditKey::Complete),
            "m",
            "two agree only on m"
        );
        assert_eq!(press(&mut dialog, EditKey::Complete), "maximize");
        assert_eq!(press(&mut dialog, EditKey::Complete), "minimize");
        dialog.edit("apply-profile s", 15);
        assert_eq!(
            press(&mut dialog, EditKey::Complete),
            "apply-profile single"
        );
    }

    #[test]
    fn commands_vaht_ran_are_remembered_and_refused_ones_are_not() {
        let mut dialog = CommandDialog::with_commander(Picky);
        assert_eq!(enter(&mut dialog, "workspace 2"), Outcome::Close);
        assert_eq!(enter(&mut dialog, "dance"), Outcome::Open);
        dialog.edit("", 0);
        assert_eq!(press(&mut dialog, EditKey::Older), "workspace 2");
        assert_eq!(
            press(&mut dialog, EditKey::Older),
            "workspace 2",
            "dance was not run"
        );
        assert_eq!(press(&mut dialog, EditKey::Newer), "");
    }
}
