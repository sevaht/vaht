//! The fields of the binding being added or changed.

use eframe::egui::{self, Ui};
use vaht_ipc::BindingEdit;
use vaht_settings_model::bindings::{
    BindingDraft, CommandDraft, Gesture, MouseChord, Repeat, heading, trigger_name,
};

use super::link::{Command, Link};
use crate::keyboard::ListItems;

/// The most completions offered at once: two or three rows of them.
const MOST_COMPLETIONS: usize = 12;

/// How wide a trigger or command field is, in points.
const FIELD_WIDTH: f32 = 360.0;

/// How many lines the field for another form of command shows.
const WRITTEN_ROWS: usize = 3;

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
    /// The command field last typed in, which completions are for.
    step: usize,
    /// The command line completions were last asked for.
    asked: Option<String>,
    /// What could finish a command line.
    completions: Option<(String, Vec<String>)>,
    /// Why the fields make no edit, or vaht refused it.
    pub(super) problem: Option<String>,
}

impl Editor {
    /// Returns an editor on `draft`.
    pub(super) const fn new(draft: BindingDraft) -> Self {
        Self {
            draft,
            recording: None,
            step: 0,
            asked: None,
            completions: None,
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
        self.completions = Some((line, names));
    }

    /// Draws the fields, and returns what the user asked of the binding, in
    /// a table whose triggers are `bound`.
    pub(super) fn show(&mut self, ui: &mut Ui, bound: &[&str], link: &impl Link) -> Option<Asked> {
        let title = match &self.draft.original {
            Some(trigger) if self.draft.is_switch() => {
                trigger_name(&self.draft.table, trigger).to_owned()
            }
            Some(_) => format!("Change a binding: {}", heading(&self.draft.table)),
            None => format!("New binding: {}", heading(&self.draft.table)),
        };
        ui.strong(title);
        // Enter in a one-line field applies, as in a form.
        let mut is_entered = !self.draft.is_switch() && self.triggers(ui, link);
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
                let is_switch = self.draft.is_switch();
                if !is_switch && ui.button("Duplicate").clicked() {
                    asked = Some(Asked::Duplicate);
                }
                let remove = if is_switch {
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
                    is_entered |= Self::is_entered(ui, &field);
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

    /// Draws the field for what the popup of the key mode says this key does;
    /// returns whether Enter was pressed in it.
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
            is_entered = Self::is_entered(ui, &field);
        });
        is_entered
    }

    /// Draws the fields for what the binding does; returns whether Enter was
    /// pressed in one.
    fn command(&mut self, ui: &mut Ui, link: &impl Link) -> bool {
        let repeats_here = !self.draft.is_mouse() && !self.draft.is_switch();
        // Without trigger fields, the first command's starts with the focus.
        let start = self.draft.is_switch().then(|| self.what());
        let mut is_entered = false;
        match &mut self.draft.command {
            CommandDraft::Written(text) => {
                let label = ui.label("Do (as the file writes it):");
                let field = ui
                    .add(
                        egui::TextEdit::multiline(text)
                            .desired_rows(WRITTEN_ROWS)
                            .desired_width(f32::INFINITY),
                    )
                    .labelled_by(label.id);
                crate::keyboard::keeps_arrows(ui, &field);
            }
            CommandDraft::Steps { steps, repeat } => {
                let count = steps.len();
                let mut removed = None;
                for (at, step) in steps.iter_mut().enumerate() {
                    ui.horizontal(|ui| {
                        let label = ui.label(if at == 0 { "Do:" } else { "then:" });
                        let field = ui
                            .add(
                                egui::TextEdit::singleline(step)
                                    .hint_text("close, or exec kitty")
                                    .desired_width(FIELD_WIDTH),
                            )
                            .labelled_by(label.id);
                        is_entered |= Self::is_entered(ui, &field);
                        if let (0, Some(what)) = (at, &start) {
                            crate::keyboard::start_at(ui, &field, what);
                        }
                        if field.has_focus() {
                            self.step = at;
                        }
                        if count > 1 && ui.button("Remove command").clicked() {
                            removed = Some(at);
                        }
                    });
                }
                if let Some(at) = removed {
                    steps.remove(at);
                }
                if let Some(step) = steps.get_mut(self.step) {
                    if !step.is_empty() && self.asked.as_ref() != Some(step) {
                        self.asked = Some(step.clone());
                        link.send(Command::Complete(step.clone()));
                    }
                    if let Some((line, names)) = &self.completions
                        && line == step
                    {
                        Self::offer(ui, step, names);
                    }
                }
                if ui.button("Add another command").clicked() {
                    steps.push(String::new());
                }
                if repeats_here {
                    Self::repeat(ui, repeat);
                }
            }
        }
        is_entered
    }

    /// Draws `names`, the words that could finish `step`, to click.
    fn offer(ui: &mut Ui, step: &mut String, names: &[String]) {
        // A word typed whole needs no offering.
        let typed = step.rsplit(char::is_whitespace).next().unwrap_or_default();
        if names.is_empty() || names.iter().any(|name| name == typed) {
            return;
        }
        ui.horizontal_wrapped(|ui| {
            for name in names.iter().take(MOST_COMPLETIONS) {
                if ui.small_button(name).clicked() {
                    *step = CommandDraft::completed(step, name);
                }
            }
            if names.len() > MOST_COMPLETIONS {
                ui.weak("…");
            }
        });
    }

    /// Draws whether the command repeats, and how fast.
    fn repeat(ui: &mut Ui, repeat: &mut Option<Repeat>) {
        ui.horizontal(|ui| {
            let mut repeats = repeat.is_some();
            if ui.checkbox(&mut repeats, "Repeat while held").changed() {
                *repeat = repeats.then(Repeat::default);
            }
            if let Some(repeat) = repeat {
                let label = ui.label("times a second:");
                ui.add(
                    egui::TextEdit::singleline(&mut repeat.rate)
                        .hint_text("keyboard's")
                        .desired_width(FIELD_WIDTH / 4.0),
                )
                .labelled_by(label.id);
            }
        });
    }

    /// Returns whether Enter was just pressed in `field`.
    fn is_entered(ui: &Ui, field: &egui::Response) -> bool {
        field.lost_focus() && ui.input(|input| input.key_pressed(egui::Key::Enter))
    }
}
