//! What the Bindings window shows and decides, without drawing anything.
//!
//! [`BindingsModel`] holds the tables vaht said (`bindings-read`) and gives
//! each [`Tab`]'s groups of rows, narrowed by a search. A binding being
//! edited is a [`BindingDraft`]: what the user has typed and chosen, which
//! becomes the edits to send. A trigger's mouse form is a [`MouseChord`],
//! and a command's fields a [`CommandDraft`].

mod command;
mod draft;
mod mouse;
mod templates;

use std::collections::BTreeMap;

use vaht_ipc::{Binding, BindingList, BindingTable, KeyModePopup, MouseContext, SwitchFlip};

pub use command::{CommandDraft, Repeat};
pub use draft::{BindingDraft, DraftProblem};
pub use mouse::{Gesture, MouseChord};
pub use templates::{
    KeyDraft, KeyKind, TEMPLATES, Template, TemplateDraft, TemplateKey, TemplateProblem,
};

/// A page of the window.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Tab {
    /// `[keys]`.
    #[default]
    Keys,
    /// The key modes.
    Modes,
    /// The mouse, a group for each context.
    Mouse,
    /// `[switches]`: the lid and tablet mode.
    Switches,
}

impl Tab {
    /// Every tab, in the order shown.
    pub const ALL: [Self; 4] = [Self::Keys, Self::Modes, Self::Mouse, Self::Switches];

    /// Returns what the tab says.
    #[must_use]
    pub const fn title(self) -> &'static str {
        match self {
            Self::Keys => "Keys",
            Self::Modes => "Key modes",
            Self::Mouse => "Mouse",
            Self::Switches => "Switches",
        }
    }

    /// Returns the tab `steps` after this one, going round.
    #[must_use]
    pub fn after(self, steps: usize) -> Self {
        let at = Self::ALL.iter().position(|tab| *tab == self).unwrap_or(0);
        Self::ALL[(at + steps) % Self::ALL.len()]
    }

    /// Returns whether `table` is shown on this tab.
    const fn shows(self, table: &BindingTable) -> bool {
        matches!(
            (self, table),
            (Self::Keys, BindingTable::Keys)
                | (Self::Modes, BindingTable::KeyMode(_))
                | (Self::Mouse, BindingTable::Mouse(_))
                | (Self::Switches, BindingTable::Switches)
        )
    }
}

/// One binding as a list shows it.
#[derive(Debug, Clone, PartialEq)]
pub struct Row<'model> {
    /// The binding.
    pub binding: &'model Binding,
    /// What runs it: the trigger, or what a switch's means.
    pub name: &'model str,
    /// What it does, in a line.
    pub summary: String,
}

/// A table's rows under its heading.
#[derive(Debug, Clone, PartialEq)]
pub struct Group<'model> {
    /// Which table.
    pub table: &'model BindingTable,
    /// The bindings that match the search.
    pub rows: Vec<Row<'model>>,
}

/// The bindings as vaht says they are.
#[derive(Debug, Clone, Default)]
pub struct BindingsModel {
    /// Every table.
    tables: Vec<BindingList>,
    /// What each key mode's popup says, for the modes the file says anything
    /// of.
    popups: BTreeMap<String, KeyModePopup>,
    /// The words searched for.
    search: String,
}

impl BindingsModel {
    /// Takes the tables and popups vaht said. Every switch is listed, one
    /// that does nothing with a `null` command.
    pub fn read(&mut self, tables: Vec<BindingList>, popups: BTreeMap<String, KeyModePopup>) {
        self.tables = tables;
        self.popups = popups;
        for list in &mut self.tables {
            if list.table != BindingTable::Switches {
                continue;
            }
            list.bindings = SwitchFlip::ALL
                .map(|flip| {
                    list.bindings
                        .iter()
                        .find(|binding| binding.trigger == flip.name())
                        .cloned()
                        .unwrap_or_else(|| Binding {
                            trigger: flip.name().to_owned(),
                            command: serde_json::Value::Null,
                        })
                })
                .into();
        }
    }

    /// Shows only the bindings whose trigger or command has every word of
    /// `words`, in any letter case.
    pub fn search(&mut self, words: &str) {
        self.search = words.to_lowercase();
    }

    /// Returns the groups `tab` shows. A table without a match is left out
    /// while searching.
    #[must_use]
    pub fn groups(&self, tab: Tab) -> Vec<Group<'_>> {
        let is_searching = !self.search.trim().is_empty();
        self.tables
            .iter()
            .filter(|list| tab.shows(&list.table))
            .map(|list| Group {
                table: &list.table,
                rows: list
                    .bindings
                    .iter()
                    .map(|binding| Row {
                        binding,
                        name: trigger_name(&list.table, &binding.trigger),
                        summary: if binding.command.is_null() {
                            "does nothing".to_owned()
                        } else {
                            CommandDraft::of(&binding.command).summary()
                        },
                    })
                    .filter(|row| self.matches(row))
                    .collect(),
            })
            .filter(|group| !is_searching || !group.rows.is_empty())
            .collect()
    }

    /// Returns the triggers `table` binds, as written.
    #[must_use]
    pub fn triggers(&self, table: &BindingTable) -> Vec<&str> {
        self.tables
            .iter()
            .filter(|list| list.table == *table)
            .flat_map(|list| &list.bindings)
            .map(|binding| binding.trigger.as_str())
            .collect()
    }

    /// Returns what the popup of the key mode `mode` says.
    #[must_use]
    pub fn popup(&self, mode: &str) -> KeyModePopup {
        self.popups.get(mode).cloned().unwrap_or_default()
    }

    /// Returns `draft` knowing what the popup of its key mode says, so that
    /// it can edit the binding's label; any other draft is as it was.
    #[must_use]
    pub fn with_popup(&self, draft: BindingDraft) -> BindingDraft {
        match &draft.table {
            BindingTable::KeyMode(mode) => {
                let popup = self.popup(mode);
                draft.with_popup(popup)
            }
            BindingTable::Keys | BindingTable::Mouse(_) | BindingTable::Switches => draft,
        }
    }

    /// Returns the key modes' names.
    #[must_use]
    pub fn modes(&self) -> Vec<&str> {
        self.tables
            .iter()
            .filter_map(|list| match &list.table {
                BindingTable::KeyMode(mode) => Some(mode.as_str()),
                BindingTable::Keys | BindingTable::Mouse(_) | BindingTable::Switches => None,
            })
            .collect()
    }

    /// Returns whether `row` has every word searched for.
    fn matches(&self, row: &Row<'_>) -> bool {
        let text = format!("{}\n{}\n{}", row.binding.trigger, row.name, row.summary).to_lowercase();
        self.search
            .split_whitespace()
            .all(|word| text.contains(word))
    }
}

/// Returns what heads the group of `table`.
#[must_use]
pub fn heading(table: &BindingTable) -> String {
    match table {
        BindingTable::Keys => "Keys".to_owned(),
        BindingTable::KeyMode(mode) => format!("Key mode: {mode}"),
        BindingTable::Mouse(context) => explanation(*context).0.to_owned(),
        BindingTable::Switches => "Switches".to_owned(),
    }
}

/// Returns what a list calls `trigger`, of `table`: for a switch, what
/// flips it.
#[must_use]
pub fn trigger_name<'trigger>(table: &BindingTable, trigger: &'trigger str) -> &'trigger str {
    if *table != BindingTable::Switches {
        return trigger;
    }
    SwitchFlip::ALL
        .into_iter()
        .find(|flip| flip.name() == trigger)
        .map_or(trigger, |flip| match flip {
            SwitchFlip::LidClose => "The lid closes",
            SwitchFlip::LidOpen => "The lid opens",
            SwitchFlip::TabletModeOn => "Folded into a tablet",
            SwitchFlip::TabletModeOff => "Unfolded into a laptop",
        })
}

/// Returns what a mouse context is called and where it applies.
#[must_use]
pub const fn explanation(context: MouseContext) -> (&'static str, &'static str) {
    match context {
        MouseContext::Desktop => ("Desktop", "Where there is no window."),
        MouseContext::Titlebar => (
            "Titlebar",
            "A window's titlebar, apart from its buttons, with the lines around it.",
        ),
        MouseContext::Window => (
            "Window",
            "Anywhere on a window, frame included; normally with a modifier.",
        ),
        MouseContext::Border => ("Border", "A window's lines below its titlebar."),
        MouseContext::Taskbar => ("Taskbar", "The taskbar."),
        MouseContext::WindowListEntry => (
            "Window list entry",
            "A window's entry in the taskbar's list.",
        ),
        MouseContext::Handle => ("Handle", "The strip along a window's bottom."),
        MouseContext::GripLeft => ("Left grip", "The left end of a window's handle."),
        MouseContext::GripRight => ("Right grip", "The right end of a window's handle."),
    }
}

#[cfg(test)]
mod tests {
    use rstest::rstest;
    use serde_json::json;

    use super::*;

    fn model() -> BindingsModel {
        let binding = |trigger: &str, command: serde_json::Value| Binding {
            trigger: trigger.to_owned(),
            command,
        };
        let mut model = BindingsModel::default();
        model.read(
            vec![
                BindingList {
                    table: BindingTable::Keys,
                    bindings: vec![
                        binding("Super+T", json!("exec kitty")),
                        binding("Alt+F4", json!("close")),
                    ],
                },
                BindingList {
                    table: BindingTable::Mouse(MouseContext::Desktop),
                    bindings: vec![binding("Right", json!("root-menu"))],
                },
            ],
            BTreeMap::default(),
        );
        model
    }

    #[rstest]
    #[case::by_trigger("alt", &["Alt+F4"])]
    #[case::by_command("KITTY", &["Super+T"])]
    #[case::every_word("super exec", &["Super+T"])]
    #[case::nothing("super close", &[])]
    fn a_search_keeps_the_rows_with_every_word(#[case] words: &str, #[case] kept: &[&str]) {
        let mut model = model();
        model.search(words);
        let triggers: Vec<&str> = model
            .groups(Tab::Keys)
            .iter()
            .flat_map(|group| &group.rows)
            .map(|row| row.binding.trigger.as_str())
            .collect();
        assert_eq!(triggers, kept);
    }

    #[test]
    fn every_switch_is_listed_bound_or_not() {
        let mut model = BindingsModel::default();
        model.read(
            vec![BindingList {
                table: BindingTable::Switches,
                bindings: vec![Binding {
                    trigger: "lid-open".to_owned(),
                    command: json!("reload"),
                }],
            }],
            BTreeMap::default(),
        );
        let rows: Vec<(&str, String)> = model
            .groups(Tab::Switches)
            .into_iter()
            .flat_map(|group| group.rows)
            .map(|row| (row.name, row.summary))
            .collect();
        assert_eq!(
            rows,
            [
                ("The lid closes", "does nothing".to_owned()),
                ("The lid opens", "reload".to_owned()),
                ("Folded into a tablet", "does nothing".to_owned()),
                ("Unfolded into a laptop", "does nothing".to_owned()),
            ]
        );
    }

    #[test]
    fn each_tab_shows_its_own_tables() {
        let model = model();
        assert_eq!(model.groups(Tab::Keys).len(), 1);
        assert_eq!(model.groups(Tab::Modes).len(), 0);
        assert_eq!(
            model.groups(Tab::Mouse)[0].table,
            &BindingTable::Mouse(MouseContext::Desktop)
        );
    }
}
