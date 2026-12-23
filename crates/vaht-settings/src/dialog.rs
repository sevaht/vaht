//! The dialogs' window: one line to type in, for a [`LineDialog`] (the run,
//! command and title dialogs of `vaht-dialog`).
//!
//! GTK edits the text; the dialog says what Return, Escape, Tab, Up and Down
//! do, and may change the line itself (a completion, a line from the history).
//! The dialog counts the cursor in bytes and GTK in characters, so the window
//! converts between them.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use gtk::gdk;
use gtk::glib;
use gtk::prelude::*;
use vaht_dialog::{Dialog, EditKey, LineDialog, Outcome};

use crate::toolkit::Toolkit;

/// The window of a dialog.
#[derive(Debug)]
pub struct DialogWindow {
    /// The window.
    window: gtk::Window,
    /// The line.
    field: gtk::Entry,
    /// What the dialog does.
    dialog: RefCell<Dialog>,
    /// Whether the window is putting the dialog's line into the field, so the
    /// field's change is not news to the dialog.
    is_showing_line: Cell<bool>,
    /// Why the dialog failed, once it has: the program then ends
    /// unsuccessfully, saying so.
    failure: RefCell<Option<String>>,
}

impl DialogWindow {
    /// The room kept free round the field, in pixels.
    const MARGIN_PIXELS: i32 = 4;

    /// The window's width, in pixels.
    const WIDTH_PIXELS: i32 = 560;

    /// The keys the dialog owns, and what they ask of it.
    const KEYS: [(gdk::Key, EditKey); 6] = [
        (gdk::Key::Return, EditKey::Accept),
        (gdk::Key::KP_Enter, EditKey::Accept),
        (gdk::Key::Escape, EditKey::Cancel),
        (gdk::Key::Tab, EditKey::Complete),
        (gdk::Key::Up, EditKey::Older),
        (gdk::Key::Down, EditKey::Newer),
    ];

    /// Returns the window of `dialog`, not yet shown.
    ///
    /// GTK must have been started on this thread.
    #[must_use]
    pub fn new(dialog: Dialog) -> Rc<Self> {
        let field = gtk::Entry::builder()
            .text(dialog.text())
            .margin_top(Self::MARGIN_PIXELS)
            .margin_bottom(Self::MARGIN_PIXELS)
            .margin_start(Self::MARGIN_PIXELS)
            .margin_end(Self::MARGIN_PIXELS)
            .hexpand(true)
            .build();
        let window = gtk::Window::builder()
            .title(dialog.title())
            .default_width(Self::WIDTH_PIXELS)
            .resizable(false)
            .child(&field)
            .build();
        let shown = Rc::new(Self {
            window,
            field,
            dialog: RefCell::new(dialog),
            is_showing_line: Cell::new(false),
            failure: RefCell::new(None),
        });
        shown.name_field();
        shown.listen();
        shown
    }

    /// Opens the window of `dialog` and runs until the dialog closes.
    ///
    /// # Errors
    ///
    /// Returns why the window cannot open, or why the dialog failed.
    pub fn run(dialog: Dialog) -> anyhow::Result<()> {
        let toolkit = Toolkit::start(dialog.app_id())?;
        let shown = Self::new(dialog);
        toolkit.run(&shown.window);
        shown
            .failure
            .take()
            .map_or(Ok(()), |reason| Err(anyhow::anyhow!(reason)))
    }

    /// Returns the window.
    #[must_use]
    pub const fn window(&self) -> &gtk::Window {
        &self.window
    }

    /// Returns the line as the field shows it.
    #[must_use]
    pub fn text(&self) -> String {
        self.field.text().into()
    }

    /// Returns why the dialog failed, if it has.
    #[must_use]
    pub fn failure(&self) -> Option<String> {
        self.failure.borrow().clone()
    }

    /// Returns what a key of `key` with `modifiers` held asks of the dialog, if
    /// it is one of the dialog's.
    #[must_use]
    pub fn edit_key(key: gdk::Key, modifiers: gdk::ModifierType) -> Option<EditKey> {
        // Only these make a different key of it: not Caps Lock, nor a mouse
        // button held.
        let held = modifiers
            & (gdk::ModifierType::SHIFT_MASK
                | gdk::ModifierType::CONTROL_MASK
                | gdk::ModifierType::ALT_MASK
                | gdk::ModifierType::SUPER_MASK
                | gdk::ModifierType::HYPER_MASK
                | gdk::ModifierType::META_MASK);
        if !held.is_empty() {
            return None;
        }
        Self::KEYS
            .into_iter()
            .find(|(owned, _)| *owned == key)
            .map(|(_, asked)| asked)
    }

    /// Does what `key` asks of the dialog, then shows what it made of the
    /// line, or closes.
    pub fn press(&self, key: EditKey) {
        self.tell_dialog_the_line();
        let outcome = self.dialog.borrow_mut().press(key);
        match outcome {
            Ok(Outcome::Open) => {}
            Ok(Outcome::Close) => {
                self.window.close();
                return;
            }
            Err(message) => {
                // The program reports it once the window has closed.
                *self.failure.borrow_mut() = Some(message);
                self.window.close();
                return;
            }
        }
        self.show_line();
        self.show_title();
    }

    /// Listens to the field: its keys, and what is typed.
    fn listen(self: &Rc<Self>) {
        let keys = gtk::EventControllerKey::new();
        // Before the field: Tab would move the focus, Return activate it.
        keys.set_propagation_phase(gtk::PropagationPhase::Capture);
        let pressed = Rc::downgrade(self);
        keys.connect_key_pressed(move |_, key, _, modifiers| {
            let Some(shown) = pressed.upgrade() else {
                return glib::Propagation::Proceed;
            };
            match Self::edit_key(key, modifiers) {
                Some(asked) => {
                    shown.press(asked);
                    glib::Propagation::Stop
                }
                None => glib::Propagation::Proceed,
            }
        });
        self.field.add_controller(keys);
        let typed = Rc::downgrade(self);
        self.field.connect_changed(move |_| {
            if let Some(shown) = typed.upgrade()
                && !shown.is_showing_line.get()
            {
                shown.tell_dialog_the_line();
            }
        });
    }

    /// Tells the dialog the line and the cursor, as the field has them: Tab
    /// completes the word before the cursor.
    fn tell_dialog_the_line(&self) {
        let text = self.field.text();
        let cursor = cursor::byte_offset(&text, self.field.position());
        self.dialog.borrow_mut().edit(&text, cursor);
    }

    /// Puts the dialog's line and cursor into the field.
    fn show_line(&self) {
        let dialog = self.dialog.borrow();
        self.is_showing_line.set(true);
        if self.field.text() != dialog.text() {
            self.field.set_text(dialog.text());
        }
        self.field
            .set_position(cursor::character_index(dialog.text(), dialog.cursor()));
        self.is_showing_line.set(false);
    }

    /// Gives the window the dialog's title, which may have changed.
    fn show_title(&self) {
        if self.window.title().as_deref() != Some(self.dialog.borrow().title()) {
            self.window.set_title(Some(self.dialog.borrow().title()));
            self.name_field();
        }
    }

    /// Names the field for a screen reader by the window's title.
    fn name_field(&self) {
        self.field
            .update_property(&[gtk::accessible::Property::Label(
                self.dialog.borrow().title(),
            )]);
    }
}

/// Where a cursor is in a line: a byte offset, as the dialog counts, or a
/// character index, as GTK counts.
mod cursor {
    /// Returns the byte offset of the character at `index` in `text`; past the
    /// end, the end.
    pub(super) fn byte_offset(text: &str, index: i32) -> usize {
        usize::try_from(index)
            .ok()
            .and_then(|index| text.char_indices().nth(index))
            .map_or(text.len(), |(offset, _)| offset)
    }

    /// Returns how many characters come before the byte offset `offset` of
    /// `text`.
    pub(super) fn character_index(text: &str, offset: usize) -> i32 {
        let before = text.get(..offset.min(text.len())).unwrap_or(text);
        i32::try_from(before.chars().count()).unwrap_or(i32::MAX)
    }
}

#[cfg(test)]
mod tests {
    use rstest::rstest;

    use super::*;

    #[rstest]
    #[case::return_accepts(gdk::Key::Return, gdk::ModifierType::empty(), Some(EditKey::Accept))]
    #[case::keypad_enter_accepts(
        gdk::Key::KP_Enter,
        gdk::ModifierType::empty(),
        Some(EditKey::Accept)
    )]
    #[case::escape_cancels(gdk::Key::Escape, gdk::ModifierType::empty(), Some(EditKey::Cancel))]
    #[case::tab_completes(gdk::Key::Tab, gdk::ModifierType::empty(), Some(EditKey::Complete))]
    #[case::up_is_older(gdk::Key::Up, gdk::ModifierType::empty(), Some(EditKey::Older))]
    #[case::down_is_newer(gdk::Key::Down, gdk::ModifierType::empty(), Some(EditKey::Newer))]
    #[case::caps_lock_changes_nothing(
        gdk::Key::Return,
        gdk::ModifierType::LOCK_MASK,
        Some(EditKey::Accept)
    )]
    #[case::control_return_is_the_fields(gdk::Key::Return, gdk::ModifierType::CONTROL_MASK, None)]
    #[case::a_letter_is_the_fields(gdk::Key::a, gdk::ModifierType::empty(), None)]
    fn the_dialog_owns_its_keys_unmodified(
        #[case] key: gdk::Key,
        #[case] modifiers: gdk::ModifierType,
        #[case] expected: Option<EditKey>,
    ) {
        assert_eq!(DialogWindow::edit_key(key, modifiers), expected);
    }

    #[rstest]
    #[case::at_the_start("héllo", 0, 0)]
    #[case::after_a_wide_letter("héllo", 2, 3)]
    #[case::at_the_end("héllo", 5, 6)]
    #[case::past_the_end("héllo", 9, 6)]
    fn a_character_index_is_a_byte_offset_and_back(
        #[case] text: &str,
        #[case] index: i32,
        #[case] offset: usize,
    ) {
        assert_eq!(cursor::byte_offset(text, index), offset);
        assert_eq!(
            cursor::character_index(text, offset),
            index.min(5),
            "back again"
        );
    }
}
