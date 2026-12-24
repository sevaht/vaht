//! The lines a dialog ran before, kept between its runs, and going back
//! through them with Up and Down.

use std::fs::{self, DirBuilder, OpenOptions};
use std::io::{self, Write as _};
use std::os::unix::fs::{DirBuilderExt as _, OpenOptionsExt as _};
use std::path::{Path, PathBuf};

use crate::DialogError;
use crate::line::LineEditor;

/// The lines run before, oldest first, each once.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub(crate) struct History {
    /// The lines, oldest first.
    lines: Vec<String>,
}

impl History {
    /// How many lines are kept: the oldest go first.
    const MAX_LINES: usize = 200;

    /// Returns where the history called `name` is kept:
    /// `$XDG_STATE_HOME/vaht/<name>`, normally `~/.local/state/vaht/<name>`;
    /// none without a home.
    pub(crate) fn default_path(name: &str) -> Option<PathBuf> {
        let state = std::env::var_os("XDG_STATE_HOME")
            .filter(|state| !state.is_empty())
            .map(PathBuf::from)
            .or_else(|| {
                let home = std::env::var_os("HOME").filter(|home| !home.is_empty())?;
                Some(Path::new(&home).join(".local/state"))
            })?;
        Some(state.join("vaht").join(name))
    }

    /// Reads the history at `path`; empty if there is none yet, or it
    /// cannot be read.
    pub(crate) fn load(path: &Path) -> Self {
        let mut history = Self::default();
        if let Ok(text) = fs::read_to_string(path) {
            for line in text.lines() {
                history.add(line);
            }
        }
        history
    }

    /// Returns the lines, oldest first.
    pub(crate) fn lines(&self) -> &[String] {
        &self.lines
    }

    /// Adds `line` as the newest, moving it there if it was run before,
    /// and forgetting the oldest beyond the limit.
    pub(crate) fn add(&mut self, line: &str) {
        if line.is_empty() {
            return;
        }
        self.lines.retain(|old| old != line);
        self.lines.push(line.to_owned());
        let excess = self.lines.len().saturating_sub(Self::MAX_LINES);
        self.lines.drain(..excess);
    }

    /// Writes the history to `path`, readable by the user only.
    ///
    /// It replaces what was there all at once: a temporary file is renamed
    /// over it.
    ///
    /// # Errors
    ///
    /// Returns an error if the directory or file cannot be written.
    pub(crate) fn save(&self, path: &Path) -> io::Result<()> {
        if let Some(directory) = path.parent() {
            DirBuilder::new()
                .recursive(true)
                .mode(0o700)
                .create(directory)?;
        }
        let mut temporary = path.as_os_str().to_owned();
        temporary.push(format!(".{}.tmp", std::process::id()));
        let temporary = PathBuf::from(temporary);
        let written = OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(&temporary)
            .and_then(|mut file| {
                let mut text = self.lines.join("\n");
                text.push('\n');
                file.write_all(text.as_bytes())
            })
            .and_then(|()| fs::rename(&temporary, path));
        if written.is_err() {
            // The temporary file, if made, is of no use; its own error
            // matters less than the one being returned.
            let _ = fs::remove_file(&temporary);
        }
        written
    }
}

/// Where Up and Down are in the history.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
struct Browsing {
    /// The line shown, by index; none for the line being typed.
    position: Option<usize>,
    /// The line being typed, kept while older ones are shown.
    draft: String,
}

/// A dialog's history, where it is kept, and where Up and Down are in it.
#[derive(Debug, Clone, Default)]
pub(crate) struct Recall {
    /// The lines run before.
    history: History,
    /// Where the history is kept; none to keep it only while open.
    path: Option<PathBuf>,
    /// Where Up and Down are.
    browsing: Browsing,
}

impl Recall {
    /// Returns the history called `name`, kept where vaht keeps it.
    pub(crate) fn kept_as(name: &str) -> Self {
        let path = History::default_path(name);
        let history = path.as_deref().map(History::load).unwrap_or_default();
        Self::of(history, path)
    }

    /// Returns `history`, kept at `path` (none to keep it only while open).
    pub(crate) fn of(history: History, path: Option<PathBuf>) -> Self {
        Self {
            history,
            path,
            browsing: Browsing::default(),
        }
    }

    /// Adds `line` as the newest and saves the history.
    ///
    /// # Errors
    ///
    /// Returns why the history could not be saved; it is kept while open.
    pub(crate) fn remember(&mut self, line: &str) -> Result<(), DialogError> {
        self.history.add(line);
        self.path.as_deref().map_or(Ok(()), |path| {
            self.history
                .save(path)
                .map_err(|source| DialogError::History {
                    path: path.to_owned(),
                    source,
                })
        })
    }

    /// Shows in `line` the line run before the one shown.
    pub(crate) fn show_older(&mut self, line: &mut LineEditor) {
        let position = match self.browsing.position {
            Some(0) => return,
            Some(position) => position - 1,
            None => {
                if self.history.lines().is_empty() {
                    return;
                }
                self.browsing.draft = line.text().to_owned();
                self.history.lines().len() - 1
            }
        };
        self.browsing.position = Some(position);
        line.set(&self.history.lines()[position]);
    }

    /// Shows in `line` the line run after the one shown, or the one being
    /// typed.
    pub(crate) fn show_newer(&mut self, line: &mut LineEditor) {
        let Some(position) = self.browsing.position else {
            return;
        };
        let next = position + 1;
        if next < self.history.lines().len() {
            self.browsing.position = Some(next);
            line.set(&self.history.lines()[next]);
        } else {
            self.browsing.position = None;
            let draft = std::mem::take(&mut self.browsing.draft);
            line.set(&draft);
        }
    }
}

#[cfg(test)]
mod tests {
    use std::os::unix::fs::PermissionsExt as _;

    use super::*;

    #[test]
    fn a_line_run_again_moves_to_the_newest() {
        let mut history = History::default();
        for line in ["kitty", "brave", "kitty", ""] {
            history.add(line);
        }
        assert_eq!(history.lines(), ["brave", "kitty"]);
    }

    #[test]
    fn the_oldest_lines_go_beyond_the_limit() {
        let mut history = History::default();
        for number in 0..=History::MAX_LINES {
            history.add(&number.to_string());
        }
        assert_eq!(history.lines().len(), History::MAX_LINES);
        assert_eq!(history.lines()[0], "1");
    }

    #[test]
    fn the_history_is_saved_privately_and_read_back() {
        let directory = tempfile::tempdir().expect("a temporary directory");
        let path = directory.path().join("state/vaht/run_history");
        let mut history = History::default();
        history.add("make -j8");
        history.add("kitty");
        history.save(&path).expect("saved");
        assert_eq!(History::load(&path), history);
        let mode = fs::metadata(&path).expect("written").permissions().mode();
        assert_eq!(mode & 0o777, 0o600);
        let leftovers = fs::read_dir(path.parent().expect("a directory"))
            .expect("readable")
            .count();
        assert_eq!(leftovers, 1, "no temporary file stays");
    }
}
