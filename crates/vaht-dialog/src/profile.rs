//! The profile dialog: the name to save the outputs, as they are now, under
//! as a output profile (`save-profile-dialog`).

use crate::commander::{CommandError, Commander, IpcCommander};
use crate::line::LineEditor;
use crate::{EditKey, LineDialog, Outcome};

/// The profile dialog.
pub struct ProfileDialog {
    /// The line: the profile's name.
    line: LineEditor,
    /// The window's title: what the dialog is, or why vaht refused.
    title: String,
    /// Saves the profile.
    commander: Box<dyn Commander>,
}

impl ProfileDialog {
    /// The window's application id, which rules match.
    pub const APP_ID: &str = "vaht-profile";

    /// The window's title while vaht has refused nothing.
    const TITLE: &str = "Save Outputs As Profile";

    /// Returns a dialog that saves through vaht.
    #[must_use]
    pub fn new() -> Self {
        Self::with_commander(Box::new(IpcCommander))
    }

    /// Returns a dialog that saves with `commander`.
    #[must_use]
    pub fn with_commander(commander: Box<dyn Commander>) -> Self {
        Self {
            line: LineEditor::default(),
            title: Self::TITLE.to_owned(),
            commander,
        }
    }

    /// Saves the layout under the name in the line; a line with no name asks
    /// again.
    fn save(&mut self) -> Result<Outcome, String> {
        let name = self.line.text().trim();
        if name.is_empty() {
            return Ok(Outcome::Open);
        }
        match self.commander.run(&format!("save-profile {name}"), None) {
            Ok(()) => Ok(Outcome::Close),
            Err(CommandError::Refused(reason)) => {
                self.title = format!("{}: {reason}", Self::TITLE);
                Ok(Outcome::Open)
            }
            Err(error @ CommandError::Unreachable(_)) => Err(error.to_string()),
        }
    }
}

impl Default for ProfileDialog {
    fn default() -> Self {
        Self::new()
    }
}

impl std::fmt::Debug for ProfileDialog {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("ProfileDialog")
            .field("line", &self.line)
            .finish_non_exhaustive()
    }
}

impl LineDialog for ProfileDialog {
    fn title(&self) -> &str {
        &self.title
    }

    fn app_id(&self) -> &str {
        Self::APP_ID
    }

    fn text(&self) -> &str {
        self.line.text()
    }

    fn cursor(&self) -> usize {
        self.line.cursor()
    }

    fn edit(&mut self, text: &str, cursor: usize) {
        self.line.edit(text, cursor);
    }

    fn press(&mut self, key: EditKey) -> Result<Outcome, String> {
        match key {
            EditKey::Accept => return self.save(),
            EditKey::Cancel => return Ok(Outcome::Close),
            EditKey::Complete | EditKey::Older | EditKey::Newer => {}
        }
        Ok(Outcome::Open)
    }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::rc::Rc;

    use super::*;

    /// The commands run.
    type Calls = Rc<RefCell<Vec<String>>>;

    /// Records the commands it runs.
    #[derive(Debug, Clone, Default)]
    struct Recorder(Calls);

    impl Commander for Recorder {
        fn run(&mut self, command: &str, _: Option<u64>) -> Result<(), CommandError> {
            self.0.borrow_mut().push(command.to_owned());
            Ok(())
        }
    }

    #[test]
    fn the_name_typed_is_the_profile_saved() {
        let recorder = Recorder::default();
        let mut dialog = ProfileDialog::with_commander(Box::new(recorder.clone()));
        dialog.edit("  my desk ", 10);
        assert_eq!(dialog.press(EditKey::Accept), Ok(Outcome::Close));
        assert_eq!(*recorder.0.borrow(), ["save-profile my desk"]);
    }

    #[test]
    fn no_name_saves_nothing_and_escape_closes() {
        let recorder = Recorder::default();
        let mut dialog = ProfileDialog::with_commander(Box::new(recorder.clone()));
        assert_eq!(dialog.press(EditKey::Accept), Ok(Outcome::Open));
        assert!(recorder.0.borrow().is_empty());
        assert_eq!(dialog.press(EditKey::Cancel), Ok(Outcome::Close));
    }
}
