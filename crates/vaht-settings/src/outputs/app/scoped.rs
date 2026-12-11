//! What the Style, Wallpaper and Interface tabs show around their two
//! columns: where a change goes, the workspace they are for, and every
//! other scope with a choice of its own, to go to.

use std::collections::BTreeSet;
use std::num::NonZeroUsize;

use eframe::egui::{self, Align, Layout, Ui, Vec2};
use vaht_ipc::{Scope, WorkspaceNumber};
use vaht_settings_model::outputs::scoped::ColumnState;
use vaht_settings_model::outputs::{Carry, ChangeTarget, Part, scoped};

use super::OutputsApp;
use crate::outputs::link::Link;

/// The room above the two columns, in points.
pub(super) const COLUMNS_SPACE: f32 = 4.0;

/// What the Default column says where the others have their check box.
pub(super) const DEFAULT_SAYS: &str = "For every output without its own.";

/// What the list calls every workspace.
const EVERY_WORKSPACE: &str = "All workspaces";

/// What the window calls a part, in the words its notes need.
#[derive(Debug, Clone, Copy)]
pub(super) struct PartWords {
    /// The tab that chooses it: "Style", "Wallpaper", "Interface".
    pub(super) tab: &'static str,
    /// What the settings have: "style", "wallpapers".
    pub(super) plural: &'static str,
    /// What a profile is given: "style", "wallpaper".
    pub(super) single: &'static str,
    /// What stands for it after a comma: "it", "them".
    pub(super) pronoun: &'static str,
    /// What the outputs do without a profile's own.
    pub(super) without: &'static str,
}

impl PartWords {
    /// Returns the words for `part`.
    pub(super) const fn of(part: Part) -> Self {
        match part {
            Part::Style => Self {
                tab: "Style",
                plural: "style",
                single: "style",
                pronoun: "it",
                without: "the outputs keep the default style",
            },
            Part::Wallpaper => Self {
                tab: "Wallpaper",
                plural: "wallpapers",
                single: "wallpaper",
                pronoun: "them",
                without: "the outputs show the default wallpapers",
            },
            Part::Interface => Self {
                tab: "Interface",
                plural: "interface settings",
                single: "interface settings",
                pronoun: "them",
                without: "the default interface settings are used",
            },
        }
    }
}

impl<L: Link> OutputsApp<L> {
    /// Draws where a change of `part` goes, and the button that gives the
    /// profile its own when it has none.
    pub(super) fn target_note(&mut self, ui: &mut Ui, part: Part) {
        let words = PartWords::of(part);
        let Some(name) = self
            .window
            .selected_profile()
            .map(|profile| profile.name.clone())
        else {
            ui.weak(format!(
                "Changes here are made to the default {}, which every profile without its own \
                 uses.",
                words.plural
            ));
            return;
        };
        match self.window.change_target(part) {
            ChangeTarget::Profile => {
                ui.weak(format!(
                    "Profile \"{name}\" has its own {}: changes here go into it.",
                    words.plural
                ));
            }
            ChangeTarget::Settings => {
                ui.horizontal_wrapped(|ui| {
                    ui.weak(format!(
                        "Profile \"{name}\" has no {single} of its own and uses the default \
                         {plural}: changes here change {pronoun} for every profile without its own.",
                        single = words.single,
                        plural = words.plural,
                        pronoun = words.pronoun,
                    ));
                    if ui
                        .button(format!("Give \"{name}\" its own {}", words.single))
                        .on_hover_text(format!("Starts it with the {} shown", words.plural))
                        .clicked()
                    {
                        self.window.set_carried(part, Carry::AsShown);
                    }
                });
            }
        }
    }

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

    /// Draws the head of the column for `scope`, whose state is `state`: its
    /// name, the "Own" check box labeled `own_label` (or what the Default is
    /// for), and which it shows without its own. Every column's head has the
    /// same rows, of the same height, so the columns' controls line up.
    /// Returns whether it is to have its own, when that is changed.
    pub(super) fn column_head(
        ui: &mut Ui,
        scope: &Scope,
        state: &ColumnState,
        own_label: &str,
    ) -> Option<bool> {
        ui.strong(scoped::scope_name(scope));
        let had_own = *state == ColumnState::Own;
        let mut is_own = had_own;
        Self::fixed_row(ui, |ui| {
            if *scope == Scope::default() {
                ui.weak(DEFAULT_SAYS);
            } else {
                ui.checkbox(&mut is_own, own_label);
            }
        });
        Self::fixed_row(ui, |ui| {
            if let ColumnState::FallsBack(found) = state {
                ui.weak(format!("Shows {}.", scoped::scope_name(found)));
            }
        });
        (is_own != had_own).then_some(is_own)
    }

    /// Draws `add` in a row as high as a check box, whatever it holds.
    pub(super) fn fixed_row(ui: &mut Ui, add: impl FnOnce(&mut Ui)) {
        let height = ui.spacing().interact_size.y;
        ui.allocate_ui_with_layout(
            Vec2::new(ui.available_width(), height),
            Layout::left_to_right(Align::Center),
            |ui| {
                ui.set_min_height(height);
                add(ui);
            },
        );
    }
}
