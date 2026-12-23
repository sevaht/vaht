//! The bar along the bottom: what went wrong, the buttons, and what is not
//! saved.
//!
//! They apply the layout, revert, save, and save as a new profile. Revert and
//! Save are offered together, while something is not saved.

use std::rc::Weak;

use gtk::prelude::*;
use vaht_settings_model::outputs::NewSettings;

use super::top_bar::{NamingRow, Place};
use super::{OutputsWindow, changed};
use crate::outputs::link::VahtLink;
use crate::outputs::state::Outputs;
use crate::widgets::{self, column, row};

/// The bar along the bottom.
#[derive(Debug)]
pub(super) struct BottomBar {
    /// What holds it.
    root: gtk::Box,
    /// What went wrong last.
    problem: gtk::Label,
    /// Tries the layout shown.
    apply: gtk::Button,
    /// Drops every change not saved.
    revert: gtk::Button,
    /// Saves what is changed.
    save: gtk::Button,
    /// Saves the outputs shown under a new name.
    save_as_new: SaveAsNew,
    /// Says what is not saved.
    unsaved: gtk::Label,
    /// Where the new name is typed.
    naming: NamingRow,
}

/// The button that saves the outputs shown and their settings as a new
/// profile, which the Profile tab offers too.
#[derive(Debug, Clone)]
pub(super) struct SaveAsNew(gtk::Button);

impl SaveAsNew {
    /// Returns the button of `window`.
    pub(super) fn new(window: &Weak<OutputsWindow>) -> Self {
        let button = gtk::Button::with_label("Save as new profile…");
        let weak = Weak::clone(window);
        button.connect_clicked(move |_| {
            changed(&weak, |state| state.start_new(NewSettings::Shown));
        });
        Self(button)
    }

    /// Returns the button, to place in a window.
    pub(super) const fn widget(&self) -> &gtk::Button {
        &self.0
    }

    /// Offers it if the layout shown is applied.
    pub(super) fn show(&self, state: &Outputs<VahtLink>) {
        let is_to_apply = state.is_to_apply();
        self.0.set_sensitive(!is_to_apply);
        self.0.set_tooltip_text(Some(if is_to_apply {
            "Apply the layout first"
        } else {
            "Saves the outputs shown and these settings under a new name"
        }));
    }
}

impl BottomBar {
    /// Returns the bar of `window`.
    pub(super) fn new(window: &Weak<OutputsWindow>) -> Self {
        let root = column();
        let problem = widgets::problem("");
        problem.set_visible(false);
        let line = row();
        let apply = gtk::Button::builder()
            .label("Apply layout")
            .tooltip_text("Sets the outputs up as shown, to keep or go back from")
            .build();
        let weak = Weak::clone(window);
        apply.connect_clicked(move |_| changed(&weak, Outputs::apply_layout));
        let revert = gtk::Button::with_label("Revert");
        let weak = Weak::clone(window);
        revert.connect_clicked(move |_| changed(&weak, Outputs::revert));
        let save = gtk::Button::with_label("Save");
        let weak = Weak::clone(window);
        save.connect_clicked(move |_| changed(&weak, Outputs::save));
        let save_as_new = SaveAsNew::new(window);
        let unsaved = widgets::dim("");
        line.append(&apply);
        line.append(&revert);
        line.append(&save);
        line.append(save_as_new.widget());
        line.append(&unsaved);
        let naming = NamingRow::new(window, Place::Bottom);
        root.append(&problem);
        root.append(&line);
        root.append(naming.widget());
        Self {
            root,
            problem,
            apply,
            revert,
            save,
            save_as_new,
            unsaved,
            naming,
        }
    }

    /// Returns what holds it, to place in a window.
    pub(super) const fn widget(&self) -> &gtk::Box {
        &self.root
    }

    /// Shows what `state` says.
    pub(super) fn show(&self, state: &Outputs<VahtLink>) {
        widgets::show_words(&self.problem, state.problem());
        self.apply.set_visible(state.model().edits_live());
        self.apply.set_sensitive(state.is_to_apply());
        let unsaved = state.unsaved_list();
        self.revert.set_sensitive(!unsaved.is_empty());
        self.revert.set_tooltip_text(Some(if unsaved.is_empty() {
            "Nothing is changed"
        } else {
            "Drops every change not saved"
        }));
        self.save.set_label(&state.save_label());
        self.save.set_sensitive(state.can_save());
        self.save.set_tooltip_text(Some(&state.save_hint()));
        self.save_as_new.show(state);
        widgets::show_words(
            &self.unsaved,
            (!unsaved.is_empty())
                .then(|| format!("Not saved: {unsaved}"))
                .as_deref(),
        );
        self.naming.show(state);
    }
}
