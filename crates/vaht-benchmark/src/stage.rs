//! Where the compositors run: in a window on the desktop, or on the hardware.

use std::path::PathBuf;

use anyhow::Context as _;

use crate::output_mode::OutputMode;
use crate::size::Size;

/// Where the compositors run.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Stage {
    /// In a window on the desktop this runs on.
    ///
    /// Memory compares well here; what the desktop's own compositor does is in
    /// how fast frames show.
    Desktop {
        /// The desktop's Wayland socket.
        display: PathBuf,
    },
    /// On the hardware, from a text console.
    Hardware(OutputMode),
}

impl Stage {
    /// The size of the window each has on a desktop: the one niri opens, which
    /// cannot be told another.
    pub(crate) const WINDOW_SIZE: Size = Size {
        width: 1280,
        height: 800,
    };

    /// Returns the one for where this runs, showing `mode` on the hardware.
    ///
    /// # Errors
    ///
    /// Returns an error if a mode is given on a desktop, or none on a console.
    pub(crate) fn find(mode: Option<OutputMode>) -> anyhow::Result<Self> {
        let variable = |name| std::env::var_os(name).filter(|value| !value.is_empty());
        match (variable("WAYLAND_DISPLAY"), mode) {
            (Some(_), Some(_)) => anyhow::bail!(
                "--output and --mode are for running on the hardware: log out, and run this from \
                 a text console"
            ),
            (Some(display), None) => {
                let runtime = variable("XDG_RUNTIME_DIR").context("XDG_RUNTIME_DIR is not set")?;
                Ok(Self::Desktop {
                    display: PathBuf::from(runtime).join(display),
                })
            }
            (None, Some(mode)) => Ok(Self::Hardware(mode)),
            (None, None) => anyhow::bail!(
                "say which output and mode to measure on, such as --output eDP-1 --mode \
                 1920x1080@60: compositors choose different ones by themselves"
            ),
        }
    }

    /// Returns what of the numbers taken here cannot be compared, if any.
    pub(crate) const fn caveat(&self) -> Option<&'static str> {
        match self {
            Self::Desktop { .. } => Some(
                "**Latencies are not to be compared here:** in a window, some compositors say \
                 when the desktop showed a frame, and vaht and niri when they handed it over.",
            ),
            Self::Hardware(_) => None,
        }
    }

    /// Returns what the report calls it.
    pub(crate) fn describe(&self) -> String {
        match self {
            Self::Desktop { .. } => "in a window on a desktop".to_owned(),
            Self::Hardware(mode) => format!("on the hardware, {mode}"),
        }
    }
}
