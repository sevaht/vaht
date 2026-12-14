//! A rule being added or changed.

use std::collections::BTreeMap;

use serde_json::{Map, Value};
use vaht_ipc::RuleEdit;

use super::keys::{Field, FieldKind, KEYS, KeySpec};
use super::matcher::{MatcherDraft, MatcherFields, TextMatch};

/// What the user has typed and chosen for one rule.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RuleDraft {
    /// Where the rule is; none for a new one.
    pub at: Option<usize>,
    /// Which windows.
    pub matcher: MatcherDraft,
    /// The keys it sets, by name.
    fields: BTreeMap<&'static str, Field>,
}

impl RuleDraft {
    /// The key of the matcher.
    const MATCH: &str = "match";

    /// Returns a new rule for the windows of the application `app_id`, or an
    /// empty one.
    #[must_use]
    pub fn new(app_id: &str) -> Self {
        Self {
            matcher: MatcherDraft::Fields(MatcherFields {
                app_id: TextMatch {
                    text: app_id.to_owned(),
                    is_regex: false,
                },
                ..MatcherFields::default()
            }),
            ..Self::default()
        }
    }

    /// Returns the draft of the rule `value`, which is at `at`.
    #[must_use]
    pub fn of(at: usize, value: &Value) -> Self {
        let matcher = value
            .get(Self::MATCH)
            .map_or_else(MatcherDraft::default, MatcherDraft::of);
        let fields = KEYS
            .iter()
            .filter_map(|spec| Some((spec.key, Field::of(spec.kind, value.get(spec.key)?))))
            .collect();
        Self {
            at: Some(at),
            matcher,
            fields,
        }
    }

    /// Returns a new rule doing what this one does.
    #[must_use]
    pub fn duplicated(&self) -> Self {
        Self {
            at: None,
            ..self.clone()
        }
    }

    /// Returns the field of `spec`'s key, if the rule sets it.
    pub fn field(&mut self, spec: &KeySpec) -> Option<&mut Field> {
        self.fields.get_mut(spec.key)
    }

    /// Returns whether the rule sets `spec`'s key.
    #[must_use]
    pub fn sets(&self, spec: &KeySpec) -> bool {
        self.fields.contains_key(spec.key)
    }

    /// Sets `spec`'s key, or stops setting it.
    pub fn set(&mut self, spec: &KeySpec, is_set: bool) {
        if is_set {
            self.fields
                .entry(spec.key)
                .or_insert_with(|| Field::new(spec.kind));
        } else {
            self.fields.remove(spec.key);
        }
    }

    /// Returns the rule as the file writes it.
    ///
    /// # Errors
    ///
    /// Returns what is wrong, for a person. What the values may be is vaht's
    /// to check.
    pub fn value(&self) -> Result<Value, String> {
        if self.fields.is_empty() {
            return Err("say what happens to the windows".to_owned());
        }
        let mut rule = Map::from_iter([(Self::MATCH.to_owned(), self.matcher.value()?)]);
        for spec in KEYS {
            if let Some(field) = self.fields.get(spec.key) {
                let value = field
                    .value(spec.kind)
                    .map_err(|problem| format!("{}: {problem}", spec.title))?;
                rule.insert(spec.key.to_owned(), value);
            }
        }
        Ok(Value::Object(rule))
    }

    /// Returns the edit that makes the rule so.
    ///
    /// # Errors
    ///
    /// Returns why there is none, as [`RuleDraft::value`] does.
    pub fn edit(&self) -> Result<RuleEdit, String> {
        let rule = self.value()?;
        Ok(match self.at {
            Some(at) => RuleEdit::Replace { at, rule },
            None => RuleEdit::Insert { at: None, rule },
        })
    }

    /// Returns the rule in a line: which windows, and what happens.
    #[must_use]
    pub fn summary(&self) -> String {
        let effects: Vec<String> = KEYS
            .iter()
            .filter_map(|spec| {
                let field = self.fields.get(spec.key)?;
                let title = spec.title.to_lowercase();
                Some(match (spec.kind, field) {
                    (FieldKind::Flag, Field::Flag(true)) => title,
                    (FieldKind::Flag, _) => format!("{title} off"),
                    _ => format!("{title} {}", field.summary()),
                })
            })
            .collect();
        format!("{}: {}", self.matcher.summary(), effects.join(", "))
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn a_rule_reads_into_fields_and_back() {
        let value = json!({
            "match": { "app_id": "kitty" },
            "workspace": 2,
            "sticky": false,
        });
        let draft = RuleDraft::of(1, &value);
        assert_eq!(draft.summary(), "app id kitty: workspace 2, sticky off");
        assert_eq!(draft.edit(), Ok(RuleEdit::Replace { at: 1, rule: value }));
    }

    #[test]
    fn a_new_rule_must_do_something() {
        let mut draft = RuleDraft::new("steam");
        assert!(draft.edit().is_err());
        draft.set(&KEYS[0], true);
        assert_eq!(
            draft.edit(),
            Ok(RuleEdit::Insert {
                at: None,
                rule: json!({ "match": { "app_id": "steam" }, "workspace": 1 }),
            })
        );
    }
}
