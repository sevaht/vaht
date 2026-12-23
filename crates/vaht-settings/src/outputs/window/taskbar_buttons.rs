//! The taskbar buttons of the Interface tab.
//!
//! Those of the user's own, each a label, an icon or both, and a command for
//! every mouse button and the wheel, which can open a menu.

use std::cell::{Cell, RefCell};
use std::rc::{Rc, Weak};

use gtk::prelude::*;
use vaht_settings_model::bindings::CommandDraft;
use vaht_settings_model::outputs::taskbar_buttons::ButtonDraft;

use super::{OutputsWindow, changed};
use crate::editing::command_entry::{CommandEntry, CommandFields, CommandFocus, CommandHost};
use crate::outputs::link::VahtLink;
use crate::outputs::state::{ButtonAsked, ButtonEditing, ButtonRow, Outputs};
use crate::widgets::{self, column, labeled_by, row};

/// How wide a field for text is, in characters.
const FIELD_CHARACTERS: i32 = 24;

/// What the block says it is for.
const ABOUT: &str = "Buttons of your own for the taskbar: text, an icon or both, with a command \
                     for each mouse button and the wheel, such as opening a menu. A button is \
                     the same on every output; the taskbar's Widgets setting above says where \
                     it is shown.";

/// Which field of which click is to have the focus once the fields are made
/// anew, if one is.
type PendingFocus = Rc<Cell<Option<ClickFocus>>>;

/// A field of a click's command.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct ClickFocus {
    /// Which click.
    click: usize,
    /// Which of its fields.
    focus: CommandFocus,
}

/// Which editing of a button, and which form of it, the fields were made
/// for: either changing makes them anew.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Made {
    /// Which editing.
    number: u64,
    /// Which form of its commands.
    shape: u64,
}

impl Made {
    /// Returns what `editing` is.
    const fn of(editing: &ButtonEditing) -> Self {
        Self {
            number: editing.number,
            shape: editing.shape,
        }
    }
}

/// The taskbar buttons: the list of them, and the fields of the one being
/// added or changed.
#[derive(Debug)]
pub(super) struct TaskbarButtons {
    /// What holds it.
    root: gtk::Box,
    /// The buttons, to pick one.
    list: gtk::FlowBox,
    /// The rows the list was made of.
    rows: RefCell<Vec<ButtonRow>>,
    /// The buttons of the list, by name, to show which is chosen.
    row_buttons: RefCell<Vec<(String, gtk::ToggleButton)>>,
    /// Says there are none.
    none: gtk::Label,
    /// Where the fields go.
    fields: gtk::Box,
    /// The fields, while a button is edited.
    editor: RefCell<Option<Editor>>,
    /// Which editing, and form of it, the fields were made for.
    made_for: Cell<Option<Made>>,
    /// The click whose field is to have the focus once the fields are made
    /// anew.
    focus: PendingFocus,
    /// The window.
    window: Weak<OutputsWindow>,
}

/// The fields of the button being edited.
#[derive(Debug)]
struct Editor {
    /// Whether it is on the taskbar.
    is_shown: gtk::CheckButton,
    /// Each click's section, and its command's fields.
    clicks: Vec<(gtk::Expander, CommandEntry)>,
    /// What each click's fields tell, kept alive with them.
    hosts: Vec<Rc<ClickHost>>,
    /// Makes the button what the fields say.
    apply: gtk::Button,
    /// Takes it away, or puts back vaht's.
    remove: gtk::Button,
    /// Why the fields make no button, or vaht refused it.
    problem: gtk::Label,
}

/// What one click's command fields tell the window.
#[derive(Debug)]
struct ClickHost {
    /// The window.
    window: Weak<OutputsWindow>,
    /// Which click.
    click: usize,
    /// Which field is to have the focus once the fields are made anew.
    focus: PendingFocus,
}

impl CommandHost for ClickHost {
    fn edit_command(self: Rc<Self>, edit: &mut dyn FnMut(&mut CommandDraft)) {
        changed(&self.window, |state| state.edit_click(self.click, edit));
    }

    fn reshape_command(
        self: Rc<Self>,
        edit: &mut dyn FnMut(&mut CommandDraft),
        focus: CommandFocus,
    ) {
        self.focus.set(Some(ClickFocus {
            click: self.click,
            focus,
        }));
        changed(&self.window, |state| state.reshape_click(self.click, edit));
    }

    fn complete(self: Rc<Self>, line: &str) {
        changed(&self.window, |state| state.complete(line));
    }

    fn enter(self: Rc<Self>) {
        changed(&self.window, |state| {
            state.act_on_button(ButtonAsked::Apply);
        });
    }
}

impl TaskbarButtons {
    /// Returns the block of `window`.
    pub(super) fn new(window: &Weak<OutputsWindow>) -> Self {
        let root = column();
        root.append(&widgets::strong("Taskbar buttons"));
        root.append(&gtk::Separator::new(gtk::Orientation::Horizontal));
        let about = widgets::dim(ABOUT);
        root.append(&about);
        let list = gtk::FlowBox::builder()
            .selection_mode(gtk::SelectionMode::None)
            .max_children_per_line(u32::MAX)
            .build();
        root.append(&list);
        let none = widgets::dim("There are no buttons of your own.");
        root.append(&none);
        let add = gtk::Button::with_label("Add button");
        add.set_halign(gtk::Align::Start);
        let weak = Weak::clone(window);
        add.connect_clicked(move |_| changed(&weak, |state| state.open_button(None)));
        root.append(&add);
        let fields = column();
        root.append(&fields);
        Self {
            root,
            list,
            rows: RefCell::default(),
            row_buttons: RefCell::default(),
            none,
            fields,
            editor: RefCell::default(),
            made_for: Cell::new(None),
            focus: Rc::default(),
            window: Weak::clone(window),
        }
    }

    /// Returns what holds it, to place in a window.
    pub(super) const fn widget(&self) -> &gtk::Box {
        &self.root
    }

    /// Shows what `state` says.
    pub(super) fn show(&self, state: &Outputs<VahtLink>) {
        self.show_list(state);
        let Some(editing) = state.button() else {
            if self.made_for.take().is_some() {
                widgets::clear(&self.fields);
                self.editor.replace(None);
            }
            return;
        };
        if self.made_for.get() != Some(Made::of(editing)) {
            self.make_fields(state, editing);
        }
        if let Some(editor) = &*self.editor.borrow() {
            editor.show(state, editing);
        }
    }

    /// Shows the list of buttons, the one being edited chosen.
    fn show_list(&self, state: &Outputs<VahtLink>) {
        let rows = state.button_rows();
        self.none.set_visible(rows.is_empty());
        if *self.rows.borrow() != rows {
            while let Some(child) = self.list.first_child() {
                self.list.remove(&child);
            }
            let mut buttons = Vec::new();
            for button_row in &rows {
                let button = gtk::ToggleButton::with_label(&button_row.words);
                let weak = Weak::clone(&self.window);
                let name = button_row.name.clone();
                button.connect_clicked(move |_| {
                    changed(&weak, |state| state.open_button(Some(&name)));
                });
                self.list.append(&button);
                buttons.push((button_row.name.clone(), button));
            }
            self.row_buttons.replace(buttons);
            self.rows.replace(rows);
        }
        let chosen = state
            .button()
            .and_then(|editing| editing.draft.original.as_deref());
        for (name, button) in &*self.row_buttons.borrow() {
            let is_chosen = chosen == Some(name.as_str());
            if button.is_active() != is_chosen {
                button.set_active(is_chosen);
            }
        }
    }

    /// Makes the fields of `editing` anew.
    fn make_fields(&self, state: &Outputs<VahtLink>, editing: &ButtonEditing) {
        let is_new_editing = self
            .made_for
            .get()
            .is_none_or(|made| made.number != editing.number);
        self.made_for.set(Some(Made::of(editing)));
        let mut made = None;
        widgets::rebuild(&self.fields, |holder| {
            made = Some(Editor::new(
                &self.window,
                &self.focus,
                state,
                editing,
                holder,
            ));
        });
        let editor = made.expect("the fields were made");
        if let Some(pending) = self.focus.take()
            && let Some((_, entry)) = editor.clicks.get(pending.click)
        {
            entry.focus(pending.focus);
        } else if is_new_editing && let Some(first) = self.fields.first_child() {
            first.child_focus(gtk::DirectionType::TabForward);
        }
        self.editor.replace(Some(editor));
    }
}

impl Editor {
    /// Returns the fields of `editing`, placed in `holder`, of `window`;
    /// `focus` is where the fields' focus goes when they are made anew.
    fn new(
        window: &Weak<OutputsWindow>,
        focus: &PendingFocus,
        state: &Outputs<VahtLink>,
        editing: &ButtonEditing,
        holder: &gtk::Box,
    ) -> Self {
        let draft = &editing.draft;
        holder.append(&gtk::Separator::new(gtk::Orientation::Horizontal));
        holder.append(&widgets::strong(&draft.original.as_ref().map_or_else(
            || "New button".to_owned(),
            |name| format!("Button {name}"),
        )));
        let is_shown = face_rows(window, draft, holder);
        let menus = state.menu_openers();
        let mut clicks = Vec::new();
        let mut hosts = Vec::new();
        for (at, click) in draft.clicks.iter().enumerate() {
            let host = Rc::new(ClickHost {
                window: Weak::clone(window),
                click: at,
                focus: Rc::clone(focus),
            });
            let entry = CommandEntry::new(
                &Rc::downgrade(&host),
                &click.command,
                CommandFields {
                    name: "Does",
                    can_repeat: false,
                },
            );
            let inside = column();
            inside.append(entry.widget());
            inside.append(&menu_picker(window, at, &menus));
            let expander = gtk::Expander::builder()
                .child(&inside)
                .expanded(!click.is_unset())
                .build();
            widgets::name(&expander, &format!("button-click-{}", click.key));
            holder.append(&expander);
            clicks.push((expander, entry));
            hosts.push(host);
        }
        let buttons = row();
        let asking = |words: &str, asked: ButtonAsked| {
            let button = gtk::Button::with_label(words);
            let weak = Weak::clone(window);
            button.connect_clicked(move |_| changed(&weak, |state| state.act_on_button(asked)));
            buttons.append(&button);
            button
        };
        let apply = asking("Apply", ButtonAsked::Apply);
        asking("Cancel", ButtonAsked::Cancel);
        let remove = asking("Remove button", ButtonAsked::Remove);
        holder.append(&buttons);
        let problem = widgets::problem("");
        holder.append(&problem);
        Self {
            is_shown,
            clicks,
            hosts,
            apply,
            remove,
            problem,
        }
    }

    /// Shows what `editing` says, of `state`.
    fn show(&self, state: &Outputs<VahtLink>, editing: &ButtonEditing) {
        let draft = &editing.draft;
        if self.is_shown.is_active() != draft.is_shown {
            self.is_shown.set_active(draft.is_shown);
        }
        for ((expander, entry), click) in self.clicks.iter().zip(&draft.clicks) {
            let summary = if click.is_unset() {
                "does nothing".to_owned()
            } else {
                click.command.summary()
            };
            let label = format!("{}: {summary}", click.title);
            if expander.label().as_deref() != Some(label.as_str()) {
                expander.set_label(Some(&label));
            }
            entry.offer(&editing.completion);
        }
        self.apply.set_sensitive(!editing.is_sent);
        let removal = state.removal_label();
        self.remove.set_visible(removal.is_some());
        if let Some(removal) = removal {
            self.remove.set_label(removal);
        }
        widgets::show_words(&self.problem, editing.problem.as_deref());
        // The hosts are kept for their fields' signals.
        debug_assert_eq!(self.hosts.len(), self.clicks.len());
    }
}

/// What one of a button's fields of text is: how it is named, for the
/// window's focus too, and what it says while empty.
struct FieldWords {
    /// What names it: `Label:`.
    name: &'static str,
    /// Its widget's name, which keeps the focus when the fields are made
    /// anew.
    widget: &'static str,
    /// What it says while empty; nothing for none.
    hint: &'static str,
}

/// Adds the rows of the face of `draft`, the button being edited in
/// `window`, to `holder`: its name, label and icon, and whether it is shown.
///
/// Returns the box that says whether it is shown.
fn face_rows(
    window: &Weak<OutputsWindow>,
    draft: &ButtonDraft,
    holder: &gtk::Box,
) -> gtk::CheckButton {
    let names = row();
    let name = text_field(
        window,
        &names,
        &FieldWords {
            name: "Name:",
            widget: "button-name",
            hint: "",
        },
        &draft.name,
        |draft, typed| draft.name = typed,
    );
    name.set_sensitive(!draft.is_built_in);
    text_field(
        window,
        &names,
        &FieldWords {
            name: "Label:",
            widget: "button-label",
            hint: "text on the button",
        },
        &draft.label,
        |draft, typed| draft.label = typed,
    );
    holder.append(&names);
    let icons = row();
    text_field(
        window,
        &icons,
        &FieldWords {
            name: "Icon:",
            widget: "button-icon",
            hint: "a theme's name or an image file",
        },
        &draft.icon,
        |draft, typed| draft.icon = typed,
    );
    let is_shown = gtk::CheckButton::with_label("Show it on the taskbar");
    is_shown.set_active(draft.is_shown);
    widgets::name(&is_shown, "button-shown");
    let weak = Weak::clone(window);
    is_shown.connect_toggled(move |is_shown| {
        let is_on = is_shown.is_active();
        changed(&weak, |state| {
            state.edit_button(|draft| draft.is_shown = is_on);
        });
    });
    icons.append(&is_shown);
    holder.append(&icons);
    is_shown
}

/// Adds to `line` the field `words` describes, of the button being edited
/// in `window`, starting as `text`; typing in it makes `typed` change the
/// button, and Enter applies it.
fn text_field(
    window: &Weak<OutputsWindow>,
    line: &gtk::Box,
    words: &FieldWords,
    text: &str,
    typed: fn(&mut ButtonDraft, String),
) -> gtk::Entry {
    let label = widgets::label(words.name);
    let field = widgets::entry(text, FIELD_CHARACTERS);
    if !words.hint.is_empty() {
        field.set_placeholder_text(Some(words.hint));
    }
    labeled_by(&field, &label);
    widgets::name(&field, words.widget);
    let weak = Weak::clone(window);
    field.connect_changed(move |field| {
        let text = field.text().to_string();
        changed(&weak, |state| state.edit_button(|draft| typed(draft, text)));
    });
    let weak = Weak::clone(window);
    field.connect_activate(move |_| {
        changed(&weak, |state| state.act_on_button(ButtonAsked::Apply));
    });
    line.append(&label);
    line.append(&field);
    field
}

/// Returns the choice of a menu for the click at `click` to open, of
/// `menus`, in `window`: it puts the command that opens it in place of the
/// click's.
fn menu_picker(
    window: &Weak<OutputsWindow>,
    click: usize,
    menus: &[crate::outputs::state::MenuOpener],
) -> gtk::Box {
    let line = row();
    let label = widgets::label("Or open a menu:");
    let names: Vec<&str> = menus.iter().map(|opener| opener.menu.as_str()).collect();
    let list = widgets::prompted("choose one", &names);
    labeled_by(&list, &label);
    let weak = Weak::clone(window);
    let menus = menus.to_vec();
    list.connect_selected_notify(move |list| {
        let Some(opener) = widgets::prompted_choice(list.selected()).and_then(|at| menus.get(at))
        else {
            return;
        };
        changed(&weak, |state| state.open_menu_on(click, opener));
    });
    line.append(&label);
    line.append(&list);
    line
}
