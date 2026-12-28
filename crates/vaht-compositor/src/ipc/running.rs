//! Running a command for a client, and telling it what came of it.

use nix::unistd::Pid;
use smithay::utils::{Logical, Rectangle};
use vaht_ipc::{ErrorCode, Reply, Target};

use super::not_understood;
use super::window_query::WindowQuery;
use crate::Compositor;
use crate::config::Command;
use crate::execution::ExecutionContext;
use crate::not_done::NotDone;
use crate::scene::PointerTarget;
use crate::window_manager::{Window, WindowId};

/// Why a client's command has no window to run on.
#[derive(Debug, thiserror::Error)]
pub(super) enum NoTarget {
    /// The match cannot be read, for this reason.
    #[error("{0}")]
    NotUnderstood(String),
    /// There is no window it means, as this says.
    #[error("{0}")]
    NoWindow(String),
}

impl From<NoTarget> for Reply {
    fn from(reason: NoTarget) -> Self {
        match reason {
            NoTarget::NotUnderstood(message) => not_understood(message),
            NoTarget::NoWindow(message) => Self::Error {
                code: ErrorCode::NoWindow,
                message,
            },
        }
    }
}

impl Compositor {
    /// Runs `command`, in any form a binding takes, on the windows `target`
    /// means, for the process `peer`.
    ///
    /// Of several windows each has it run on it, and of several commands each
    /// is run; the reply tells of the first that did nothing.
    pub(super) fn run_for(
        &mut self,
        peer: Option<Pid>,
        command: &serde_json::Value,
        target: Target,
    ) -> Reply {
        if let Some(refused) = self.refuse_commands_from(peer) {
            return refused;
        }
        let command = match Command::from_json(command) {
            Ok(command) => command,
            Err(message) => return not_understood(message),
        };
        let windows = match self.windows_meant(target) {
            Ok(windows) => windows,
            Err(reason) => return reason.into(),
        };
        tracing::debug!(?command, ?windows, "running a command for an IPC client");
        let mut undone = Vec::new();
        if windows.is_empty() {
            undone = self.carry_out(&command, &mut ExecutionContext::for_window(None));
        }
        for window in &windows {
            let mut context = ExecutionContext::for_window(Some(*window));
            undone.extend(self.carry_out(&command, &mut context));
        }
        match undone.first() {
            None => Reply::Ran {
                windows: windows.into_iter().map(WindowId::get).collect(),
            },
            Some(first) => Reply::Error {
                code: if matches!(first.reason, NotDone::NoWindow) {
                    ErrorCode::NoWindow
                } else {
                    ErrorCode::Failed
                },
                message: first.reason.to_string(),
            },
        }
    }

    /// Returns the windows `target` means, topmost first; none for the focused
    /// one when none is, since not every command needs a window.
    fn windows_meant(&self, target: Target) -> Result<Vec<WindowId>, NoTarget> {
        let matching = |written| {
            let query = WindowQuery::parse(written).map_err(NoTarget::NotUnderstood)?;
            let windows: Vec<WindowId> = self
                .windows_matching(&query)
                .into_iter()
                .map(|window| WindowId::new(window.id))
                .collect();
            if windows.is_empty() {
                Err(NoTarget::NoWindow("no window matches".to_owned()))
            } else {
                Ok(windows)
            }
        };
        match target {
            Target::Focused => Ok(self.window_manager.focused().into_iter().collect()),
            Target::UnderPointer => self
                .window_under_pointer()
                .map(|window| vec![window])
                .ok_or_else(|| {
                    NoTarget::NoWindow("there is no window under the pointer".to_owned())
                }),
            Target::Id(id) => {
                let window = WindowId::new(id);
                if self.window_manager.window(window).is_some() {
                    Ok(vec![window])
                } else {
                    Err(NoTarget::NoWindow(format!("there is no window {id}")))
                }
            }
            Target::Match(written) => matching(written).map(|mut windows| {
                windows.truncate(1);
                windows
            }),
            Target::EveryMatch(written) => matching(written),
        }
    }

    /// Returns the area, frame included, of the topmost window `target` means.
    ///
    /// # Errors
    ///
    /// Returns why there is none in sight.
    pub(super) fn area_of_target(
        &self,
        target: Target,
    ) -> Result<Rectangle<i32, Logical>, NoTarget> {
        let current = self.window_manager.current_workspace();
        self.windows_meant(target)?
            .first()
            .and_then(|window| self.window_manager.window(*window))
            .filter(|window| window.is_placed() && window.is_shown_on(current))
            .map(Window::outer_area)
            .ok_or_else(|| NoTarget::NoWindow("the window is not in sight".to_owned()))
    }

    /// Returns the window the pointer is over, or whose frame it is over.
    ///
    /// It is none over anything above the windows, and while the session is
    /// locked.
    fn window_under_pointer(&self) -> Option<WindowId> {
        match self.scene().target_at(self.pointer_location())? {
            PointerTarget::Window(target) => Some(target.window()),
            PointerTarget::Taskbar(_)
            | PointerTarget::Lock { .. }
            | PointerTarget::Unmanaged { .. }
            | PointerTarget::Layer { .. } => None,
        }
    }

    /// Returns where the pointer is, and what is there.
    pub(super) fn describe_pointer(&self) -> Reply {
        let at = self.pointer_location().to_i32_round();
        Reply::Pointer {
            x: at.x,
            y: at.y,
            output: self
                .window_manager
                .connector_of(None, at)
                .map(str::to_owned),
            window: self.window_under_pointer().map(WindowId::get),
        }
    }
}
