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
        let base = vaht_ipc::places::base_directories();
        let (Some(home), Some(config_home)) = (vaht_ipc::places::home(), base.get_config_home())
        else {
            return Vec::new();
        };
        // dunst reads the XDG configuration directories; `/etc`, where a
        // distribution may put the system's `dunstrc`, is looked in last.
        let system = base
            .get_config_dirs()
            .into_iter()
            .chain([PathBuf::from("/etc")]);
        let daemons = [
            Self::Dunst(DunstAppearance::new(&config_home, system)),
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
        #[expect(
            clippy::disallowed_methods,
            reason = "it ends by itself once it has told the daemon"
        )]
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
