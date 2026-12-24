//! The Bindings window in GTK: tabs and a search along the top, the bindings
//! of the tab on the left, the fields of the one opened on the right, and
//! Save and Revert along the bottom.
//!
//! [`BindingsWindow::show`] brings the window up to date with its
//! [`Bindings`] after each change, touching only what changed. The list is
//! made anew when vaht says something new or the tab or search changes, and
//! the field that had the focus has it again after.

use std::cell::{Cell, RefCell};
use std::rc::{Rc, Weak};

use gtk::prelude::*;
use vaht_ipc::{BindingTable, PopupShow};
use vaht_settings_model::bindings::{
    BindingDraft, CommandDraft, Group, Tab, TemplateDraft, heading, mouse_context_place,
};

use super::editor::{Editor, EditorFocus};
use super::link::{Command, Link as _, VahtLink};
use super::state::{Asked, Bindings, Renaming};
use super::templates::TemplatesWindow;
use crate::appearance::SPACING_PIXELS;
use crate::editing::bar::{self, ActionsBar};
use crate::editing::command_entry::{CommandFocus, CommandHost};
use crate::toolkit::{Toolkit, Wakeups};
use crate::widgets::{
    clear, column, dim, entry, label, labeled_by, named, position, problem, row, set_margins,
    strong,
};

/// How wide the window opens, in pixels: the list beside the fields.
const WIDTH_PIXELS: i32 = 1200;

/// How tall it opens, in pixels.
const HEIGHT_PIXELS: i32 = 720;

/// How wide the list of bindings opens, in pixels.
const LIST_WIDTH_PIXELS: i32 = 580;

/// The room between a binding's trigger and what it does, in pixels.
const COLUMN_GAP_PIXELS: i32 = SPACING_PIXELS * 4;

/// How wide the search is, in characters.
const SEARCH_CHARACTERS: i32 = 28;

/// How wide a key mode's popup title is, in characters.
const POPUP_TITLE_CHARACTERS: i32 = 18;

/// How wide the field for a key mode's name is, in characters.
const MODE_CHARACTERS: i32 = 16;

/// When a key mode's popup shows, in the order its drop-down lists them.
const POPUP_SHOWS: [Option<PopupShow>; 4] = [
    None,
    Some(PopupShow::WhileOn),
    Some(PopupShow::OnEntry),
    Some(PopupShow::Never),
];

/// Returns what the drop-down calls when a popup shows.
const fn show_name(show: Option<PopupShow>) -> &'static str {
    match show {
        None => "Automatic",
        Some(PopupShow::WhileOn) => "While the mode is on",
        Some(PopupShow::OnEntry) => "A few seconds on entry",
        Some(PopupShow::Never) => "Never",
    }
}

/// The Bindings window.
#[derive(Debug)]
pub struct BindingsWindow {
    /// What it holds and decides.
    bindings: RefCell<Bindings<VahtLink>>,
    /// Whether it is being brought up to date, when the fields' own signals
    /// are not the user's doing.
    is_showing: Cell<bool>,
    /// The window.
    window: gtk::Window,
    /// A button for each tab, in the order of [`Tab::ALL`].
    tabs: Vec<gtk::ToggleButton>,
    /// The search.
    search: gtk::Entry,
    /// What vaht could not use of its configuration files.
    problems: gtk::Box,
    /// What the problems say, as shown.
    shown_problems: RefCell<Vec<String>>,
    /// The bindings of the tab.
    list: gtk::Box,
    /// What the list was made from.
    shown_list: RefCell<Option<ListShown>>,
    /// The rows of the list, to mark the one edited.
    rows: RefCell<Vec<ShownRow>>,
    /// The list's fields that can have the focus, by what they are of, so
    /// that the one that had it has it again when the list is made anew.
    focusable: RefCell<Vec<Focusable>>,
    /// What is to have the focus once the list is made anew, over what had
    /// it.
    list_focus: RefCell<Option<Place>>,
    /// Where the fields of the binding being edited go.
    fields: gtk::Box,
    /// Says there is none.
    nothing_edited: gtk::Label,
    /// The fields, while a binding is edited.
    editor: RefCell<Option<Editor>>,
    /// What is to have the focus once the fields are made anew.
    editor_focus: Cell<Option<EditorFocus>>,
    /// The window that adds a key mode from a template, while it is open.
    templates: RefCell<Option<TemplatesWindow>>,
    /// Save, Revert and the status.
    bar: ActionsBar,
}

/// Where in the list a field that can have the focus is, which it is again
/// once the list is made anew.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Place {
    /// The row of a binding: its table and trigger.
    Row(BindingTable, String),
    /// The button that adds to a table.
    Add(BindingTable),
    /// The button that renames this key mode.
    Rename(String),
    /// The button that removes it.
    Remove(String),
    /// Its popup's title.
    PopupTitle(String),
    /// When its popup shows.
    PopupShow(String),
    /// The new name of the key mode being renamed.
    NewName,
    /// The name of a key mode to add.
    NewMode,
    /// The button that adds one from a template.
    Template,
}

/// A field of the list that can have the focus.
#[derive(Debug)]
struct Focusable {
    /// Where it is.
    place: Place,
    /// The field.
    widget: gtk::Widget,
}

/// What the list was made from.
#[derive(Debug, Clone, PartialEq, Eq)]
struct ListShown {
    /// What vaht had said.
    readings: u64,
    /// The tab.
    tab: Tab,
    /// The search.
    search: String,
    /// The key mode being renamed.
    renaming: Option<String>,
}

/// A row of the list.
#[derive(Debug)]
struct ShownRow {
    /// Its table.
    table: BindingTable,
    /// Its trigger, as written.
    trigger: String,
    /// The list it is in.
    list: gtk::ListBox,
    /// The row.
    row: gtk::ListBoxRow,
}

impl BindingsWindow {
    /// Opens the window on the vaht this runs under, and runs until it is
    /// closed.
    ///
    /// # Errors
    ///
    /// Returns why GTK cannot start, or vaht cannot be reached.
    pub fn run() -> anyhow::Result<()> {
        let toolkit = Toolkit::start("vaht-bindings")?;
        let wakeups = Wakeups::new();
        let link = VahtLink::connect(wakeups.waker())
            .map_err(|error| anyhow::anyhow!("vaht cannot be reached: {error}"))?;
        link.send(Command::Reload);
        let window = Self::new(Bindings::new(link));
        let weak = Rc::downgrade(&window);
        wakeups.follow(move || {
            if let Some(window) = weak.upgrade() {
                window.change(|bindings| {
                    bindings.take_updates();
                });
            }
        });
        toolkit.run(&window.window);
        Ok(())
    }

    /// Returns the window, holding `bindings`.
    fn new(bindings: Bindings<VahtLink>) -> Rc<Self> {
        let window = gtk::Window::builder()
            .title("vaht Bindings")
            .default_width(WIDTH_PIXELS)
            .default_height(HEIGHT_PIXELS)
            .build();
        let fields = column();
        // Room for the scroll bar, which is drawn over the fields.
        fields.set_margin_end(SPACING_PIXELS * 2);
        let nothing_edited = dim("Pick a binding to change it, or add one.");
        fields.append(&nothing_edited);
        let search = entry("", SEARCH_CHARACTERS);
        search.set_placeholder_text(Some("keys or command"));
        let list = column();
        list.set_margin_end(SPACING_PIXELS * 2);
        let this = Rc::new_cyclic(|weak: &Weak<Self>| {
            let saving = Weak::clone(weak);
            let reverting = Weak::clone(weak);
            Self {
                bindings: RefCell::new(bindings),
                is_showing: Cell::new(false),
                window,
                tabs: Tab::ALL
                    .iter()
                    .map(|tab| gtk::ToggleButton::with_label(tab.title()))
                    .collect(),
                search,
                problems: column(),
                shown_problems: RefCell::default(),
                list,
                shown_list: RefCell::default(),
                rows: RefCell::default(),
                focusable: RefCell::default(),
                list_focus: RefCell::default(),
                fields,
                nothing_edited,
                editor: RefCell::default(),
                editor_focus: Cell::new(None),
                templates: RefCell::default(),
                bar: ActionsBar::new(
                    "bindings.toml",
                    move || changed(&saving, Bindings::save),
                    move || changed(&reverting, Bindings::revert),
                ),
            }
        });
        this.lay_out();
        this.connect();
        this
    }

    /// Puts the parts in the window.
    fn lay_out(self: &Rc<Self>) {
        let root = column();
        set_margins(&root);
        let top = row();
        let tabs = row();
        tabs.set_spacing(0);
        tabs.add_css_class("linked");
        for button in &self.tabs {
            if let Some(first) = self.tabs.first()
                && first != button
            {
                button.set_group(Some(first));
            }
            tabs.append(button);
        }
        top.append(&tabs);
        top.append(&gtk::Separator::new(gtk::Orientation::Vertical));
        let search_name = label("Search:");
        labeled_by(&self.search, &search_name);
        top.append(&search_name);
        top.append(&self.search);
        root.append(&top);
        root.append(&self.problems);

        let listed = column();
        listed.append(
            &gtk::ScrolledWindow::builder()
                .child(&self.list)
                .vexpand(true)
                .hscrollbar_policy(gtk::PolicyType::Never)
                .build(),
        );
        listed.append(&gtk::Separator::new(gtk::Orientation::Horizontal));
        let restore = gtk::Button::with_label("Restore built-in bindings…");
        restore.set_halign(gtk::Align::Start);
        let window = self.window.clone();
        let weak = self.weak();
        restore.connect_clicked(move |_| {
            let weak = Weak::clone(&weak);
            bar::confirm_restore(
                &window,
                "Restore the built-in bindings?",
                "Every binding of yours is replaced. Revert brings them back until you save.",
                move || changed(&weak, Bindings::restore),
            );
        });
        listed.append(&restore);

        let panes = gtk::Paned::builder()
            .orientation(gtk::Orientation::Horizontal)
            .start_child(&listed)
            .end_child(
                &gtk::ScrolledWindow::builder()
                    .child(&self.fields)
                    .vexpand(true)
                    .hexpand(true)
                    .margin_start(SPACING_PIXELS * 2)
                    .build(),
            )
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
        for (button, tab) in self.tabs.iter().zip(Tab::ALL) {
            let weak = self.weak();
            button.connect_toggled(move |button| {
                if button.is_active() {
                    changed(&weak, |bindings| bindings.show_tab(tab));
                }
            });
        }
        let weak = self.weak();
        self.search.connect_changed(move |search| {
            let words = search.text().to_string();
            changed(&weak, |bindings| bindings.search_for(&words));
        });
        bar::close_on_shortcut(&self.window);
        let search = self.search.clone();
        bar::on_shortcut(&self.window, "<Control>f", move || {
            search.grab_focus();
        });
        let weak = self.weak();
        bar::on_shortcut(&self.window, "<Control>s", move || {
            changed(&weak, |bindings| {
                if bindings.is_changed() {
                    bindings.save();
                }
            });
        });
        let last = Tab::ALL.len() - 1;
        for (shortcut, steps) in [
            ("<Control>Tab", 1),
            ("<Control>Page_Down", 1),
            ("<Control><Shift>Tab", last),
            ("<Control><Shift>ISO_Left_Tab", last),
            ("<Control>Page_Up", last),
        ] {
            let weak = self.weak();
            bar::on_shortcut_first(&self.window, shortcut, move || {
                changed(&weak, |bindings| bindings.step_tab(steps));
            });
        }
        let weak = self.weak();
        bar::on_shortcut(&self.window, "Escape", move || {
            changed(&weak, |bindings| {
                if bindings.renaming().is_some() {
                    bindings.keep_name();
                } else {
                    bindings.act(Asked::Cancel);
                }
            });
        });
    }

    /// Returns a handle on the window that does not keep it open.
    fn weak(self: &Rc<Self>) -> Weak<Self> {
        Rc::downgrade(self)
    }

    /// Changes the state through `edit`, then shows it.
    ///
    /// It does nothing while the window is being brought up to date: what
    /// the fields signal then is the window's own doing.
    pub(super) fn change(self: &Rc<Self>, edit: impl FnOnce(&mut Bindings<VahtLink>)) {
        if self.is_showing.get() {
            return;
        }
        edit(&mut self.bindings.borrow_mut());
        self.show();
    }

    /// Changes the form of the binding's fields through `edit`, then shows
    /// them made anew, with `focus` having the focus.
    pub(super) fn reshape(
        self: &Rc<Self>,
        focus: EditorFocus,
        edit: impl FnOnce(&mut Bindings<VahtLink>),
    ) {
        if self.is_showing.get() {
            return;
        }
        self.editor_focus.set(Some(focus));
        self.change(edit);
    }

    /// Changes the binding being edited through `edit`, as typing does,
    /// which the window shows already.
    pub(super) fn edit_draft(&self, edit: impl FnOnce(&mut BindingDraft)) {
        if self.is_showing.get() {
            return;
        }
        if let Some(draft) = self.bindings.borrow_mut().draft_mut() {
            edit(draft);
        }
    }

    /// Changes the template picked through `edit`, as typing does.
    pub(super) fn edit_template(&self, edit: impl FnOnce(&mut TemplateDraft)) {
        if self.is_showing.get() {
            return;
        }
        if let Some(draft) = self.bindings.borrow_mut().template_mut() {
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
        let bindings = self.bindings.borrow();
        self.bar.show(bindings.status(), bindings.is_changed());
        self.show_problems(bindings.problems());
        self.show_tabs(&bindings);
        let was_edited = self.edited_row();
        let mut list_focus = self.show_list(&bindings);
        self.show_rows(&bindings);
        let had_focus = self.is_focus_in_editor();
        let editor_focus = self.show_editor(&bindings);
        // The fields closed with the focus: their binding's row has it. If
        // the row's trigger changed with the list, the row now selected is
        // the binding's; failing that, the list's first. GTK would otherwise
        // give it to a widget of its own choosing (upstream.md, issue 22).
        if had_focus && self.editor.borrow().is_none() {
            list_focus = list_focus
                .or_else(|| self.focusable_of(&was_edited?))
                .or_else(|| self.focusable_of(&self.edited_row()?))
                .or_else(|| self.first_focusable());
        }
        self.show_templates(&bindings);
        drop(bindings);
        self.is_showing.set(false);
        if let Some(focus) = list_focus {
            focus.grab_focus();
        }
        if let (Some(focus), Some(editor)) = (editor_focus, &*self.editor.borrow()) {
            editor.focus(focus);
        }
    }

    /// Shows `problems`, if they are not shown already.
    fn show_problems(&self, problems: &[String]) {
        if *self.shown_problems.borrow() == problems {
            return;
        }
        clear(&self.problems);
        for each in problems {
            self.problems.append(&problem(each));
        }
        problems.clone_into(&mut self.shown_problems.borrow_mut());
    }

    /// Shows which tab is shown, and what the search holds.
    fn show_tabs(&self, bindings: &Bindings<VahtLink>) {
        for (button, tab) in self.tabs.iter().zip(Tab::ALL) {
            if button.is_active() != (tab == bindings.tab()) {
                button.set_active(tab == bindings.tab());
            }
        }
        crate::widgets::set_text(&self.search, bindings.search());
    }

    /// Makes the list anew if what it shows changed; returns what is to
    /// have the focus after.
    fn show_list(self: &Rc<Self>, bindings: &Bindings<VahtLink>) -> Option<gtk::Widget> {
        let shown = ListShown {
            readings: bindings.readings(),
            tab: bindings.tab(),
            search: bindings.search().to_owned(),
            renaming: bindings.renaming().map(|renaming| renaming.from.clone()),
        };
        if self.shown_list.borrow().as_ref() == Some(&shown) || bindings.readings() == 0 {
            return None;
        }
        let tab = shown.tab;
        let before = self.shown_list.replace(Some(shown));
        if before.as_ref().is_none_or(|before| before.tab != tab) {
            tracing::debug!("the {} tab is shown", tab.title());
        }
        let is_first = before.is_none();
        let had_focus = self.focused_in_list();
        clear(&self.list);
        self.rows.borrow_mut().clear();
        self.focusable.borrow_mut().clear();
        let groups = bindings.model().groups(bindings.tab());
        let mut count = 0;
        for group in &groups {
            count += group.rows.len();
            self.list.append(&self.group(bindings, group));
        }
        if groups.is_empty() && !bindings.search().trim().is_empty() {
            self.list.append(&label("Nothing matches the search."));
        }
        if bindings.tab() == Tab::Modes && bindings.search().trim().is_empty() {
            self.list.append(&self.add_mode(!groups.is_empty()));
        }
        tracing::debug!(count, "the bindings vaht says are shown");
        let wanted = self.list_focus.take().or(had_focus);
        let first = || {
            self.focusable
                .borrow()
                .first()
                .map(|focusable| focusable.widget.clone())
        };
        match wanted {
            Some(place) => self.focusable_of(&place).or_else(first),
            // The window opens on the list, for the arrows and Enter.
            None if is_first => first(),
            None => None,
        }
    }

    /// Returns the row of the binding being edited, if it is listed.
    fn edited_row(&self) -> Option<Place> {
        self.rows
            .borrow()
            .iter()
            .find(|shown| shown.row.is_selected())
            .map(|shown| Place::Row(shown.table.clone(), shown.trigger.clone()))
    }

    /// Returns the list's field at `place`, if there is one.
    fn focusable_of(&self, place: &Place) -> Option<gtk::Widget> {
        self.focusable
            .borrow()
            .iter()
            .find(|focusable| focusable.place == *place)
            .map(|focusable| focusable.widget.clone())
    }

    /// Returns the list's first field, if it has one.
    fn first_focusable(&self) -> Option<gtk::Widget> {
        self.focusable
            .borrow()
            .first()
            .map(|focusable| focusable.widget.clone())
    }

    /// Returns whether a field of the binding being edited has the focus.
    fn is_focus_in_editor(&self) -> bool {
        self.editor
            .borrow()
            .as_ref()
            .is_some_and(|editor| crate::widgets::has_focus_within(editor.widget()))
    }

    /// Returns where the list's field with the focus is, if one has it.
    fn focused_in_list(&self) -> Option<Place> {
        let focus = RootExt::focus(&self.window)?;
        self.focusable
            .borrow()
            .iter()
            .find(|focusable| focus == focusable.widget || focus.is_ancestor(&focusable.widget))
            .map(|focusable| focusable.place.clone())
    }

    /// Notes that `widget`, at `place`, can have the focus.
    fn focusable(&self, place: Place, widget: &impl IsA<gtk::Widget>) {
        self.focusable.borrow_mut().push(Focusable {
            place,
            widget: widget.clone().upcast(),
        });
    }

    /// Returns the part of the list that shows `group`.
    fn group(self: &Rc<Self>, bindings: &Bindings<VahtLink>, group: &Group<'_>) -> gtk::Box {
        let part = column();
        part.set_margin_top(SPACING_PIXELS * 2);
        let title = heading(group.table);
        let head = row();
        let heading_label = strong(&title);
        heading_label.add_css_class("title-4");
        head.append(&heading_label);
        if let BindingTable::KeyMode(mode) = group.table {
            self.mode_buttons(&head, mode, bindings.renaming());
        }
        part.append(&head);
        if let BindingTable::KeyMode(mode) = group.table {
            part.append(&self.popup_fields(bindings, mode));
        }
        let hint = match group.table {
            BindingTable::Mouse(context) => Some(mouse_context_place(*context)),
            BindingTable::Switches => {
                Some("What a laptop's lid and a convertible's tablet mode do.")
            }
            BindingTable::Modifiers => Some(
                "What a modifier does when it is pressed and let go on its own, with no other \
                 key or mouse button between, as the Windows key opens its menu. It runs when \
                 the key is let go, and only in the default key mode.",
            ),
            BindingTable::Keys | BindingTable::KeyMode(_) => None,
        };
        if let Some(hint) = hint {
            part.append(&dim(hint));
        }
        if !group.rows.is_empty() {
            part.append(&self.rows_of(group, &title));
        }
        // Switches and modifiers are fixed lists: there are none to add.
        if !matches!(
            group.table,
            BindingTable::Switches | BindingTable::Modifiers
        ) {
            let add = gtk::Button::with_label(&format!("Add to {title}"));
            add.set_halign(gtk::Align::Start);
            let table = group.table.clone();
            let weak = self.weak();
            add.connect_clicked(move |_| changed(&weak, |bindings| bindings.add(table.clone())));
            self.focusable(Place::Add(group.table.clone()), &add);
            part.append(&add);
        }
        part
    }

    /// Returns the list of `group`'s bindings, headed `title`.
    fn rows_of(self: &Rc<Self>, group: &Group<'_>, title: &str) -> gtk::ListBox {
        let list = gtk::ListBox::builder()
            .selection_mode(gtk::SelectionMode::Single)
            .build();
        list.add_css_class("boxed-list");
        named(&list, title);
        let names = gtk::SizeGroup::new(gtk::SizeGroupMode::Horizontal);
        let mut triggers = Vec::new();
        for binding in &group.rows {
            let line = row();
            line.set_spacing(COLUMN_GAP_PIXELS);
            let name = label(binding.name);
            names.add_widget(&name);
            line.append(&name);
            let summary = label(&binding.summary);
            summary.set_wrap(true);
            summary.set_hexpand(true);
            line.append(&summary);
            list.append(&line);
            let Some(made) = list.last_child().and_downcast::<gtk::ListBoxRow>() else {
                continue;
            };
            self.focusable(
                Place::Row(group.table.clone(), binding.binding.trigger.clone()),
                &made,
            );
            self.rows.borrow_mut().push(ShownRow {
                table: group.table.clone(),
                trigger: binding.binding.trigger.clone(),
                list: list.clone(),
                row: made,
            });
            triggers.push(binding.binding.trigger.clone());
        }
        let table = group.table.clone();
        let weak = self.weak();
        list.connect_row_activated(move |_, picked| {
            let trigger = usize::try_from(picked.index())
                .ok()
                .and_then(|at| triggers.get(at));
            if let Some(trigger) = trigger {
                changed(&weak, |bindings| bindings.open(&table, trigger));
            }
        });
        list
    }

    /// Adds to `head` the buttons that rename and remove the key mode
    /// `mode`, or the field of its new name while `renaming` it.
    fn mode_buttons(self: &Rc<Self>, head: &gtk::Box, mode: &str, renaming: Option<&Renaming>) {
        if let Some(renaming) = renaming.filter(|renaming| renaming.from == mode) {
            let name = entry(&renaming.name, MODE_CHARACTERS);
            name.set_placeholder_text(Some("new name"));
            name.set_tooltip_text(Some("Commands naming the mode are not changed"));
            named(&name, &format!("New name of {mode}"));
            let weak = self.weak();
            name.connect_changed(move |name| {
                let typed = name.text().to_string();
                if let Some(window) = weak.upgrade()
                    && !window.is_showing.get()
                {
                    window.bindings.borrow_mut().type_new_name(&typed);
                }
            });
            let weak = self.weak();
            name.connect_activate(move |_| changed(&weak, Bindings::rename));
            self.focusable(Place::NewName, &name);
            head.append(&name);
            let rename = gtk::Button::with_label("Rename to this");
            let weak = self.weak();
            rename.connect_clicked(move |_| changed(&weak, Bindings::rename));
            head.append(&rename);
            let keep = gtk::Button::with_label("Keep the name");
            let weak = self.weak();
            keep.connect_clicked(move |_| changed(&weak, Bindings::keep_name));
            head.append(&keep);
            return;
        }
        let rename = gtk::Button::with_label(&format!("Rename {mode}"));
        let weak = self.weak();
        let from = mode.to_owned();
        rename.connect_clicked(move |_| {
            if let Some(window) = weak.upgrade() {
                *window.list_focus.borrow_mut() = Some(Place::NewName);
                window.change(|bindings| bindings.start_renaming(&from));
            }
        });
        self.focusable(Place::Rename(mode.to_owned()), &rename);
        head.append(&rename);
        let remove = gtk::Button::with_label(&format!("Remove {mode}"));
        let weak = self.weak();
        let removed = mode.to_owned();
        remove.connect_clicked(move |_| changed(&weak, |bindings| bindings.remove_mode(&removed)));
        self.focusable(Place::Remove(mode.to_owned()), &remove);
        head.append(&remove);
    }

    /// Returns the fields for what the popup of the key mode `mode` shows:
    /// its title, set when it is left or on Enter, and when it shows.
    fn popup_fields(self: &Rc<Self>, bindings: &Bindings<VahtLink>, mode: &str) -> gtk::Box {
        let popup = bindings.model().popup(mode);
        let line = row();
        let title_name = label("Popup title:");
        let title = entry(
            popup.title.as_deref().unwrap_or_default(),
            POPUP_TITLE_CHARACTERS,
        );
        title.set_placeholder_text(Some("from the mode's keys"));
        labeled_by(&title, &title_name);
        let set_title = {
            let weak = self.weak();
            let mode = mode.to_owned();
            move |title: &gtk::Entry| {
                let typed = title.text().to_string();
                changed(&weak, |bindings| bindings.set_popup_title(&mode, &typed));
            }
        };
        let on_leave = set_title.clone();
        title.connect_activate(set_title);
        let left = gtk::EventControllerFocus::new();
        let field = title.clone();
        left.connect_leave(move |_| on_leave(&field));
        title.add_controller(left);
        self.focusable(Place::PopupTitle(mode.to_owned()), &title);
        line.append(&title_name);
        line.append(&title);
        let show_label = label("Show popup:");
        let shows: Vec<&str> = POPUP_SHOWS.iter().map(|show| show_name(*show)).collect();
        let show = gtk::DropDown::from_strings(&shows);
        show.set_selected(position(
            POPUP_SHOWS.iter().position(|each| *each == popup.show),
        ));
        labeled_by(&show, &show_label);
        let weak = self.weak();
        let shown_mode = mode.to_owned();
        show.connect_selected_notify(move |show| {
            let chosen = crate::widgets::index(show.selected()).and_then(|at| POPUP_SHOWS.get(at));
            if let Some(chosen) = chosen {
                let chosen = *chosen;
                changed(&weak, |bindings| {
                    bindings.set_popup_show(&shown_mode, chosen);
                });
            }
        });
        self.focusable(Place::PopupShow(mode.to_owned()), &show);
        line.append(&show_label);
        line.append(&show);
        line
    }

    /// Returns the fields that add a key mode, by name or from a template;
    /// under a line if they are `is_under_modes`.
    fn add_mode(self: &Rc<Self>, is_under_modes: bool) -> gtk::Box {
        let part = column();
        if is_under_modes {
            part.set_margin_top(SPACING_PIXELS * 2);
            part.append(&gtk::Separator::new(gtk::Orientation::Horizontal));
        }
        part.append(&dim(
            "The command `key-mode <name>` makes a mode's keys the only ones, until Escape.",
        ));
        let line = row();
        let name_label = label("New key mode:");
        let name = entry("", MODE_CHARACTERS);
        name.set_placeholder_text(Some("name"));
        labeled_by(&name, &name_label);
        let add = gtk::Button::builder()
            .label("Add key mode")
            .sensitive(false)
            .build();
        let weak = self.weak();
        let adding = add.clone();
        name.connect_changed(move |name| {
            if let Some(window) = weak.upgrade() {
                let can_add = window.bindings.borrow().can_add_mode(&name.text());
                adding.set_sensitive(can_add);
            }
        });
        let add_typed = {
            let weak = self.weak();
            let name = name.clone();
            move || {
                let typed = name.text().to_string();
                if let Some(window) = weak.upgrade() {
                    *window.list_focus.borrow_mut() = Some(Place::NewMode);
                    window.change(|bindings| {
                        bindings.add_mode(&typed);
                    });
                }
            }
        };
        let on_enter = add_typed.clone();
        name.connect_activate(move |_| on_enter());
        add.connect_clicked(move |_| add_typed());
        self.focusable(Place::NewMode, &name);
        line.append(&name_label);
        line.append(&name);
        line.append(&add);
        line.append(&gtk::Separator::new(gtk::Orientation::Vertical));
        let template = gtk::Button::with_label("Add from a template…");
        let weak = self.weak();
        template.connect_clicked(move |_| changed(&weak, Bindings::open_templates));
        self.focusable(Place::Template, &template);
        line.append(&template);
        part.append(&line);
        part
    }

    /// Marks the row of the binding being edited, and no other.
    fn show_rows(&self, bindings: &Bindings<VahtLink>) {
        let edited = bindings
            .editing()
            .and_then(|editing| Some((&editing.draft.table, editing.draft.original.as_ref()?)));
        for shown in &*self.rows.borrow() {
            let is_edited = edited
                .is_some_and(|(table, trigger)| *table == shown.table && *trigger == shown.trigger);
            let is_selected = shown.row.is_selected();
            if is_edited && !is_selected {
                shown.list.select_row(Some(&shown.row));
            } else if !is_edited && is_selected {
                shown.list.unselect_row(&shown.row);
            }
        }
    }

    /// Shows the fields of the binding being edited, made anew if it is
    /// another editing or its form changed; returns what is to have the
    /// focus once they are.
    fn show_editor(self: &Rc<Self>, bindings: &Bindings<VahtLink>) -> Option<EditorFocus> {
        let editing = bindings.editing();
        let mut editor = self.editor.borrow_mut();
        let is_same = match (&*editor, editing) {
            (Some(editor), Some(editing)) => editor.is_of(editing),
            (None, None) => true,
            (Some(_), None) | (None, Some(_)) => false,
        };
        let reshaped = self.editor_focus.take();
        let mut focus = None;
        if !is_same {
            let is_another = match (&*editor, editing) {
                (Some(_), Some(_)) => reshaped.is_none(),
                (None, Some(_)) => true,
                (Some(_) | None, None) => false,
            };
            if let Some(old) = editor.take() {
                self.fields.remove(old.widget());
            }
            if let Some(editing) = editing {
                let made = Editor::new(&self.weak(), editing);
                self.fields.append(made.widget());
                *editor = Some(made);
                focus = if is_another {
                    Some(EditorFocus::First)
                } else {
                    reshaped
                };
            }
        }
        self.nothing_edited.set_visible(editing.is_none());
        if let (Some(editor), Some(editing)) = (&*editor, editing) {
            editor.show(editing);
        }
        focus
    }

    /// Opens or closes the window of templates as the state says, and shows
    /// what it holds.
    fn show_templates(self: &Rc<Self>, bindings: &Bindings<VahtLink>) {
        let state = bindings.templates();
        let mut templates = self.templates.borrow_mut();
        if !state.is_open {
            if let Some(open) = templates.take() {
                open.close();
            }
            return;
        }
        let weak = self.weak();
        templates
            .get_or_insert_with(|| TemplatesWindow::open(&weak, &self.window))
            .show(&weak, state);
    }
}

impl CommandHost for BindingsWindow {
    fn edit_command(self: Rc<Self>, edit: &mut dyn FnMut(&mut CommandDraft)) {
        self.edit_draft(|draft| edit(&mut draft.command));
    }

    fn reshape_command(
        self: Rc<Self>,
        edit: &mut dyn FnMut(&mut CommandDraft),
        focus: CommandFocus,
    ) {
        self.reshape(EditorFocus::Command(focus), |bindings| {
            bindings.reshape(|draft| edit(&mut draft.command));
        });
    }

    fn complete(self: Rc<Self>, line: &str) {
        self.change(|bindings| bindings.complete(line));
    }

    fn enter(self: Rc<Self>) {
        self.change(|bindings| bindings.act(Asked::Apply));
    }
}

/// Changes `window`'s state through `edit`, if it is still open, and shows
/// the change.
pub(super) fn changed(window: &Weak<BindingsWindow>, edit: impl FnOnce(&mut Bindings<VahtLink>)) {
    if let Some(window) = window.upgrade() {
        window.change(edit);
    }
}

/// Changes the binding being edited in `window` through `edit`, as typing
/// does, if it is still open.
pub(super) fn edited(window: &Weak<BindingsWindow>, edit: impl FnOnce(&mut BindingDraft)) {
    if let Some(window) = window.upgrade() {
        window.edit_draft(edit);
    }
}
