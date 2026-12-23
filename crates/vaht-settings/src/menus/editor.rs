//! The fields of the menu being added or changed, in GTK.
//!
//! [`Editor`] is built for each menu opened: its name and title, the actions
//! that open it, its items, and the fields of the item picked
//! ([`ItemFields`]). [`Editor::show`] brings it up to date with the menu as
//! the state holds it, making anew only the parts whose form changed.

use std::cell::RefCell;
use std::rc::Weak;

use gtk::prelude::*;
use vaht_ipc::MenuAction;
use vaht_settings_model::menus::{ItemForm, MenuDraft, MenusModel, Origin};

use super::item::{ItemFields, ItemFocus};
use super::state::{Asked, Editing, Menus, OfItem};
use super::window::{MenusWindow, changed, edited, reshaped};
use crate::widgets::{
    column, dim, entry, grid, has_focus_within, label, labelled_by, named, problem, prompted,
    prompted_choice, row, strong,
};

/// How wide the field for a menu's name or title is, in characters.
const FIELD_CHARACTERS: i32 = 28;

/// Which field is to have the focus once the fields are shown.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum EditorFocus {
    /// The first field of the menu.
    First,
    /// A part of the row of the item at this place.
    Row(usize, RowPart),
    /// The choice of an action to open the menu.
    OpenWith,
    /// One of the item's fields.
    Item(ItemFocus),
}

/// A part of an item's row.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum RowPart {
    /// The row.
    Row,
    /// Its button that moves it up.
    Up,
    /// Its button that moves it down.
    Down,
}

/// What the part saying which actions open the menu was made from.
#[derive(Debug, Clone, PartialEq, Eq)]
struct OpensShown {
    /// The menu.
    name: String,
    /// The actions that open it.
    opening: Vec<MenuAction>,
    /// The actions that could.
    others: Vec<MenuAction>,
}

/// The row of an item.
#[derive(Debug)]
struct ItemRow {
    /// The row.
    row: gtk::ListBoxRow,
    /// What it says.
    words: gtk::Label,
    /// Moves the item up.
    up: gtk::Button,
    /// Moves it down.
    down: gtk::Button,
}

/// The fields of one menu.
#[derive(Debug)]
pub(super) struct Editor {
    /// The window they are in.
    window: Weak<MenusWindow>,
    /// What holds them.
    root: gtk::Box,
    /// Which editing they are for.
    number: u64,
    /// Says which menu it is.
    heading: gtk::Label,
    /// Says it is one of vaht's own.
    built_in: gtk::Label,
    /// The actions that open it.
    opens: gtk::Box,
    /// What that part was made from.
    shown_opens: RefCell<Option<OpensShown>>,
    /// The choice of an action to open it, while there is one.
    open_with: RefCell<Option<gtk::DropDown>>,
    /// Its name.
    name: gtk::Entry,
    /// Its title.
    title: gtk::Entry,
    /// Its items.
    items: gtk::ListBox,
    /// The rows of the items.
    rows: RefCell<Vec<ItemRow>>,
    /// The choice of a kind of item to add.
    add_item: gtk::DropDown,
    /// Where the fields of the item picked go.
    item_place: gtk::Box,
    /// Those fields, while an item is picked.
    item: RefCell<Option<ItemFields>>,
}

impl Editor {
    /// Returns the fields of `editing`, which `window` edits.
    pub(super) fn new(window: &Weak<MenusWindow>, editing: &Editing) -> Self {
        let root = column();
        let heading = strong("");
        heading.add_css_class("title-4");
        root.append(&heading);
        let built_in = dim(
            "This is vaht's own menu. Applying a change makes your own copy of it in menus.toml.",
        );
        root.append(&built_in);
        let opens = column();
        root.append(&opens);
        let fields = grid();
        let name = menu_field(window, &fields, 0, "Name:", |draft| &mut draft.name);
        let title = menu_field(window, &fields, 1, "Title:", |draft| &mut draft.title);
        title.set_placeholder_text(Some("none"));
        root.append(&fields);
        root.append(&gtk::Separator::new(gtk::Orientation::Horizontal));
        let items_heading = strong("Items");
        root.append(&items_heading);
        let items = gtk::ListBox::builder()
            .selection_mode(gtk::SelectionMode::Single)
            .build();
        items.add_css_class("boxed-list");
        named(&items, "Items");
        items.set_placeholder(Some(&dim("The menu has no items.")));
        let weak = Weak::clone(window);
        items.connect_row_activated(move |_, picked| {
            if let Ok(at) = usize::try_from(picked.index()) {
                reshaped(&weak, EditorFocus::Item(ItemFocus::First), |menus| {
                    menus.of_item(at, OfItem::Pick);
                });
            }
        });
        root.append(&items);
        let adding = row();
        let add_name = label("Add an item:");
        let kinds: Vec<&str> = ItemForm::CHOICES.iter().map(|form| form.title()).collect();
        let add_item = prompted("choose its kind", &kinds);
        labelled_by(&add_item, &add_name);
        let weak = Weak::clone(window);
        add_item.connect_selected_notify(move |add_item| {
            let chosen =
                prompted_choice(add_item.selected()).and_then(|at| ItemForm::CHOICES.get(at));
            if let Some(form) = chosen {
                let form = *form;
                reshaped(&weak, EditorFocus::Item(ItemFocus::First), |menus| {
                    menus.add_item(form);
                });
            }
        });
        adding.append(&add_name);
        adding.append(&add_item);
        root.append(&adding);
        let item_place = column();
        root.append(&item_place);
        Self {
            window: Weak::clone(window),
            root,
            number: editing.number,
            heading,
            built_in,
            opens,
            shown_opens: RefCell::default(),
            open_with: RefCell::default(),
            name,
            title,
            items,
            rows: RefCell::default(),
            add_item,
            item_place,
            item: RefCell::default(),
        }
    }

    /// Returns what holds the fields, to place in the window.
    pub(super) const fn widget(&self) -> &gtk::Box {
        &self.root
    }

    /// Returns which editing the fields are for.
    pub(super) const fn number(&self) -> u64 {
        self.number
    }

    /// Gives `focus` the focus.
    pub(super) fn focus(&self, focus: EditorFocus) {
        match focus {
            EditorFocus::First => {
                if self.name.is_sensitive() {
                    self.name.grab_focus();
                } else {
                    self.title.grab_focus();
                }
            }
            EditorFocus::Row(at, part) => {
                let rows = self.rows.borrow();
                let Some(shown) = rows.get(at).or_else(|| rows.last()) else {
                    self.add_item.grab_focus();
                    return;
                };
                let button = match part {
                    RowPart::Row => None,
                    RowPart::Up => Some(&shown.up),
                    RowPart::Down => Some(&shown.down),
                };
                match button.filter(|button| button.is_sensitive()) {
                    Some(button) => button.grab_focus(),
                    None => shown.row.grab_focus(),
                };
            }
            EditorFocus::OpenWith => {
                if let Some(open_with) = &*self.open_with.borrow() {
                    open_with.grab_focus();
                }
            }
            EditorFocus::Item(focus) => match &*self.item.borrow() {
                Some(item) => item.focus(focus),
                None => {
                    self.add_item.grab_focus();
                }
            },
        }
    }

    /// Brings the fields up to date with `menus`' editing.
    pub(super) fn show(&self, menus: &Menus<impl super::link::Link>) {
        let Some(editing) = menus.editing() else {
            return;
        };
        let draft = &editing.draft;
        let heading = match &draft.original {
            Some(name) => format!("Menu {name}"),
            None => "New menu".to_owned(),
        };
        if self.heading.label() != heading {
            self.heading.set_label(&heading);
        }
        self.built_in.set_visible(draft.is_built_in());
        crate::widgets::set_text(&self.name, &draft.name);
        self.name.set_sensitive(!draft.is_built_in());
        crate::widgets::set_text(&self.title, &draft.title);
        self.show_opens(draft, menus.model(), menus.reopening().is_some());
        self.show_items(editing);
        if self.add_item.selected() != 0 {
            self.add_item.set_selected(0);
        }
        self.show_item(editing, menus.model());
    }

    /// Shows which actions open the menu of `draft`, made anew if that
    /// changed; the choice of another is reset unless `is_asking` about it.
    fn show_opens(&self, draft: &MenuDraft, model: &MenusModel, is_asking: bool) {
        let shown = draft.original.as_ref().map(|name| OpensShown {
            name: name.clone(),
            opening: model.actions_opening(name),
            others: MenuAction::ALL
                .into_iter()
                .filter(|action| model.opened_by(*action) != name)
                .collect(),
        });
        self.opens.set_visible(shown.is_some());
        if *self.shown_opens.borrow() == shown {
            if !is_asking
                && let Some(open_with) = &*self.open_with.borrow()
                && open_with.selected() != 0
            {
                open_with.set_selected(0);
            }
            return;
        }
        let had_focus = has_focus_within(&self.opens);
        crate::widgets::clear(&self.opens);
        self.open_with.replace(None);
        if let Some(shown) = &shown {
            self.make_opens(shown);
        }
        self.shown_opens.replace(shown);
        if had_focus {
            self.focus(EditorFocus::OpenWith);
        }
    }

    /// Makes the part saying which actions open the menu, from `shown`.
    fn make_opens(&self, shown: &OpensShown) {
        if shown.opening.is_empty() {
            self.opens.append(&dim("No menu action opens this menu."));
        }
        for action in &shown.opening {
            let line = row();
            line.append(&label(&format!("Opened by {}.", action.command())));
            if action.name() != shown.name {
                let put_back = gtk::Button::with_label(&format!(
                    "Put {} back to `{}`",
                    action.command(),
                    action.name()
                ));
                let weak = Weak::clone(&self.window);
                let action = *action;
                put_back.connect_clicked(move |_| {
                    reshaped(&weak, EditorFocus::OpenWith, |menus| menus.put_back(action));
                });
                line.append(&put_back);
            }
            self.opens.append(&line);
        }
        let line = row();
        let name = label("Open it with:");
        let commands: Vec<String> = shown.others.iter().map(|action| action.command()).collect();
        let commands: Vec<&str> = commands.iter().map(String::as_str).collect();
        let open_with = prompted("choose an action", &commands);
        labelled_by(&open_with, &name);
        let others = shown.others.clone();
        let weak = Weak::clone(&self.window);
        open_with.connect_selected_notify(move |open_with| {
            let chosen = prompted_choice(open_with.selected()).and_then(|at| others.get(at));
            if let Some(action) = chosen {
                let action = *action;
                changed(&weak, |menus| menus.ask_to_open(action));
            }
        });
        line.append(&name);
        line.append(&open_with);
        self.opens.append(&line);
        self.open_with.replace(Some(open_with));
    }

    /// Shows the items of `editing`, and which is picked; the rows are made
    /// anew only when their number changes.
    fn show_items(&self, editing: &Editing) {
        let items = &editing.draft.items;
        let count = items.len();
        if self.rows.borrow().len() != count {
            self.items.remove_all();
            let made: Vec<ItemRow> = (0..count).map(|at| self.item_row(at, count)).collect();
            self.rows.replace(made);
        }
        for (at, (shown, item)) in self.rows.borrow().iter().zip(items).enumerate() {
            let words = format!("{}. {}", at + 1, item.summary());
            if shown.words.label() != words {
                shown.words.set_label(&words);
            }
        }
        let picked = editing
            .item
            .and_then(|at| Some(self.rows.borrow().get(at)?.row.clone()));
        if self.items.selected_row() != picked {
            match picked {
                Some(row) => self.items.select_row(Some(&row)),
                None => self.items.unselect_all(),
            }
        }
    }

    /// Returns the row of the item at `at` of `count`, added to the list.
    fn item_row(&self, at: usize, count: usize) -> ItemRow {
        let line = row();
        let words = label("");
        words.set_hexpand(true);
        words.set_wrap(true);
        line.append(&words);
        let button = |words: &str, is_enabled: bool, what: OfItem, part: RowPart| {
            let button = gtk::Button::builder()
                .label(words)
                .sensitive(is_enabled)
                .build();
            button.add_css_class("flat");
            let weak = Weak::clone(&self.window);
            button.connect_clicked(move |_| {
                let after = match what {
                    OfItem::Up => at.saturating_sub(1),
                    OfItem::Down => at + 1,
                    OfItem::Pick | OfItem::Remove => at,
                };
                reshaped(&weak, EditorFocus::Row(after, part), |menus| {
                    menus.of_item(at, what);
                });
            });
            line.append(&button);
            button
        };
        let up = button("Up", at > 0, OfItem::Up, RowPart::Up);
        let down = button("Down", at + 1 < count, OfItem::Down, RowPart::Down);
        button("Remove", true, OfItem::Remove, RowPart::Row);
        self.items.append(&line);
        let row = self
            .items
            .last_child()
            .and_downcast::<gtk::ListBoxRow>()
            .unwrap_or_default();
        ItemRow {
            row,
            words,
            up,
            down,
        }
    }

    /// Shows the fields of the item picked, made anew if another is picked
    /// or its form changed.
    fn show_item(&self, editing: &Editing, model: &MenusModel) {
        let mut item = self.item.borrow_mut();
        let is_same = item.as_ref().is_some_and(|item| item.is_of(editing))
            || (item.is_none() && editing.item.is_none());
        if !is_same {
            let had_focus = has_focus_within(&self.item_place);
            if let Some(old) = item.take() {
                self.item_place.remove(old.widget());
            }
            *item = ItemFields::new(&self.window, editing, model);
            if let Some(made) = &*item {
                self.item_place.append(made.widget());
                if had_focus {
                    made.focus(ItemFocus::First);
                }
                if let (Some(window), Some(at)) =
                    (self.root.root().and_downcast::<gtk::Window>(), editing.item)
                {
                    crate::widgets::say_when_drawn(
                        &window,
                        format!("the fields of item {} are shown", at + 1),
                    );
                }
            }
        }
        if let Some(item) = &*item {
            item.show(editing);
        }
    }
}

/// Adds to `fields`, on line `at`, the field named `name` of what `place`
/// returns of the menu; Enter applies.
fn menu_field(
    window: &Weak<MenusWindow>,
    fields: &gtk::Grid,
    at: i32,
    name: &str,
    place: fn(&mut MenuDraft) -> &mut String,
) -> gtk::Entry {
    let name = label(name);
    let typed = entry("", FIELD_CHARACTERS);
    labelled_by(&typed, &name);
    let weak = Weak::clone(window);
    typed.connect_changed(move |typed| {
        let text = typed.text().to_string();
        edited(&weak, |draft| *place(draft) = text);
    });
    let weak = Weak::clone(window);
    typed.connect_activate(move |_| changed(&weak, |menus| menus.act(Asked::Apply)));
    fields.attach(&name, 0, at, 1, 1);
    fields.attach(&typed, 1, at, 1, 1);
    typed
}

/// The buttons under the fields, with why the menu was not applied.
#[derive(Debug)]
pub(super) struct EditorButtons {
    /// What holds them.
    root: gtk::Box,
    /// Starts another menu like it.
    duplicate: gtk::Button,
    /// Removes it, or puts back the built-in one.
    remove: gtk::Button,
    /// Why the fields make no menu, or vaht refused it.
    problem: gtk::Label,
}

impl EditorButtons {
    /// Returns the buttons, which ask `window`'s state.
    pub(super) fn new(window: &Weak<MenusWindow>) -> Self {
        let root = column();
        let line = row();
        let button = |words: &str, asked: Asked| {
            let button = gtk::Button::with_label(words);
            let weak = Weak::clone(window);
            button.connect_clicked(move |_| changed(&weak, |menus| menus.act(asked)));
            line.append(&button);
            button
        };
        button("Apply", Asked::Apply);
        button("Cancel", Asked::Cancel);
        let duplicate = button("Duplicate", Asked::Duplicate);
        let remove = button("Remove menu", Asked::Remove);
        let problem = problem("");
        problem.set_visible(false);
        root.append(&line);
        root.append(&problem);
        root.set_visible(false);
        Self {
            root,
            duplicate,
            remove,
            problem,
        }
    }

    /// Returns what holds them, to place in the window.
    pub(super) const fn widget(&self) -> &gtk::Box {
        &self.root
    }

    /// Shows the buttons of `editing`, if a menu is edited.
    pub(super) fn show(&self, editing: Option<&Editing>) {
        self.root.set_visible(editing.is_some());
        let Some(editing) = editing else {
            return;
        };
        let origin = editing.draft.origin;
        self.duplicate.set_visible(origin.is_some());
        let remove = match origin {
            Some(Origin::Own) => Some("Remove menu"),
            Some(Origin::Changed) => Some("Put back the built-in menu"),
            Some(Origin::BuiltIn) | None => None,
        };
        self.remove.set_visible(remove.is_some());
        if let Some(words) = remove {
            self.remove.set_label(words);
        }
        self.problem.set_visible(editing.problem.is_some());
        self.problem
            .set_label(editing.problem.as_deref().unwrap_or_default());
    }
}
