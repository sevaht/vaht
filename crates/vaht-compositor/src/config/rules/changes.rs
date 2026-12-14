//! The changes made to `rules.toml` in place, until `save-settings` writes
//! them or a revert drops them.

use std::path::Path;

use vaht_ipc::RuleEdit;

use super::Rules;
use super::document::RulesDocument;
use crate::config::{Config, ConfigError, ConfigSource};

/// The file with the rules changed in place, if any are.
///
/// Edits name rules by where they are, so they are kept as the file they
/// make, not replayed: a file changed meanwhile drops them.
#[derive(Debug, Clone, Default, PartialEq)]
pub(crate) struct RuleChanges(Option<Changed>);

/// A file's text and what it was made from.
#[derive(Debug, Clone, PartialEq)]
struct Changed {
    /// The file when the first change was made.
    base: String,
    /// The file with the changes.
    text: String,
}

impl RuleChanges {
    /// Returns whether nothing is changed.
    pub(crate) const fn is_empty(&self) -> bool {
        self.0.is_none()
    }

    /// Returns these changes with `edits` after them, made to the file in
    /// `directory`.
    ///
    /// # Errors
    ///
    /// Returns why an edit cannot be made, or what is wrong with the rules
    /// it makes.
    pub(crate) fn with(&self, directory: &Path, edits: &[RuleEdit]) -> Result<Self, String> {
        let base = Self::file_text(directory)?;
        let mut document = self.document(directory)?;
        for edit in edits {
            document.apply(edit)?;
        }
        document.rules()?;
        Ok(Self(Some(Changed {
            base,
            text: document.document().to_string(),
        })))
    }

    /// Returns the rules with the changes made to the file in `directory`.
    pub(crate) fn read(&self, directory: &Path) -> Result<Rules, String> {
        self.document(directory)?.rules()
    }

    /// Returns each rule, with the changes made, as a table.
    pub(crate) fn values(&self, directory: &Path) -> Result<Vec<toml::Table>, String> {
        self.document(directory)?.values()
    }

    /// Returns no changes if these leave the file in `directory` saying what
    /// it says, else these.
    pub(crate) fn without_changes_back(self, directory: &Path) -> Self {
        let Some(changed) = &self.0 else {
            return self;
        };
        let says = |text: &str| RulesDocument::parse(text)?.values();
        let file = Self::file_text(directory).and_then(|text| says(&text));
        match (says(&changed.text), file) {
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
        let [_, _, file, ..] = Config::FILES;
        let document = self.document(source.directory())?;
        ConfigSource::write_document(file.path(source.directory()), document.document())
            .map_err(|error: ConfigError| error.to_string())
    }

    /// Returns the file in `directory`, or the built-in one.
    fn file_text(directory: &Path) -> Result<String, String> {
        let [_, _, file, ..] = Config::FILES;
        let (text, _) = file.text(directory).map_err(|error| error.to_string())?;
        Ok(text)
    }

    /// Returns the file in `directory` with the changes made.
    fn document(&self, directory: &Path) -> Result<RulesDocument, String> {
        let file = Self::file_text(directory)?;
        let text = match &self.0 {
            None => &file,
            Some(changed) if changed.base == file => &changed.text,
            Some(_) => return Err("rules.toml was changed on disk".to_owned()),
        };
        RulesDocument::parse(text)
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;
    use vaht_settings_model::rules::{KEYS, RuleDraft};

    use super::*;

    fn add() -> [RuleEdit; 1] {
        [RuleEdit::Insert {
            at: None,
            rule: json!({ "match": { "app_id": "kitty" }, "sticky": true }),
        }]
    }

    #[test]
    fn a_file_changed_meanwhile_drops_the_changes() {
        let directory = tempfile::tempdir().expect("a temporary directory");
        let changes = RuleChanges::default()
            .with(directory.path(), &add())
            .expect("made");
        assert!(changes.read(directory.path()).is_ok());
        std::fs::write(directory.path().join("rules.toml"), "# Other.\n").expect("written");
        let error = changes.read(directory.path()).expect_err("stale");
        assert!(error.contains("changed on disk"), "{error}");
    }

    #[test]
    fn a_rule_vaht_cannot_apply_is_refused() {
        let directory = tempfile::tempdir().expect("a temporary directory");
        let edit = [RuleEdit::Insert {
            at: None,
            rule: json!({ "match": {}, "nope": true }),
        }];
        let error = RuleChanges::default()
            .with(directory.path(), &edit)
            .expect_err("refused");
        assert!(error.contains("nope"), "{error}");
    }

    #[test]
    fn every_key_the_rules_window_offers_is_one_vaht_applies() {
        let directory = tempfile::tempdir().expect("a temporary directory");
        for spec in KEYS {
            let mut draft = RuleDraft::new("kitty");
            draft.set(spec, true);
            let edit = draft.edit().expect(spec.key);
            RuleChanges::default()
                .with(directory.path(), &[edit])
                .expect(spec.key);
        }
    }

    #[test]
    fn changing_back_leaves_nothing_changed() {
        let directory = tempfile::tempdir().expect("a temporary directory");
        let added = RuleChanges::default()
            .with(directory.path(), &add())
            .expect("made");
        let back = added
            .with(directory.path(), &[RuleEdit::Remove { at: 0 }])
            .expect("made");
        assert!(back.without_changes_back(directory.path()).is_empty());
    }
}
