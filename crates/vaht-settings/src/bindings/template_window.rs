//! The small window that adds a key mode from a template.
//!
//! Pick one, look over its keys, change what you like, and add.

use eframe::egui::{self, Ui};
use vaht_ipc::BindingEdit;
use vaht_settings_model::bindings::{TEMPLATES, TemplateDraft};

use super::link::{Command, Link};

/// How wide a field for a key or a name is, in points.
const SHORT_FIELD: f32 = 120.0;

/// How wide the field for what a key does is, in points.
const COMMAND_FIELD: f32 = 330.0;

/// How wide the field for a popup label is, in points.
const LABEL_FIELD: f32 = 160.0;

/// How wide the window is at least, in points: room for the fields.
const WINDOW_WIDTH: f32 = 700.0;

/// What the user asked of the window.
#[derive(Debug, Clone, PartialEq)]
pub(super) enum Asked {
    /// Make these edits, all or none.
    Add(Vec<BindingEdit>),
    /// Close without adding.
    Close,
}

/// The template window: whether it is open and the template being looked
/// over.
#[derive(Debug, Default)]
pub(super) struct TemplateWindow {
    /// Whether the window is shown.
    is_open: bool,
    /// The template picked, as typed over.
    draft: Option<TemplateDraft>,
    /// Whether a chord is being recorded for the hotkey.
    is_recording: bool,
    /// Whether the edits that add the template are sent and not answered.
    is_waiting: bool,
    /// Why nothing is added, or vaht refused it.
    problem: Option<String>,
}

impl TemplateWindow {
    /// Opens the window with nothing picked.
    pub(super) fn open(&mut self) {
        *self = Self {
            is_open: true,
            ..Self::default()
        };
    }

    /// Notes that the edits that add the template are sent.
    pub(super) const fn sent(&mut self) {
        self.is_waiting = true;
    }

    /// Takes vaht's making of the edits: the window is done.
    pub(super) fn edited(&mut self) {
        if self.is_waiting {
            self.close();
        }
    }

    /// Takes vaht's refusal of the edits, `message` saying why, if they were
    /// the window's; returns whether they were.
    pub(super) fn refused(&mut self, message: &str) -> bool {
        if !std::mem::take(&mut self.is_waiting) {
            return false;
        }
        self.problem = Some(message.to_owned());
        true
    }

    /// Closes the window.
    pub(super) fn close(&mut self) {
        *self = Self::default();
    }

    /// Returns whether a chord asked for is awaited.
    pub(super) const fn is_recording(&self) -> bool {
        self.is_recording
    }

    /// Puts the chord `name` recorded into the hotkey.
    pub(super) fn recorded(&mut self, name: Option<String>) {
        self.is_recording = false;
        if let (Some(name), Some(draft)) = (name, &mut self.draft) {
            draft.hotkey = name;
        }
    }

    /// Draws the window, if it is open, over `ui`.
    ///
    /// `modes` are the key modes there are and `bound` the keys `[keys]`
    /// binds.
    pub(super) fn show(
        &mut self,
        ui: &Ui,
        (modes, bound): (&[&str], &[&str]),
        link: &impl Link,
    ) -> Option<Asked> {
        if !self.is_open {
            return None;
        }
        let mut asked = None;
        egui::Modal::new(egui::Id::unique("key mode template")).show(ui.ctx(), |ui| {
            ui.set_min_width(WINDOW_WIDTH);
            ui.heading("Add a key mode from a template");
            ui.label("Pick one, change what you like, then add it.");
            self.templates(ui, modes);
            if self.draft.is_some() {
                ui.separator();
                self.fields(ui, link);
            }
            ui.horizontal(|ui| {
                let can_add = self.draft.is_some();
                if ui.add_enabled(can_add, egui::Button::new("Add")).clicked()
                    && let Some(draft) = &self.draft
                {
                    match draft.edits(modes, bound) {
                        Ok(edits) => {
                            self.problem = None;
                            asked = Some(Asked::Add(edits));
                        }
                        Err(problem) => self.problem = Some(problem.to_string()),
                    }
                }
                if ui.button("Cancel").clicked() {
                    asked = Some(Asked::Close);
                }
                if let Some(problem) = &self.problem {
                    ui.colored_label(ui.visuals().error_fg_color, problem);
                }
            });
        });
        if ui.input(|input| input.key_pressed(egui::Key::Escape)) {
            asked = Some(Asked::Close);
        }
        asked
    }

    /// Draws the list of templates, and picks the one clicked.
    fn templates(&mut self, ui: &mut Ui, modes: &[&str]) {
        for template in &TEMPLATES {
            let is_picked = self
                .draft
                .as_ref()
                .is_some_and(|draft| std::ptr::eq(draft.template, template));
            ui.horizontal(|ui| {
                if ui.selectable_label(is_picked, template.name).clicked() && !is_picked {
                    self.draft = Some(TemplateDraft::of(template, modes));
                    self.is_recording = false;
                    self.problem = None;
                }
                ui.weak(template.description);
            });
        }
    }

    /// Draws the fields of the template picked.
    fn fields(&mut self, ui: &mut Ui, link: &impl Link) {
        let Some(draft) = &mut self.draft else {
            return;
        };
        ui.horizontal(|ui| {
            let label = ui.label("Key mode name:");
            ui.add(egui::TextEdit::singleline(&mut draft.mode).desired_width(SHORT_FIELD))
                .labelled_by(label.id);
        });
        ui.horizontal(|ui| {
            let label = ui.label("Press this to start it:");
            ui.add(
                egui::TextEdit::singleline(&mut draft.hotkey)
                    .hint_text("Super+M, or leave empty")
                    .desired_width(SHORT_FIELD),
            )
            .labelled_by(label.id);
            let record = ui.button(if self.is_recording {
                "Press the keys…"
            } else {
                "Record"
            });
            if record.clicked() {
                self.is_recording = true;
                link.send(Command::Record);
            }
        });
        if draft.keys.is_empty() {
            ui.weak("It has no keys of its own: every key goes to the program.");
            return;
        }
        egui::Grid::new("template keys")
            .num_columns(3)
            .striped(true)
            .show(ui, |ui| {
                ui.strong("Key");
                ui.strong("Does");
                ui.strong("Popup says");
                ui.end_row();
                for (at, key) in draft.keys.iter_mut().enumerate() {
                    let number = at + 1;
                    let fields = [
                        (&mut key.trigger, SHORT_FIELD, "Key"),
                        (&mut key.command, COMMAND_FIELD, "Does"),
                        (&mut key.label, LABEL_FIELD, "Popup says"),
                    ];
                    for (text, width, what) in fields {
                        // Sized outright: a grid column would otherwise hold a
                        // field to the width it had the frame before.
                        let size = [width, ui.spacing().interact_size.y];
                        let field = ui.add_sized(size, egui::TextEdit::singleline(text));
                        field.widget_info(|| {
                            egui::WidgetInfo::labeled(
                                egui::Role::TextInput,
                                true,
                                format!("{what} {number}"),
                            )
                        });
                    }
                    ui.end_row();
                }
            });
    }
}
