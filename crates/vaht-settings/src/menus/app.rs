//! The Menus window.
//!
//! It has the menus on the left, the menu picked on the right with its items
//! and the fields of the item picked, and Save and Revert.

use std::fmt::Write as _;

use eframe::egui::{self, Ui};
use vaht_ipc::{MenuAction, MenuEdit};
use vaht_settings_model::menus::{ItemDraft, ItemForm, MenuDraft, MenusModel, MenusSaid, Origin};

use self::import::Importing;
use super::editor::{self, Choices, Typing};
use super::link::{Command, Link, Reading, Update, VahtLink};
use crate::editing::command_field::CommandField;
use crate::editing::{BarAction, Question, Status, actions_bar, confirm, confirm_restore};

/// The size the window opens at, in points: the list beside the fields.
const WINDOW_SIZE: [f32; 2] = [1100.0, 760.0];

/// How wide the list of menus opens, in points.
const LIST_WIDTH: f32 = 240.0;

/// How wide the field for a menu's name or title is, in points.
const FIELD_WIDTH: f32 = 300.0;

mod import;

/// The menu being edited.
#[derive(Debug, Clone)]
struct Editing {
    /// What the fields say.
    draft: MenuDraft,
    /// The item whose fields are shown.
    item: Option<usize>,
    /// Why the fields make no menu, or vaht refused it.
    problem: Option<String>,
}

impl Editing {
    /// Returns an editing of `draft`, with no item picked.
    const fn new(draft: MenuDraft) -> Self {
        Self {
            draft,
            item: None,
            problem: None,
        }
    }
}

/// An edit sent and not yet answered, by what the editor does once it is.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Pending {
    /// Keep editing the menu of this name.
    Editing(String),
    /// The menu is gone.
    Closed,
    /// The menus of a Fluxbox menu file were added.
    Imported {
        /// The top menu's name.
        top: String,
        /// What `root-menu` is then asked to open, if anything.
        reopening: Option<Reopening>,
    },
}

/// What was asked of what an action opens.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum OfOpening {
    /// Have the action open this menu, once that is meant.
    Open(MenuAction),
    /// Have the action open its own menu again.
    PutBack(MenuAction),
}

/// An action to be given another menu to open, which waits to be meant.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Reopening {
    /// The action.
    action: MenuAction,
    /// The menu it is to open.
    menu: String,
}

/// What the buttons under the fields ask.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Asked {
    /// Make the menu say what the fields do.
    Apply,
    /// Leave it as it was.
    Cancel,
    /// Start another like it.
    Duplicate,
    /// Remove it, or put the built-in one back.
    Remove,
}

/// What a button of an item's row asks.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum OfItem {
    /// Show its fields.
    Pick,
    /// Put it before the one above.
    Up,
    /// Put it after the one below.
    Down,
    /// Take it out.
    Remove,
}

/// What was asked of the item at a place.
#[derive(Debug, Clone, Copy)]
struct ItemAsk {
    /// Where the item is.
    at: usize,
    /// What is asked.
    what: OfItem,
}

/// The Menus window.
#[derive(Debug)]
pub struct MenusApp<L: Link> {
    /// The line to vaht.
    link: L,
    /// The menus vaht says.
    model: MenusModel,
    /// The menu being added or changed.
    editing: Option<Editing>,
    /// What was sent and not answered.
    pending: Option<Pending>,
    /// Counts the editings begun, so each starts in its first field.
    editings: u64,
    /// What is known of the command line being typed.
    command_field: CommandField,
    /// Whether there are changes not written.
    is_changed: bool,
    /// Whether it is being asked whether to put back every built-in menu.
    is_restoring: bool,
    /// The action being asked about giving another menu to open.
    reopening: Option<Reopening>,
    /// The Fluxbox menu file being imported.
    import: Option<Importing>,
    /// How things are with vaht.
    status: Status,
    /// What vaht could not use of its configuration files.
    problems: Vec<String>,
}

impl MenusApp<VahtLink> {
    /// Opens the window on the vaht this runs under, and runs until it is
    /// closed.
    ///
    /// # Errors
    ///
    /// Returns why vaht cannot be reached, or the window cannot open.
    pub fn run() -> anyhow::Result<()> {
        let options = eframe::NativeOptions {
            viewport: egui::ViewportBuilder::default()
                .with_title("vaht Menus")
                .with_app_id("vaht-menus")
                .with_inner_size(WINDOW_SIZE),
            ..eframe::NativeOptions::default()
        };
        eframe::run_native(
            "vaht Menus",
            options,
            Box::new(|creation| {
                crate::fonts::install(&creation.egui_ctx);
                crate::egui_appearance::follow(&creation.egui_ctx);
                let context = creation.egui_ctx.clone();
                let link = VahtLink::connect(move || context.request_repaint())
                    .map_err(|error| format!("vaht cannot be reached: {error}"))?;
                link.send(Command::Reload);
                Ok(Box::new(Self::new(link)))
            }),
        )
        .map_err(|error| anyhow::anyhow!("the Menus window failed: {error}"))
    }
}

impl<L: Link> MenusApp<L> {
    /// Returns a window on `link`, which has not told it anything yet.
    pub fn new(link: L) -> Self {
        Self {
            link,
            model: MenusModel::default(),
            editing: None,
            pending: None,
            editings: 0,
            command_field: CommandField::default(),
            is_changed: false,
            is_restoring: false,
            reopening: None,
            import: None,
            status: Status::Loading,
            problems: Vec::new(),
        }
    }

    /// Takes what vaht has sent.
    fn take_updates(&mut self) {
        while let Some(update) = self.link.receive() {
            match update {
                Update::Reading(reading) => self.read(*reading),
                Update::Completions { line, names } => {
                    self.command_field.completions(line, names);
                }
                Update::ImportPreview(preview) => {
                    if let Some(importing) = &mut self.import {
                        importing.previewed(preview);
                    }
                }
                Update::Edited => {
                    self.status = Status::Ready;
                    self.finish_pending();
                }
                Update::Refused(message) => {
                    let pending = self.pending.take();
                    if matches!(pending, Some(Pending::Imported { .. }))
                        && let Some(importing) = &mut self.import
                    {
                        importing.previewed(Err(message));
                    } else if pending.is_some()
                        && let Some(editing) = &mut self.editing
                    {
                        editing.problem = Some(message);
                    } else {
                        self.status = Status::Refused(message);
                    }
                }
                Update::Disconnected(message) => self.status = Status::Disconnected(message),
            }
        }
    }

    /// Takes the menus vaht said.
    fn read(&mut self, reading: Reading) {
        self.model.read(MenusSaid {
            menus: reading.menus,
            built_in: reading.built_in,
            generators: reading.generators,
            toggles: reading.toggles,
            opens: reading.opens,
        });
        self.is_changed = reading.is_changed;
        self.problems = reading.problems;
        if self.status == Status::Loading {
            self.status = Status::Ready;
        }
    }

    /// Does what the editor was to do once the edit was made.
    fn finish_pending(&mut self) {
        match self.pending.take() {
            Some(Pending::Editing(name)) => {
                let item = self.editing.as_ref().and_then(|editing| editing.item);
                self.editing = self.model.draft(&name).map(|draft| {
                    let count = draft.items.len();
                    Editing {
                        item: item.filter(|at| *at < count),
                        ..Editing::new(draft)
                    }
                });
            }
            Some(Pending::Closed) => self.editing = None,
            Some(Pending::Imported { top, reopening }) => self.after_import(&top, reopening),
            None => {}
        }
    }

    /// Opens the editor on `draft`.
    fn edit(&mut self, draft: MenuDraft) {
        self.pending = None;
        self.import = None;
        self.editings += 1;
        self.editing = Some(Editing::new(draft));
    }

    /// Sends `edits`, after which the editor does `then`.
    fn send(&mut self, edits: Vec<MenuEdit>, then: Pending) {
        self.status = Status::Ready;
        self.pending = Some(then);
        self.link.send(Command::Edit(edits));
    }

    /// Does what `asked` asks of the menu being edited.
    fn act(&mut self, asked: Asked) {
        let Some(editing) = &mut self.editing else {
            return;
        };
        editing.problem = None;
        match asked {
            Asked::Apply => match editing.draft.edits(&self.model) {
                Ok(edits) => {
                    let name = edits.last().and_then(|edit| match edit {
                        MenuEdit::Set { menu, .. } => Some(menu.clone()),
                        MenuEdit::Remove { .. }
                        | MenuEdit::Rename { .. }
                        | MenuEdit::Opens { .. }
                        | MenuEdit::RestoreBuiltIn {} => None,
                    });
                    self.send(edits, Pending::Editing(name.unwrap_or_default()));
                }
                Err(problem) => editing.problem = Some(problem.to_string()),
            },
            Asked::Cancel => self.editing = None,
            Asked::Duplicate => {
                let draft = editing.draft.duplicated();
                self.edit(draft);
            }
            Asked::Remove => {
                if let Some(name) = editing.draft.original.clone() {
                    let then = if editing.draft.origin == Some(Origin::Changed) {
                        Pending::Editing(name.clone())
                    } else {
                        Pending::Closed
                    };
                    self.send(vec![MenuEdit::Remove { menu: name }], then);
                }
            }
        }
    }

    /// Takes the window's keys: closing it, and leaving the editor.
    fn take_shortcuts(&mut self, ui: &Ui) {
        crate::keyboard::close_on_shortcut(ui);
        // An open list takes Escape first.
        if !self.is_restoring
            && !egui::Popup::is_any_open(ui.ctx())
            && ui.input(|input| input.key_pressed(egui::Key::Escape))
        {
            self.editing = None;
            self.import = None;
        }
    }

    /// Draws what is above the list and the fields.
    fn top_bar(&self, ui: &mut Ui) {
        ui.label(
            "A menu you change is written to menus.toml, and then replaces vaht's own menu of \
             that name. The root menu is the one the desktop opens, the window menu a window's \
             titlebar, and the workspace menu the taskbar's workspace name.",
        );
        for problem in &self.problems {
            ui.colored_label(ui.visuals().error_fg_color, problem);
        }
    }

    /// Draws the menus; a click opens one.
    fn list(&mut self, ui: &mut Ui) {
        let mut opened = None;
        let chosen = self
            .editing
            .as_ref()
            .and_then(|editing| editing.draft.original.clone());
        for row in self.model.rows() {
            let mut words = match row.origin.note() {
                "" => row.name.clone(),
                note => format!("{} ({note})", row.name),
            };
            for action in &row.opened_by {
                // Writing to a String cannot fail.
                let _is_written = write!(words, "\nopened by {}", action.command());
            }
            let is_chosen = chosen.as_deref() == Some(row.name.as_str());
            let button = egui::Button::new(words)
                .selected(is_chosen)
                .frame_when_inactive(is_chosen)
                .wrap();
            if ui.add(button).clicked() {
                opened = self.model.draft(&row.name);
            }
        }
        if ui.button("Add menu").clicked() {
            opened = Some(MenuDraft::default());
        }
        if ui.button("Import from Fluxbox…").clicked() {
            self.start_import();
        }
        ui.separator();
        let has_own = self
            .model
            .rows()
            .iter()
            .any(|row| row.origin != Origin::BuiltIn);
        if ui
            .add_enabled(has_own, egui::Button::new("Put back every built-in menu…"))
            .clicked()
        {
            self.is_restoring = true;
        }
        if let Some(draft) = opened {
            self.edit(draft);
        }
    }

    /// Draws the buttons of the menu being edited.
    fn editor_buttons(&mut self, ui: &mut Ui) {
        let Some(editing) = &self.editing else {
            return;
        };
        let origin = editing.draft.origin;
        let mut asked = None;
        ui.horizontal(|ui| {
            let mut button = |ui: &mut Ui, words: &str, what: Asked| {
                if ui.button(words).clicked() {
                    asked = Some(what);
                }
            };
            button(ui, "Apply", Asked::Apply);
            button(ui, "Cancel", Asked::Cancel);
            if origin.is_some() {
                button(ui, "Duplicate", Asked::Duplicate);
            }
            match origin {
                Some(Origin::Own) => button(ui, "Remove menu", Asked::Remove),
                Some(Origin::Changed) => {
                    button(ui, "Put back the built-in menu", Asked::Remove);
                }
                Some(Origin::BuiltIn) | None => {}
            }
        });
        if let Some(problem) = &editing.problem {
            ui.colored_label(ui.visuals().error_fg_color, problem);
        }
        if let Some(asked) = asked {
            self.act(asked);
        }
    }

    /// Draws the fields of the menu being edited.
    fn fields(&mut self, ui: &mut Ui) {
        if self.import.is_some() {
            self.import_fields(ui);
            return;
        }
        let Some(editing) = &mut self.editing else {
            ui.weak("Pick a menu to change it, or add one.");
            return;
        };
        let draft = &mut editing.draft;
        ui.heading(match &draft.original {
            Some(name) => format!("Menu {name}"),
            None => "New menu".to_owned(),
        });
        if draft.is_built_in() {
            ui.weak(
                "This is vaht's own menu. Applying a change makes your own copy of it in \
                 menus.toml.",
            );
        }
        let of_opening = draft
            .original
            .as_deref()
            .and_then(|name| Self::opens_row(ui, &self.model, name));
        let mut is_entered = false;
        ui.horizontal(|ui| {
            let label = ui.label("Name:");
            let field = ui
                .add_enabled(
                    !draft.is_built_in(),
                    egui::TextEdit::singleline(&mut draft.name).desired_width(FIELD_WIDTH),
                )
                .labelled_by(label.id);
            if draft.original.is_none() {
                crate::keyboard::start_at(ui, &field, &format!("menu {}", self.editings));
            }
            is_entered |= crate::editing::command_field::is_entered_in(ui, &field);
        });
        ui.horizontal(|ui| {
            let label = ui.label("Title:");
            let field = ui
                .add(
                    egui::TextEdit::singleline(&mut draft.title)
                        .hint_text("none")
                        .desired_width(FIELD_WIDTH),
                )
                .labelled_by(label.id);
            is_entered |= crate::editing::command_field::is_entered_in(ui, &field);
        });
        ui.separator();
        ui.strong("Items");
        self.items(ui);
        if is_entered {
            self.act(Asked::Apply);
        }
        if let Some(of_opening) = of_opening {
            self.act_on_opening(of_opening);
        }
    }

    /// Draws which actions open the menu `name`, and returns what was asked.
    ///
    /// Each has a way to put it back and to have another open it.
    fn opens_row(ui: &mut Ui, model: &MenusModel, name: &str) -> Option<OfOpening> {
        let mut asked = None;
        ui.horizontal_wrapped(|ui| {
            let opening = model.actions_opening(name);
            if opening.is_empty() {
                ui.weak("No menu action opens this menu.");
            }
            for action in opening {
                ui.label(format!("Opened by {}.", action.command()));
                if action.name() != name
                    && ui
                        .small_button(format!(
                            "Put {} back to `{}`",
                            action.command(),
                            action.name()
                        ))
                        .clicked()
                {
                    asked = Some(OfOpening::PutBack(action));
                }
            }
            let label = ui.label("Open it with:");
            let mut action = None;
            crate::keyboard::ListItems::drop_down(
                ui,
                egui::ComboBox::from_id_salt("open with").selected_text("choose an action"),
                |ui, items| {
                    for choice in MenuAction::ALL {
                        if model.opened_by(choice) != name {
                            items.value(ui, &mut action, Some(choice), choice.command());
                        }
                    }
                },
            )
            .labelled_by(label.id);
            if let Some(action) = action {
                asked = Some(OfOpening::Open(action));
            }
        });
        asked
    }

    /// Does what `asked` asks of what an action opens.
    ///
    /// A put back is made at once; a change waits to be meant.
    fn act_on_opening(&mut self, asked: OfOpening) {
        let Some(name) = self
            .editing
            .as_ref()
            .and_then(|editing| editing.draft.original.clone())
        else {
            return;
        };
        match asked {
            OfOpening::Open(action) => {
                self.reopening = Some(Reopening { action, menu: name });
            }
            OfOpening::PutBack(action) => self.send(
                vec![MenuEdit::Opens { action, menu: None }],
                Pending::Editing(name),
            ),
        }
    }

    /// Asks, over the whole window, whether to have an action open another
    /// menu.
    fn ask_to_reopen(&mut self, ui: &Ui) {
        let Some(reopening) = &self.reopening else {
            return;
        };
        let instead = self.model.opened_by(reopening.action).to_owned();
        let command = reopening.action.command();
        let consequence = format!(
            "{command} will open `{}` instead of `{instead}`. Nothing is written until you save, \
             and Put back undoes it.",
            reopening.menu
        );
        let answer = confirm(
            ui,
            &Question {
                headline: &format!("Have {command} open `{}`?", reopening.menu),
                consequence: &consequence,
                yes: &format!("Open `{}`", reopening.menu),
                no: &format!("Keep `{instead}`"),
            },
        );
        if let Some(opens) = answer
            && let Some(reopening) = self.reopening.take()
            && opens
        {
            let menu = reopening.menu.clone();
            self.send(
                vec![MenuEdit::Opens {
                    action: reopening.action,
                    menu: Some(reopening.menu),
                }],
                Pending::Editing(menu),
            );
        }
    }

    /// Draws the items of the menu being edited, a way to add one, and the
    /// fields of the one picked.
    fn items(&mut self, ui: &mut Ui) {
        let Some(editing) = &mut self.editing else {
            return;
        };
        let count = editing.draft.items.len();
        let mut done: Option<ItemAsk> = None;
        for (at, item) in editing.draft.items.iter().enumerate() {
            ui.horizontal(|ui| {
                let is_picked = editing.item == Some(at);
                let row = egui::Button::new(format!("{}. {}", at + 1, item.summary()))
                    .selected(is_picked)
                    .frame_when_inactive(is_picked);
                if ui.add(row).clicked() {
                    done = Some(ItemAsk {
                        at,
                        what: OfItem::Pick,
                    });
                }
                // At the right edge, in the order they read.
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    for (words, enabled, what) in [
                        ("Remove", true, OfItem::Remove),
                        ("Down", at + 1 < count, OfItem::Down),
                        ("Up", at > 0, OfItem::Up),
                    ] {
                        if ui
                            .add_enabled(enabled, egui::Button::new(words).small())
                            .clicked()
                        {
                            done = Some(ItemAsk { at, what });
                        }
                    }
                });
            });
        }
        if count == 0 {
            ui.weak("The menu has no items.");
        }
        let mut added = None;
        ui.horizontal(|ui| {
            let label = ui.label("Add an item:");
            let mut form = None;
            crate::keyboard::ListItems::drop_down(
                ui,
                egui::ComboBox::from_id_salt("add item").selected_text("choose its kind"),
                |ui, items| {
                    for choice in ItemForm::CHOICES {
                        items.value(ui, &mut form, Some(choice), choice.title());
                    }
                },
            )
            .labelled_by(label.id);
            added = form;
        });
        if let Some(form) = added {
            editing.draft.items.push(ItemDraft::new(form));
            editing.item = Some(count);
        }
        if let Some(ItemAsk { at, what }) = done {
            Self::of_item(editing, at, what);
        }
        self.item_fields(ui);
    }

    /// Does what `what` asks of the item at `at`.
    fn of_item(editing: &mut Editing, at: usize, what: OfItem) {
        let items = &mut editing.draft.items;
        match what {
            OfItem::Pick => editing.item = Some(at),
            OfItem::Up if at > 0 => {
                items.swap(at, at - 1);
                editing.item = Some(at - 1);
            }
            OfItem::Down if at + 1 < items.len() => {
                items.swap(at, at + 1);
                editing.item = Some(at + 1);
            }
            OfItem::Remove => {
                items.remove(at);
                editing.item = None;
            }
            OfItem::Up | OfItem::Down => {}
        }
    }

    /// Draws the fields of the item picked.
    fn item_fields(&mut self, ui: &mut Ui) {
        let Self {
            editing,
            model,
            command_field,
            link,
            editings,
            ..
        } = self;
        let Some(editing) = editing else {
            return;
        };
        let Some(at) = editing.item else {
            return;
        };
        let Some(item) = editing.draft.items.get_mut(at) else {
            return;
        };
        ui.separator();
        ui.strong(format!("Item {}", at + 1));
        let choices = Choices {
            menus: model.names(),
            toggles: model.toggles(),
            generators: model.generators(),
            built_in: model.built_in_names().collect(),
        };
        let what = format!("item {at} of menu {editings}");
        let mut ask = |line: &str| link.send(Command::Complete(line.to_owned()));
        let typing = Typing {
            choices: &choices,
            field: command_field,
            ask: &mut ask,
            what: &what,
        };
        editor::show(ui, item, typing);
    }

    /// Asks, over the whole window, whether to put back every built-in menu.
    fn ask_to_restore(&mut self, ui: &Ui) {
        if !self.is_restoring {
            return;
        }
        let answer = confirm_restore(
            ui,
            "Put back every built-in menu?",
            "Every menu in menus.toml is taken away, and vaht's own menus are the ones in use. \
             Revert brings yours back until you save.",
        );
        if let Some(restores) = answer {
            self.is_restoring = false;
            if restores {
                self.send(vec![MenuEdit::RestoreBuiltIn {}], Pending::Closed);
            }
        }
    }

    /// Draws the window in `ui`, after taking what vaht has sent.
    pub fn show(&mut self, ui: &mut Ui) {
        self.take_updates();
        self.take_shortcuts(ui);
        crate::keyboard::follow_clicks(ui);
        crate::keyboard::step_by_arrows(ui);
        egui::Panel::top("about").show(ui, |ui| self.top_bar(ui));
        egui::Panel::bottom("actions").show(ui, |ui| {
            match actions_bar(ui, "menus.toml", &self.status, self.is_changed) {
                Some(BarAction::Save) => {
                    self.status = Status::Ready;
                    self.link.send(Command::Save);
                }
                Some(BarAction::Revert) => {
                    self.editing = None;
                    self.status = Status::Ready;
                    self.link.send(Command::Revert);
                }
                None => {}
            }
        });
        egui::Panel::left("menus")
            .resizable(true)
            .default_size(LIST_WIDTH)
            .show(ui, |ui| {
                egui::ScrollArea::vertical()
                    .id_salt("menus")
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        crate::keyboard::keep_focus_in_view(ui);
                        crate::keyboard::pane(ui);
                        self.list(ui);
                    });
            });
        if self.editing.is_some() {
            egui::Panel::bottom("menu").show(ui, |ui| self.editor_buttons(ui));
        }
        egui::CentralPanel::default().show(ui, |ui| {
            egui::ScrollArea::vertical()
                .id_salt("menu fields")
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    crate::keyboard::keep_focus_in_view(ui);
                    crate::keyboard::pane(ui);
                    self.fields(ui);
                });
        });
        self.ask_to_restore(ui);
        self.ask_to_reopen(ui);
    }
}

impl<L: Link> eframe::App for MenusApp<L> {
    fn ui(&mut self, ui: &mut Ui, _frame: &mut eframe::Frame) {
        self.show(ui);
    }
}

#[cfg(test)]
mod tests;
