//! The Interface tab: the interface variant (02 §10.3) each output shows, and
//! below them a variant to edit.

use std::rc::Weak;

use gtk::prelude::*;
use vaht_ipc::InterfaceVariantName;

use super::OutputsWindow;
use super::interface_variant_editor::InterfaceVariantEditor;
use super::variant_assignment::VariantAssignment;
use crate::outputs::link::VahtLink;
use crate::outputs::state::Outputs;
use crate::widgets::{self, column};

/// The Interface tab.
#[derive(Debug)]
pub(super) struct InterfaceTab {
    /// What holds it.
    root: gtk::Box,
    /// The variant each output shows.
    shown: VariantAssignment<InterfaceVariantName>,
    /// Edits a variant.
    editor: InterfaceVariantEditor,
}

impl InterfaceTab {
    /// Returns the tab of `window`.
    pub(super) fn new(window: &Weak<OutputsWindow>) -> Self {
        let root = column();
        root.append(&widgets::first_section("Interface of each output"));
        let shown = VariantAssignment::new(window, &root, "interface-variant");
        let editor = InterfaceVariantEditor::new(window);
        root.append(editor.widget());
        Self {
            root,
            shown,
            editor,
        }
    }

    /// Returns what holds it, to place in a window.
    pub(super) const fn widget(&self) -> &gtk::Box {
        &self.root
    }

    /// Shows what `state` says.
    pub(super) fn show(&self, state: &Outputs<VahtLink>) {
        self.shown.show(state);
        self.editor.show(state);
    }
}
