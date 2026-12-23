//! What the Menus window holds and decides, apart from how it is drawn.
//!
//! [`Menus`] takes what vaht says and what the user asks, and sends vaht the
//! edits; the window shows what it holds after each.

use std::fmt::Write as _;

use vaht_ipc::{MenuAction, MenuEdit, MenuImportPreview};
use vaht_settings_model::menus::{
    ItemDraft, ItemForm, MenuDraft, MenuRow, MenusModel, MenusSaid, Origin,
};

use super::link::{Command, Link, Reading, Update};
use crate::editing::Status;
use crate::editing::completion::Completion;

/// What the top menu of an import is called unless the user says otherwise.
pub(crate) const DEFAULT_IMPORT_NAME: &str = "fluxbox";

/// The menu being added or changed.
#[derive(Debug, Clone)]
pub(crate) struct Editing {
    /// What the fields say.
    pub(crate) draft: MenuDraft,
    /// The item whose fields are shown.
    pub(crate) item: Option<usize>,
    /// The words that could finish the command line being typed.
    pub(crate) completion: Completion,
    /// Why the fields make no menu, or vaht refused it.
    pub(crate) problem: Option<String>,
    /// Counts the editings begun, so the window knows to show new fields.
    pub(crate) number: u64,
    /// Counts the changes to the form of the item's fields (another item
    /// picked, its kind changed, a command line added or taken away), after
    /// each of which they are made anew.
    pub(crate) shape: u64,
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

/// An action to be given another menu to open, which waits to be meant.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Reopening {
    /// The action.
    pub(crate) action: MenuAction,
    /// The menu it is to open.
    pub(crate) menu: String,
}

/// What the buttons under the fields ask.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Asked {
    /// Make the menu say what the fields do.
    Apply,
    /// Leave it as it was.
    Cancel,
    /// Start another like it.
    Duplicate,
    /// Remove it, or put the built-in one back.
    Remove,
}

/// What is asked of an item.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum OfItem {
    /// Show its fields.
    Pick,
    /// Put it before the one above.
    Up,
    /// Put it after the one below.
    Down,
    /// Take it out.
    Remove,
}

/// A Fluxbox menu file being imported.
#[derive(Debug, Clone)]
pub(crate) struct Importing {
    /// The file typed; the default one if empty.
    pub(crate) file: String,
    /// What the top menu is to be called.
    pub(crate) name: String,
    /// What importing would add, or why the file cannot be read; none
    /// before it is asked for.
    pub(crate) preview: Option<Result<MenuImportPreview, String>>,
    /// Whether the preview is being read.
    pub(crate) is_reading: bool,
    /// Whether the top menu is then to be opened by `root-menu`.
    pub(crate) is_root: bool,
    /// Counts the imports begun, so the window knows to show new fields.
    pub(crate) number: u64,
}

/// The Menus window's state.
#[derive(Debug)]
pub(crate) struct Menus<L: Link> {
    /// The line to vaht.
    link: L,
    /// The menus vaht says.
    model: MenusModel,
    /// Counts what vaht has said, so the window knows to show the list anew.
    readings: u64,
    /// The menu being added or changed.
    editing: Option<Editing>,
    /// What was sent and not answered.
    pending: Option<Pending>,
    /// Counts the editings and imports begun.
    editings: u64,
    /// Whether there are changes not written.
    is_changed: bool,
    /// The action being asked about giving another menu to open.
    reopening: Option<Reopening>,
    /// The Fluxbox menu file being imported.
    import: Option<Importing>,
    /// How things are with vaht.
    status: Status,
    /// What vaht could not use of its configuration files.
    problems: Vec<String>,
}

/// Returns what the list of menus says of `row`: its name, where it is from,
/// and the actions the file has open it, a line each.
pub(crate) fn row_words(row: &MenuRow) -> String {
    let mut words = match row.origin.note() {
        "" => row.name.clone(),
        note => format!("{} ({note})", row.name),
    };
    for action in &row.opened_by {
        // Writing to a String cannot fail.
        let _is_written = write!(words, "\nopened by {}", action.command());
    }
    words
}

impl<L: Link> Menus<L> {
    /// Returns the state of a window on `link`, which has not told it
    /// anything yet.
    pub(crate) fn new(link: L) -> Self {
        Self {
            link,
            model: MenusModel::default(),
            readings: 0,
            editing: None,
            pending: None,
            editings: 0,
            is_changed: false,
            reopening: None,
            import: None,
            status: Status::Loading,
            problems: Vec::new(),
        }
    }

    /// Returns the menus vaht says.
    pub(crate) const fn model(&self) -> &MenusModel {
        &self.model
    }

    /// Returns how many times vaht has said what the menus are.
    pub(crate) const fn readings(&self) -> u64 {
        self.readings
    }

    /// Returns the menu being edited, if one is.
    pub(crate) const fn editing(&self) -> Option<&Editing> {
        self.editing.as_ref()
    }

    /// Returns the fields of the menu being edited, to change, if one is.
    pub(crate) fn draft_mut(&mut self) -> Option<&mut MenuDraft> {
        self.editing.as_mut().map(|editing| &mut editing.draft)
    }

    /// Returns the fields of the item picked, to change, if one is.
    pub(crate) fn item_mut(&mut self) -> Option<&mut ItemDraft> {
        let editing = self.editing.as_mut()?;
        editing.draft.items.get_mut(editing.item?)
    }

    /// Returns the action being asked about giving another menu to open.
    pub(crate) const fn reopening(&self) -> Option<&Reopening> {
        self.reopening.as_ref()
    }

    /// Returns the Fluxbox menu file being imported, if one is.
    pub(crate) const fn importing(&self) -> Option<&Importing> {
        self.import.as_ref()
    }

    /// Returns how things are with vaht.
    pub(crate) const fn status(&self) -> &Status {
        &self.status
    }

    /// Returns whether there are changes not written.
    pub(crate) const fn is_changed(&self) -> bool {
        self.is_changed
    }

    /// Returns whether any menu is the file's, so that there is something to
    /// put back.
    pub(crate) fn has_own(&self) -> bool {
        self.model
            .rows()
            .iter()
            .any(|row| row.origin != Origin::BuiltIn)
    }

    /// Returns what vaht could not use of its configuration files.
    pub(crate) fn problems(&self) -> &[String] {
        &self.problems
    }

    /// Takes everything vaht has sent; returns whether anything was.
    pub(crate) fn take_updates(&mut self) -> bool {
        let mut is_any = false;
        while let Some(update) = self.link.receive() {
            self.take(update);
            is_any = true;
        }
        is_any
    }

    /// Takes `update`.
    fn take(&mut self, update: Update) {
        match update {
            Update::Reading(reading) => self.read(*reading),
            Update::Completions { line, names } => {
                if let Some(editing) = &mut self.editing {
                    editing.completion.answered(line, names);
                }
            }
            Update::ImportPreview(preview) => {
                if let Some(importing) = &mut self.import {
                    importing.is_reading = false;
                    importing.preview = Some(preview);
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
                    importing.preview = Some(Err(message));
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

    /// Takes the menus vaht said.
    fn read(&mut self, reading: Reading) {
        self.model.read(MenusSaid {
            menus: reading.menus,
            built_in: reading.built_in,
            generators: reading.generators,
            toggles: reading.toggles,
            opens: reading.opens,
        });
        self.readings += 1;
        self.is_changed = reading.is_changed;
        self.problems = reading.problems;
        if self.status == Status::Loading {
            self.status = Status::Ready;
        }
    }

    /// Does what the editor was to do once the edit was made.
    fn finish_pending(&mut self) {
        match self.pending.take() {
            Some(Pending::Editing(name)) => self.keep_editing(&name),
            Some(Pending::Closed) => self.editing = None,
            Some(Pending::Imported { top, reopening }) => {
                self.import = None;
                if let Some(draft) = self.model.draft(&top) {
                    self.edit(draft);
                }
                if reopening.is_some() {
                    self.reopening = reopening;
                }
            }
            None => {}
        }
    }

    /// Goes on editing the menu `name` as vaht now says it is, with the same
    /// item picked; the item's fields are made anew only if vaht changed it.
    fn keep_editing(&mut self, name: &str) {
        let Some(draft) = self.model.draft(name) else {
            self.editing = None;
            return;
        };
        let Some(editing) = &mut self.editing else {
            return;
        };
        let count = draft.items.len();
        if draft.items != editing.draft.items {
            editing.shape += 1;
        }
        editing.item = editing.item.filter(|at| *at < count);
        editing.draft = draft;
    }

    /// Opens the editor on `draft`.
    fn edit(&mut self, draft: MenuDraft) {
        self.pending = None;
        self.import = None;
        self.editings += 1;
        self.editing = Some(Editing {
            draft,
            item: None,
            completion: Completion::default(),
            problem: None,
            number: self.editings,
            shape: 0,
        });
    }

    /// Opens the editor on the menu `name`, if there is one.
    pub(crate) fn open(&mut self, name: &str) {
        if let Some(draft) = self.model.draft(name) {
            self.edit(draft);
        }
    }

    /// Opens the editor on a new menu.
    pub(crate) fn add_menu(&mut self) {
        self.edit(MenuDraft::default());
    }

    /// Leaves the menu being edited, or the import, as it is.
    pub(crate) fn leave(&mut self) {
        self.editing = None;
        self.import = None;
    }

    /// Sends `edits`, after which the editor does `then`.
    fn send(&mut self, edits: Vec<MenuEdit>, then: Pending) {
        self.status = Status::Ready;
        self.pending = Some(then);
        self.link.send(Command::Edit(edits));
    }

    /// Does what `asked` asks of the menu being edited.
    pub(crate) fn act(&mut self, asked: Asked) {
        let Some(editing) = &mut self.editing else {
            return;
        };
        editing.problem = None;
        match asked {
            Asked::Apply => match editing.draft.edits(&self.model) {
                Ok(edits) => {
                    let name = edits.iter().rev().find_map(|edit| match edit {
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

    /// Does what `what` asks of the item at `at`.
    pub(crate) fn of_item(&mut self, at: usize, what: OfItem) {
        let Some(editing) = &mut self.editing else {
            return;
        };
        // The fields stay as they are while the item they show is picked:
        // moving it changes only where it is.
        let is_same_item = what != OfItem::Remove && editing.item == Some(at);
        let items = &mut editing.draft.items;
        let picked = match what {
            OfItem::Pick if at < items.len() => Some(at),
            OfItem::Up if at > 0 && at < items.len() => {
                items.swap(at, at - 1);
                Some(at - 1)
            }
            OfItem::Down if at + 1 < items.len() => {
                items.swap(at, at + 1);
                Some(at + 1)
            }
            OfItem::Remove if at < items.len() => {
                items.remove(at);
                None
            }
            OfItem::Pick | OfItem::Up | OfItem::Down | OfItem::Remove => return,
        };
        editing.item = picked;
        if !is_same_item {
            editing.shape += 1;
        }
    }

    /// Moves the item picked up a place, or down: `what` is
    /// [`OfItem::Up`] or [`OfItem::Down`].
    pub(crate) fn move_picked(&mut self, what: OfItem) {
        if let Some(at) = self.editing.as_ref().and_then(|editing| editing.item) {
            self.of_item(at, what);
        }
    }

    /// Adds an item of `form` at the end, and picks it.
    pub(crate) fn add_item(&mut self, form: ItemForm) {
        if let Some(editing) = &mut self.editing {
            editing.draft.items.push(ItemDraft::new(form));
            editing.item = Some(editing.draft.items.len() - 1);
            editing.shape += 1;
        }
    }

    /// Changes the form of the picked item's fields through `edit` (its
    /// kind, or a command line added or taken away); they are made anew.
    pub(crate) fn reshape_item(&mut self, edit: impl FnOnce(&mut ItemDraft)) {
        let Some(editing) = &mut self.editing else {
            return;
        };
        if let Some(item) = editing.item.and_then(|at| editing.draft.items.get_mut(at)) {
            edit(item);
            editing.shape += 1;
        }
    }

    /// Makes the picked item one of `form`, keeping what the forms share.
    pub(crate) fn set_item_form(&mut self, form: ItemForm) {
        self.reshape_item(|item| {
            if item.form != form {
                *item = item.as_form(form);
            }
        });
    }

    /// Asks vaht what could finish `line`, if it was not asked already.
    pub(crate) fn complete(&mut self, line: &str) {
        if let Some(line) = self
            .editing
            .as_mut()
            .and_then(|editing| editing.completion.typed(line))
        {
            self.link.send(Command::Complete(line));
        }
    }

    /// Asks whether `action` is to open the menu being edited; nothing is
    /// sent until that is meant.
    pub(crate) fn ask_to_open(&mut self, action: MenuAction) {
        if let Some(menu) = self
            .editing
            .as_ref()
            .and_then(|editing| editing.draft.original.clone())
        {
            self.reopening = Some(Reopening { action, menu });
        }
    }

    /// Takes the answer to whether the action asked about is to open another
    /// menu: `opens`.
    pub(crate) fn answer_reopening(&mut self, opens: bool) {
        let Some(reopening) = self.reopening.take() else {
            return;
        };
        if opens {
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

    /// Has `action` open its own menu again.
    pub(crate) fn put_back(&mut self, action: MenuAction) {
        let Some(name) = self
            .editing
            .as_ref()
            .and_then(|editing| editing.draft.original.clone())
        else {
            return;
        };
        self.send(
            vec![MenuEdit::Opens { action, menu: None }],
            Pending::Editing(name),
        );
    }

    /// Opens the import of a Fluxbox menu file, in place of the menu being
    /// edited.
    pub(crate) fn start_import(&mut self) {
        self.editing = None;
        self.pending = None;
        self.editings += 1;
        self.import = Some(Importing {
            file: String::new(),
            name: DEFAULT_IMPORT_NAME.to_owned(),
            preview: None,
            is_reading: false,
            is_root: false,
            number: self.editings,
        });
    }

    /// Takes `typed` as the file to import; what was previewed is dropped.
    pub(crate) fn type_import_file(&mut self, typed: &str) {
        if let Some(importing) = &mut self.import
            && importing.file != typed
        {
            typed.clone_into(&mut importing.file);
            importing.preview = None;
        }
    }

    /// Takes `typed` as what the top menu is to be called; what was
    /// previewed is dropped.
    pub(crate) fn type_import_name(&mut self, typed: &str) {
        if let Some(importing) = &mut self.import
            && importing.name != typed
        {
            typed.clone_into(&mut importing.name);
            importing.preview = None;
        }
    }

    /// Takes whether the top menu is then to be opened by `root-menu`.
    pub(crate) fn set_import_root(&mut self, is_root: bool) {
        if let Some(importing) = &mut self.import {
            importing.is_root = is_root;
        }
    }

    /// Asks vaht what importing the file would add.
    pub(crate) fn preview_import(&mut self) {
        let Some(importing) = &mut self.import else {
            return;
        };
        importing.preview = None;
        importing.is_reading = true;
        let name = importing.name.trim();
        self.link.send(Command::PreviewImport {
            file: importing.file.clone(),
            name: if name.is_empty() {
                DEFAULT_IMPORT_NAME.to_owned()
            } else {
                name.to_owned()
            },
        });
    }

    /// Adds the menus previewed, all of them or none.
    pub(crate) fn add_import(&mut self) {
        let Some(Some(Ok(preview))) = self.import.as_ref().map(|importing| &importing.preview)
        else {
            return;
        };
        let edits = preview
            .menus
            .iter()
            .map(|menu| MenuEdit::Set {
                menu: menu.menu.clone(),
                title: menu.title.clone(),
                items: menu.items.clone(),
            })
            .collect();
        let is_root = self
            .import
            .as_ref()
            .is_some_and(|importing| importing.is_root);
        let reopening = is_root.then(|| Reopening {
            action: MenuAction::Root,
            menu: preview.top.clone(),
        });
        let then = Pending::Imported {
            top: preview.top.clone(),
            reopening,
        };
        self.send(edits, then);
    }

    /// Puts back every built-in menu.
    pub(crate) fn restore(&mut self) {
        self.send(vec![MenuEdit::RestoreBuiltIn {}], Pending::Closed);
    }

    /// Writes the changes into `menus.toml`.
    pub(crate) fn save(&mut self) {
        self.status = Status::Ready;
        self.link.send(Command::Save);
    }

    /// Drops the changes.
    pub(crate) fn revert(&mut self) {
        self.editing = None;
        self.status = Status::Ready;
        self.link.send(Command::Revert);
    }
}

#[cfg(test)]
mod tests;
