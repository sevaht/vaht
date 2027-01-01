//! The Style tab.
//!
//! It has the colors every program prefers, which no output has its own of,
//! then where a change of what shows which goes, the workspace chosen, and the
//! style variant each output shows. Below them a variant is edited.

use std::rc::Weak;

use gtk::prelude::*;
use vaht_ipc::Scoped as _;
use vaht_settings_model::outputs::Part;

use super::OutputsWindow;
use super::scope_list::{ScopeLine, ScopeList};
use super::scoped::{AlsoSet, TargetNote, WorkspaceRow};
use super::top_bar::{NamingRow, Place};
use super::variant_editor::VariantEditor;
use crate::color_preference::ColorPreferenceRow;
use crate::outputs::link::VahtLink;
use crate::outputs::state::{Outputs, VariantChoice};
use crate::widgets::{self, Choice, column};

/// The Style tab.
#[derive(Debug)]
pub(super) struct StyleTab {
    /// What holds it.
    root: gtk::Box,
    /// Where a change of what shows which goes.
    target: TargetNote,
    /// The workspace the list is for.
    workspace: WorkspaceRow,
    /// The variant each output shows.
    shown: ScopeList<VariantChoice>,
    /// Where the name of a new one is typed.
    naming: NamingRow,
    /// The scopes not listed with their own.
    also_set: AlsoSet,
    /// Edits a variant.
    editor: VariantEditor,
}

impl StyleTab {
    /// Returns the tab of `window`.
    pub(super) fn new(window: &Weak<OutputsWindow>) -> Self {
        let root = column();
        let target = TargetNote::new(window, Part::Style);
        let workspace = WorkspaceRow::new(window);
        let shown = ScopeList::new(
            window,
            "variant",
            |state, scope, choice| state.choose_variant(scope, &choice),
            Outputs::edit_variant_of,
        );
        let naming = NamingRow::new(window, Place::VariantList);
        let also_set = AlsoSet::new(window);
        let editor = VariantEditor::new(window);
        root.append(ColorPreferenceRow::new().widget());
        root.append(&widgets::section("Style of each output"));
        root.append(target.widget());
        root.append(workspace.widget());
        root.append(shown.widget());
        root.append(naming.widget());
        root.append(also_set.widget());
        root.append(editor.widget());
        Self {
            root,
            target,
            workspace,
            shown,
            naming,
            also_set,
            editor,
        }
    }

    /// Returns what holds it, to place in a window.
    pub(super) const fn widget(&self) -> &gtk::Box {
        &self.root
    }

    /// Shows what `state` says.
    pub(super) fn show(&self, state: &Outputs<VahtLink>) {
        self.target.show(state);
        let look = state.model().shown_look();
        self.workspace.show(state, &look.workspaces_with_own());
        let listed = state.listed_scopes(&look);
        let lines = listed
            .scopes()
            .iter()
            .map(|scope| ScopeLine {
                scope: scope.clone(),
                title: state.listed_title(scope),
                choices: state
                    .variants_offered(scope)
                    .into_iter()
                    .map(|offered| Choice::of(offered.value, offered.title))
                    .collect(),
                chosen: state.variant_choice(scope),
                says: None,
            })
            .collect();
        self.shown.show(lines);
        self.naming.show(state);
        self.also_set.show(listed.also_set(&look));
        self.editor.show(state);
    }
}
