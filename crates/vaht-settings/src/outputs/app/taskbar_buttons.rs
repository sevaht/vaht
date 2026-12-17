//! The taskbar buttons of the Interface tab: those of the user's own, each
//! a label, an icon or both, and a command for every mouse button and the
//! wheel, which can open a menu.

use eframe::egui::{self, Ui};
use serde_json::{Value, json};
use vaht_ipc::{ConfigEdit, Scope};
use vaht_settings_model::Form;
use vaht_settings_model::bindings::CommandDraft;
use vaht_settings_model::outputs::interface_changes;
use vaht_settings_model::outputs::taskbar_buttons::{ButtonDraft, ButtonEdits};

use super::OutputsApp;
use crate::editing::command_field::{CommandField, CommandFields, is_entered_in};
use crate::keyboard::ListItems;
use crate::outputs::link::{Command, Link};

/// The key of the taskbar's widgets.
const WIDGETS: [&str; 2] = ["taskbar", "widgets"];

/// How wide a field for text is, in points.
const FIELD_WIDTH: f32 = 260.0;

/// The space above and below the block, in points.
const BLOCK_SPACE: f32 = 8.0;

/// A menu, and the command that opens it.
#[derive(Debug, Clone, PartialEq, Eq)]
struct MenuOpener {
    /// The menu's name.
    menu: String,
    /// The command line that opens it.
    command: String,
}

/// The menus vaht's actions open, by name, with the action that opens each;
/// every other menu is opened by `custom-menu <name>`.
const OPENED_BY_ACTIONS: [(&str, &str); 3] = [
    ("root", "root-menu"),
    ("window", "window-menu"),
    ("workspace", "workspace-menu"),
];

/// The button being added or changed.
#[derive(Debug)]
pub(super) struct ButtonEditing {
    /// What the fields say.
    draft: ButtonDraft,
    /// What is known of the command being typed, for each click.
    fields: Vec<CommandField>,
    /// Whether the edits were sent and are not yet answered.
    is_sent: bool,
    /// Why the fields make no button, or vaht refused it.
    problem: Option<String>,
}

impl ButtonEditing {
    /// Returns an editing of `draft`.
    fn new(draft: ButtonDraft) -> Self {
        let fields = draft
            .clicks
            .iter()
            .map(|_| CommandField::default())
            .collect();
        Self {
            draft,
            fields,
            is_sent: false,
            problem: None,
        }
    }

    /// Takes the words that could finish `line`.
    pub(super) fn completions(&mut self, line: &str, names: &[String]) {
        for field in &mut self.fields {
            field.completions(line.to_owned(), names.to_vec());
        }
    }

    /// Returns whether the edits were sent and wait to be answered.
    pub(super) const fn is_sent(&self) -> bool {
        self.is_sent
    }

    /// Takes vaht's refusal of what was sent.
    pub(super) fn refused(&mut self, why: String) {
        self.is_sent = false;
        self.problem = Some(why);
    }
}

/// What the buttons of the editor ask.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Asked {
    /// Make the button what the fields say.
    Apply,
    /// Leave it as it was.
    Cancel,
    /// Take it away.
    Remove,
}

impl<L: Link> OutputsApp<L> {
    /// Draws the buttons of the taskbar, to add and change, under the
    /// taskbar's other interface settings.
    pub(super) fn taskbar_buttons(&mut self, ui: &mut Ui, form: &Form) {
        ui.add_space(BLOCK_SPACE);
        let widgets = self.default_widgets(form);
        ui.strong("Taskbar buttons");
        ui.separator();
        egui::Frame::group(ui.style()).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.weak(
                "Buttons of your own for the taskbar: text, an icon or both, with a command \
                 for each mouse button and the wheel, such as opening a menu. A button is the \
                 same on every output; the taskbar's Widgets setting above says where it is \
                 shown.",
            );
            self.button_list(ui, &widgets);
            if self.button.is_some() {
                ui.separator();
                self.button_fields(ui, &widgets);
            }
        });
        ui.add_space(BLOCK_SPACE);
    }

    /// Returns the widgets every output shows unless it lists its own, as
    /// `form` describes the setting.
    fn default_widgets(&self, form: &Form) -> Vec<String> {
        let shown = self.window.shown_interface();
        let said = shown
            .said_for(&Scope::default(), &WIDGETS)
            .map(|(_, value)| value.clone());
        said.or_else(|| form.default_at(&WIDGETS))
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

    /// Draws each button, to pick, and the way to add one.
    fn button_list(&mut self, ui: &mut Ui, widgets: &[String]) {
        let mut opened = None;
        let chosen = self
            .button
            .as_ref()
            .and_then(|editing| editing.draft.original.clone());
        for (name, value) in &self.buttons {
            let mut words = value
                .get("label")
                .and_then(Value::as_str)
                .map_or_else(|| name.clone(), |label| format!("{name}: {label}"));
            match self.built_in_buttons.get(name) {
                Some(built_in) if built_in == value => words.push_str(" (built in)"),
                Some(_) => words.push_str(" (changed)"),
                None => {}
            }
            let is_chosen = chosen.as_deref() == Some(name.as_str());
            let row = egui::Button::new(words)
                .selected(is_chosen)
                .frame_when_inactive(true);
            if ui.add(row).clicked() {
                let is_shown = widgets.contains(&ButtonDraft::widget_of(name));
                let mut draft = ButtonDraft::of(name, value, is_shown);
                draft.is_built_in = self.built_in_buttons.contains_key(name);
                opened = Some(draft);
            }
        }
        if self.buttons.is_empty() {
            ui.weak("There are no buttons of your own.");
        }
        if ui.button("Add button").clicked() {
            opened = Some(ButtonDraft::default());
        }
        if let Some(draft) = opened {
            self.button = Some(ButtonEditing::new(draft));
        }
    }

    /// Draws the fields of the button being edited.
    fn button_fields(&mut self, ui: &mut Ui, widgets: &[String]) {
        let menus = self.menu_commands();
        let Self { button, link, .. } = self;
        let Some(editing) = button else {
            return;
        };
        let draft = &mut editing.draft;
        ui.strong(match &draft.original {
            Some(name) => format!("Button {name}"),
            None => "New button".to_owned(),
        });
        let mut is_entered = false;
        ui.horizontal(|ui| {
            let named = ui.label("Name:");
            let field = ui
                .add_enabled(
                    !draft.is_built_in,
                    egui::TextEdit::singleline(&mut draft.name).desired_width(FIELD_WIDTH),
                )
                .labelled_by(named.id);
            is_entered |= is_entered_in(ui, &field);
            let named = ui.label("Label:");
            let field = ui
                .add(
                    egui::TextEdit::singleline(&mut draft.label)
                        .hint_text("text on the button")
                        .desired_width(FIELD_WIDTH),
                )
                .labelled_by(named.id);
            is_entered |= is_entered_in(ui, &field);
        });
        ui.horizontal(|ui| {
            let named = ui.label("Icon:");
            let field = ui
                .add(
                    egui::TextEdit::singleline(&mut draft.icon)
                        .hint_text("a theme's name or an image file")
                        .desired_width(FIELD_WIDTH),
                )
                .labelled_by(named.id);
            is_entered |= is_entered_in(ui, &field);
            ui.checkbox(&mut draft.is_shown, "Show it on the taskbar");
        });
        for (click, field) in draft.clicks.iter_mut().zip(&mut editing.fields) {
            let summary = if click.is_unset() {
                "does nothing".to_owned()
            } else {
                click.command.summary()
            };
            egui::CollapsingHeader::new(format!("{}: {summary}", click.title))
                .id_salt(click.key)
                .default_open(!click.is_unset())
                .show(ui, |ui| {
                    let fields = CommandFields {
                        name: "Does",
                        can_repeat: false,
                        start: None,
                    };
                    let mut ask = |line: &str| link.send(Command::Complete(line.to_owned()));
                    is_entered |= field.show(ui, &mut click.command, fields, &mut ask);
                    Self::menu_picker(ui, click.key, &mut click.command, &menus);
                });
        }
        let is_changed = draft
            .original
            .as_ref()
            .is_some_and(|name| self.built_in_buttons.get(name) != self.buttons.get(name));
        let asked = Self::button_buttons(ui, editing, is_changed);
        if let Some(problem) = &editing.problem {
            ui.colored_label(ui.visuals().error_fg_color, problem);
        }
        let asked = asked.or(is_entered.then_some(Asked::Apply));
        if let Some(asked) = asked {
            self.act_on_button(asked, widgets);
            // What it says is drawn in the next frame.
            ui.ctx().request_repaint();
        }
    }

    /// Draws the choice of a menu for a click to open, which puts the
    /// command that opens it in place of the click's.
    fn menu_picker(ui: &mut Ui, key: &str, command: &mut CommandDraft, menus: &[MenuOpener]) {
        ui.horizontal(|ui| {
            let named = ui.label("Or open a menu:");
            ListItems::drop_down(
                ui,
                egui::ComboBox::from_id_salt(("menu of", key)).selected_text("choose one"),
                |ui, items| {
                    for opener in menus {
                        if items.entry(ui, false, &opener.menu).clicked() {
                            *command = CommandDraft::Steps {
                                steps: vec![opener.command.clone()],
                                repeat: None,
                            };
                        }
                    }
                },
            )
            .labelled_by(named.id);
        });
    }

    /// Returns each menu there is, with the command that opens it.
    fn menu_commands(&self) -> Vec<MenuOpener> {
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

    /// Draws Apply, Cancel and, for a button there is, Remove.
    fn button_buttons(ui: &mut Ui, editing: &ButtonEditing, is_changed: bool) -> Option<Asked> {
        let mut asked = None;
        ui.horizontal(|ui| {
            if ui
                .add_enabled(!editing.is_sent, egui::Button::new("Apply"))
                .clicked()
            {
                asked = Some(Asked::Apply);
            }
            if ui.button("Cancel").clicked() {
                asked = Some(Asked::Cancel);
            }
            // One vaht describes is put back, and only once it is changed;
            // any other is removed.
            let label = if editing.draft.is_built_in {
                is_changed.then_some("Put back how vaht has it")
            } else {
                editing.draft.original.is_some().then_some("Remove button")
            };
            if let Some(label) = label
                && ui.button(label).clicked()
            {
                asked = Some(Asked::Remove);
            }
        });
        asked
    }

    /// Does what `asked` asks of the button being edited.
    fn act_on_button(&mut self, asked: Asked, widgets: &[String]) {
        let Some(editing) = &mut self.button else {
            return;
        };
        editing.problem = None;
        let edits = match asked {
            Asked::Cancel => {
                self.button = None;
                return;
            }
            Asked::Apply => editing.draft.edits(&self.buttons, widgets),
            Asked::Remove => editing.draft.original.as_deref().map_or_else(
                || Err("there is no button to remove".to_owned()),
                |name| {
                    if editing.draft.is_built_in {
                        ButtonDraft::put_back(name)
                    } else {
                        ButtonDraft::removal(name, widgets)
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
            match self.window.edit_interface(vec![edit]) {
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
