//! The keys of a desktop entry that find its icon.

use std::path::Path;

/// A desktop entry's keys that find its icon.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub(super) struct DesktopEntryIconKeys {
    /// The file's name without `.desktop`.
    pub(super) stem: String,
    /// The `Icon` key: a theme name or a file path.
    pub(super) icon: Option<String>,
    /// The `StartupWMClass`, which X11 applications' entries give.
    pub(super) window_class: Option<String>,
    /// The name of the program `Exec` runs.
    pub(super) program: Option<String>,
    /// Whether `Exec` runs it with nothing but field codes (`%U`) after it.
    ///
    /// That makes it the application itself, not one of its parts (a web app a
    /// browser installed runs the browser with `--app-id=...`).
    pub(super) is_plain: bool,
    /// The `Name` key, tried as an icon name when `Icon` finds nothing.
    pub(super) name: Option<String>,
}

impl DesktopEntryIconKeys {
    /// Reads the desktop entry at `path`, if it is one.
    pub(super) fn read(path: &Path) -> Option<Self> {
        let stem = path.file_name()?.to_str()?.strip_suffix(".desktop")?;
        let text = std::fs::read_to_string(path).ok()?;
        let mut entry = Self {
            stem: stem.to_owned(),
            ..Self::default()
        };
        let mut is_in_entry = false;
        for line in text.lines() {
            if line.starts_with('[') {
                is_in_entry = line.trim_end() == "[Desktop Entry]";
            } else if is_in_entry && let Some((key, value)) = line.split_once('=') {
                let value = value.trim();
                match key.trim_end() {
                    "Icon" => entry.icon = Some(value.to_owned()),
                    "StartupWMClass" => entry.window_class = Some(value.to_owned()),
                    "Name" => entry.name = Some(value.to_owned()),
                    "Exec" => {
                        entry.program = Self::program_of(value);
                        entry.is_plain = Self::is_plain(value);
                    }
                    _ => {}
                }
            }
        }
        Some(entry)
    }

    /// Returns whether the `Exec` line `exec` gives its program no arguments
    /// but field codes.
    pub(super) fn is_plain(exec: &str) -> bool {
        let mut words = exec.split_whitespace();
        words
            .find(|word| *word != "env" && !word.contains('=') && !word.starts_with('%'))
            .is_some()
            && words.all(|word| word.starts_with('%'))
    }

    /// Returns the name of the program the `Exec` line `exec` runs.
    ///
    /// The first word that is not an environment assignment or the `env`
    /// command, without its directory.
    pub(super) fn program_of(exec: &str) -> Option<String> {
        exec.split_whitespace()
            .find(|word| *word != "env" && !word.contains('=') && !word.starts_with('%'))
            .map(|word| {
                word.trim_matches('"')
                    .rsplit('/')
                    .next()
                    .unwrap_or(word)
                    .to_owned()
            })
            .filter(|name| !name.is_empty())
    }
}
