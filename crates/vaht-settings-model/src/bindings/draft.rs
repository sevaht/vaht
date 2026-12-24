//! A binding being added or changed.

use vaht_ipc::{Binding, BindingEdit, BindingTable, KeyModePopup};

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
    /// What the popup of its key mode said when the draft was made.
    ///
    /// It is the default for a binding that is not in a key mode.
    pub popup: KeyModePopup,
    /// What the popup says its key does, as typed.
    pub label: String,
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
            BindingTable::Keys
            | BindingTable::KeyMode(_)
            | BindingTable::Switches
            | BindingTable::Modifiers => String::new(),
        };
        Self {
            table,
            original: None,
            is_bound: false,
            triggers: vec![trigger],
            command: CommandDraft::default(),
            popup: KeyModePopup::default(),
            label: String::new(),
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
            popup: KeyModePopup::default(),
            label: String::new(),
        }
    }

    /// Returns the draft with `popup` as what its key mode's popup says.
    ///
    /// It also gives the label that popup has for the key being changed.
    #[must_use]
    pub fn with_popup(mut self, popup: KeyModePopup) -> Self {
        self.label = self
            .original
            .as_ref()
            .and_then(|trigger| popup.labels.get(trigger))
            .cloned()
            .unwrap_or_default();
        self.popup = popup;
        self
    }

    /// Returns whether the popup has a label to give the key.
    ///
    /// It does when the binding is in a key mode and is one key.
    #[must_use]
    pub fn has_label(&self) -> bool {
        matches!(self.table, BindingTable::KeyMode(_)) && self.triggers.len() == 1
    }

    /// Returns a draft of a new binding doing what this one does.
    #[must_use]
    pub fn duplicated(&self) -> Self {
        Self {
            command: self.command.clone(),
            popup: self.popup.clone(),
            ..Self::new(self.table.clone())
        }
    }

    /// Returns whether its triggers are pressed on the mouse.
    #[must_use]
    pub const fn is_mouse(&self) -> bool {
        matches!(self.table, BindingTable::Mouse(_))
    }

    /// Returns whether its trigger is fixed: a switch's or a modifier's.
    #[must_use]
    pub const fn has_fixed_trigger(&self) -> bool {
        matches!(self.table, BindingTable::Switches | BindingTable::Modifiers)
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
        let popup = self.popup_edit(&trigger);
        let set = BindingEdit::Set {
            table: self.table.clone(),
            trigger,
            command,
        };
        Ok(rename.into_iter().chain([set]).chain(popup).collect())
    }

    /// Returns the edit that gives the popup the label typed for the key
    /// `trigger`, if that changes it.
    fn popup_edit(&self, trigger: &str) -> Option<BindingEdit> {
        let BindingTable::KeyMode(mode) = &self.table else {
            return None;
        };
        if !self.has_label() {
            return None;
        }
        // The label the old key had goes with it to its new name.
        let mut before = self.popup.clone();
        if let Some(original) = self.original.as_deref().filter(|from| *from != trigger)
            && let Some(label) = before.labels.remove(original)
        {
            before.labels.insert(trigger.to_owned(), label);
        }
        let mut after = before.clone();
        let label = self.label.trim();
        if label.is_empty() {
            after.labels.remove(trigger);
        } else {
            after.labels.insert(trigger.to_owned(), label.to_owned());
        }
        (after != before).then(|| BindingEdit::SetPopup {
            mode: mode.clone(),
            popup: after,
        })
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
    fn a_key_modes_binding_gives_its_key_a_label_in_the_popup() {
        let mode = BindingTable::KeyMode("power".to_owned());
        let popup = KeyModePopup {
            title: Some("Power".to_owned()),
            ..KeyModePopup::default()
        };
        let mut draft = BindingDraft::of(mode.clone(), &binding("L")).with_popup(popup.clone());
        assert_eq!(
            draft
                .edits(&["L"])
                .expect("the test's draft is complete")
                .len(),
            1,
            "no label, no change"
        );
        draft.label = " Lock the screen ".to_owned();
        let edits = draft.edits(&["L"]).expect("the test's draft is complete");
        let [
            BindingEdit::Set { .. },
            BindingEdit::SetPopup {
                mode: of,
                popup: said,
            },
        ] = edits.as_slice()
        else {
            panic!("a set, then the popup: {edits:?}");
        };
        assert_eq!(of, "power");
        assert_eq!(said.title, popup.title, "the rest of the popup is kept");
        assert_eq!(said.labels["L"], "Lock the screen");
        // A new key's label is its own.
        let mut added = BindingDraft::new(mode);
        added.triggers = vec!["S".to_owned()];
        added.command = CommandDraft::of(&json!("close"));
        added.label = "Suspend".to_owned();
        let edits = added.edits(&["L"]).expect("the test's draft is complete");
        assert!(
            matches!(edits.last(), Some(BindingEdit::SetPopup { .. })),
            "{edits:?}"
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
