//! vaht's appearance for the dunst notification daemon, installed as a file of
//! its own beside the user's settings.
//!
//! dunst reads the drop-ins (`dunstrc.d/*.conf`) beside the one `dunstrc` it
//! uses, over it. Installing adds vaht's drop-in to the user's directory and
//! edits no file there; without a `dunstrc` of the user's own, dunst would not
//! read it, so one is made as a link to the system's and removed again.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::{fs, io};

use anyhow::{Context as _, bail};

/// What vaht installs.
const APPEARANCE: &str = include_str!("../assets/dunst.conf");

/// The drop-in's name: it sorts first, so the user's own drop-ins win.
const DROP_IN: &str = "00-vaht.conf";

/// The first line of a drop-in whose `dunstrc` vaht made.
const MADE_BASE: &str = "# vaht made the dunstrc beside this directory; removing this removes it.";

/// The `dunstrc` made where the system has none to link to.
const EMPTY_BASE: &str = "# Made by vaht, so that dunst reads dunstrc.d.\n";

/// Where dunst reads its settings, and whether vaht's appearance is there.
#[derive(Debug, Clone)]
pub(crate) struct DunstAppearance {
    /// The user's `dunst` directory.
    user: PathBuf,
    /// The system's `dunst` directories, the most important first.
    system: Vec<PathBuf>,
}

impl DunstAppearance {
    /// The program that has dunst read its settings again.
    const CONTROL_PROGRAM: &str = "dunstctl";

    /// Returns where this user's dunst reads its settings, if dunst is
    /// installed.
    pub(crate) fn from_environment() -> Option<Self> {
        let path = std::env::var_os("PATH")?;
        std::env::split_paths(&path)
            .any(|directory| directory.join(Self::CONTROL_PROGRAM).is_file())
            .then_some(())?;
        let config_home = std::env::var_os("XDG_CONFIG_HOME")
            .filter(|home| !home.is_empty())
            .map(PathBuf::from)
            .or_else(|| std::env::var_os("HOME").map(|home| Path::new(&home).join(".config")))?;
        let system = std::env::var_os("XDG_CONFIG_DIRS")
            .filter(|directories| !directories.is_empty())
            .unwrap_or_else(|| "/etc".into());
        Some(Self::new(&config_home, std::env::split_paths(&system)))
    }

    /// The appearance under `config_home`, over the system's configuration
    /// directories.
    pub(crate) fn new(config_home: &Path, system: impl IntoIterator<Item = PathBuf>) -> Self {
        Self {
            user: config_home.join("dunst"),
            system: system
                .into_iter()
                .map(|directory| directory.join("dunst"))
                .collect(),
        }
    }

    /// Returns vaht's drop-in.
    fn drop_in(&self) -> PathBuf {
        self.user.join("dunstrc.d").join(DROP_IN)
    }

    /// Returns whether the appearance is installed.
    pub(crate) fn is_installed(&self) -> bool {
        self.drop_in().is_file()
    }

    /// Returns whether `directory` holds drop-ins besides vaht's.
    fn has_other_drop_ins(directory: &Path) -> bool {
        fs::read_dir(directory.join("dunstrc.d")).is_ok_and(|entries| {
            entries.flatten().any(|entry| {
                let path = entry.path();
                path.extension()
                    .is_some_and(|extension| extension == "conf")
                    && entry.file_name() != DROP_IN
            })
        })
    }

    /// Makes the user's `dunstrc` if there is none; returns whether it did,
    /// now or at an earlier installation.
    fn make_base(&self) -> anyhow::Result<bool> {
        let base = self.user.join("dunstrc");
        if base.symlink_metadata().is_ok() {
            return Ok(fs::read_to_string(self.drop_in())
                .is_ok_and(|installed| installed.starts_with(MADE_BASE)));
        }
        let system = self
            .system
            .iter()
            .find(|directory| directory.join("dunstrc").is_file());
        if let Some(system) = system {
            // A dunstrc of the user's ends dunst's reading of these.
            if Self::has_other_drop_ins(system) {
                bail!(
                    "{} has drop-ins that dunst would stop reading; make your own {} first",
                    system.join("dunstrc.d").display(),
                    base.display()
                );
            }
            std::os::unix::fs::symlink(system.join("dunstrc"), &base)
        } else {
            fs::write(&base, EMPTY_BASE)
        }
        .with_context(|| format!("cannot make {}", base.display()))?;
        Ok(true)
    }

    /// Installs the appearance.
    ///
    /// # Errors
    ///
    /// Returns why a file cannot be made.
    pub(crate) fn install(&self) -> anyhow::Result<()> {
        let drop_in = self.drop_in();
        let directory = self.user.join("dunstrc.d");
        fs::create_dir_all(&directory)
            .with_context(|| format!("cannot make {}", directory.display()))?;
        let text = if self.make_base()? {
            format!("{MADE_BASE}\n{APPEARANCE}")
        } else {
            APPEARANCE.to_owned()
        };
        fs::write(&drop_in, text).with_context(|| format!("cannot write {}", drop_in.display()))
    }

    /// Removes the appearance, and the `dunstrc` made for it unless other
    /// drop-ins now need it.
    ///
    /// # Errors
    ///
    /// Returns why a file cannot be removed.
    pub(crate) fn remove(&self) -> anyhow::Result<()> {
        let drop_in = self.drop_in();
        let installed = match fs::read_to_string(&drop_in) {
            Ok(installed) => installed,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(()),
            Err(error) => {
                return Err(error).with_context(|| format!("cannot read {}", drop_in.display()));
            }
        };
        let base = self.user.join("dunstrc");
        // Only what is still as vaht made it.
        let is_made = installed.starts_with(MADE_BASE)
            && (fs::read_link(&base).is_ok_and(|target| {
                self.system
                    .iter()
                    .any(|directory| target == directory.join("dunstrc"))
            }) || fs::read_to_string(&base).is_ok_and(|text| text == EMPTY_BASE));
        if is_made && !Self::has_other_drop_ins(&self.user) {
            fs::remove_file(&base).with_context(|| format!("cannot remove {}", base.display()))?;
        }
        fs::remove_file(&drop_in).with_context(|| format!("cannot remove {}", drop_in.display()))
    }

    /// Has a running dunst read its settings again; one not running reads
    /// them when it starts.
    #[expect(
        clippy::disallowed_methods,
        reason = "a tool waited for at once, not a program of the user's"
    )]
    pub(crate) fn reload() {
        match Command::new(Self::CONTROL_PROGRAM).arg("reload").status() {
            Ok(status) if status.success() => {}
            Ok(status) => tracing::debug!(%status, "dunst did not reload"),
            Err(error) => tracing::debug!(%error, "dunst cannot be told to reload"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A user's and a system's configuration directories, the system's with
    /// a `dunstrc`.
    fn directories() -> (tempfile::TempDir, DunstAppearance) {
        let root = tempfile::tempdir().expect("a directory");
        let system = root.path().join("etc");
        fs::create_dir_all(system.join("dunst")).expect("made");
        fs::write(system.join("dunst/dunstrc"), "[global]\n").expect("written");
        let appearance = DunstAppearance::new(&root.path().join("home"), [system]);
        (root, appearance)
    }

    #[test]
    fn installing_without_a_dunstrc_links_the_systems_and_removing_undoes_it() {
        let (root, appearance) = directories();
        let base = root.path().join("home/dunst/dunstrc");
        for _ in 0..2 {
            appearance.install().expect("installed");
            assert!(appearance.is_installed());
            assert_eq!(
                fs::read_link(&base).expect("a link"),
                root.path().join("etc/dunst/dunstrc")
            );
        }
        appearance.remove().expect("removed");
        assert!(!appearance.is_installed());
        assert!(base.symlink_metadata().is_err(), "the link is gone");
    }

    #[test]
    fn the_users_own_files_are_left_alone() {
        let (root, appearance) = directories();
        let base = root.path().join("home/dunst/dunstrc");
        fs::create_dir_all(root.path().join("home/dunst")).expect("made");
        fs::write(&base, "mine").expect("written");
        appearance.install().expect("installed");
        appearance.remove().expect("removed");
        assert_eq!(fs::read_to_string(&base).expect("still there"), "mine");
    }

    #[test]
    fn a_link_other_drop_ins_need_stays() {
        let (root, appearance) = directories();
        appearance.install().expect("installed");
        let own = root.path().join("home/dunst/dunstrc.d/50-own.conf");
        fs::write(own, "[global]\n").expect("written");
        appearance.remove().expect("removed");
        assert!(fs::read_link(root.path().join("home/dunst/dunstrc")).is_ok());
    }

    #[test]
    fn system_drop_ins_that_would_be_lost_stop_the_installation() {
        let (root, appearance) = directories();
        fs::create_dir_all(root.path().join("etc/dunst/dunstrc.d")).expect("made");
        fs::write(root.path().join("etc/dunst/dunstrc.d/10-site.conf"), "").expect("written");
        let error = appearance.install().expect_err("refused");
        assert!(error.to_string().contains("stop reading"), "{error}");
        assert!(!appearance.is_installed());
    }
}
