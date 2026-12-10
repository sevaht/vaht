//! What the Wallpaper tab shows around its two columns: the workspace they
//! are for, and every other scope with a choice of its own, to go to.

use std::collections::BTreeSet;
use std::num::NonZeroUsize;

use eframe::egui::{self, Ui};
use vaht_ipc::{Scope, WorkspaceNumber};
use vaht_settings_model::outputs::scoped;

use super::OutputsApp;
use crate::outputs::link::Link;

/// What the list calls every workspace.
const EVERY_WORKSPACE: &str = "All workspaces";

impl<L: Link> OutputsApp<L> {
    /// Draws the list of workspaces the columns are for, those in `with_own`
    /// marked as having choices of their own.
    pub(super) fn workspace_row(&mut self, ui: &mut Ui, with_own: &BTreeSet<WorkspaceNumber>) {
        let mut workspaces: Vec<WorkspaceNumber> = self
            .workspaces
            .iter()
            .filter_map(|workspace| NonZeroUsize::new(workspace.number))
            .map(WorkspaceNumber::new)
            .chain(with_own.iter().copied())
            .collect();
        workspaces.sort_unstable();
        workspaces.dedup();
        let title = |number: WorkspaceNumber| {
            let name = self
                .workspaces
                .iter()
                .find(|workspace| workspace.number == number.get().get())
                .map(|workspace| workspace.name.as_str())
                .filter(|name| *name != number.to_string());
            let mut title = match name {
                Some(name) => format!("Workspace {number} ({name})"),
                None => format!("Workspace {number}"),
            };
            if with_own.contains(&number) {
                title.push_str(" · has its own");
            }
            title
        };
        let selected_title = self
            .scoped_workspace
            .map_or_else(|| EVERY_WORKSPACE.to_owned(), title);
        let before = self.scoped_workspace;
        ui.horizontal(|ui| {
            let label = ui.label("Workspace:");
            egui::ComboBox::from_id_salt("scoped-workspace")
                .selected_text(selected_title)
                .show_ui(ui, |ui| {
                    ui.selectable_value(&mut self.scoped_workspace, None, EVERY_WORKSPACE);
                    for number in workspaces {
                        ui.selectable_value(
                            &mut self.scoped_workspace,
                            Some(number),
                            title(number),
                        );
                    }
                })
                .response
                .labelled_by(label.id);
        });
        if self.scoped_workspace != before {
            self.wallpaper.forget_draft();
        }
    }

    /// Draws `others`, the other scopes with choices of their own, each to
    /// click to show it in the columns.
    pub(super) fn also_set_row(&mut self, ui: &mut Ui, others: &[Scope]) {
        if others.is_empty() {
            return;
        }
        ui.add_space(4.0);
        ui.horizontal_wrapped(|ui| {
            ui.weak("Also set:");
            for scope in others {
                if ui
                    .link(scoped::scope_name(scope))
                    .on_hover_text("Show it above")
                    .clicked()
                {
                    if let Some(output) = &scope.output {
                        self.output = Some(output.clone());
                    }
                    self.scoped_workspace = scope.workspace;
                    self.wallpaper.forget_draft();
                }
            }
        });
    }
}
