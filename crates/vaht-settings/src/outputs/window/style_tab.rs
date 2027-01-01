//! The Style tab.
//!
//! It has the colors every program prefers, which no output has its own of,
//! then where a change of what shows which goes, the workspace chosen, and side
//! by side the style variants every output and the selected one show. Below
//! them a variant is edited.

use std::rc::Weak;

use gtk::prelude::*;
use vaht_ipc::Scoped as _;
use vaht_ipc::StyleVariantName;
use vaht_settings_model::outputs::Part;
use vaht_settings_model::outputs::scoped::{ColumnState, scope_name};

use super::OutputsWindow;
use super::scoped::{
    AlsoSet, DEFAULT_SAYS, Side, TargetNote, WorkspaceRow, changed_in, columns_grid,
};
use super::top_bar::{NamingRow, Place};
use super::variant_editor::VariantEditor;
use crate::color_preference::ColorPreferenceRow;
use crate::outputs::link::VahtLink;
use crate::outputs::state::Outputs;
use crate::widgets::{self, Choice, ChoiceList, column};

/// The Style tab.
#[derive(Debug)]
pub(super) struct StyleTab {
    /// What holds it.
    root: gtk::Box,
    /// Where a change of what shows which goes.
    target: TargetNote,
    /// The workspace the columns are for.
    workspace: WorkspaceRow,
    /// The Default's column, and the selected output's.
    columns: [VariantColumn; 2],
    /// The other scopes with their own.
    also_set: AlsoSet,
    /// Edits a variant.
    editor: VariantEditor,
}

/// The style variant one scope shows.
#[derive(Debug)]
struct VariantColumn {
    /// Which column.
    side: Side,
    /// The scope's name.
    name: gtk::Label,
    /// What the Default is for, or whether an output has one of its own.
    says: gtk::Label,
    /// What can be changed.
    controls: gtk::Box,
    /// The variant.
    variant: ChoiceList<Option<StyleVariantName>>,
    /// Where the name of a new one is typed.
    naming: NamingRow,
}

impl StyleTab {
    /// Returns the tab of `window`.
    pub(super) fn new(window: &Weak<OutputsWindow>) -> Self {
        let root = column();
        let target = TargetNote::new(window, Part::Style);
        let workspace = WorkspaceRow::new(window);
        let grid = columns_grid();
        let columns = Side::BOTH.map(|side| VariantColumn::new(window, side, &grid));
        let also_set = AlsoSet::new(window);
        let editor = VariantEditor::new(window);
        root.append(ColorPreferenceRow::new().widget());
        root.append(&gtk::Separator::new(gtk::Orientation::Horizontal));
        root.append(target.widget());
        root.append(workspace.widget());
        root.append(&grid);
        root.append(also_set.widget());
        root.append(&gtk::Separator::new(gtk::Orientation::Horizontal));
        root.append(editor.widget());
        Self {
            root,
            target,
            workspace,
            columns,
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
        for column in &self.columns {
            column.show(state);
        }
        self.also_set.show(state.columns().also_set(&look));
        self.editor.show(state);
    }
}

impl VariantColumn {
    /// Returns the column on `side` of `window`, placed in `grid`.
    fn new(window: &Weak<OutputsWindow>, side: Side, grid: &gtk::Grid) -> Self {
        let name = widgets::strong("");
        let says = widgets::dim("");
        grid.attach(&name, side.column(), 0, 1, 1);
        grid.attach(&says, side.column(), 1, 1, 1);
        let controls = column();
        let weak = Weak::clone(window);
        let variant = ChoiceList::new(move |variant: Option<StyleVariantName>| {
            changed_in(&weak, side, |state, scope| {
                state.assign_variant(scope, variant.as_ref());
            });
        });
        controls.append(&widgets::named_row("Style variant:", variant.widget()));
        let new = gtk::Button::builder()
            .label("New variant…")
            .tooltip_text("Makes one based on the one shown, and shows it here")
            .halign(gtk::Align::Start)
            .build();
        let weak = Weak::clone(window);
        new.connect_clicked(move |_| {
            changed_in(&weak, side, Outputs::start_new_style_variant);
        });
        controls.append(&new);
        let naming = NamingRow::new(window, Place::Column(side));
        controls.append(naming.widget());
        grid.attach(&controls, side.column(), 2, 1, 1);
        Self {
            side,
            name,
            says,
            controls,
            variant,
            naming,
        }
    }

    /// Shows the variant of the column's scope in `state`; nothing while it has
    /// none.
    fn show(&self, state: &Outputs<VahtLink>) {
        let scope = self.side.scope(state);
        self.name.set_visible(scope.is_some());
        self.says.set_visible(scope.is_some());
        self.controls.set_visible(scope.is_some());
        let Some(scope) = scope else {
            return;
        };
        self.name.set_label(&scope_name(&scope));
        self.says.set_label(&match state.look_column(&scope) {
            ColumnState::Own if scope.is_everywhere() => DEFAULT_SAYS.to_owned(),
            ColumnState::Own => "Has one of its own.".to_owned(),
            ColumnState::FallsBack(found) => format!("As {}.", scope_name(&found)),
        });
        let variants = state
            .variants_offered(&scope)
            .into_iter()
            .map(|offered| Choice::of(offered.variant, offered.title))
            .collect();
        self.variant.show(variants, &state.assigned_variant(&scope));
        self.naming.show(state);
    }
}
