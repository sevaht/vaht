//! Surfaces and buffers: `wl_compositor`, `wl_subcompositor`, `wl_shm`, and
//! the fractional scale clients are told to draw at.

use smithay::backend::renderer::utils::on_commit_buffer_handler;
use smithay::desktop::PopupManager;
use smithay::output::Output;
use smithay::reexports::wayland_server::protocol::wl_buffer::WlBuffer;
use smithay::reexports::wayland_server::protocol::wl_surface::WlSurface;
use smithay::reexports::wayland_server::{Client, Resource as _};
use smithay::wayland::buffer::BufferHandler;
use smithay::wayland::commit_timing::CommitTimerStateUserData;
use smithay::wayland::compositor::{
    BufferAssignment, CompositorClientState, CompositorHandler, CompositorState, SurfaceAttributes,
    TraversalAction, add_pre_commit_hook, send_surface_state, with_states,
    with_surface_tree_downward,
};
use smithay::wayland::dmabuf::get_dmabuf;
use smithay::wayland::fractional_scale::{FractionalScaleHandler, with_fractional_scale};
use smithay::wayland::shm::{ShmHandler, ShmState};

use smithay::wayland::shell::xdg::XdgToplevelSurfaceData;
use smithay::xwayland::XWaylandClientData;

use crate::Compositor;
use crate::client::ClientState;
use crate::event_loop_handles::EventLoopHandles;
use crate::rate_limit::RateLimit;

impl CompositorHandler for Compositor {
    fn compositor_state(&mut self) -> &mut CompositorState {
        &mut self.protocols.compositor
    }

    fn client_compositor_state<'a>(&self, client: &'a Client) -> &'a CompositorClientState {
        // vaht inserts every client with a ClientState, but Smithay inserts
        // Xwayland's with its own.
        if let Some(xwayland) = client.get_data::<XWaylandClientData>() {
            return &xwayland.compositor_state;
        }
        &client
            .get_data::<ClientState>()
            .expect("every other client is inserted with a ClientState")
            .compositor_state
    }

    fn new_surface(&mut self, surface: &WlSurface) {
        // A commit held until a moment (commit timing) wakes nothing by
        // itself; vaht looks for the moment once the commit is in. This hook
        // runs before Smithay's registers the moment, so it asks only
        // whether the surface was ever timed.
        add_pre_commit_hook::<Self, _>(surface, |compositor, _, surface| {
            compositor.fence_waits.hold_until_drawn(
                surface,
                EventLoopHandles::new(&compositor.loop_handle, &compositor.ledger),
            );
            compositor.note_buffer_without_toplevel(surface);
            let is_timed = with_states(surface, |states| {
                states.data_map.get::<CommitTimerStateUserData>().is_some()
            });
            if is_timed {
                compositor
                    .frame_pacing
                    .check_soon(&compositor.loop_handle, &compositor.ledger);
            }
        });
    }

    fn destroyed(&mut self, _surface: &WlSurface) {
        self.client_cleanup.note_released();
    }

    fn commit(&mut self, surface: &WlSurface) {
        // Off unless asked for: counting these per second is how a program
        // drawing faster than its screen is found.
        tracing::trace!(surface = ?surface.id(), "surface committed");
        on_commit_buffer_handler::<Self>(surface);
        self.handle_commit(surface);
    }
}

impl Compositor {
    /// Warns, naming the client, when a commit attaches a buffer to a surface
    /// whose `xdg_toplevel` the client destroyed.
    ///
    /// That happens before it acknowledged a configure.
    ///
    /// That breaks the protocol (`unconfigured_buffer`); Smithay then finds
    /// no toplevel to post the error on and logs "surface missing from
    /// known toplevels" at error level, with no hint of the client
    /// (`upstream.md`, 13). This runs before Smithay's own hook, and asks
    /// what it asks. Told at most once in ten seconds, as such a client may
    /// do it every frame.
    fn note_buffer_without_toplevel(&self, surface: &WlSurface) {
        /// The most often a client is told of it.
        const EVERY: std::time::Duration = std::time::Duration::from_secs(10);
        thread_local! {
            /// Lets one be warned of once in ten seconds.
            static LIMIT: std::cell::Cell<RateLimit> =
                const { std::cell::Cell::new(RateLimit::new(EVERY)) };
        }
        let is_unconfigured_buffer = with_states(surface, |states| {
            let attaches_buffer = matches!(
                states
                    .cached_state
                    .get::<SurfaceAttributes>()
                    .pending()
                    .buffer,
                Some(BufferAssignment::NewBuffer(_))
            );
            attaches_buffer
                && states
                    .data_map
                    .get::<XdgToplevelSurfaceData>()
                    .is_some_and(|data| {
                        data.lock()
                            .expect("no thread panics while holding toplevel attributes")
                            .last_acked
                            .is_none()
                    })
        });
        if !is_unconfigured_buffer
            || self
                .protocols
                .xdg_shell
                .toplevel_surfaces()
                .iter()
                .any(|toplevel| toplevel.wl_surface() == surface)
        {
            return;
        }
        if RateLimit::note_in(&LIMIT, std::time::Instant::now()).is_none() {
            return;
        }
        let pid = self
            .display_handle
            .get_client(surface.id())
            .ok()
            .and_then(|client| client.get_credentials(&self.display_handle).ok())
            .map(|credentials| credentials.pid);
        let app_id = with_states(surface, |states| {
            states
                .data_map
                .get::<XdgToplevelSurfaceData>()
                .and_then(|data| {
                    data.lock()
                        .expect("no thread panics while holding toplevel attributes")
                        .app_id
                        .clone()
                })
        });
        tracing::warn!(
            ?pid,
            ?app_id,
            "a client attached a buffer to a surface whose toplevel it destroyed"
        );
    }
}

impl BufferHandler for Compositor {
    /// Keeps a client's GPU buffer until its requests are handled, so that
    /// its last close, which can wait for the GPU's driver, is not made here.
    fn buffer_destroyed(&mut self, buffer: &WlBuffer) {
        if let Ok(dmabuf) = get_dmabuf(buffer) {
            self.destroyed_buffers.push(dmabuf.clone());
        }
    }
}

impl ShmHandler for Compositor {
    fn shm_state(&self) -> &ShmState {
        &self.protocols.shm
    }
}

impl FractionalScaleHandler for Compositor {
    /// Until vaht knows which output the surface is on (its next frame),
    /// it is told the primary output's scale.
    fn new_fractional_scale(&mut self, surface: WlSurface) {
        let scale = self.outputs.primary().current_scale().fractional_scale();
        with_states(&surface, |states| {
            with_fractional_scale(states, |fractional| fractional.set_preferred_scale(scale));
        });
    }
}

/// Tells every surface of the tree at `root`, and of its popups, to draw at
/// `output`'s scale and transform ([`tell_tree_scale`]).
pub(crate) fn tell_output_scale(root: &WlSurface, output: &Output) {
    tell_tree_scale(root, output);
    for (popup, _) in PopupManager::popups_for_surface(root) {
        tell_tree_scale(popup.wl_surface(), output);
    }
}

/// Tells every surface of the tree at `root` to draw at `output`'s scale and transform.
///
/// It sends the fractional scale (`wp_fractional_scale_v1`), for clients that
/// scale themselves exactly, and the whole scale above it
/// (`wl_surface.preferred_buffer_scale`) for the others. Both are sent only
/// when they change, so this runs at every frame.
fn tell_tree_scale(root: &WlSurface, output: &Output) {
    let scale = output.current_scale();
    let (fractional, whole) = (scale.fractional_scale(), scale.integer_scale());
    let transform = output.current_transform();
    with_surface_tree_downward(
        root,
        (),
        |_, _, ()| TraversalAction::DoChildren(()),
        |surface, states, ()| {
            send_surface_state(surface, states, whole, transform);
            crate::protocols::color_management::tell_preferred(states, output);
            with_fractional_scale(states, |state| state.set_preferred_scale(fractional));
        },
        |_, _, ()| true,
    );
}
