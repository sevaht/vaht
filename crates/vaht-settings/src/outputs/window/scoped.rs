//! What the Style, Wallpaper and Interface tabs show around their two columns.
//!
//! Where a change goes, the workspace they are for, the head of each column,
//! and every other scope with a choice of its own, to go to.

use std::cell::RefCell;
use std::collections::BTreeSet;
use std::rc::Weak;

use gtk::prelude::*;
use vaht_ipc::{Scope, WorkspaceNumber};
use vaht_settings_model::outputs::Part;
use vaht_settings_model::outputs::scoped::{self, ColumnState};

use super::{OutputsWindow, changed};
use crate::outputs::link::VahtLink;
use crate::outputs::state::{Outputs, Target};
use crate::widgets::{self, Choice, ChoiceList, labeled_by, row};

/// What the Default column says where the others have their check box.
pub(super) const DEFAULT_SAYS: &str = "For every output without its own.";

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

/// Where a change of a part goes, and the button that gives the profile its
/// own when it has none.
#[derive(Debug)]
pub(super) struct TargetNote {
    /// What holds it.
    root: gtk::Box,
    /// What it says.
    words: gtk::Label,
    /// Gives the profile its own.
    give: gtk::Button,
    /// The part.
    part: Part,
}

impl TargetNote {
    /// Returns the note of `part`, in `window`.
    pub(super) fn new(window: &Weak<OutputsWindow>, part: Part) -> Self {
        let root = row();
        let words = widgets::dim("");
        words.set_hexpand(true);
        let give = gtk::Button::new();
        give.set_valign(gtk::Align::Center);
        give.set_tooltip_text(Some(&format!(
            "Starts it with the {} shown",
            PartWords::of(part).plural
        )));
        let weak = Weak::clone(window);
        give.connect_clicked(move |_| changed(&weak, |state| state.set_carried(part, true)));
        root.append(&words);
        root.append(&give);
        Self {
            root,
            words,
            give,
            part,
        }
    }

    /// Returns what holds it, to place in a window.
    pub(super) const fn widget(&self) -> &gtk::Box {
        &self.root
    }

    /// Shows where a change goes in `state`.
    pub(super) fn show(&self, state: &Outputs<VahtLink>) {
        let words = PartWords::of(self.part);
        let (said, give) = match state.target(self.part) {
            Target::Settings => (
                format!(
                    "Changes here are made to the default {}, which every profile without its \
                     own uses.",
                    words.plural
                ),
                None,
            ),
            Target::Profile(name) => (
                format!(
                    "Profile \"{name}\" has its own {}: changes here go into it.",
                    words.plural
                ),
                None,
            ),
            Target::Shared(name) => (
                format!(
                    "Profile \"{name}\" has no {single} of its own and uses the default \
                     {plural}: changes here change {pronoun} for every profile without its own.",
                    single = words.single,
                    plural = words.plural,
                    pronoun = words.pronoun,
                ),
                Some(format!("Give \"{name}\" its own {}", words.single)),
            ),
        };
        widgets::show_words(&self.words, Some(&said));
        self.give.set_visible(give.is_some());
        if let Some(give) = give {
            self.give.set_label(&give);
        }
    }
}

/// The list of workspaces the columns are for.
#[derive(Debug)]
pub(super) struct WorkspaceRow {
    /// What holds it.
    root: gtk::Box,
    /// The list.
    list: ChoiceList<Option<WorkspaceNumber>>,
}

impl WorkspaceRow {
    /// Returns the row of `window`.
    pub(super) fn new(window: &Weak<OutputsWindow>) -> Self {
        let root = row();
        let name = widgets::label("Workspace:");
        let weak = Weak::clone(window);
        let list = ChoiceList::new(move |workspace| {
            changed(&weak, |state| state.choose_workspace(workspace));
        });
        labeled_by(list.widget(), &name);
        root.append(&name);
        root.append(list.widget());
        Self { root, list }
    }

    /// Returns what holds it, to place in a window.
    pub(super) const fn widget(&self) -> &gtk::Box {
        &self.root
    }

    /// Shows the workspaces of `state`, those in `with_own` marked as having
    /// choices of their own.
    pub(super) fn show(&self, state: &Outputs<VahtLink>, with_own: &BTreeSet<WorkspaceNumber>) {
        let choices = state
            .workspace_choices(with_own)
            .into_iter()
            .map(|choice| Choice::of(choice.number, choice.title))
            .collect();
        self.list.show(choices, &state.scoped_workspace());
    }
}

/// The other scopes with choices of their own, each to click to show it in
/// the columns.
#[derive(Debug)]
pub(super) struct AlsoSet {
    /// What holds them.
    root: gtk::Box,
    /// Where they go.
    links: gtk::FlowBox,
    /// Those shown.
    shown: RefCell<Vec<Scope>>,
    /// The window, which a click changes.
    window: Weak<OutputsWindow>,
}

impl AlsoSet {
    /// Returns the row of `window`.
    pub(super) fn new(window: &Weak<OutputsWindow>) -> Self {
        let root = row();
        root.append(&widgets::dim("Also set:"));
        let links = gtk::FlowBox::builder()
            .selection_mode(gtk::SelectionMode::None)
            .max_children_per_line(u32::MAX)
            .hexpand(true)
            .build();
        root.append(&links);
        root.set_visible(false);
        Self {
            root,
            links,
            shown: RefCell::default(),
            window: Weak::clone(window),
        }
    }

    /// Returns what holds it, to place in a window.
    pub(super) const fn widget(&self) -> &gtk::Box {
        &self.root
    }

    /// Shows `others`.
    pub(super) fn show(&self, others: Vec<Scope>) {
        self.root.set_visible(!others.is_empty());
        if *self.shown.borrow() == others {
            return;
        }
        while let Some(child) = self.links.first_child() {
            self.links.remove(&child);
        }
        for scope in &others {
            let link = gtk::LinkButton::builder()
                .label(scoped::scope_name(scope))
                .uri("")
                .tooltip_text("Show it above")
                .build();
            let weak = Weak::clone(&self.window);
            let shown = scope.clone();
            link.connect_activate_link(move |_| {
                changed(&weak, |state| state.show_scope(&shown));
                gtk::glib::Propagation::Stop
            });
            self.links.append(&link);
        }
        self.shown.replace(others);
    }
}

/// The head of a column: its scope's name, the box that gives it its own (or
/// what the Default is for), and which it shows without its own.
///
/// Every column's head has the same rows, so the columns' controls line up.
#[derive(Debug)]
pub(super) struct ColumnHead {
    /// The scope's name.
    pub(super) name: gtk::Label,
    /// Whether it has its own.
    pub(super) own: gtk::CheckButton,
    /// What the Default is for, in the place of the box.
    pub(super) default_says: gtk::Label,
    /// Which scope's it shows without its own.
    pub(super) shows: gtk::Label,
}

impl ColumnHead {
    /// Returns the head of a column, its box labeled `own_label`, which calls
    /// `owned` with whether the scope is to have its own.
    pub(super) fn new(own_label: &str, owned: impl Fn(bool) + 'static) -> Self {
        let own = gtk::CheckButton::with_label(own_label);
        own.connect_toggled(move |own| owned(own.is_active()));
        // A line of its own height, empty or not, so the rows line up.
        let shows = widgets::dim(" ");
        Self {
            name: widgets::strong(""),
            own,
            default_says: widgets::dim(DEFAULT_SAYS),
            shows,
        }
    }

    /// Puts it in `grid`, in `column`, from the top.
    pub(super) fn place(&self, grid: &gtk::Grid, column: i32) {
        grid.attach(&self.name, column, 0, 1, 1);
        let own = row();
        own.append(&self.own);
        own.append(&self.default_says);
        grid.attach(&own, column, 1, 1, 1);
        grid.attach(&self.shows, column, 2, 1, 1);
    }

    /// Shows `scope`'s head, whose state is `state`.
    pub(super) fn show(&self, scope: &Scope, state: &ColumnState) {
        let name = scoped::scope_name(scope);
        if self.name.label() != name {
            self.name.set_label(&name);
        }
        let is_default = *scope == Scope::default();
        self.own.set_visible(!is_default);
        self.default_says.set_visible(is_default);
        let is_own = *state == ColumnState::Own;
        if self.own.is_active() != is_own {
            self.own.set_active(is_own);
        }
        let shows = match state {
            ColumnState::FallsBack(found) => format!("Shows {}.", scoped::scope_name(found)),
            ColumnState::Own => " ".to_owned(),
        };
        if self.shows.label() != shows {
            self.shows.set_label(&shows);
        }
    }
}

/// Which of the two columns.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Side {
    /// Every output's.
    Default,
    /// The selected output's.
    Output,
}

impl Side {
    /// Both, in the order shown.
    pub(super) const BOTH: [Self; 2] = [Self::Default, Self::Output];

    /// Returns the scope of the column in `state`; none for the selected
    /// output's while none is selected.
    pub(super) fn scope(self, state: &Outputs<VahtLink>) -> Option<Scope> {
        let columns = state.columns();
        match self {
            Self::Default => Some(columns.default),
            Self::Output => columns.output,
        }
    }

    /// Returns where the column is in a grid.
    pub(super) const fn column(self) -> i32 {
        match self {
            Self::Default => 0,
            Self::Output => 1,
        }
    }
}

/// Changes `window`'s state through `edit` of the scope of the column on
/// `side`, if it is still open and the column has one.
pub(super) fn changed_in(
    window: &Weak<OutputsWindow>,
    side: Side,
    edit: impl FnOnce(&mut Outputs<VahtLink>, &Scope),
) {
    changed(window, |state| {
        if let Some(scope) = side.scope(state) {
            edit(state, &scope);
        }
    });
}

/// Returns a grid of two columns side by side, each as wide as the other.
pub(super) fn columns_grid() -> gtk::Grid {
    let grid = widgets::grid();
    grid.set_column_homogeneous(true);
    grid
}
