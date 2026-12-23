//! The GTK parts the list editors share: Save and Revert with the line of
//! status, and a question before something is undone for good.

use std::rc::Rc;

use gtk::prelude::*;
use gtk::{gio, glib};

use super::{Question, Status};

/// Save, Revert and the line of status, for the changes to one file.
#[derive(Debug, Clone)]
pub(crate) struct ActionsBar {
    /// The row they are in.
    root: gtk::Box,
    /// Writes the changes.
    save: gtk::Button,
    /// Drops them.
    revert: gtk::Button,
    /// How things are with vaht.
    status: gtk::Label,
}

impl ActionsBar {
    /// Returns the bar for the changes to `file` (`rules.toml`...), which
    /// calls `saved` or `reverted` when asked.
    pub(crate) fn new(
        file: &str,
        saved: impl Fn() + 'static,
        reverted: impl Fn() + 'static,
    ) -> Self {
        let root = gtk::Box::new(
            gtk::Orientation::Horizontal,
            crate::appearance::SPACING_PIXELS,
        );
        let save = gtk::Button::builder()
            .label("Save")
            .tooltip_text(format!("Write the changes into {file} (Ctrl+S)"))
            .sensitive(false)
            .build();
        let revert = gtk::Button::builder()
            .label("Revert")
            .tooltip_text(format!("Drop the changes: {file} runs as it says"))
            .sensitive(false)
            .build();
        let status = gtk::Label::builder()
            .label("Reading from vaht…")
            .xalign(0.0)
            .wrap(true)
            .hexpand(true)
            .build();
        save.connect_clicked(move |_| saved());
        revert.connect_clicked(move |_| reverted());
        root.append(&save);
        root.append(&revert);
        root.append(&status);
        Self {
            root,
            save,
            revert,
            status,
        }
    }

    /// Returns the row, to place in a window.
    pub(crate) const fn widget(&self) -> &gtk::Box {
        &self.root
    }

    /// Shows `status`, and offers Save and Revert if `is_changed`.
    pub(crate) fn show(&self, status: &Status, is_changed: bool) {
        self.save.set_sensitive(is_changed);
        self.revert.set_sensitive(is_changed);
        let (words, is_problem) = match status {
            Status::Loading => ("Reading from vaht…".to_owned(), false),
            Status::Ready if is_changed => ("Changed, not saved yet.".to_owned(), false),
            Status::Ready => ("Everything is saved.".to_owned(), false),
            Status::Refused(message) => (format!("Not changed: {message}"), true),
            Status::Disconnected(message) => (message.clone(), true),
        };
        if self.status.label() != words {
            tracing::debug!(status = words, "the status is shown");
            self.status.set_label(&words);
        }
        if is_problem {
            self.status.add_css_class("error");
        } else {
            self.status.remove_css_class("error");
        }
    }
}

/// Asks `asked` over `window`, and calls `answered` with whether to go
/// ahead. The button that leaves things as they are has the focus, so Enter
/// keeps, and Escape does too.
pub(crate) fn confirm(
    window: &impl IsA<gtk::Window>,
    asked: &Question<'_>,
    answered: impl FnOnce(bool) + 'static,
) {
    /// Where the button that leaves things as they are is.
    const NO: i32 = 0;
    /// Where the one that goes ahead is.
    const YES: i32 = 1;
    let dialog = gtk::AlertDialog::builder()
        .modal(true)
        .message(asked.headline)
        .detail(asked.consequence)
        .buttons([asked.no, asked.yes])
        .cancel_button(NO)
        .default_button(NO)
        .build();
    dialog.choose(Some(window), None::<&gio::Cancellable>, move |answer| {
        answered(answer == Ok(YES));
    });
}

/// Asks over `window` whether to restore what vaht has built in, as
/// `question` and `consequence` say, and calls `restore` if so.
pub(crate) fn confirm_restore(
    window: &impl IsA<gtk::Window>,
    question: &str,
    consequence: &str,
    restore: impl FnOnce() + 'static,
) {
    confirm(
        window,
        &Question {
            headline: question,
            consequence,
            yes: "Restore",
            no: "Keep mine",
        },
        move |is_restored| {
            if is_restored {
                restore();
            }
        },
    );
}

/// Calls `pressed` when `shortcut` (`<Control>s`...) is pressed anywhere in
/// `window`.
///
/// It is called once the key's event is handled: a shortcut can remove the
/// widget with the focus (Escape closes the fields being edited), and GTK
/// handles none of the keys already queued behind one whose handling did
/// (upstream.md, issue 22).
///
/// # Panics
///
/// Panics if `shortcut` is not one GTK can read, which is a mistake in the
/// program.
pub(crate) fn on_shortcut(
    window: &impl IsA<gtk::Widget>,
    shortcut: &str,
    pressed: impl Fn() + 'static,
) {
    window.add_controller(shortcut_controller(shortcut, pressed));
}

/// Calls `pressed` when `shortcut` is pressed anywhere in `window`, as
/// [`on_shortcut`] does, before GTK's own use of it: Ctrl+Tab moves the focus
/// out of a field otherwise.
///
/// # Panics
///
/// Panics if `shortcut` is not one GTK can read, which is a mistake in the
/// program.
pub(crate) fn on_shortcut_first(
    window: &impl IsA<gtk::Widget>,
    shortcut: &str,
    pressed: impl Fn() + 'static,
) {
    let controller = shortcut_controller(shortcut, pressed);
    controller.set_propagation_phase(gtk::PropagationPhase::Capture);
    window.add_controller(controller);
}

/// Returns what calls `pressed`, once its key's event is handled, when
/// `shortcut` is pressed.
fn shortcut_controller(shortcut: &str, pressed: impl Fn() + 'static) -> gtk::ShortcutController {
    let trigger = gtk::ShortcutTrigger::parse_string(shortcut)
        .unwrap_or_else(|| panic!("{shortcut} is not a shortcut GTK can read"));
    let pressed = Rc::new(pressed);
    let action = gtk::CallbackAction::new(move |_, _| {
        let pressed = Rc::clone(&pressed);
        glib::idle_add_local_once(move || pressed());
        glib::Propagation::Stop
    });
    let controller = gtk::ShortcutController::new();
    controller.add_shortcut(gtk::Shortcut::new(Some(trigger), Some(action)));
    controller
}

/// Closes `window` on Ctrl+W, as every one of vaht's windows does.
pub(crate) fn close_on_shortcut(window: &gtk::Window) {
    let weak = window.downgrade();
    on_shortcut(window, "<Control>w", move || {
        if let Some(window) = weak.upgrade() {
            window.close();
        }
    });
}
