//! One setting changed, by its key and value.
//!
//! How it is written in a command, which file's table it is made in, and what
//! it changes.

use std::collections::BTreeMap;
use std::fmt;
use std::path::Path;

use vaht_ipc::interface::InterfaceKey;
use vaht_ipc::{ConfigEdit, ConfigPath, InterfaceSettings, Look, Scope, StyleBase, Wallpapers};

use super::{Settings, Style, StyleFile, schema};

/// What a setting is where nothing says it.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Unsaid<'config> {
    /// The settings' defaults, in the file's shape.
    built_in: &'config toml::Table,
    /// The configuration directory, where styles are found.
    directory: &'config Path,
}

impl<'config> Unsaid<'config> {
    /// The settings' defaults `built_in`, and the styles of the
    /// configuration `directory`.
    pub(crate) const fn new(built_in: &'config toml::Table, directory: &'config Path) -> Self {
        Self {
            built_in,
            directory,
        }
    }

    /// Returns whether `said`, at `key` of `table`, is what every output's style
    /// has for it unsaid.
    ///
    /// A choice of a style option that is its default, or a table of such
    /// choices; not where they start from a variant, which may say others. An
    /// output's or a workspace's choice, unsaid, matches a wider
    /// one instead.
    fn is_style_default(&self, key: &[String], table: &toml::Table, said: &toml::Value) -> bool {
        const OPTIONS: &str = "style_options";
        let option = match key {
            [options] if options == OPTIONS => None,
            [options, option] if options == OPTIONS => Some(option),
            _ => return false,
        };
        if table.contains_key("style_variant") {
            return false;
        }
        let name = table
            .get("style")
            .and_then(toml::Value::as_str)
            .unwrap_or(Style::DEFAULT_NAME);
        let Ok(style) = StyleFile::load(self.directory, name, &BTreeMap::new()) else {
            return false;
        };
        let is_default = |option: &str, choice: &toml::Value| {
            style.options().options.iter().any(|declared| {
                declared.name == option && choice.as_str() == Some(declared.default.as_str())
            })
        };
        match (option, said) {
            (Some(option), choice) => is_default(option, choice),
            (None, toml::Value::Table(choices)) => choices
                .iter()
                .all(|(option, choice)| is_default(option, choice)),
            (None, _) => false,
        }
    }
}

/// One setting changed: its key and value.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct SettingChange {
    /// Where the setting is: `focus.model`.
    pub(super) key: ConfigPath,
    /// The value, written as TOML.
    ///
    /// It is none for a key put back to its default (taken out of the file
    /// when written).
    pub(super) value: Option<String>,
}

impl SettingChange {
    /// Parses `<key> <value>`: the value in TOML (`true`, `30`,
    /// `"sloppy"`), or a bare word taken as a string (`sloppy`). A change
    /// `settings.toml` could not hold is refused.
    ///
    /// # Errors
    ///
    /// Returns what is wrong.
    pub(crate) fn parse(arguments: &str) -> Result<Self, String> {
        let (key, value) = Self::split_key(arguments)?;
        let value = if value.is_empty() {
            return Err("`set-setting` needs a key, then its value".to_owned());
        } else {
            toml::from_str::<toml::Table>(&format!("value = {value}"))
                .ok()
                .and_then(|mut table| table.remove("value"))
                .unwrap_or_else(|| toml::Value::String(value.to_owned()))
        };
        let change = Self {
            key,
            value: Some(value.to_string()),
        };
        let mut table = toml::Table::new();
        change.apply_to(&mut table)?;
        Settings::from_table(table).map_err(|error| format!("`{}`: {error}", change.key()))?;
        Ok(change)
    }

    /// Returns whether the change is of how outputs look: the style, its
    /// options, or an output's own.
    pub(crate) fn is_of_look(&self) -> bool {
        self.key.is_of_look()
    }

    /// Returns whether the change is of the wallpapers.
    pub(crate) fn is_of_wallpaper(&self) -> bool {
        self.key.is_of_wallpaper()
    }

    /// Returns whether the change is of an interface setting.
    pub(crate) fn is_of_interface(&self) -> bool {
        self.key.is_of_interface()
    }

    /// Returns the changes that make the settings say `interface` and nothing
    /// else of the interface settings.
    ///
    /// Each it says set, every other put back to its default, and the
    /// `interface` table its narrower scopes', or none.
    pub(crate) fn of_whole_interface(interface: &InterfaceSettings) -> Vec<Self> {
        /// The table of the narrower scopes' interface settings.
        const SCOPED: InterfaceKey = &[vaht_ipc::interface::SCOPED_TABLE];
        let settings = interface.to_settings_value();
        vaht_ipc::interface::KEYS
            .iter()
            .chain(std::iter::once(&SCOPED))
            .map(|&key| {
                let said = key.iter().try_fold(&settings, |node, part| node.get(part));
                let key = ConfigPath::of_static(key);
                match said.and_then(|value| toml::Value::try_from(value).ok()) {
                    Some(value) => Self::set(key, &value),
                    None => Self::unset(key),
                }
            })
            .collect()
    }

    /// Returns the change that makes the settings say `wallpapers` and
    /// nothing else of the wallpapers.
    pub(crate) fn of_whole_wallpaper(wallpapers: &Wallpapers) -> Self {
        let value = toml::Value::try_from(wallpapers).expect("wallpapers are tables of strings");
        Self::new(&[Wallpapers::KEY], &value)
    }

    /// Returns the changes that make the settings say `look` and nothing
    /// else of how outputs look.
    pub(crate) fn of_whole_look(look: &Look) -> [Self; 6] {
        let change = |key: &'static [&'static str], value: Option<toml::Value>| {
            let key = ConfigPath::of_static(key);
            match value {
                Some(value) => Self::set(key, &value),
                None => Self::unset(key),
            }
        };
        let table = |value: Result<toml::Value, toml::ser::Error>| {
            Some(value.expect("a look is tables of strings"))
        };
        [
            change(&["style"], look.style.clone().map(toml::Value::String)),
            change(
                &["style_variant"],
                look.style_variant.clone().map(toml::Value::String),
            ),
            change(
                &["style_options"],
                table(toml::Value::try_from(&look.style_options)),
            ),
            change(
                &["dialog_theme"],
                look.dialog_theme
                    .as_ref()
                    .and_then(|colors| table(toml::Value::try_from(colors))),
            ),
            change(
                &["workspace_styles"],
                table(toml::Value::try_from(&look.workspace_styles)),
            ),
            change(&["outputs"], table(toml::Value::try_from(&look.outputs))),
        ]
    }

    /// Returns whether the change is of `key`, its parts.
    pub(crate) fn is_of(&self, key: &[&str]) -> bool {
        self.key.parts().iter().eq(key.iter())
    }

    /// Returns the change taking `scope`'s own choice away; none for every
    /// output, whose choice is always there.
    pub(crate) fn taking_away(scope: &Scope) -> Option<Self> {
        Some(Self::unset(scope.look_key(&[])?))
    }

    /// Returns the changes that have `scope` start from `base`, or without one
    /// from the next wider choice.
    ///
    /// The choices of options it had go: they were made on what it started
    /// from before.
    pub(crate) fn of_base(scope: &Scope, base: Option<&StyleBase>) -> [Self; 3] {
        let change = |setting: &str, name: Option<&String>| {
            let key = scope
                .look_key(&[setting])
                .expect("a setting within any scope's choice is named");
            match name {
                Some(name) => Self::set(key, &toml::Value::String(name.clone())),
                None => Self::unset(key),
            }
        };
        [
            change("style", base.map(|base| &base.style)),
            change(
                "style_variant",
                base.and_then(|base| base.style_variant.as_ref()),
            ),
            Self::resetting_options(scope),
        ]
    }

    /// Returns the change of `scope`'s choice of the style's option `option`
    /// to `choice`; none for an option with no name, which no key can say.
    pub(crate) fn of_style_option(scope: &Scope, option: &str, choice: &str) -> Option<Self> {
        let key = scope.look_key(&["style_options", option])?;
        Some(Self::set(key, &toml::Value::String(choice.to_owned())))
    }

    /// Returns the change leaving `scope`'s choice of the style's option
    /// `option` to match a wider one; none for an option with no name.
    pub(crate) fn matching_style_option(scope: &Scope, option: &str) -> Option<Self> {
        Some(Self::unset(scope.look_key(&["style_options", option])?))
    }

    /// Returns the change putting every option of `scope` back to its default,
    /// or, but for every output's, to match a wider choice.
    pub(crate) fn resetting_options(scope: &Scope) -> Self {
        let key = scope
            .look_key(&["style_options"])
            .expect("`style_options` names a setting within any scope's choice");
        Self::unset(key)
    }

    /// Returns the change of `key`, a key written in vaht's code, to `value`.
    pub(crate) fn new(key: &'static [&'static str], value: &toml::Value) -> Self {
        Self::set(ConfigPath::of_static(key), value)
    }

    /// Returns the change of `key` to `value`.
    pub(crate) fn set(key: ConfigPath, value: &toml::Value) -> Self {
        Self {
            key,
            value: Some(value.to_string()),
        }
    }

    /// Returns the change putting `key` back to its default: the setting is
    /// left out of the file.
    pub(crate) const fn unset(key: ConfigPath) -> Self {
        Self { key, value: None }
    }

    /// Returns the change `edit`, one an IPC client sent, asks for; it is
    /// checked against the settings when made.
    ///
    /// # Errors
    ///
    /// Returns what in the edit cannot be a setting's value.
    pub(crate) fn of_edit(edit: &ConfigEdit) -> Result<Self, String> {
        match edit {
            ConfigEdit::Set { path, value } => {
                let converted = schema::toml_from_json(value)
                    .map_err(|message| format!("`{path}`: {message}"))?;
                Ok(Self::set(path.clone(), &converted))
            }
            ConfigEdit::Unset { path } => Ok(Self::unset(path.clone())),
        }
    }

    /// Parses `<key>`, to put back to its default (`unset-setting`).
    ///
    /// # Errors
    ///
    /// Returns what is wrong.
    pub(crate) fn parse_unset(arguments: &str) -> Result<Self, String> {
        let (key, rest) = Self::split_key(arguments)?;
        if !rest.is_empty() {
            return Err("`unset-setting` takes only a key".to_owned());
        }
        Ok(Self::unset(key))
    }

    /// Reads the key `arguments` begins with, and returns it with the rest,
    /// the value.
    fn split_key(arguments: &str) -> Result<(ConfigPath, &str), String> {
        ConfigPath::parse_leading(arguments).map_err(|error| {
            format!("`set-setting` needs a key, such as focus.model, then its value: {error}")
        })
    }

    /// Returns the key as written: `focus.model`.
    pub(super) fn key(&self) -> String {
        self.key.to_string()
    }

    /// Returns the value, if the change gives one.
    pub(super) fn value(&self) -> Option<toml::Value> {
        let written = self.value.as_ref()?;
        Some(
            toml::from_str::<toml::Table>(&format!("value = {written}"))
                .ok()
                .and_then(|mut table| table.remove("value"))
                .unwrap_or_else(|| toml::Value::String(written.clone())),
        )
    }

    /// Returns whether the change puts its key back to what the file says.
    ///
    /// That is what `table` says there; where it says nothing, leaving the key
    /// unsaid or setting it to what `unsaid` has for it. Taking out a style
    /// option that says the style's own default for every output changes
    /// nothing either.
    pub(super) fn is_back_to(&self, table: &toml::Table, unsaid: Unsaid<'_>) -> bool {
        let value = self.value();
        match self.read_from(table) {
            Some(said) => {
                value.as_ref() == Some(said)
                    || (value.is_none() && unsaid.is_style_default(self.key.parts(), table, said))
            }
            None => value.is_none() || value.as_ref() == self.read_from(unsaid.built_in),
        }
    }

    /// Returns what `table` says at the key, if anything.
    pub(super) fn read_from<'table>(
        &self,
        table: &'table toml::Table,
    ) -> Option<&'table toml::Value> {
        let (last, path) = self.key.split_last();
        let mut table = table;
        for part in path {
            table = table.get(part)?.as_table()?;
        }
        table.get(last)
    }

    /// Sets the key in `table` to the value, making the tables on the way.
    ///
    /// If the change puts the key back to its default, it is taken out of
    /// `table` instead.
    ///
    /// # Errors
    ///
    /// Returns what is wrong if a part of the key is not a table there.
    pub(super) fn apply_to(&self, table: &mut toml::Table) -> Result<(), String> {
        let (last, path) = self.key.split_last();
        let Some(value) = self.value() else {
            // Nothing to take out where a table on the way is missing.
            let mut table = Some(table);
            for part in path {
                table = table.and_then(|table| table.get_mut(part)?.as_table_mut());
            }
            if let Some(table) = table {
                table.remove(last);
            }
            return Ok(());
        };
        let mut table = table;
        for part in path {
            table = table
                .entry(part.clone())
                .or_insert_with(|| toml::Value::Table(toml::Table::new()))
                .as_table_mut()
                .ok_or_else(|| format!("`{}`: `{part}` is not a table", self.key()))?;
        }
        table.insert(last.clone(), value);
        Ok(())
    }
}

impl fmt::Display for SettingChange {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match &self.value {
            Some(value) => write!(formatter, "{} {value}", self.key()),
            None => formatter.write_str(&self.key()),
        }
    }
}
