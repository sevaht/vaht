//! Why an action did nothing.
//!
//! A program that ran one is told; a key or a click only leaves a line in the
//! log, since the person sees that nothing happened.

use std::num::NonZeroUsize;

use crate::config::{Action, ProgramRole};

/// An action that was not done, and why.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Undone {
    /// The action.
    pub(crate) action: Action,
    /// Why not.
    pub(crate) reason: NotDone,
}

/// Why an action was not done, for a person.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub(crate) enum NotDone {
    /// It acts on a window, and there is none for it.
    #[error("there is no window to act on: none has keyboard focus, and none was named")]
    NoWindow,
    /// It names a workspace there is not.
    #[error("there is no workspace {0}")]
    NoWorkspace(NonZeroUsize),
    /// It names a workspace by a name none has.
    #[error("there is no workspace named `{0}`")]
    NoWorkspaceNamed(String),
    /// It focuses a window that is minimized or on another workspace.
    #[error(
        "the window is minimized or on another workspace, where it cannot have the focus: \
         `activate` brings it into sight"
    )]
    OutOfSight,
    /// It would remove the only workspace.
    #[error("the only workspace cannot be removed")]
    OnlyWorkspace,
    /// It names an output by its place, and none is there.
    #[error("there is no output {0} to go to")]
    NoOutputAt(NonZeroUsize),
    /// It names an output, by connector, that is not on.
    #[error("there is no output {0} that is on")]
    NoOutput(String),
    /// There is no other output, or none of the number named.
    #[error("there is no such output, or no other one")]
    NoOtherOutput,
    /// No window is marked with the key it names.
    #[error("no window is marked `{0}`")]
    NotMarked(String),
    /// No window wants attention.
    #[error("no window wants attention")]
    NoneWantsAttention,
    /// It follows the pointer, so only a mouse binding on a window starts it.
    #[error("start-moving and start-resizing work only in mouse bindings on a window")]
    NeedsPointer,
    /// The taskbar is turned off in the settings.
    #[error("the taskbar is off in the settings (taskbar.enabled)")]
    TaskbarOff,
    /// The window list has no entry of that number.
    #[error("the window list has no entry {0}")]
    NoEntry(NonZeroUsize),
    /// The tray has no item of that number.
    #[error("the tray has no item {0}")]
    NoTrayItem(NonZeroUsize),
    /// No taskbar button has that name, or a click of it does nothing.
    #[error("there is no taskbar button `{0}` that does something on that click")]
    NoButton(String),
    /// There is no such menu, or no window for it.
    #[error("there is no such menu, or no window for it")]
    NoMenu,
    /// `bindings.toml` has no such key mode.
    #[error("there is no key mode `{0}`")]
    NoKeyMode(String),
    /// The machine has no backlight.
    #[error("this machine has no backlight")]
    NoBacklight,
    /// No other output profile fits what is connected.
    #[error("no other profile fits the outputs connected")]
    NoOtherProfile,
    /// No program was found for the role.
    #[error("no {} was found: name one in [programs] of settings.toml", .0.description())]
    NoProgram(ProgramRole),
    /// It was tried and failed, for this reason.
    #[error("{0}")]
    Failed(String),
}

impl NotDone {
    /// Records that `action`, which a key, a click or a command ran, was not
    /// done.
    pub(crate) fn log(&self, action: &Action) {
        if matches!(self, Self::Failed(_)) {
            tracing::warn!(%action, reason = %self, "an action failed");
        } else {
            tracing::debug!(%action, reason = %self, "an action had nothing to do");
        }
    }
}
