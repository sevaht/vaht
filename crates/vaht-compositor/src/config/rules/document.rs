//! `rules.toml` as a document to change, keeping its comments and layout.
//!
//! The comments above a rule are that rule's, and move with it
//! ([`headed_list`]).

use std::path::Path;

use toml_edit::{DocumentMut, Table};
use vaht_ipc::RuleEdit;

use super::Rules;
use crate::config::file_changes::EditedFile;
use crate::config::schema_node::SchemaNode;
use crate::config::{Config, headed_list, key_edits, schema};

/// The key the rules are under: `[[rule]]`.
const RULES: &str = "rule";

/// A rules file's text, parsed to be changed.
#[derive(Debug, Clone)]
pub(crate) struct RulesDocument(DocumentMut);

impl EditedFile for RulesDocument {
    const FILE: vaht_ipc::ConfigFile = vaht_ipc::ConfigFile::Rules;
    type Edit = RuleEdit;
    /// The document's rules.
    type Read = Rules;
    type Said = Vec<toml::Table>;

    /// Returns the file in `directory`, or the built-in one.
    fn text(directory: &Path) -> Result<String, String> {
        let (text, _) = Self::file()
            .text(directory)
            .map_err(|error| error.to_string())?;
        Ok(text)
    }

    fn of(document: DocumentMut) -> Self {
        Self(document)
    }

    fn document(&self) -> &DocumentMut {
        &self.0
    }

    fn document_mut(&mut self) -> &mut DocumentMut {
        &mut self.0
    }

    fn apply(&mut self, edit: &RuleEdit) -> Result<(), String> {
        Self::apply(self, edit)
    }

    fn says(&self) -> Result<Self::Said, String> {
        self.values()
    }
}

impl RulesDocument {
    /// Returns each rule as a table, without its comments and layout.
    pub(super) fn values(&self) -> Result<Vec<toml::Table>, String> {
        let mut file: toml::Table = self
            .0
            .to_string()
            .parse()
            .map_err(|error: toml::de::Error| error.message().to_owned())?;
        match file.remove(RULES) {
            None => Ok(Vec::new()),
            Some(toml::Value::Array(rules)) => rules
                .into_iter()
                .map(|rule| {
                    if let toml::Value::Table(rule) = rule {
                        Ok(rule)
                    } else {
                        Err(format!("a rule is a table, not {rule}"))
                    }
                })
                .collect(),
            Some(other) => Err(format!("the rules are a list, not {other}")),
        }
    }

    /// Makes `edit`.
    pub(super) fn apply(&mut self, edit: &RuleEdit) -> Result<(), String> {
        if matches!(edit, RuleEdit::RestoreBuiltIn {}) {
            let [_, _, file, ..] = Config::FILES;
            *self = Self::parse(file.defaults)?;
            return Ok(());
        }
        let (mut tables, header) = headed_list::take(&mut self.0, RULES)?;
        let count = tables.len();
        let missing = |at: usize| format!("there is no rule {}: there are {count}", at + 1);
        match edit {
            RuleEdit::Insert { at, rule } => {
                let at = at.unwrap_or(count);
                if at > count {
                    return Err(missing(at));
                }
                let mut table = Table::new();
                Self::write(&mut table, rule)?;
                tables.insert(at, table);
            }
            RuleEdit::Replace { at, rule } => {
                let table = tables.get_mut(*at).ok_or_else(|| missing(*at))?;
                Self::write(table, rule)?;
            }
            RuleEdit::Remove { at } => {
                if *at >= count {
                    return Err(missing(*at));
                }
                tables.remove(*at);
            }
            RuleEdit::Move { from, to } => {
                if let Some(at) = [from, to].into_iter().find(|at| **at >= count) {
                    return Err(missing(*at));
                }
                let moved = tables.remove(*from);
                tables.insert(*to, moved);
            }
            // Done above: it reads no rule.
            RuleEdit::RestoreBuiltIn {} => {}
        }
        headed_list::put(&mut self.0, RULES, tables, &header);
        Ok(())
    }

    /// Makes `table` say `rule`. A key whose value stays keeps its layout, and
    /// one changed keeps the comment beside it.
    fn write(table: &mut Table, rule: &serde_json::Value) -> Result<(), String> {
        let toml::Value::Table(rule) = schema::toml_from_json(rule)? else {
            return Err("a rule is a table of keys".to_owned());
        };
        let node = SchemaNode::of(schema::schema_of(Self::FILE))
            .key(RULES)
            .and_then(SchemaNode::element);
        key_edits::put_all(table, node, &rule, true);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use rstest::rstest;
    use serde_json::json;

    use super::*;

    /// A small file with comments.
    const FILE: &str = "# Mine.\n\n# The terminal.\n[[rule]]\nmatch = { app_id = \"kitty\" }\n\
                        sticky = true # always\n\n# Games.\n[[rule]]\n\
                        match = { app_id = \"steam\" }\nworkspace = 2\n";

    /// Returns `file` with `edits` made.
    fn edited(file: &str, edits: &[RuleEdit]) -> Result<String, String> {
        let mut document = RulesDocument::parse(file).expect("the test's TOML is well-formed");
        for edit in edits {
            document.apply(edit)?;
        }
        Ok(document.document().to_string())
    }

    #[test]
    fn a_moved_rule_takes_its_comments_and_leaves_the_files() {
        let written = edited(FILE, &[RuleEdit::Move { from: 1, to: 0 }])
            .expect("the test's edits suit the document");
        assert_eq!(
            written,
            "# Mine.\n\n# Games.\n[[rule]]\nmatch = { app_id = \"steam\" }\nworkspace = 2\n\n\
             # The terminal.\n[[rule]]\nmatch = { app_id = \"kitty\" }\nsticky = true # always\n"
        );
    }

    #[test]
    fn a_replaced_rule_keeps_what_stays() {
        let rule = json!({ "match": { "app_id": "kitty" }, "sticky": false, "blur": false });
        let written = edited(FILE, &[RuleEdit::Replace { at: 0, rule }])
            .expect("the test's edits suit the document");
        assert_eq!(
            written,
            FILE.replace(
                "sticky = true # always\n",
                "sticky = false # always\nblur = false\n"
            )
        );
    }

    #[test]
    fn a_rule_added_to_comments_goes_under_them() {
        let insert = RuleEdit::Insert {
            at: None,
            rule: json!({ "sticky": true, "match": { "app_id": "foot" } }),
        };
        let added = edited("# None yet.\n", std::slice::from_ref(&insert))
            .expect("the test's edits suit the document");
        assert_eq!(
            added,
            "# None yet.\n\n[[rule]]\nmatch = { app_id = \"foot\" }\nsticky = true\n"
        );
        let removed = edited(&added, &[RuleEdit::Remove { at: 0 }])
            .expect("the test's edits suit the document");
        assert!(removed.starts_with("# None yet.\n"), "{removed}");
        assert!(!removed.contains("[[rule]]"), "{removed}");
    }

    #[rstest]
    #[case::no_such_rule(RuleEdit::Remove { at: 2 }, "there is no rule 3")]
    #[case::too_far(RuleEdit::Move { from: 0, to: 2 }, "there is no rule 3")]
    #[case::not_a_table(RuleEdit::Replace { at: 0, rule: json!(3) }, "a table of keys")]
    fn an_edit_that_cannot_be_made_says_why(#[case] edit: RuleEdit, #[case] expected: &str) {
        let error = edited(FILE, &[edit]).expect_err(expected);
        assert!(error.contains(expected), "{error}");
    }
}
