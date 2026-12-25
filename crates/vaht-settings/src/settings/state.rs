//! What the Global settings window holds and decides, apart from GTK.
//!
//! Each change the person makes is sent to vaht at once and runs at once;
//! Save writes the changes into the file, and Revert drops them. Until vaht
//! answers an edit the value the person chose is shown (it is *pending*), so
//! a control does not snap back while vaht reads its files again.

use std::collections::HashMap;

use serde_json::Value;
use vaht_ipc::{ConfigEdit, ConfigPath};
use vaht_settings_model::{Form, Section, Setting, SettingKind, SettingsEditor};

use super::notifications::Notifications;
use crate::editing::Status;
use crate::link::{Command, Link, Update};

/// What the brightness slider's search matches against.
const BRIGHTNESS_SEARCHED: &str = "screen brightness";

/// What the form's widgets are made of: when it changes, they are made
/// anew; otherwise they are brought up to date in place.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct FormShape {
    /// Whether vaht has described its settings.
    pub has_form: bool,
    /// What the search box holds.
    pub search: String,
    /// The tables of each setting that holds tables by name.
    pub scopes: Vec<ScopeNames>,
}

/// The names of the tables one setting holds by name.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ScopeNames {
    /// The setting.
    pub setting: ConfigPath,
    /// Its tables' names, in the file's order.
    pub names: Vec<String>,
}

/// The Global settings window's state.
#[derive(Debug)]
pub(crate) struct Settings<L: Link> {
    /// The line to vaht.
    link: L,
    /// The form and what it says, once vaht has sent both.
    editor: Option<SettingsEditor>,
    /// Edits sent and not yet answered, by setting: the value chosen, or
    /// none for "back to the default".
    pending: HashMap<ConfigPath, Option<Value>>,
    /// What the search box holds.
    search: String,
    /// How things are with vaht.
    status: Status,
    /// What vaht could not use of its configuration files and left out.
    problems: Vec<String>,
    /// The names there are of each list a setting may name (`styles`).
    names: HashMap<String, Vec<String>>,
    /// How bright the backlit screen is, in percent; none without a
    /// backlight.
    brightness: Option<u8>,
    /// vaht's appearance for the notification daemons installed.
    notifications: Notifications,
}

impl<L: Link> Settings<L> {
    /// Returns the state of a window on `link`, which has not told it
    /// anything yet, with buttons for `notifications`.
    pub(crate) fn new(link: L, notifications: Notifications) -> Self {
        Self {
            link,
            editor: None,
            pending: HashMap::new(),
            search: String::new(),
            status: Status::Loading,
            problems: Vec::new(),
            names: HashMap::new(),
            brightness: None,
            notifications,
        }
    }

    /// Takes everything vaht has sent.
    pub(crate) fn take_updates(&mut self) {
        while let Some(update) = self.link.receive() {
            self.take(update);
        }
    }

    /// Takes `update`.
    fn take(&mut self, update: Update) {
        match update {
            Update::Brightness(percent) => self.brightness = percent,
            Update::Schema(schema) => match Form::from_schema(&schema) {
                Ok(form) => {
                    let mut editor = SettingsEditor::new(form);
                    editor.search(&self.search);
                    self.editor = Some(editor);
                }
                Err(error) => {
                    self.status =
                        Status::Disconnected(format!("vaht's settings cannot be shown: {error}"));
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
                    editor.read(value, defaults, changed);
                }
                self.names.insert("styles".to_owned(), styles);
                self.problems = problems;
                self.pending.clear();
                if self.status == Status::Loading {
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

    /// Sends `edit` to vaht, showing the value it chose until vaht answers.
    pub(crate) fn edit(&mut self, edit: ConfigEdit) {
        let (path, value) = match &edit {
            ConfigEdit::Set { path, value } => (path.clone(), Some(value.clone())),
            ConfigEdit::Unset { path } => (path.clone(), None),
        };
        self.pending.insert(path, value);
        if matches!(self.status, Status::Refused(_)) {
            self.status = Status::Ready;
        }
        self.link.send(Command::Edit(vec![edit]));
    }

    /// Returns the form and what it says, once vaht has sent both.
    pub(crate) const fn editor(&self) -> Option<&SettingsEditor> {
        self.editor.as_ref()
    }

    /// Returns the value `setting` is shown with: the one chosen while vaht
    /// has not answered, else what vaht says; none if it is not set.
    pub(crate) fn shown_value(&self, setting: &Setting) -> Option<&Value> {
        let editor = self.editor.as_ref()?;
        match self.pending.get(&setting.path) {
            Some(pending) => pending
                .as_ref()
                .or_else(|| editor.default_of(&setting.path)),
            None => editor.value_of(&setting.path),
        }
    }

    /// Returns whether `setting` says what vaht defaults to, so there is
    /// nothing to reset.
    pub(crate) fn is_default(&self, setting: &Setting) -> bool {
        self.editor
            .as_ref()
            .is_some_and(|editor| editor.is_default(&setting.path))
            && !self.pending.contains_key(&setting.path)
    }

    /// Returns whether `setting` is changed in place and not yet written.
    pub(crate) fn is_unsaved(&self, setting: &Setting) -> bool {
        self.editor
            .as_ref()
            .is_some_and(|editor| editor.is_changed_in_place(&setting.path))
    }

    /// Returns the names `setting` may choose from, for one that names
    /// something; none for any other.
    pub(crate) fn names_for(&self, setting: &Setting) -> &[String] {
        match &setting.kind {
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
        }
    }

    /// Returns the names of the tables `setting` holds by name, in the
    /// file's order.
    pub(crate) fn scope_names(&self, setting: &Setting) -> Vec<String> {
        self.editor
            .as_ref()
            .and_then(|editor| editor.value_of(&setting.path))
            .and_then(Value::as_object)
            .map(|scopes| scopes.keys().cloned().collect())
            .unwrap_or_default()
    }

    /// Returns whether a table named `name` can be added to `setting`: the
    /// name is not empty and not taken.
    pub(crate) fn can_add_scope(&self, setting: &Setting, name: &str) -> bool {
        let name = name.trim();
        !name.is_empty() && !self.scope_names(setting).iter().any(|taken| taken == name)
    }

    /// Adds an empty table named `name` to `setting`, if it can be added.
    pub(crate) fn add_scope(&mut self, setting: &Setting, name: &str) {
        if !self.can_add_scope(setting, name) {
            return;
        }
        if let Some(path) = scope_path(setting, name.trim()) {
            self.edit(ConfigEdit::Set {
                path,
                value: Value::Object(serde_json::Map::new()),
            });
        }
    }

    /// Removes the table named `name` from `setting`.
    pub(crate) fn remove_scope(&mut self, setting: &Setting, name: &str) {
        if let Some(path) = scope_path(setting, name) {
            self.edit(ConfigEdit::Unset { path });
        }
    }

    /// Returns what the form's widgets are made of now.
    pub(crate) fn form_shape(&self) -> FormShape {
        let Some(editor) = &self.editor else {
            return FormShape::default();
        };
        let scopes = editor
            .form()
            .settings()
            .into_iter()
            .filter(|setting| matches!(setting.kind, SettingKind::Scopes(_)))
            .map(|setting| ScopeNames {
                setting: setting.path.clone(),
                names: self.scope_names(setting),
            })
            .collect();
        FormShape {
            has_form: true,
            search: self.search.trim().to_owned(),
            scopes,
        }
    }

    /// Returns the top of the form, once vaht has described it.
    pub(crate) fn root(&self) -> Option<&Section> {
        self.editor.as_ref().map(|editor| editor.form().root())
    }

    /// Searches for `text`: only what matches it is shown.
    pub(crate) fn search(&mut self, text: &str) {
        text.clone_into(&mut self.search);
        if let Some(editor) = &mut self.editor {
            editor.search(text);
        }
    }

    /// Returns whether a search narrows what is shown.
    pub(crate) fn is_searching(&self) -> bool {
        !self.search.trim().is_empty()
    }

    /// Returns how many settings are changed and not saved.
    pub(crate) fn unsaved_count(&self) -> usize {
        self.editor
            .as_ref()
            .map_or(0, SettingsEditor::changed_count)
    }

    /// Writes the changes into the file, if there are any.
    pub(crate) fn save(&mut self) {
        if self.unsaved_count() > 0 {
            self.link.send(Command::Save);
        }
    }

    /// Drops the changes, if there are any.
    pub(crate) fn revert(&mut self) {
        if self.unsaved_count() > 0 {
            self.link.send(Command::Revert);
        }
    }

    /// Opens the Output settings window, where what differs by output is
    /// chosen.
    pub(crate) fn open_output_settings(&self) {
        self.link.send(Command::Run("output-settings".to_owned()));
    }

    /// Starts nwg-look, which edits GTK's settings.
    pub(crate) fn open_gtk_settings(&self) {
        self.link.send(Command::Run(format!(
            "exec {}",
            crate::desktop_setup::NWG_LOOK
        )));
    }

    /// Returns how bright the screen is, in percent, if the slider is shown:
    /// there is a backlight, and the search asks for nothing else.
    pub(crate) fn shown_brightness(&self) -> Option<u8> {
        self.brightness
            .filter(|_| BRIGHTNESS_SEARCHED.contains(&self.search.trim().to_lowercase()))
    }

    /// Makes the screen `percent` bright.
    pub(crate) fn set_brightness(&mut self, percent: u8) {
        if self.brightness == Some(percent) {
            return;
        }
        self.brightness = Some(percent);
        self.link.send(Command::SetBrightness(percent));
    }

    /// Returns the notification appearance buttons.
    pub(crate) const fn notifications(&self) -> &Notifications {
        &self.notifications
    }

    /// Returns the notification appearance buttons, to press one.
    pub(crate) const fn notifications_mut(&mut self) -> &mut Notifications {
        &mut self.notifications
    }

    /// Returns what the search box holds.
    pub(crate) fn search_text(&self) -> &str {
        &self.search
    }

    /// Returns how things are with vaht.
    pub(crate) const fn status(&self) -> &Status {
        &self.status
    }

    /// Returns what vaht could not use of its configuration files.
    pub(crate) fn problems(&self) -> &[String] {
        &self.problems
    }
}

/// Returns where the table named `name` of `setting` is.
fn scope_path(setting: &Setting, name: &str) -> Option<ConfigPath> {
    ConfigPath::from_parts(
        setting
            .path
            .parts()
            .iter()
            .cloned()
            .chain([name.to_owned()])
            .collect(),
    )
}

/// Returns what heads the list of `problems`: how many there are, and that
/// what could be used is in effect.
pub(crate) fn problems_heading(problems: &[String]) -> String {
    let count = problems.len();
    format!(
        "{count} problem{} in the configuration files: what could be used is in effect",
        if count == 1 { "" } else { "s" }
    )
}

#[cfg(test)]
mod tests;
