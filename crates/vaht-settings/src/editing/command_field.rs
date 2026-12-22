//! The fields for what a command does.
//!
//! Command lines with the words that could finish the one being typed, or the
//! command as the file writes it.
//!
//! The Bindings window, the Menus window and the taskbar buttons of the
//! Output Settings window all take a command this way.

use eframe::egui::{self, Ui};
use vaht_settings_model::bindings::{CommandDraft, Repeat};

/// The most completions offered at once: two or three rows of them.
const MOST_COMPLETIONS: usize = 12;

/// How wide a command field is, in points.
const FIELD_WIDTH: f32 = 360.0;

/// How many lines the field for another form of command shows.
const WRITTEN_ROWS: usize = 3;

/// What differs between the places that take a command.
#[derive(Debug, Clone, Copy)]
pub(crate) struct CommandFields<'text> {
    /// What the first command line is called: `Do`.
    pub(crate) name: &'text str,
    /// Whether the command may repeat while its key is held.
    pub(crate) can_repeat: bool,
    /// What names the editing, so the first line takes the focus once; none
    /// if another field starts with it.
    pub(crate) start: Option<&'text str>,
}

/// What is known of the command line being typed.
#[derive(Debug, Clone, Default)]
pub(crate) struct CommandField {
    /// The command line last typed in, which completions are for.
    step: usize,
    /// The command line completions were last asked for.
    asked: Option<String>,
    /// What could finish a command line.
    completions: Option<(String, Vec<String>)>,
}

impl CommandField {
    /// Takes the words that could finish `line`.
    pub(crate) fn completions(&mut self, line: String, names: Vec<String>) {
        self.completions = Some((line, names));
    }

    /// Draws the fields of `draft`.
    ///
    /// `ask` is called with a command line to have the words that could finish
    /// it sent. It returns whether Enter was pressed in a one-line field.
    /// Returns whether Enter was pressed in a one-line field.
    pub(crate) fn show(
        &mut self,
        ui: &mut Ui,
        draft: &mut CommandDraft,
        fields: CommandFields<'_>,
        ask: &mut dyn FnMut(&str),
    ) -> bool {
        let mut is_entered = false;
        match draft {
            CommandDraft::Written(text) => {
                let label = ui.label(format!("{} (as the file writes it):", fields.name));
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
                        let label = ui.label(if at == 0 {
                            format!("{}:", fields.name)
                        } else {
                            "then:".to_owned()
                        });
                        let field = ui
                            .add(
                                egui::TextEdit::singleline(step)
                                    .hint_text("close, or exec kitty")
                                    .desired_width(FIELD_WIDTH),
                            )
                            .labelled_by(label.id);
                        is_entered |= is_entered_in(ui, &field);
                        if let (0, Some(what)) = (at, fields.start) {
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
                        ask(step);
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
                if fields.can_repeat {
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
}

/// Returns whether Enter was just pressed in `field`.
pub(crate) fn is_entered_in(ui: &Ui, field: &egui::Response) -> bool {
    field.lost_focus() && ui.input(|input| input.key_pressed(egui::Key::Enter))
}
