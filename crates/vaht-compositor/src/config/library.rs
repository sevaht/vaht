//! Named files of one kind, found by name: `styles/<name>.toml` (02 §10).
//!
//! Each kind has a directory in the configuration directory, where the user's
//! files are, and one installed with vaht; [`Library::find`] looks in the
//! user's first. One lookup serves every kind, so they are found, listed and
//! refused alike.

use std::path::{Path, PathBuf};

use super::ConfigError;

/// The directory of the files installed with vaht: `VAHT_SYSTEM_DIRECTORY`, or
/// `/usr/share/vaht`.
pub(crate) fn system_directory() -> PathBuf {
    std::env::var_os("VAHT_SYSTEM_DIRECTORY")
        .map_or_else(|| PathBuf::from("/usr/share/vaht"), PathBuf::from)
}

/// One kind of named file, and where it is looked for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Library {
    /// What the files are called in messages: `style`.
    pub(crate) kind: &'static str,
    /// The directory of the user's, inside the configuration directory.
    pub(crate) directory: &'static str,
}

impl Library {
    /// The styles (colors, fonts, textures).
    pub(crate) const STYLES: Self = Self {
        kind: "style",
        directory: "styles",
    };

    /// Every kind: the directories the configuration watches.
    pub(crate) const ALL: [Self; 1] = [Self::STYLES];

    /// Finds the file `name`: in the kind's directory of the configuration
    /// `directory`, then among the installed ones.
    ///
    /// # Errors
    ///
    /// Returns an error if `name` is not a plain name, or no such file exists.
    pub(crate) fn find(self, directory: &Path, name: &str) -> Result<PathBuf, ConfigError> {
        if name.is_empty() || name.contains(['/', '\0']) || name.starts_with('.') {
            return Err(ConfigError::LibraryName {
                kind: self.kind,
                directory: self.directory,
                name: name.to_owned(),
            });
        }
        let file_name = format!("{name}.toml");
        let searched = [
            directory.join(self.directory).join(&file_name),
            system_directory().join(self.directory).join(&file_name),
        ];
        searched
            .iter()
            .find(|path| path.is_file())
            .cloned()
            .ok_or_else(|| ConfigError::MissingInLibrary {
                kind: self.kind,
                name: name.to_owned(),
                searched: searched.to_vec(),
            })
    }

    /// The name of the one of each kind that is built in, whose file is
    /// optional: the default style.
    pub(crate) const DEFAULT_NAME: &'static str = vaht_ui::Style::DEFAULT_NAME;

    /// Returns the names there are, each once.
    ///
    /// The default first (always there, file or not), then the user's, in the
    /// configuration `directory`, and the installed ones, sorted.
    pub(crate) fn available(self, directory: &Path) -> Vec<String> {
        let directories = [
            directory.join(self.directory),
            system_directory().join(self.directory),
        ];
        let mut names: Vec<String> = directories
            .iter()
            .filter_map(|directory| std::fs::read_dir(directory).ok())
            .flatten()
            .flatten()
            .filter_map(|entry| {
                let path = entry.path();
                let is_file = path
                    .extension()
                    .is_some_and(|extension| extension == "toml");
                is_file.then(|| path.file_stem()?.to_str().map(ToOwned::to_owned))?
            })
            .collect();
        names.retain(|name| name != Self::DEFAULT_NAME);
        names.sort();
        names.dedup();
        names.insert(0, Self::DEFAULT_NAME.to_owned());
        names
    }
}

#[cfg(test)]
mod tests {
    use rstest::rstest;

    use super::*;

    #[test]
    fn a_file_in_the_users_directory_is_found_and_listed() {
        let configuration =
            tempfile::tempdir().expect("the system's temporary directory takes new directories");
        let directory = configuration.path().join("styles");
        std::fs::create_dir(&directory).expect("a test's temporary directory takes directories");
        std::fs::write(directory.join("flat.toml"), "")
            .expect("a test's temporary directory takes files");
        std::fs::write(directory.join("notes.txt"), "")
            .expect("a test's temporary directory takes files");
        assert_eq!(
            Library::STYLES
                .find(configuration.path(), "flat")
                .expect("the test's setup lists it"),
            directory.join("flat.toml")
        );
        // What is installed on this machine may be listed too.
        assert!(
            Library::STYLES
                .available(configuration.path())
                .contains(&"flat".to_owned())
        );
    }

    #[rstest]
    #[case::missing("nowhere", "no style `nowhere`")]
    #[case::a_path("../settings", "not a style name")]
    #[case::hidden(".secret", "not a style name")]
    fn a_name_that_cannot_be_found_is_explained(#[case] name: &str, #[case] expected: &str) {
        let configuration =
            tempfile::tempdir().expect("the system's temporary directory takes new directories");
        let error = Library::STYLES
            .find(configuration.path(), name)
            .expect_err(name);
        assert!(error.to_string().contains(expected), "{error}");
    }

    #[test]
    fn the_default_is_always_listed_and_first() {
        let configuration =
            tempfile::tempdir().expect("the system's temporary directory takes new directories");
        assert_eq!(
            Library::STYLES.available(configuration.path())[0],
            "default",
            "listed with no files at all"
        );
        let styles = configuration.path().join("styles");
        std::fs::create_dir(&styles).expect("a test's temporary directory takes directories");
        for name in ["zebra", "apple", "default"] {
            std::fs::write(styles.join(format!("{name}.toml")), "")
                .expect("a test's temporary directory takes files");
        }
        let names = Library::STYLES.available(configuration.path());
        // Whatever is installed on this machine is listed too.
        let ours: Vec<&str> = names
            .iter()
            .map(String::as_str)
            .filter(|name| ["default", "apple", "zebra"].contains(name))
            .collect();
        assert_eq!(ours, ["default", "apple", "zebra"], "{names:?}");
        assert_eq!(names[0], "default");
        assert_eq!(
            names.iter().filter(|name| *name == "default").count(),
            1,
            "once, though a file has the name too"
        );
    }
}
