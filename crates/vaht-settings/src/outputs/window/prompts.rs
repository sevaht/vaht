//! The questions asked over the whole window: whether to keep output
//! settings that were tried, and what to do with changes not saved before
//! closing.
//!
//! Each is a small window of its own over the window, shown while the state
//! asks, and gone once it is answered.

use std::cell::RefCell;
use std::rc::{Rc, Weak};
use std::time::{Duration, Instant};

use gtk::glib;
use gtk::prelude::*;

use super::{OutputsWindow, changed};
use crate::outputs::link::VahtLink;
use crate::outputs::state::{Closing, ClosingAnswer, Outputs};
use crate::widgets::{self, column, row, set_margins};

/// How often the count to going back is shown anew.
const COUNT_EVERY: Duration = Duration::from_millis(250);

/// How wide the prompt's notes are at most, in characters, before they wrap.
const NOTE_CHARACTERS: i32 = 60;

/// What the prompt before closing says of changes in effect and not saved.
const IN_EFFECT: &str = "They are in effect now, and stay so until vaht restarts: saving keeps \
                         them after that. Opened again, this window can still save or revert \
                         them.";

/// What it says of changes only the window holds.
const HELD_HERE: &str = "Changes to a profile not in use, or a layout not applied, are held only \
                         by this window: closing without saving drops them.";

/// Returns a small window over `parent` that asks something, `title` in its
/// bar; closing it, or Escape, calls `closed`.
pub(super) fn asking(
    parent: &gtk::Window,
    title: &str,
    closed: impl Fn() + 'static,
) -> gtk::Window {
    let window = gtk::Window::builder()
        .title(title)
        .modal(true)
        .transient_for(parent)
        .resizable(false)
        .hide_on_close(true)
        .build();
    let closed = Rc::new(closed);
    let on_close = Rc::clone(&closed);
    window.connect_close_request(move |_| {
        on_close();
        glib::Propagation::Stop
    });
    crate::editing::bar::on_shortcut(&window, "Escape", move || closed());
    window
}

/// Asks whether to keep the output settings tried, while vaht waits to be
/// told; it goes back on its own when the count runs out.
#[derive(Debug)]
pub(super) struct KeepPrompt {
    /// The small window it is.
    window: gtk::Window,
    /// The count to going back.
    count: gtk::Label,
    /// Goes back: the safe answer, for a picture that cannot be seen.
    go_back: gtk::Button,
    /// What shows the count anew while it is up.
    counting: RefCell<Option<glib::SourceId>>,
}

impl KeepPrompt {
    /// Returns the prompt of `window`, over `parent`.
    pub(super) fn new(window: &Weak<OutputsWindow>, parent: &gtk::Window) -> Self {
        let weak = Weak::clone(window);
        let prompt = asking(parent, "Keep the output settings?", move || {
            changed(&weak, |state| state.answer_keep(false));
        });
        let root = column();
        set_margins(&root);
        root.append(&widgets::strong("Keep these output settings?"));
        let count = widgets::label("");
        root.append(&count);
        let buttons = row();
        buttons.set_halign(gtk::Align::End);
        let keep = gtk::Button::with_label("Keep");
        let weak = Weak::clone(window);
        keep.connect_clicked(move |_| changed(&weak, |state| state.answer_keep(true)));
        let go_back = gtk::Button::with_label("Go back");
        let weak = Weak::clone(window);
        go_back.connect_clicked(move |_| changed(&weak, |state| state.answer_keep(false)));
        buttons.append(&keep);
        buttons.append(&go_back);
        root.append(&buttons);
        prompt.set_child(Some(&root));
        Self {
            window: prompt,
            count,
            go_back,
            counting: RefCell::default(),
        }
    }

    /// Returns the small window it is.
    pub(super) const fn window(&self) -> &gtk::Window {
        &self.window
    }

    /// Shows the prompt while `state` waits for what was tried to be kept,
    /// with the count.
    pub(super) fn show(&self, window: &Rc<OutputsWindow>, state: &Outputs<VahtLink>) {
        let Some(seconds) = state.seconds_to_keep(Instant::now()) else {
            if let Some(counting) = self.counting.take() {
                counting.remove();
            }
            self.window.set_visible(false);
            return;
        };
        let unit = if seconds == 1 { "second" } else { "seconds" };
        self.count.set_label(&format!(
            "The outputs go back to how they were in {seconds} {unit}."
        ));
        if self.window.is_visible() {
            return;
        }
        self.window.present();
        self.go_back.grab_focus();
        let weak = Rc::downgrade(window);
        let counting = glib::timeout_add_local(COUNT_EVERY, move || {
            changed(&weak, |_| {});
            glib::ControlFlow::Continue
        });
        if let Some(old) = self.counting.replace(Some(counting)) {
            old.remove();
        }
    }
}

/// Asks what to do with the changes not saved before the window closes.
#[derive(Debug)]
pub(super) struct ClosingPrompt {
    /// The small window it is.
    window: gtk::Window,
    /// What is not saved.
    unsaved: gtk::Label,
    /// That some changes are held only by the window.
    held_here: gtk::Label,
    /// Why vaht refused the last save.
    refused: gtk::Label,
    /// The buttons, while it asks.
    buttons: gtk::Box,
    /// Saves, then closes.
    save: gtk::Button,
    /// Stays open: the safe answer, for a press too many.
    cancel: gtk::Button,
    /// Says the changes are being saved, while they are.
    saving: gtk::Box,
}

impl ClosingPrompt {
    /// Returns the prompt of `window`, over `parent`.
    pub(super) fn new(window: &Weak<OutputsWindow>, parent: &gtk::Window) -> Self {
        let weak = Weak::clone(window);
        let prompt = asking(parent, "Save changes?", move || {
            changed(&weak, |state| {
                if matches!(state.closing(), Closing::Asking { .. }) {
                    state.answer_closing(ClosingAnswer::Stay);
                }
            });
        });
        let root = column();
        set_margins(&root);
        root.append(&widgets::strong("Save changes before closing?"));
        let unsaved = widgets::label("");
        root.append(&unsaved);
        let in_effect = widgets::dim(IN_EFFECT);
        in_effect.set_max_width_chars(NOTE_CHARACTERS);
        root.append(&in_effect);
        let held_here = widgets::dim(HELD_HERE);
        held_here.set_max_width_chars(NOTE_CHARACTERS);
        root.append(&held_here);
        let refused = widgets::problem("");
        root.append(&refused);
        let buttons = row();
        buttons.set_halign(gtk::Align::End);
        let answer = |words: &str, answer: ClosingAnswer| {
            let button = gtk::Button::with_label(words);
            let weak = Weak::clone(window);
            button.connect_clicked(move |_| changed(&weak, |state| state.answer_closing(answer)));
            buttons.append(&button);
            button
        };
        let save = answer("Save", ClosingAnswer::Save);
        answer("Close without saving", ClosingAnswer::LeaveUnsaved).set_tooltip_text(Some(
            "Closes, the changes staying in effect until vaht restarts",
        ));
        let cancel = answer("Cancel", ClosingAnswer::Stay);
        root.append(&buttons);
        let saving = row();
        saving.append(&gtk::Spinner::builder().spinning(true).build());
        saving.append(&widgets::label("Saving…"));
        root.append(&saving);
        prompt.set_child(Some(&root));
        Self {
            window: prompt,
            unsaved,
            held_here,
            refused,
            buttons,
            save,
            cancel,
            saving,
        }
    }

    /// Returns the small window it is.
    pub(super) const fn window(&self) -> &gtk::Window {
        &self.window
    }

    /// Shows the prompt while `state` asks, or saves before closing.
    pub(super) fn show(&self, state: &Outputs<VahtLink>) {
        let refused = match state.closing() {
            Closing::Not | Closing::Leaving => {
                self.window.set_visible(false);
                return;
            }
            Closing::Asking { refused } => Some(refused.as_deref()),
            Closing::Saving => None,
        };
        self.unsaved
            .set_label(&format!("Not saved: {}.", state.unsaved_list()));
        self.held_here.set_visible(state.holds_changes());
        widgets::show_words(&self.refused, refused.flatten());
        self.buttons.set_visible(refused.is_some());
        self.saving.set_visible(refused.is_none());
        self.save
            .set_label(&format!("{}, then close", state.save_label()));
        self.save.set_sensitive(state.can_save());
        self.save.set_tooltip_text(Some(&state.save_hint()));
        if !self.window.is_visible() {
            self.window.present();
            self.cancel.grab_focus();
        }
    }
}
