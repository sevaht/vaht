//! Changing the files a look is made of: `styles/<name>.toml` and
//! `options/<option>/<choice>.toml` (02 §10).
//!
//! A file is written only once vaht can draw with it. What is installed is
//! never written: changing it makes the user's own copy, which is found first.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use toml_edit::DocumentMut;
use vaht_ipc::{ConfigEdit, StyleFileEdit, StyleFileName, StyleOptionKind};
use vaht_ui::Style;
use vaht_ui::style::options::ChoiceLibrary;

use super::library::{Library, system_directory};
use super::options::{self, OptionLibrary};
use super::{ConfigError, ConfigSource, StyleFile, key_edits};

/// The files looks are made of, the user's and the installed ones.
#[derive(Debug, Clone, Copy)]
pub(crate) struct StyleFiles<'directory> {
    /// The configuration directory.
    directory: &'directory Path,
}

impl<'directory> StyleFiles<'directory> {
    /// The files of the configuration `directory`, and the system's.
    pub(crate) const fn new(directory: &'directory Path) -> Self {
        Self { directory }
    }

    /// Returns the name of every file there is: the styles, then each option's
    /// choices.
    pub(crate) fn names(self) -> Vec<StyleFileName> {
        let library = OptionLibrary::new(self.directory);
        let styles = StyleFile::available(self.directory)
            .into_iter()
            .filter_map(|name| StyleFileName::of_style(&name));
        let choices = library.options().into_iter().flat_map(|option| {
            library
                .choices(&option)
                .into_iter()
                .filter_map(move |choice| StyleFileName::of_choice(&option, &choice))
        });
        styles.chain(choices).collect()
    }

    /// Returns whether the user has a file `name`.
    pub(crate) fn is_yours(self, name: &StyleFileName) -> bool {
        self.own_path(name).is_file()
    }

    /// Returns whether a file `name` comes with vaht.
    pub(crate) fn is_installed(name: &StyleFileName) -> bool {
        Self::is_built_in(name) || Self::path_in(&system_directory(), name).is_file()
    }

    /// Returns the text of the file `name`: the user's, else the installed one.
    ///
    /// # Errors
    ///
    /// Returns an error if there is none, or it cannot be read.
    pub(crate) fn text(self, name: &StyleFileName) -> Result<String, String> {
        let paths = [
            self.own_path(name),
            Self::path_in(&system_directory(), name),
        ];
        match paths.into_iter().find(|path| path.is_file()) {
            Some(path) => std::fs::read_to_string(&path)
                .map_err(|error| ConfigError::Read { path, error }.to_string()),
            None if Self::is_built_in(name) => Ok(Style::BUILT_IN.to_owned()),
            None => Err(format!("there is no {name}")),
        }
    }

    /// Makes `edit` to the file `name`.
    ///
    /// # Errors
    ///
    /// Returns why it cannot be made; no file changes then.
    pub(crate) fn edit(self, name: &StyleFileName, edit: &StyleFileEdit) -> Result<(), String> {
        match edit {
            StyleFileEdit::Put { text } => self.put(name, text),
            StyleFileEdit::Change { edits } => self.change(name, edits),
            StyleFileEdit::Remove {} => self.remove(name),
        }
    }

    /// Makes the user's file `name` say `text`.
    fn put(self, name: &StyleFileName, text: &str) -> Result<(), String> {
        let path = self.own_path(name);
        match name.option() {
            None => StyleFile::at(path.clone())
                .read_text(text, &BTreeMap::new(), &OptionLibrary::new(self.directory))
                .map(|_| ())
                .map_err(|error| error.to_string())?,
            Some(option) => self.check_choice(option, name.name(), text)?,
        }
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)
                .map_err(|error| format!("could not make {}: {error}", parent.display()))?;
        }
        ConfigSource::write_text(path, text).map_err(|error| error.to_string())
    }

    /// Makes `edits` to the file `name`, in a copy of the user's if it is
    /// installed.
    fn change(self, name: &StyleFileName, edits: &[ConfigEdit]) -> Result<(), String> {
        let text = self.text(name)?;
        let mut document: DocumentMut = text
            .parse()
            .map_err(|error: toml_edit::TomlError| format!("{name}: {}", error.message()))?;
        for edit in edits {
            key_edits::apply_within(document.as_table_mut(), None, edit)?;
        }
        self.put(name, &document.to_string())
    }

    /// Removes the user's file `name`.
    fn remove(self, name: &StyleFileName) -> Result<(), String> {
        if !self.is_yours(name) {
            return Err(if Self::is_installed(name) {
                format!("{name} comes with vaht: only a file of yours can be removed")
            } else {
                format!("there is no {name}")
            });
        }
        let path = self.own_path(name);
        std::fs::remove_file(&path)
            .map_err(|error| format!("could not remove {}: {error}", path.display()))
    }

    /// Checks that a style can take `text` as the choice `choice` of `option`.
    ///
    /// The variables a choice may give are the style's to say, so it is tried
    /// with each style that has the option: one must draw with it, and each
    /// variable must be one some style has.
    fn check_choice(self, option: &str, choice: &str, text: &str) -> Result<(), String> {
        let variables = toml::from_str(text)
            .map_err(|error| format!("{option}/{choice}: {}", error.to_string().trim_end()))?;
        let library = WithChoice {
            others: OptionLibrary::new(self.directory),
            option,
            choice,
            variables,
        };
        let mut problem = None;
        let mut ignored: Option<BTreeSet<String>> = None;
        for name in StyleFile::available(self.directory) {
            match self.try_choice(&name, option, choice, &library) {
                None => {}
                Some(Ok(here)) => {
                    ignored = Some(match ignored {
                        Some(ignored) => &ignored & &here,
                        None => here,
                    });
                }
                Some(Err(wrong)) => {
                    problem.get_or_insert(format!("the style {name} cannot use it: {wrong}"));
                }
            }
        }
        let Some(ignored) = ignored else {
            return Err(problem.unwrap_or_else(|| format!("no style has an option `{option}`")));
        };
        match ignored.first() {
            Some(unknown) => Err(format!("no style has a variable `{unknown}` in `{option}`")),
            None => Ok(()),
        }
    }

    /// Reads the style `name` with the choice `choice` of `option` made from
    /// `library`.
    ///
    /// Returns the variables of the choice it has none of, or why it cannot be
    /// drawn with; nothing if the style has no such option.
    fn try_choice(
        self,
        name: &str,
        option: &str,
        choice: &str,
        library: &dyn ChoiceLibrary,
    ) -> Option<Result<BTreeSet<String>, String>> {
        let style = StyleFile::load(self.directory, name, &BTreeMap::new()).ok()?;
        // A font is no file.
        let listed = || {
            let declared = style.options().options.iter();
            declared.filter(|declared| declared.kind == StyleOptionKind::Listed)
        };
        let taker = listed()
            .find(|declared| declared.name == option)
            .or_else(|| listed().find(|declared| declared.library_name() == option))?;
        let chosen = BTreeMap::from([(taker.name.clone(), choice.to_owned())]);
        let style = match StyleFile::load_with(self.directory, name, &chosen, library) {
            Ok(style) => style,
            Err(error) => return Some(Err(error.to_string())),
        };
        if !style.option_problems().is_empty() {
            return Some(Err(style.option_problems().join("; ")));
        }
        let ignored = style
            .options()
            .options
            .iter()
            .filter(|declared| declared.name == taker.name)
            .flat_map(|declared| declared.ignored.iter().cloned())
            .collect();
        Some(Ok(ignored))
    }

    /// Returns whether `name` is the default style, which needs no file.
    fn is_built_in(name: &StyleFileName) -> bool {
        name.option().is_none() && name.name() == Style::DEFAULT_NAME
    }

    /// Returns where the user's file `name` is, or would be.
    fn own_path(self, name: &StyleFileName) -> PathBuf {
        Self::path_in(self.directory, name)
    }

    /// Returns where the file `name` is in `root`, the configuration directory
    /// or the system's.
    fn path_in(root: &Path, name: &StyleFileName) -> PathBuf {
        let directory = match name.option() {
            None => root.join(Library::STYLES.directory),
            Some(option) => root.join(options::DIRECTORY).join(option),
        };
        directory.join(format!("{}.toml", name.name()))
    }
}

/// The library with one choice more, which has no file yet.
struct WithChoice<'choice> {
    /// The choices there are.
    others: OptionLibrary<'choice>,
    /// The option it is a choice of.
    option: &'choice str,
    /// Its name.
    choice: &'choice str,
    /// What it says.
    variables: toml::Table,
}

impl ChoiceLibrary for WithChoice<'_> {
    fn variables(&self, option: &str, choice: &str) -> Result<Option<toml::Table>, String> {
        if option == self.option && choice == self.choice {
            Ok(Some(self.variables.clone()))
        } else {
            self.others.variables(option, choice)
        }
    }
}

#[cfg(test)]
mod tests {
    use rstest::rstest;
    use vaht_ipc::ConfigPath;

    use super::*;

    /// A style with an option `shade`, whose choices give `bar`.
    const STRIPED: &str = "# Mine.\n[options.shade]\ndefault = \"noon\"\n\n\
                           [options.shade.noon]\nbar = \"white\"\n\n\
                           [taskbar]\ntext_color = \"$bar\" # as the shade is\nheight = 30\n";

    /// A configuration directory with the style `striped`.
    fn configuration() -> tempfile::TempDir {
        let directory =
            tempfile::tempdir().expect("the system's temporary directory takes new directories");
        put(directory.path(), "striped", STRIPED).expect("the test's style is well-formed");
        directory
    }

    fn name(text: &str) -> StyleFileName {
        text.parse().expect("the test's names are names")
    }

    fn put(directory: &Path, file: &str, text: &str) -> Result<(), String> {
        let text = text.to_owned();
        StyleFiles::new(directory).edit(&name(file), &StyleFileEdit::Put { text })
    }

    #[test]
    fn a_style_is_changed_by_its_keys_keeping_its_comments() {
        let directory = configuration();
        let files = StyleFiles::new(directory.path());
        let set = ConfigEdit::Set {
            path: ConfigPath::parse("taskbar.height").expect("a key"),
            value: 40.into(),
        };
        files
            .edit(
                &name("striped"),
                &StyleFileEdit::Change { edits: vec![set] },
            )
            .expect("a taskbar has a height");
        assert_eq!(
            files.text(&name("striped")).expect("the style is there"),
            STRIPED.replace("30", "40")
        );
    }

    #[test]
    fn changing_the_default_style_makes_a_copy_of_ones_own_and_removing_it_goes_back() {
        let directory = configuration();
        let files = StyleFiles::new(directory.path());
        let default = name(Style::DEFAULT_NAME);
        let set = ConfigEdit::Set {
            path: ConfigPath::parse("window.titlebar.height").expect("a key"),
            value: 33.into(),
        };
        assert!(!files.is_yours(&default));
        files
            .edit(&default, &StyleFileEdit::Change { edits: vec![set] })
            .expect("a titlebar has a height");
        assert!(files.is_yours(&default));
        files
            .edit(&default, &StyleFileEdit::Remove {})
            .expect("the copy is the user's");
        assert!(!files.is_yours(&default));
        let error = files
            .edit(&default, &StyleFileEdit::Remove {})
            .expect_err("what comes with vaht stays");
        assert!(error.contains("comes with vaht"), "{error}");
    }

    #[test]
    fn a_choice_a_style_can_take_is_written_and_listed() {
        let directory = configuration();
        put(directory.path(), "shade/dusk", "bar = \"navy\"\n").expect("striped takes it");
        let files = StyleFiles::new(directory.path());
        assert!(files.names().contains(&name("shade/dusk")));
        assert_eq!(
            files.text(&name("shade/dusk")),
            Ok("bar = \"navy\"\n".to_owned())
        );
    }

    #[rstest]
    #[case::no_toml("striped", "[taskbar", "striped.toml:1")]
    #[case::no_such_element("striped", "[taskbra]\nheight = 3\n", "taskbra")]
    #[case::no_such_option("shape/round", "bar = 1\n", "no style has an option `shape`")]
    // The default style has a font, which no file is a choice of.
    #[case::a_font("font/serif", "font = \"Serif\"\n", "no style has an option `font`")]
    #[case::no_such_variable("shade/dusk", "bra = \"navy\"\n", "bra")]
    #[case::not_a_color("shade/dusk", "bar = \"nayv\"\n", "nayv")]
    fn a_file_vaht_cannot_draw_with_is_refused_and_not_written(
        #[case] file: &str,
        #[case] text: &str,
        #[case] reason: &str,
    ) {
        let directory = configuration();
        let error = put(directory.path(), file, text).expect_err(reason);
        assert!(error.contains(reason), "{error}");
        let files = StyleFiles::new(directory.path());
        assert_eq!(files.text(&name("striped")), Ok(STRIPED.to_owned()));
        assert!(!files.is_yours(&name("shade/dusk")));
    }
}
