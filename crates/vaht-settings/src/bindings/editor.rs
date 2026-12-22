//! The fields of the binding being added or changed.

use eframe::egui::{self, Ui};
use vaht_ipc::BindingEdit;
use vaht_settings_model::bindings::{BindingDraft, Gesture, MouseChord, heading, trigger_name};

use super::link::{Command, Link};
use crate::editing::command_field::{CommandField, CommandFields, is_entered_in};
use crate::keyboard::ListItems;

/// How wide a trigger or command field is, in points.
const FIELD_WIDTH: f32 = 360.0;

/// What the user asked of the whole binding.
#[derive(Debug, Clone, PartialEq)]
pub(super) enum Asked {
    /// Make these edits.
    Apply(Vec<BindingEdit>),
    /// Remove the binding being changed.
    Remove(BindingEdit),
    /// Start another like it.
    Duplicate,
    /// Leave the binding as it was.
    Cancel,
}

/// The binding being edited and what is being done to its fields.
#[derive(Debug, Clone)]
pub(super) struct Editor {
    /// What the fields say.
    pub(super) draft: BindingDraft,
    /// The trigger a chord is being recorded into.
    recording: Option<usize>,
    /// What is known of the command line being typed.
    command_field: CommandField,
    /// Why the fields make no edit, or vaht refused it.
    pub(super) problem: Option<String>,
}

impl Editor {
    /// Returns an editor on `draft`.
    pub(super) fn new(draft: BindingDraft) -> Self {
        Self {
            draft,
            recording: None,
            command_field: CommandField::default(),
            problem: None,
        }
    }

    /// Puts the chord `name` recorded into the field that asked for it.
    pub(super) fn recorded(&mut self, name: Option<String>) {
        let at = self.recording.take();
        if let (Some(name), Some(trigger)) =
            (name, at.and_then(|at| self.draft.triggers.get_mut(at)))
        {
            *trigger = name;
        }
    }

    /// Takes the words that could finish `line`.
    pub(super) fn completions(&mut self, line: String, names: Vec<String>) {
        self.command_field.completions(line, names);
    }

    /// Draws the fields, and returns what the user asked of the binding, in
    /// a table whose triggers are `bound`.
    pub(super) fn show(&mut self, ui: &mut Ui, bound: &[&str], link: &impl Link) -> Option<Asked> {
        let title = match &self.draft.original {
            Some(trigger) if self.draft.has_fixed_trigger() => {
                trigger_name(&self.draft.table, trigger).to_owned()
            }
            Some(_) => format!("Change a binding: {}", heading(&self.draft.table)),
            None => format!("New binding: {}", heading(&self.draft.table)),
        };
        ui.strong(title);
        // Enter in a one-line field applies, as in a form.
        let mut is_entered = !self.draft.has_fixed_trigger() && self.triggers(ui, link);
        is_entered |= self.command(ui, link);
        is_entered |= self.popup_label(ui);
        let mut asked = None;
        ui.horizontal(|ui| {
            if ui.button("Apply").clicked() || is_entered {
                match self.draft.edits(bound) {
                    Ok(edits) => asked = Some(Asked::Apply(edits)),
                    Err(problem) => self.problem = Some(problem.to_string()),
                }
            }
            if ui.button("Cancel").clicked() {
                asked = Some(Asked::Cancel);
            }
            if let Some(original) = &self.draft.original {
                let has_fixed_trigger = self.draft.has_fixed_trigger();
                if !has_fixed_trigger && ui.button("Duplicate").clicked() {
                    asked = Some(Asked::Duplicate);
                }
                let remove = if has_fixed_trigger {
                    "Do nothing"
                } else {
                    "Remove binding"
                };
                if self.draft.is_bound && ui.button(remove).clicked() {
                    asked = Some(Asked::Remove(BindingEdit::Remove {
                        table: self.draft.table.clone(),
                        trigger: original.clone(),
                    }));
                }
            }
            if let Some(problem) = &self.problem {
                ui.colored_label(ui.visuals().error_fg_color, problem);
            }
        });
        asked
    }

    /// Returns what names this editing, so its first field takes the focus
    /// once.
    fn what(&self) -> String {
        format!("binding {:?}", self.draft.original)
    }

    /// Draws the fields for what is pressed; returns whether Enter was
    /// pressed in one.
    fn triggers(&mut self, ui: &mut Ui, link: &impl Link) -> bool {
        let is_mouse = self.draft.is_mouse();
        let count = self.draft.triggers.len();
        let what = self.what();
        let mut is_entered = false;
        let mut removed = None;
        for (at, trigger) in self.draft.triggers.iter_mut().enumerate() {
            ui.horizontal(|ui| {
                let label = ui.label(if at == 0 { "When pressed:" } else { "or:" });
                let chord = is_mouse.then(|| MouseChord::parse(trigger)).flatten();
                let first = if let Some(mut chord) = chord {
                    let first = Self::mouse_chord(ui, &mut chord, at);
                    *trigger = chord.to_string();
                    first
                } else {
                    let field = ui
                        .add(
                            egui::TextEdit::singleline(trigger)
                                .hint_text(if is_mouse {
                                    "Super+Left"
                                } else {
                                    "Super+T, or Super+X t"
                                })
                                .desired_width(FIELD_WIDTH),
                        )
                        .labelled_by(label.id);
                    is_entered |= is_entered_in(ui, &field);
                    if !is_mouse {
                        let is_recording = self.recording == Some(at);
                        let record = ui.button(if is_recording {
                            "Press the keys…"
                        } else {
                            "Record"
                        });
                        if record.clicked() {
                            self.recording = Some(at);
                            link.send(Command::Record);
                        }
                    }
                    field
                };
                if at == 0 {
                    crate::keyboard::start_at(ui, &first, &what);
                }
                if count > 1 && ui.button("Remove trigger").clicked() {
                    removed = Some(at);
                }
            });
        }
        if let Some(at) = removed {
            self.draft.triggers.remove(at);
            self.recording = None;
        }
        if ui.button("Add another trigger").clicked() {
            self.draft.triggers.push(if is_mouse {
                MouseChord::default().to_string()
            } else {
                String::new()
            });
        }
        is_entered
    }

    /// Draws the boxes and drop-downs of a mouse trigger, and returns the
    /// first.
    fn mouse_chord(ui: &mut Ui, chord: &mut MouseChord, at: usize) -> egui::Response {
        let mut first = None;
        for (name, is_held) in MouseChord::MODIFIERS.iter().zip(&mut chord.modifiers) {
            let response = ui.checkbox(is_held, *name);
            first.get_or_insert(response);
        }
        ui.checkbox(&mut chord.takes_any, "Others may be held");
        let label = ui.label("Gesture");
        ListItems::drop_down(
            ui,
            egui::ComboBox::from_id_salt(("gesture", at)).selected_text(chord.gesture.title()),
            |ui, items| {
                for gesture in Gesture::ALL {
                    items.value(ui, &mut chord.gesture, gesture, gesture.title());
                }
            },
        )
        .labelled_by(label.id);
        let label = ui.label("Button");
        let button = ListItems::drop_down(
            ui,
            egui::ComboBox::from_id_salt(("button", at)).selected_text(chord.button),
            |ui, items| {
                for button in MouseChord::BUTTONS {
                    items.value(ui, &mut chord.button, button, button);
                }
            },
        )
        .labelled_by(label.id);
        first.unwrap_or(button)
    }

    /// Draws the field for what the popup of the key mode says this key does.
    ///
    /// It returns whether Enter was pressed in it.
    fn popup_label(&mut self, ui: &mut Ui) -> bool {
        if !self.draft.has_label() {
            return false;
        }
        let mut is_entered = false;
        ui.horizontal(|ui| {
            let label = ui.label("Popup label:");
            let field = ui
                .add(
                    egui::TextEdit::singleline(&mut self.draft.label)
                        .hint_text("from what it does")
                        .desired_width(FIELD_WIDTH),
                )
                .labelled_by(label.id);
            is_entered = is_entered_in(ui, &field);
        });
        is_entered
    }

    /// Draws the fields for what the binding does; returns whether Enter was
    /// pressed in one.
    fn command(&mut self, ui: &mut Ui, link: &impl Link) -> bool {
        let fields = CommandFields {
            name: "Do",
            can_repeat: !self.draft.is_mouse() && !self.draft.has_fixed_trigger(),
            // Without trigger fields, the first command's starts with the focus.
            start: None,
        };
        // Held apart from the draft, which the field edits.
        let start = self.draft.has_fixed_trigger().then(|| self.what());
        let fields = CommandFields {
            start: start.as_deref(),
            ..fields
        };
        let mut ask = |line: &str| link.send(Command::Complete(line.to_owned()));
        self.command_field
            .show(ui, &mut self.draft.command, fields, &mut ask)
    }
}
