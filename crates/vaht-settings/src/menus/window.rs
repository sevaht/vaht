//! The Menus window in GTK: the menus on the left, the fields of the one
//! opened (or the import of a Fluxbox menu file) on the right, and Save and
//! Revert along the bottom.
//!
//! [`MenusWindow::show`] brings the window up to date with its [`Menus`]
//! after each change, touching only what changed, so the focus and the
//! cursor stay where they are.

use std::cell::{Cell, RefCell};
use std::rc::{Rc, Weak};

use gtk::prelude::*;
use vaht_settings_model::bindings::CommandDraft;
use vaht_settings_model::menus::{ItemDraft, MenuDraft};

use super::editor::{Editor, EditorButtons, EditorFocus};
use super::import::ImportPage;
use super::item::ItemFocus;
use super::link::{Command, Link as _, VahtLink};
use super::state::{Asked, Menus, OfItem, Reopening, row_words};
use crate::appearance::SPACING_PIXELS;
use crate::editing::Question;
use crate::editing::bar::{self, ActionsBar};
use crate::editing::command_entry::{CommandFocus, CommandHost};
use crate::toolkit::{Toolkit, Wakeups};
use crate::widgets::{column, dim, has_focus_within, label, problem, set_margins};

/// How wide the window opens, in pixels: the list beside the fields.
const WIDTH_PIXELS: i32 = 1100;

/// How tall it opens, in pixels.
const HEIGHT_PIXELS: i32 = 760;

/// How wide the list of menus opens, in pixels.
const LIST_WIDTH_PIXELS: i32 = 260;

/// A menu as the list shows it.
#[derive(Debug, Clone, PartialEq, Eq)]
struct ListedMenu {
    /// Its name.
    name: String,
    /// What its row says.
    words: String,
}

/// The Menus window.
#[derive(Debug)]
pub struct MenusWindow {
    /// What it holds and decides.
    menus: RefCell<Menus<VahtLink>>,
    /// Whether it is being brought up to date, when the fields' own signals
    /// are not the user's doing.
    is_showing: Cell<bool>,
    /// The window.
    window: gtk::Window,
    /// What vaht could not use of its configuration files.
    problems: gtk::Box,
    /// What the problems say, as shown.
    shown_problems: RefCell<Vec<String>>,
    /// The menus.
    list: gtk::ListBox,
    /// What the list shows.
    shown_list: RefCell<Vec<ListedMenu>>,
    /// Asks whether to put back every built-in menu.
    restore: gtk::Button,
    /// Where the fields of the menu being edited, or the import, go.
    fields: gtk::Box,
    /// Says there is neither.
    nothing_edited: gtk::Label,
    /// The fields, while a menu is edited.
    editor: RefCell<Option<Editor>>,
    /// What is to have the focus once the fields are shown.
    editor_focus: Cell<Option<EditorFocus>>,
    /// The import, while a menu file is imported.
    import: RefCell<Option<ImportPage>>,
    /// The buttons of the menu being edited.
    buttons: EditorButtons,
    /// The action a question is open about, giving it another menu.
    asking: RefCell<Option<Reopening>>,
    /// Save, Revert and the status.
    bar: ActionsBar,
}

impl MenusWindow {
    /// Opens the window on the vaht this runs under, and runs until it is
    /// closed.
    ///
    /// # Errors
    ///
    /// Returns why GTK cannot start, or vaht cannot be reached.
    pub fn run() -> anyhow::Result<()> {
        let toolkit = Toolkit::start("vaht-menus")?;
        let wakeups = Wakeups::new();
        let link = VahtLink::connect(wakeups.waker())
            .map_err(|error| anyhow::anyhow!("vaht cannot be reached: {error}"))?;
        link.send(Command::Reload);
        let window = Self::new(Menus::new(link));
        let weak = Rc::downgrade(&window);
        wakeups.follow(move || {
            if let Some(window) = weak.upgrade() {
                window.change(|menus| {
                    menus.take_updates();
                });
            }
        });
        toolkit.run(&window.window);
        Ok(())
    }

    /// Returns the window, holding `menus`.
    fn new(menus: Menus<VahtLink>) -> Rc<Self> {
        let window = gtk::Window::builder()
            .title("vaht Menus")
            .default_width(WIDTH_PIXELS)
            .default_height(HEIGHT_PIXELS)
            .build();
        let list = gtk::ListBox::builder()
            .selection_mode(gtk::SelectionMode::Single)
            .build();
        crate::widgets::named(&list, "Menus");
        let fields = column();
        // Room for the scroll bar, which is drawn over the fields.
        fields.set_margin_end(SPACING_PIXELS * 2);
        let nothing_edited = dim("Pick a menu to change it, or add one.");
        fields.append(&nothing_edited);
        let this = Rc::new_cyclic(|weak: &Weak<Self>| {
            let saving = Weak::clone(weak);
            let reverting = Weak::clone(weak);
            Self {
                menus: RefCell::new(menus),
                is_showing: Cell::new(false),
                window,
                problems: column(),
                shown_problems: RefCell::default(),
                list,
                shown_list: RefCell::default(),
                restore: gtk::Button::builder()
                    .label("Put back every built-in menu…")
                    .sensitive(false)
                    .build(),
                fields,
                nothing_edited,
                editor: RefCell::default(),
                editor_focus: Cell::new(None),
                import: RefCell::default(),
                buttons: EditorButtons::new(weak),
                asking: RefCell::default(),
                bar: ActionsBar::new(
                    "menus.toml",
                    move || changed(&saving, Menus::save),
                    move || changed(&reverting, Menus::revert),
                ),
            }
        });
        this.lay_out();
        this.connect();
        this
    }

    /// Returns the GTK window, for the dialogs it has.
    pub(super) const fn gtk_window(&self) -> &gtk::Window {
        &self.window
    }

    /// Puts the parts in the window.
    fn lay_out(self: &Rc<Self>) {
        let root = column();
        set_margins(&root);
        let about = label(
            "A menu you change is written to menus.toml, and then replaces vaht's own menu of \
             that name. The root menu is the one the desktop opens, the window menu a window's \
             titlebar, and the workspace menu the taskbar's workspace name.",
        );
        about.set_wrap(true);
        root.append(&about);
        root.append(&self.problems);

        let menus = column();
        menus.append(
            &gtk::ScrolledWindow::builder()
                .child(&self.list)
                .vexpand(true)
                .hscrollbar_policy(gtk::PolicyType::Never)
                .build(),
        );
        let add = gtk::Button::with_label("Add menu");
        let weak = self.weak();
        add.connect_clicked(move |_| changed(&weak, Menus::add_menu));
        menus.append(&add);
        let import = gtk::Button::with_label("Import from Fluxbox…");
        let weak = self.weak();
        import.connect_clicked(move |_| changed(&weak, Menus::start_import));
        menus.append(&import);
        menus.append(&gtk::Separator::new(gtk::Orientation::Horizontal));
        menus.append(&self.restore);

        let editing = column();
        editing.set_margin_start(SPACING_PIXELS * 2);
        editing.append(
            &gtk::ScrolledWindow::builder()
                .child(&self.fields)
                .vexpand(true)
                .hexpand(true)
                .hscrollbar_policy(gtk::PolicyType::Never)
                .build(),
        );
        editing.append(self.buttons.widget());

        let panes = gtk::Paned::builder()
            .orientation(gtk::Orientation::Horizontal)
            .start_child(&menus)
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
        self.list.connect_row_activated(move |_, picked| {
            let Some(window) = weak.upgrade() else {
                return;
            };
            let name = usize::try_from(picked.index())
                .ok()
                .and_then(|at| Some(window.shown_list.borrow().get(at)?.name.clone()));
            if let Some(name) = name {
                window.change(|menus| menus.open(&name));
            }
        });
        let weak = self.weak();
        self.restore.connect_clicked(move |_| {
            let weak = Weak::clone(&weak);
            let Some(window) = weak.upgrade() else {
                return;
            };
            bar::confirm_restore(
                &window.window,
                "Put back every built-in menu?",
                "Every menu in menus.toml is taken away, and vaht's own menus are the ones in \
                 use. Revert brings yours back until you save.",
                move || changed(&weak, Menus::restore),
            );
        });
        bar::close_on_shortcut(&self.window);
        let weak = self.weak();
        bar::on_shortcut(&self.window, "<Control>s", move || {
            changed(&weak, |menus| {
                if menus.is_changed() {
                    menus.save();
                }
            });
        });
        for (shortcut, what) in [("<Alt>Up", OfItem::Up), ("<Alt>Down", OfItem::Down)] {
            let weak = self.weak();
            bar::on_shortcut(&self.window, shortcut, move || {
                changed(&weak, |menus| menus.act_on_picked(what));
            });
        }
        let weak = self.weak();
        bar::on_shortcut(&self.window, "Escape", move || {
            changed(&weak, Menus::leave);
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
    pub(super) fn change(self: &Rc<Self>, edit: impl FnOnce(&mut Menus<VahtLink>)) {
        if self.is_showing.get() {
            return;
        }
        edit(&mut self.menus.borrow_mut());
        self.show();
    }

    /// Changes the state through `edit`, then shows it, with `focus` having
    /// the focus.
    pub(super) fn reshape(
        self: &Rc<Self>,
        focus: EditorFocus,
        edit: impl FnOnce(&mut Menus<VahtLink>),
    ) {
        if self.is_showing.get() {
            return;
        }
        self.editor_focus.set(Some(focus));
        self.change(edit);
    }

    /// Changes the menu being edited through `edit`, as typing does.
    ///
    /// The list of items says what an item is, so it is shown again.
    pub(super) fn edit_draft(self: &Rc<Self>, edit: impl FnOnce(&mut MenuDraft)) {
        self.change(|menus| {
            if let Some(draft) = menus.draft_mut() {
                edit(draft);
            }
        });
    }

    /// Changes the item picked through `edit`, as typing does.
    pub(super) fn edit_item(self: &Rc<Self>, edit: impl FnOnce(&mut ItemDraft)) {
        self.change(|menus| {
            if let Some(item) = menus.item_mut() {
                edit(item);
            }
        });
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
        let menus = self.menus.borrow();
        self.bar.show(menus.status(), menus.is_changed());
        self.show_problems(menus.problems());
        let had_focus = has_focus_within(&self.fields) || has_focus_within(self.buttons.widget());
        let edited = menus
            .editing()
            .and_then(|editing| editing.draft.original.clone());
        self.show_list(&menus);
        self.restore.set_sensitive(menus.has_own());
        let mut focus = self.show_editor(&menus);
        let import_focus = self.show_import(&menus);
        self.buttons.show(menus.editing());
        self.nothing_edited
            .set_visible(menus.editing().is_none() && menus.importing().is_none());
        let to_ask = menus.reopening().cloned();
        drop(menus);
        self.is_showing.set(false);
        let is_closed = self.editor.borrow().is_none() && self.import.borrow().is_none();
        if had_focus && is_closed {
            // The fields closed with the focus: their menu's row has it, or
            // GTK would leave it on the fields taken away (upstream.md, issue
            // 22).
            self.focus_row(edited.as_deref());
        }
        if let (Some(wanted), Some(editor)) = (focus.take(), &*self.editor.borrow()) {
            editor.focus(wanted);
        }
        if import_focus && let Some(import) = &*self.import.borrow() {
            import.focus();
        }
        if let Some(reopening) = to_ask {
            self.ask_to_reopen(reopening);
        }
    }

    /// Shows `problems`, if they are not shown already.
    fn show_problems(&self, problems: &[String]) {
        if *self.shown_problems.borrow() == problems {
            return;
        }
        crate::widgets::clear(&self.problems);
        for each in problems {
            self.problems.append(&problem(each));
        }
        problems.clone_into(&mut self.shown_problems.borrow_mut());
    }

    /// Shows the menus, made anew if what they say changed, and which is
    /// edited.
    fn show_list(&self, menus: &Menus<VahtLink>) {
        let shown: Vec<ListedMenu> = menus
            .model()
            .rows()
            .iter()
            .map(|row| ListedMenu {
                name: row.name.clone(),
                words: row_words(row),
            })
            .collect();
        let edited = menus
            .editing()
            .and_then(|editing| editing.draft.original.as_deref());
        if *self.shown_list.borrow() != shown && menus.readings() > 0 {
            let had_focus = has_focus_within(&self.list);
            let focused = self.focused_row();
            let is_first = self.shown_list.borrow().is_empty();
            self.list.remove_all();
            for listed in &shown {
                let words = label(&listed.words);
                words.set_wrap(true);
                self.list.append(&words);
            }
            tracing::debug!(count = shown.len(), "the menus vaht says are shown");
            self.shown_list.replace(shown);
            // The window opens on the menus, for the arrows and Enter.
            if had_focus || is_first {
                self.focus_row(focused.as_deref().or(edited));
            }
        }
        let row = edited.and_then(|name| self.row_of(name));
        if self.list.selected_row() != row {
            match row {
                Some(row) => self.list.select_row(Some(&row)),
                None => self.list.unselect_all(),
            }
        }
    }

    /// Returns the name of the menu whose row has the focus, if one has.
    fn focused_row(&self) -> Option<String> {
        let focus = RootExt::focus(&self.window)?;
        let row = focus
            .ancestor(gtk::ListBoxRow::static_type())
            .and_downcast::<gtk::ListBoxRow>()?;
        let at = usize::try_from(row.index()).ok()?;
        Some(self.shown_list.borrow().get(at)?.name.clone())
    }

    /// Returns the row of the menu `name`, if it is listed.
    fn row_of(&self, name: &str) -> Option<gtk::ListBoxRow> {
        let at = self
            .shown_list
            .borrow()
            .iter()
            .position(|listed| listed.name == name)?;
        self.list.row_at_index(i32::try_from(at).ok()?)
    }

    /// Gives the row of the menu `name` the focus, or the first if it is not
    /// listed.
    fn focus_row(&self, name: Option<&str>) {
        let row = name
            .and_then(|name| self.row_of(name))
            .or_else(|| self.list.row_at_index(0));
        if let Some(row) = row {
            row.grab_focus();
        }
    }

    /// Shows the fields of the menu being edited, made anew if it is another
    /// editing; returns what is to have the focus once they are.
    fn show_editor(self: &Rc<Self>, menus: &Menus<VahtLink>) -> Option<EditorFocus> {
        let editing = menus.editing();
        let mut editor = self.editor.borrow_mut();
        let is_same = editor.as_ref().map(Editor::number) == editing.map(|editing| editing.number);
        let wanted = self.editor_focus.take();
        let mut focus = wanted;
        if !is_same {
            if let Some(old) = editor.take() {
                self.fields.remove(old.widget());
            }
            if let Some(editing) = editing {
                let made = Editor::new(&self.weak(), editing);
                self.fields.append(made.widget());
                *editor = Some(made);
                focus = Some(wanted.unwrap_or(EditorFocus::First));
                let name = editing.draft.original.as_deref().unwrap_or("new");
                crate::widgets::say_when_drawn(&self.window, format!("the menu {name} is shown"));
            }
        }
        if let Some(editor) = &*editor {
            editor.show(menus);
        }
        focus
    }

    /// Shows the import, made anew if it is another; returns whether its
    /// first field is to have the focus.
    fn show_import(self: &Rc<Self>, menus: &Menus<VahtLink>) -> bool {
        let importing = menus.importing();
        let mut import = self.import.borrow_mut();
        let is_same =
            import.as_ref().map(ImportPage::number) == importing.map(|importing| importing.number);
        if !is_same {
            if let Some(old) = import.take() {
                self.fields.remove(old.widget());
            }
            if let Some(importing) = importing {
                let made = ImportPage::new(&self.weak(), importing);
                self.fields.append(made.widget());
                *import = Some(made);
            }
        }
        if let (Some(import), Some(importing)) = (&*import, importing) {
            import.show(&self.weak(), importing);
        }
        !is_same && importing.is_some()
    }

    /// Asks over the window whether to have an action open another menu, as
    /// `reopening` says, unless that is being asked already.
    fn ask_to_reopen(self: &Rc<Self>, reopening: Reopening) {
        if self.asking.borrow().as_ref() == Some(&reopening) {
            return;
        }
        let instead = self
            .menus
            .borrow()
            .model()
            .opened_by(reopening.action)
            .to_owned();
        let command = reopening.action.command();
        let menu = &reopening.menu;
        let headline = format!("Have {command} open `{menu}`?");
        let consequence = format!(
            "{command} will open `{menu}` instead of `{instead}`. Nothing is written until you \
             save, and Put back undoes it."
        );
        let yes = format!("Open `{menu}`");
        let no = format!("Keep `{instead}`");
        self.asking.replace(Some(reopening));
        let weak = self.weak();
        bar::confirm(
            &self.window,
            &Question {
                headline: &headline,
                consequence: &consequence,
                yes: &yes,
                no: &no,
            },
            move |opens| {
                if let Some(window) = weak.upgrade() {
                    window.asking.replace(None);
                    window.reshape(EditorFocus::OpenWith, |menus| {
                        menus.answer_reopening(opens);
                    });
                }
            },
        );
    }
}

impl CommandHost for MenusWindow {
    fn edit_command(self: Rc<Self>, edit: &mut dyn FnMut(&mut CommandDraft)) {
        self.edit_item(|item| edit(&mut item.command));
    }

    fn reshape_command(
        self: Rc<Self>,
        edit: &mut dyn FnMut(&mut CommandDraft),
        focus: CommandFocus,
    ) {
        self.reshape(EditorFocus::Item(ItemFocus::Command(focus)), |menus| {
            menus.reshape_item(|item| edit(&mut item.command));
        });
    }

    fn complete(self: Rc<Self>, line: &str) {
        self.change(|menus| menus.complete(line));
    }

    fn enter(self: Rc<Self>) {
        self.change(|menus| menus.act(Asked::Apply));
    }
}

/// Changes `window`'s state through `edit`, if it is still open, and shows
/// the change.
pub(super) fn changed(window: &Weak<MenusWindow>, edit: impl FnOnce(&mut Menus<VahtLink>)) {
    if let Some(window) = window.upgrade() {
        window.change(edit);
    }
}

/// Changes `window`'s state through `edit`, if it is still open, and shows
/// the change with `focus` having the focus.
pub(super) fn reshaped(
    window: &Weak<MenusWindow>,
    focus: EditorFocus,
    edit: impl FnOnce(&mut Menus<VahtLink>),
) {
    if let Some(window) = window.upgrade() {
        window.reshape(focus, edit);
    }
}

/// Changes the menu being edited in `window` through `edit`, as typing does,
/// if it is still open.
pub(super) fn edited(window: &Weak<MenusWindow>, edit: impl FnOnce(&mut MenuDraft)) {
    if let Some(window) = window.upgrade() {
        window.edit_draft(edit);
    }
}

/// Changes the item picked in `window` through `edit`, as typing does, if it
/// is still open.
pub(super) fn edited_item(window: &Weak<MenusWindow>, edit: impl FnOnce(&mut ItemDraft)) {
    if let Some(window) = window.upgrade() {
        window.edit_item(edit);
    }
}
