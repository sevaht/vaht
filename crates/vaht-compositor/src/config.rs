//! The configuration: TOML files parsed once into typed values (02).
//!
//! [`Config::load`] reads every file in the configuration directory and
//! validates all of it, returning the first problem, for a program that needs a
//! whole configuration or none (`vaht config check`). A running vaht uses
//! [`Config::load_lenient`] instead, which uses what is valid and returns what
//! it left out (02 §2), and `vaht config check` lists every problem
//! ([`Config::problems`]). A file that does not exist is replaced by vaht's
//! built-in version of it, the one `vaht config check --print-defaults` prints:
//! defaults are written down once, as configuration (K3).
//!
//! Today the directory holds `bindings.toml`, `settings.toml`, `rules.toml`,
//! `menus.toml` and `outputs.toml`; the other files of 02 §2 join them with the
//! features they configure.

mod bindings;
mod command;
mod definition;
mod file_changes;
mod headed_list;
mod in_place;
pub(crate) mod key_comparison;
mod key_edits;
mod lenient;
mod library;
mod looks;
mod matcher;
mod menus;
pub(crate) mod options;
mod outputs;
mod overrides;
mod profile_list;
mod rules;
pub(crate) mod schema;
pub(crate) mod schema_node;
mod setting_change;
mod settings;
mod source;
mod style;
mod style_files;
mod unique_map;
mod watch;

use std::ffi::OsStr;
use std::io;
use std::path::{Path, PathBuf};

use vaht_ipc::{
    DisplayNames, InterfaceVariantName, ResolvedStyleVariant, StyleVariantName, VariantProblem,
};
use vaht_ui::Style;

pub(crate) use self::bindings::{
    Ambiguity, BindingChanges, Bindings, ButtonLookup, ChordPattern, KeyChord, KeyLookup,
    ModifierKey, Modifiers, MouseButton, PopupView, SwitchKind, contexts_under,
};
pub(crate) use self::command::StyleAssignment;
pub use self::command::{ACTIONS, ActionDescription};
pub(crate) use self::command::{
    Action, Command, CycleOrder, Delay, KeyModeSwitch, KnownNames, MenuRequest, ResizeFrom,
    TaskbarAction, WindowCycle, WindowManagerAction, complete,
};
pub(crate) use self::definition::Definition;
pub(crate) use self::in_place::InPlaceChanges;
pub(crate) use self::lenient::{ConfigProblem, Loaded};
pub(crate) use self::looks::{LookId, Looks};
pub(crate) use self::matcher::WindowMatcher;
pub(crate) use self::menus::MenuChanges;
pub(crate) use self::menus::{
    InferredIcon, MenuDefinition, MenuEntry, MenuGenerator, Menus, WindowToggle,
};
pub(crate) use self::outputs::{
    HdrRequest, LidClosed, LiveOutput, OutputChanges, OutputEntry, OutputIdentity, OutputMatcher,
    OutputMatches, OutputPlan, OutputProfile, OutputScale, OutputSettings, OutputTransform,
    OwnedIdentity, SmithayTransform, Vrr, WantedMode, WrittenLayout, lines, profile_table,
};
pub(crate) use self::overrides::{ProfileSettings, SettingOverrides};
pub(crate) use self::profile_list::ProfileList;
pub(crate) use self::rules::RuleChanges;
pub(crate) use self::rules::{FocusStealing, RuleFrame, RuleOutput, RuleSettings, Rules};
pub(crate) use self::setting_change::SettingChange;
pub(crate) use self::settings::{
    AccelProfile, AccelSpeed, BlurSettings, ButtonName, ClickCommand, ClickMethod, DeviceSettings,
    FileCount, FocusModel, FrameSettings, FrameShown, FramesShown, InputSettings, InterfaceId,
    KeyboardSettings, LoggingSettings, MenuSearch, MenuSettings, ScrollMethod, SendEvents,
    Settings, SnapSettings, TapButtonMap, TaskbarAlign, TaskbarButton, TaskbarEdge, TaskbarRows,
    TaskbarSettings, TaskbarWidget, WidthPercent, WindowListScope, XResources,
};
pub use self::settings::{NotificationDaemonChoice, ProgramChoice, ProgramRole};
pub(crate) use self::source::ConfigSource;
pub(crate) use self::style::StyleFile;
pub(crate) use self::style_files::StyleFiles;

/// One configuration file and vaht's built-in version of it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ConfigFile {
    /// The file's name in the configuration directory.
    pub name: &'static str,
    /// Its built-in contents, used when the file does not exist.
    pub defaults: &'static str,
}

impl ConfigFile {
    /// Returns whether `name` is the name of one of vaht's configuration
    /// files.
    ///
    /// An editor's temporary or backup file is not.
    pub(crate) fn is_named(name: &OsStr) -> bool {
        Config::FILES.iter().any(|file| name == file.name)
    }

    /// Reads this file from `directory`, or its built-in version if it is
    /// missing, and parses it.
    fn read<T: serde::de::DeserializeOwned>(self, directory: &Path) -> Result<T, ConfigError> {
        let (text, source) = self.text(directory)?;
        toml::from_str(&text).map_err(|error| ConfigError::invalid(source, &text, &error))
    }

    /// Reads this file from `directory`, or its built-in version if it is
    /// missing, as a TOML table.
    pub(crate) fn read_table(self, directory: &Path) -> Result<toml::Table, ConfigError> {
        self.read(directory)
    }

    /// Returns what vaht's built-in version of the file says.
    ///
    /// # Panics
    ///
    /// Panics if it is not TOML; a unit test makes sure it is.
    pub(crate) fn built_in_table(self) -> toml::Table {
        toml::from_str(self.defaults).expect("the built-in files are valid (tested)")
    }

    /// Returns where this file is in `directory`.
    pub(crate) fn path(self, directory: &Path) -> PathBuf {
        directory.join(self.name)
    }

    /// Returns this file's text in `directory`, or its built-in version if
    /// it is missing, and where it came from.
    fn text(self, directory: &Path) -> Result<(String, PathBuf), ConfigError> {
        let path = self.path(directory);
        match std::fs::read_to_string(&path) {
            Ok(text) => Ok((text, path)),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok((
                self.defaults.to_owned(),
                PathBuf::from(format!("(built-in) {}", self.name)),
            )),
            Err(error) => Err(ConfigError::Read { path, error }),
        }
    }
}

/// The validated configuration.
#[derive(Debug, Clone)]
pub struct Config {
    /// Key and mouse bindings (`bindings.toml`).
    pub(crate) bindings: Bindings,
    /// How vaht behaves (`settings.toml`).
    pub(crate) settings: Settings,
    /// What happens to particular windows (`rules.toml`).
    pub(crate) rules: Rules,
    /// The menus (`menus.toml`).
    pub(crate) menus: Menus,
    /// How each output is set up (`outputs.toml`).
    pub(crate) outputs: OutputSettings,
    /// How everything vaht draws looks on each output: the styles
    /// `settings.toml` names.
    pub(crate) looks: Looks,
}

impl Config {
    /// Every configuration file vaht reads.
    pub const FILES: [ConfigFile; 5] = [
        ConfigFile {
            name: "bindings.toml",
            defaults: include_str!("config/defaults/bindings.toml"),
        },
        ConfigFile {
            name: "settings.toml",
            defaults: include_str!("config/defaults/settings.toml"),
        },
        ConfigFile {
            name: "rules.toml",
            defaults: include_str!("config/defaults/rules.toml"),
        },
        ConfigFile {
            name: "menus.toml",
            defaults: include_str!("config/defaults/menus.toml"),
        },
        ConfigFile {
            name: "outputs.toml",
            defaults: include_str!("config/defaults/outputs.toml"),
        },
    ];

    /// Returns what the person chose for the program of `role`.
    #[must_use]
    pub fn program_choice(&self, role: ProgramRole) -> &ProgramChoice {
        self.settings.programs.choice(role)
    }

    /// Returns what the person chose for the notification daemon vaht starts.
    #[must_use]
    pub fn notification_daemon_choice(&self) -> &NotificationDaemonChoice {
        &self.settings.programs.notifications
    }

    /// Returns the file clients call `which`.
    ///
    /// # Panics
    ///
    /// Never: every file clients name is one vaht reads, as a test checks.
    #[must_use]
    pub(crate) fn file(which: vaht_ipc::ConfigFile) -> ConfigFile {
        Self::FILES
            .into_iter()
            .find(|file| file.name == which.file_name())
            .expect("every file clients name is one vaht reads")
    }

    /// Reads and validates the configuration in `directory`; a missing file,
    /// or a missing directory, means that file's built-in version.
    ///
    /// # Errors
    ///
    /// Returns the first problem found: a file that cannot be read, or one
    /// that is not valid, with the line and column of the problem.
    pub fn load(directory: &Path) -> Result<Self, ConfigError> {
        Self::load_with(directory, &InPlaceChanges::default())
    }

    /// Returns the JSON Schema of `file`.
    #[must_use]
    pub fn schema(file: vaht_ipc::ConfigFile) -> &'static serde_json::Value {
        schema::schema_of(file)
    }

    /// Returns every problem in the configuration in `directory`, a sentence each.
    ///
    /// A sentence has the file, the setting, what is wrong, and what vaht uses
    /// instead; empty if all of it is valid. Where [`Config::load`] stops at
    /// the first, this finds them all, as a running vaht does.
    #[must_use]
    pub fn problems(directory: &Path) -> Vec<String> {
        Self::load_lenient(directory, &InPlaceChanges::default(), None)
            .problems
            .iter()
            .map(ToString::to_string)
            .collect()
    }

    /// Reads and validates the configuration in `directory`, as
    /// [`Config::load`] does, with what `changes` changes.
    ///
    /// # Errors
    ///
    /// Returns the first problem found, as [`Config::load`] does, or what
    /// is wrong with what is changed.
    pub(crate) fn load_with(
        directory: &Path,
        changes: &InPlaceChanges,
    ) -> Result<Self, ConfigError> {
        let [bindings, settings, rules, menus, outputs] = Self::FILES;
        let settings = Self::strict_settings(settings, directory, &changes.settings)?;
        let look = settings.look_with_variants();
        if let Some((_, variant)) = look.missing_variants().into_iter().next() {
            return Err(ConfigError::MissingStyleVariant { variant });
        }
        if let Some(problem) = look.variants.problems().into_iter().next() {
            return Err(problem.into());
        }
        let interface = settings.interface_with_variants();
        if let Some((_, variant)) = interface.missing_variants().into_iter().next() {
            return Err(ConfigError::MissingInterfaceVariant { variant });
        }
        if let Some(problem) = interface.variants.problems().into_iter().next() {
            return Err(problem.into());
        }
        let looks = Looks::read(look, |_, variant| Self::strict_style(directory, variant))?;
        let config = Self {
            bindings: if changes.bindings.is_empty() {
                bindings.read(directory)?
            } else {
                changes
                    .bindings
                    .read(directory)
                    .map_err(|message| ConfigError::Changed { message })?
            },
            settings,
            rules: if changes.rules.is_empty() {
                rules.read(directory)?
            } else {
                changes
                    .rules
                    .read(directory)
                    .map_err(|message| ConfigError::Changed { message })?
            },
            menus: if changes.menus.is_empty() {
                menus.read(directory)?
            } else {
                changes
                    .menus
                    .read(directory)
                    .map_err(|message| ConfigError::Changed { message })?
            },
            outputs: if changes.outputs.is_empty() {
                outputs.read(directory)?
            } else {
                changes
                    .outputs
                    .read(directory)
                    .map_err(|message| ConfigError::Changed { message })?
            },
            looks,
        };
        config.check_custom_menus()?;
        config.check_key_modes()?;
        config.check_taskbar_buttons()?;
        config.check_click_buttons()?;
        Ok(config)
    }

    /// Reads the style of `variant` with its options; the first problem is an
    /// error.
    fn strict_style(
        directory: &Path,
        variant: &ResolvedStyleVariant,
    ) -> Result<Style, ConfigError> {
        // No style chosen is the default style, which is a file like any other
        // (a user's, or the installed one) and only falls back to the copy built in.
        let style = StyleFile::load(directory, &variant.name.style, &variant.style_options)?;
        match style.option_problems().first() {
            Some(problem) => Err(ConfigError::StyleOption {
                variant: variant.name.clone(),
                message: problem.clone(),
            }),
            None => Ok(style),
        }
    }

    /// Reads `file` (`settings.toml`) with `overrides`; the first problem is
    /// an error.
    fn strict_settings(
        file: ConfigFile,
        directory: &Path,
        overrides: &SettingOverrides,
    ) -> Result<Settings, ConfigError> {
        if overrides.is_empty() {
            // The file alone, so its errors say line and column.
            return file.read::<Settings>(directory);
        }
        let mut user = file.read_table(directory)?;
        overrides
            .apply_to(&mut user)
            .and_then(|()| Settings::from_table(user))
            .map_err(|message| ConfigError::Changed { message })
    }

    /// Makes sure every `custom-menu` names a menu `menus.toml` has.
    ///
    /// # Errors
    ///
    /// Returns the first one that does not, and the file naming it.
    fn check_custom_menus(&self) -> Result<(), ConfigError> {
        let named = [
            (
                "bindings.toml",
                self.bindings.commands().collect::<Vec<_>>(),
            ),
            ("menus.toml", self.menus.commands().collect::<Vec<_>>()),
        ];
        for (file, commands) in named {
            for name in commands.iter().flat_map(|command| command.custom_menus()) {
                if self.menus.get(name).is_none() {
                    return Err(ConfigError::UnknownMenu {
                        file,
                        name: name.to_owned(),
                    });
                }
            }
        }
        Ok(())
    }

    /// Makes sure every `click-button` names a button `[taskbar.buttons]`
    /// describes.
    ///
    /// # Errors
    ///
    /// Returns the first one that does not, and the file naming it.
    fn check_click_buttons(&self) -> Result<(), ConfigError> {
        let named = [
            (
                "bindings.toml",
                self.bindings.commands().collect::<Vec<_>>(),
            ),
            ("menus.toml", self.menus.commands().collect::<Vec<_>>()),
        ];
        for (file, commands) in named {
            for name in commands.iter().flat_map(|command| command.click_buttons()) {
                if !self.settings.taskbar.buttons.contains_key(name) {
                    return Err(ConfigError::UnknownButton {
                        file,
                        name: name.to_owned(),
                    });
                }
            }
        }
        Ok(())
    }

    /// Makes sure every `key-mode` names a mode `bindings.toml` has, or
    /// the default one.
    ///
    /// # Errors
    ///
    /// Returns the first one that does not, and the file naming it.
    fn check_key_modes(&self) -> Result<(), ConfigError> {
        let named = [
            (
                "bindings.toml",
                self.bindings.commands().collect::<Vec<_>>(),
            ),
            ("menus.toml", self.menus.commands().collect::<Vec<_>>()),
        ];
        for (file, commands) in named {
            for name in commands.iter().flat_map(|command| command.key_modes()) {
                if name != KeyModeSwitch::DEFAULT && !self.bindings.has_key_mode(name) {
                    return Err(ConfigError::UnknownKeyMode {
                        file,
                        name: name.to_owned(),
                    });
                }
            }
        }
        self.bindings
            .check_popups()
            .map_err(|message| ConfigError::BadKeyModePopup { message })
    }

    /// Checks the taskbar buttons the taskbars list.
    ///
    /// Every `button:<name>` must be one `[taskbar.buttons]` describes, each
    /// must have a label or an icon, and what a click runs must name menus and
    /// key modes that exist.
    ///
    /// # Errors
    ///
    /// Returns the first that does not.
    fn check_taskbar_buttons(&self) -> Result<(), ConfigError> {
        let buttons = &self.settings.taskbar.buttons;
        let refused = |message| Err(ConfigError::BadTaskbarButton { message });
        for widget in self.settings.listed_taskbar_widgets() {
            if let TaskbarWidget::Button(name) = widget
                && !buttons.contains_key(name.as_str())
            {
                return refused(format!(
                    "`{}` names no [taskbar.buttons.{}]",
                    name.as_widget(),
                    name.as_str()
                ));
            }
        }
        for (name, button) in buttons {
            if !button.has_face() {
                return refused(format!(
                    "[taskbar.buttons.{name}] needs a `label`, an `icon` or both"
                ));
            }
            for command in button.commands() {
                // A button clicking a button could click itself without end.
                if !command.click_buttons().is_empty() {
                    return refused(format!(
                        "[taskbar.buttons.{name}]: a button cannot run `click-button`"
                    ));
                }
                if let Some(menu) = command
                    .custom_menus()
                    .into_iter()
                    .find(|menu| self.menus.get(menu).is_none())
                {
                    return refused(format!(
                        "[taskbar.buttons.{name}]: `custom-menu {menu}` names no menu in menus.toml"
                    ));
                }
                if let Some(mode) = command.key_modes().into_iter().find(|&mode| {
                    mode != KeyModeSwitch::DEFAULT && !self.bindings.has_key_mode(mode)
                }) {
                    return refused(format!(
                        "[taskbar.buttons.{name}]: `key-mode {mode}` names no [key_modes.{mode}] \
                         in bindings.toml"
                    ));
                }
            }
        }
        Ok(())
    }

    /// Notes that the displays connected are `displays`, which what one output
    /// is given may be given by; returns whether they were others.
    pub(crate) fn show_on(&mut self, displays: DisplayNames) -> bool {
        if self.settings.displays == displays {
            return false;
        }
        self.looks.show_on(displays.clone());
        self.settings.displays = displays;
        true
    }

    /// Returns the style the settings name for every output without one of
    /// its own.
    #[must_use]
    pub(crate) fn style(&self) -> &Style {
        self.looks.common()
    }

    /// Returns the built-in configuration, which every file's absence gives.
    ///
    /// # Panics
    ///
    /// Panics if a built-in file is invalid; a unit test makes sure none is.
    #[must_use]
    pub fn built_in() -> Self {
        let [bindings, _, _, menus, _] = Self::FILES;
        Self {
            bindings: toml::from_str(bindings.defaults)
                .expect("the built-in bindings are valid (tested)"),
            settings: Settings::default(),
            rules: Rules::default(),
            menus: toml::from_str(menus.defaults).expect("the built-in menus are valid (tested)"),
            outputs: OutputSettings::default(),
            looks: Looks::of_one(Style::built_in()),
        }
    }

    /// Returns every interface setting as the built-in interface variant has
    /// it.
    #[must_use]
    pub fn built_in_interface() -> vaht_ipc::InterfaceSettings {
        settings::built_in_interface()
    }
}

/// Why the configuration could not be loaded.
#[derive(Debug, thiserror::Error)]
pub enum ConfigError {
    /// A file exists but could not be read.
    #[error("could not read {}", path.display())]
    Read {
        /// The file.
        path: PathBuf,
        /// Why.
        #[source]
        error: io::Error,
    },

    /// A file is not valid.
    #[error("{}:{line}:{column}: {message}", path.display())]
    Invalid {
        /// The file.
        path: PathBuf,
        /// The line of the problem, counting from 1.
        line: usize,
        /// The column of the problem, counting from 1.
        column: usize,
        /// What is wrong.
        message: String,
    },

    /// What is changed in place (`set-setting`, the settings windows) is not
    /// valid.
    #[error("what is changed in place: {message}")]
    Changed {
        /// What is wrong.
        message: String,
    },

    /// A `click-button` names a button `settings.toml` does not describe.
    #[error("{file}: `click-button {name}` names no [taskbar.buttons.{name}]")]
    UnknownButton {
        /// The file naming it.
        file: &'static str,
        /// The button's name.
        name: String,
    },

    /// A `custom-menu` names a menu `menus.toml` does not have.
    #[error("{file}: `custom-menu {name}` names no [menu.{name}] in menus.toml")]
    UnknownMenu {
        /// The file naming it.
        file: &'static str,
        /// The menu's name.
        name: String,
    },

    /// A taskbar button of the user's own that does not work.
    ///
    /// It is listed but not described, shows nothing, or runs something that
    /// does not exist.
    #[error("settings.toml: {message}")]
    BadTaskbarButton {
        /// What is wrong.
        message: String,
    },

    /// A `key-mode` names a mode `bindings.toml` does not have.
    #[error("{file}: `key-mode {name}` names no [key_modes.{name}] in bindings.toml")]
    UnknownKeyMode {
        /// The file naming it.
        file: &'static str,
        /// The mode's name.
        name: String,
    },

    /// A key mode's popup says something that cannot be.
    #[error("bindings.toml: {message}")]
    BadKeyModePopup {
        /// What is wrong.
        message: String,
    },

    /// A file could not be written.
    #[error("could not write {}", path.display())]
    Write {
        /// The file.
        path: PathBuf,
        /// Why.
        #[source]
        error: io::Error,
    },

    /// A choice of a style's option cannot be used.
    #[error("style `{variant}`: {message}")]
    StyleOption {
        /// The style variant that makes it.
        variant: StyleVariantName,
        /// What is wrong.
        message: String,
    },

    /// The settings name a style variant there is none of.
    #[error("there is no style variant {variant}")]
    MissingStyleVariant {
        /// What is named.
        variant: StyleVariantName,
    },

    /// A style variant has a parent it cannot have.
    #[error(transparent)]
    StyleVariant(#[from] VariantProblem<StyleVariantName>),

    /// The settings name an interface variant there is none of.
    #[error("there is no interface variant {variant}")]
    MissingInterfaceVariant {
        /// What is named.
        variant: InterfaceVariantName,
    },

    /// An interface variant has a name or a parent it cannot have.
    #[error(transparent)]
    InterfaceVariant(#[from] VariantProblem<InterfaceVariantName>),

    /// The settings name a style by something other than a plain
    /// name.
    #[error("not a {kind} name: {name:?} (a {kind} is {directory}/<name>.toml)")]
    LibraryName {
        /// What it is: `style`.
        kind: &'static str,
        /// The directory of its kind.
        directory: &'static str,
        /// The name as written.
        name: String,
    },

    /// The style the settings name exists nowhere vaht looks.
    #[error(
        "no {kind} `{name}`: looked for {}",
        searched.iter().map(|path| path.display().to_string()).collect::<Vec<_>>().join(" and ")
    )]
    MissingInLibrary {
        /// What it is: `style`.
        kind: &'static str,
        /// The name the settings gave.
        name: String,
        /// Where vaht looked.
        searched: Vec<PathBuf>,
    },
}

impl ConfigError {
    /// Describes `error`, found in `text` read from `path`, by line and
    /// column.
    pub(crate) fn invalid(path: PathBuf, text: &str, error: &toml::de::Error) -> Self {
        let offset = error.span().map_or(0, |span| span.start);
        let before = text.get(..offset).unwrap_or(text);
        let line = before.matches('\n').count() + 1;
        let column = before
            .rsplit('\n')
            .next()
            .map_or(0, |start| start.chars().count())
            + 1;
        Self::Invalid {
            path,
            line,
            column,
            message: error.message().trim_end().to_owned(),
        }
    }
}

#[cfg(test)]
mod tests {
    use rstest::rstest;

    use super::*;

    #[test]
    fn every_file_clients_name_is_one_vaht_reads() {
        use vaht_ipc::ConfigFile as Named;
        for which in [
            Named::Settings,
            Named::Outputs,
            Named::Bindings,
            Named::Rules,
            Named::Menus,
        ] {
            assert_eq!(Config::file(which).name, which.file_name());
        }
    }

    #[test]
    fn a_custom_menu_must_be_one_menus_toml_has() {
        let directory =
            tempfile::tempdir().expect("the system's temporary directory takes new directories");
        std::fs::write(
            directory.path().join("bindings.toml"),
            "[keys]\nF1 = \"custom-menu games\"\n",
        )
        .expect("a test's temporary directory takes files");
        let error = Config::load(directory.path()).expect_err("no such menu");
        assert_eq!(
            error.to_string(),
            "bindings.toml: `custom-menu games` names no [menu.games] in menus.toml"
        );
        std::fs::write(
            directory.path().join("menus.toml"),
            "[menu.root]\nitems = []\n[menu.window]\nitems = []\n\
             [menu.workspace]\nitems = []\n[menu.games]\nitems = []\n",
        )
        .expect("a test's temporary directory takes files");
        Config::load(directory.path()).expect("the menu is there now");
    }

    #[test]
    fn click_button_must_name_a_button_settings_toml_describes() {
        let directory =
            tempfile::tempdir().expect("the system's temporary directory takes new directories");
        let bindings = |button: &str| {
            std::fs::write(
                directory.path().join("bindings.toml"),
                format!("[keys]\nF1 = \"click-button {button}\"\n"),
            )
            .expect("a test's temporary directory takes files");
            Config::load(directory.path())
        };
        bindings("root-menu").expect("vaht's own button is always there");
        assert_eq!(
            bindings("games").expect_err("no such button").to_string(),
            "bindings.toml: `click-button games` names no [taskbar.buttons.games]"
        );
        std::fs::write(
            directory.path().join("settings.toml"),
            "[taskbar.buttons.games]\nlabel = \"Games\"\nclicks = { Left = \"raise\" }\n",
        )
        .expect("a test's temporary directory takes files");
        bindings("games").expect("described now");
        bindings("root-menu").expect("and still there beside another");
    }

    #[test]
    fn a_button_cannot_click_a_button() {
        let directory =
            tempfile::tempdir().expect("the system's temporary directory takes new directories");
        std::fs::write(
            directory.path().join("settings.toml"),
            "[taskbar.buttons.root-menu]\nlabel = \"x\"\n\
             clicks = { Left = \"click-button root-menu\" }\n",
        )
        .expect("a test's temporary directory takes files");
        let error = Config::load(directory.path()).expect_err("it would click itself");
        assert!(
            error.to_string().contains("cannot run `click-button`"),
            "{error}"
        );
    }

    #[rstest]
    #[case::undescribed(
        "[interface_variants.mine.taskbar]\nwidgets = [\"button:menu\"]\n",
        "`button:menu` names no [taskbar.buttons.menu]"
    )]
    #[case::faceless(
        "[taskbar.buttons.menu]\n",
        "[taskbar.buttons.menu] needs a `label`, an `icon` or both"
    )]
    #[case::unknown_menu(
        "[taskbar.buttons.menu]\nlabel = \"Menu\"\nclicks = { Left = \"custom-menu games\" }\n",
        "[taskbar.buttons.menu]: `custom-menu games` names no menu in menus.toml"
    )]
    fn a_taskbar_button_that_cannot_work_is_reported(#[case] settings: &str, #[case] wrong: &str) {
        let directory =
            tempfile::tempdir().expect("the system's temporary directory takes new directories");
        std::fs::write(directory.path().join("settings.toml"), settings)
            .expect("a test's temporary directory takes files");
        let error = Config::load(directory.path()).expect_err("refused");
        assert_eq!(error.to_string(), format!("settings.toml: {wrong}"));
        // A running vaht keeps the rest of the settings, and says so.
        let problems = Config::problems(directory.path());
        assert!(
            problems.iter().any(|problem| problem.contains(wrong)),
            "{problems:?}"
        );
    }

    #[test]
    fn a_missing_directory_gives_the_valid_built_in_files() {
        let loaded = Config::load(Path::new("/nonexistent/vaht-config"));
        assert!(loaded.is_ok(), "{loaded:?}");
        let _ = Config::built_in();
    }

    #[test]
    fn a_problem_is_reported_by_file_line_and_column() {
        let text = "[keys]\n\"Alt+F4\" = \"close\"\n\"Alt+F5\" = \"explode\"\n";
        let error = toml::from_str::<Bindings>(text).expect_err("explode is no action");
        let ConfigError::Invalid {
            line,
            column,
            message,
            ..
        } = ConfigError::invalid(PathBuf::from("bindings.toml"), text, &error)
        else {
            panic!("an invalid file is reported as invalid");
        };
        assert_eq!((line, column), (3, 12));
        assert!(message.contains("explode"), "{message}");
    }

    #[rstest]
    #[case::configuration_file("bindings.toml", true)]
    #[case::editor_backup("bindings.toml~", false)]
    #[case::editor_swap_file(".bindings.toml.swp", false)]
    #[case::vim_write_test("4913", false)]
    #[case::other_toml("notes.toml", false)]
    fn only_configuration_file_names_count(#[case] name: &str, #[case] is_named: bool) {
        assert_eq!(ConfigFile::is_named(OsStr::new(name)), is_named);
    }
}
