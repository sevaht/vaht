//! Picking a window for a program that asks
//! ([`vaht_ipc::Request::PickWindow`]).
//!
//! The next click on a window is told to it instead of reaching the window, so
//! that a window rule can be started from an application by pointing at it.
//!
//! The IPC reply waits for the click. While it waits the pointer is a
//! crosshair. Escape, a click on no window, the session locking or the asker
//! going away ends it with no window. One pick runs at a time; a new one
//! ends the one before.

use vaht_ipc::{PickedWindow, Reply};

use crate::Compositor;
use crate::ipc::{Answer, IpcServer};
use crate::window_manager::WindowId;

/// A pick waiting for its click.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct WindowPicking {
    /// The IPC connection to answer.
    connection: u64,
}

impl Compositor {
    /// Takes the next click on a window for IPC connection `connection`.
    ///
    /// It is answered at once, with none, if the session is locked.
    pub(crate) fn start_window_picking(&mut self, connection: u64) -> Answer {
        if self.session_lock.is_locked() {
            return Answer::Now(Reply::PickedWindow { window: None });
        }
        self.end_window_picking(None);
        tracing::info!("picking a window by a click");
        self.window_picking = Some(WindowPicking { connection });
        self.cursor.set_picking(true);
        self.schedule_render();
        Answer::Later
    }

    /// Ends the pick waiting, if any, with `window`, or none.
    pub(crate) fn end_window_picking(&mut self, window: Option<WindowId>) {
        let Some(picking) = self.window_picking.take() else {
            return;
        };
        self.cursor.set_picking(false);
        self.schedule_render();
        let window = window
            .and_then(|window| self.window_manager.window(window))
            .map(|window| PickedWindow {
                id: window.id().get(),
                app_id: window.app_id().to_owned(),
                title: window.title().to_owned(),
            });
        tracing::debug!(?window, "window picked");
        IpcServer::answer_later(self, picking.connection, &Reply::PickedWindow { window });
    }

    /// Follows the pick waiting: it ends when the session locks, and is
    /// forgotten if its program goes.
    pub(crate) fn follow_window_picking(&mut self) {
        let Some(picking) = self.window_picking else {
            return;
        };
        let is_asking = self
            .ipc
            .as_ref()
            .is_some_and(|server| server.is_connected(picking.connection));
        if !is_asking {
            self.window_picking = None;
            self.cursor.set_picking(false);
            self.schedule_render();
        } else if self.session_lock.is_locked() {
            self.end_window_picking(None);
        }
    }
}
