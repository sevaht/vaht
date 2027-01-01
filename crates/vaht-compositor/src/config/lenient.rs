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

use std::collections::BTreeSet;
use std::convert::Infallible;
use std::fmt;
use std::path::Path;

use vaht_ipc::{
    Interface, InterfaceVariants, InterfaceWithVariants, LookWithVariants, ResolvedStyleVariant,
    Scope, StyleVariants,
};
use vaht_ui::Style;

use super::in_place::ChangedInPlace;
use super::{Config, ConfigFile, InPlaceChanges, Looks, SettingOverrides, Settings, StyleFile};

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
    /// The setting, if the problem is one setting's (`taskbar.max_rows`).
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
        let mut reading = Reading {
            directory,
            instead,
            problems: Vec::new(),
            dropped_changes: Vec::new(),
        };
        let settings = reading.settings(settings_file, &changes.settings, &fallback.settings);
        let bindings = reading.changed_file(bindings_file, &changes.bindings, &fallback.bindings);
        let rules = reading.changed_file(rules_file, &changes.rules, &fallback.rules);
        let menus = reading.changed_file(menus_file, &changes.menus, &fallback.menus);
        let outputs = reading.changed_file(outputs_file, &changes.outputs, &fallback.outputs);
        let looks = reading.looks(&settings);
        let mut config = Self {
            bindings,
            settings,
            rules,
            menus,
            outputs,
            looks,
        };
        let Reading {
            mut problems,
            dropped_changes,
            ..
        } = reading;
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
            dropped_changes,
        }
    }
}

/// The files of one configuration directory being read leniently, and what
/// could not be used of them so far.
struct Reading<'directory> {
    /// The configuration directory.
    directory: &'directory Path,
    /// What a file that cannot be used is replaced by.
    instead: Instead,
    /// What could not be used, in the order found.
    problems: Vec<ConfigProblem>,
    /// The files whose changes made in place could not be applied.
    dropped_changes: Vec<vaht_ipc::ConfigFile>,
}

impl Reading<'_> {
    /// The most settings left out of `settings.toml` before it is given up
    /// on, so a loop cannot run away.
    const MOST_LEFT_OUT: usize = 200;

    /// Reads `file` as a `T`, or returns `fallback` with a problem noted if
    /// it is not valid.
    fn file<T>(&mut self, file: ConfigFile, fallback: &T) -> T
    where
        T: serde::de::DeserializeOwned + Clone,
    {
        file.read::<T>(self.directory).unwrap_or_else(|error| {
            self.problems.push(ConfigProblem {
                file: file.name.to_owned(),
                key: None,
                message: error.to_string(),
                instead: self.instead,
            });
            fallback.clone()
        })
    }

    /// Reads `file` with `changes` made in place, or without them, noted as
    /// dropped, if they cannot be.
    fn changed_file<T, Changes>(&mut self, file: ConfigFile, changes: &Changes, fallback: &T) -> T
    where
        T: serde::de::DeserializeOwned + Clone,
        Changes: ChangedInPlace<Read = T>,
    {
        if changes.is_empty() {
            return self.file(file, fallback);
        }
        match changes.read(self.directory) {
            Ok(read) => read,
            Err(message) => {
                self.problems.push(ConfigProblem {
                    file: format!(
                        "the {} changed in place",
                        Changes::FILE.file_name().trim_end_matches(".toml")
                    ),
                    key: None,
                    message,
                    instead: Instead::Left,
                });
                self.dropped_changes.push(Changes::FILE);
                self.file(file, fallback)
            }
        }
    }

    /// Reads `settings.toml` (with `overrides`), a setting at a time.
    ///
    /// One that does not deserialize is left out, so it is the default. A file
    /// that is not even TOML is replaced by `fallback`.
    fn settings(
        &mut self,
        file: ConfigFile,
        overrides: &SettingOverrides,
        fallback: &Settings,
    ) -> Settings {
        let mut user = match file.read_table(self.directory) {
            Ok(table) => table,
            Err(error) => {
                self.problems.push(ConfigProblem {
                    file: file.name.to_owned(),
                    key: None,
                    message: error.to_string(),
                    instead: self.instead,
                });
                return fallback.clone();
            }
        };
        if !overrides.is_empty() {
            let mut changed = user.clone();
            match overrides.apply_to(&mut changed) {
                Ok(()) => user = changed,
                Err(message) => {
                    self.dropped_changes.push(vaht_ipc::ConfigFile::Settings);
                    self.problems.push(ConfigProblem {
                        file: "the settings changed in place".to_owned(),
                        key: None,
                        message,
                        instead: Instead::Default,
                    });
                }
            }
        }
        if !self.drop_invalid(&mut user, file.name) {
            user = toml::Table::new();
        }
        Settings::from_table(user).unwrap_or_else(|message| {
            self.problems.push(ConfigProblem {
                file: file.name.to_owned(),
                key: None,
                message,
                instead: Instead::Default,
            });
            Settings::default()
        })
    }

    /// Reads the styles `settings` name.
    ///
    /// One that cannot be read is the built-in one, and a choice of an option
    /// it has not is left out. What several variants have from one parent is
    /// noted once.
    fn looks(&mut self, settings: &Settings) -> Looks {
        let directory = self.directory;
        let look = settings.look_with_variants();
        self.style_variants(&look);
        self.interface_variants(&settings.interface_with_variants());
        let problems = &mut self.problems;
        let mut noted = BTreeSet::new();
        let mut note = |style: &str, problem: ConfigProblem| {
            if noted.insert((style.to_owned(), problem.message.clone())) {
                problems.push(problem);
            }
        };
        let read = |scope: &Scope, variant: &ResolvedStyleVariant| {
            let name = &variant.name.style;
            // No style chosen is the default style, which is a file like any
            // other and only falls back to the copy built in.
            let style =
                StyleFile::load(directory, name, &variant.style_options).unwrap_or_else(|error| {
                    note(
                        name,
                        ConfigProblem {
                            file: format!("style {name}"),
                            key: scope
                                .look_key(&["style"])
                                .filter(|_| !scope.is_everywhere())
                                .map(|key| key.to_string()),
                            message: error.to_string(),
                            instead: Instead::BuiltIn,
                        },
                    );
                    Style::built_in()
                });
            for message in style.option_problems() {
                note(
                    name,
                    ConfigProblem {
                        file: format!("style {}", variant.name),
                        key: None,
                        message: message.clone(),
                        instead: Instead::Left,
                    },
                );
            }
            Ok::<_, Infallible>(style)
        };
        match Looks::read(look, read) {
            Ok(looks) => looks,
            Err(never) => match never {},
        }
    }

    /// Notes what `look` names of style variants that is not there, and what is
    /// wrong with their parents.
    fn style_variants(&mut self, look: &LookWithVariants) {
        let missing = look
            .missing_variants()
            .into_iter()
            .map(|(scope, variant)| ConfigProblem {
                file: "settings.toml or the output profile in use".to_owned(),
                key: scope
                    .look_key(&["style_variant"])
                    .map(|key| key.to_string()),
                message: format!("there is no style variant {variant}"),
                instead: Instead::Left,
            });
        let misplaced = look
            .variants
            .problems()
            .into_iter()
            .map(|problem| ConfigProblem {
                file: "settings.toml".to_owned(),
                key: StyleVariants::key_of(problem.variant(), &["parent"])
                    .map(|key| key.to_string()),
                message: problem.to_string(),
                instead: Instead::Left,
            });
        self.problems.extend(missing.chain(misplaced));
    }

    /// Notes what `interface` names of interface variants that is not there, and
    /// what is wrong with their names and parents.
    fn interface_variants(&mut self, interface: &InterfaceWithVariants) {
        let missing = interface
            .missing_variants()
            .into_iter()
            .map(|(scope, variant)| ConfigProblem {
                file: "settings.toml or the output profile in use".to_owned(),
                key: Some(Interface::variant_key(&scope).to_string()),
                message: format!("there is no interface variant {variant}"),
                instead: Instead::Left,
            });
        let misplaced = interface
            .variants
            .problems()
            .into_iter()
            .map(|problem| ConfigProblem {
                file: "settings.toml".to_owned(),
                key: InterfaceVariants::key_of(problem.variant(), &["parent"])
                    .map(|key| key.to_string()),
                message: problem.to_string(),
                instead: Instead::Left,
            });
        self.problems.extend(missing.chain(misplaced));
    }

    /// Takes out of `table` each setting that does not deserialize, noting
    /// each against `file`. Returns false if the table cannot be made valid
    /// that way (the problem is noted), so it should not be used.
    fn drop_invalid(&mut self, table: &mut toml::Table, file: &str) -> bool {
        for _ in 0..Self::MOST_LEFT_OUT {
            let result: Result<Settings, _> =
                serde_path_to_error::deserialize(toml::Value::Table(table.clone()));
            let Err(error) = result else {
                return true;
            };
            let message = error.inner().message().trim_end().to_owned();
            let key = key_of(error.path());
            if key.is_empty() || !leave_out(table, &key) {
                self.problems.push(ConfigProblem {
                    file: file.to_owned(),
                    key: None,
                    message,
                    instead: Instead::Default,
                });
                return false;
            }
            self.problems.push(ConfigProblem {
                file: file.to_owned(),
                key: Some(key.join(".")),
                message,
                instead: Instead::Default,
            });
        }
        false
    }
}

/// Returns the key `path` is in.
///
/// Its leading names, up to the first place a list or a variant begins (a bad
/// item leaves out the whole list).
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

#[cfg(test)]
mod tests {
    use super::*;

    /// Writes `files` into a new configuration directory.
    fn directory(files: &[(&str, &str)]) -> tempfile::TempDir {
        let directory =
            tempfile::tempdir().expect("the system's temporary directory takes new directories");
        for (name, text) in files {
            let path = directory.path().join(name);
            if let Some(parent) = path.parent() {
                std::fs::create_dir_all(parent)
                    .expect("a test's temporary directory takes directories");
            }
            std::fs::write(path, text).expect("a test's temporary directory takes files");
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
            "[focus]\nmodel = \"sloppy\"\n[taskbar]\nmax_rows = 4\nnonsense = true\n\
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
            (1, 4),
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
            "[interface]\nvariant = \"mine\"\n\
             [interface_variants.mine.taskbar]\nrows = 0\nedge = \"top\"\n\
             [blur]\npasses = 99\n",
        )]));
        let mut keys: Vec<_> = loaded
            .problems
            .iter()
            .filter_map(|problem| problem.key.clone())
            .collect();
        keys.sort();
        assert_eq!(
            keys,
            ["blur.passes", "interface_variants.mine.taskbar.rows"]
        );
        assert_eq!(
            loaded.config.settings.taskbar_on("DP-1", None).edge,
            super::super::TaskbarEdge::Top,
            "the valid neighbor of a bad key stays"
        );
    }

    #[test]
    fn a_bad_item_in_a_list_leaves_out_that_list() {
        let loaded = load(&directory(&[(
            "settings.toml",
            "[interface]\nvariant = \"mine\"\n\
             [interface_variants.mine.taskbar]\nwidgets = [\"clock\", \"pager\"]\nrows = 2\n",
        )]));
        assert_eq!(
            loaded
                .problems
                .iter()
                .filter_map(|problem| problem.key.as_deref())
                .collect::<Vec<_>>(),
            ["interface_variants.mine.taskbar.widgets"]
        );
        let taskbar = loaded.config.settings.taskbar_on("DP-1", None);
        assert_eq!(taskbar.row_range(), (2, 2));
    }

    #[test]
    fn a_file_that_is_not_toml_is_replaced_and_the_others_are_used() {
        let loaded = load(&directory(&[
            ("settings.toml", "[taskbar]\nmax_rows = 3\n"),
            ("outputs.toml", "this is [not toml"),
        ]));
        assert_eq!(loaded.problems.len(), 1);
        assert_eq!(loaded.problems[0].file, "outputs.toml");
        assert_eq!(loaded.problems[0].instead, Instead::BuiltIn);
        assert_eq!(loaded.config.settings.taskbar.row_range(), (1, 3));
    }

    #[test]
    fn a_file_that_is_not_valid_is_replaced_by_the_one_in_effect_on_a_reload() {
        let good = directory(&[("settings.toml", "[taskbar]\nmax_rows = 3\n")]);
        let before = load(&good).config;
        let broken = directory(&[("settings.toml", "[taskbar\nmax_rows = ")]);
        let loaded = Config::load_lenient(broken.path(), &InPlaceChanges::default(), Some(&before));
        assert_eq!(loaded.problems.len(), 1);
        assert_eq!(loaded.problems[0].instead, Instead::LastGood);
        assert_eq!(
            loaded.config.settings.taskbar.row_range(),
            (1, 3),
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
    fn a_choice_no_option_has_is_noted_once_though_two_variants_have_it() {
        let loaded = load(&directory(&[(
            "settings.toml",
            "style_variant = \"main\"\n[outputs.DP-2]\nstyle_variant = \"plain\"\n\
             [style_variants.classic.main]\nstyle_options = { shading = \"none such\" }\n\
             [style_variants.classic.plain]\nparent = \"main\"\n",
        )]));
        let files: Vec<_> = loaded
            .problems
            .iter()
            .map(|problem| problem.file.as_str())
            .collect();
        assert_eq!(files, ["style classic (main)"], "{:?}", loaded.problems);
    }

    #[test]
    fn variants_that_are_each_others_parent_are_a_problem_and_what_they_say_is_used() {
        let loaded = load(&directory(&[(
            "settings.toml",
            "style_variant = \"a\"\n[style_variants.classic.a]\nparent = \"b\"\n\
             [style_variants.classic.b]\nparent = \"a\"\nstyle_options = { font = \"Serif\" }\n",
        )]));
        let keys: Vec<_> = loaded
            .problems
            .iter()
            .map(|problem| problem.key.as_deref())
            .collect();
        assert_eq!(
            keys,
            [
                Some("style_variants.classic.a.parent"),
                Some("style_variants.classic.b.parent")
            ]
        );
        let options = &loaded.config.looks.common().options().options;
        assert!(
            options
                .iter()
                .any(|option| option.name == "font" && option.chosen == "Serif"),
            "{options:?}"
        );
    }

    #[test]
    fn a_problem_reads_as_a_sentence_saying_what_was_used_instead() {
        let problem = ConfigProblem {
            file: "settings.toml".to_owned(),
            key: Some("taskbar.max_rows".to_owned()),
            message: "rows is at least 1".to_owned(),
            instead: Instead::Default,
        };
        assert_eq!(
            problem.to_string(),
            "settings.toml: taskbar.max_rows: rows is at least 1 (using the default)"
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
        let configuration = directory(&[("settings.toml", "[taskbar]\nmax_rows = 3\n")]);
        let styles = configuration.path().join("styles");
        std::fs::create_dir(&styles).expect("a test's temporary directory takes directories");
        std::fs::write(
            styles.join("classic.toml"),
            "[window.titlebar]\nheight = 33\n",
        )
        .expect("a test's temporary directory takes files");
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
            "layout = \"slim\"\n[taskbar]\nmax_rows = 3\n",
        )]));
        assert_eq!(loaded.problems.len(), 1, "{:?}", loaded.problems);
        assert_eq!(loaded.problems[0].key.as_deref(), Some("layout"));
        assert_eq!(loaded.problems[0].instead, Instead::Default);
        assert_eq!(loaded.config.settings.taskbar.row_range(), (1, 3));
    }
}
