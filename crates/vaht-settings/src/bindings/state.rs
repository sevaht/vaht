//! What the Bindings window holds and decides, apart from how it is drawn.
//!
//! [`Bindings`] takes what vaht says and what the user asks, and sends vaht
//! the edits; the window shows what it holds after each.

use vaht_ipc::{BindingEdit, BindingTable, KeyModePopup, PopupShow};
use vaht_settings_model::bindings::{BindingDraft, BindingsModel, TEMPLATES, Tab, TemplateDraft};

use super::link::{Command, Link, Update};
use crate::editing::Status;
use crate::editing::completion::Completion;

/// The binding being added or changed.
#[derive(Debug, Clone)]
pub(crate) struct Editing {
    /// What the fields say.
    pub(crate) draft: BindingDraft,
    /// The trigger a chord is being recorded into.
    pub(crate) recording: Option<usize>,
    /// The words that could finish the command line being typed.
    pub(crate) completion: Completion,
    /// Why the fields make no edit, or vaht refused it.
    pub(crate) problem: Option<String>,
    /// Counts the editings begun, so the window knows to show new fields.
    pub(crate) number: u64,
    /// Counts the changes to the fields' form (a trigger or a command line
    /// added or taken away), after each of which they are made anew.
    pub(crate) shape: u64,
}

/// What the buttons under the fields ask.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Asked {
    /// Make the binding say what the fields do.
    Apply,
    /// Leave it as it was.
    Cancel,
    /// Start another like it.
    Duplicate,
    /// Remove it, or have a fixed trigger do nothing.
    Remove,
}

/// A key mode being renamed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Renaming {
    /// Its name now.
    pub(crate) from: String,
    /// The name being typed.
    pub(crate) name: String,
}

/// Adding a key mode from a template, in a window of its own.
#[derive(Debug, Clone, Default)]
pub(crate) struct Templates {
    /// Whether the window is open.
    pub(crate) is_open: bool,
    /// The template picked, as typed over.
    pub(crate) draft: Option<TemplateDraft>,
    /// Counts the templates picked, so the window knows to show new fields.
    pub(crate) picks: u64,
    /// Whether a chord is being recorded for the hotkey.
    pub(crate) is_recording: bool,
    /// Whether the edits that add the template are sent and not answered.
    is_waiting: bool,
    /// Why nothing is added, or vaht refused it.
    pub(crate) problem: Option<String>,
}

/// The Bindings window's state.
#[derive(Debug)]
pub(crate) struct Bindings<L: Link> {
    /// The line to vaht.
    link: L,
    /// What vaht says is bound.
    model: BindingsModel,
    /// Counts what vaht has said, so the window knows to show the list anew.
    readings: u64,
    /// The page shown.
    tab: Tab,
    /// What the search box holds.
    search: String,
    /// The binding being added or changed.
    editing: Option<Editing>,
    /// Counts the editings begun.
    editings: u64,
    /// Whether the editor's edits are sent and not yet answered.
    is_applying: bool,
    /// Whether there are changes not written.
    is_changed: bool,
    /// The key mode being renamed.
    renaming: Option<Renaming>,
    /// Adding a key mode from a template.
    templates: Templates,
    /// How things are with vaht.
    status: Status,
    /// What vaht could not use of its configuration files and left out.
    problems: Vec<String>,
}

impl<L: Link> Bindings<L> {
    /// Returns the state of a window on `link`, which has not told it
    /// anything yet.
    pub(crate) fn new(link: L) -> Self {
        Self {
            link,
            model: BindingsModel::default(),
            readings: 0,
            tab: Tab::default(),
            search: String::new(),
            editing: None,
            editings: 0,
            is_applying: false,
            is_changed: false,
            renaming: None,
            templates: Templates::default(),
            status: Status::Loading,
            problems: Vec::new(),
        }
    }

    /// Returns what vaht says is bound.
    pub(crate) const fn model(&self) -> &BindingsModel {
        &self.model
    }

    /// Returns how many times vaht has said what is bound.
    pub(crate) const fn readings(&self) -> u64 {
        self.readings
    }

    /// Returns the page shown.
    pub(crate) const fn tab(&self) -> Tab {
        self.tab
    }

    /// Returns what the search box holds.
    pub(crate) fn search(&self) -> &str {
        &self.search
    }

    /// Returns the binding being edited, if one is.
    pub(crate) const fn editing(&self) -> Option<&Editing> {
        self.editing.as_ref()
    }

    /// Returns the fields of the binding being edited, to change, if one is.
    pub(crate) fn draft_mut(&mut self) -> Option<&mut BindingDraft> {
        self.editing.as_mut().map(|editing| &mut editing.draft)
    }

    /// Returns the key mode being renamed, if one is.
    pub(crate) const fn renaming(&self) -> Option<&Renaming> {
        self.renaming.as_ref()
    }

    /// Returns adding a key mode from a template.
    pub(crate) const fn templates(&self) -> &Templates {
        &self.templates
    }

    /// Returns how things are with vaht.
    pub(crate) const fn status(&self) -> &Status {
        &self.status
    }

    /// Returns whether there are changes not written.
    pub(crate) const fn is_changed(&self) -> bool {
        self.is_changed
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
            Update::Reading {
                tables,
                popups,
                is_changed,
                problems,
            } => {
                self.model.read(tables, popups);
                self.model.search(&self.search);
                self.readings += 1;
                self.is_changed = is_changed;
                self.problems = problems;
                if self.status == Status::Loading {
                    self.status = Status::Ready;
                }
            }
            Update::Edited => {
                self.status = Status::Ready;
                if std::mem::take(&mut self.templates.is_waiting) {
                    self.templates = Templates::default();
                }
                if std::mem::take(&mut self.is_applying) {
                    self.editing = None;
                }
            }
            Update::Refused(message) => {
                if std::mem::take(&mut self.templates.is_waiting) {
                    self.templates.problem = Some(message);
                } else if std::mem::take(&mut self.is_applying)
                    && let Some(editing) = &mut self.editing
                {
                    editing.problem = Some(message);
                } else {
                    self.status = Status::Refused(message);
                }
            }
            Update::Recorded(name) => self.recorded(name),
            Update::Completions { line, names } => {
                if let Some(editing) = &mut self.editing {
                    editing.completion.answered(line, names);
                }
            }
            Update::Disconnected(message) => self.status = Status::Disconnected(message),
        }
    }

    /// Puts the chord `name` recorded into the field that asked for it.
    fn recorded(&mut self, name: Option<String>) {
        if std::mem::take(&mut self.templates.is_recording) {
            if let (Some(name), Some(draft)) = (name, &mut self.templates.draft) {
                draft.hotkey = name;
            }
            return;
        }
        let Some(editing) = &mut self.editing else {
            return;
        };
        let at = editing.recording.take();
        if let (Some(name), Some(trigger)) =
            (name, at.and_then(|at| editing.draft.triggers.get_mut(at)))
        {
            *trigger = name;
        }
    }

    /// Shows `tab`, leaving the binding being edited.
    pub(crate) fn show_tab(&mut self, tab: Tab) {
        if tab != self.tab {
            self.tab = tab;
            self.editing = None;
        }
    }

    /// Shows the tab `steps` after the one shown, going round.
    pub(crate) fn step_tab(&mut self, steps: usize) {
        self.show_tab(self.tab.after(steps));
    }

    /// Shows the bindings that `words` find.
    pub(crate) fn search_for(&mut self, words: &str) {
        words.clone_into(&mut self.search);
        self.model.search(words);
    }

    /// Opens the editor on `draft`.
    pub(crate) fn edit(&mut self, draft: BindingDraft) {
        self.is_applying = false;
        self.editings += 1;
        self.editing = Some(Editing {
            draft: self.model.with_popup(draft),
            recording: None,
            completion: Completion::default(),
            problem: None,
            number: self.editings,
            shape: 0,
        });
    }

    /// Opens the editor on the binding of `table` at `trigger`, if it is
    /// listed.
    pub(crate) fn open(&mut self, table: &BindingTable, trigger: &str) {
        let draft = self
            .model
            .groups(self.tab)
            .iter()
            .filter(|group| group.table == table)
            .flat_map(|group| &group.rows)
            .find(|row| row.binding.trigger == trigger)
            .map(|row| BindingDraft::of(table.clone(), row.binding));
        if let Some(draft) = draft {
            self.edit(draft);
        }
    }

    /// Opens the editor on a new binding of `table`.
    pub(crate) fn add(&mut self, table: BindingTable) {
        self.edit(BindingDraft::new(table));
    }

    /// Changes the form of the binding's fields through `edit`; they are
    /// made anew.
    pub(crate) fn reshape(&mut self, edit: impl FnOnce(&mut BindingDraft)) {
        if let Some(editing) = &mut self.editing {
            edit(&mut editing.draft);
            editing.shape += 1;
            if editing
                .recording
                .is_some_and(|at| at >= editing.draft.triggers.len())
            {
                editing.recording = None;
            }
        }
    }

    /// Takes the next chord pressed into the trigger at `at`.
    pub(crate) fn record(&mut self, at: usize) {
        if let Some(editing) = &mut self.editing {
            editing.recording = Some(at);
            self.link.send(Command::Record);
        }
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

    /// Sends `edits`, which are not the editor's to wait for.
    fn send(&mut self, edits: Vec<BindingEdit>) {
        self.status = Status::Ready;
        self.link.send(Command::Edit(edits));
    }

    /// Does what `asked` asks of the binding being edited.
    pub(crate) fn act(&mut self, asked: Asked) {
        let Some(editing) = &mut self.editing else {
            return;
        };
        match asked {
            Asked::Apply => {
                let bound = self.model.triggers(&editing.draft.table);
                match editing.draft.edits(&bound) {
                    Ok(edits) => {
                        editing.problem = None;
                        self.is_applying = true;
                        self.send(edits);
                    }
                    Err(problem) => editing.problem = Some(problem.to_string()),
                }
            }
            Asked::Cancel => self.editing = None,
            Asked::Duplicate => {
                let draft = editing.draft.duplicated();
                self.edit(draft);
            }
            Asked::Remove => {
                let Some(trigger) = editing.draft.original.clone() else {
                    return;
                };
                let table = editing.draft.table.clone();
                self.editing = None;
                self.send(vec![BindingEdit::Remove { table, trigger }]);
            }
        }
    }

    /// Gives the popup of the key mode `mode` the title `typed`; none if it
    /// is blank.
    pub(crate) fn set_popup_title(&mut self, mode: &str, typed: &str) {
        let popup = self.model.popup(mode);
        let title = Some(typed.trim())
            .filter(|title| !title.is_empty())
            .map(str::to_owned);
        if title != popup.title {
            self.send(vec![BindingEdit::SetPopup {
                mode: mode.to_owned(),
                popup: KeyModePopup { title, ..popup },
            }]);
        }
    }

    /// Has the popup of the key mode `mode` show as `show` says.
    pub(crate) fn set_popup_show(&mut self, mode: &str, show: Option<PopupShow>) {
        let popup = self.model.popup(mode);
        if show != popup.show {
            self.send(vec![BindingEdit::SetPopup {
                mode: mode.to_owned(),
                popup: KeyModePopup { show, ..popup },
            }]);
        }
    }

    /// Starts renaming the key mode `mode`.
    pub(crate) fn start_renaming(&mut self, mode: &str) {
        self.renaming = Some(Renaming {
            from: mode.to_owned(),
            name: mode.to_owned(),
        });
    }

    /// Takes `typed` as the new name of the key mode being renamed.
    pub(crate) fn type_new_name(&mut self, typed: &str) {
        if let Some(renaming) = &mut self.renaming {
            typed.clone_into(&mut renaming.name);
        }
    }

    /// Renames the key mode being renamed to the name typed, unless it is
    /// blank.
    pub(crate) fn rename(&mut self) {
        let Some(renaming) = &self.renaming else {
            return;
        };
        let to = renaming.name.trim().to_owned();
        if to.is_empty() {
            return;
        }
        let from = renaming.from.clone();
        self.renaming = None;
        self.send(vec![BindingEdit::RenameMode { from, to }]);
    }

    /// Leaves the key mode being renamed as it is.
    pub(crate) fn keep_name(&mut self) {
        self.renaming = None;
    }

    /// Removes the key mode `mode`.
    pub(crate) fn remove_mode(&mut self, mode: &str) {
        self.send(vec![BindingEdit::RemoveMode {
            mode: mode.to_owned(),
        }]);
    }

    /// Returns whether a key mode named `typed` can be added: it has a name
    /// no other has.
    pub(crate) fn can_add_mode(&self, typed: &str) -> bool {
        let mode = typed.trim();
        !mode.is_empty() && !self.model.modes().contains(&mode)
    }

    /// Adds a key mode named `typed`, if one can be; returns whether it was.
    pub(crate) fn add_mode(&mut self, typed: &str) -> bool {
        if !self.can_add_mode(typed) {
            return false;
        }
        self.send(vec![BindingEdit::AddMode {
            mode: typed.trim().to_owned(),
        }]);
        true
    }

    /// Opens the window that adds a key mode from a template, with nothing
    /// picked.
    pub(crate) fn open_templates(&mut self) {
        self.templates = Templates {
            is_open: true,
            ..Templates::default()
        };
    }

    /// Picks the template at `at` of [`TEMPLATES`].
    pub(crate) fn pick_template(&mut self, at: usize) {
        let Some(template) = TEMPLATES.get(at) else {
            return;
        };
        let is_picked = self
            .templates
            .draft
            .as_ref()
            .is_some_and(|draft| std::ptr::eq(draft.template, template));
        if is_picked {
            return;
        }
        let modes = self.model.modes();
        self.templates.draft = Some(TemplateDraft::of(template, &modes));
        self.templates.picks += 1;
        self.templates.is_recording = false;
        self.templates.problem = None;
    }

    /// Returns the template picked, to change, if one is.
    pub(crate) fn template_mut(&mut self) -> Option<&mut TemplateDraft> {
        self.templates.draft.as_mut()
    }

    /// Takes the next chord pressed as the template's hotkey.
    pub(crate) fn record_hotkey(&mut self) {
        self.templates.is_recording = true;
        self.link.send(Command::Record);
    }

    /// Adds the template picked, all of it or none.
    pub(crate) fn add_template(&mut self) {
        let Some(draft) = &self.templates.draft else {
            return;
        };
        let modes = self.model.modes();
        let bound = self.model.triggers(&BindingTable::Keys);
        match draft.edits(&modes, &bound) {
            Ok(edits) => {
                self.templates.problem = None;
                self.templates.is_waiting = true;
                self.send(edits);
            }
            Err(problem) => self.templates.problem = Some(problem.to_string()),
        }
    }

    /// Closes the window of templates without adding.
    pub(crate) fn close_templates(&mut self) {
        self.templates = Templates::default();
    }

    /// Replaces every binding with vaht's own.
    pub(crate) fn restore(&mut self) {
        self.editing = None;
        self.send(vec![BindingEdit::RestoreBuiltIn {}]);
    }

    /// Writes the changes into `bindings.toml`.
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
