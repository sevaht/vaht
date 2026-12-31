//! A button that says a font family, in that font, and opens GTK's own
//! window of fonts to pick another: a list to search, each family in its own
//! letters, and a line to try it on.

use std::cell::RefCell;
use std::rc::Rc;

use gtk::pango;
use gtk::prelude::*;

/// The button, which tells what the person picks.
#[derive(Debug)]
pub(crate) struct FontPicker {
    /// The button.
    button: gtk::FontDialogButton,
    /// Says that the font is not installed: GTK's button then says "None".
    missing: gtk::Label,
    /// The family [`FontPicker::show`] last showed.
    shown: Rc<RefCell<String>>,
}

impl FontPicker {
    /// Returns a button that calls `chosen` with the family the person picks.
    pub(crate) fn new(chosen: impl Fn(String) + 'static) -> Self {
        let dialog = gtk::FontDialog::builder().title("Pick a font").build();
        let button = gtk::FontDialogButton::builder()
            .dialog(&dialog)
            .level(gtk::FontLevel::Family)
            .use_font(true)
            .build();
        let shown: Rc<RefCell<String>> = Rc::default();
        let showing = Rc::clone(&shown);
        button.connect_font_desc_notify(move |button| {
            let picked = button.font_desc().and_then(|font| font.family());
            // What `show` shows is not the person's choice.
            if let Some(picked) = picked
                && *showing.borrow() != picked.as_str()
            {
                chosen(picked.into());
            }
        });
        let missing = gtk::Label::new(None);
        missing.add_css_class("dim-label");
        Self {
            button,
            missing,
            shown,
        }
    }

    /// Returns the button, to place in a window.
    pub(crate) const fn widget(&self) -> &gtk::FontDialogButton {
        &self.button
    }

    /// Returns the family the button says, if it says one.
    pub(crate) fn family(&self) -> Option<String> {
        let font = self.button.font_desc()?;
        font.family().map(Into::into)
    }

    /// Returns what says that the font is not installed, to place after the
    /// button.
    pub(crate) const fn missing(&self) -> &gtk::Label {
        &self.missing
    }

    /// Shows the font `family`.
    pub(crate) fn show(&self, family: &str) {
        family.clone_into(&mut self.shown.borrow_mut());
        let is_said = self.family().is_some_and(|said| said == family);
        if !is_said {
            let mut font = pango::FontDescription::new();
            font.set_family(family);
            self.button.set_font_desc(&font);
        }
        let families = self.button.pango_context().list_families();
        let is_installed = families
            .iter()
            .any(|installed| installed.name().eq_ignore_ascii_case(family));
        self.missing.set_visible(!is_installed);
        self.missing
            .set_label(&format!("{family} is not installed; another stands in"));
    }
}
