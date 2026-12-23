//! The Interface tab, of the interface settings (02 §10.3).
//!
//! They are under the heading of each table, side by side for the Default and
//! the selected output on the workspace chosen. A narrower scope says only the
//! settings ticked **Own**; the rest show what a wider one says. The
//! taskbar's buttons close the Taskbar's settings.

use std::cell::RefCell;
use std::rc::Weak;

use gtk::prelude::*;
use vaht_ipc::Scope;
use vaht_ipc::interface::InterfaceKey;
use vaht_settings_model::Setting;
use vaht_settings_model::outputs::Part;
use vaht_settings_model::outputs::scoped;

use super::scoped::{AlsoSet, DEFAULT_SAYS, TargetNote, WorkspaceRow, columns_grid};
use super::taskbar_buttons::TaskbarButtons;
use super::{OutputsWindow, changed};
use crate::outputs::link::VahtLink;
use crate::outputs::state::{InterfaceRow, Outputs};
use crate::setting_control::SettingControl;
use crate::widgets::{self, column, row};

/// What a narrower scope's column says where the Default's says what it
/// is for.
const NARROWER_SAYS: &str = "Settings not ticked Own show a wider one's.";

/// The heading of the taskbar's settings.
const TASKBAR_HEADING: &str = "Taskbar";

/// The Interface tab.
#[derive(Debug)]
pub(super) struct InterfaceTab {
    /// What holds it.
    root: gtk::Box,
    /// Where a change goes.
    target: TargetNote,
    /// Says vaht has not described the settings yet.
    waiting: gtk::Label,
    /// The workspace the columns are for.
    workspace: WorkspaceRow,
    /// The columns' names, and what each says of its settings.
    heads: gtk::Grid,
    /// Where the settings go.
    body: gtk::Box,
    /// The settings' rows, as made.
    rows: RefCell<Vec<RowView>>,
    /// What the rows were made of: the rows, and the columns' scopes.
    made_of: RefCell<MadeOf>,
    /// The taskbar's buttons.
    buttons: TaskbarButtons,
    /// The other scopes with their own.
    also_set: AlsoSet,
    /// The window.
    window: Weak<OutputsWindow>,
}

/// What the rows were made of: they are made anew when it changes.
#[derive(Debug, Default, PartialEq)]
struct MadeOf {
    /// The rows.
    rows: Vec<InterfaceRow>,
    /// The columns' scopes.
    scopes: Vec<Scope>,
}

/// One interface setting's row.
#[derive(Debug)]
struct RowView {
    /// Its key.
    key: InterfaceKey,
    /// Each column's part of it.
    cells: Vec<CellView>,
}

/// One column's part of a row.
#[derive(Debug)]
struct CellView {
    /// The column's scope.
    scope: Scope,
    /// Whether it has its own; none in the Default's.
    own: Option<gtk::CheckButton>,
    /// Whose it shows without its own.
    shows: gtk::Label,
    /// Where the controls are, which only its own can change.
    controls: gtk::Box,
    /// The controls, each with its setting as every output has it.
    settings: Vec<(Setting, SettingControl)>,
}

impl InterfaceTab {
    /// Returns the tab of `window`.
    pub(super) fn new(window: &Weak<OutputsWindow>) -> Self {
        let root = column();
        let target = TargetNote::new(window, Part::Interface);
        let waiting = widgets::dim("Waiting for vaht…");
        let workspace = WorkspaceRow::new(window);
        let heads = columns_grid();
        let body = column();
        let buttons = TaskbarButtons::new(window);
        let also_set = AlsoSet::new(window);
        let reset = gtk::Button::builder()
            .label("Reset all to vaht's built-in values")
            .tooltip_text(
                "Puts every default interface setting back to the value vaht has built in, and \
                 takes away every output's and workspace's own",
            )
            .halign(gtk::Align::Start)
            .build();
        let weak = Weak::clone(window);
        reset.connect_clicked(move |_| changed(&weak, Outputs::reset_interface));
        root.append(target.widget());
        root.append(&waiting);
        root.append(workspace.widget());
        root.append(&heads);
        root.append(&body);
        root.append(also_set.widget());
        root.append(&reset);
        Self {
            root,
            target,
            waiting,
            workspace,
            heads,
            body,
            rows: RefCell::default(),
            made_of: RefCell::default(),
            buttons,
            also_set,
            window: Weak::clone(window),
        }
    }

    /// Returns what holds it, to place in a window.
    pub(super) const fn widget(&self) -> &gtk::Box {
        &self.root
    }

    /// Shows what `state` says.
    pub(super) fn show(&self, state: &Outputs<VahtLink>) {
        self.target.show(state);
        let rows = state.interface_rows();
        self.waiting.set_visible(rows.is_empty());
        self.workspace.show(state, &state.interface_workspaces());
        let scopes: Vec<Scope> = state.columns().scopes().cloned().collect();
        let made_of = MadeOf { rows, scopes };
        if *self.made_of.borrow() != made_of {
            self.make(&made_of.rows, &made_of.scopes);
            self.made_of.replace(made_of);
        }
        for row_view in &*self.rows.borrow() {
            for cell in &row_view.cells {
                cell.show(state, row_view.key);
            }
        }
        self.buttons.show(state);
        self.also_set.show(state.interface_also_set());
    }

    /// Makes the columns' heads and the rows of `rows` for `scopes` anew.
    fn make(&self, rows: &[InterfaceRow], scopes: &[Scope]) {
        while let Some(child) = self.heads.first_child() {
            self.heads.remove(&child);
        }
        for (at, scope) in (0..).zip(scopes) {
            self.heads
                .attach(&widgets::strong(&scoped::scope_name(scope)), at, 0, 1, 1);
            let says = if scope.is_everywhere() {
                DEFAULT_SAYS
            } else {
                NARROWER_SAYS
            };
            self.heads.attach(&widgets::dim(says), at, 1, 1, 1);
        }
        // The taskbar's buttons are put back after the Taskbar's settings.
        if self.buttons.widget().parent().is_some() {
            self.body.remove(self.buttons.widget());
        }
        let mut views = Vec::new();
        widgets::rebuild(&self.body, |holder| {
            let mut table: Option<&str> = None;
            for interface_row in rows {
                if table != Some(&interface_row.heading) {
                    if table == Some(TASKBAR_HEADING) {
                        holder.append(self.buttons.widget());
                    }
                    holder.append(&widgets::strong(&interface_row.heading));
                    holder.append(&gtk::Separator::new(gtk::Orientation::Horizontal));
                    table = Some(&interface_row.heading);
                }
                views.push(self.make_row(holder, interface_row, scopes));
            }
            if table == Some(TASKBAR_HEADING) {
                holder.append(self.buttons.widget());
            }
        });
        self.rows.replace(views);
    }

    /// Makes `interface_row`'s row, for `scopes`, in `holder`.
    ///
    /// Each in a frame, so it reads as one block: named once across the
    /// columns, with what it is for, then the columns.
    fn make_row(
        &self,
        holder: &gtk::Box,
        interface_row: &InterfaceRow,
        scopes: &[Scope],
    ) -> RowView {
        let frame = column();
        widgets::set_margins(&frame);
        let title = widgets::strong(&interface_row.title);
        frame.append(&title);
        if let Some(description) = &interface_row.description {
            frame.append(&widgets::dim(description));
        }
        let grid = columns_grid();
        // The Own boxes' rows are as high in every column, so the controls
        // under them line up with the Default's, which has none.
        let own_rows = gtk::SizeGroup::new(gtk::SizeGroupMode::Vertical);
        let cells = (0..)
            .zip(scopes)
            .map(|(at, scope)| {
                let cell = CellView::new(&self.window, scope, interface_row, &title);
                let part = column();
                let own_row = row();
                if let Some(own) = &cell.own {
                    own_row.append(own);
                }
                own_row.append(&cell.shows);
                own_rows.add_widget(&own_row);
                part.append(&own_row);
                part.append(&cell.controls);
                grid.attach(&part, at, 0, 1, 1);
                cell
            })
            .collect();
        frame.append(&grid);
        holder.append(&gtk::Frame::builder().child(&frame).build());
        RowView {
            key: interface_row.key,
            cells,
        }
    }
}

impl CellView {
    /// Returns `scope`'s part of `interface_row`, in `window`, its control
    /// named by `title` when the row is one setting.
    fn new(
        window: &Weak<OutputsWindow>,
        scope: &Scope,
        interface_row: &InterfaceRow,
        title: &gtk::Label,
    ) -> Self {
        let key = interface_row.key;
        let own = (!scope.is_everywhere()).then(|| {
            let own = gtk::CheckButton::with_label("Own");
            own.set_tooltip_text(Some("Whether this has its own, starting as shown"));
            widgets::labeled_by(&own, title);
            let weak = Weak::clone(window);
            let owner = scope.clone();
            own.connect_toggled(move |own| {
                let is_own = own.is_active();
                changed(&weak, |state| state.set_interface_own(&owner, key, is_own));
            });
            own
        });
        // A line of its own height, empty or not, so the rows line up.
        let shows = widgets::dim(" ");
        let controls = column();
        let is_one = interface_row.settings.len() == 1;
        let settings = interface_row
            .settings
            .iter()
            .filter_map(|setting| {
                let scoped = Outputs::<VahtLink>::scoped_setting(scope, setting)?;
                let named_by = if is_one {
                    title.clone()
                } else {
                    let label = widgets::label(&setting.label);
                    if !setting.description.is_empty() {
                        label.set_tooltip_text(Some(&setting.description));
                    }
                    controls.append(&label);
                    label
                };
                let weak = Weak::clone(window);
                let control = SettingControl::new(&scoped, &named_by, move |edit| {
                    changed(&weak, |state| state.edit_interface(vec![edit]));
                });
                widgets::name(
                    control.widget(),
                    &format!("interface-{}-{}", scoped::scope_name(scope), scoped.path),
                );
                controls.append(control.widget());
                Some((setting.clone(), control))
            })
            .collect();
        Self {
            scope: scope.clone(),
            own,
            shows,
            controls,
            settings,
        }
    }

    /// Shows what `state` says of the setting at `key` for the cell's scope.
    fn show(&self, state: &Outputs<VahtLink>, key: InterfaceKey) {
        let cell = state.interface_cell(&self.scope, key);
        if let Some(own) = &self.own
            && own.is_active() != cell.is_own
        {
            own.set_active(cell.is_own);
        }
        let shows = if cell.is_own {
            " ".to_owned()
        } else {
            format!("Shows {}.", scoped::scope_name(&cell.from))
        };
        if self.shows.label() != shows {
            self.shows.set_label(&shows);
        }
        self.controls.set_sensitive(cell.is_own);
        for (setting, control) in &self.settings {
            let (value, is_default) = state.interface_value(&self.scope, setting);
            control.show(value.as_ref(), is_default, &[]);
        }
    }
}
