//! What each window of vaht's own is told to be colored by: it depends on
//! where the window is, so every subscriber has its own.

use vaht_ipc::{DialogAppearance, DialogColors, EventKind, WorkspaceNumber};

use crate::Compositor;
use crate::config::ColorScheme;
use crate::window_manager::Window;

impl Compositor {
    /// Sends each client subscribed to its window's colors those, to those
    /// whose copy is out of date: each window has its own.
    pub(super) fn publish_dialog_appearances(&mut self) {
        let kind = EventKind::DialogAppearance;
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

    /// Returns what a window of the process `peer` is to be colored by: as
    /// the output its topmost window is on has it, or where the pointer is
    /// while it has none.
    pub(super) fn dialog_appearance(&self, peer: Option<nix::unistd::Pid>) -> DialogAppearance {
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
        let look = self.config.settings.whole_look();
        match look.dialog_colors_on(connector, Some(workspace)) {
            DialogColors::MatchSystem => match self.config.settings.session.color_scheme {
                ColorScheme::Dark => DialogAppearance::Dark,
                ColorScheme::Light => DialogAppearance::Light,
            },
            DialogColors::Dark => DialogAppearance::Dark,
            DialogColors::Light => DialogAppearance::Light,
            DialogColors::MatchStyle => DialogAppearance::Style {
                colors: self.config.looks.on(connector).dialog_palette(),
            },
        }
    }
}
