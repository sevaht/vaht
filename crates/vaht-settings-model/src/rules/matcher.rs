//! Which windows a rule is for, as fields hold it.

use serde_json::{Map, Value};

/// Text a window's application id or title must match.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TextMatch {
    /// The text; empty for no condition.
    pub text: String,
    /// Whether it is a regular expression.
    pub is_regex: bool,
}

impl TextMatch {
    /// The key of a regular expression's table.
    const REGEX: &str = "regex";

    /// Returns the fields for `value`, if they can say it.
    fn of(value: &Value) -> Option<Self> {
        match value {
            Value::String(text) if !text.is_empty() => Some(Self {
                text: text.clone(),
                is_regex: false,
            }),
            Value::Object(table) if table.len() == 1 => Some(Self {
                text: table.get(Self::REGEX)?.as_str()?.to_owned(),
                is_regex: true,
            }),
            Value::Null
            | Value::Bool(_)
            | Value::Number(_)
            | Value::String(_)
            | Value::Array(_)
            | Value::Object(_) => None,
        }
    }

    /// Returns what the file writes for it, if it is a condition.
    fn value(&self) -> Option<Value> {
        if self.text.is_empty() {
            return None;
        }
        Some(if self.is_regex {
            Value::Object(Map::from_iter([(
                Self::REGEX.to_owned(),
                Value::from(self.text.as_str()),
            )]))
        } else {
            Value::from(self.text.as_str())
        })
    }

    /// Returns the condition on what is called `name`, in words.
    fn summary(&self, name: &str) -> Option<String> {
        let how = if self.is_regex { "matching " } else { "" };
        (!self.text.is_empty()).then(|| format!("{name} {how}{}", self.text))
    }
}

/// Whether a window must be in a state.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum State {
    /// The rule says nothing of it.
    #[default]
    Unsaid,
    /// It must be.
    Yes,
    /// It must not be.
    No,
    /// Either, said outright.
    Either,
}

impl State {
    /// Every choice, in the order offered.
    pub const ALL: [Self; 4] = [Self::Unsaid, Self::Yes, Self::No, Self::Either];

    /// Returns what a drop-down says.
    #[must_use]
    pub const fn title(self) -> &'static str {
        match self {
            Self::Unsaid => "—",
            Self::Yes => "yes",
            Self::No => "no",
            Self::Either => "either",
        }
    }
}

/// The conditions the fields can say.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct MatcherFields {
    /// On the application id.
    pub app_id: TextMatch,
    /// On the title.
    pub title: TextMatch,
    /// On the program's name for the window.
    pub tag: TextMatch,
    /// The workspace: empty for any, `current` or a number.
    pub workspace: String,
    /// On each of [`MatcherFields::STATES`].
    pub states: [State; 5],
}

impl MatcherFields {
    /// The states a window can be matched on.
    ///
    /// Each has the file's key, the field's label, and the state in a few
    /// words.
    pub const STATES: [(&str, &str, &str); 5] = [
        ("minimized", "Is minimized", "minimized"),
        ("sticky", "Is sticky", "sticky"),
        ("transient", "Is a dialog", "a dialog of another window"),
        (
            "hidden_from_window_list",
            "Is off the taskbar",
            "off the taskbar",
        ),
        ("wants_attention", "Wants attention", "wanting attention"),
    ];

    /// The workspace shown, as the file names it.
    const CURRENT: &str = "current";

    /// Returns the fields for `table`, if they can say all of it.
    fn of(table: &Map<String, Value>) -> Option<Self> {
        let mut fields = Self::default();
        for (key, value) in table {
            match key.as_str() {
                "app_id" => fields.app_id = TextMatch::of(value)?,
                "title" => fields.title = TextMatch::of(value)?,
                "tag" => fields.tag = TextMatch::of(value)?,
                "workspace" => {
                    fields.workspace = value
                        .as_str()
                        .map_or_else(|| value.to_string(), str::to_owned);
                }
                _ => {
                    let at = Self::STATES.iter().position(|(name, _, _)| name == key)?;
                    fields.states[at] = if value.as_bool() == Some(true) {
                        State::Yes
                    } else if value.as_bool() == Some(false) {
                        State::No
                    } else if value.as_str() == Some("any") {
                        State::Either
                    } else {
                        return None;
                    };
                }
            }
        }
        Some(fields)
    }

    /// Returns the table the file writes for them.
    fn value(&self) -> Result<Value, String> {
        let mut table = Map::new();
        let texts = [
            ("app_id", &self.app_id),
            ("title", &self.title),
            ("tag", &self.tag),
        ];
        for (key, text) in texts {
            if let Some(value) = text.value() {
                table.insert(key.to_owned(), value);
            }
        }
        let workspace = self.workspace.trim();
        if !workspace.is_empty() {
            let value = if workspace == Self::CURRENT {
                Value::from(workspace)
            } else {
                Value::from(workspace.parse::<u32>().map_err(|_not_a_number| {
                    format!("the workspace is `current` or a number, not `{workspace}`")
                })?)
            };
            table.insert("workspace".to_owned(), value);
        }
        for ((key, _, _), state) in Self::STATES.iter().zip(self.states) {
            let value = match state {
                State::Unsaid => continue,
                State::Yes => Value::Bool(true),
                State::No => Value::Bool(false),
                State::Either => Value::from("any"),
            };
            table.insert((*key).to_owned(), value);
        }
        Ok(Value::Object(table))
    }

    /// Returns the conditions in words.
    fn summary(&self) -> String {
        let mut words: Vec<String> = [
            self.app_id.summary("app id"),
            self.title.summary("title"),
            self.tag.summary("tag"),
            (!self.workspace.is_empty()).then(|| format!("on workspace {}", self.workspace)),
        ]
        .into_iter()
        .flatten()
        .collect();
        for ((_, _, name), state) in Self::STATES.iter().zip(self.states) {
            match state {
                State::Yes => words.push((*name).to_owned()),
                State::No => words.push(format!("not {name}")),
                State::Unsaid | State::Either => {}
            }
        }
        if words.is_empty() {
            "every window".to_owned()
        } else {
            words.join(", ")
        }
    }
}

/// Which windows, being edited.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MatcherDraft {
    /// In fields.
    Fields(MatcherFields),
    /// A form the fields cannot say, such as `not`, as TOML writes it.
    Written(String),
}

impl Default for MatcherDraft {
    fn default() -> Self {
        Self::Fields(MatcherFields::default())
    }
}

impl MatcherDraft {
    /// The key a written form is read under.
    const KEY: &str = "match";

    /// Returns the draft of the matcher `value`.
    #[must_use]
    pub fn of(value: &Value) -> Self {
        value.as_object().and_then(MatcherFields::of).map_or_else(
            || {
                Self::Written(toml::Value::try_from(value).map_or_else(
                    |_unwritable| value.to_string(),
                    |written| written.to_string(),
                ))
            },
            Self::Fields,
        )
    }

    /// Returns what the file writes for it.
    ///
    /// # Errors
    ///
    /// Returns what is wrong, for a person.
    pub fn value(&self) -> Result<Value, String> {
        match self {
            Self::Fields(fields) => fields.value(),
            Self::Written(text) => {
                let table: toml::Table = format!("{} = {text}", Self::KEY)
                    .parse()
                    .map_err(|error: toml::de::Error| error.message().to_owned())?;
                let value = table
                    .get(Self::KEY)
                    .ok_or_else(|| "say which windows".to_owned())?;
                serde_json::to_value(value).map_err(|error| error.to_string())
            }
        }
    }

    /// Returns which windows, in words.
    #[must_use]
    pub fn summary(&self) -> String {
        match self {
            Self::Fields(fields) => fields.summary(),
            Self::Written(text) => text.clone(),
        }
    }
}

#[cfg(test)]
mod tests {
    use rstest::rstest;
    use serde_json::json;

    use super::*;

    #[rstest]
    #[case::app(json!({ "app_id": "kitty" }), "app id kitty")]
    #[case::title(json!({ "title": { "regex": "St.*" } }), "title matching St.*")]
    #[case::states(
        json!({ "workspace": 2, "sticky": false, "transient": true }),
        "on workspace 2, not sticky, a dialog of another window"
    )]
    #[case::all(json!({}), "every window")]
    fn a_matcher_reads_into_fields_and_back(#[case] value: Value, #[case] summary: &str) {
        let draft = MatcherDraft::of(&value);
        assert!(matches!(draft, MatcherDraft::Fields(_)), "{draft:?}");
        assert_eq!(draft.summary(), summary);
        assert_eq!(draft.value(), Ok(value));
    }

    #[test]
    fn what_the_fields_cannot_say_is_edited_as_text() {
        let value = json!({ "not": { "app_id": "steam" } });
        let draft = MatcherDraft::of(&value);
        assert!(matches!(draft, MatcherDraft::Written(_)), "{draft:?}");
        assert_eq!(draft.value(), Ok(value));
    }
}
