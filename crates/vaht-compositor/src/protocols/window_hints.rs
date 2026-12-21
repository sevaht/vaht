//! What windows say about themselves beyond `xdg_toplevel`.
//!
//! A bell rung (`xdg_system_bell_v1`), a tag and a description
//! (`xdg_toplevel_tag_manager_v1`), and a parent in another program
//! (`zxdg_exporter_v2` and `zxdg_importer_v2`, which portal dialogs use to sit
//! over the window that opened them); and the windows, as other programs see
//! them listed (`ext_foreign_toplevel_list_v1`, kept by
//! [`crate::toplevel_list`]).
//!
//! Smithay keeps a window's tag and description with it, and sets the
//! parent an imported handle names; vaht has no use for a bell yet, so it
//! is only logged.

use smithay::reexports::wayland_server::protocol::wl_surface::WlSurface;
use smithay::wayland::foreign_toplevel_list::{
    ForeignToplevelListHandler, ForeignToplevelListState,
};
use smithay::wayland::xdg_foreign::{XdgForeignHandler, XdgForeignState};
use smithay::wayland::xdg_system_bell::XdgSystemBellHandler;
use smithay::wayland::xdg_toplevel_tag::XdgToplevelTagHandler;

use smithay::reexports::wayland_protocols::xdg::shell::server::xdg_toplevel::XdgToplevel;

use crate::Compositor;
use crate::window_manager::Window;

impl XdgSystemBellHandler for Compositor {
    fn ring(&mut self, surface: Option<WlSurface>) {
        tracing::debug!(?surface, "a program rang the bell");
    }
}

impl XdgToplevelTagHandler for Compositor {
    fn set_tag(&mut self, toplevel: XdgToplevel, _tag: String) {
        self.follow_tags_of(&toplevel);
    }

    fn set_description(&mut self, toplevel: XdgToplevel, _description: String) {
        self.follow_tags_of(&toplevel);
    }
}

impl Compositor {
    /// Takes the tag and description a program gave `toplevel` into its window.
    ///
    /// A window not yet placed reads them with its first commit.
    fn follow_tags_of(&mut self, toplevel: &XdgToplevel) {
        let Some(window) = self
            .protocols
            .xdg_shell
            .get_toplevel(toplevel)
            .and_then(|surface| self.toplevels.window_of(surface.wl_surface()))
        else {
            return;
        };
        if self
            .window_manager
            .window(window)
            .is_some_and(Window::is_placed)
        {
            self.commit_toplevel(window);
        }
    }
}

impl ForeignToplevelListHandler for Compositor {
    fn foreign_toplevel_list_state(&mut self) -> &mut ForeignToplevelListState {
        &mut self.protocols.foreign_toplevel_list
    }
}

impl XdgForeignHandler for Compositor {
    fn xdg_foreign_state(&mut self) -> &mut XdgForeignState {
        &mut self.protocols.xdg_foreign
    }
}
