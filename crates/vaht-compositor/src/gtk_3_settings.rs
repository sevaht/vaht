//! GTK 3's settings file, kept to the desktop's dark or light preference.
//!
//! GTK 4 and most other programs hear the preference from the desktop portal.
//! GTK 3 never asks it: it goes dark by one line of its `settings.ini`, which
//! it reads as a program starts. [`Gtk3Settings`] is that file, and changes
//! that line alone.

use std::io;
use std::path::PathBuf;

use crate::desktop_settings::ColorScheme;

/// GTK 3's `settings.ini`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Gtk3Settings {
    /// Where it is; it need not exist.
    path: PathBuf,
}

impl Gtk3Settings {
    /// Where it is in the configuration home.
    const FILE: &str = "gtk-3.0/settings.ini";

    /// The key that has GTK 3 prefer dark colors.
    const DARK_KEY: &str = "gtk-application-prefer-dark-theme";

    /// The section GTK reads.
    const SECTION: &str = "[Settings]";

    /// Returns the user's, if there is a home to have one in.
    pub(crate) fn from_environment() -> Option<Self> {
        vaht_ipc::places::base_directories()
            .get_config_home()
            .map(|config_home| Self {
                path: config_home.join(Self::FILE),
            })
    }

    /// Has GTK 3 programs started from now on prefer the colors `scheme`
    /// says.
    ///
    /// A file that says so already is not written, nor is one made only to
    /// say what GTK does without it. A link to a file kept elsewhere stays one.
    ///
    /// # Errors
    ///
    /// Returns why the file cannot be read or written.
    pub(crate) fn prefer(&self, scheme: ColorScheme) -> Result<(), Gtk3SettingsError> {
        let before = match std::fs::read_to_string(&self.path) {
            Ok(text) => text,
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                if scheme != ColorScheme::Dark {
                    return Ok(());
                }
                String::new()
            }
            Err(source) => {
                return Err(Gtk3SettingsError::Read {
                    path: self.path.clone(),
                    source,
                });
            }
        };
        let after = Self::with_preference(&before, scheme);
        if after == before {
            return Ok(());
        }
        let write_error = |source| Gtk3SettingsError::Write {
            path: self.path.clone(),
            source,
        };
        if let Some(directory) = self.path.parent() {
            std::fs::create_dir_all(directory).map_err(write_error)?;
        }
        std::fs::write(&self.path, after).map_err(write_error)?;
        tracing::info!(path = %self.path.display(), ?scheme, "GTK 3 told the color preference");
        Ok(())
    }

    /// Returns the file's text, `ini`, with the line `scheme` makes, and
    /// every other line as it was.
    fn with_preference(ini: &str, scheme: ColorScheme) -> String {
        let wanted = format!(
            "{}={}",
            Self::DARK_KEY,
            u8::from(scheme == ColorScheme::Dark)
        );
        let mut lines: Vec<&str> = ini.lines().collect();
        let Some(section) = lines.iter().position(|line| line.trim() == Self::SECTION) else {
            if lines.last().is_some_and(|line| !line.trim().is_empty()) {
                lines.push("");
            }
            lines.extend([Self::SECTION, &wanted]);
            return lines.join("\n") + "\n";
        };
        let end = lines[section + 1..]
            .iter()
            .position(|line| line.trim_start().starts_with('['))
            .map_or(lines.len(), |offset| section + 1 + offset);
        // The last of several, which is the one GTK keeps.
        let existing = lines[section + 1..end].iter().rposition(|line| {
            line.split_once('=')
                .is_some_and(|(key, _)| key.trim() == Self::DARK_KEY)
        });
        if let Some(offset) = existing {
            lines[section + 1 + offset] = &wanted;
        } else {
            // After the section's last setting, before any blank lines.
            let last = lines[section..end]
                .iter()
                .rposition(|line| !line.trim().is_empty())
                .map_or(section, |offset| section + offset);
            lines.insert(last + 1, &wanted);
        }
        lines.join("\n") + "\n"
    }
}

/// Why GTK 3's settings file could not be kept to the preference.
#[derive(Debug, thiserror::Error)]
pub(crate) enum Gtk3SettingsError {
    /// The file is there but cannot be read.
    #[error("could not read GTK 3's settings {}", .path.display())]
    Read {
        /// The file.
        path: PathBuf,
        /// What the system said.
        source: io::Error,
    },
    /// The file, or its directory, cannot be written.
    #[error("could not write GTK 3's settings {}", .path.display())]
    Write {
        /// The file.
        path: PathBuf,
        /// What the system said.
        source: io::Error,
    },
}

#[cfg(test)]
mod tests {
    use rstest::rstest;

    use super::*;

    #[rstest]
    #[case::no_file("", "[Settings]\ngtk-application-prefer-dark-theme=1\n")]
    #[case::another_value(
        "[Settings]\ngtk-application-prefer-dark-theme = false\ngtk-font-name=Sans 10\n",
        "[Settings]\ngtk-application-prefer-dark-theme=1\ngtk-font-name=Sans 10\n"
    )]
    #[case::before_the_next_section(
        "[Settings]\ngtk-font-name=Sans 10\n\n[Other]\nkey=1\n",
        "[Settings]\ngtk-font-name=Sans 10\ngtk-application-prefer-dark-theme=1\n\n[Other]\nkey=1\n"
    )]
    #[case::no_section(
        "# mine",
        "# mine\n\n[Settings]\ngtk-application-prefer-dark-theme=1\n"
    )]
    #[case::the_same_key_elsewhere(
        "[Other]\ngtk-application-prefer-dark-theme=0\n[Settings]\n",
        "[Other]\ngtk-application-prefer-dark-theme=0\n[Settings]\n\
         gtk-application-prefer-dark-theme=1\n"
    )]
    fn only_the_dark_line_changes(#[case] before: &str, #[case] after: &str) {
        assert_eq!(
            Gtk3Settings::with_preference(before, ColorScheme::Dark),
            after
        );
        assert_eq!(
            Gtk3Settings::with_preference(after, ColorScheme::Dark),
            after,
            "told again, nothing changes"
        );
    }

    /// GTK 3's settings in a home of a test's own.
    fn settings_in(home: &tempfile::TempDir) -> Gtk3Settings {
        Gtk3Settings {
            path: home.path().join(Gtk3Settings::FILE),
        }
    }

    #[test]
    fn a_file_is_made_only_to_say_dark() {
        let home = tempfile::tempdir().expect("the temporary directory takes new directories");
        let settings = settings_in(&home);
        for scheme in [ColorScheme::Light, ColorScheme::Unstated] {
            settings.prefer(scheme).expect("there is nothing to write");
            assert!(!settings.path.exists(), "{scheme:?} is what GTK 3 does");
        }
        settings
            .prefer(ColorScheme::Dark)
            .expect("the home takes files");
        settings
            .prefer(ColorScheme::Light)
            .expect("the home takes files");
        assert_eq!(
            std::fs::read_to_string(&settings.path).expect("the file was made"),
            "[Settings]\ngtk-application-prefer-dark-theme=0\n"
        );
    }

    #[test]
    fn a_link_to_a_file_kept_elsewhere_stays_a_link() {
        let home = tempfile::tempdir().expect("the temporary directory takes new directories");
        let settings = settings_in(&home);
        let kept = home.path().join("kept.ini");
        std::fs::write(&kept, "[Settings]\n").expect("the home takes files");
        std::fs::create_dir_all(settings.path.parent().expect("the file is in a directory"))
            .expect("the home takes directories");
        std::os::unix::fs::symlink(&kept, &settings.path).expect("the home takes links");
        settings
            .prefer(ColorScheme::Dark)
            .expect("the home takes files");
        assert!(settings.path.is_symlink());
        assert_eq!(
            std::fs::read_to_string(&kept).expect("the file is there"),
            "[Settings]\ngtk-application-prefer-dark-theme=1\n"
        );
    }

    #[test]
    fn a_file_that_cannot_be_read_is_an_error_and_is_left_alone() {
        let home = tempfile::tempdir().expect("the temporary directory takes new directories");
        let settings = settings_in(&home);
        std::fs::create_dir_all(&settings.path).expect("the home takes directories");
        assert!(matches!(
            settings.prefer(ColorScheme::Dark),
            Err(Gtk3SettingsError::Read { .. })
        ));
    }
}
