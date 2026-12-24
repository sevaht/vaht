//! vaht's appearance for the notification daemons it knows, each installed
//! and removed its own way.

use std::ffi::OsStr;
use std::path::PathBuf;

use gtk::{gio, glib};

use crate::dunst::DunstAppearance;
use crate::mako::MakoAppearance;

/// An installed notification daemon, and vaht's appearance for it.
#[derive(Debug, Clone)]
pub(crate) enum NotificationDaemon {
    /// dunst, which reads vaht's file as a drop-in.
    Dunst(DunstAppearance),
    /// mako, whose config includes vaht's file.
    Mako(MakoAppearance),
}

impl NotificationDaemon {
    /// Returns those installed, found by the program that controls each.
    pub(crate) fn from_environment() -> Vec<Self> {
        let variable = |name| {
            std::env::var_os(name)
                .filter(|value| !value.is_empty())
                .map(PathBuf::from)
        };
        let Some(home) = variable("HOME") else {
            return Vec::new();
        };
        let config_home = variable("XDG_CONFIG_HOME").unwrap_or_else(|| home.join(".config"));
        let system = std::env::var_os("XDG_CONFIG_DIRS")
            .filter(|directories| !directories.is_empty())
            .unwrap_or_else(|| "/etc".into());
        let daemons = [
            Self::Dunst(DunstAppearance::new(
                &config_home,
                std::env::split_paths(&system),
            )),
            Self::Mako(MakoAppearance::new(&home, &config_home)),
        ];
        let path = std::env::var_os("PATH").unwrap_or_default();
        daemons
            .into_iter()
            .filter(|daemon| {
                std::env::split_paths(&path)
                    .any(|directory| directory.join(daemon.control_program()).is_file())
            })
            .collect()
    }

    /// Returns the daemon's name.
    pub(crate) const fn name(&self) -> &'static str {
        match self {
            Self::Dunst(_) => "dunst",
            Self::Mako(_) => "mako",
        }
    }

    /// Returns the program that has the daemon read its settings again.
    const fn control_program(&self) -> &'static str {
        match self {
            Self::Dunst(_) => "dunstctl",
            Self::Mako(_) => "makoctl",
        }
    }

    /// Returns what installing does to the user's files.
    pub(crate) const fn explanation(&self) -> &'static str {
        match self {
            Self::Dunst(_) => {
                "Soft dark and rounded. It is one file of its own in dunst's \
                 dunstrc.d; your dunst files are not edited."
            }
            Self::Mako(_) => {
                "Soft dark and rounded. It is one file of its own, vaht.conf, and \
                 one line at the top of mako's config that includes it; your \
                 settings below it win."
            }
        }
    }

    /// Returns whether the appearance is installed.
    pub(crate) fn is_installed(&self) -> bool {
        match self {
            Self::Dunst(appearance) => appearance.is_installed(),
            Self::Mako(appearance) => appearance.is_installed(),
        }
    }

    /// Removes the appearance if it is installed, and installs it if not.
    ///
    /// # Errors
    ///
    /// Returns why a file cannot be changed.
    pub(crate) fn toggle(&self) -> anyhow::Result<()> {
        match (self, self.is_installed()) {
            (Self::Dunst(appearance), true) => appearance.remove(),
            (Self::Dunst(appearance), false) => appearance.install(),
            (Self::Mako(appearance), true) => appearance.remove(),
            (Self::Mako(appearance), false) => appearance.install(),
        }
    }

    /// Has a running daemon read its settings again; one not running reads
    /// them when it starts.
    ///
    /// The control program is waited for on the main loop, so the window
    /// does not stop while it runs.
    pub(crate) fn reload(&self) {
        let program = self.control_program();
        let started = gio::Subprocess::newv(
            &[OsStr::new(program), OsStr::new("reload")],
            gio::SubprocessFlags::NONE,
        );
        match started {
            Ok(process) => {
                glib::spawn_future_local(async move {
                    if let Err(error) = process.wait_check_future().await {
                        tracing::debug!(%error, program, "the daemon did not reload");
                    }
                });
            }
            Err(error) => tracing::debug!(%error, program, "the daemon cannot be told to reload"),
        }
    }
}
