//! The changes made to `rules.toml` in place ([`FileChanges`]), and what
//! the rules window asks of them.

use std::path::Path;

use super::document::RulesDocument;
use crate::config::file_changes::FileChanges;

/// The file with the rules changed in place, if any are.
pub(crate) type RuleChanges = FileChanges<RulesDocument>;

impl RuleChanges {
    /// Returns each rule, with the changes made, as a table.
    pub(crate) fn values(&self, directory: &Path) -> Result<Vec<toml::Table>, String> {
        self.document(directory)?.values()
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;
    use vaht_ipc::RuleEdit;
    use vaht_settings_model::rules::{KEYS, RuleDraft};

    use super::*;

    fn add() -> [RuleEdit; 1] {
        // First, so removing it again is not removing a built-in rule.
        [RuleEdit::Insert {
            at: Some(0),
            rule: json!({ "match": { "app_id": "kitty" }, "sticky": true }),
        }]
    }

    #[test]
    fn a_file_changed_meanwhile_drops_the_changes() {
        let directory =
            tempfile::tempdir().expect("the system's temporary directory takes new directories");
        let changes = RuleChanges::default()
            .with(directory.path(), &add())
            .expect("the test's change suits the file");
        assert!(changes.read(directory.path()).is_ok());
        std::fs::write(directory.path().join("rules.toml"), "# Other.\n")
            .expect("a test's temporary directory takes files");
        let error = changes.read(directory.path()).expect_err("stale");
        assert!(error.contains("changed on disk"), "{error}");
    }

    #[test]
    fn a_rule_vaht_cannot_apply_is_refused() {
        let directory =
            tempfile::tempdir().expect("the system's temporary directory takes new directories");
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
        let directory =
            tempfile::tempdir().expect("the system's temporary directory takes new directories");
        for spec in KEYS {
            let mut draft = RuleDraft::new("kitty");
            draft.set(spec, true);
            let key = spec.key;
            let edit = draft
                .edit()
                .unwrap_or_else(|error| panic!("a draft with `{key}` set makes an edit: {error}"));
            RuleChanges::default()
                .with(directory.path(), &[edit])
                .unwrap_or_else(|error| panic!("vaht applies `{key}`, as offered: {error}"));
        }
    }

    #[test]
    fn changing_back_leaves_nothing_changed() {
        let directory =
            tempfile::tempdir().expect("the system's temporary directory takes new directories");
        let added = RuleChanges::default()
            .with(directory.path(), &add())
            .expect("the test's change suits the file");
        let back = added
            .with(directory.path(), &[RuleEdit::Remove { at: 0 }])
            .expect("the test's change suits the file");
        assert!(back.without_changes_back(directory.path()).is_empty());
    }
}
