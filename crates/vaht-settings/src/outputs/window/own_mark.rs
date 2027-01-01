//! The mark of what a variant says itself, and has not from its parent.

use gtk::pango;
use gtk::prelude::*;

use crate::widgets;

/// The name of something a variant can have from its parent, and the
/// button that has it so again.
///
/// The name is bold, and the button shown, while the variant says it itself:
/// both are seen in any theme.
#[derive(Debug)]
pub(super) struct OwnMark {
    /// The name.
    name: gtk::Label,
    /// The button.
    reset: gtk::Button,
}

impl OwnMark {
    /// Returns that of what is called `name`, which calls `reset` when the
    /// person has it as the parent does.
    pub(super) fn new(name: &str, reset: impl Fn() + 'static) -> Self {
        let button = gtk::Button::with_label("Reset");
        widgets::named(&button, &format!("Reset {name}"));
        button.connect_clicked(move |_| reset());
        Self {
            name: widgets::label(name),
            reset: button,
        }
    }

    /// Puts it in row `at` of `grid`, around `control`, which it names.
    pub(super) fn place(
        &self,
        grid: &gtk::Grid,
        at: i32,
        control: &impl IsA<gtk::Widget>,
        named: &impl IsA<gtk::Accessible>,
    ) {
        widgets::labeled_by(named, &self.name);
        control.set_halign(gtk::Align::Start);
        // Beside the first line of a tall control, not halfway down it.
        for beside in [
            self.name.upcast_ref::<gtk::Widget>(),
            self.reset.upcast_ref(),
        ] {
            beside.set_valign(gtk::Align::BaselineFill);
        }
        grid.attach(&self.name, 0, at, 1, 1);
        grid.attach(control, 1, at, 1, 1);
        grid.attach(&self.reset, 2, at, 1, 1);
    }

    /// Returns the name's label, to line others up with.
    pub(super) const fn name(&self) -> &gtk::Label {
        &self.name
    }

    /// Shows whether the variant says it itself; `parent` is what the parent
    /// has.
    pub(super) fn show(&self, is_own: bool, parent: Option<&str>) {
        let weight = if is_own {
            pango::Weight::Bold
        } else {
            pango::Weight::Normal
        };
        let attributes = pango::AttrList::new();
        attributes.insert(pango::AttrInt::new_weight(weight));
        self.name.set_attributes(Some(&attributes));
        self.reset.set_visible(is_own);
        let goes_back = parent.map(|parent| format!("Back to the parent's: {parent}"));
        self.reset.set_tooltip_text(goes_back.as_deref());
    }
}
