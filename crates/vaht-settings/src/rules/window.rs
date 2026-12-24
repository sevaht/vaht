//! The Window rules window in GTK: the rules in order on the left, the
//! fields of the one opened on the right, and Save and Revert along the
//! bottom.
//!
//! [`RulesWindow::show`] brings the window up to date with its [`Rules`]
//! after each change, touching only what changed, so the focus and the
//! cursor stay where they are.

use std::cell::{Cell, RefCell};
use std::rc::{Rc, Weak};

use gtk::prelude::*;
use vaht_settings_model::rules::RuleDraft;

use super::editor::Editor;
use super::link::{Command, Link as _, VahtLink};
use super::state::{Asked, Rules};
use crate::appearance::SPACING_PIXELS;
use crate::editing::bar::{self, ActionsBar};
use crate::toolkit::{Toolkit, Wakeups};
use crate::widgets::{dim, set_margins};

/// How wide the window opens, in pixels: the list beside the fields.
const WIDTH_PIXELS: i32 = 1100;

/// How tall it opens, in pixels.
const HEIGHT_PIXELS: i32 = 720;

/// How wide the list of rules opens, in pixels.
const LIST_WIDTH_PIXELS: i32 = 340;

/// The Window rules window.
#[derive(Debug)]
pub struct RulesWindow {
    /// What it holds and decides.
    rules: RefCell<Rules<VahtLink>>,
    /// Whether it is being brought up to date, when the fields' own signals
    /// are not the user's doing.
    is_showing: Cell<bool>,
    /// The window.
    window: gtk::Window,
    /// What vaht could not use of its configuration files.
    problems: gtk::Box,
    /// What the problems say, as shown.
    shown_problems: RefCell<Vec<String>>,
    /// The rules.
    list: gtk::ListBox,
    /// What the list shows.
    shown_list: RefCell<ListShown>,
    /// Whether the list has been shown with rules in it, when the first takes
    /// the focus.
    is_list_shown: Cell<bool>,
    /// Asks whether to remove every rule.
    remove_every: gtk::Button,
    /// Where the fields of the rule being edited go.
    fields: gtk::Box,
    /// Says there is none.
    nothing_edited: gtk::Label,
    /// The fields, while a rule is edited.
    editor: RefCell<Option<Editor>>,
    /// The buttons of the rule being edited.
    buttons: EditorButtons,
    /// Save, Revert and the status.
    bar: ActionsBar,
}

/// What the list of rules shows.
#[derive(Debug, Default, PartialEq, Eq)]
struct ListShown {
    /// Each rule in a line.
    summaries: Vec<String>,
    /// Where the rule being edited is, if it is one of vaht's.
    editing_at: Option<usize>,
}

/// The buttons under the fields, with why the rule was not applied.
#[derive(Debug)]
struct EditorButtons {
    /// What holds them.
    root: gtk::Box,
    /// The buttons a rule of vaht's has and a new one does not.
    only_for_kept: Vec<gtk::Button>,
    /// Moves the rule up.
    up: gtk::Button,
    /// Moves it down.
    down: gtk::Button,
    /// Why the fields make no rule, or vaht refused it.
    problem: gtk::Label,
}

impl RulesWindow {
    /// Opens the window on the vaht this runs under, and runs until it is
    /// closed.
    ///
    /// # Errors
    ///
    /// Returns why GTK cannot start, or vaht cannot be reached.
    pub fn run() -> anyhow::Result<()> {
        let toolkit = Toolkit::start("vaht-rules")?;
        let wakeups = Wakeups::new();
        let link = VahtLink::connect(wakeups.waker())
            .map_err(|error| anyhow::anyhow!("vaht cannot be reached: {error}"))?;
        link.send(Command::Reload);
        let window = Self::new(Rules::new(link));
        let weak = Rc::downgrade(&window);
        wakeups.follow(move || {
            if let Some(window) = weak.upgrade() {
                window.change(|rules| {
                    rules.take_updates();
                });
            }
        });
        toolkit.run(&window.window);
        Ok(())
    }

    /// Returns the window, holding `rules`.
    fn new(rules: Rules<VahtLink>) -> Rc<Self> {
        let window = gtk::Window::builder()
            .title("vaht Window rules")
            .default_width(WIDTH_PIXELS)
            .default_height(HEIGHT_PIXELS)
            .build();
        let list = gtk::ListBox::builder()
            .selection_mode(gtk::SelectionMode::Single)
            .build();
        list.update_property(&[gtk::accessible::Property::Label("Rules")]);
        list.set_placeholder(Some(&dim("There are no rules.")));
        let fields = gtk::Box::new(gtk::Orientation::Vertical, SPACING_PIXELS);
        // Room for the scroll bar, which is drawn over the fields.
        fields.set_margin_end(SPACING_PIXELS * 2);
        let nothing_edited = dim("Pick a rule to change it, or add one.");
        fields.append(&nothing_edited);
        let this = Rc::new_cyclic(|weak: &Weak<Self>| {
            let saving = Weak::clone(weak);
            let reverting = Weak::clone(weak);
            Self {
                rules: RefCell::new(rules),
                is_showing: Cell::new(false),
                window,
                problems: gtk::Box::new(gtk::Orientation::Vertical, SPACING_PIXELS),
                shown_problems: RefCell::default(),
                list,
                shown_list: RefCell::default(),
                is_list_shown: Cell::new(false),
                remove_every: gtk::Button::builder()
                    .label("Remove every rule…")
                    .sensitive(false)
                    .build(),
                fields,
                nothing_edited,
                editor: RefCell::default(),
                buttons: EditorButtons::new(weak),
                bar: ActionsBar::new(
                    "rules.toml",
                    move || changed(&saving, Rules::save),
                    move || changed(&reverting, Rules::revert),
                ),
            }
        });
        this.lay_out();
        this.connect();
        this
    }

    /// Puts the parts in the window.
    fn lay_out(self: &Rc<Self>) {
        let root = gtk::Box::new(gtk::Orientation::Vertical, SPACING_PIXELS);
        set_margins(&root);
        let about = gtk::Box::new(gtk::Orientation::Horizontal, SPACING_PIXELS);
        about.append(
            &gtk::Label::builder()
                .label(
                    "Rules apply as a window opens; a later one overrides an earlier one, key \
                     by key.",
                )
                .wrap(true)
                .xalign(0.0)
                .build(),
        );
        let apply_to_open = gtk::Button::with_label("Apply to open windows");
        let weak = self.weak();
        apply_to_open.connect_clicked(move |_| changed(&weak, Rules::apply_to_open));
        about.append(&apply_to_open);
        root.append(&about);
        root.append(&self.problems);

        let rules = gtk::Box::new(gtk::Orientation::Vertical, SPACING_PIXELS);
        rules.append(
            &gtk::ScrolledWindow::builder()
                .child(&self.list)
                .vexpand(true)
                .hscrollbar_policy(gtk::PolicyType::Never)
                .build(),
        );
        let add = gtk::Button::with_label("Add rule");
        let weak = self.weak();
        add.connect_clicked(move |_| changed(&weak, Rules::add));
        rules.append(&add);
        rules.append(&gtk::Separator::new(gtk::Orientation::Horizontal));
        rules.append(&self.remove_every);

        let editing = gtk::Box::new(gtk::Orientation::Vertical, SPACING_PIXELS);
        editing.set_margin_start(SPACING_PIXELS * 2);
        editing.append(
            &gtk::ScrolledWindow::builder()
                .child(&self.fields)
                .vexpand(true)
                .hexpand(true)
                .build(),
        );
        editing.append(&self.buttons.root);

        let panes = gtk::Paned::builder()
            .orientation(gtk::Orientation::Horizontal)
            .start_child(&rules)
            .end_child(&editing)
            .position(LIST_WIDTH_PIXELS)
            .shrink_start_child(false)
            .resize_start_child(false)
            .vexpand(true)
            .build();
        root.append(&panes);
        root.append(&gtk::Separator::new(gtk::Orientation::Horizontal));
        root.append(self.bar.widget());
        self.window.set_child(Some(&root));
    }

    /// Has the parts do what they say, and the window's keys.
    fn connect(self: &Rc<Self>) {
        let weak = self.weak();
        self.list.connect_row_activated(move |_, row| {
            if let Ok(at) = usize::try_from(row.index()) {
                changed(&weak, |rules| rules.open(at));
            }
        });
        let weak = self.weak();
        self.remove_every.connect_clicked(move |_| {
            if let Some(this) = weak.upgrade() {
                this.ask_to_restore();
            }
        });
        bar::close_on_shortcut(&self.window);
        let weak = self.weak();
        bar::on_shortcut(&self.window, "<Control>s", move || {
            changed(&weak, |rules| {
                if rules.is_changed() {
                    rules.save();
                }
            });
        });
        for (shortcut, asked) in [
            ("<Alt>Up", Asked::Up),
            ("<Alt>Down", Asked::Down),
            ("Escape", Asked::Cancel),
        ] {
            let weak = self.weak();
            bar::on_shortcut(&self.window, shortcut, move || {
                changed(&weak, |rules| rules.act(asked));
            });
        }
    }

    /// Returns a handle on the window that does not keep it open.
    fn weak(self: &Rc<Self>) -> Weak<Self> {
        Rc::downgrade(self)
    }

    /// Asks whether to remove every rule, and does if so.
    fn ask_to_restore(self: &Rc<Self>) {
        let weak = self.weak();
        bar::confirm_restore(
            &self.window,
            "Remove every rule?",
            "vaht has no rules of its own. Revert brings yours back until you save.",
            move || changed(&weak, Rules::restore),
        );
    }

    /// Changes the state through `edit`, then shows it.
    ///
    /// It does nothing while the window is being brought up to date: what
    /// the fields signal then is the window's own doing.
    pub(super) fn change(self: &Rc<Self>, edit: impl FnOnce(&mut Rules<VahtLink>)) {
        if self.is_showing.get() {
            return;
        }
        edit(&mut self.rules.borrow_mut());
        self.show();
    }

    /// Changes the rule being edited through `edit`, as typing does, which
    /// the window shows already.
    pub(super) fn edit_draft(&self, edit: impl FnOnce(&mut RuleDraft)) {
        if self.is_showing.get() {
            return;
        }
        if let Some(draft) = self.rules.borrow_mut().draft_mut() {
            edit(draft);
        }
    }

    /// Brings the window up to date with the state, and keeps the focus
    /// near where it was if the widget that had it is taken away.
    fn show(self: &Rc<Self>) {
        let mark = crate::widgets::mark_focus(&self.window);
        self.show_parts();
        crate::widgets::keep_focus(&self.window, &mark);
    }

    /// Brings each part of the window up to date with the state.
    fn show_parts(self: &Rc<Self>) {
        self.is_showing.set(true);
        let rules = self.rules.borrow();
        self.bar.show(rules.status(), rules.is_changed());
        self.show_problems(rules.problems());
        self.show_list(&rules);
        self.remove_every.set_sensitive(rules.model().count() > 0);
        let had_focus = crate::widgets::has_focus_within(&self.fields);
        let is_new = self.show_editor(&rules);
        drop(rules);
        self.is_showing.set(false);
        if is_new && let Some(editor) = &*self.editor.borrow() {
            editor.focus();
        } else if had_focus && self.editor.borrow().is_none() {
            // The fields closed with the focus: the list has it, where GTK
            // would give it to a widget of its own choosing (upstream.md,
            // issue 22).
            let row = self.list.selected_row().or_else(|| self.row(0));
            if let Some(row) = row {
                row.grab_focus();
            }
        }
    }

    /// Shows `problems`, if they are not shown already.
    fn show_problems(&self, problems: &[String]) {
        if *self.shown_problems.borrow() == problems {
            return;
        }
        while let Some(child) = self.problems.first_child() {
            self.problems.remove(&child);
        }
        for problem in problems {
            let label = gtk::Label::builder()
                .label(problem.as_str())
                .wrap(true)
                .xalign(0.0)
                .build();
            label.add_css_class("error");
            self.problems.append(&label);
        }
        problems.clone_into(&mut self.shown_problems.borrow_mut());
    }

    /// Shows the rules, and which is edited, if that changed.
    fn show_list(&self, rules: &Rules<VahtLink>) {
        let summaries = rules.model().summaries();
        let editing_at = rules.editing_at();
        let mut shown = self.shown_list.borrow_mut();
        if shown.summaries != summaries {
            let had_focus = self.list.focus_child().is_some();
            self.list.remove_all();
            for (at, summary) in summaries.iter().enumerate() {
                let label = gtk::Label::builder()
                    .label(format!("{}. {summary}", at + 1))
                    .wrap(true)
                    .xalign(0.0)
                    .build();
                self.list.append(&label);
            }
            self.select(editing_at);
            // The window opens on the rules, for the arrows and Enter.
            let is_first = !summaries.is_empty() && !self.is_list_shown.replace(true);
            if had_focus || is_first {
                let row = editing_at
                    .and_then(|at| self.row(at))
                    .or_else(|| self.row(0));
                if let Some(row) = row {
                    row.grab_focus();
                }
            }
            tracing::debug!(count = summaries.len(), "the rules vaht says are shown");
        } else if shown.editing_at != editing_at {
            self.select(editing_at);
        }
        *shown = ListShown {
            summaries,
            editing_at,
        };
    }

    /// Returns the row of the rule at `at`.
    fn row(&self, at: usize) -> Option<gtk::ListBoxRow> {
        self.list.row_at_index(i32::try_from(at).ok()?)
    }

    /// Marks the rule at `at` as the one edited, or none.
    fn select(&self, at: Option<usize>) {
        match at.and_then(|at| self.row(at)) {
            Some(row) => self.list.select_row(Some(&row)),
            None => self.list.unselect_all(),
        }
    }

    /// Shows the fields of the rule being edited, made anew if it is another
    /// editing; returns whether they were.
    fn show_editor(self: &Rc<Self>, rules: &Rules<VahtLink>) -> bool {
        let editing = rules.editing();
        let mut editor = self.editor.borrow_mut();
        let is_same = editor.as_ref().map(Editor::number) == editing.map(|editing| editing.number);
        if !is_same {
            if let Some(old) = editor.take() {
                self.fields.remove(old.widget());
            }
            if let Some(editing) = editing {
                let made = Editor::new(self, editing);
                self.fields.append(made.widget());
                *editor = Some(made);
            }
        }
        self.nothing_edited.set_visible(editing.is_none());
        self.buttons.root.set_visible(editing.is_some());
        if let (Some(editor), Some(editing)) = (&*editor, editing) {
            editor.show(editing, rules.picking(), rules.windows());
            self.buttons.show(
                editing.draft.at,
                rules.model().count(),
                editing.problem.as_deref(),
            );
        }
        !is_same && editing.is_some()
    }
}

impl EditorButtons {
    /// Returns the buttons, which ask `window`'s state.
    fn new(window: &Weak<RulesWindow>) -> Self {
        let root = gtk::Box::new(gtk::Orientation::Vertical, SPACING_PIXELS);
        let row = gtk::Box::new(gtk::Orientation::Horizontal, SPACING_PIXELS);
        let button = |words: &str, asked: Asked| {
            let button = gtk::Button::with_label(words);
            let weak = Weak::clone(window);
            button.connect_clicked(move |_| changed(&weak, |rules| rules.act(asked)));
            row.append(&button);
            button
        };
        button("Apply", Asked::Apply);
        button("Cancel", Asked::Cancel);
        let duplicate = button("Duplicate", Asked::Duplicate);
        let up = button("Move up", Asked::Up);
        let down = button("Move down", Asked::Down);
        let remove = button("Remove rule", Asked::Remove);
        let problem = gtk::Label::builder()
            .wrap(true)
            .xalign(0.0)
            .visible(false)
            .build();
        problem.add_css_class("error");
        root.append(&row);
        root.append(&problem);
        root.set_visible(false);
        Self {
            root,
            only_for_kept: vec![duplicate, up.clone(), down.clone(), remove],
            up,
            down,
            problem,
        }
    }

    /// Shows the buttons of the rule at `at` of `count`, or of a new one, and
    /// `problem`.
    fn show(&self, at: Option<usize>, count: usize, problem: Option<&str>) {
        for button in &self.only_for_kept {
            button.set_visible(at.is_some());
        }
        self.up.set_sensitive(at.is_some_and(|at| at > 0));
        self.down.set_sensitive(at.is_some_and(|at| at + 1 < count));
        self.problem.set_visible(problem.is_some());
        self.problem.set_label(problem.unwrap_or_default());
    }
}

/// Changes `window`'s state through `edit`, if it is still open, and shows
/// the change.
pub(super) fn changed(window: &Weak<RulesWindow>, edit: impl FnOnce(&mut Rules<VahtLink>)) {
    if let Some(window) = window.upgrade() {
        window.change(edit);
    }
}
