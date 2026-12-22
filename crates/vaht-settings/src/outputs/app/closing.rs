//! Closing the window with changes not saved.
//!
//! It asks first whether to save them, or to close leaving them unsaved, or to
//! stay. A change is in effect at once, but kept past vaht's restart (in
//! `settings.toml` or the profile) only when saved.

use eframe::egui::{self, Ui, ViewportCommand};

use super::{OutputsApp, PROMPT_GAP};
use crate::outputs::link::Link;

/// What the prompt says of changes in effect and not saved.
const IN_EFFECT: &str = "They are in effect now, and stay so until vaht restarts: saving keeps \
                         them after that. Opened again, this window can still save or revert \
                         them.";

/// What the prompt says of changes only the window holds.
const HELD_HERE: &str = "Changes to a profile not in use, or a layout not applied, are held \
                         only by this window: closing without saving drops them.";

/// Where closing the window is.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub(super) enum Closing {
    /// It is not being closed.
    #[default]
    Not,
    /// It was asked to close with changes not saved.
    ///
    /// The prompt asks what to do with them, saying why vaht refused the last
    /// save, if it did.
    Asking {
        /// Why vaht refused to save them.
        refused: Option<String>,
    },
    /// They are being saved: it closes once they are.
    Saving,
    /// It is closing: the close it asked for itself is let through.
    Leaving,
}

/// What the prompt was answered.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Answer {
    /// Save the changes, then close.
    Save,
    /// Close, the changes left in effect and not saved.
    LeaveUnsaved,
    /// Stay open.
    Stay,
}

impl Closing {
    /// Hears that vaht refused something, for `why`.
    ///
    /// If the window is waiting for saving the changes, they are asked about
    /// again.
    pub(super) fn refused(&mut self, why: &str) {
        if *self == Self::Saving {
            *self = Self::Asking {
                refused: Some(why.to_owned()),
            };
        }
    }
}

impl<L: Link> OutputsApp<L> {
    /// Asks what to do with changes not saved before the window closes.
    ///
    /// The window stays open until they are saved or it is told to leave them.
    pub(super) fn close_with_care(&mut self, ui: &Ui) {
        let is_unsaved = !self.window.unsaved().is_empty();
        if ui.input(|input| input.viewport().close_requested())
            && self.closing != Closing::Leaving
            && (is_unsaved || self.closing != Closing::Not)
        {
            ui.ctx().send_viewport_cmd(ViewportCommand::CancelClose);
            if self.closing == Closing::Not {
                self.closing = Closing::Asking { refused: None };
            }
        }
        match self.closing {
            Closing::Not | Closing::Leaving => {}
            Closing::Saving if !is_unsaved => self.close(ui),
            Closing::Asking { .. } | Closing::Saving => self.closing_prompt(ui),
        }
    }

    /// Closes the window.
    fn close(&mut self, ui: &Ui) {
        self.closing = Closing::Leaving;
        ui.ctx().send_viewport_cmd(ViewportCommand::Close);
    }

    /// Returns whether some change not saved is held only by the window, which
    /// closing drops.
    ///
    /// It is a profile not in use's, or a layout not applied.
    fn holds_changes(&self) -> bool {
        self.is_to_apply() || (!self.window.edits_live() && self.window.save().profile)
    }

    /// Draws the prompt asking what to do with the changes not saved.
    fn closing_prompt(&mut self, ui: &Ui) {
        let unsaved = self.window.unsaved();
        let saving = self.window.save();
        let can_save = saving.has_changes && !self.is_to_apply();
        let holds_changes = self.holds_changes();
        let is_asking = matches!(self.closing, Closing::Asking { .. });
        let modal = egui::Modal::new(egui::Id::unique("closing")).show(ui.ctx(), |ui| {
            ui.heading("Save changes before closing?");
            ui.label(format!("Not saved: {}.", Self::unsaved_list(&unsaved)));
            ui.label(IN_EFFECT);
            if holds_changes {
                ui.label(HELD_HERE);
            }
            if let Closing::Asking { refused: Some(why) } = &self.closing {
                ui.colored_label(ui.visuals().error_fg_color, why);
            }
            ui.add_space(PROMPT_GAP);
            ui.horizontal(|ui| {
                if !is_asking {
                    ui.spinner();
                    ui.label("Saving…");
                    return None;
                }
                // Saying what saving writes to.
                let save = format!("{}, then close", self.save_label(&saving));
                if ui
                    .add_enabled(can_save, egui::Button::new(save))
                    .on_hover_text(self.save_hover(&saving))
                    .on_disabled_hover_text("Apply the layout first")
                    .clicked()
                {
                    Some(Answer::Save)
                } else if ui
                    .button("Close without saving")
                    .on_hover_text("Closes, the changes staying in effect until vaht restarts")
                    .clicked()
                {
                    Some(Answer::LeaveUnsaved)
                } else {
                    let cancel = ui.button("Cancel");
                    crate::keyboard::start_at(ui, &cancel, "closing");
                    cancel.clicked().then_some(Answer::Stay)
                }
            })
            .inner
        });
        let is_escaped = ui.input(|input| input.key_pressed(egui::Key::Escape));
        let answer = modal
            .inner
            .or((is_asking && is_escaped).then_some(Answer::Stay));
        match answer {
            Some(Answer::Save) => {
                self.save();
                self.closing = Closing::Saving;
            }
            Some(Answer::LeaveUnsaved) => self.close(ui),
            Some(Answer::Stay) => self.closing = Closing::Not,
            None => {}
        }
    }
}
