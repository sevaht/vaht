//! A command as the window's fields hold it.

use serde_json::{Map, Value};

/// That a command runs again while its key is held.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Repeat {
    /// Times a second; empty for the keyboard's own rate.
    pub rate: String,
}

/// What a binding does, being edited.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CommandDraft {
    /// One command line, or several run in order.
    Steps {
        /// Each command line.
        steps: Vec<String>,
        /// Whether it repeats.
        repeat: Option<Repeat>,
    },
    /// Any other form, as TOML writes it.
    Written(String),
}

impl Default for CommandDraft {
    fn default() -> Self {
        Self::Steps {
            steps: vec![String::new()],
            repeat: None,
        }
    }
}

impl CommandDraft {
    /// The key a form's text is read under.
    const KEY: &str = "command";

    /// Returns the fields for the command `value`; empty ones for none
    /// (`null`), as a switch that does nothing has.
    #[must_use]
    pub fn of(value: &Value) -> Self {
        if value.is_null() {
            return Self::default();
        }
        if let Some(steps) = Self::steps_of(value) {
            return Self::Steps {
                steps,
                repeat: None,
            };
        }
        let repeated = value.as_object().and_then(|form| {
            let steps = Self::steps_of(form.get("repeat")?)?;
            let is_plain = form.keys().all(|key| key == "repeat" || key == "rate");
            let rate = match form.get("rate") {
                None => String::new(),
                Some(rate) => rate.as_u64()?.to_string(),
            };
            is_plain.then_some(Self::Steps {
                steps,
                repeat: Some(Repeat { rate }),
            })
        });
        repeated.unwrap_or_else(|| {
            Self::Written(toml::Value::try_from(value).map_or_else(
                |_unwritable| value.to_string(),
                |written| written.to_string(),
            ))
        })
    }

    /// Returns the command the fields say.
    ///
    /// # Errors
    ///
    /// Returns what is wrong, for a person.
    pub fn value(&self) -> Result<Value, String> {
        match self {
            Self::Steps { steps, repeat } => {
                let steps: Vec<Value> = steps
                    .iter()
                    .map(|step| step.trim())
                    .filter(|step| !step.is_empty())
                    .map(Value::from)
                    .collect();
                let command = match steps.as_slice() {
                    [] => return Err("say what the binding does".to_owned()),
                    [one] => one.clone(),
                    _ => Value::Array(steps),
                };
                let Some(repeat) = repeat else {
                    return Ok(command);
                };
                let mut form = Map::from_iter([("repeat".to_owned(), command)]);
                let rate = repeat.rate.trim();
                if !rate.is_empty() {
                    let rate: u32 = rate
                        .parse()
                        .map_err(|_not_a_number| format!("`{rate}` is not a number of times"))?;
                    form.insert("rate".to_owned(), rate.into());
                }
                Ok(Value::Object(form))
            }
            Self::Written(text) => {
                let table: toml::Table = format!("{} = {text}", Self::KEY)
                    .parse()
                    .map_err(|error: toml::de::Error| error.message().to_owned())?;
                let value = table
                    .get(Self::KEY)
                    .ok_or_else(|| "say what the binding does".to_owned())?;
                serde_json::to_value(value).map_err(|error| error.to_string())
            }
        }
    }

    /// Returns the command in a line, for a list.
    #[must_use]
    pub fn summary(&self) -> String {
        match self {
            Self::Steps { steps, repeat } => {
                let mut line = steps.join(", then ");
                if repeat.is_some() {
                    line.push_str(" (repeats while held)");
                }
                line
            }
            Self::Written(text) => text.clone(),
        }
    }

    /// Returns `line` with the word being typed, its last, replaced by
    /// `name` and a space after it.
    #[must_use]
    pub fn completed(line: &str, name: &str) -> String {
        let before = line.rfind(char::is_whitespace).map_or(0, |space| space + 1);
        format!("{}{name} ", &line[..before])
    }

    /// Returns the command lines `value` is, if it is one or a list of them.
    fn steps_of(value: &Value) -> Option<Vec<String>> {
        match value {
            Value::String(line) => Some(vec![line.clone()]),
            Value::Array(lines) => lines
                .iter()
                .map(|line| line.as_str().map(str::to_owned))
                .collect(),
            Value::Null | Value::Bool(_) | Value::Number(_) | Value::Object(_) => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use rstest::rstest;
    use serde_json::json;

    use super::*;

    #[rstest]
    #[case::one(json!("close"), "close")]
    #[case::several(json!(["raise", "focus"]), "raise, then focus")]
    #[case::repeated(
        json!({ "repeat": "brightness up", "rate": 20 }),
        "brightness up (repeats while held)"
    )]
    fn a_command_reads_into_fields_and_back(#[case] value: Value, #[case] summary: &str) {
        let draft = CommandDraft::of(&value);
        assert_eq!(draft.summary(), summary);
        assert_eq!(draft.value(), Ok(value));
    }

    #[rstest]
    #[case::first_word("work", "workspace", "workspace ")]
    #[case::an_argument("snap-step le", "left", "snap-step left ")]
    fn a_completion_replaces_the_word_being_typed(
        #[case] line: &str,
        #[case] name: &str,
        #[case] expected: &str,
    ) {
        assert_eq!(CommandDraft::completed(line, name), expected);
    }

    #[test]
    fn another_form_is_edited_as_its_text() {
        let value = json!({ "action": "next-window", "windows": { "workspace": "current" } });
        let draft = CommandDraft::of(&value);
        assert!(matches!(draft, CommandDraft::Written(_)), "{draft:?}");
        assert_eq!(draft.value(), Ok(value));
    }

    #[rstest]
    #[case::nothing(CommandDraft::default(), "say what")]
    #[case::bad_rate(
        CommandDraft::Steps {
            steps: vec!["close".to_owned()],
            repeat: Some(Repeat { rate: "often".to_owned() }),
        },
        "not a number"
    )]
    #[case::bad_text(CommandDraft::Written("{".to_owned()), "")]
    fn fields_that_say_no_command_are_explained(
        #[case] draft: CommandDraft,
        #[case] expected: &str,
    ) {
        let error = draft.value().expect_err("no command");
        assert!(error.contains(expected), "{error}");
    }
}
