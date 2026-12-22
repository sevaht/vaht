//! Layer surfaces: bars, backdrops, notifications and the session lock.

use smithay_client_toolkit::reexports::client::protocol::wl_output;
use smithay_client_toolkit::shell::WaylandSurface as _;
use smithay_client_toolkit::shell::wlr_layer::{Anchor, KeyboardInteractivity, LayerSurface};

use super::state::{LockSurfaceEvents, SessionLockEvents};
use super::{TestClient, TestLayer};

impl TestClient {
    /// Returns how many of this client's layer surfaces vaht has closed,
    /// after reading everything vaht sent.
    ///
    /// # Panics
    ///
    /// Panics if the connection to vaht fails.
    pub fn closed_layers(&mut self) -> usize {
        self.roundtrip();
        self.state.closed_layers
    }

    /// Opens a bar `thickness` pixels tall across the bottom of the output, in
    /// `layer`, filled with `color`.
    ///
    /// With `is_exclusive`, windows are not maximized over it. Waits until
    /// vaht has its first frame. Waits until vaht has its first frame.
    ///
    /// # Panics
    ///
    /// Panics if vaht has no layer shell or the connection fails.
    pub fn open_bar(
        &mut self,
        layer: TestLayer,
        thickness: u32,
        is_exclusive: bool,
        color: [u8; 3],
    ) {
        let surface = self.open_layer(layer, color, |bar| {
            bar.set_anchor(Anchor::BOTTOM | Anchor::LEFT | Anchor::RIGHT);
            bar.set_size(0, thickness);
            if is_exclusive {
                bar.set_exclusive_zone(i32::try_from(thickness).expect("bars are thin"));
            }
        });
        self.state.layers.push(surface);
    }

    /// Opens a bar like [`Self::open_bar`], not exclusive, that takes the
    /// keyboard when clicked.
    ///
    /// A panel with a search field does so.
    ///
    /// # Panics
    ///
    /// Panics if vaht has no layer shell or the connection fails.
    pub fn open_keyboard_bar(&mut self, layer: TestLayer, thickness: u32, color: [u8; 3]) {
        let surface = self.open_layer(layer, color, |bar| {
            bar.set_anchor(Anchor::BOTTOM | Anchor::LEFT | Anchor::RIGHT);
            bar.set_size(0, thickness);
            bar.set_keyboard_interactivity(KeyboardInteractivity::OnDemand);
        });
        self.state.layers.push(surface);
    }

    /// Commits every layer surface again, unchanged, as a panel redrawing
    /// its clock does.
    ///
    /// # Panics
    ///
    /// Panics if the connection to vaht fails.
    pub fn commit_layers(&mut self) {
        for layer in &self.state.layers {
            layer.commit();
        }
        self.roundtrip();
    }

    /// Opens a layer surface covering the whole output in `layer`, filled
    /// with `color`, as a wallpaper is. Waits until vaht has its first
    /// frame.
    ///
    /// # Panics
    ///
    /// Panics if vaht has no layer shell or the connection fails.
    pub fn open_backdrop(&mut self, layer: TestLayer, color: [u8; 3]) {
        let surface = self.open_layer(layer, color, |backdrop| {
            backdrop.set_anchor(Anchor::all());
            backdrop.set_exclusive_zone(-1);
        });
        self.state.layers.push(surface);
    }

    /// Creates a layer surface in `layer` and lets `arrange` set it up.
    ///
    /// It waits until the surface has drawn and vaht has the frame.
    pub(super) fn open_layer(
        &mut self,
        layer: TestLayer,
        color: [u8; 3],
        arrange: impl FnOnce(&LayerSurface),
    ) -> LayerSurface {
        self.open_layer_named("vaht.test", layer, color, arrange)
    }

    /// Does what [`Self::open_layer`] does, with `namespace`.
    pub(super) fn open_layer_named(
        &mut self,
        namespace: &str,
        layer: TestLayer,
        color: [u8; 3],
        arrange: impl FnOnce(&LayerSurface),
    ) -> LayerSurface {
        let handle = self.queue.handle();
        let surface = self.state.compositor.create_surface(&handle);
        let layer_surface = self.state.layer_shell.create_layer_surface(
            &handle,
            surface,
            layer.into(),
            Some(namespace),
            None,
        );
        arrange(&layer_surface);
        layer_surface.commit();
        self.state
            .layer_colors
            .push((layer_surface.wl_surface().clone(), color));
        let expected = self.state.first_draws + 1;
        self.dispatch_until(|state| state.first_draws >= expected);
        self.roundtrip();
        layer_surface
    }

    /// Opens a layer surface over the whole output named as a notification
    /// daemon names its own, filled with `color`.
    ///
    /// # Panics
    ///
    /// Panics if vaht has no layer shell or the connection fails.
    pub fn open_notification(&mut self, color: [u8; 3]) {
        let surface = self.open_layer_named("notifications", TestLayer::Top, color, |cover| {
            cover.set_anchor(Anchor::all());
        });
        self.state.layers.push(surface);
    }

    /// Locks the session, as a screen locker does: a surface filled with
    /// `color` on every output. Returns whether vaht said it is locked.
    ///
    /// # Panics
    ///
    /// Panics if the connection to vaht fails.
    pub fn lock_session(&mut self, color: [u8; 3]) -> bool {
        let handle = self.queue.handle();
        let lock = self.session_locks.lock(&handle, SessionLockEvents);
        let outputs: Vec<wl_output::WlOutput> = self.state.outputs.outputs().collect();
        for output in &outputs {
            let surface = self.state.compositor.create_surface(&handle);
            let _lock_surface = lock.get_lock_surface(
                &surface,
                output,
                &handle,
                LockSurfaceEvents {
                    surface: surface.clone(),
                    color,
                },
            );
        }
        self.session_lock = Some(lock);
        self.dispatch_until(|state| state.is_session_locked.is_some());
        self.state.is_session_locked == Some(true)
    }

    /// Unlocks the session the client locked.
    ///
    /// # Panics
    ///
    /// Panics if the client holds no lock or the connection fails.
    pub fn unlock_session(&mut self) {
        let lock = self.session_lock.take().expect("the client holds the lock");
        lock.unlock_and_destroy();
        self.state.is_session_locked = None;
        self.roundtrip();
    }
}
