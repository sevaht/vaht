//! A line typed to be run: what the run and command dialogs share.
//!
//! Tab completes the word before the cursor, and Up and Down go through the
//! lines run before. What completes it, and what running it does, is each
//! dialog's own.

use crate::history::Recall;
use crate::line::LineEditor;
use crate::tab::TabCompletion;
use crate::{DialogError, EditKey};

/// A line to run, with Tab completion and history.
#[derive(Debug)]
pub(crate) struct Prompt {
    /// The line being typed.
    line: LineEditor,
    /// The lines run before, and Up and Down through them.
    recall: Recall,
    /// Tab.
    tab: TabCompletion,
}

/// What a key pressed in a [`Prompt`] leaves to its dialog.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Finish {
    /// The line is to be run (Return).
    Accept,
    /// The dialog is to close (Escape).
    Cancel,
}

impl Prompt {
    /// Returns an empty line whose history is `recall`.
    pub(crate) fn new(recall: Recall) -> Self {
        Self {
            line: LineEditor::default(),
            recall,
            tab: TabCompletion::default(),
        }
    }

    /// Returns the line.
    pub(crate) fn text(&self) -> &str {
        self.line.text()
    }

    /// Returns the cursor, as a byte offset into the line.
    pub(crate) fn cursor(&self) -> usize {
        self.line.cursor()
    }

    /// Takes the line as the field has it now, the cursor at `cursor`.
    pub(crate) fn edit(&mut self, text: &str, cursor: usize) {
        // Typing, or moving the cursor, ends a run of Tab presses.
        if text != self.line.text() || cursor != self.line.cursor() {
            self.tab.end();
        }
        self.line.edit(text, cursor);
    }

    /// Does what `key` asks of the line; Tab asks `names_for` the names
    /// that complete the word before the cursor (given what is before the
    /// word, then the word). Returns what is left to the dialog.
    pub(crate) fn press(
        &mut self,
        key: EditKey,
        names_for: impl FnOnce(&str, &str) -> Vec<String>,
    ) -> Option<Finish> {
        if key != EditKey::Complete {
            self.tab.end();
        }
        match key {
            EditKey::Accept => return Some(Finish::Accept),
            EditKey::Cancel => return Some(Finish::Cancel),
            EditKey::Complete => self.tab.complete(&mut self.line, names_for),
            EditKey::Older => self.recall.show_older(&mut self.line),
            EditKey::Newer => self.recall.show_newer(&mut self.line),
        }
        None
    }

    /// Remembers `line`, which was run.
    ///
    /// # Errors
    ///
    /// Returns an error if the history could not be saved.
    pub(crate) fn remember(&mut self, line: &str) -> Result<(), DialogError> {
        self.recall.remember(line)
    }
}
