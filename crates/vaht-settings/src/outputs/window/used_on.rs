//! Which computers the selected profile is used on: any, or those ticked.

use std::cell::RefCell;
use std::rc::Weak;

use gtk::prelude::*;
use vaht_ipc::{ComputerName, KnownComputer};

use super::{OutputsWindow, changed};
use crate::appearance::SPACING_PIXELS;
use crate::outputs::link::VahtLink;
use crate::outputs::state::{Outputs, computer_title};
use crate::widgets::{self, column, row};

/// What is said where this computer has no name to limit a profile to.
const NO_NAME: &str = "This computer has no name to limit a profile to: give it one in Profiles… > \
                       Computers….";

/// What is said of the only computer ticked.
const LAST: &str = "A profile for some computers is for one at least.";

/// The computers the selected profile is used on.
#[derive(Debug)]
pub(super) struct UsedOn {
    /// What holds it.
    root: gtk::Box,
    /// Has it used on any.
    any: gtk::CheckButton,
    /// Has it used only on those ticked.
    only: gtk::CheckButton,
    /// Each known computer, to tick.
    computers: gtk::FlowBox,
    /// Each computer's box, with the computer.
    boxes: RefCell<Vec<(KnownComputer, gtk::CheckButton)>>,
    /// Says this computer has no name.
    no_name: gtk::Label,
    /// The window.
    window: Weak<OutputsWindow>,
}

impl UsedOn {
    /// Returns that of `window`.
    pub(super) fn new(window: &Weak<OutputsWindow>) -> Self {
        let root = column();
        let line = row();
        let any = gtk::CheckButton::with_label("Any computer");
        let only = gtk::CheckButton::with_label("Only these:");
        only.set_group(Some(&any));
        for choice in [&any, &only] {
            choice.set_margin_start(SPACING_PIXELS);
        }
        let weak = Weak::clone(window);
        only.connect_toggled(move |only| {
            let is_limited = only.is_active();
            changed(&weak, |state| state.set_limited(is_limited));
        });
        let computers = widgets::flow();
        computers.set_hexpand(true);
        line.append(&widgets::label("Used on:"));
        line.append(&any);
        line.append(&only);
        line.append(&computers);
        let no_name = widgets::dim(NO_NAME);
        root.append(&line);
        root.append(&no_name);
        Self {
            root,
            any,
            only,
            computers,
            boxes: RefCell::default(),
            no_name,
            window: Weak::clone(window),
        }
    }

    /// Returns what holds it, to place in a window.
    pub(super) const fn widget(&self) -> &gtk::Box {
        &self.root
    }

    /// Shows the computers the profile `state` edits is used on.
    pub(super) fn show(&self, state: &Outputs<VahtLink>) {
        let known = state.model().known_computers();
        let chosen = state.model().fields().computers;
        self.only.set_sensitive(!known.is_empty());
        self.any.set_active(chosen.is_none());
        self.only.set_active(chosen.is_some());
        self.computers.set_visible(chosen.is_some());
        self.no_name
            .set_visible(state.model().computer().name().is_none());
        if !self
            .boxes
            .borrow()
            .iter()
            .map(|(computer, _)| computer)
            .eq(known.iter())
        {
            self.list(known);
        }
        for (computer, check) in &*self.boxes.borrow() {
            let is_used = chosen
                .as_ref()
                .is_some_and(|chosen| chosen.contains(&computer.name));
            let is_last = is_used
                && chosen
                    .as_ref()
                    .is_some_and(|chosen| chosen.without(&computer.name).is_none());
            check.set_active(is_used);
            check.set_sensitive(!is_last);
            check.set_tooltip_text(is_last.then_some(LAST));
        }
    }

    /// Makes a box for each of `known`.
    fn list(&self, known: Vec<KnownComputer>) {
        while let Some(child) = self.computers.first_child() {
            self.computers.remove(&child);
        }
        let boxes = known
            .into_iter()
            .map(|computer| {
                let check = gtk::CheckButton::with_label(&computer_title(&computer));
                let weak = Weak::clone(&self.window);
                let name: ComputerName = computer.name.clone();
                check.connect_toggled(move |check| {
                    let is_used = check.is_active();
                    changed(&weak, |state| state.set_used_on(&name, is_used));
                });
                self.computers.append(&check);
                (computer, check)
            })
            .collect();
        self.boxes.replace(boxes);
    }
}
