//! The fields of the item picked, in GTK.
//!
//! [`ItemFields`] is built for each item picked, and again when its form
//! changes (its kind, or a command line added or taken away), from what the
//! item says; it writes what is typed or chosen back into it.

use std::rc::Weak;

use gtk::prelude::*;
use vaht_ipc::MenuChoice;
use vaht_settings_model::menus::{ItemDraft, ItemForm, MenusModel};

use super::editor::EditorFocus;
use super::state::{Asked, Editing};
use super::window::{MenusWindow, changed, edited_item, reshaped};
use crate::editing::command_entry::{CommandEntry, CommandFields, CommandFocus};
use crate::widgets::{dim, entry, index, label, labelled_by, position, strong};

/// How wide a field for text is, in characters.
const FIELD_CHARACTERS: i32 = 36;

/// How many lines the field for another form of item shows.
const WRITTEN_LINES: i32 = 4;

/// Which of the item's fields is to have the focus once they are made anew.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum ItemFocus {
    /// The first that takes typing: its label, or what it runs.
    First,
    /// The choice of its kind.
    Kind,
    /// One of the fields of what it runs.
    Command(CommandFocus),
}

/// The fields of the item picked.
#[derive(Debug)]
pub(super) struct ItemFields {
    /// What holds them.
    root: gtk::Box,
    /// Which form of the editing they are for.
    shape: u64,
    /// Says which item it is.
    heading: gtk::Label,
    /// The choice of its kind.
    kind: gtk::DropDown,
    /// The first field that takes typing, if there is one.
    first: Option<gtk::Widget>,
    /// What a command runs, if it is one.
    command: Option<CommandEntry>,
}

/// A name an item may be given, and the words that show it.
struct Named {
    /// The name the file writes.
    name: String,
    /// The words that show it in the list.
    words: String,
}

impl Named {
    /// Returns an option whose words are its name.
    fn plain(name: &str) -> Self {
        Self {
            name: name.to_owned(),
            words: name.to_owned(),
        }
    }
}

/// Returns each of `choices` as a name to pick.
fn named_choices(choices: &[MenuChoice]) -> Vec<Named> {
    choices
        .iter()
        .map(|choice| Named {
            name: choice.name.clone(),
            words: format!("{} ({})", choice.name, choice.label),
        })
        .collect()
}

impl ItemFields {
    /// Returns the fields of the item `editing` has picked, which `window`
    /// edits and `model` gives the choices of; none if no item is picked.
    pub(super) fn new(
        window: &Weak<MenusWindow>,
        editing: &Editing,
        model: &MenusModel,
    ) -> Option<Self> {
        let at = editing.item?;
        let item = editing.draft.items.get(at)?;
        let root = crate::widgets::column();
        root.append(&gtk::Separator::new(gtk::Orientation::Horizontal));
        let heading = strong(&heading_of(at));
        root.append(&heading);
        let fields = crate::widgets::column();
        let rows = Rows {
            part: &fields,
            names: gtk::SizeGroup::new(gtk::SizeGroupMode::Horizontal),
        };
        let kind = kind(window, &rows, item.form);
        let mut first = None;
        if !matches!(
            item.form,
            ItemForm::Other | ItemForm::Separator | ItemForm::Builtin
        ) {
            first = Some(label_field(window, &rows, item).upcast());
        }
        if let Some(choice) = choice(item.form, model, &item.name) {
            pick(window, &rows, choice);
        }
        let mut command = None;
        match item.form {
            ItemForm::Command => {
                let made = CommandEntry::new(
                    window,
                    &item.command,
                    CommandFields {
                        name: "Runs",
                        can_repeat: false,
                    },
                );
                made.align_names(&rows.names);
                rows.whole(made.widget());
                command = Some(made);
            }
            ItemForm::Generate => {
                let inline = gtk::CheckButton::builder()
                    .label("Put its items in this menu, not in a submenu")
                    .active(item.is_inline)
                    .build();
                let weak = Weak::clone(window);
                inline.connect_toggled(move |inline| {
                    let is_inline = inline.is_active();
                    edited_item(&weak, |item| item.is_inline = is_inline);
                });
                rows.field_only(&inline);
            }
            ItemForm::Pipe => {
                let program =
                    text_field(window, &rows, "Program:", &item.pipe, |item| &mut item.pipe);
                program.set_placeholder_text(Some("~/bin/recent"));
                rows.field_only(&dim(
                    "It is run each time the menu opens, and prints the menu as TOML.",
                ));
            }
            ItemForm::Other => first = Some(written(window, &rows, &item.written).upcast()),
            ItemForm::Submenu
            | ItemForm::Toggle
            | ItemForm::Builtin
            | ItemForm::Separator
            | ItemForm::Text => {}
        }
        if item.has_icon() {
            let icon = text_field(window, &rows, "Icon:", &item.icon, |item| &mut item.icon);
            icon.set_placeholder_text(Some("a theme's name or an image file"));
        }
        root.append(&fields);
        Some(Self {
            root,
            shape: editing.shape,
            heading,
            kind,
            first,
            command,
        })
    }

    /// Returns what holds the fields, to place in the window.
    pub(super) const fn widget(&self) -> &gtk::Box {
        &self.root
    }

    /// Returns whether the fields are of `editing`'s item, in its form now.
    pub(super) fn is_of(&self, editing: &Editing) -> bool {
        editing.item.is_some() && self.shape == editing.shape
    }

    /// Gives `focus` the focus.
    pub(super) fn focus(&self, focus: ItemFocus) {
        match focus {
            ItemFocus::First => {
                let first = self
                    .first
                    .clone()
                    .or_else(|| self.command.as_ref().and_then(CommandEntry::first))
                    .unwrap_or_else(|| self.kind.clone().upcast());
                first.grab_focus();
            }
            ItemFocus::Kind => {
                self.kind.grab_focus();
            }
            ItemFocus::Command(focus) => {
                if let Some(command) = &self.command {
                    command.focus(focus);
                }
            }
        }
    }

    /// Shows what changed from outside: where the item is now, and the words
    /// that could finish its command.
    pub(super) fn show(&self, editing: &Editing) {
        if let Some(at) = editing.item {
            let heading = heading_of(at);
            if self.heading.label() != heading {
                self.heading.set_label(&heading);
            }
        }
        if let Some(command) = &self.command {
            command.offer(&editing.completion);
        }
    }
}

/// Returns what the fields of the item at `at` are headed.
fn heading_of(at: usize) -> String {
    format!("Item {}", at + 1)
}

/// Where the fields go, a line each, their names as wide as each other.
struct Rows<'part> {
    /// What holds the lines.
    part: &'part gtk::Box,
    /// The names of the fields.
    names: gtk::SizeGroup,
}

impl Rows<'_> {
    /// Adds `field`, named by `name` beside it.
    fn named(&self, name: &gtk::Label, field: &impl IsA<gtk::Widget>) {
        self.line(name, field);
    }

    /// Adds `field` under the fields, with nothing beside it.
    fn field_only(&self, field: &impl IsA<gtk::Widget>) {
        self.line(&label(""), field);
    }

    /// Adds `part` across the whole width.
    fn whole(&self, part: &impl IsA<gtk::Widget>) {
        self.part.append(part);
    }

    /// Adds a line of `name` and `field`.
    fn line(&self, name: &gtk::Label, field: &impl IsA<gtk::Widget>) {
        let line = crate::widgets::row();
        self.names.add_widget(name);
        line.append(name);
        line.append(field);
        self.part.append(&line);
    }
}

/// Adds the choice of what the item is, now `form`; choosing another keeps
/// what the forms share.
fn kind(window: &Weak<MenusWindow>, rows: &Rows<'_>, form: ItemForm) -> gtk::DropDown {
    let mut forms = ItemForm::CHOICES.to_vec();
    if form == ItemForm::Other {
        forms.push(ItemForm::Other);
    }
    let titles: Vec<&str> = forms.iter().map(|form| form.title()).collect();
    let kind = gtk::DropDown::from_strings(&titles);
    kind.set_selected(position(forms.iter().position(|each| *each == form)));
    let name = label("Kind of item:");
    labelled_by(&kind, &name);
    let weak = Weak::clone(window);
    kind.connect_selected_notify(move |kind| {
        if let Some(chosen) = index(kind.selected()).and_then(|at| forms.get(at)) {
            let chosen = *chosen;
            reshaped(&weak, EditorFocus::Item(ItemFocus::Kind), |menus| {
                menus.set_item_form(chosen);
            });
        }
    });
    rows.named(&name, &kind);
    kind
}

/// Adds the field for what the item says.
fn label_field(window: &Weak<MenusWindow>, rows: &Rows<'_>, item: &ItemDraft) -> gtk::Entry {
    let typed = text_field(window, rows, "Label:", &item.label, |item| &mut item.label);
    if matches!(item.form, ItemForm::Toggle | ItemForm::Generate) {
        typed.set_placeholder_text(Some("what it is called by default"));
    }
    typed
}

/// Adds a one-line field named `name`, which says `text` and writes into
/// what `place` returns of the item; Enter applies.
fn text_field(
    window: &Weak<MenusWindow>,
    rows: &Rows<'_>,
    name: &str,
    text: &str,
    place: fn(&mut ItemDraft) -> &mut String,
) -> gtk::Entry {
    let name = label(name);
    let typed = entry(text, FIELD_CHARACTERS);
    labelled_by(&typed, &name);
    let weak = Weak::clone(window);
    typed.connect_changed(move |typed| {
        let text = typed.text().to_string();
        edited_item(&weak, |item| *place(item) = text);
    });
    let weak = Weak::clone(window);
    typed.connect_activate(move |_| changed(&weak, |menus| menus.act(Asked::Apply)));
    rows.named(&name, &typed);
    typed
}

/// Adds the field of the item as the file writes it, `text`.
fn written(window: &Weak<MenusWindow>, rows: &Rows<'_>, text: &str) -> gtk::TextView {
    let name = label("Item (as the file writes it):");
    let weak = Weak::clone(window);
    let field = crate::widgets::written(text, WRITTEN_LINES, move |typed| {
        edited_item(&weak, |item| item.written = typed);
    });
    labelled_by(&field.view, &name);
    rows.whole(&name);
    rows.whole(&field.frame);
    field.view
}

/// A drop-down that chooses what an item names.
struct Choice<'text> {
    /// What names the drop-down.
    name: &'text str,
    /// What the item names now.
    current: &'text str,
    /// What it says to choose while that is empty: `a menu`.
    nothing: &'text str,
    /// What may be chosen.
    options: Vec<Named>,
}

/// Returns the drop-down of what an item of `form` names, which is now
/// `current`, from `model`'s choices; none if it names nothing.
fn choice<'text>(form: ItemForm, model: &MenusModel, current: &'text str) -> Option<Choice<'text>> {
    let choice = |name, nothing, options| {
        Some(Choice {
            name,
            current,
            nothing,
            options,
        })
    };
    match form {
        ItemForm::Submenu => choice(
            "Menu:",
            "a menu",
            model.names().into_iter().map(Named::plain).collect(),
        ),
        ItemForm::Toggle => choice("State:", "a state", named_choices(model.toggles())),
        ItemForm::Generate => choice("List:", "a list", named_choices(model.generators())),
        ItemForm::Builtin => choice(
            "Built-in menu:",
            "a menu",
            model.built_in_names().map(Named::plain).collect(),
        ),
        ItemForm::Command
        | ItemForm::Pipe
        | ItemForm::Separator
        | ItemForm::Text
        | ItemForm::Other => None,
    }
}

/// Adds the drop-down `choice`, which writes what is chosen into the item.
fn pick(window: &Weak<MenusWindow>, rows: &Rows<'_>, choice: Choice<'_>) {
    let Choice {
        name,
        current,
        nothing,
        mut options,
    } = choice;
    // What the item names now leads the list if it is not one of them.
    if !options.iter().any(|option| option.name == current) {
        options.insert(
            0,
            Named {
                name: current.to_owned(),
                words: if current.is_empty() {
                    format!("choose {nothing}")
                } else {
                    current.to_owned()
                },
            },
        );
    }
    let words: Vec<&str> = options.iter().map(|option| option.words.as_str()).collect();
    let chosen = gtk::DropDown::from_strings(&words);
    chosen.set_selected(position(
        options.iter().position(|option| option.name == current),
    ));
    let name = label(name);
    labelled_by(&chosen, &name);
    let names: Vec<String> = options.into_iter().map(|option| option.name).collect();
    let weak = Weak::clone(window);
    chosen.connect_selected_notify(move |chosen| {
        if let Some(picked) = index(chosen.selected()).and_then(|at| names.get(at)) {
            let picked = picked.clone();
            edited_item(&weak, |item| item.name = picked);
        }
    });
    rows.named(&name, &chosen);
}
