//! What the taskbar buttons of the Interface tab decide.
//!
//! Those of the user's own, each a label, an icon or both, and a command for
//! every mouse button and the wheel, which can open a menu.

use std::collections::BTreeMap;

use serde_json::{Value, json};
use vaht_ipc::{ConfigEdit, Scope};
use vaht_settings_model::bindings::CommandDraft;
use vaht_settings_model::outputs::interface_changes;
use vaht_settings_model::outputs::taskbar_buttons::{ButtonDraft, ButtonEdits};

use super::Outputs;
use crate::editing::completion::Completion;
use crate::outputs::link::{Command, Link};

/// The key of the taskbar's widgets.
const WIDGETS: [&str; 2] = ["taskbar", "widgets"];

/// The menus vaht's actions open, by name, with the action that opens each.
///
/// Every other menu is opened by `custom-menu <name>`.
const OPENED_BY_ACTIONS: [(&str, &str); 3] = [
    ("root", "root-menu"),
    ("window", "window-menu"),
    ("workspace", "workspace-menu"),
];

/// A menu, and the command that opens it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct MenuOpener {
    /// The menu's name.
    pub(crate) menu: String,
    /// The command line that opens it.
    pub(crate) command: String,
}

/// A button in the list of them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ButtonRow {
    /// Its name.
    pub(crate) name: String,
    /// What the list says of it: its name, label, and whether it is vaht's.
    pub(crate) words: String,
}

/// The button being added or changed.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct ButtonEditing {
    /// What the fields say.
    pub(crate) draft: ButtonDraft,
    /// The words that could finish the command line being typed.
    pub(crate) completion: Completion,
    /// Whether the edits were sent and are not yet answered.
    pub(crate) is_sent: bool,
    /// Why the fields make no button, or vaht refused it.
    pub(crate) problem: Option<String>,
    /// Which editing it is, so the window makes new fields for another.
    pub(crate) number: u64,
    /// How many times a click's command has changed form (a line added or
    /// taken away), so the window makes its fields anew.
    pub(crate) shape: u64,
}

impl ButtonEditing {
    /// Takes vaht's refusal of what was sent.
    pub(super) fn refused(&mut self, why: String) {
        self.is_sent = false;
        self.problem = Some(why);
    }
}

/// What the buttons of the editor ask.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ButtonAsked {
    /// Make the button what the fields say.
    Apply,
    /// Leave it as it was.
    Cancel,
    /// Take it away, or put back vaht's own.
    Remove,
}

impl<L: Link> Outputs<L> {
    /// Returns the taskbar button being added or changed, if one is.
    pub(crate) const fn button(&self) -> Option<&ButtonEditing> {
        self.button.as_ref()
    }

    /// Returns each button of the user's own, in a line.
    pub(crate) fn button_rows(&self) -> Vec<ButtonRow> {
        self.buttons
            .iter()
            .map(|(name, value)| {
                let mut words = value
                    .get("label")
                    .and_then(Value::as_str)
                    .map_or_else(|| name.clone(), |label| format!("{name}: {label}"));
                match self.built_in_buttons.get(name) {
                    Some(built_in) if built_in == value => words.push_str(" (built in)"),
                    Some(_) => words.push_str(" (changed)"),
                    None => {}
                }
                ButtonRow {
                    name: name.clone(),
                    words,
                }
            })
            .collect()
    }

    /// Takes the buttons and menus vaht said; a button edit that was sent
    /// and not refused is done.
    pub(super) fn read_buttons(&mut self, buttons: BTreeMap<String, Value>, menus: Vec<String>) {
        let is_new_list = self.buttons.keys().ne(buttons.keys());
        self.buttons = buttons;
        self.menu_names = menus;
        if is_new_list {
            self.build_form();
        }
        if self.button.as_ref().is_some_and(|button| button.is_sent) {
            self.button = None;
        }
    }

    /// Opens the button `name` to change, or a new one for none.
    pub(crate) fn open_button(&mut self, name: Option<&str>) {
        let draft = match name.and_then(|name| Some((name, self.buttons.get(name)?))) {
            Some((name, value)) => {
                let mut draft = ButtonDraft::of(name, value);
                draft.is_shown = self
                    .default_widgets()
                    .contains(&ButtonDraft::widget_of(name));
                draft.is_built_in = self.built_in_buttons.contains_key(name);
                draft
            }
            None => ButtonDraft::default(),
        };
        self.button_editings += 1;
        self.button = Some(ButtonEditing {
            draft,
            completion: Completion::default(),
            is_sent: false,
            problem: None,
            number: self.button_editings,
            shape: 0,
        });
    }

    /// Changes the button being edited through `edit`, as typing does.
    pub(crate) fn edit_button(&mut self, edit: impl FnOnce(&mut ButtonDraft)) {
        if let Some(button) = &mut self.button {
            edit(&mut button.draft);
        }
    }

    /// Changes the command of the click at `click` through `edit`, as
    /// typing does.
    pub(crate) fn edit_click(&mut self, click: usize, edit: impl FnOnce(&mut CommandDraft)) {
        if let Some(click) = self
            .button
            .as_mut()
            .and_then(|button| button.draft.clicks.get_mut(click))
        {
            edit(&mut click.command);
        }
    }

    /// Changes the form of the command of the click at `click` through
    /// `edit`; its fields are made anew.
    pub(crate) fn reshape_click(&mut self, click: usize, edit: impl FnOnce(&mut CommandDraft)) {
        self.edit_click(click, edit);
        if let Some(button) = &mut self.button {
            button.shape += 1;
        }
    }

    /// Has the click at `click` open the menu of `opener`.
    pub(crate) fn open_menu_on(&mut self, click: usize, opener: &MenuOpener) {
        self.reshape_click(click, |command| {
            *command = CommandDraft::Steps {
                steps: vec![opener.command.clone()],
                repeat: None,
            };
        });
    }

    /// The command line `line` is being typed: vaht is asked what could
    /// finish it, once for each line.
    pub(crate) fn complete(&mut self, line: &str) {
        let asked = self
            .button
            .as_mut()
            .and_then(|button| button.completion.typed(line));
        if let Some(line) = asked {
            self.link.send(Command::Complete(line));
        }
    }

    /// Returns each menu there is, with the command that opens it.
    pub(crate) fn menu_openers(&self) -> Vec<MenuOpener> {
        self.menu_names
            .iter()
            .map(|name| MenuOpener {
                menu: name.clone(),
                command: OPENED_BY_ACTIONS
                    .iter()
                    .find(|(known, _)| known == name)
                    .map_or_else(
                        || format!("custom-menu {name}"),
                        |(_, action)| (*action).to_owned(),
                    ),
            })
            .collect()
    }

    /// Returns what the button that takes the button away says, if it can be:
    /// one vaht describes is put back, and only once it is changed; any other
    /// is removed.
    pub(crate) fn removal_label(&self) -> Option<&'static str> {
        let draft = &self.button.as_ref()?.draft;
        if draft.is_built_in {
            let is_changed = draft
                .original
                .as_ref()
                .is_some_and(|name| self.built_in_buttons.get(name) != self.buttons.get(name));
            is_changed.then_some("Put back how vaht has it")
        } else {
            draft.original.is_some().then_some("Remove button")
        }
    }

    /// Returns the widgets every output shows unless it lists its own.
    fn default_widgets(&self) -> Vec<String> {
        let shown = self.model.shown_interface();
        let said = shown
            .said_for(&Scope::default(), &WIDGETS)
            .map(|(_, value)| value.clone());
        said.or_else(|| self.form.as_ref()?.default_at(&WIDGETS))
            .and_then(|widgets| {
                widgets.as_array().map(|items| {
                    items
                        .iter()
                        .filter_map(|item| item.as_str().map(str::to_owned))
                        .collect()
                })
            })
            .unwrap_or_default()
    }

    /// Does what `asked` asks of the button being edited.
    pub(crate) fn act_on_button(&mut self, asked: ButtonAsked) {
        let widgets = self.default_widgets();
        let Some(editing) = &mut self.button else {
            return;
        };
        if editing.is_sent {
            return;
        }
        editing.problem = None;
        let edits = match asked {
            ButtonAsked::Cancel => {
                self.button = None;
                return;
            }
            ButtonAsked::Apply => editing.draft.edits(&self.buttons, &widgets),
            ButtonAsked::Remove => editing.draft.original.as_deref().map_or_else(
                || Err("there is no button to remove".to_owned()),
                |name| {
                    if editing.draft.is_built_in {
                        ButtonDraft::put_back(name)
                    } else {
                        ButtonDraft::removal(name, &widgets)
                    }
                },
            ),
        };
        match edits {
            Ok(edits) => {
                if self.send_button_edits(edits)
                    && let Some(editing) = &mut self.button
                {
                    editing.is_sent = true;
                }
            }
            Err(problem) => editing.problem = Some(problem),
        }
    }

    /// Sends `edits`: the button's, then the taskbar's widgets if they change.
    /// Returns whether anything was sent.
    fn send_button_edits(&mut self, edits: ButtonEdits) -> bool {
        let mut all: Vec<ConfigEdit> = edits.settings;
        if let Some(widgets) = edits.widgets
            && let Some(edit) =
                interface_changes::own(&Scope::default(), &WIDGETS, Some(json!(widgets)))
        {
            match self.model.edit_interface(vec![edit]) {
                Ok(edits) => all.extend(edits),
                Err(why) => {
                    if let Some(editing) = &mut self.button {
                        editing.problem = Some(why);
                    }
                    return false;
                }
            }
        }
        self.send(Command::EditSettings(all));
        true
    }
}
