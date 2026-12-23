//! What the Window rules window holds and decides, apart from how it is drawn.
//!
//! [`Rules`] takes what vaht says and what the user asks, and sends vaht the
//! edits; the window shows what it holds after each.

use serde_json::Value;
use vaht_ipc::RuleEdit;
use vaht_settings_model::rules::{MatcherDraft, RuleDraft, RulesModel, TextMatch};

use super::link::{Command, Link, OpenWindow, Update};
use crate::editing::Status;

/// The rule being edited.
#[derive(Debug, Clone)]
pub(crate) struct Editing {
    /// What the fields say.
    pub(crate) draft: RuleDraft,
    /// The rule as it was opened, or last applied; none for a new one.
    opened: Option<Value>,
    /// Why the fields make no rule, or vaht refused it.
    pub(crate) problem: Option<String>,
    /// Counts the editings begun, so the window knows to show new fields.
    pub(crate) number: u64,
}

/// An edit sent and not yet answered, by what the editor does once it is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Pending {
    /// Keep editing the rule, which is then at this place.
    At(usize),
    /// The rule is gone.
    Removed,
}

/// What the buttons under the fields ask.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Asked {
    /// Make the rule say what the fields do.
    Apply,
    /// Leave it as it was.
    Cancel,
    /// Start another like it.
    Duplicate,
    /// Put it before the one above.
    Up,
    /// Put it after the one below.
    Down,
    /// Remove it.
    Remove,
}

/// Picking a window by a click, for a rule's conditions.
#[derive(Debug, Default, Clone)]
pub(crate) struct Picking {
    /// Whether vaht is waiting for the click.
    pub(crate) is_waiting: bool,
    /// The window last picked, whose title may be used too.
    pub(crate) picked: Option<OpenWindow>,
}

/// The Window rules window's state.
#[derive(Debug)]
pub(crate) struct Rules<L: Link> {
    /// The line to vaht.
    link: L,
    /// The rules vaht says.
    model: RulesModel,
    /// The windows open now.
    windows: Vec<OpenWindow>,
    /// The rule being added or changed.
    editing: Option<Editing>,
    /// What was sent and not answered.
    pending: Option<Pending>,
    /// Counts the editings begun.
    editings: u64,
    /// Whether there are changes not written.
    is_changed: bool,
    /// A window being picked by a click.
    picking: Picking,
    /// How things are with vaht.
    status: Status,
    /// What vaht could not use of its configuration files.
    problems: Vec<String>,
}

impl<L: Link> Rules<L> {
    /// Returns the state of a window on `link`, which has not told it anything
    /// yet.
    pub(crate) fn new(link: L) -> Self {
        Self {
            link,
            model: RulesModel::default(),
            windows: Vec::new(),
            editing: None,
            pending: None,
            editings: 0,
            is_changed: false,
            picking: Picking::default(),
            status: Status::Loading,
            problems: Vec::new(),
        }
    }

    /// Returns the rules vaht says.
    pub(crate) const fn model(&self) -> &RulesModel {
        &self.model
    }

    /// Returns the windows open now.
    pub(crate) fn windows(&self) -> &[OpenWindow] {
        &self.windows
    }

    /// Returns the rule being edited, if one is.
    pub(crate) const fn editing(&self) -> Option<&Editing> {
        self.editing.as_ref()
    }

    /// Returns the fields of the rule being edited, to change, if one is.
    pub(crate) fn draft_mut(&mut self) -> Option<&mut RuleDraft> {
        self.editing.as_mut().map(|editing| &mut editing.draft)
    }

    /// Returns where the rule being edited is, if it is one of vaht's.
    pub(crate) fn editing_at(&self) -> Option<usize> {
        self.editing.as_ref().and_then(|editing| editing.draft.at)
    }

    /// Returns the picking of a window.
    pub(crate) const fn picking(&self) -> &Picking {
        &self.picking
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
                rules,
                is_changed,
                problems,
            } => {
                self.model.read(rules);
                self.is_changed = is_changed;
                self.problems = problems;
                if self.status == Status::Loading {
                    self.status = Status::Ready;
                }
                self.close_if_moved();
            }
            Update::Windows(windows) => self.windows = windows,
            Update::Asked(app_id) => self.edit(RuleDraft::new(&app_id)),
            Update::Picked(window) => self.take_picked(window),
            Update::Edited => {
                self.status = Status::Ready;
                match self.pending.take() {
                    Some(Pending::At(at)) => {
                        if let Some(editing) = &mut self.editing {
                            editing.draft.at = Some(at);
                            editing.opened = self.model.rule(at).cloned();
                        }
                    }
                    Some(Pending::Removed) => self.editing = None,
                    None => {}
                }
            }
            Update::Refused(message) => {
                self.picking.is_waiting = false;
                if self.pending.take().is_some()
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

    /// Closes the editor if the rule it is on is no longer where it was.
    ///
    /// That happens when another hand changed the rules.
    fn close_if_moved(&mut self) {
        let is_moved = self.pending.is_none()
            && self.editing.as_ref().is_some_and(|editing| {
                editing
                    .draft
                    .at
                    .is_some_and(|at| self.model.rule(at) != editing.opened.as_ref())
            });
        if is_moved {
            self.editing = None;
        }
    }

    /// Takes the window picked, if one was: its application is what the rule
    /// matches, exactly.
    fn take_picked(&mut self, window: Option<OpenWindow>) {
        self.picking.is_waiting = false;
        let Some(window) = window else {
            return;
        };
        if let Some(editing) = &mut self.editing
            && let MatcherDraft::Fields(fields) = &mut editing.draft.matcher
        {
            fields.app_id = TextMatch {
                text: window.app_id.clone(),
                is_regex: false,
            };
            self.picking.picked = Some(window);
        }
    }

    /// Opens the rule at `at` in the editor.
    pub(crate) fn open(&mut self, at: usize) {
        if let Some(draft) = self.model.draft(at) {
            self.edit(draft);
        }
    }

    /// Opens the editor on a new rule.
    pub(crate) fn add(&mut self) {
        self.edit(RuleDraft::new(""));
    }

    /// Opens the editor on `draft`.
    fn edit(&mut self, draft: RuleDraft) {
        self.pending = None;
        self.picking = Picking::default();
        self.editings += 1;
        self.editing = Some(Editing {
            opened: draft.at.and_then(|at| self.model.rule(at).cloned()),
            draft,
            problem: None,
            number: self.editings,
        });
    }

    /// Makes the rule match the application of the open window at `at` of
    /// [`Rules::windows`], exactly.
    pub(crate) fn take_application_of(&mut self, at: usize) {
        let Some(window) = self.windows.get(at) else {
            return;
        };
        if let Some(editing) = &mut self.editing
            && let MatcherDraft::Fields(fields) = &mut editing.draft.matcher
        {
            fields.app_id = TextMatch {
                text: window.app_id.clone(),
                is_regex: false,
            };
        }
    }

    /// Makes the rule match the title of the window picked, exactly.
    pub(crate) fn use_picked_title(&mut self) {
        let Some(window) = &self.picking.picked else {
            return;
        };
        if let Some(editing) = &mut self.editing
            && let MatcherDraft::Fields(fields) = &mut editing.draft.matcher
        {
            fields.title = TextMatch {
                text: window.title.clone(),
                is_regex: false,
            };
        }
    }

    /// Asks vaht to have a window picked by a click.
    pub(crate) fn pick(&mut self) {
        self.picking.is_waiting = true;
        self.link.send(Command::Pick);
    }

    /// Sends `edit`, after which the editor does `then`.
    fn send(&mut self, edit: RuleEdit, then: Pending) {
        self.status = Status::Ready;
        self.pending = Some(then);
        self.link.send(Command::Edit(vec![edit]));
    }

    /// Does what `asked` asks of the rule being edited.
    pub(crate) fn act(&mut self, asked: Asked) {
        let Some(editing) = &mut self.editing else {
            return;
        };
        editing.problem = None;
        let at = editing.draft.at;
        let count = self.model.count();
        match asked {
            Asked::Apply => match editing.draft.edit() {
                Ok(edit) => self.send(edit, Pending::At(at.unwrap_or(count))),
                Err(problem) => editing.problem = Some(problem),
            },
            Asked::Cancel => self.editing = None,
            Asked::Duplicate => {
                let draft = editing.draft.duplicated();
                self.edit(draft);
            }
            Asked::Up => {
                if let Some(from) = at.filter(|at| *at > 0) {
                    self.send(RuleEdit::Move { from, to: from - 1 }, Pending::At(from - 1));
                }
            }
            Asked::Down => {
                if let Some(from) = at.filter(|at| at + 1 < count) {
                    self.send(RuleEdit::Move { from, to: from + 1 }, Pending::At(from + 1));
                }
            }
            Asked::Remove => {
                if let Some(at) = at {
                    self.send(RuleEdit::Remove { at }, Pending::Removed);
                }
            }
        }
    }

    /// Removes every rule, leaving vaht's own, which are none.
    pub(crate) fn restore(&mut self) {
        self.send(RuleEdit::RestoreBuiltIn {}, Pending::Removed);
    }

    /// Writes the changes into `rules.toml`.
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

    /// Applies the rules to the windows open now.
    pub(crate) fn apply_to_open(&mut self) {
        self.status = Status::Ready;
        self.link.send(Command::ApplyToOpen);
    }
}

#[cfg(test)]
mod tests;
