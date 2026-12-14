//! The window: tabs of bindings to search, the fields of the one being
//! changed, and Save and Revert.

use eframe::egui::{self, Ui};
use vaht_ipc::{BindingEdit, BindingTable};
use vaht_settings_model::bindings::{
    BindingDraft, BindingsModel, Group, Tab, explanation, heading,
};

use super::editor::{Asked, Editor};
use super::link::{Command, Link, Update, VahtLink};

/// The size the window opens at, in points: a list and the fields under it.
const WINDOW_SIZE: [f32; 2] = [900.0, 700.0];

/// How wide the search box is, in points: room for a few words.
const SEARCH_WIDTH: f32 = 280.0;

/// The space between a list's columns, in points.
const COLUMN_GAP: f32 = 24.0;

/// What the window has to say about vaht.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Status {
    /// Waiting for the first reading.
    Loading,
    /// Showing what vaht says.
    Ready,
    /// vaht refused the last change, for this reason.
    Refused(String),
    /// vaht cannot be reached, or said something unreadable.
    Disconnected(String),
}

/// The Bindings window.
#[derive(Debug)]
pub struct BindingsApp<L: Link> {
    /// The line to vaht.
    link: L,
    /// What vaht says is bound.
    model: BindingsModel,
    /// The page shown.
    tab: Tab,
    /// What the search box holds.
    search: String,
    /// The binding being added or changed.
    editor: Option<Editor>,
    /// Whether the editor's edits are sent and not yet answered.
    is_applying: bool,
    /// Whether there are changes not written.
    is_changed: bool,
    /// Whether it is being asked whether to restore the built-in bindings.
    is_restoring: bool,
    /// The name being typed for a key mode to add.
    new_mode: String,
    /// The key mode being renamed, and the name being typed.
    renaming: Option<(String, String)>,
    /// How things are with vaht.
    status: Status,
    /// What vaht could not use of its configuration files and left out.
    problems: Vec<String>,
}

impl BindingsApp<VahtLink> {
    /// Opens the window on the vaht this runs under, and runs until it is
    /// closed.
    ///
    /// # Errors
    ///
    /// Returns why vaht cannot be reached, or the window cannot open.
    pub fn run() -> anyhow::Result<()> {
        let options = eframe::NativeOptions {
            viewport: egui::ViewportBuilder::default()
                .with_title("vaht Bindings")
                .with_app_id("vaht-bindings")
                .with_inner_size(WINDOW_SIZE),
            ..eframe::NativeOptions::default()
        };
        eframe::run_native(
            "vaht Bindings",
            options,
            Box::new(|creation| {
                crate::fonts::install(&creation.egui_ctx);
                crate::appearance::follow(&creation.egui_ctx);
                let context = creation.egui_ctx.clone();
                let link = VahtLink::connect(move || context.request_repaint())
                    .map_err(|error| format!("vaht cannot be reached: {error}"))?;
                link.send(Command::Reload);
                Ok(Box::new(Self::new(link)))
            }),
        )
        .map_err(|error| anyhow::anyhow!("the Bindings window failed: {error}"))
    }
}

impl<L: Link> BindingsApp<L> {
    /// Returns a window on `link`, which has not told it anything yet.
    pub fn new(link: L) -> Self {
        Self {
            link,
            model: BindingsModel::default(),
            tab: Tab::default(),
            search: String::new(),
            editor: None,
            is_applying: false,
            is_changed: false,
            is_restoring: false,
            new_mode: String::new(),
            renaming: None,
            status: Status::Loading,
            problems: Vec::new(),
        }
    }

    /// Takes what vaht has sent.
    fn take_updates(&mut self) {
        while let Some(update) = self.link.receive() {
            match update {
                Update::Reading {
                    tables,
                    is_changed,
                    problems,
                } => {
                    self.model.read(tables);
                    self.is_changed = is_changed;
                    self.problems = problems;
                    if self.status == Status::Loading {
                        self.status = Status::Ready;
                    }
                }
                Update::Edited => {
                    self.status = Status::Ready;
                    if std::mem::take(&mut self.is_applying) {
                        self.editor = None;
                    }
                }
                Update::Refused(message) => {
                    if std::mem::take(&mut self.is_applying)
                        && let Some(editor) = &mut self.editor
                    {
                        editor.problem = Some(message);
                    } else {
                        self.status = Status::Refused(message);
                    }
                }
                Update::Recorded(name) => {
                    if let Some(editor) = &mut self.editor {
                        editor.recorded(name);
                    }
                }
                Update::Completions { line, names } => {
                    if let Some(editor) = &mut self.editor {
                        editor.completions(line, names);
                    }
                }
                Update::Disconnected(message) => self.status = Status::Disconnected(message),
            }
        }
    }

    /// Sends `edits`, which are not the editor's to wait for.
    fn send(&mut self, edits: Vec<BindingEdit>) {
        self.status = Status::Ready;
        self.link.send(Command::Edit(edits));
    }

    /// Opens the editor on `draft`.
    fn edit(&mut self, draft: BindingDraft) {
        self.is_applying = false;
        self.editor = Some(Editor::new(draft));
    }

    /// Closes on Ctrl+W, and goes to another tab on Ctrl+Tab and the like.
    fn take_shortcuts(&mut self, ui: &Ui) {
        crate::keyboard::close_on_shortcut(ui);
        if let Some(steps) = crate::keyboard::tab_steps(ui, Tab::ALL.len()) {
            self.tab = self.tab.after(steps);
            self.editor = None;
        }
    }

    /// Draws the tabs and the search.
    fn top_bar(&mut self, ui: &mut Ui) {
        ui.horizontal(|ui| {
            for tab in Tab::ALL {
                if ui
                    .selectable_value(&mut self.tab, tab, tab.title())
                    .clicked()
                {
                    self.editor = None;
                }
            }
            ui.separator();
            let label = ui.label("Search:");
            let response = ui
                .add(
                    egui::TextEdit::singleline(&mut self.search)
                        .hint_text("keys or command")
                        .desired_width(SEARCH_WIDTH),
                )
                .labelled_by(label.id);
            if crate::keyboard::is_shortcut(ui, egui::Key::F) {
                response.request_focus();
            }
            if response.changed() {
                self.model.search(&self.search);
            }
        });
        for problem in &self.problems {
            ui.colored_label(ui.visuals().error_fg_color, problem);
        }
    }

    /// Draws the buttons and the line of status along the bottom.
    fn actions(&mut self, ui: &mut Ui) {
        ui.horizontal(|ui| {
            let save = ui
                .add_enabled(self.is_changed, egui::Button::new("Save"))
                .on_hover_text("Write the changes into bindings.toml (Ctrl+S)");
            if save.clicked() || (self.is_changed && crate::keyboard::is_shortcut(ui, egui::Key::S))
            {
                self.status = Status::Ready;
                self.link.send(Command::Save);
            }
            if ui
                .add_enabled(self.is_changed, egui::Button::new("Revert"))
                .on_hover_text("Drop the changes: bindings.toml runs as it says")
                .clicked()
            {
                self.editor = None;
                self.status = Status::Ready;
                self.link.send(Command::Revert);
            }
            match &self.status {
                Status::Loading => ui.label("Reading the bindings…"),
                Status::Ready if self.is_changed => ui.label("Changed, not saved yet."),
                Status::Ready => ui.label("Everything is saved."),
                Status::Refused(message) => ui.colored_label(
                    ui.visuals().error_fg_color,
                    format!("Not changed: {message}"),
                ),
                Status::Disconnected(message) => {
                    ui.colored_label(ui.visuals().error_fg_color, message)
                }
            };
        });
    }

    /// Draws the fields of the binding being changed, if one is, and does
    /// what is asked of it.
    fn editor_panel(&mut self, ui: &mut Ui) {
        let Some(editor) = &mut self.editor else {
            return;
        };
        // Escape leaves the binding as it was; an open list takes it first.
        if !self.is_restoring
            && !egui::Popup::is_any_open(ui.ctx())
            && ui.input(|input| input.key_pressed(egui::Key::Escape))
        {
            self.editor = None;
            return;
        }
        let bound = self.model.triggers(&editor.draft.table);
        match editor.show(ui, &bound, &self.link) {
            Some(Asked::Apply(edits)) => {
                editor.problem = None;
                self.is_applying = true;
                self.status = Status::Ready;
                self.link.send(Command::Edit(edits));
            }
            Some(Asked::Remove(edit)) => {
                self.editor = None;
                self.send(vec![edit]);
            }
            Some(Asked::Duplicate) => {
                let draft = editor.draft.duplicated();
                self.edit(draft);
            }
            Some(Asked::Cancel) => self.editor = None,
            None => {}
        }
    }

    /// Draws the tab's tables.
    fn list(&mut self, ui: &mut Ui) {
        let mut opened = None;
        let mut edits = Vec::new();
        let groups = self.model.groups(self.tab);
        for group in &groups {
            ui.add_space(ui.spacing().item_spacing.y * 2.0);
            ui.horizontal(|ui| {
                ui.heading(heading(group.table));
                if let BindingTable::KeyMode(mode) = group.table {
                    Self::mode_buttons(ui, mode, &mut self.renaming, &mut edits);
                }
            });
            if let BindingTable::Mouse(context) = group.table {
                ui.weak(explanation(*context).1);
            }
            if *group.table == BindingTable::Switches {
                ui.weak("What a laptop's lid and a convertible's tablet mode do.");
            }
            Self::rows(ui, group, self.editor.as_ref(), &mut opened);
            // Switches are a fixed list: there are none to add.
            if *group.table != BindingTable::Switches
                && ui
                    .button(format!("Add to {}", heading(group.table)))
                    .clicked()
            {
                opened = Some(BindingDraft::new(group.table.clone()));
            }
        }
        if groups.is_empty() && !self.search.trim().is_empty() {
            ui.label("Nothing matches the search.");
        }
        if self.tab == Tab::Modes && self.search.trim().is_empty() {
            self.add_mode(ui, &mut edits);
        }
        // Last, so that it is not between the search and the list.
        ui.separator();
        if ui.button("Restore built-in bindings…").clicked() {
            self.is_restoring = true;
        }
        if let Some(draft) = opened {
            self.edit(draft);
        }
        if !edits.is_empty() {
            self.send(edits);
        }
    }

    /// Draws a table's rows; a trigger clicked is `opened`.
    fn rows(
        ui: &mut Ui,
        group: &Group<'_>,
        editor: Option<&Editor>,
        opened: &mut Option<BindingDraft>,
    ) {
        // An empty grid would still take a line.
        if group.rows.is_empty() {
            return;
        }
        egui::Grid::new(heading(group.table))
            .num_columns(2)
            .spacing([COLUMN_GAP, ui.spacing().item_spacing.y])
            .striped(true)
            .show(ui, |ui| {
                for row in &group.rows {
                    let is_edited = editor.is_some_and(|editor| {
                        editor.draft.table == *group.table
                            && editor.draft.original.as_ref() == Some(&row.binding.trigger)
                    });
                    let button = egui::Button::new(row.name)
                        .selected(is_edited)
                        .frame_when_inactive(is_edited);
                    if ui.add(button).clicked() {
                        *opened = Some(BindingDraft::of(group.table.clone(), row.binding));
                    }
                    ui.label(&row.summary);
                    ui.end_row();
                }
            });
    }

    /// Draws the buttons that rename and remove the key mode `mode`.
    fn mode_buttons(
        ui: &mut Ui,
        mode: &str,
        renaming: &mut Option<(String, String)>,
        edits: &mut Vec<BindingEdit>,
    ) {
        if let Some((_, name)) = renaming.as_mut().filter(|(from, _)| from == mode) {
            let field = ui
                .add(egui::TextEdit::singleline(name).hint_text("new name"))
                .on_hover_text("Commands naming the mode are not changed");
            let is_entered =
                field.lost_focus() && ui.input(|input| input.key_pressed(egui::Key::Enter));
            let to = name.trim().to_owned();
            if (ui.button("Rename to this").clicked() || is_entered) && !to.is_empty() {
                edits.push(BindingEdit::RenameMode {
                    from: mode.to_owned(),
                    to,
                });
                *renaming = None;
            } else if ui.button("Keep the name").clicked() {
                *renaming = None;
            }
            return;
        }
        if ui.button(format!("Rename {mode}")).clicked() {
            *renaming = Some((mode.to_owned(), mode.to_owned()));
        }
        if ui.button(format!("Remove {mode}")).clicked() {
            edits.push(BindingEdit::RemoveMode {
                mode: mode.to_owned(),
            });
        }
    }

    /// Draws the field that adds a key mode.
    fn add_mode(&mut self, ui: &mut Ui, edits: &mut Vec<BindingEdit>) {
        ui.separator();
        ui.weak("The command `key-mode <name>` makes a mode's keys the only ones, until Escape.");
        ui.horizontal(|ui| {
            let label = ui.label("New key mode:");
            let field = ui
                .add(egui::TextEdit::singleline(&mut self.new_mode).hint_text("name"))
                .labelled_by(label.id);
            let is_entered =
                field.lost_focus() && ui.input(|input| input.key_pressed(egui::Key::Enter));
            let mode = self.new_mode.trim().to_owned();
            let can_add = !mode.is_empty() && !self.model.modes().contains(&mode.as_str());
            let add = ui.add_enabled(can_add, egui::Button::new("Add key mode"));
            if add.clicked() || (is_entered && can_add) {
                edits.push(BindingEdit::AddMode { mode });
                self.new_mode.clear();
            }
        });
    }

    /// Asks, over the whole window, whether to restore the built-in
    /// bindings.
    fn ask_to_restore(&mut self, ui: &Ui) {
        if !self.is_restoring {
            return;
        }
        let modal = egui::Modal::new(egui::Id::unique("restore built-ins")).show(ui.ctx(), |ui| {
            ui.heading("Restore the built-in bindings?");
            ui.label("Every binding of yours is replaced. Revert brings them back until you save.");
            ui.horizontal(|ui| {
                let restore = ui.button("Restore");
                let keep = ui.button("Keep mine");
                crate::keyboard::start_at(ui, &keep, "restore built-ins");
                if restore.clicked() {
                    Some(true)
                } else {
                    keep.clicked().then_some(false)
                }
            })
            .inner
        });
        let is_escaped = ui.input(|input| input.key_pressed(egui::Key::Escape));
        if let Some(restores) = modal.inner.or(is_escaped.then_some(false)) {
            self.is_restoring = false;
            if restores {
                self.editor = None;
                self.send(vec![BindingEdit::RestoreBuiltIn {}]);
            }
        }
    }

    /// Draws the window in `ui`, after taking what vaht has sent.
    pub fn show(&mut self, ui: &mut Ui) {
        self.take_updates();
        self.take_shortcuts(ui);
        crate::keyboard::follow_clicks(ui);
        crate::keyboard::step_by_arrows(ui);
        egui::Panel::top("tabs").show(ui, |ui| self.top_bar(ui));
        egui::Panel::bottom("actions").show(ui, |ui| self.actions(ui));
        if self.editor.is_some() {
            egui::Panel::bottom("editor").show(ui, |ui| self.editor_panel(ui));
        }
        egui::CentralPanel::default().show(ui, |ui| {
            egui::ScrollArea::vertical()
                .id_salt(self.tab.title())
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    crate::keyboard::keep_focus_in_view(ui);
                    crate::keyboard::pane(ui);
                    self.list(ui);
                });
        });
        self.ask_to_restore(ui);
    }
}

impl<L: Link> eframe::App for BindingsApp<L> {
    fn ui(&mut self, ui: &mut Ui, _frame: &mut eframe::Frame) {
        self.show(ui);
    }
}

#[cfg(test)]
mod tests;
