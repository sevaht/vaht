//! The changes made to the bindings in place and not yet written.
//!
//! A Bindings window edits them until it saves or reverts.

use std::path::Path;

use vaht_ipc::{BindingEdit, BindingList, ConfigEdit};

use super::Bindings;
use super::document::BindingsDocument;
use crate::config::{Config, ConfigError, ConfigSource};

/// Edits to `bindings.toml`, in the order made. With no file, they are
/// made to the built-in one, which saving writes out whole.
#[derive(Debug, Clone, Default, PartialEq)]
pub(crate) struct BindingChanges(Vec<Change>);

/// One edit to `bindings.toml`.
#[derive(Debug, Clone, PartialEq)]
enum Change {
    /// Of a binding, a key mode or a popup.
    Binding(BindingEdit),
    /// Of any key of the file.
    Key(ConfigEdit),
}

impl BindingChanges {
    /// Returns whether nothing is changed.
    pub(crate) fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// Returns these changes with `edits` after them.
    pub(crate) fn with(&self, edits: Vec<BindingEdit>) -> Self {
        self.with_changes(edits.into_iter().map(Change::Binding))
    }

    /// Returns these changes with `edits`, of any keys, after them.
    pub(crate) fn with_keys(&self, edits: &[ConfigEdit]) -> Self {
        self.with_changes(edits.iter().cloned().map(Change::Key))
    }

    /// Returns these changes with `more` after them.
    fn with_changes(&self, more: impl Iterator<Item = Change>) -> Self {
        Self(self.0.iter().cloned().chain(more).collect())
    }

    /// Returns what is bound with the changes made to the file in
    /// `directory`.
    pub(crate) fn read(&self, directory: &Path) -> Result<Bindings, String> {
        self.document(directory)?.bindings()
    }

    /// Returns what the file says with the changes made.
    pub(crate) fn table(&self, directory: &Path) -> Result<toml::Table, String> {
        self.document(directory)?.values()
    }

    /// Returns the file's text with the changes made.
    pub(crate) fn text(&self, directory: &Path) -> Result<String, String> {
        Ok(self.document(directory)?.document().to_string())
    }

    /// Returns every table of bindings with the changes made.
    pub(crate) fn tables(&self, directory: &Path) -> Result<Vec<BindingList>, String> {
        self.document(directory)?.tables()
    }

    /// Returns what each key mode's popup says, with the changes made.
    pub(crate) fn popups(
        &self,
        directory: &Path,
    ) -> Result<std::collections::BTreeMap<String, vaht_ipc::KeyModePopup>, String> {
        self.document(directory)?.popups()
    }

    /// Returns no changes if these leave the file in `directory` saying what
    /// it says, else these.
    pub(crate) fn without_changes_back(self, directory: &Path) -> Self {
        let says = |changes: &Self| changes.document(directory)?.values();
        match (says(&self), says(&Self::default())) {
            (Ok(changed), Ok(file)) if changed == file => Self::default(),
            _ => self,
        }
    }

    /// Writes the file with the changes made, if there are any.
    ///
    /// # Errors
    ///
    /// Returns why it cannot be.
    pub(crate) fn save(&self, source: &ConfigSource) -> Result<(), String> {
        if self.is_empty() {
            return Ok(());
        }
        let [file, ..] = Config::FILES;
        let document = self.document(source.directory())?;
        ConfigSource::write_document(file.path(source.directory()), document.document())
            .map_err(|error: ConfigError| error.to_string())
    }

    /// Returns the file in `directory`, or the built-in one, with the changes
    /// made.
    fn document(&self, directory: &Path) -> Result<BindingsDocument, String> {
        let [file, ..] = Config::FILES;
        let (text, path) = file.text(directory).map_err(|error| error.to_string())?;
        let mut document = BindingsDocument::parse(&text)
            .map_err(|message| format!("{}: {message}", path.display()))?;
        for edit in &self.0 {
            match edit {
                Change::Binding(edit) => document.apply(edit)?,
                Change::Key(edit) => document.apply_key(edit)?,
            }
        }
        Ok(document)
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;
    use vaht_ipc::BindingTable;

    use super::*;

    fn set(trigger: &str, command: &str) -> Vec<BindingEdit> {
        vec![BindingEdit::Set {
            table: BindingTable::Keys,
            trigger: trigger.to_owned(),
            command: json!(command),
        }]
    }

    #[test]
    fn the_first_save_writes_the_built_in_file_with_the_changes() {
        let directory =
            tempfile::tempdir().expect("the system's temporary directory takes new directories");
        let source = ConfigSource::new(directory.path().to_path_buf());
        let changes = BindingChanges::default().with(set("Super+G", "exec foot"));
        changes
            .save(&source)
            .expect("a test's temporary directory takes files");
        let written = std::fs::read_to_string(directory.path().join("bindings.toml"))
            .expect("the file was written before it is read");
        let [file, ..] = Config::FILES;
        assert!(
            written.starts_with("# vaht's built-in bindings"),
            "{written}"
        );
        assert_eq!(
            written.lines().count(),
            file.defaults.lines().count() + 1,
            "one binding more: {written}"
        );
        assert!(changes.read(directory.path()).is_ok());
    }

    #[test]
    fn changing_back_leaves_nothing_changed() {
        let directory =
            tempfile::tempdir().expect("the system's temporary directory takes new directories");
        let changed = BindingChanges::default().with(set("Alt+F4", "kill"));
        assert!(
            !changed
                .clone()
                .without_changes_back(directory.path())
                .is_empty()
        );
        let back = changed.with(set("Alt+F4", "close"));
        assert!(back.without_changes_back(directory.path()).is_empty());
    }
}
