//! The list of who shows what, on the Style and Wallpaper tabs.
//!
//! Every output's line, then each output's, all on the workspace chosen: what it
//! shows, and a button that edits that below.

use std::cell::RefCell;
use std::rc::{Rc, Weak};

use gtk::prelude::*;
use vaht_ipc::Scope;

use super::{OutputsWindow, changed};
use crate::outputs::link::VahtLink;
use crate::outputs::state::Outputs;
use crate::widgets::{self, Choice, ChoiceList, column};

/// A line of the list.
#[derive(Debug)]
pub(super) struct ScopeLine<T> {
    /// Whose it is.
    pub(super) scope: Scope,
    /// What that is called.
    pub(super) title: String,
    /// What can be chosen for it; nothing where there is no choice.
    pub(super) choices: Vec<Choice<T>>,
    /// What is.
    pub(super) chosen: T,
    /// What else is said of it.
    pub(super) says: Option<String>,
}

/// What a person does to a line: a change of the state, for its scope.
type Act<T> = Rc<dyn Fn(&mut Outputs<VahtLink>, &Scope, T)>;

/// The list.
pub(super) struct ScopeList<T> {
    /// What holds the lines, whose grid is made anew when the scopes change.
    root: gtk::Box,
    /// The lines, as made.
    lines: RefCell<Vec<LineView<T>>>,
    /// Chooses what a scope has.
    choose: Act<T>,
    /// Edits what a scope shows.
    edit: Act<()>,
    /// What the lines' widgets are named after.
    name: &'static str,
    /// The window.
    window: Weak<OutputsWindow>,
}

/// A line's widgets.
#[derive(Debug)]
struct LineView<T> {
    /// Whose it is.
    scope: Scope,
    /// What that is called.
    title: gtk::Label,
    /// What is chosen for it.
    chosen: ChoiceList<T>,
    /// What else is said of it.
    says: gtk::Label,
}

impl<T> std::fmt::Debug for ScopeList<T> {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("ScopeList")
            .field("name", &self.name)
            .finish_non_exhaustive()
    }
}

impl<T: Clone + PartialEq + 'static> ScopeList<T> {
    /// Returns the list of `window`, whose widgets are named after `name`, and
    /// which calls `choose` and `edit` with what the person does.
    pub(super) fn new(
        window: &Weak<OutputsWindow>,
        name: &'static str,
        choose: impl Fn(&mut Outputs<VahtLink>, &Scope, T) + 'static,
        edit: impl Fn(&mut Outputs<VahtLink>, &Scope) + 'static,
    ) -> Self {
        Self {
            root: column(),
            lines: RefCell::default(),
            choose: Rc::new(choose),
            edit: Rc::new(move |state, scope, ()| edit(state, scope)),
            name,
            window: Weak::clone(window),
        }
    }

    /// Returns what holds it, to place in a window.
    pub(super) const fn widget(&self) -> &gtk::Box {
        &self.root
    }

    /// Shows `lines`.
    pub(super) fn show(&self, lines: Vec<ScopeLine<T>>) {
        let is_same = self
            .lines
            .borrow()
            .iter()
            .map(|view| &view.scope)
            .eq(lines.iter().map(|line| &line.scope));
        if !is_same {
            self.make(&lines);
        }
        for (view, line) in self.lines.borrow().iter().zip(lines) {
            view.title.set_label(&line.title);
            view.chosen.widget().set_visible(!line.choices.is_empty());
            view.chosen.show(line.choices, &line.chosen);
            widgets::show_words(&view.says, line.says.as_deref());
        }
    }

    /// Makes the widgets of `lines` anew.
    fn make(&self, lines: &[ScopeLine<T>]) {
        let mut views = Vec::new();
        widgets::rebuild(&self.root, |holder| {
            let grid = widgets::grid();
            for (at, line) in (0..).zip(lines) {
                views.push(self.make_line(&grid, at, line));
            }
            holder.append(&grid);
        });
        self.lines.replace(views);
    }

    /// Makes the widgets of `line` in row `at` of `grid`.
    fn make_line(&self, grid: &gtk::Grid, at: i32, line: &ScopeLine<T>) -> LineView<T> {
        let title = widgets::label(&line.title);
        let choose = Rc::clone(&self.choose);
        let weak = Weak::clone(&self.window);
        let scope = line.scope.clone();
        let chosen = ChoiceList::new(move |value| {
            changed(&weak, |state| choose(state, &scope, value));
        });
        widgets::labeled_by(chosen.widget(), &title);
        let name = line.scope.output.as_deref().unwrap_or("default");
        widgets::name(chosen.widget(), &format!("{}-of-{name}", self.name));
        let edit = gtk::Button::builder()
            .label("Edit")
            .tooltip_text("Edits what this shows, below")
            .build();
        widgets::named(&edit, &format!("Edit what {} shows", line.title));
        let act = Rc::clone(&self.edit);
        let weak = Weak::clone(&self.window);
        let scope = line.scope.clone();
        edit.connect_clicked(move |_| changed(&weak, |state| act(state, &scope, ())));
        let says = widgets::dim("");
        grid.attach(&title, 0, at, 1, 1);
        grid.attach(chosen.widget(), 1, at, 1, 1);
        grid.attach(&edit, 2, at, 1, 1);
        grid.attach(&says, 3, at, 1, 1);
        LineView {
            scope: line.scope.clone(),
            title,
            chosen,
            says,
        }
    }
}
