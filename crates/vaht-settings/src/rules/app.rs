//! The window for rules: Save and Revert, and the rules in order.
//!
//! The rules are on the left, and the fields of the one picked on the right.

use eframe::egui::{self, Ui};
use serde_json::Value;
use vaht_ipc::RuleEdit;
use vaht_settings_model::rules::{MatcherDraft, RuleDraft, RulesModel, TextMatch};

use super::editor::Picking;
use super::link::{Command, Link, OpenWindow, Update, VahtLink};
use crate::editing::{BarAction, Status, actions_bar, confirm_restore};

/// The size the window opens at, in points: the list beside the fields.
const WINDOW_SIZE: [f32; 2] = [1100.0, 720.0];

/// How wide the list of rules opens, in points.
const LIST_WIDTH: f32 = 340.0;

/// The rule being edited.
#[derive(Debug, Clone)]
struct Editing {
    /// What the fields say.
    draft: RuleDraft,
    /// The rule as it was opened, or last applied; none for a new one.
    opened: Option<Value>,
    /// Why the fields make no rule, or vaht refused it.
    problem: Option<String>,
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
enum Asked {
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

/// The Window rules window.
#[derive(Debug)]
pub struct RulesApp<L: Link> {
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
    /// Counts the editings begun, so each starts in its first field.
    editings: u64,
    /// Whether there are changes not written.
    is_changed: bool,
    /// Whether it is being asked whether to remove every rule.
    is_restoring: bool,
    /// A window being picked by a click, for a rule's conditions.
    picking: Picking,
    /// How things are with vaht.
    status: Status,
    /// What vaht could not use of its configuration files.
    problems: Vec<String>,
}

impl RulesApp<VahtLink> {
    /// Opens the window on the vaht this runs under, and runs until it is
    /// closed.
    ///
    /// # Errors
    ///
    /// Returns why vaht cannot be reached, or the window cannot open.
    pub fn run() -> anyhow::Result<()> {
        let options = eframe::NativeOptions {
            viewport: egui::ViewportBuilder::default()
                .with_title("vaht Window rules")
                .with_app_id("vaht-rules")
                .with_inner_size(WINDOW_SIZE),
            ..eframe::NativeOptions::default()
        };
        eframe::run_native(
            "vaht Window rules",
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
        .map_err(|error| anyhow::anyhow!("the Window rules window failed: {error}"))
    }
}

impl<L: Link> RulesApp<L> {
    /// Returns a window on `link`, which has not told it anything yet.
    pub fn new(link: L) -> Self {
        Self {
            link,
            model: RulesModel::default(),
            windows: Vec::new(),
            editing: None,
            pending: None,
            editings: 0,
            is_changed: false,
            is_restoring: false,
            picking: Picking::default(),
            status: Status::Loading,
            problems: Vec::new(),
        }
    }

    /// Takes what vaht has sent.
    fn take_updates(&mut self) {
        while let Some(update) = self.link.receive() {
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

    /// Opens the editor on `draft`.
    fn edit(&mut self, draft: RuleDraft) {
        self.pending = None;
        self.picking = Picking::default();
        self.editings += 1;
        self.editing = Some(Editing {
            opened: draft.at.and_then(|at| self.model.rule(at).cloned()),
            draft,
            problem: None,
        });
    }

    /// Sends `edit`, after which the editor does `then`.
    fn send(&mut self, edit: RuleEdit, then: Pending) {
        self.status = Status::Ready;
        self.pending = Some(then);
        self.link.send(Command::Edit(vec![edit]));
    }

    /// Does what `asked` asks of the rule being edited.
    fn act(&mut self, asked: Asked) {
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

    /// Takes the window's keys: closing it, moving the rule, and leaving
    /// the editor.
    fn take_shortcuts(&mut self, ui: &Ui) {
        crate::keyboard::close_on_shortcut(ui);
        for (key, asked) in [
            (egui::Key::ArrowUp, Asked::Up),
            (egui::Key::ArrowDown, Asked::Down),
        ] {
            if ui.input_mut(|input| input.consume_key(egui::Modifiers::ALT, key)) {
                self.act(asked);
            }
        }
        // An open list takes Escape first.
        if !self.is_restoring
            && !egui::Popup::is_any_open(ui.ctx())
            && ui.input(|input| input.key_pressed(egui::Key::Escape))
        {
            self.editing = None;
        }
    }

    /// Draws what is above the list and the fields.
    fn top_bar(&mut self, ui: &mut Ui) {
        ui.horizontal(|ui| {
            ui.label(
                "Rules apply as a window opens; a later one overrides an earlier one, key by \
                 key.",
            );
            if ui.button("Apply to open windows").clicked() {
                self.status = Status::Ready;
                self.link.send(Command::ApplyToOpen);
            }
        });
        for problem in &self.problems {
            ui.colored_label(ui.visuals().error_fg_color, problem);
        }
    }

    /// Draws the rules; a click opens one.
    fn list(&mut self, ui: &mut Ui) {
        let mut opened = None;
        let chosen = self.editing.as_ref().and_then(|editing| editing.draft.at);
        for (at, summary) in self.model.summaries().into_iter().enumerate() {
            let button = egui::Button::new(format!("{}. {summary}", at + 1))
                .selected(chosen == Some(at))
                .frame_when_inactive(chosen == Some(at))
                .wrap();
            if ui.add(button).clicked() {
                opened = self.model.draft(at);
            }
        }
        if self.model.count() == 0 {
            ui.weak("There are no rules.");
        }
        if ui.button("Add rule").clicked() {
            opened = Some(RuleDraft::new(""));
        }
        ui.separator();
        if ui
            .add_enabled(
                self.model.count() > 0,
                egui::Button::new("Remove every rule…"),
            )
            .clicked()
        {
            self.is_restoring = true;
        }
        if let Some(draft) = opened {
            self.edit(draft);
        }
    }

    /// Draws the buttons of the rule being edited.
    fn editor_buttons(&mut self, ui: &mut Ui) {
        let Some(editing) = &self.editing else {
            return;
        };
        let at = editing.draft.at;
        let mut asked = None;
        ui.horizontal(|ui| {
            let mut button = |ui: &mut Ui, is_enabled: bool, words: &str, what: Asked| {
                if ui
                    .add_enabled(is_enabled, egui::Button::new(words))
                    .clicked()
                {
                    asked = Some(what);
                }
            };
            button(ui, true, "Apply", Asked::Apply);
            button(ui, true, "Cancel", Asked::Cancel);
            if let Some(at) = at {
                button(ui, true, "Duplicate", Asked::Duplicate);
                button(ui, at > 0, "Move up", Asked::Up);
                button(ui, at + 1 < self.model.count(), "Move down", Asked::Down);
                button(ui, true, "Remove rule", Asked::Remove);
            }
        });
        if let Some(problem) = &editing.problem {
            ui.colored_label(ui.visuals().error_fg_color, problem);
        }
        if let Some(asked) = asked {
            self.act(asked);
        }
    }

    /// Draws the fields of the rule being edited.
    fn fields(&mut self, ui: &mut Ui) {
        let Some(editing) = &mut self.editing else {
            ui.weak("Pick a rule to change it, or add one.");
            return;
        };
        ui.heading(match editing.draft.at {
            Some(at) => format!("Rule {}", at + 1),
            None => "New rule".to_owned(),
        });
        let what = format!("rule {}", self.editings);
        let is_entered = super::editor::show(
            ui,
            &mut editing.draft,
            &self.windows,
            &mut self.picking,
            &what,
        );
        if std::mem::take(&mut self.picking.is_asked) {
            self.picking.is_waiting = true;
            self.link.send(Command::Pick);
        }
        if is_entered {
            self.act(Asked::Apply);
        }
    }

    /// Asks, over the whole window, whether to remove every rule.
    fn ask_to_restore(&mut self, ui: &Ui) {
        if !self.is_restoring {
            return;
        }
        let answer = confirm_restore(
            ui,
            "Remove every rule?",
            "vaht has no rules of its own. Revert brings yours back until you save.",
        );
        if let Some(restores) = answer {
            self.is_restoring = false;
            if restores {
                self.send(RuleEdit::RestoreBuiltIn {}, Pending::Removed);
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
            match actions_bar(ui, "rules.toml", &self.status, self.is_changed) {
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
        egui::Panel::left("rules")
            .resizable(true)
            .default_size(LIST_WIDTH)
            .show(ui, |ui| {
                egui::ScrollArea::vertical()
                    .id_salt("rules")
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        crate::keyboard::keep_focus_in_view(ui);
                        crate::keyboard::pane(ui);
                        self.list(ui);
                    });
            });
        if self.editing.is_some() {
            egui::Panel::bottom("rule").show(ui, |ui| self.editor_buttons(ui));
        }
        egui::CentralPanel::default().show(ui, |ui| {
            egui::ScrollArea::vertical()
                .id_salt("rule fields")
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    crate::keyboard::keep_focus_in_view(ui);
                    crate::keyboard::pane(ui);
                    self.fields(ui);
                });
        });
        self.ask_to_restore(ui);
    }
}

impl<L: Link> eframe::App for RulesApp<L> {
    fn ui(&mut self, ui: &mut Ui, _frame: &mut eframe::Frame) {
        self.show(ui);
    }
}

#[cfg(test)]
mod tests;
