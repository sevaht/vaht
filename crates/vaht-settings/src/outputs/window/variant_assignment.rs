//! What the Style and Interface tabs show alike of which variant shows where.
//!
//! Where a change of that goes, the workspace chosen, and the variant each output
//! shows.

use std::rc::Weak;

use gtk::prelude::*;
use vaht_ipc::Scoped as _;

use super::OutputsWindow;
use super::scope_list::{ScopeLine, ScopeList};
use super::scoped::{AlsoSet, TargetNote, WorkspaceRow};
use super::top_bar::{NamingRow, Place};
use crate::outputs::link::VahtLink;
use crate::outputs::state::{Outputs, TabVariant, VariantChoice};
use crate::widgets::Choice;

/// Which variant shows where.
#[derive(Debug)]
pub(super) struct VariantAssignment<Name> {
    /// Where a change goes.
    target: TargetNote,
    /// The workspace the list is for.
    workspace: WorkspaceRow,
    /// The variant each output shows.
    shown: ScopeList<VariantChoice<Name>>,
    /// Where the name of a new one is typed.
    naming: NamingRow,
    /// The scopes not listed with their own.
    also_set: AlsoSet,
}

impl<Name: TabVariant> VariantAssignment<Name> {
    /// Returns that of `window`, added to `holder`; the list's widgets are named
    /// after `name`.
    pub(super) fn new(window: &Weak<OutputsWindow>, holder: &gtk::Box, name: &'static str) -> Self {
        let target = TargetNote::new(window, Name::PART);
        let workspace = WorkspaceRow::new(window);
        let shown = ScopeList::new(
            window,
            name,
            |state, scope, choice| state.choose_variant(scope, &choice),
            Outputs::edit_variant_of::<Name>,
        );
        let naming = NamingRow::new(window, Place::VariantList(Name::PART));
        let also_set = AlsoSet::new(window);
        holder.append(target.widget());
        holder.append(workspace.widget());
        holder.append(shown.widget());
        holder.append(naming.widget());
        holder.append(also_set.widget());
        Self {
            target,
            workspace,
            shown,
            naming,
            also_set,
        }
    }

    /// Shows what `state` says.
    pub(super) fn show(&self, state: &Outputs<VahtLink>) {
        self.target.show(state);
        let shown = Name::shown_in(state.model());
        let choices = Name::choices(&shown);
        self.workspace.show(state, &choices.workspaces_with_own());
        let listed = state.listed_scopes(choices);
        let lines = listed
            .scopes()
            .iter()
            .map(|scope| ScopeLine {
                scope: scope.clone(),
                title: state.listed_title(scope, choices),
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
        self.also_set.show(state, choices, listed.also_set(choices));
    }
}
