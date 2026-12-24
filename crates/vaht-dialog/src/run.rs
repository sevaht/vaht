//! The run dialog: a command line to run, with completion and history, as
//! fbrun and fluxland-run have.

mod completion;

use self::completion::Completer;
use crate::commander::{Commander, IpcCommander};
use crate::history::Recall;
use crate::line::LineEditor;
use crate::tab::TabCompletion;
use crate::{DialogError, EditKey, LineDialog, Outcome};

/// The run dialog.
pub struct RunDialog {
    /// The command being typed.
    line: LineEditor,
    /// The lines run before, and Up and Down through them.
    recall: Recall,
    /// Tab.
    tab: TabCompletion,
    /// Where names to complete come from.
    completer: Completer,
    /// Runs what is typed, as an `exec` command.
    commander: Box<dyn Commander>,
}

impl RunDialog {
    /// The window's application id, which rules match.
    pub const APP_ID: &str = "vaht-run";

    /// The name the history is kept under.
    const HISTORY: &str = "run_history";

    /// Returns a run dialog that completes from `PATH` and `HOME` and runs
    /// lines through vaht.
    ///
    /// Its history is kept where vaht keeps it.
    #[must_use]
    pub fn new() -> Self {
        Self::with_parts(
            Recall::kept_as(Self::HISTORY),
            Completer::from_environment(),
            IpcCommander,
        )
    }

    /// Returns a run dialog of these parts.
    fn with_parts(
        recall: Recall,
        completer: Completer,
        commander: impl Commander + 'static,
    ) -> Self {
        Self {
            line: LineEditor::default(),
            recall,
            tab: TabCompletion::default(),
            completer,
            commander: Box::new(commander),
        }
    }

    /// Runs the line, unless it is blank, and remembers it.
    fn run(&mut self) -> Result<Outcome, DialogError> {
        let line = self.line.text().trim_matches([' ', '\t']).to_owned();
        if line.is_empty() {
            return Ok(Outcome::Close);
        }
        let saved = self.recall.remember(&line);
        self.commander.run(&format!("exec {line}"), None)?;
        saved.map(|()| Outcome::Close)
    }
}

impl Default for RunDialog {
    fn default() -> Self {
        Self::new()
    }
}

impl std::fmt::Debug for RunDialog {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("RunDialog")
            .field("line", &self.line)
            .field("recall", &self.recall)
            .finish_non_exhaustive()
    }
}

impl LineDialog for RunDialog {
    fn title(&self) -> &'static str {
        "Run program"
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
        // Typing, or moving the cursor, ends a run of Tab presses.
        if text != self.line.text() || cursor != self.line.cursor() {
            self.tab.end();
        }
        self.line.edit(text, cursor);
    }

    fn press(&mut self, key: EditKey) -> Result<Outcome, DialogError> {
        if key != EditKey::Complete {
            self.tab.end();
        }
        match key {
            EditKey::Accept => return self.run(),
            EditKey::Cancel => return Ok(Outcome::Close),
            EditKey::Complete => {
                let completer = &self.completer;
                self.tab.complete(&mut self.line, |before, word| {
                    completer.complete(word, before.trim_matches([' ', '\t']).is_empty())
                });
            }
            EditKey::Older => self.recall.show_older(&mut self.line),
            EditKey::Newer => self.recall.show_newer(&mut self.line),
        }
        Ok(Outcome::Open)
    }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::fs;
    use std::os::unix::fs::PermissionsExt as _;
    use std::rc::Rc;

    use vaht_ipc::ClientError;

    use super::*;
    use crate::commander::CommandError;
    use crate::history::History;

    /// Records the commands it is asked to run.
    #[derive(Debug, Clone, Default)]
    struct Recorder(Rc<RefCell<Vec<String>>>);

    impl Commander for Recorder {
        fn run(&mut self, command: &str, _: Option<u64>) -> Result<(), CommandError> {
            self.0.borrow_mut().push(command.to_owned());
            Ok(())
        }
    }

    /// A run dialog with history `lines`, kept in `directory`, completing
    /// programs `kitty`, `kill` and `brave` there, recording what it runs.
    fn dialog(directory: &tempfile::TempDir, lines: &[&str]) -> (RunDialog, Recorder) {
        let bin = directory.path().join("bin");
        fs::create_dir_all(&bin).expect("a test's temporary directory takes directories");
        for name in ["kitty", "kill", "brave"] {
            let path = bin.join(name);
            fs::write(&path, "").expect("a test's temporary directory takes files");
            fs::set_permissions(&path, fs::Permissions::from_mode(0o755))
                .expect("the test owns the file it changes");
        }
        let mut history = History::default();
        for line in lines {
            history.add(line);
        }
        let recorder = Recorder::default();
        let dialog = RunDialog::with_parts(
            Recall::of(history, Some(directory.path().join("history"))),
            Completer::new(vec![bin], None),
            recorder.clone(),
        );
        (dialog, recorder)
    }

    /// Types `text` into `dialog`.
    fn type_text(dialog: &mut RunDialog, text: &str) {
        let typed = format!("{}{text}", dialog.text());
        dialog.edit(&typed, typed.len());
    }

    #[test]
    fn return_runs_the_trimmed_line_remembers_it_and_closes() {
        let directory =
            tempfile::tempdir().expect("the system's temporary directory takes new directories");
        let (mut dialog, recorder) = dialog(&directory, &[]);
        type_text(&mut dialog, "  kitty --hold ");
        let outcome = dialog.press(EditKey::Accept);
        assert!(matches!(outcome, Ok(Outcome::Close)), "{outcome:?}");
        assert_eq!(*recorder.0.borrow(), ["exec kitty --hold"]);
        let saved = History::load(&directory.path().join("history"));
        assert_eq!(saved.lines(), ["kitty --hold"]);
    }

    #[test]
    fn a_blank_line_closes_without_running_anything() {
        let directory =
            tempfile::tempdir().expect("the system's temporary directory takes new directories");
        let (mut dialog, recorder) = dialog(&directory, &[]);
        type_text(&mut dialog, "  ");
        let outcome = dialog.press(EditKey::Accept);
        assert!(matches!(outcome, Ok(Outcome::Close)), "{outcome:?}");
        assert!(recorder.0.borrow().is_empty());
    }

    #[test]
    fn tab_finishes_what_names_agree_on_then_goes_through_them() {
        let directory =
            tempfile::tempdir().expect("the system's temporary directory takes new directories");
        let (mut dialog, _) = dialog(&directory, &[]);
        type_text(&mut dialog, "k");
        let press_tab = |dialog: &mut RunDialog| {
            dialog
                .press(EditKey::Complete)
                .expect("completing a line needs no vaht");
            dialog.text().to_owned()
        };
        assert_eq!(
            press_tab(&mut dialog),
            "ki",
            "as far as kill and kitty agree"
        );
        assert_eq!(press_tab(&mut dialog), "kill");
        assert_eq!(press_tab(&mut dialog), "kitty");
        assert_eq!(press_tab(&mut dialog), "kill", "around again");
        // Moving the cursor away and back ends the run of presses.
        let text = dialog.text().to_owned();
        dialog.edit(&text, 0);
        dialog.edit(&text, text.len());
        assert_eq!(
            press_tab(&mut dialog),
            "kill",
            "a new completion: only kill"
        );
    }

    #[test]
    fn a_single_name_is_finished_at_once() {
        let directory =
            tempfile::tempdir().expect("the system's temporary directory takes new directories");
        let (mut dialog, _) = dialog(&directory, &[]);
        type_text(&mut dialog, "br");
        dialog
            .press(EditKey::Complete)
            .expect("completing a line needs no vaht");
        assert_eq!(dialog.text(), "brave");
    }

    #[test]
    fn up_and_down_go_through_the_history_and_back_to_the_draft() {
        let directory =
            tempfile::tempdir().expect("the system's temporary directory takes new directories");
        let (mut dialog, _) = dialog(&directory, &["first", "second"]);
        type_text(&mut dialog, "draft");
        let press = |dialog: &mut RunDialog, key| {
            dialog
                .press(key)
                .expect("browsing the history needs no vaht");
            dialog.text().to_owned()
        };
        assert_eq!(press(&mut dialog, EditKey::Older), "second");
        assert_eq!(press(&mut dialog, EditKey::Older), "first");
        assert_eq!(press(&mut dialog, EditKey::Older), "first", "the oldest");
        assert_eq!(press(&mut dialog, EditKey::Newer), "second");
        assert_eq!(press(&mut dialog, EditKey::Newer), "draft");
        assert_eq!(press(&mut dialog, EditKey::Newer), "draft");
    }

    #[test]
    fn a_command_that_cannot_be_run_is_reported() {
        /// Reaches no vaht.
        struct Failing;
        impl Commander for Failing {
            fn run(&mut self, _: &str, _: Option<u64>) -> Result<(), CommandError> {
                Err(CommandError::Unreachable(ClientError::NoSocket))
            }
        }
        let mut dialog =
            RunDialog::with_parts(Recall::default(), Completer::new(Vec::new(), None), Failing);
        type_text(&mut dialog, "x");
        let outcome = dialog.press(EditKey::Accept);
        assert!(
            matches!(
                outcome,
                Err(DialogError::Command(CommandError::Unreachable(
                    ClientError::NoSocket
                )))
            ),
            "{outcome:?}"
        );
    }
}
