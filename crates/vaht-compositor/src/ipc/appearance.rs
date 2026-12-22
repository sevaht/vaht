//! What each window of vaht's own is told to be colored by.
//!
//! It depends on where the window is, so every subscriber has its own.

use std::collections::BTreeMap;

use vaht_ipc::{DialogAppearance, DialogColors, EventKind, WorkspaceNumber};
use vaht_ui::Style;

use crate::Compositor;
use crate::config::{ColorScheme, StyleFile};
use crate::window_manager::Window;

impl Compositor {
    /// Sends each client subscribed to its window's colors those, to those
    /// whose copy is out of date.
    ///
    /// Each window has its own.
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

    /// Returns what a window of the process `peer` is to be colored by.
    ///
    /// As the output its topmost window is on has it, or where the pointer is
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
            DialogColors::Palette(name) => self.palette_appearance(&name, connector),
        }
    }

    /// Returns the colors of the palette `name` of the default style.
    ///
    /// They are as that style has them whatever the style shown on `connector`
    /// is.
    ///
    /// Where there is no such palette, those of the style shown.
    fn palette_appearance(&self, name: &str, connector: &str) -> DialogAppearance {
        let chosen = BTreeMap::from([("palette".to_owned(), name.to_owned())]);
        let directory = self.config_state.source.directory();
        let colors = match StyleFile::load(directory, Style::DEFAULT_NAME, &chosen) {
            Ok(style) if style.option_problems().is_empty() => style.dialog_palette(),
            problem => {
                tracing::warn!(
                    palette = name,
                    problem = ?problem.map(|style| style.option_problems().to_vec()),
                    "the dialog colors name a palette the default style cannot use; the style \
                     shown is used"
                );
                self.config.looks.on(connector).dialog_palette()
            }
        };
        DialogAppearance::Style { colors }
    }
}
