//! What the windows that edit a list share (Bindings, Window rules): the
//! line to vaht ([`link`]), how things are with it, the Save and Revert bar,
//! and the question before built-ins are restored.

pub(crate) mod command_field;
pub(crate) mod link;

use eframe::egui::{self, Ui};

/// What such a window has to say about vaht.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Status {
    /// Waiting for the first reading.
    Loading,
    /// Showing what vaht says.
    Ready,
    /// vaht refused the last change, for this reason.
    Refused(String),
    /// vaht cannot be reached, or said something unreadable.
    Disconnected(String),
}

/// What the bar along the bottom was asked for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum BarAction {
    /// Write the changes.
    Save,
    /// Drop them.
    Revert,
}

/// Draws Save, Revert and the line of status, for the changes to `file`.
pub(crate) fn actions_bar(
    ui: &mut Ui,
    file: &str,
    status: &Status,
    is_changed: bool,
) -> Option<BarAction> {
    let mut asked = None;
    ui.horizontal(|ui| {
        let save = ui
            .add_enabled(is_changed, egui::Button::new("Save"))
            .on_hover_text(format!("Write the changes into {file} (Ctrl+S)"));
        if save.clicked() || (is_changed && crate::keyboard::is_shortcut(ui, egui::Key::S)) {
            asked = Some(BarAction::Save);
        }
        if ui
            .add_enabled(is_changed, egui::Button::new("Revert"))
            .on_hover_text(format!("Drop the changes: {file} runs as it says"))
            .clicked()
        {
            asked = Some(BarAction::Revert);
        }
        match status {
            Status::Loading => ui.label("Reading from vaht…"),
            Status::Ready if is_changed => ui.label("Changed, not saved yet."),
            Status::Ready => ui.label("Everything is saved."),
            Status::Refused(message) => ui.colored_label(
                ui.visuals().error_fg_color,
                format!("Not changed: {message}"),
            ),
            Status::Disconnected(message) => ui.colored_label(ui.visuals().error_fg_color, message),
        };
    });
    asked
}

/// Asks, over the whole window, `question`, which `consequence` explains;
/// returns whether to restore, once answered. Escape keeps.
pub(crate) fn confirm_restore(ui: &Ui, question: &str, consequence: &str) -> Option<bool> {
    let modal = egui::Modal::new(egui::Id::unique("restore built-ins")).show(ui.ctx(), |ui| {
        ui.heading(question);
        ui.label(consequence);
        ui.horizontal(|ui| {
            let restore = ui.button("Restore");
            let keep = ui.button("Keep mine");
            crate::keyboard::start_at(ui, &keep, "restore built-ins");
            if restore.clicked() {
                Some(true)
            } else {
                keep.clicked().then_some(false)
            }
        })
        .inner
    });
    let is_escaped = ui.input(|input| input.key_pressed(egui::Key::Escape));
    modal.inner.or(is_escaped.then_some(false))
}
