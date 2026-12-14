//! vaht's appearance for the mako notification daemon, installed as a file of
//! its own that the user's config includes.
//!
//! mako has no drop-in directory: installing writes `vaht.conf` and puts one
//! `include` line at the top of the user's config, above their settings, which
//! therefore win. An included file's sections end with it.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::{fs, io};

use anyhow::Context as _;

/// What vaht installs.
const APPEARANCE: &str = include_str!("../assets/mako.conf");

/// The installed file's name.
const STYLE: &str = "vaht.conf";

/// Where mako reads its settings, and where vaht's appearance goes.
#[derive(Debug, Clone)]
pub(crate) struct MakoAppearance {
    /// The user's config, which mako reads.
    config: PathBuf,
    /// vaht's file, which the config includes.
    style: PathBuf,
}

impl MakoAppearance {
    /// The program that has mako read its settings again.
    const CONTROL_PROGRAM: &str = "makoctl";

    /// Returns where this user's mako reads its settings, if mako is
    /// installed.
    pub(crate) fn from_environment() -> Option<Self> {
        let path = std::env::var_os("PATH")?;
        std::env::split_paths(&path)
            .any(|directory| directory.join(Self::CONTROL_PROGRAM).is_file())
            .then_some(())?;
        let variable = |name| {
            std::env::var_os(name)
                .filter(|value| !value.is_empty())
                .map(PathBuf::from)
        };
        let home = variable("HOME")?;
        let config_home = variable("XDG_CONFIG_HOME").unwrap_or_else(|| home.join(".config"));
        Some(Self::new(&home, &config_home))
    }

    /// The appearance for the user at `home` with `config_home`: mako reads
    /// `~/.mako/config` before the one under `config_home`.
    pub(crate) fn new(home: &Path, config_home: &Path) -> Self {
        let directory = config_home.join("mako");
        let legacy = home.join(".mako/config");
        Self {
            config: if legacy.is_file() {
                legacy
            } else {
                directory.join("config")
            },
            style: directory.join(STYLE),
        }
    }

    /// Returns the line of the config that includes vaht's file.
    fn include(&self) -> String {
        format!("include={}", self.style.display())
    }

    /// Returns the config's text, empty if there is none.
    fn config_text(&self) -> anyhow::Result<String> {
        match fs::read_to_string(&self.config) {
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(String::new()),
            read => read.with_context(|| format!("cannot read {}", self.config.display())),
        }
    }

    /// Returns `text` without the line including vaht's file.
    fn without_include(&self, text: &str) -> String {
        let include = self.include();
        text.split_inclusive('\n')
            .filter(|line| line.trim() != include)
            .collect()
    }

    /// Returns whether the appearance is installed.
    pub(crate) fn is_installed(&self) -> bool {
        let include = self.include();
        self.style.is_file()
            && self
                .config_text()
                .is_ok_and(|text| text.lines().any(|line| line.trim() == include))
    }

    /// Writes `text` to `path`, making its directory.
    fn write(path: &Path, text: &str) -> anyhow::Result<()> {
        if let Some(directory) = path.parent() {
            fs::create_dir_all(directory)
                .with_context(|| format!("cannot make {}", directory.display()))?;
        }
        fs::write(path, text).with_context(|| format!("cannot write {}", path.display()))
    }

    /// Installs the appearance.
    ///
    /// # Errors
    ///
    /// Returns why a file cannot be read or made.
    pub(crate) fn install(&self) -> anyhow::Result<()> {
        let own = self.without_include(&self.config_text()?);
        // The file first: a config including a missing one is refused.
        Self::write(&self.style, APPEARANCE)?;
        Self::write(&self.config, &format!("{}\n{own}", self.include()))
    }

    /// Removes the appearance, and the config if nothing else is in it.
    ///
    /// # Errors
    ///
    /// Returns why a file cannot be changed or removed.
    pub(crate) fn remove(&self) -> anyhow::Result<()> {
        let text = self.config_text()?;
        let own = self.without_include(&text);
        if own != text {
            if own.is_empty() {
                fs::remove_file(&self.config)
                    .with_context(|| format!("cannot remove {}", self.config.display()))?;
            } else {
                Self::write(&self.config, &own)?;
            }
        }
        match fs::remove_file(&self.style) {
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
            removed => removed.with_context(|| format!("cannot remove {}", self.style.display())),
        }
    }

    /// Has a running mako read its settings again; one not running reads them
    /// when it starts.
    #[expect(
        clippy::disallowed_methods,
        reason = "a tool waited for at once, not a program of the user's"
    )]
    pub(crate) fn reload() {
        match Command::new(Self::CONTROL_PROGRAM).arg("reload").status() {
            Ok(status) if status.success() => {}
            Ok(status) => tracing::debug!(%status, "mako did not reload"),
            Err(error) => tracing::debug!(%error, "mako cannot be told to reload"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A home directory and the appearance in it.
    fn home() -> (tempfile::TempDir, MakoAppearance) {
        let home = tempfile::tempdir().expect("a directory");
        let appearance = MakoAppearance::new(home.path(), &home.path().join(".config"));
        (home, appearance)
    }

    #[test]
    fn installing_twice_includes_once_and_removing_leaves_nothing() {
        let (_home, appearance) = home();
        for _ in 0..2 {
            appearance.install().expect("installed");
            assert!(appearance.is_installed());
            assert_eq!(
                appearance.config_text().expect("read"),
                format!("{}\n", appearance.include())
            );
        }
        appearance.remove().expect("removed");
        assert!(!appearance.is_installed());
        assert!(!appearance.config.exists() && !appearance.style.exists());
    }

    #[test]
    fn the_users_settings_stay_below_the_include() {
        let (_home, appearance) = home();
        let own = "width=500\n[urgency=low]\ndefault-timeout=1";
        MakoAppearance::write(&appearance.config, own).expect("written");
        appearance.install().expect("installed");
        assert_eq!(
            appearance.config_text().expect("read"),
            format!("{}\n{own}", appearance.include())
        );
        appearance.remove().expect("removed");
        assert_eq!(appearance.config_text().expect("read"), own);
    }

    #[test]
    fn a_config_in_the_old_place_is_the_one_mako_reads() {
        let (home, _) = home();
        let legacy = home.path().join(".mako/config");
        MakoAppearance::write(&legacy, "width=500\n").expect("written");
        let appearance = MakoAppearance::new(home.path(), &home.path().join(".config"));
        assert_eq!(appearance.config, legacy);
    }
}
