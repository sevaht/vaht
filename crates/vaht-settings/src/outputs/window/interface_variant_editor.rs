//! Where the Interface tab edits an interface variant.
//!
//! What is done with it whole ([`VariantHead`]), then the interface settings,
//! under the heading of each table. The taskbar's buttons close the Taskbar's.

use std::cell::RefCell;
use std::rc::Weak;

use gtk::prelude::*;
use vaht_ipc::InterfaceVariantName;
use vaht_ipc::interface::InterfaceKey;
use vaht_settings_model::Setting;
use vaht_settings_model::outputs::interface_variant_changes::InterfaceVariantChange;

use super::own_mark::OwnMark;
use super::taskbar_buttons::TaskbarButtons;
use super::variant_head::{HeadWords, VariantHead};
use super::{OutputsWindow, changed};
use crate::outputs::link::VahtLink;
use crate::outputs::state::{InterfaceRow, Outputs, ShownInterface};
use crate::setting_control::SettingControl;
use crate::widgets::{self, column};

/// The heading of the taskbar's settings.
const TASKBAR_HEADING: &str = "Taskbar";

/// The part of the tab that edits an interface variant.
#[derive(Debug)]
pub(super) struct InterfaceVariantEditor {
    /// Which is edited, and what is done with it whole.
    head: VariantHead<InterfaceVariantName>,
    /// Says vaht has not described the settings yet.
    waiting: gtk::Label,
    /// Where the settings go.
    body: gtk::Box,
    /// The settings' rows, as made.
    rows: RefCell<Vec<RowView>>,
    /// What the rows were made of: they are made anew when it changes.
    made_of: RefCell<Vec<InterfaceRow>>,
    /// The taskbar's buttons.
    buttons: TaskbarButtons,
    /// Takes out all the variant says itself.
    reset: gtk::Button,
    /// The window.
    window: Weak<OutputsWindow>,
}

/// One interface setting's row.
#[derive(Debug)]
struct RowView {
    /// Its key.
    key: InterfaceKey,
    /// Its name, and whether the variant says it itself.
    mark: OwnMark,
    /// The controls, each with its setting.
    controls: Vec<(Setting, SettingControl)>,
}

impl InterfaceVariantEditor {
    /// Returns that of `window`.
    pub(super) fn new(window: &Weak<OutputsWindow>) -> Self {
        let head = VariantHead::new(
            window,
            HeadWords {
                heading: "Edit an interface variant",
                built_in: "It is how vaht comes, so a change makes a new variant.",
                name: "interface-variant-edited",
            },
        );
        let waiting = widgets::dim("Waiting for vaht…");
        let body = column();
        let reset = gtk::Button::new();
        reset.set_halign(gtk::Align::Start);
        let weak = Weak::clone(window);
        reset.connect_clicked(move |_| {
            changed(&weak, |state| {
                state.change_variant::<InterfaceVariantName>(InterfaceVariantChange::Reset);
            });
        });
        head.widget().append(&waiting);
        head.widget().append(&body);
        head.widget().append(&reset);
        Self {
            head,
            waiting,
            body,
            rows: RefCell::default(),
            made_of: RefCell::default(),
            buttons: TaskbarButtons::new(window),
            reset,
            window: Weak::clone(window),
        }
    }

    /// Returns what holds it, to place in a window.
    pub(super) const fn widget(&self) -> &gtk::Box {
        self.head.widget()
    }

    /// Shows the interface variant `state` edits.
    pub(super) fn show(&self, state: &Outputs<VahtLink>) {
        self.head.show(state);
        let rows = state.interface_rows();
        self.waiting.set_visible(rows.is_empty());
        if *self.made_of.borrow() != rows {
            self.make(&rows);
            self.made_of.replace(rows);
        }
        let shown = state.edited_interface();
        for view in &*self.rows.borrow() {
            view.show(&shown);
        }
        self.buttons.show(state);
        let parent: Option<InterfaceVariantName> = state.parent_of_edited();
        self.reset.set_visible(parent.is_some());
        self.reset
            .set_sensitive(state.can_reset_interface_variant());
        if let Some(parent) = parent {
            self.reset
                .set_label(&format!("Reset all to {}", parent.title()));
        }
    }

    /// Makes the rows of `rows` anew.
    fn make(&self, rows: &[InterfaceRow]) {
        // The taskbar's buttons are put back after the Taskbar's settings.
        if self.buttons.widget().parent().is_some() {
            self.body.remove(self.buttons.widget());
        }
        let mut views = Vec::new();
        widgets::rebuild(&self.body, |holder| {
            for table in rows.chunk_by(|one, next| one.heading == next.heading) {
                let Some(first) = table.first() else {
                    continue;
                };
                holder.append(&widgets::group(&first.heading));
                let grid = widgets::grid();
                for (at, interface_row) in (0..).zip(table) {
                    let view = RowView::new(&self.window, interface_row, &grid, at);
                    self.head.names().add_widget(view.mark.name());
                    views.push(view);
                }
                holder.append(&grid);
                if first.heading == TASKBAR_HEADING {
                    holder.append(self.buttons.widget());
                }
            }
        });
        self.rows.replace(views);
    }
}

impl RowView {
    /// Returns the row of `interface_row`, in `window`, placed in row `at` of
    /// `grid`.
    fn new(
        window: &Weak<OutputsWindow>,
        interface_row: &InterfaceRow,
        grid: &gtk::Grid,
        at: i32,
    ) -> Self {
        let key = interface_row.key;
        let weak = Weak::clone(window);
        let mark = OwnMark::new(&interface_row.title, move || {
            changed(&weak, |state| state.reset_interface_setting(key));
        });
        mark.name()
            .set_tooltip_text(interface_row.description.as_deref());
        let holder = column();
        // The name is beside the first line of several.
        holder.set_baseline_child(0);
        let is_one = interface_row.settings.len() == 1;
        let controls = interface_row
            .settings
            .iter()
            .map(|setting| {
                let named_by = if is_one {
                    mark.name().clone()
                } else {
                    let label = widgets::label(&setting.label);
                    if !setting.description.is_empty() {
                        label.set_tooltip_text(Some(&setting.description));
                    }
                    holder.append(&label);
                    label
                };
                let weak = Weak::clone(window);
                let control = SettingControl::new(setting, &named_by, move |edit| {
                    changed(&weak, |state| state.edit_interface_setting(&edit));
                });
                widgets::name(control.widget(), &format!("interface-{}", setting.path));
                holder.append(control.widget());
                (setting.clone(), control)
            })
            .collect();
        mark.place(grid, at, &holder, &holder);
        Self {
            key,
            mark,
            controls,
        }
    }

    /// Shows its setting as `shown` has it.
    fn show(&self, shown: &ShownInterface) {
        self.mark
            .show(shown.is_own(self.key), shown.inherited(self.key).as_deref());
        for (setting, control) in &self.controls {
            // What resets it is beside its name.
            control.show(shown.at(setting.path.parts()), true, &[]);
        }
    }
}
