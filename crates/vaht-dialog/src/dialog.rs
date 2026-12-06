//! The dialogs there are, as one type a window can hold.

use crate::{CommandDialog, EditKey, LineDialog, Outcome, ProfileDialog, RunDialog, TitleDialog};

/// One of vaht's dialogs.
pub enum Dialog {
    /// Runs a program.
    Run(RunDialog),
    /// Runs a vaht command.
    Command(CommandDialog),
    /// Saves the outputs as a profile.
    Profile(ProfileDialog),
    /// Retitles a window.
    Title(TitleDialog),
}

impl std::fmt::Debug for Dialog {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("Dialog")
            .field("app_id", &self.app_id())
            .finish_non_exhaustive()
    }
}

impl From<RunDialog> for Dialog {
    fn from(dialog: RunDialog) -> Self {
        Self::Run(dialog)
    }
}

impl From<CommandDialog> for Dialog {
    fn from(dialog: CommandDialog) -> Self {
        Self::Command(dialog)
    }
}

impl From<ProfileDialog> for Dialog {
    fn from(dialog: ProfileDialog) -> Self {
        Self::Profile(dialog)
    }
}

impl From<TitleDialog> for Dialog {
    fn from(dialog: TitleDialog) -> Self {
        Self::Title(dialog)
    }
}

impl Dialog {
    /// Returns the dialog as the trait that all of them are.
    fn as_line(&self) -> &dyn LineDialog {
        match self {
            Self::Run(dialog) => dialog,
            Self::Command(dialog) => dialog,
            Self::Profile(dialog) => dialog,
            Self::Title(dialog) => dialog,
        }
    }

    /// Returns the dialog as the trait that all of them are, to change.
    fn as_line_mut(&mut self) -> &mut dyn LineDialog {
        match self {
            Self::Run(dialog) => dialog,
            Self::Command(dialog) => dialog,
            Self::Profile(dialog) => dialog,
            Self::Title(dialog) => dialog,
        }
    }
}

impl LineDialog for Dialog {
    fn title(&self) -> &str {
        self.as_line().title()
    }

    fn app_id(&self) -> &str {
        self.as_line().app_id()
    }

    fn text(&self) -> &str {
        self.as_line().text()
    }

    fn cursor(&self) -> usize {
        self.as_line().cursor()
    }

    fn edit(&mut self, text: &str, cursor: usize) {
        self.as_line_mut().edit(text, cursor);
    }

    fn press(&mut self, key: EditKey) -> Result<Outcome, String> {
        self.as_line_mut().press(key)
    }
}
