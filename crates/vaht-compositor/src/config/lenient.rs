//! Loading the configuration as much as can be used (02 §2).
//!
//! [`Config::load`] is strict: it returns the first problem and nothing
//! else, which suits `vaht config check` and an edit made in the Global settings window,
//! that must be refused whole. A running vaht should instead use what it can
//! and say loudly what it could not. [`Config::load_lenient`] therefore
//! takes each file on its own: one that cannot be used is replaced by the
//! last good one (or the built-in one, at the start), and `settings.toml` is
//! taken a key at a time, so one misspelled setting leaves every other
//! setting, and every other file, in effect. Each thing left out is a
//! [`ConfigProblem`], which vaht shows on every output until the files are
//! fixed.

use std::convert::Infallible;
use std::fmt;
use std::path::Path;

use vaht_ipc::{LookChoice, Scope};
use vaht_ui::Style;

use super::{
    BindingChanges, Bindings, Config, ConfigFile, InPlaceChanges, Looks, MenuChanges, Menus,
    OutputSettings, RuleChanges, Rules, SettingOverrides, Settings, StyleFile,
};

/// What vaht used in place of something it could not.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Instead {
    /// The setting's default.
    Default,
    /// What the file said when it was last good.
    LastGood,
    /// vaht's built-in version.
    BuiltIn,
    /// Nothing: the thing was left out.
    Left,
}

impl fmt::Display for Instead {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(match self {
            Self::Default => "using the default",
            Self::LastGood => "using what it said before",
            Self::BuiltIn => "using the built-in one",
            Self::Left => "left out",
        })
    }
}

/// Something in the configuration vaht could not use, and what it did
/// about it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ConfigProblem {
    /// The file, as the user knows it (`settings.toml`).
    pub(crate) file: String,
    /// The setting, if the problem is one setting's (`taskbar.rows`).
    pub(crate) key: Option<String>,
    /// What is wrong, as the file's reader says.
    pub(crate) message: String,
    /// What vaht used instead.
    pub(crate) instead: Instead,
}

impl ConfigProblem {
    /// Returns what is wrong, for someone told a change was refused: the
    /// setting and why.
    pub(crate) fn reason(&self) -> String {
        match &self.key {
            Some(key) => format!("{key}: {}", self.message),
            None => self.message.clone(),
        }
    }

    /// Returns the problem in a line short enough for a banner.
    ///
    /// It is without the list of what would have been valid (`, expected one
    /// of ...`) that a reader adds to its message.
    pub(crate) fn brief(&self) -> String {
        let message = self
            .message
            .split(", expected")
            .next()
            .unwrap_or(&self.message);
        let mut line = self.file.clone();
        if let Some(key) = &self.key {
            line.push_str(": ");
            line.push_str(key);
        }
        format!("{line}: {message} ({})", self.instead)
    }
}

impl fmt::Display for ConfigProblem {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "{}", self.file)?;
        if let Some(key) = &self.key {
            write!(formatter, ": {key}")?;
        }
        write!(formatter, ": {} ({})", self.message, self.instead)
    }
}

/// A configuration, and what was left out of it.
#[derive(Debug, Clone)]
pub(crate) struct Loaded {
    /// What can be used.
    pub(crate) config: Config,
    /// What could not, in the order found; empty if all was well.
    pub(crate) problems: Vec<ConfigProblem>,
    /// The files whose changes made in place no longer fit them, and were
    /// not applied.
    pub(crate) dropped_changes: Vec<vaht_ipc::ConfigFile>,
}

impl Config {
    /// The most settings left out of `settings.toml` before it is given up
    /// on, so a loop cannot run away.
    const MOST_LEFT_OUT: usize = 200;

    /// Reads the configuration in `directory`, using everything in it that is valid.
    ///
    /// A file that is not is replaced by its part of `previous` (the
    /// configuration in effect), else the built-in one, and in `settings.toml`
    /// a setting that is not valid is left out, so it is the default.
    /// `changes` are those made in place.
    pub(crate) fn load_lenient(
        directory: &Path,
        changes: &InPlaceChanges,
        previous: Option<&Self>,
    ) -> Loaded {
        let [
            bindings_file,
            settings_file,
            rules_file,
            menus_file,
            outputs_file,
        ] = Self::FILES;
        let built_in = Self::built_in();
        let fallback = previous.unwrap_or(&built_in);
        let instead = if previous.is_some() {
            Instead::LastGood
        } else {
            Instead::BuiltIn
        };
        let mut problems = Vec::new();
        let (settings, dropped_setting_changes) = Self::lenient_settings(
            settings_file,
            directory,
            &changes.settings,
            (fallback, instead),
            &mut problems,
        );
        let (bindings, dropped_binding_changes) = Self::lenient_bindings(
            bindings_file,
            directory,
            &changes.bindings,
            (&fallback.bindings, instead),
            &mut problems,
        );
        let (rules, dropped_rule_changes) = Self::lenient_rules(
            rules_file,
            directory,
            &changes.rules,
            (&fallback.rules, instead),
            &mut problems,
        );
        let (menus, dropped_menu_changes) = Self::lenient_menus(
            menus_file,
            directory,
            &changes.menus,
            (&fallback.menus, instead),
            &mut problems,
        );
        let looks = Self::lenient_looks(directory, &settings, &mut problems);
        let mut config = Self {
            bindings,
            settings,
            rules,
            menus,
            outputs: Self::lenient_file::<OutputSettings>(
                outputs_file,
                directory,
                (&fallback.outputs, instead),
                &mut problems,
            ),
            looks,
        };
        // Bindings and menus name each other's menus and key modes, so when
        // they disagree neither can be trusted: both are replaced.
        if let Err(error) = config
            .check_custom_menus()
            .and_then(|()| config.check_key_modes())
        {
            problems.push(ConfigProblem {
                file: "bindings.toml and menus.toml".to_owned(),
                key: None,
                message: error.to_string(),
                instead,
            });
            config.bindings = fallback.bindings.clone();
            config.menus = fallback.menus.clone();
        }
        // The buttons of the user's own: one that cannot be drawn is not.
        if let Err(error) = config
            .check_taskbar_buttons()
            .and_then(|()| config.check_click_buttons())
        {
            problems.push(ConfigProblem {
                file: "settings.toml".to_owned(),
                key: Some("taskbar.buttons".to_owned()),
                message: error.to_string(),
                instead: Instead::Left,
            });
        }
        Loaded {
            config,
            problems,
            dropped_changes: [
                (vaht_ipc::ConfigFile::Settings, dropped_setting_changes),
                (vaht_ipc::ConfigFile::Bindings, dropped_binding_changes),
                (vaht_ipc::ConfigFile::Rules, dropped_rule_changes),
                (vaht_ipc::ConfigFile::Menus, dropped_menu_changes),
            ]
            .into_iter()
            .filter_map(|(file, is_dropped)| is_dropped.then_some(file))
            .collect(),
        }
    }

    /// Reads `menus.toml` with `changes` made, or without them if they
    /// cannot be; returns whether they could not.
    fn lenient_menus(
        file: ConfigFile,
        directory: &Path,
        changes: &MenuChanges,
        fallback: (&Menus, Instead),
        problems: &mut Vec<ConfigProblem>,
    ) -> (Menus, bool) {
        if !changes.is_empty() {
            match changes.read(directory) {
                Ok(menus) => return (menus, false),
                Err(message) => problems.push(ConfigProblem {
                    file: "the menus changed in place".to_owned(),
                    key: None,
                    message,
                    instead: Instead::Left,
                }),
            }
        }
        let menus = Self::lenient_file::<Menus>(file, directory, fallback, problems);
        (menus, !changes.is_empty())
    }

    /// Reads `rules.toml` with `changes` made, or without them if they
    /// cannot be; returns whether they could not.
    fn lenient_rules(
        file: ConfigFile,
        directory: &Path,
        changes: &RuleChanges,
        fallback: (&Rules, Instead),
        problems: &mut Vec<ConfigProblem>,
    ) -> (Rules, bool) {
        if !changes.is_empty() {
            match changes.read(directory) {
                Ok(rules) => return (rules, false),
                Err(message) => problems.push(ConfigProblem {
                    file: "the rules changed in place".to_owned(),
                    key: None,
                    message,
                    instead: Instead::Left,
                }),
            }
        }
        let rules = Self::lenient_file::<Rules>(file, directory, fallback, problems);
        (rules, !changes.is_empty())
    }

    /// Reads `bindings.toml` with `changes` made, or without them if they
    /// cannot be; returns whether they could not.
    fn lenient_bindings(
        file: ConfigFile,
        directory: &Path,
        changes: &BindingChanges,
        fallback: (&Bindings, Instead),
        problems: &mut Vec<ConfigProblem>,
    ) -> (Bindings, bool) {
        if !changes.is_empty() {
            match changes.read(directory) {
                Ok(bindings) => return (bindings, false),
                Err(message) => problems.push(ConfigProblem {
                    file: "the bindings changed in place".to_owned(),
                    key: None,
                    message,
                    instead: Instead::Left,
                }),
            }
        }
        let bindings = Self::lenient_file::<Bindings>(file, directory, fallback, problems);
        (bindings, !changes.is_empty())
    }

    /// Reads `file` from `directory` as a `T`, or `fallback`'s version of it,
    /// with a problem noted, if it is not valid.
    fn lenient_file<T>(
        file: ConfigFile,
        directory: &Path,
        fallback: (&T, Instead),
        problems: &mut Vec<ConfigProblem>,
    ) -> T
    where
        T: serde::de::DeserializeOwned + Clone,
    {
        file.read::<T>(directory).unwrap_or_else(|error| {
            problems.push(ConfigProblem {
                file: file.name.to_owned(),
                key: None,
                message: error.to_string(),
                instead: fallback.1,
            });
            fallback.0.clone()
        })
    }

    /// Reads the styles `settings` name: one that cannot be read is the
    /// built-in one, and a choice of an option it has not is left out.
    fn lenient_looks(
        directory: &Path,
        settings: &Settings,
        problems: &mut Vec<ConfigProblem>,
    ) -> Looks {
        let read = |scope: &Scope, choice: &LookChoice| {
            let name = Looks::style_name(choice);
            let key = |setting: &str| scope.look_key(&[setting]).join(".");
            // No style chosen is the default style, which is a file like any
            // other and only falls back to the copy built in.
            let style =
                StyleFile::load(directory, name, &choice.style_options).unwrap_or_else(|error| {
                    problems.push(ConfigProblem {
                        file: format!("style {name}"),
                        key: (*scope != Scope::default()).then(|| key("style")),
                        message: error.to_string(),
                        instead: Instead::BuiltIn,
                    });
                    Style::built_in()
                });
            problems.extend(style.option_problems().iter().map(|message| ConfigProblem {
                file: format!("style {name}"),
                key: Some(key("style_options")),
                message: message.clone(),
                instead: Instead::Left,
            }));
            Ok::<_, Infallible>(style)
        };
        match Looks::read(settings.whole_look(), read) {
            Ok(looks) => looks,
            Err(never) => match never {},
        }
    }

    /// Reads `settings.toml` (with `overrides`), a setting at a time.
    ///
    /// One that does not deserialize is left out, so it is the default. A file
    /// that is not even TOML is replaced by `fallback`'s settings. Returns the
    /// settings, and whether `overrides` could not be applied, and were not.
    fn lenient_settings(
        file: ConfigFile,
        directory: &Path,
        overrides: &SettingOverrides,
        fallback: (&Self, Instead),
        problems: &mut Vec<ConfigProblem>,
    ) -> (Settings, bool) {
        let mut dropped_setting_changes = false;
        let mut user = match file.read_table(directory) {
            Ok(table) => table,
            Err(error) => {
                problems.push(ConfigProblem {
                    file: file.name.to_owned(),
                    key: None,
                    message: error.to_string(),
                    instead: fallback.1,
                });
                return (fallback.0.settings.clone(), false);
            }
        };
        if !overrides.is_empty() {
            let mut changed = user.clone();
            match overrides.apply_to(&mut changed) {
                Ok(()) => user = changed,
                Err(message) => {
                    dropped_setting_changes = true;
                    problems.push(ConfigProblem {
                        file: "the settings changed in place".to_owned(),
                        key: None,
                        message,
                        instead: Instead::Default,
                    });
                }
            }
        }
        if !Self::drop_invalid(&mut user, file.name, problems) {
            user = toml::Table::new();
        }
        let settings = Settings::from_table(user).unwrap_or_else(|message| {
            problems.push(ConfigProblem {
                file: file.name.to_owned(),
                key: None,
                message,
                instead: Instead::Default,
            });
            Settings::default()
        });
        (settings, dropped_setting_changes)
    }

    /// Takes out of `table` each setting that does not deserialize, noting
    /// each against `file`. Returns false if the table cannot be made valid
    /// that way (the problem is noted), so it should not be used.
    fn drop_invalid(
        table: &mut toml::Table,
        file: &str,
        problems: &mut Vec<ConfigProblem>,
    ) -> bool {
        for _ in 0..Self::MOST_LEFT_OUT {
            let result: Result<Settings, _> =
                serde_path_to_error::deserialize(toml::Value::Table(table.clone()));
            let Err(error) = result else {
                return true;
            };
            let message = error.inner().message().trim_end().to_owned();
            let key = Self::key_of(error.path());
            if key.is_empty() || !Self::leave_out(table, &key) {
                problems.push(ConfigProblem {
                    file: file.to_owned(),
                    key: None,
                    message,
                    instead: Instead::Default,
                });
                return false;
            }
            problems.push(ConfigProblem {
                file: file.to_owned(),
                key: Some(key.join(".")),
                message,
                instead: Instead::Default,
            });
        }
        false
    }

    /// Returns the key `path` is in: its leading names, up to the first
    /// place a list or a variant begins (a bad item leaves out the whole
    /// list).
    fn key_of(path: &serde_path_to_error::Path) -> Vec<String> {
        path.iter()
            .map_while(|segment| match segment {
                serde_path_to_error::Segment::Map { key } => Some(key.clone()),
                serde_path_to_error::Segment::Seq { .. }
                | serde_path_to_error::Segment::Enum { .. }
                | serde_path_to_error::Segment::Unknown => None,
            })
            .collect()
    }

    /// Takes `key`'s setting out of `table`; returns whether it was there.
    fn leave_out(table: &mut toml::Table, key: &[String]) -> bool {
        let Some((last, parents)) = key.split_last() else {
            return false;
        };
        let mut current = table;
        for part in parents {
            let Some(toml::Value::Table(next)) = current.get_mut(part) else {
                return false;
            };
            current = next;
        }
        current.remove(last).is_some()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Writes `files` into a new configuration directory.
    fn directory(files: &[(&str, &str)]) -> tempfile::TempDir {
        let directory = tempfile::tempdir().expect("a temporary directory");
        for (name, text) in files {
            let path = directory.path().join(name);
            if let Some(parent) = path.parent() {
                std::fs::create_dir_all(parent).expect("a directory");
            }
            std::fs::write(path, text).expect("written");
        }
        directory
    }

    fn load(directory: &tempfile::TempDir) -> Loaded {
        Config::load_lenient(directory.path(), &InPlaceChanges::default(), None)
    }

    #[test]
    fn a_valid_configuration_has_no_problems() {
        let loaded = load(&directory(&[(
            "settings.toml",
            "[focus]\nmodel = \"sloppy\"\n",
        )]));
        assert_eq!(loaded.problems, []);
        assert_eq!(
            loaded.config.settings.focus.model,
            super::super::FocusModel::Sloppy
        );
    }

    #[test]
    fn a_setting_that_is_not_valid_is_left_out_and_the_rest_is_used() {
        let loaded = load(&directory(&[(
            "settings.toml",
            "[focus]\nmodel = \"sloppy\"\n[taskbar]\nrows = 4\nnonsense = true\n\
             [wallpaper]\nimage = \"sky.png\"\n",
        )]));
        let keys: Vec<_> = loaded
            .problems
            .iter()
            .map(|problem| problem.key.clone().unwrap_or_default())
            .collect();
        assert_eq!(
            keys,
            ["taskbar.nonsense"],
            "only the bad key: {:?}",
            loaded.problems
        );
        assert_eq!(loaded.problems[0].instead, Instead::Default);
        let settings = &loaded.config.settings;
        assert_eq!(
            settings.focus.model,
            super::super::FocusModel::Sloppy,
            "valid, kept"
        );
        assert_eq!(
            settings.taskbar.row_range(),
            (4, 4),
            "valid, in the same table: kept"
        );
        assert!(
            settings.wallpaper.image.is_some(),
            "valid, in another table: kept"
        );
    }

    #[test]
    fn a_value_out_of_range_names_its_own_key() {
        let loaded = load(&directory(&[(
            "settings.toml",
            "[taskbar]\nrows = 0\nedge = \"top\"\n[blur]\npasses = 99\n",
        )]));
        let mut keys: Vec<_> = loaded
            .problems
            .iter()
            .filter_map(|problem| problem.key.clone())
            .collect();
        keys.sort();
        assert_eq!(keys, ["blur.passes", "taskbar.rows"]);
        assert_eq!(
            loaded.config.settings.taskbar.edge,
            super::super::TaskbarEdge::Top,
            "the valid neighbor of a bad key stays"
        );
    }

    #[test]
    fn a_bad_item_in_a_list_leaves_out_that_list() {
        let loaded = load(&directory(&[(
            "settings.toml",
            "[taskbar]\nwidgets = [\"clock\", \"pager\"]\nrows = 2\n",
        )]));
        assert_eq!(
            loaded
                .problems
                .iter()
                .filter_map(|problem| problem.key.as_deref())
                .collect::<Vec<_>>(),
            ["taskbar.widgets"]
        );
        assert_eq!(loaded.config.settings.taskbar.row_range(), (2, 2));
    }

    #[test]
    fn a_file_that_is_not_toml_is_replaced_and_the_others_are_used() {
        let loaded = load(&directory(&[
            ("settings.toml", "[taskbar]\nrows = 3\n"),
            ("outputs.toml", "this is [not toml"),
        ]));
        assert_eq!(loaded.problems.len(), 1);
        assert_eq!(loaded.problems[0].file, "outputs.toml");
        assert_eq!(loaded.problems[0].instead, Instead::BuiltIn);
        assert_eq!(loaded.config.settings.taskbar.row_range(), (3, 3));
    }

    #[test]
    fn a_file_that_is_not_valid_is_replaced_by_the_one_in_effect_on_a_reload() {
        let good = directory(&[("settings.toml", "[taskbar]\nrows = 3\n")]);
        let before = load(&good).config;
        let broken = directory(&[("settings.toml", "[taskbar\nrows = ")]);
        let loaded = Config::load_lenient(broken.path(), &InPlaceChanges::default(), Some(&before));
        assert_eq!(loaded.problems.len(), 1);
        assert_eq!(loaded.problems[0].instead, Instead::LastGood);
        assert_eq!(
            loaded.config.settings.taskbar.row_range(),
            (3, 3),
            "what was in effect"
        );
    }

    #[test]
    fn a_missing_menu_is_a_problem_not_a_failure() {
        let loaded = load(&directory(&[(
            "bindings.toml",
            "[keys]\n\"Super+M\" = \"custom-menu nosuch\"\n",
        )]));
        assert_eq!(loaded.problems.len(), 1);
        assert!(
            loaded.problems[0].message.contains("nosuch"),
            "{:?}",
            loaded.problems
        );
    }

    #[test]
    fn a_missing_style_is_a_problem_and_the_built_in_style_is_used() {
        let loaded = load(&directory(&[(
            "settings.toml",
            "style = \"no-such-style\"\n",
        )]));
        assert_eq!(loaded.problems.len(), 1);
        assert!(loaded.problems[0].file.contains("no-such-style"));
        assert_eq!(loaded.problems[0].instead, Instead::BuiltIn);
    }

    #[test]
    fn a_problem_reads_as_a_sentence_saying_what_was_used_instead() {
        let problem = ConfigProblem {
            file: "settings.toml".to_owned(),
            key: Some("taskbar.rows".to_owned()),
            message: "rows is at least 1".to_owned(),
            instead: Instead::Default,
        };
        assert_eq!(
            problem.to_string(),
            "settings.toml: taskbar.rows: rows is at least 1 (using the default)"
        );
    }

    #[test]
    fn a_brief_problem_drops_what_would_have_been_valid() {
        let problem = ConfigProblem {
            file: "settings.toml".to_owned(),
            key: Some("taskbar.windows".to_owned()),
            message: "unknown field `windows`, expected one of `show`, `icons`".to_owned(),
            instead: Instead::Default,
        };
        assert_eq!(
            problem.brief(),
            "settings.toml: taskbar.windows: unknown field `windows` (using the default)"
        );
    }

    #[test]
    fn a_default_toml_of_the_users_is_the_default_style_when_none_is_chosen() {
        let configuration = directory(&[("settings.toml", "[taskbar]\nrows = 2\n")]);
        let styles = configuration.path().join("styles");
        std::fs::create_dir(&styles).expect("a directory");
        std::fs::write(
            styles.join("default.toml"),
            "[window.titlebar]\nheight = 33\n",
        )
        .expect("written");
        let loaded = load(&configuration);
        assert_eq!(loaded.problems, []);
        assert_eq!(
            loaded.config.looks.common().metrics().titlebar_height,
            33,
            "no `style` chosen, so the default's own file, not the copy built in"
        );
    }

    #[test]
    fn a_setting_vaht_does_not_have_is_a_problem_and_the_rest_of_the_settings_stand() {
        let loaded = load(&directory(&[(
            "settings.toml",
            "layout = \"slim\"\n[taskbar]\nrows = 2\n",
        )]));
        assert_eq!(loaded.problems.len(), 1, "{:?}", loaded.problems);
        assert_eq!(loaded.problems[0].key.as_deref(), Some("layout"));
        assert_eq!(loaded.problems[0].instead, Instead::Default);
        assert_eq!(loaded.config.settings.taskbar.row_range(), (2, 2));
    }
}
