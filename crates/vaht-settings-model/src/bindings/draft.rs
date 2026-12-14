//! A binding being added or changed.

use vaht_ipc::{Binding, BindingEdit, BindingTable};

use super::command::CommandDraft;
use super::mouse::MouseChord;

/// Why a draft makes no edit.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum DraftProblem {
    /// No key or button is given.
    #[error("say what is pressed")]
    NoTrigger,
    /// The trigger is another binding's.
    #[error("`{0}` is bound already")]
    Taken(String),
    /// The command cannot be read.
    #[error("{0}")]
    Command(String),
}

/// What the user has typed and chosen for one binding.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BindingDraft {
    /// Where it is.
    pub table: BindingTable,
    /// The trigger of the binding changed; none for a new one.
    pub original: Option<String>,
    /// Whether there is a binding to remove.
    pub is_bound: bool,
    /// The triggers that run it, any one of them.
    pub triggers: Vec<String>,
    /// What it does.
    pub command: CommandDraft,
}

impl BindingDraft {
    /// What separates the triggers of one binding.
    const SEPARATOR: &str = "|";

    /// Returns an empty draft of a binding to add to `table`.
    #[must_use]
    pub fn new(table: BindingTable) -> Self {
        // A mouse trigger starts as what its boxes show.
        let trigger = match table {
            BindingTable::Mouse(_) => MouseChord::default().to_string(),
            BindingTable::Keys | BindingTable::KeyMode(_) | BindingTable::Switches => String::new(),
        };
        Self {
            table,
            original: None,
            is_bound: false,
            triggers: vec![trigger],
            command: CommandDraft::default(),
        }
    }

    /// Returns the draft of `binding`, of `table`, to change it.
    #[must_use]
    pub fn of(table: BindingTable, binding: &Binding) -> Self {
        Self {
            table,
            original: Some(binding.trigger.clone()),
            is_bound: !binding.command.is_null(),
            triggers: binding
                .trigger
                .split(Self::SEPARATOR)
                .map(|trigger| trigger.trim().to_owned())
                .collect(),
            command: CommandDraft::of(&binding.command),
        }
    }

    /// Returns a draft of a new binding doing what this one does.
    #[must_use]
    pub fn duplicated(&self) -> Self {
        Self {
            command: self.command.clone(),
            ..Self::new(self.table.clone())
        }
    }

    /// Returns whether its triggers are pressed on the mouse.
    #[must_use]
    pub const fn is_mouse(&self) -> bool {
        matches!(self.table, BindingTable::Mouse(_))
    }

    /// Returns whether it is a switch's, whose trigger is fixed.
    #[must_use]
    pub const fn is_switch(&self) -> bool {
        matches!(self.table, BindingTable::Switches)
    }

    /// Returns the edits that make the binding so, in a table whose triggers
    /// are `bound`.
    ///
    /// # Errors
    ///
    /// Returns why there are none. What the triggers and command mean is
    /// vaht's to check.
    pub fn edits(&self, bound: &[&str]) -> Result<Vec<BindingEdit>, DraftProblem> {
        let trigger = self.trigger()?;
        let command = self.command.value().map_err(DraftProblem::Command)?;
        let is_new_name = self.original.as_deref() != Some(trigger.as_str());
        if is_new_name && bound.contains(&trigger.as_str()) {
            return Err(DraftProblem::Taken(trigger));
        }
        let rename =
            self.original
                .as_ref()
                .filter(|_| is_new_name)
                .map(|from| BindingEdit::Rename {
                    table: self.table.clone(),
                    from: from.clone(),
                    to: trigger.clone(),
                });
        let set = BindingEdit::Set {
            table: self.table.clone(),
            trigger,
            command,
        };
        Ok(rename.into_iter().chain([set]).collect())
    }

    /// Returns the triggers as the file writes them.
    fn trigger(&self) -> Result<String, DraftProblem> {
        let triggers: Vec<&str> = self
            .triggers
            .iter()
            .map(|trigger| trigger.trim())
            .filter(|trigger| !trigger.is_empty())
            .collect();
        if triggers.is_empty() {
            return Err(DraftProblem::NoTrigger);
        }
        // A binding opened and not retyped keeps its spacing.
        if let Some(original) = &self.original
            && original
                .split(Self::SEPARATOR)
                .map(str::trim)
                .eq(triggers.iter().copied())
        {
            return Ok(original.clone());
        }
        Ok(triggers.join(&format!(" {} ", Self::SEPARATOR)))
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn binding(trigger: &str) -> Binding {
        Binding {
            trigger: trigger.to_owned(),
            command: json!("close"),
        }
    }

    #[test]
    fn a_new_trigger_renames_the_binding_where_it_is() {
        let mut draft = BindingDraft::of(BindingTable::Keys, &binding("Alt+F4"));
        draft.triggers.push("Super+Q".to_owned());
        assert_eq!(
            draft.edits(&["Alt+F4"]),
            Ok(vec![
                BindingEdit::Rename {
                    table: BindingTable::Keys,
                    from: "Alt+F4".to_owned(),
                    to: "Alt+F4 | Super+Q".to_owned(),
                },
                BindingEdit::Set {
                    table: BindingTable::Keys,
                    trigger: "Alt+F4 | Super+Q".to_owned(),
                    command: json!("close"),
                },
            ])
        );
    }

    #[test]
    fn a_binding_left_as_it_was_keeps_its_spacing() {
        let draft = BindingDraft::of(BindingTable::Keys, &binding("a|b"));
        assert_eq!(
            draft.edits(&["a|b"]),
            Ok(vec![BindingEdit::Set {
                table: BindingTable::Keys,
                trigger: "a|b".to_owned(),
                command: json!("close"),
            }])
        );
    }

    #[test]
    fn a_new_binding_does_not_take_anothers_trigger() {
        let mut draft = BindingDraft::new(BindingTable::Keys);
        assert_eq!(draft.edits(&[]), Err(DraftProblem::NoTrigger));
        draft.triggers = vec!["Alt+F4".to_owned()];
        draft.command = CommandDraft::of(&json!("kill"));
        assert_eq!(
            draft.edits(&["Alt+F4"]),
            Err(DraftProblem::Taken("Alt+F4".to_owned()))
        );
    }
}
