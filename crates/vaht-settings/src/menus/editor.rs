//! The fields of the item being added or changed.

use eframe::egui::{self, Id, Ui};
use vaht_ipc::MenuChoice;
use vaht_settings_model::menus::{ItemDraft, ItemForm};

use crate::editing::command_field::{CommandField, CommandFields, is_entered_in};
use crate::keyboard::ListItems;

/// How wide a field for text is, in points.
const FIELD_WIDTH: f32 = 360.0;

/// How many lines the field for another form of item shows.
const WRITTEN_ROWS: usize = 4;

/// What an item may name.
#[derive(Debug, Clone)]
pub(super) struct Choices<'model> {
    /// Every menu, for an item that opens one.
    pub(super) menus: Vec<&'model str>,
    /// The window states.
    pub(super) toggles: &'model [MenuChoice],
    /// The lists vaht makes.
    pub(super) generators: &'model [MenuChoice],
    /// The built-in menus.
    pub(super) built_in: Vec<&'model str>,
}

/// What drawing an item's fields draws from and tells.
pub(super) struct Typing<'typing> {
    /// What the item may name.
    pub(super) choices: &'typing Choices<'typing>,
    /// What is known of the command line being typed.
    pub(super) field: &'typing mut CommandField,
    /// Called with a command line to have the words that could finish it
    /// sent.
    pub(super) ask: &'typing mut dyn FnMut(&str),
    /// Names the editing, so its first field takes the focus once.
    pub(super) what: &'typing str,
}

/// Draws the fields of `item`. Returns whether Enter was pressed in a
/// one-line field.
pub(super) fn show(ui: &mut Ui, item: &mut ItemDraft, typing: Typing<'_>) -> bool {
    let Typing {
        choices,
        field,
        ask,
        what,
    } = typing;
    form(ui, item);
    let mut is_entered = false;
    if item.form != ItemForm::Other && !matches!(item.form, ItemForm::Separator | ItemForm::Builtin)
    {
        is_entered |= label(ui, item, what);
    }
    match item.form {
        ItemForm::Command => {
            let fields = CommandFields {
                name: "Runs",
                can_repeat: false,
                start: None,
            };
            is_entered |= field.show(ui, &mut item.command, fields, ask);
        }
        ItemForm::Submenu => {
            let names = choices.menus.iter().map(|name| Named::plain(name));
            pick(ui, "Menu:", &mut item.name, "a menu", names);
        }
        ItemForm::Toggle => pick(
            ui,
            "State:",
            &mut item.name,
            "a state",
            listed(choices.toggles),
        ),
        ItemForm::Generate => {
            pick(
                ui,
                "List:",
                &mut item.name,
                "a list",
                listed(choices.generators),
            );
            ui.checkbox(
                &mut item.is_inline,
                "Put its items in this menu, not in a submenu",
            );
        }
        ItemForm::Pipe => {
            ui.horizontal(|ui| {
                let named = ui.label("Program:");
                let response = ui
                    .add(
                        egui::TextEdit::singleline(&mut item.pipe)
                            .hint_text("~/bin/recent")
                            .desired_width(FIELD_WIDTH),
                    )
                    .labelled_by(named.id);
                is_entered |= is_entered_in(ui, &response);
            });
            ui.weak("It is run each time the menu opens, and prints the menu as TOML.");
        }
        ItemForm::Builtin => {
            let names = choices.built_in.iter().map(|name| Named::plain(name));
            pick(ui, "Built-in menu:", &mut item.name, "a menu", names);
        }
        ItemForm::Other => written(ui, item, what),
        ItemForm::Separator | ItemForm::Text => {}
    }
    if item.has_icon() {
        is_entered |= icon(ui, item);
    }
    is_entered
}

/// Draws the choice of what the item is; choosing another keeps what the
/// forms share.
fn form(ui: &mut Ui, item: &mut ItemDraft) {
    let mut chosen = item.form;
    ui.horizontal(|ui| {
        let named = ui.label("Kind of item:");
        ListItems::drop_down(
            ui,
            egui::ComboBox::from_id_salt("item form").selected_text(chosen.title()),
            |ui, items| {
                for form in ItemForm::CHOICES {
                    items.value(ui, &mut chosen, form, form.title());
                }
                if item.form == ItemForm::Other {
                    items.value(ui, &mut chosen, ItemForm::Other, ItemForm::Other.title());
                }
            },
        )
        .labelled_by(named.id);
    });
    if chosen != item.form {
        *item = item.as_form(chosen);
    }
}

/// Draws the field for what the item says; returns whether Enter was
/// pressed in it.
fn label(ui: &mut Ui, item: &mut ItemDraft, what: &str) -> bool {
    let is_optional = matches!(item.form, ItemForm::Toggle | ItemForm::Generate);
    ui.horizontal(|ui| {
        let named = ui.label("Label:");
        let field = ui
            .add(
                egui::TextEdit::singleline(&mut item.label)
                    .hint_text(if is_optional {
                        "what it is called by default"
                    } else {
                        ""
                    })
                    .desired_width(FIELD_WIDTH),
            )
            .labelled_by(named.id);
        crate::keyboard::start_at(ui, &field, what);
        is_entered_in(ui, &field)
    })
    .inner
}

/// Draws the field for the icon; returns whether Enter was pressed in it.
fn icon(ui: &mut Ui, item: &mut ItemDraft) -> bool {
    ui.horizontal(|ui| {
        let named = ui.label("Icon:");
        let field = ui
            .add(
                egui::TextEdit::singleline(&mut item.icon)
                    .hint_text("a theme's name or an image file")
                    .desired_width(FIELD_WIDTH),
            )
            .labelled_by(named.id);
        is_entered_in(ui, &field)
    })
    .inner
}

/// Draws the item as the file writes it.
fn written(ui: &mut Ui, item: &mut ItemDraft, what: &str) {
    let named = ui.label("Item (as the file writes it):");
    let field = ui
        .add(
            egui::TextEdit::multiline(&mut item.written)
                .desired_rows(WRITTEN_ROWS)
                .desired_width(f32::INFINITY),
        )
        .labelled_by(named.id);
    crate::keyboard::keeps_arrows(ui, &field);
    crate::keyboard::start_at(ui, &field, what);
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
fn listed(choices: &[MenuChoice]) -> impl Iterator<Item = Named> {
    choices.iter().map(|choice| Named {
        name: choice.name.clone(),
        words: format!("{} ({})", choice.name, choice.label),
    })
}

/// Draws a drop-down named `label` choosing a name into `current` from
/// `options`.
fn pick(
    ui: &mut Ui,
    label: &str,
    current: &mut String,
    nothing: &str,
    options: impl Iterator<Item = Named>,
) {
    ui.horizontal(|ui| {
        let named: Id = ui.label(label).id;
        let options: Vec<Named> = options.collect();
        let shown = options
            .iter()
            .find(|option| option.name == *current)
            .map_or_else(
                || {
                    if current.is_empty() {
                        format!("choose {nothing}")
                    } else {
                        current.clone()
                    }
                },
                |option| option.words.clone(),
            );
        ListItems::drop_down(
            ui,
            egui::ComboBox::from_id_salt(label)
                .selected_text(shown)
                .width(FIELD_WIDTH),
            |ui, items| {
                for option in options {
                    items.value(ui, current, option.name, option.words);
                }
            },
        )
        .labelled_by(named);
    });
}
