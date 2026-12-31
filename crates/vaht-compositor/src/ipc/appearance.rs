//! The GTK theme each window of vaht's own is told to be drawn in.
//!
//! It depends on where the window is, so every subscriber has its own.

use vaht_ipc::{DialogTheme, EventKind, WorkspaceNumber};

use crate::Compositor;
use crate::window_manager::Window;

impl Compositor {
    /// Sends each client subscribed to its window's theme that, to those
    /// whose copy is out of date.
    ///
    /// Each window has its own.
    pub(super) fn publish_dialog_themes(&mut self) {
        let kind = EventKind::DialogTheme;
        let Some(subscribers) = self.ipc.as_ref().map(|server| server.subscribers(kind)) else {
            return;
        };
        for subscriber in subscribers {
            let event = self.ipc_event(kind, subscriber.peer);
            if let Some(server) = &mut self.ipc {
                server.publish_to(subscriber.number, &event);
            }
        }
    }

    /// Returns the GTK theme a window of the process `peer` is to be drawn
    /// in.
    ///
    /// As the output its topmost window is on has it, or where the pointer is
    /// while it has none.
    pub(super) fn dialog_theme(&self, peer: Option<nix::unistd::Pid>) -> DialogTheme {
        let window = peer.and_then(|peer| {
            self.window_manager
                .windows_top_down()
                .map(Window::id)
                .find(|id| {
                    self.toplevels
                        .get(*id)
                        .and_then(|toplevel| toplevel.program(&self.display_handle))
                        == Some(peer.as_raw())
                })
        });
        let connector = self
            .window_manager
            .connector_of(window, self.pointer_location().to_i32_round())
            .unwrap_or_default();
        let workspace = WorkspaceNumber::new(self.window_manager.current_workspace().number());
        self.config
            .settings
            .look_with_variants()
            .dialog_theme_on(connector, Some(workspace))
    }
}
