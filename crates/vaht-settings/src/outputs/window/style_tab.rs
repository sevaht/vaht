//! The Style tab.
//!
//! It has the colors every program prefers, which no output has its own of,
//! then the style variant each output shows. Below them a variant is edited.

use std::rc::Weak;

use gtk::prelude::*;
use vaht_ipc::StyleVariantName;

use super::OutputsWindow;
use super::style_variant_editor::StyleVariantEditor;
use super::variant_assignment::VariantAssignment;
use crate::color_preference::ColorPreferenceRow;
use crate::outputs::link::VahtLink;
use crate::outputs::state::Outputs;
use crate::widgets::{self, column};

/// The Style tab.
#[derive(Debug)]
pub(super) struct StyleTab {
    /// What holds it.
    root: gtk::Box,
    /// The variant each output shows.
    shown: VariantAssignment<StyleVariantName>,
    /// Edits a variant.
    editor: StyleVariantEditor,
}

impl StyleTab {
    /// Returns the tab of `window`.
    pub(super) fn new(window: &Weak<OutputsWindow>) -> Self {
        let root = column();
        root.append(ColorPreferenceRow::new().widget());
        root.append(&widgets::section("Style of each output"));
        let shown = VariantAssignment::new(window, &root, "variant");
        let editor = StyleVariantEditor::new(window);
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
