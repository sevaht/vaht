//! The window: a bar to search in, the form, and Save and Revert.
//!
//! [`SettingsApp`] draws what [`SettingsEditor`] decides. Each change the
//! user makes is sent to vaht at once and runs at once; Save writes the
//! changes into the file, and Revert drops them. Until vaht answers an edit
//! the value the user chose is shown (it is *pending*), so a value being
//! dragged does not snap back between frames.

use std::collections::HashMap;

use eframe::egui::{self, Ui};
use serde_json::Value;
use vaht_ipc::{ConfigEdit, ConfigPath};
use vaht_settings_model::{Form, Section, Setting, SettingKind, SettingsEditor};

use crate::brightness::BrightnessControl;
use crate::controls::{Drafts, SettingView};
use crate::link::{Command, Link, Update, VahtLink};
use crate::notification_appearance::NotificationDaemon;
use crate::notification_panel::NotificationPanel;

/// The size the Global settings window opens at, in points: wide enough for a page
/// of settings.
const WINDOW_SIZE: [f32; 2] = [900.0, 650.0];

/// How wide the search box is, in points: room for a few words.
const SEARCH_WIDTH: f32 = 280.0;

/// What the bar along the top says is chosen in the Output settings window, not here.
const CHOSEN_ELSEWHERE: &str = "These settings have one value everywhere. What can differ by output, workspace and profile (layout, style, wallpaper, interface) is in the Output settings window.";

/// What the window has to say about its connection to vaht.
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

/// The Global settings window.
#[derive(Debug)]
pub struct SettingsApp<L: Link> {
    /// The line to vaht.
    link: L,
    /// The form and what it says, once vaht has sent both.
    editor: Option<SettingsEditor>,
    /// Edits sent and not yet answered, by setting: the value chosen, or
    /// none for "back to the default".
    pending: HashMap<ConfigPath, Option<Value>>,
    /// Text being typed.
    drafts: Drafts,
    /// What the search box holds.
    search: String,
    /// The name being typed for a table to add, by the setting that holds
    /// the tables.
    new_names: HashMap<ConfigPath, String>,
    /// How the connection is.
    status: Status,
    /// What vaht could not use of its configuration files and left out.
    problems: Vec<String>,
    /// The names there are of each list a setting may name (`styles`).
    names: HashMap<String, Vec<String>>,
    /// The backlit screen's brightness.
    brightness: BrightnessControl,
    /// vaht's appearance for the notification daemons installed.
    notifications: NotificationPanel,
}

impl SettingsApp<VahtLink> {
    /// Opens the window on the vaht this runs under, and runs until it is
    /// closed.
    ///
    /// # Errors
    ///
    /// Returns why vaht cannot be reached, or the window cannot open.
    pub fn run() -> anyhow::Result<()> {
        let options = eframe::NativeOptions {
            viewport: egui::ViewportBuilder::default()
                .with_title("vaht Global Settings")
                .with_app_id("vaht-settings")
                .with_inner_size(WINDOW_SIZE),
            ..eframe::NativeOptions::default()
        };
        eframe::run_native(
            "vaht Global Settings",
            options,
            Box::new(|creation| {
                crate::fonts::install(&creation.egui_ctx);
                crate::appearance::follow(&creation.egui_ctx);
                let context = creation.egui_ctx.clone();
                let link = VahtLink::connect(move || context.request_repaint())
                    .map_err(|error| format!("vaht cannot be reached: {error}"))?;
                link.send(Command::Reload);
                let mut window = Self::new(link);
                window.notifications =
                    NotificationPanel::new(NotificationDaemon::from_environment());
                Ok(Box::new(window))
            }),
        )
        .map_err(|error| anyhow::anyhow!("the Global settings window failed: {error}"))
    }
}

impl<L: Link> SettingsApp<L> {
    /// Returns a window on `link`, which has not told it anything yet.
    pub fn new(link: L) -> Self {
        Self {
            link,
            editor: None,
            pending: HashMap::new(),
            drafts: Drafts::default(),
            search: String::new(),
            new_names: HashMap::new(),
            status: Status::Loading,
            problems: Vec::new(),
            names: HashMap::new(),
            brightness: BrightnessControl::default(),
            notifications: NotificationPanel::default(),
        }
    }

    /// Takes what vaht has sent.
    fn take_updates(&mut self) {
        while let Some(update) = self.link.receive() {
            match update {
                Update::Brightness(percent) => self.brightness.follow(percent),
                Update::Schema(schema) => match Form::from_schema(&schema) {
                    Ok(form) => self.editor = Some(SettingsEditor::new(form)),
                    Err(error) => {
                        self.status = Status::Disconnected(format!(
                            "vaht's settings cannot be shown: {error}"
                        ));
                    }
                },
                Update::Reading {
                    value,
                    defaults,
                    changed,
                    styles,
                    problems,
                } => {
                    if let Some(editor) = &mut self.editor {
                        editor.read(value, defaults, &changed);
                    }
                    self.names.insert("styles".to_owned(), styles);
                    self.problems = problems;
                    self.pending.clear();
                    if !matches!(self.status, Status::Refused(_) | Status::Disconnected(_)) {
                        self.status = Status::Ready;
                    }
                }
                Update::Refused(message) => {
                    self.pending.clear();
                    self.status = Status::Refused(message);
                }
                Update::Saved => self.status = Status::Ready,
                Update::Disconnected(message) => self.status = Status::Disconnected(message),
            }
        }
    }

    /// Sends `edit` to vaht, showing the value it chose until vaht answers.
    fn send(&mut self, edit: ConfigEdit) {
        let (path, value) = match &edit {
            ConfigEdit::Set { path, value } => (path.clone(), Some(value.clone())),
            ConfigEdit::Unset { path } => (path.clone(), None),
        };
        self.pending.insert(path, value);
        if self.status == Status::Ready || matches!(self.status, Status::Refused(_)) {
            self.status = Status::Ready;
        }
        self.link.send(Command::Edit(vec![edit]));
    }

    /// What the panel naming the configuration's problems is filled with.
    const WARNING_FILL: egui::Color32 = egui::Color32::from_rgb(160, 0, 0);

    /// Draws what vaht could not use of its configuration files, so that it
    /// cannot be missed.
    fn problems_panel(&self, ui: &mut Ui) {
        let count = self.problems.len();
        ui.colored_label(
            egui::Color32::WHITE,
            egui::RichText::new(format!(
                "{count} problem{} in the configuration files: what could be used is in effect",
                if count == 1 { "" } else { "s" }
            ))
            .strong(),
        );
        for problem in &self.problems {
            ui.colored_label(egui::Color32::WHITE, format!("- {problem}"));
        }
        ui.colored_label(
            egui::Color32::WHITE,
            "Edit the files named; vaht reloads them when they are saved.",
        );
    }

    /// Draws the bar along the top: where the style, wallpaper and layout
    /// are chosen instead, and the search.
    fn top_bar(&mut self, ui: &mut Ui) {
        self.outputs_pointer(ui);
        ui.horizontal(|ui| {
            let label = ui.label("Search:");
            let response = ui
                .add(
                    egui::TextEdit::singleline(&mut self.search)
                        .hint_text("name or words")
                        .desired_width(SEARCH_WIDTH),
                )
                .labelled_by(label.id);
            if crate::keyboard::is_shortcut(ui, egui::Key::F) {
                response.request_focus();
            }
            if response.changed()
                && let Some(editor) = &mut self.editor
            {
                editor.search(&self.search);
            }
        });
    }

    /// Draws the buttons and the line of status along the bottom.
    fn actions(&mut self, ui: &mut Ui) {
        let unsaved = self
            .editor
            .as_ref()
            .map_or(0, SettingsEditor::changed_count);
        ui.horizontal(|ui| {
            let save = ui
                .add_enabled(unsaved > 0, egui::Button::new("Save"))
                .on_hover_text("Write the changes into settings.toml (Ctrl+S)");
            if save.clicked() || (unsaved > 0 && crate::keyboard::is_shortcut(ui, egui::Key::S)) {
                self.link.send(Command::Save);
            }
            if ui
                .add_enabled(unsaved > 0, egui::Button::new("Revert"))
                .on_hover_text("Drop the changes: settings.toml runs as it says")
                .clicked()
            {
                self.link.send(Command::Revert);
            }
            match &self.status {
                Status::Loading => {
                    ui.label("Reading the settings…");
                }
                Status::Ready if unsaved == 0 => {
                    ui.label("Everything is saved.");
                }
                Status::Ready => {
                    ui.label(format!("{unsaved} changed, not saved yet."));
                }
                Status::Refused(message) => {
                    ui.colored_label(
                        ui.visuals().error_fg_color,
                        format!("Not changed: {message}"),
                    );
                }
                Status::Disconnected(message) => {
                    ui.colored_label(ui.visuals().error_fg_color, message);
                }
            }
        });
    }

    /// Draws `section`: its settings, then its sections, collapsed.
    fn section(
        &mut self,
        ui: &mut Ui,
        editor: &SettingsEditor,
        section: &Section,
        edits: &mut Vec<ConfigEdit>,
    ) {
        let is_searching = !self.search.trim().is_empty();
        let mut group: Option<&str> = None;
        // In the order the schema has them.
        for setting in &section.settings {
            if !editor.is_shown(setting) {
                // Not found, or chosen in the Output settings window, as the bar
                // along the top says.
                continue;
            }
            // Settings the schema groups are shown under a heading each.
            if setting.group.as_deref() != group
                && let Some(name) = setting.group.as_deref()
            {
                ui.add_space(8.0);
                ui.strong(name);
                ui.separator();
            }
            group = setting.group.as_deref();
            if let SettingKind::Scopes(_) = &setting.kind {
                self.scopes(ui, editor, setting, edits);
                continue;
            }
            let value = match self.pending.get(&setting.path) {
                Some(pending) => pending
                    .as_ref()
                    .or_else(|| editor.default_of(&setting.path)),
                None => editor.value_of(&setting.path),
            };
            let view = SettingView {
                named_by: None,
                setting,
                value,
                is_default: editor.is_default(&setting.path)
                    && !self.pending.contains_key(&setting.path),
                is_changed: editor.is_changed_in_place(&setting.path),
                names: match &setting.kind {
                    SettingKind::Name(list) => self.names.get(list).map_or(&[], Vec::as_slice),
                    SettingKind::Toggle
                    | SettingKind::Whole { .. }
                    | SettingKind::Decimal { .. }
                    | SettingKind::Text
                    | SettingKind::Alternatives(_)
                    | SettingKind::Scopes(_)
                    | SettingKind::Choice(_)
                    | SettingKind::List(_)
                    | SettingKind::Mapping(_)
                    | SettingKind::Raw => &[],
                },
            };
            if let Some(edit) = view.show(ui, &mut self.drafts) {
                edits.push(edit);
            }
            ui.add_space(4.0);
        }
        for inner in &section.sections {
            if !editor.has_shown_settings(inner) {
                continue;
            }
            egui::CollapsingHeader::new(&inner.label)
                .id_salt(inner.path.join("."))
                .default_open(is_searching)
                .open(is_searching.then_some(true))
                .show(ui, |ui| {
                    if !inner.description.is_empty() {
                        ui.weak(&inner.description);
                    }
                    self.section(ui, editor, inner, edits);
                });
        }
    }

    /// Draws the line saying what is chosen in the Output settings window, not
    /// here, with the button that opens it.
    fn outputs_pointer(&self, ui: &mut Ui) {
        ui.horizontal_wrapped(|ui| {
            ui.label(CHOSEN_ELSEWHERE);
            if ui
                .button("Output settings...")
                .on_hover_text("Choose the style, wallpaper, interface and layout of each output")
                .clicked()
            {
                self.link.send(Command::Run("output-settings".to_owned()));
            }
        });
    }

    /// Draws the tables of one shape `setting` holds by name (a device's
    /// settings): a section for each, to remove, and a name to add one by.
    fn scopes(
        &mut self,
        ui: &mut Ui,
        editor: &SettingsEditor,
        setting: &Setting,
        edits: &mut Vec<ConfigEdit>,
    ) {
        let SettingKind::Scopes(template) = &setting.kind else {
            return;
        };
        let scope_path = |name: &str| {
            ConfigPath::from_parts(
                setting
                    .path
                    .parts()
                    .iter()
                    .cloned()
                    .chain([name.to_owned()])
                    .collect(),
            )
        };
        let names: Vec<String> = editor
            .value_of(&setting.path)
            .and_then(Value::as_object)
            .map(|scopes| scopes.keys().cloned().collect())
            .unwrap_or_default();
        egui::CollapsingHeader::new(&setting.label)
            .id_salt(setting.path.to_string())
            .default_open(!names.is_empty())
            .show(ui, |ui| {
                if !setting.description.is_empty() {
                    ui.weak(&setting.description);
                }
                for name in &names {
                    egui::CollapsingHeader::new(name)
                        .id_salt((setting.path.to_string(), name))
                        .show(ui, |ui| {
                            if ui.small_button("Remove").clicked()
                                && let Some(path) = scope_path(name)
                            {
                                edits.push(ConfigEdit::Unset { path });
                            }
                            self.section(ui, editor, &template.named(name), edits);
                        });
                }
                let adding = self.new_names.entry(setting.path.clone()).or_default();
                ui.horizontal(|ui| {
                    ui.add(egui::TextEdit::singleline(adding).hint_text("name to add"));
                    let name = adding.trim().to_owned();
                    let can_add = !name.is_empty() && !names.contains(&name);
                    if ui.add_enabled(can_add, egui::Button::new("Add")).clicked()
                        && let Some(path) = scope_path(&name)
                    {
                        edits.push(ConfigEdit::Set {
                            path,
                            value: Value::Object(serde_json::Map::new()),
                        });
                        adding.clear();
                    }
                });
            });
    }

    /// Draws the window in `ui`, after taking what vaht has sent; sends the
    /// edits the user makes.
    pub fn show(&mut self, ui: &mut Ui) {
        self.take_updates();
        crate::keyboard::close_on_shortcut(ui);
        crate::keyboard::follow_clicks(ui);
        crate::keyboard::step_by_arrows(ui);
        if !self.problems.is_empty() {
            egui::Panel::top("problems")
                .frame(
                    egui::Frame::new()
                        .fill(Self::WARNING_FILL)
                        .inner_margin(8.0),
                )
                .show(ui, |ui| self.problems_panel(ui));
        }
        egui::Panel::bottom("actions").show(ui, |ui| self.actions(ui));
        egui::Panel::top("top").show(ui, |ui| self.top_bar(ui));
        let mut edits = Vec::new();
        // The editor is held here while the form is drawn, so the drawing
        // can change the rest of the window.
        let editor = self.editor.take();
        egui::CentralPanel::default().show(ui, |ui| {
            // Filling the panel puts the scroll bar at its edge, and lets the
            // mouse wheel scroll anywhere in it.
            egui::ScrollArea::vertical()
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    crate::keyboard::keep_focus_in_view(ui);
                    crate::keyboard::pane(ui);
                    let Some(editor) = &editor else {
                        ui.label("Waiting for vaht…");
                        return;
                    };
                    if let Some(percent) = self.brightness.show(ui, &self.search) {
                        self.link.send(Command::SetBrightness(percent));
                    }
                    self.notifications
                        .show(ui, &self.search, NotificationDaemon::reload);
                    let root = editor.form().root().clone();
                    self.section(ui, editor, &root, &mut edits);
                });
        });
        self.editor = editor;
        for edit in edits {
            self.send(edit);
        }
    }
}

impl<L: Link> eframe::App for SettingsApp<L> {
    fn ui(&mut self, ui: &mut Ui, _frame: &mut eframe::Frame) {
        self.show(ui);
    }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::collections::VecDeque;
    use std::rc::Rc;

    use egui_kittest::Harness;
    use egui_kittest::kittest::Queryable as _;
    use serde_json::json;

    use super::*;

    /// A line to a pretend vaht: what the window sends is kept, and what it
    /// is to be told is handed over.
    #[derive(Debug, Clone, Default)]
    struct FakeLink {
        /// What the window sent.
        sent: Rc<RefCell<Vec<Command>>>,
        /// What it has yet to be told.
        to_tell: Rc<RefCell<VecDeque<Update>>>,
    }

    impl Link for FakeLink {
        fn send(&self, command: Command) {
            self.sent.borrow_mut().push(command);
        }

        fn receive(&self) -> Option<Update> {
            self.to_tell.borrow_mut().pop_front()
        }
    }

    /// The schema of a small settings file.
    fn schema() -> Value {
        json!({
            "type": "object",
            "properties": {
                "focus": {
                    "type": "object",
                    "description": "How focus works.",
                    "properties": {
                        "raise_on_click": {
                            "type": "boolean", "default": true,
                            "description": "Whether clicking raises a window."
                        },
                        "model": { "enum": ["click", "sloppy"], "default": "click" },
                        "auto_raise_delay_milliseconds": {
                            "type": "integer", "minimum": 0, "maximum": 5000, "default": 250
                        },
                    },
                },
            },
        })
    }

    /// Returns a window told the schema and what the settings say, and the
    /// line it uses.
    fn window() -> (SettingsApp<FakeLink>, FakeLink) {
        let link = FakeLink::default();
        link.to_tell.borrow_mut().extend([
            Update::Schema(schema()),
            Update::Reading {
                value: json!({ "focus": { "raise_on_click": true, "model": "click", "auto_raise_delay_milliseconds": 250 } }),
                defaults: json!({ "focus": { "raise_on_click": true, "model": "click", "auto_raise_delay_milliseconds": 250 } }),
                changed: Vec::new(),
                styles: Vec::new(),
                problems: Vec::new(),
            },
        ]);
        (SettingsApp::new(link.clone()), link)
    }

    #[test]
    fn the_window_shows_each_setting_by_its_name() {
        let (mut app, _link) = window();
        let mut harness = Harness::builder()
            .with_size(WINDOW_SIZE)
            .build_ui(|ui| app.show(ui));
        harness.run();
        harness.get_by_label("Focus").click();
        harness.run();
        harness.get_by_label("Raise on click");
        harness.get_by_label("Model");
        harness.get_by_label("Auto raise delay");
        harness.get_by_label("Everything is saved.");
    }

    #[test]
    fn one_line_at_the_top_says_what_the_outputs_window_chooses_and_opens_it() {
        let mut with_both = schema();
        with_both["properties"]["style"] = json!({
            "anyOf": [{ "type": "string" }, { "type": "null" }],
            "x-vaht-names": "styles",
        });
        with_both["properties"]["taskbar"] = json!({
            "type": "object",
            "title": "Taskbar",
            "properties": {
                "edge": { "title": "Edge", "enum": ["bottom", "top"] },
                "height": { "title": "Height", "type": "integer" },
            },
        });
        with_both["properties"]["wallpaper"] = json!({
            "type": "object",
            "title": "Wallpaper",
            "properties": { "image": { "type": "string" } },
        });
        let (mut app, link) = named_window(with_both, json!({ "style": null }), &["default"]);
        let mut harness = harness_of(&mut app);
        harness.run();
        assert!(
            harness
                .query_by_role(egui::accesskit::Role::ComboBox)
                .is_none(),
            "no list of styles"
        );
        assert!(harness.query_by_label("Image").is_none(), "no wallpaper");
        harness.get_by_label("Taskbar").click();
        harness.run();
        harness.get_by_label("Height");
        assert!(
            harness.query_by_label("Edge").is_none(),
            "no interface setting"
        );
        assert!(harness.query_by_label("Wallpaper").is_none(), "no heading");
        harness.get_by_label(CHOSEN_ELSEWHERE);
        harness.get_by_label("Output settings...").click();
        harness.run();
        assert_eq!(
            *link.sent.borrow(),
            [Command::Run("output-settings".to_owned())]
        );
    }

    /// Returns a harness drawing `app` at the size of the window.
    fn harness_of(app: &mut SettingsApp<FakeLink>) -> Harness<'_> {
        Harness::builder()
            .with_size(WINDOW_SIZE)
            .build_ui(|ui| app.show(ui))
    }

    /// Returns what the window sent, as the edits it asked for.
    fn edits_sent(link: &FakeLink) -> Vec<ConfigEdit> {
        link.sent
            .borrow()
            .iter()
            .filter_map(|command| match command {
                Command::Edit(edits) => Some(edits.clone()),
                Command::Reload
                | Command::Save
                | Command::Revert
                | Command::Run(_)
                | Command::SetBrightness(_) => None,
            })
            .flatten()
            .collect()
    }

    #[test]
    fn switching_a_setting_sends_the_edit_for_its_new_value() {
        let (mut app, link) = window();
        let mut harness = harness_of(&mut app);
        harness.run();
        harness.get_by_label("Focus").click();
        harness.run();
        harness.get_by_role(egui::accesskit::Role::CheckBox).click();
        harness.run();
        assert_eq!(
            edits_sent(&link),
            [ConfigEdit::Set {
                path: ConfigPath::parse("focus.raise_on_click").expect("a key"),
                value: json!(false),
            }]
        );
    }

    #[test]
    fn what_differs_from_its_default_can_be_put_back() {
        let (mut app, link) = window();
        link.to_tell.borrow_mut().push_back(Update::Reading {
            value: json!({ "focus": { "raise_on_click": true, "model": "sloppy", "auto_raise_delay_milliseconds": 250 } }),
            defaults: json!({ "focus": { "raise_on_click": true, "model": "click", "auto_raise_delay_milliseconds": 250 } }),
            changed: Vec::new(),
            styles: Vec::new(),
                problems: Vec::new(),
        });
        let mut harness = harness_of(&mut app);
        harness.run();
        harness.get_by_label("Focus").click();
        harness.run();
        harness.get_by_label("Reset").click();
        harness.run();
        assert_eq!(
            edits_sent(&link),
            [ConfigEdit::Unset {
                path: ConfigPath::parse("focus.model").expect("a key")
            }],
            "only the setting that differs has a reset"
        );
    }

    #[test]
    fn changes_not_saved_are_counted_and_saved_or_reverted_on_request() {
        let (mut app, link) = window();
        link.to_tell.borrow_mut().push_back(Update::Reading {
            value: json!({ "focus": { "raise_on_click": true, "model": "sloppy", "auto_raise_delay_milliseconds": 250 } }),
            defaults: json!({ "focus": { "raise_on_click": true, "model": "click", "auto_raise_delay_milliseconds": 250 } }),
            changed: vec![vec!["focus".to_owned(), "model".to_owned()]],
            styles: Vec::new(),
                problems: Vec::new(),
        });
        let mut harness = harness_of(&mut app);
        harness.run();
        harness.get_by_label("1 changed, not saved yet.");
        harness.get_by_label("Save").click();
        harness.run();
        harness.get_by_label("Revert").click();
        harness.run();
        assert_eq!(*link.sent.borrow(), [Command::Save, Command::Revert]);
    }

    #[test]
    fn control_f_goes_to_the_search_and_control_s_saves_what_changed() {
        let (mut app, link) = window();
        link.to_tell.borrow_mut().push_back(Update::Reading {
            value: json!({ "focus": { "model": "sloppy" } }),
            defaults: json!({ "focus": { "model": "click" } }),
            changed: vec![vec!["focus".to_owned(), "model".to_owned()]],
            styles: Vec::new(),
            problems: Vec::new(),
        });
        let mut harness = harness_of(&mut app);
        harness.run();
        harness.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::F);
        harness.run();
        harness.event(egui::Event::Text("raise".to_owned()));
        harness.run();
        harness.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::S);
        harness.run();
        assert_eq!(*link.sent.borrow(), [Command::Save]);
        drop(harness);
        assert_eq!(app.search, "raise");
    }

    #[test]
    fn nothing_to_save_leaves_save_and_revert_unavailable() {
        let (mut app, link) = window();
        let mut harness = harness_of(&mut app);
        harness.run();
        harness.get_by_label("Save").click();
        harness.get_by_label("Revert").click();
        harness.run();
        assert!(link.sent.borrow().is_empty(), "{:?}", link.sent.borrow());
    }

    #[test]
    fn a_refusal_says_why() {
        let (mut app, link) = window();
        link.to_tell.borrow_mut().push_back(Update::Refused(
            "blur passes are from 1 to 6, not 99".to_owned(),
        ));
        let mut harness = harness_of(&mut app);
        harness.run();
        harness.get_by_label("Not changed: blur passes are from 1 to 6, not 99");
    }

    #[test]
    fn the_brightness_slider_follows_vaht_and_sets_it() {
        let (mut app, link) = window();
        let mut harness = harness_of(&mut app);
        harness.run();
        assert!(harness.query_by_label("Screen").is_none(), "no backlight");
        link.to_tell
            .borrow_mut()
            .push_back(Update::Brightness(Some(40)));
        harness.run();
        harness.get_by_role(egui::accesskit::Role::Slider).focus();
        harness.run();
        harness.key_press(egui::Key::ArrowRight);
        harness.run();
        assert_eq!(link.sent.borrow().last(), Some(&Command::SetBrightness(41)));
    }

    #[test]
    fn a_lost_connection_is_reported() {
        let (mut app, link) = window();
        link.to_tell.borrow_mut().push_back(Update::Disconnected(
            "vaht cannot be reached: closed".to_owned(),
        ));
        let mut harness = harness_of(&mut app);
        harness.run();
        harness.get_by_label("vaht cannot be reached: closed");
    }

    #[test]
    fn a_number_or_a_word_is_chosen_from_a_list() {
        let (mut app, link) = window();
        let schema = json!({
            "type": "object",
            "properties": {
                "rows": {
                    "oneOf": [{ "type": "integer", "minimum": 1 }, { "const": "auto" }],
                    "default": 1,
                },
            },
        });
        link.to_tell.borrow_mut().clear();
        link.to_tell.borrow_mut().extend([
            Update::Schema(schema),
            Update::Reading {
                value: json!({ "rows": 1 }),
                defaults: json!({ "rows": 1 }),
                changed: Vec::new(),
                styles: Vec::new(),
                problems: Vec::new(),
            },
        ]);
        let mut harness = harness_of(&mut app);
        harness.run();
        harness.get_by_role(egui::accesskit::Role::ComboBox).click();
        harness.run();
        harness.get_by_label("auto").click();
        harness.run();
        assert_eq!(
            edits_sent(&link),
            [ConfigEdit::Set {
                path: ConfigPath::parse("rows").expect("a key"),
                value: json!("auto"),
            }]
        );
    }

    /// Returns a window told `schema` and a reading of `value`.
    fn window_of(schema: Value, value: Value) -> (SettingsApp<FakeLink>, FakeLink) {
        let link = FakeLink::default();
        link.to_tell.borrow_mut().extend([
            Update::Schema(schema),
            Update::Reading {
                defaults: value.clone(),
                value,
                changed: Vec::new(),
                styles: Vec::new(),
                problems: Vec::new(),
            },
        ]);
        (SettingsApp::new(link.clone()), link)
    }

    #[test]
    fn a_form_of_words_and_tables_is_edited_without_json() {
        let schema = json!({
            "type": "object",
            "properties": {
                "width": {
                    "title": "Entry width",
                    "oneOf": [
                        { "const": "fill", "title": "Fill the list" },
                        {
                            "type": "object", "title": "At most", "required": ["max"],
                            "properties": { "max": { "type": "integer", "minimum": 1 } },
                        },
                    ],
                    "default": "fill",
                },
            },
        });
        let (mut app, link) = window_of(schema, json!({ "width": "fill" }));
        let mut harness = harness_of(&mut app);
        harness.run();
        harness.get_by_role(egui::accesskit::Role::ComboBox).click();
        harness.run();
        harness.get_by_label("At most").click();
        harness.run();
        assert_eq!(
            edits_sent(&link),
            [ConfigEdit::Set {
                path: ConfigPath::parse("width").expect("a key"),
                value: json!({ "max": 1 }),
            }]
        );
    }

    /// Tells the window the settings now say `value`.
    fn tell_value(link: &FakeLink, value: Value) {
        link.to_tell.borrow_mut().push_back(Update::Reading {
            defaults: json!({}),
            value,
            changed: Vec::new(),
            styles: Vec::new(),
            problems: Vec::new(),
        });
    }

    /// Returns the schema of an entry width: the list filled, or a length of
    /// one of two units.
    fn lengths_schema() -> Value {
        json!({
            "type": "object",
            "$defs": { "Length": { "oneOf": [
                {
                    "type": "integer", "minimum": 1, "title": "Pixels",
                    "x-unit": "pixels", "default": 300,
                },
                {
                    "type": "object", "title": "Percent", "required": ["percent"],
                    "properties": { "percent": {
                        "type": "integer", "minimum": 1, "maximum": 100, "x-unit": "%",
                    } },
                    "default": { "percent": 20 },
                },
            ] } },
            "properties": {
                "width": {
                    "title": "Entry width",
                    "oneOf": [
                        { "const": "fill", "title": "Fill the list" },
                        {
                            "type": "object", "title": "At most", "required": ["max"],
                            "properties": { "max": { "$ref": "#/$defs/Length" } },
                            "default": { "max": 300 },
                        },
                    ],
                },
            },
        })
    }

    #[test]
    fn a_way_left_is_brought_back_as_it_was_not_as_it_starts() {
        let (mut app, link) = window_of(
            lengths_schema(),
            json!({ "width": { "max": { "percent": 40 } } }),
        );
        let mut harness = harness_of(&mut app);
        harness.run();
        let list = |harness: &Harness<'_>, index: usize| {
            harness
                .get_all_by_role(egui::accesskit::Role::ComboBox)
                .nth(index)
                .expect("a list")
                .click();
        };
        // The way of the table, and inside it the unit.
        list(&harness, 0);
        harness.run();
        harness.get_by_label("Fill the list").click();
        harness.run();
        tell_value(&link, json!({ "width": "fill" }));
        harness.run();
        list(&harness, 0);
        harness.run();
        harness.get_by_label("At most").click();
        harness.run();
        assert_eq!(
            edits_sent(&link).last(),
            Some(&ConfigEdit::Set {
                path: ConfigPath::parse("width").expect("a key"),
                value: json!({ "max": { "percent": 40 } }),
            }),
            "what it said, not the 300 pixels it starts at"
        );
        tell_value(&link, json!({ "width": { "max": { "percent": 40 } } }));
        harness.run();
        // The unit: pixels start at what the schema suggests, and the percent
        // comes back as it was.
        list(&harness, 1);
        harness.run();
        harness.get_by_label("Pixels").click();
        harness.run();
        assert_eq!(
            edits_sent(&link).last(),
            Some(&ConfigEdit::Set {
                path: ConfigPath::parse("width").expect("a key"),
                value: json!({ "max": 300 }),
            })
        );
        tell_value(&link, json!({ "width": { "max": 450 } }));
        harness.run();
        list(&harness, 1);
        harness.run();
        harness.get_by_label("Percent").click();
        harness.run();
        assert_eq!(
            edits_sent(&link).last(),
            Some(&ConfigEdit::Set {
                path: ConfigPath::parse("width").expect("a key"),
                value: json!({ "max": { "percent": 40 } }),
            }),
            "back to the 40 percent it was"
        );
        tell_value(&link, json!({ "width": { "max": { "percent": 40 } } }));
        harness.run();
        list(&harness, 1);
        harness.run();
        harness.get_by_label("Pixels").click();
        harness.run();
        assert_eq!(
            edits_sent(&link).last(),
            Some(&ConfigEdit::Set {
                path: ConfigPath::parse("width").expect("a key"),
                value: json!({ "max": 450 }),
            }),
            "and the pixels as they were changed to"
        );
    }

    #[test]
    fn a_number_with_limits_is_a_spinner_that_stops_at_them() {
        let schema = json!({
            "type": "object",
            "properties": { "n": { "type": "integer", "minimum": 1, "maximum": 3 } },
        });
        let (mut app, link) = window_of(schema, json!({ "n": 3 }));
        let mut harness = harness_of(&mut app);
        harness.run();
        harness.get_by_label("Increase n").click();
        harness.run();
        assert_eq!(edits_sent(&link), [], "nothing above the most");
        harness.get_by_label("Decrease n").click();
        harness.run();
        assert_eq!(
            edits_sent(&link),
            [ConfigEdit::Set {
                path: ConfigPath::parse("n").expect("a key"),
                value: json!(2),
            }]
        );
    }

    #[test]
    fn a_table_by_name_has_tables_added_by_typing_a_name() {
        let schema = json!({
            "type": "object",
            "properties": {
                "device": {
                    "type": "object",
                    "additionalProperties": {
                        "type": "object",
                        "properties": { "tap": { "type": "boolean" } },
                    },
                },
            },
        });
        let (mut app, link) = window_of(schema, json!({ "device": { "Mouse": { "tap": null } } }));
        let mut harness = harness_of(&mut app);
        harness.run();
        harness.get_by_label("Mouse");
        // The search box is the first; the name to add is the last.
        let click_name_box = |harness: &Harness<'_>| {
            harness
                .query_all_by_role(egui::accesskit::Role::TextInput)
                .last()
                .expect("a name box")
                .click();
        };
        click_name_box(&harness);
        harness.run();
        harness
            .query_all_by_role(egui::accesskit::Role::TextInput)
            .last()
            .expect("a name box")
            .type_text("Trackball");
        harness.run();
        harness.get_by_label("Add").click();
        harness.run();
        assert_eq!(
            edits_sent(&link),
            [ConfigEdit::Set {
                path: ConfigPath::from_parts(vec!["device".to_owned(), "Trackball".to_owned()])
                    .expect("a key"),
                value: json!({}),
            }]
        );
    }

    #[test]
    fn a_table_by_name_has_its_tables_removed() {
        let schema = json!({
            "type": "object",
            "properties": {
                "device": {
                    "type": "object",
                    "additionalProperties": {
                        "type": "object",
                        "properties": { "tap": { "type": "boolean" } },
                    },
                },
            },
        });
        let (mut app, link) = window_of(schema, json!({ "device": { "Mouse": { "tap": null } } }));
        let mut harness = harness_of(&mut app);
        harness.run();
        harness.get_by_label("Mouse").click();
        harness.run();
        harness.get_by_label("Remove").click();
        harness.run();
        assert_eq!(
            edits_sent(&link),
            [ConfigEdit::Unset {
                path: ConfigPath::from_parts(vec!["device".to_owned(), "Mouse".to_owned()])
                    .expect("a key"),
            }]
        );
    }

    /// Returns the schema of a list of whole numbers.
    fn numbers_schema() -> Value {
        json!({
            "type": "object",
            "properties": {
                "cell": { "type": "array", "items": { "type": "integer", "minimum": 0 } },
            },
        })
    }

    #[test]
    fn numbers_are_added_to_a_list_in_one_row() {
        let (mut app, link) = window_of(numbers_schema(), json!({ "cell": [1, 2] }));
        let mut harness = harness_of(&mut app);
        harness.run();
        harness.get_by_label("+").click();
        harness.run();
        assert_eq!(
            edits_sent(&link),
            [ConfigEdit::Set {
                path: ConfigPath::parse("cell").expect("a key"),
                value: json!([1, 2, 0]),
            }]
        );
    }

    #[test]
    fn the_last_number_is_removed_and_an_empty_list_survives_it() {
        let (mut app, link) = window_of(numbers_schema(), json!({ "cell": [1, 2] }));
        let mut harness = harness_of(&mut app);
        harness.run();
        harness.get_by_label("\u{2212}").click();
        harness.run();
        assert_eq!(
            edits_sent(&link),
            [ConfigEdit::Set {
                path: ConfigPath::parse("cell").expect("a key"),
                value: json!([1]),
            }]
        );
        let (mut empty, link) = window_of(numbers_schema(), json!({ "cell": [] }));
        let mut harness = harness_of(&mut empty);
        harness.run();
        harness.get_by_label("\u{2212}").click();
        harness.run();
        assert!(link.sent.borrow().is_empty(), "nothing to remove");
    }

    #[test]
    fn grouped_settings_are_shown_under_their_headings() {
        let schema = json!({
            "type": "object",
            "properties": {
                "beta": { "type": "boolean", "x-vaht-group": "Rows" },
                "alpha": { "type": "boolean", "x-vaht-group": "Hiding" },
            },
        });
        let (mut app, _link) = window_of(schema, json!({ "beta": true, "alpha": false }));
        let mut harness = harness_of(&mut app);
        harness.run();
        harness.get_by_label("Rows");
        harness.get_by_label("Hiding");
    }

    #[test]
    fn what_vaht_left_out_of_its_files_is_shown_at_the_top() {
        let (mut app, link) = window();
        link.to_tell.borrow_mut().push_back(Update::Reading {
            value: json!({ "focus": { "raise_on_click": true, "model": "click", "auto_raise_delay_milliseconds": 250 } }),
            defaults: json!({ "focus": { "raise_on_click": true, "model": "click", "auto_raise_delay_milliseconds": 250 } }),
            changed: Vec::new(),
            styles: Vec::new(),
            problems: vec![
                "settings.toml: taskbar.windows: unknown field (using the default)".to_owned(),
            ],
        });
        let mut harness = harness_of(&mut app);
        harness.run();
        harness
            .get_by_label("1 problem in the configuration files: what could be used is in effect");
        harness.get_by_label("- settings.toml: taskbar.windows: unknown field (using the default)");
    }

    #[test]
    fn nothing_is_shown_when_nothing_was_left_out() {
        let (mut app, _link) = window();
        let mut harness = harness_of(&mut app);
        harness.run();
        assert!(
            harness
                .query_by_label_contains("in the configuration files")
                .is_none()
        );
    }

    /// Returns a window told `schema` and a reading with these `styles` to
    /// choose from.
    fn named_window(
        schema: Value,
        value: Value,
        styles: &[&str],
    ) -> (SettingsApp<FakeLink>, FakeLink) {
        let link = FakeLink::default();
        let names = |names: &[&str]| names.iter().map(|name| (*name).to_owned()).collect();
        link.to_tell.borrow_mut().extend([
            Update::Schema(schema),
            Update::Reading {
                defaults: value.clone(),
                value,
                changed: Vec::new(),
                styles: names(styles),
                problems: Vec::new(),
            },
        ]);
        (SettingsApp::new(link.clone()), link)
    }

    #[test]
    fn a_setting_that_names_a_style_is_chosen_from_the_styles_there_are() {
        let schema = json!({
            "type": "object",
            "properties": {
                "menu_style": {
                    "anyOf": [{ "type": "string" }, { "type": "null" }],
                    "x-vaht-names": "styles",
                },
            },
        });
        let (mut app, link) =
            named_window(schema, json!({ "menu_style": null }), &["default", "nord"]);
        let mut harness = harness_of(&mut app);
        harness.run();
        harness.get_by_role(egui::accesskit::Role::ComboBox).click();
        harness.run();
        harness.get_by_label("nord").click();
        harness.run();
        assert_eq!(
            edits_sent(&link),
            [ConfigEdit::Set {
                path: ConfigPath::parse("menu_style").expect("a key"),
                value: json!("nord"),
            }],
            "no Set box: choosing from the list sets it"
        );
    }
}
