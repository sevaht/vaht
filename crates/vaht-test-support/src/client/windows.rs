//! Opening windows of every kind, changing them, and closing them.

use smithay_client_toolkit::globals::ProvidesBoundGlobal;
use smithay_client_toolkit::reexports::client::Proxy as _;
use smithay_client_toolkit::reexports::client::protocol::wl_data_device_manager::DndAction;
use smithay_client_toolkit::reexports::client::protocol::wl_subcompositor::WlSubcompositor;
use smithay_client_toolkit::reexports::client::protocol::wl_subsurface::WlSubsurface;
use smithay_client_toolkit::reexports::client::protocol::wl_surface;
use smithay_client_toolkit::reexports::protocols::{
    wp::color_management::v1::client::wp_color_manager_v1,
    xdg::shell::client::xdg_wm_base::XdgWmBase,
};
use smithay_client_toolkit::shell::WaylandSurface as _;
use smithay_client_toolkit::shell::xdg::popup::Popup;
use smithay_client_toolkit::shell::xdg::window::{DecorationMode, WindowDecorations};
use smithay_client_toolkit::shell::xdg::{XdgPositioner, XdgSurface as _};

use super::state::{HandMadeRole, NoEvents, bind};
use super::{
    BUTTON_LEFT, BUTTON_RIGHT, KdeAsking, KdeExchange, Opening, POPUP_SIZE, TestClient,
    TheToplevel, Told, WINDOW_COLOR, WINDOW_SIZE, state,
};

/// The version of `wl_surface` from which it hears the scale to draw at.
const PREFERRED_BUFFER_SCALE_SINCE: u32 = wl_surface::EVT_PREFERRED_BUFFER_SCALE_SINCE;

/// A surface within a window ([`TestClient::open_surface_within`]).
#[derive(Debug)]
pub struct SurfaceWithin {
    /// The surface.
    surface: wl_surface::WlSurface,
    /// What makes it part of the window.
    _role: WlSubsurface,
}

impl TestClient {
    /// Opens `count` windows and waits until each has been shown once.
    ///
    /// # Panics
    ///
    /// Panics if the connection to vaht fails.
    pub fn open_windows(&mut self, count: usize) {
        self.open_windows_decorated(count, WindowDecorations::RequestServer, Opening::Normal);
    }

    /// Draws window `index` at `size`, a size of its own choosing.
    ///
    /// It commits after having acked what vaht last asked, as a client that
    /// keeps an aspect ratio does.
    ///
    /// # Panics
    ///
    /// Panics if there is no such window, or the connection to vaht fails.
    pub fn draw_window_at(&mut self, index: usize, size: (u32, u32)) {
        // The configures sent so far are acked first.
        self.roundtrip();
        let handle = self.queue.handle();
        let window = self.state.windows[index].clone();
        self.state.draw(&window, &handle, size);
        self.roundtrip();
    }

    /// Opens a popup on window `index` that grabs, as a menu does.
    ///
    /// It grabs with the last button press the client was sent, which is
    /// what a program opening a menu on a click does.
    ///
    /// # Panics
    ///
    /// Panics if there is no such window, no button was pressed on the
    /// client, or the connection to vaht fails.
    pub fn open_menu_popup(&mut self, index: usize) {
        let serial = self
            .state
            .last_button_serial
            .expect("a button was pressed on the client");
        let handle = self.queue.handle();
        let positioner =
            XdgPositioner::new(&self.state.xdg_shell).expect("vaht offers xdg positioners");
        positioner.set_size(POPUP_SIZE.0, POPUP_SIZE.1);
        positioner.set_anchor_rect(10, 10, 1, 1);
        let surface = self.state.compositor.create_surface(&handle);
        let popup = Popup::from_surface(
            Some(self.state.windows[index].xdg_surface()),
            &positioner,
            &handle,
            surface,
            &self.state.xdg_shell,
        )
        .expect("vaht offers popups");
        popup.xdg_popup().grab(&self.seat, serial);
        popup.wl_surface().commit();
        self.state.popups.push(popup);
        self.roundtrip();
        // The configure answered, the popup is drawn.
        self.roundtrip();
    }

    /// Gives window `index` the title `title`.
    ///
    /// # Panics
    ///
    /// Panics if there is no such window, or the connection to vaht fails.
    pub fn retitle_window(&mut self, index: usize, title: &str) {
        let window = &self.state.windows[index];
        window.set_title(title);
        window.commit();
        self.roundtrip();
    }

    /// Opens a surface within window `index`, `place` from its corner, as large
    /// as a window and all `color`.
    ///
    /// It shows what it draws at once, not with the window (desync), as a
    /// video in a page does. Returns it, to draw it again with
    /// [`Self::redraw_surface_within`].
    ///
    /// # Panics
    ///
    /// Panics if there is no such window, or the connection to vaht fails.
    pub fn open_surface_within(
        &mut self,
        index: usize,
        place: (i32, i32),
        color: [u8; 3],
    ) -> SurfaceWithin {
        let handle = self.queue.handle();
        let subcompositor: WlSubcompositor = bind(&self.globals, &handle, "wl_subcompositor");
        let parent = self.state.windows[index].wl_surface().clone();
        let surface = self.state.compositor.create_surface(&handle);
        let role = subcompositor.get_subsurface(&surface, &parent, &handle, NoEvents);
        role.set_position(place.0, place.1);
        role.set_desync();
        subcompositor.destroy();
        let within = SurfaceWithin {
            surface,
            _role: role,
        };
        self.redraw_surface_within(&within, color);
        // It is placed as its parent commits.
        parent.commit();
        self.roundtrip();
        within
    }

    /// Draws `within` again, all `color`.
    ///
    /// # Panics
    ///
    /// Panics if the connection to vaht fails.
    pub fn redraw_surface_within(&mut self, within: &SurfaceWithin, color: [u8; 3]) {
        let handle = self.queue.handle();
        self.state
            .fill(&within.surface, &handle, WINDOW_SIZE, color);
        self.roundtrip();
    }

    /// Opens a window its program tags `tag` (xdg-toplevel-tag).
    ///
    /// # Panics
    ///
    /// Panics if the connection to vaht fails.
    pub fn open_tagged_window(&mut self, tag: &str) {
        let handle = self.queue.handle();
        let surface = self.state.compositor.create_surface(&handle);
        let window =
            self.state
                .xdg_shell
                .create_window(surface, WindowDecorations::RequestServer, &handle);
        window.set_title("tagged");
        window.set_app_id("vaht.test");
        self.state
            .tags
            .set_toplevel_tag(window.xdg_toplevel(), tag.to_owned());
        window.commit();
        let drawn = self.state.first_draws + 1;
        self.state.windows.push(window);
        self.dispatch_until(|state| state.first_draws >= drawn);
        self.roundtrip();
    }

    /// Opens a window whose application id is `app_id`.
    ///
    /// # Panics
    ///
    /// Panics if the connection to vaht fails.
    pub fn open_window_of_program(&mut self, app_id: &str) {
        let handle = self.queue.handle();
        let surface = self.state.compositor.create_surface(&handle);
        let window =
            self.state
                .xdg_shell
                .create_window(surface, WindowDecorations::RequestServer, &handle);
        window.set_title("named");
        window.set_app_id(app_id);
        window.commit();
        let drawn = self.state.first_draws + 1;
        self.state.windows.push(window);
        self.dispatch_until(|state| state.first_draws >= drawn);
        self.roundtrip();
    }

    /// Has the program say which window its newest is (`tag`) and what it is
    /// for (`description`).
    ///
    /// It does so after the window is shown.
    ///
    /// # Panics
    ///
    /// Panics if the client has no window or the connection fails.
    pub fn retag_newest_window(&mut self, tag: &str, description: &str) {
        let window = self.state.windows.last().expect("a window");
        self.state
            .tags
            .set_toplevel_tag(window.xdg_toplevel(), tag.to_owned());
        self.state
            .tags
            .set_toplevel_description(window.xdg_toplevel(), description.to_owned());
        self.roundtrip();
        self.roundtrip();
    }

    /// Reads what vaht has sent and answers it, pings among it.
    ///
    /// Between calls on the client it reads nothing, as a hung program does.
    ///
    /// # Panics
    ///
    /// Panics if the connection to vaht fails.
    pub fn catch_up(&mut self) {
        // The answers to the first go out before the second returns.
        self.roundtrip();
        self.roundtrip();
    }

    /// Closes the client's popups, as choosing from a menu does.
    ///
    /// # Panics
    ///
    /// Panics if the connection to vaht fails.
    pub fn close_menu_popups(&mut self) {
        self.state.popups.clear();
        self.roundtrip();
    }

    /// Takes the client's popups down, keeping their surfaces.
    ///
    /// Nothing is committed, which would tell vaht by itself.
    ///
    /// # Panics
    ///
    /// Panics if the connection to vaht fails.
    pub fn take_popups_down(&mut self) {
        for popup in &self.state.popups {
            popup.xdg_popup().destroy();
        }
        self.roundtrip();
    }

    /// Returns how many of the client's popups vaht has closed.
    ///
    /// # Panics
    ///
    /// Panics if the connection to vaht fails.
    pub fn popups_closed(&mut self) -> usize {
        self.roundtrip();
        self.state.popups_done
    }

    /// Returns what window `index` was last told of its surroundings.
    ///
    /// # Panics
    ///
    /// Panics if there is no such window, or the connection to vaht fails.
    pub fn told(&mut self, index: usize) -> Told {
        self.roundtrip();
        let surface = self.state.windows[index].wl_surface();
        self.state
            .told
            .iter()
            .find(|(known, _)| known == surface)
            .map(|(_, told)| *told)
            .expect("an open window was configured")
    }

    /// Makes window `index` fullscreen on the output named `name`.
    ///
    /// # Panics
    ///
    /// Panics if there is no such window or output, or the connection fails.
    pub fn make_window_fullscreen_on(&mut self, index: usize, name: &str) {
        let output = self
            .state
            .outputs
            .outputs()
            .find(|output| {
                let info = self.state.outputs.info(output);
                info.and_then(|info| info.name).as_deref() == Some(name)
            })
            .expect("an output of that name");
        let window = self.state.windows.get(index).expect("a window");
        window.xdg_toplevel().set_fullscreen(Some(&output));
        self.roundtrip();
    }

    /// Presses the right button at `at`, over window `index`, and asks for its
    /// window menu.
    ///
    /// The menu is asked for `within` its content, and the button is then let
    /// go.
    ///
    /// # Panics
    ///
    /// Panics if there is no such window, or the connection to vaht fails.
    pub fn ask_for_window_menu(&mut self, index: usize, at: (u32, u32), within: (i32, i32)) {
        self.state.last_button_serial = None;
        self.move_pointer_to(at.0, at.1);
        self.press(BUTTON_RIGHT);
        self.dispatch_until(|state| state.last_button_serial.is_some());
        let serial = self
            .state
            .last_button_serial
            .expect("the press that was waited for reports its serial");
        let window = self.state.windows.get(index).expect("a window");
        window
            .xdg_toplevel()
            .show_window_menu(&self.seat, serial, within.0, within.1);
        self.roundtrip();
        self.release(BUTTON_RIGHT);
    }

    /// Opens one window whose surface is `inset` pixels larger than its window
    /// geometry on every side.
    ///
    /// The rim is drawn in [`OUTSIDE_COLOR`](super::OUTSIDE_COLOR): what a client's shadow, or an
    /// interface laid out past its size, looks like. Waits until it has been
    /// shown once.
    ///
    /// # Panics
    ///
    /// Panics if the connection to vaht fails.
    pub fn open_window_drawing_outside_its_geometry(&mut self, inset: u32) {
        self.state.outside_geometry = Some(inset);
        self.open_windows(1);
    }

    /// Opens `count` windows that ask to draw their own decorations, as
    /// Chromium's do.
    ///
    /// That is xdg-decoration's client side. It waits until each has been
    /// shown once.
    ///
    /// # Panics
    ///
    /// Panics if the connection to vaht fails.
    pub fn open_self_decorated_windows(&mut self, count: usize) {
        self.open_windows_decorated(count, WindowDecorations::RequestClient, Opening::Normal);
    }

    /// Has window `index`, which asked for vaht's frame, decide to draw its own.
    ///
    /// A program that finds out it can does this. It waits until the window
    /// has drawn again under the size vaht then asks for.
    ///
    /// # Panics
    ///
    /// Panics if there is no such window, or the connection to vaht fails.
    pub fn switch_to_own_frame(&mut self, index: usize) {
        let window = self.state.windows[index].clone();
        let configured = self.state.configures;
        window.request_decoration_mode(Some(DecorationMode::Client));
        window.commit();
        self.dispatch_until(|state| state.configures > configured);
        self.roundtrip();
    }

    /// Opens a window that asks to draw its own decorations and to be maximized
    /// before it first draws.
    ///
    /// Brave's restored window does the same. It waits until the window is
    /// shown once.
    ///
    /// # Panics
    ///
    /// Panics if the connection to vaht fails.
    pub fn open_self_decorated_window_maximized(&mut self) {
        self.open_windows_decorated(1, WindowDecorations::RequestClient, Opening::Maximized);
    }

    /// Opens `count` windows that never speak of decorations, and waits until
    /// each is shown.
    ///
    /// They make no xdg-decoration object, as Wine's frameless windows and
    /// GTK's do.
    ///
    /// # Panics
    ///
    /// Panics if the connection to vaht fails.
    pub fn open_windows_without_decoration_negotiation(&mut self, count: usize) {
        self.open_windows_decorated(count, WindowDecorations::ClientOnly, Opening::Normal);
    }

    /// Opens a window that asks KDE's way for the server's frame, and waits
    /// until it is shown.
    ///
    /// It makes no xdg-decoration object, as GTK 3 does.
    ///
    /// The request is made when `asking` says.
    ///
    /// # Panics
    ///
    /// Panics if the connection to vaht fails.
    pub fn open_window_asking_kde_for_the_servers_frame(&mut self, asking: KdeAsking) {
        self.open_window_asking_kde_for_a_mode(2, asking);
    }

    /// Like [`Self::open_window_asking_kde_for_the_servers_frame`], asking for
    /// the mode `mode`.
    ///
    /// KDE numbers the modes 0 none, 1 the client's frame, 2 the server's. The
    /// window asks again when told another, as GTK 3 does.
    ///
    /// # Panics
    ///
    /// Panics if the connection to vaht fails.
    pub fn open_window_asking_kde_for_a_mode(&mut self, mode: u32, asking: KdeAsking) {
        use smithay_client_toolkit::reexports::protocols_misc::server_decoration::client::{
            org_kde_kwin_server_decoration::Mode,
        };
        let handle = self.queue.handle();
        let surface = self.state.compositor.create_surface(&handle);
        let wanted = Mode::try_from(mode).unwrap_or(Mode::Server);
        let ask = |client: &mut Self| {
            let decoration =
                client
                    .kde_decorations
                    .create(&surface, &handle, state::KdeDecorationEvents(mode));
            client.state.kde_requests += 1;
            decoration.request_mode(wanted);
            decoration
        };
        let first = (asking == KdeAsking::BeforeTheRole).then(|| ask(self));
        let window = self.state.xdg_shell.create_window(
            surface.clone(),
            WindowDecorations::ClientOnly,
            &handle,
        );
        let second = (asking == KdeAsking::AfterTheRole).then(|| ask(self));
        window.set_title("test window 1");
        window.set_app_id("vaht.test");
        window.commit();
        self.state.windows.push(window);
        let expected = self.state.first_draws + 1;
        self.dispatch_until(|state| state.first_draws >= expected);
        self.roundtrip();
        drop((first, second));
    }

    /// Returns the modes vaht told the KDE decoration object, in order, and how
    /// many times the client asked for one.
    ///
    /// The client asks again when told another. This is once vaht has handled
    /// everything sent so far.
    ///
    /// # Panics
    ///
    /// Panics if the connection to vaht fails.
    pub fn kde_decoration_exchange(&mut self) -> KdeExchange {
        self.roundtrip();
        KdeExchange {
            heard: self.state.kde_modes.clone(),
            requests: self.state.kde_requests,
        }
    }

    /// Opens `count` windows asking for `decorations`, and waits until each
    /// has been shown once.
    pub(super) fn open_windows_decorated(
        &mut self,
        count: usize,
        decorations: WindowDecorations,
        opening: Opening,
    ) {
        let handle = self.queue.handle();
        for number in 0..count {
            let surface = self.state.compositor.create_surface(&handle);
            let window = self
                .state
                .xdg_shell
                .create_window(surface, decorations, &handle);
            window.set_title(format!("test window {}", number + 1));
            window.set_app_id("vaht.test");
            if opening == Opening::Maximized {
                window.set_maximized();
            }
            window.commit();
            self.state.windows.push(window);
        }
        // Each window draws when it is first configured. A window on a hidden
        // workspace gets no frame callbacks, so waiting for those would
        // wait forever; once vaht has the commits, screenshots show them.
        let expected = self.state.first_draws + count;
        self.dispatch_until(|state| state.first_draws >= expected);
        self.roundtrip();
    }

    /// Has window `index` give up its toplevel and xdg surface and make new
    /// ones for the same `wl_surface`, titled "recreated".
    ///
    /// Wine does this when a window gains a caption. It waits until vaht has
    /// the new window. The window must be one without decoration negotiation
    /// ([`Self::open_windows_without_decoration_negotiation`]), and is no
    /// longer one of the client's windows.
    ///
    /// # Panics
    ///
    /// Panics if there is no such window, or the connection to vaht fails.
    pub fn recreate_window_role(&mut self, index: usize) {
        self.remake_window_role(index, false);
    }

    /// Like [`Self::recreate_window_role`], but the new toplevel is made
    /// later.
    ///
    /// It is made only after vaht has handled the destruction of the old one,
    /// as Dark Souls Remastered's is.
    ///
    /// # Panics
    ///
    /// Panics if there is no such window, or the connection to vaht fails.
    pub fn replace_window_after_closing_it(&mut self, index: usize) {
        self.remake_window_role(index, true);
    }

    /// Gives window `index`'s surface a new role, after a roundtrip if
    /// `is_paused`.
    pub(super) fn remake_window_role(&mut self, index: usize, is_paused: bool) {
        let handle = self.queue.handle();
        assert!(index < self.state.windows.len(), "a window");
        let window = self.state.windows.remove(index);
        let surface = window.wl_surface().clone();
        window.xdg_toplevel().destroy();
        window.xdg_surface().destroy();
        surface.attach(None, 0, 0);
        surface.commit();
        // Dropping the window would destroy the surface, which has a new
        // role.
        self.state.retired_windows.push(window);
        if is_paused {
            self.roundtrip();
        }
        let wm_base: XdgWmBase =
            ProvidesBoundGlobal::<XdgWmBase, 5>::bound_global(&self.state.xdg_shell)
                .expect("vaht offers xdg_wm_base");
        let xdg_surface = wm_base.get_xdg_surface(&surface, &handle, HandMadeRole);
        let toplevel = xdg_surface.get_toplevel(&handle, HandMadeRole);
        toplevel.set_app_id("vaht.test".to_owned());
        toplevel.set_title("recreated".to_owned());
        surface.commit();
        let expected = self.state.hand_made_configures + 1;
        self.dispatch_until(|state| state.hand_made_configures >= expected);
        let buffer = self.state.icon_buffer(64, WINDOW_COLOR);
        surface.attach(Some(&buffer), 0, 0);
        surface.commit();
        self.state.hand_made_roles.push((xdg_surface, toplevel));
        self.roundtrip();
    }

    /// Opens a window made by hand at xdg-shell 7, newer than the toolkit speaks.
    ///
    /// [`Self::states_of_newest_window`] says what it was told it is in.
    ///
    /// # Panics
    ///
    /// Panics if vaht does not offer `xdg_wm_base` 7 or the connection fails.
    pub fn open_window_hearing_every_state(&mut self) {
        let handle = self.queue.handle();
        let wm_base: XdgWmBase = self
            .state
            .registry
            .bind_one(&handle, 7..=7, HandMadeRole)
            .expect("vaht offers xdg_wm_base 7");
        let surface = self.state.compositor.create_surface(&handle);
        let xdg_surface = wm_base.get_xdg_surface(&surface, &handle, HandMadeRole);
        let toplevel = xdg_surface.get_toplevel(&handle, HandMadeRole);
        toplevel.set_title("states".to_owned());
        surface.commit();
        let expected = self.state.hand_made_configures + 1;
        self.dispatch_until(|state| state.hand_made_configures >= expected);
        let buffer = self.state.icon_buffer(64, WINDOW_COLOR);
        surface.attach(Some(&buffer), 0, 0);
        surface.commit();
        self.state.hand_made_roles.push((xdg_surface, toplevel));
        self.roundtrip();
    }

    /// Returns the states, as xdg-shell numbers them, the last such window is in.
    ///
    /// # Panics
    ///
    /// Panics if the connection to vaht fails.
    pub fn states_of_newest_window(&mut self) -> Vec<u32> {
        self.roundtrip();
        self.state.hand_made_states.clone()
    }

    /// Has a new surface get an xdg surface and toplevel, then destroy the
    /// toplevel if `toplevel_is` says.
    ///
    /// It then attaches a buffer and commits before acknowledging the first
    /// configure: a protocol violation either way (`unconfigured_buffer`), for
    /// finding out what a compositor does with it. Returns whether the
    /// connection to vaht survived: Smithay ends it with the protocol error
    /// when the toplevel is still there, and with the toplevel gone has no one
    /// to tell.
    ///
    /// # Panics
    ///
    /// Panics if vaht does not offer `xdg_wm_base`.
    pub fn commit_a_buffer_before_acknowledging(&mut self, toplevel_is: TheToplevel) -> bool {
        let handle = self.queue.handle();
        let surface = self.state.compositor.create_surface(&handle);
        let wm_base: XdgWmBase =
            ProvidesBoundGlobal::<XdgWmBase, 5>::bound_global(&self.state.xdg_shell)
                .expect("vaht offers xdg_wm_base");
        let xdg_surface = wm_base.get_xdg_surface(&surface, &handle, HandMadeRole);
        let toplevel = xdg_surface.get_toplevel(&handle, HandMadeRole);
        surface.commit();
        if toplevel_is == TheToplevel::Destroyed {
            toplevel.destroy();
        }
        let buffer = self.state.icon_buffer(64, WINDOW_COLOR);
        surface.attach(Some(&buffer), 0, 0);
        surface.commit();
        self.queue.roundtrip(&mut self.state).is_ok()
    }

    /// Asks vaht to make window `index` fullscreen, as a game starting up
    /// does, without moving the pointer.
    ///
    /// # Panics
    ///
    /// Panics if there is no such window, or the connection to vaht fails.
    pub fn make_window_fullscreen(&mut self, index: usize) {
        let window = self.state.windows.get(index).expect("a window");
        window.xdg_toplevel().set_fullscreen(None);
        self.roundtrip();
    }

    /// Asks the fractional scale of the first window opened, and waits until
    /// vaht prefers `scale` for it.
    ///
    /// It returns the scale vaht last preferred.
    ///
    /// # Panics
    ///
    /// Panics if no window is open, or the connection to vaht fails.
    pub fn wait_for_fractional_scale(&mut self, scale: f64) -> Option<f64> {
        let handle = self.queue.handle();
        let surface = self.state.windows[0].wl_surface().clone();
        let _fractional = self.fractional_scales.get_fractional_scale(
            &surface,
            &handle,
            state::FractionalScaleEvents,
        );
        #[expect(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            reason = "a scale in 120ths, as the protocol sends it"
        )]
        let wanted = (scale * 120.0).round() as u32;
        self.dispatch_until(|state| state.fractional_scale == Some(wanted));
        self.state
            .fractional_scale
            .map(|scale| f64::from(scale) / 120.0)
    }

    /// Drags window `attached` (in opening order) along with a drag and drop,
    /// as a browser drags a tab out.
    ///
    /// It presses the left button at `from` (on window `origin`), starts a
    /// drag there, attaches the window with the pointer `offset` from its
    /// corner, and moves the pointer to `to`. The button stays down;
    /// [`Self::release`] drops.
    ///
    /// # Panics
    ///
    /// Panics if there are no such windows, or the connection fails.
    pub fn drag_window_along(
        &mut self,
        (origin, attached): (usize, usize),
        offset: (i32, i32),
        from: (u32, u32),
        to: (u32, u32),
    ) {
        let handle = self.queue.handle();
        self.state.last_button_serial = None;
        self.move_pointer_to(from.0, from.1);
        self.press(BUTTON_LEFT);
        self.dispatch_until(|state| state.last_button_serial.is_some());
        let serial = self
            .state
            .last_button_serial
            .expect("the press that was waited for reports its serial");
        let source =
            self.data_devices
                .create_drag_and_drop_source(&handle, ["text/plain"], DndAction::Move);
        source.start_drag(
            &self.data_device,
            self.state.windows[origin].wl_surface(),
            None,
            serial,
        );
        let drag = self
            .toplevel_drags
            .get_xdg_toplevel_drag(source.inner(), &handle, NoEvents);
        drag.attach(
            self.state.windows[attached].xdg_toplevel(),
            offset.0,
            offset.1,
        );
        self.roundtrip();
        self.move_pointer_to(to.0, to.1);
        self.roundtrip();
        // Kept until the drop: the drag ends with its source.
        self.drag_source = Some((source, drag));
    }

    /// Waits until vaht prefers a buffer scale of `scale` for a surface
    /// (`wl_surface.preferred_buffer_scale`); returns the last it preferred.
    ///
    /// # Panics
    ///
    /// Panics if the connection to vaht fails, or vaht's surfaces are too old to
    /// be told: the client toolkit would then take the outputs' scale for it.
    pub fn wait_for_preferred_scale(&mut self, scale: i32) -> Option<i32> {
        let version = self.state.compositor.wl_compositor().version();
        assert!(
            version >= PREFERRED_BUFFER_SCALE_SINCE,
            "surfaces of version {version} hear no preferred scale"
        );
        self.dispatch_until(|state| state.preferred_scale == Some(scale));
        self.state.preferred_scale
    }

    /// Opens a dialog of window `parent` (in opening order), modal if
    /// `is_modal`, titled `test dialog`.
    ///
    /// It waits until it has been shown once, and counts as a window after the
    /// others. It counts as a window after the others.
    ///
    /// # Panics
    ///
    /// Panics if there is no such window, or the connection to vaht fails.
    pub fn open_dialog(&mut self, parent: usize, is_modal: bool) {
        let handle = self.queue.handle();
        let surface = self.state.compositor.create_surface(&handle);
        let window =
            self.state
                .xdg_shell
                .create_window(surface, WindowDecorations::RequestServer, &handle);
        window.set_title("test dialog");
        window.set_app_id("vaht.test");
        window.set_parent(Some(&self.state.windows[parent]));
        if is_modal {
            self.state
                .dialogs
                .get_xdg_dialog(window.xdg_toplevel(), &handle, NoEvents)
                .set_modal();
        }
        window.commit();
        self.state.windows.push(window);
        let expected = self.state.first_draws + 1;
        self.dispatch_until(|state| state.first_draws >= expected);
        self.roundtrip();
    }

    /// Redraws window `index` (in opening order) fully transparent.
    ///
    /// It waits until vaht has the commit: what is beneath it shows through.
    ///
    /// # Panics
    ///
    /// Panics if there is no such window, or the connection to vaht fails.
    pub fn clear_window(&mut self, index: usize) {
        let handle = self.queue.handle();
        let surface = self.state.windows[index].wl_surface().clone();
        self.state
            .fill_pixels(&surface, &handle, WINDOW_SIZE, [0; 4]);
        self.roundtrip();
    }

    /// Returns whether vaht says it blurs what is behind surfaces that ask
    /// (`ext-background-effect-v1`).
    ///
    /// # Panics
    ///
    /// Panics if vaht never says, or the connection to vaht fails.
    pub fn blurs(&mut self) -> bool {
        self.roundtrip();
        self.state
            .blurs
            .expect("vaht says what it can do on binding")
    }

    /// Has window `index` ask for all that is behind it to be blurred, and
    /// waits until vaht has the commit.
    ///
    /// # Panics
    ///
    /// Panics if there is no such window, or the connection to vaht fails.
    pub fn blur_behind_window(&mut self, index: usize) {
        let handle = self.queue.handle();
        let window = &self.state.windows[index];
        let effect =
            self.background_effects
                .get_background_effect(window.wl_surface(), &handle, NoEvents);
        let region = smithay_client_toolkit::compositor::Region::new(&self.state.compositor)
            .expect("vaht offers wl_compositor");
        let signed = |length: u32| i32::try_from(length).expect("a window fits in i32");
        region.add(0, 0, signed(WINDOW_SIZE.0), signed(WINDOW_SIZE.1));
        effect.set_blur_region(Some(region.wl_region()));
        window.commit();
        self.roundtrip();
    }

    /// Has the client speak `version` of the color protocol from here on, as an
    /// older program would.
    ///
    /// # Panics
    ///
    /// Panics if vaht does not offer it, or the connection to vaht fails.
    pub fn speak_color_version(&mut self, version: u32) {
        let handle = self.queue.handle();
        self.state.transfer_functions = None;
        self.color_manager = self
            .globals
            .bind(&handle, version..=version, state::ColorEvents)
            .expect("vaht offers that version of wp_color_manager_v1");
    }

    /// Has the client describe pixels as Windows' BT.2100 does.
    ///
    /// It waits for vaht's answer: whether it made the description.
    ///
    /// # Panics
    ///
    /// Panics if the connection to vaht fails.
    pub fn describe_as_windows_bt2100(&mut self) -> bool {
        let handle = self.queue.handle();
        self.state.description_outcome = None;
        let _description = self
            .color_manager
            .create_windows_bt2100(&handle, state::ColorEvents);
        self.dispatch_until(|state| state.description_outcome.is_some());
        self.state.description_outcome == Some(state::DescriptionOutcome::Ready)
    }

    /// Returns the transfer functions vaht says it converts.
    ///
    /// # Panics
    ///
    /// Panics if vaht never says, or the connection to vaht fails.
    pub fn converted_transfer_functions(&mut self) -> Vec<wp_color_manager_v1::TransferFunction> {
        self.dispatch_until(|state| state.transfer_functions.is_some());
        self.state.transfer_functions.clone().unwrap_or_default()
    }

    /// Returns what vaht says the (first) output shows: its transfer
    /// function and named primaries.
    ///
    /// # Panics
    ///
    /// Panics if vaht never says, or the connection to vaht fails.
    pub fn output_colors(
        &mut self,
    ) -> (
        Option<wp_color_manager_v1::TransferFunction>,
        Option<wp_color_manager_v1::Primaries>,
    ) {
        let handle = self.queue.handle();
        let output = self.output();
        let colors = self.color_manager.get_output(&output, &handle, NoEvents);
        let description = colors.get_image_description(&handle, state::ColorEvents);
        self.state.description_info = None;
        let _info = description.get_information(&handle, state::ColorEvents);
        self.dispatch_until(|state| state.description_info.is_some());
        self.state.description_info.take().unwrap_or_default()
    }

    /// Has window `index` say its pixels are HDR10 (BT.2100 PQ), and waits
    /// until vaht has the commit.
    ///
    /// # Panics
    ///
    /// Panics if there is no such window, vaht never makes the
    /// description, or the connection to vaht fails.
    pub fn describe_window_as_hdr10(&mut self, index: usize) {
        let handle = self.queue.handle();
        let creator = self
            .color_manager
            .create_parametric_creator(&handle, NoEvents);
        creator.set_tf_named(wp_color_manager_v1::TransferFunction::St2084Pq);
        creator.set_primaries_named(wp_color_manager_v1::Primaries::Bt2020);
        self.state.description_outcome = None;
        let description = creator.create(&handle, state::ColorEvents);
        self.dispatch_until(|state| state.description_outcome.is_some());
        let window = &self.state.windows[index];
        let colors = self
            .color_manager
            .get_surface(window.wl_surface(), &handle, NoEvents);
        colors.set_image_description(&description, wp_color_manager_v1::RenderIntent::Perceptual);
        window.commit();
        self.roundtrip();
    }

    /// Has the program describe its pixels with the ICC profile `profile`.
    ///
    /// It waits for vaht's answer: whether it made the description.
    ///
    /// # Panics
    ///
    /// Panics if the file cannot be made or the connection to vaht fails.
    pub fn describe_by_icc_profile(&mut self, profile: &[u8]) -> bool {
        use std::io::Write as _;
        use std::os::fd::AsFd as _;
        let handle = self.queue.handle();
        let mut file = tempfile::tempfile().expect("the system's temporary directory takes files");
        file.write_all(profile).expect("the profile is written");
        let length = u32::try_from(profile.len()).expect("a profile of under 4 GiB");
        let creator = self.color_manager.create_icc_creator(&handle, NoEvents);
        creator.set_icc_file(file.as_fd(), 0, length);
        self.state.description_outcome = None;
        let _description = creator.create(&handle, state::ColorEvents);
        self.dispatch_until(|state| state.description_outcome.is_some());
        self.state.description_outcome == Some(state::DescriptionOutcome::Ready)
    }

    /// Has every window name `icon` as its icon (xdg-toplevel-icon), and
    /// waits until vaht has the commits.
    ///
    /// # Panics
    ///
    /// Panics if the connection to vaht fails.
    pub fn name_window_icons(&mut self, icon: &str) {
        let handle = self.queue.handle();
        for window in &self.state.windows {
            let named = self.state.toplevel_icons.create_icon(&handle, NoEvents);
            named.set_name(icon.to_owned());
            self.state
                .toplevel_icons
                .set_icon(window.xdg_toplevel(), Some(&named));
            named.destroy();
            window.commit();
        }
        self.roundtrip();
    }

    /// Has every window draw its own icon (xdg-toplevel-icon), `size` pixels
    /// square and all `color`.
    ///
    /// It waits until vaht has the commits.
    ///
    /// # Panics
    ///
    /// Panics if the connection to vaht fails.
    pub fn draw_window_icons(&mut self, size: u32, color: [u8; 3]) {
        let handle = self.queue.handle();
        for index in 0..self.state.windows.len() {
            let buffer = self.state.icon_buffer(size, color);
            let drawn = self.state.toplevel_icons.create_icon(&handle, NoEvents);
            drawn.add_buffer(&buffer, 1);
            let window = &self.state.windows[index];
            self.state
                .toplevel_icons
                .set_icon(window.xdg_toplevel(), Some(&drawn));
            drawn.destroy();
            window.commit();
        }
        self.roundtrip();
    }

    /// Has every window draw its own icon like [`Self::draw_window_icons`].
    ///
    /// It also gives the icon the empty name Wine's Wayland driver gives its
    /// icons (xdg-toplevel-icon).
    ///
    /// # Panics
    ///
    /// Panics if the connection to vaht fails.
    pub fn draw_window_icons_with_empty_name(&mut self, size: u32, color: [u8; 3]) {
        let handle = self.queue.handle();
        for index in 0..self.state.windows.len() {
            let buffer = self.state.icon_buffer(size, color);
            let drawn = self.state.toplevel_icons.create_icon(&handle, NoEvents);
            drawn.add_buffer(&buffer, 1);
            drawn.set_name(String::new());
            let window = &self.state.windows[index];
            self.state
                .toplevel_icons
                .set_icon(window.xdg_toplevel(), Some(&drawn));
            drawn.destroy();
            window.commit();
        }
        self.roundtrip();
    }

    /// Closes every window and waits until vaht has processed it.
    ///
    /// # Panics
    ///
    /// Panics if the connection to vaht fails.
    pub fn close_windows(&mut self) {
        self.state.windows.clear();
        self.roundtrip();
    }

    /// Waits until vaht has asked this client to close a window `count`
    /// times in all; returns whether it has.
    ///
    /// # Panics
    ///
    /// Panics if the connection to vaht fails.
    pub fn wait_for_close_requests(&mut self, count: usize) -> bool {
        self.dispatch_for(crate::wait::PATIENCE, |state| state.close_requests >= count)
    }

    /// Asks vaht to bring window `index` forward, with `token`: what a
    /// program does when it was started with `XDG_ACTIVATION_TOKEN`.
    ///
    /// # Panics
    ///
    /// Panics if the client has no such window or the connection fails.
    pub fn activate_window(&mut self, index: usize, token: &str) {
        let surface = self.state.windows[index].wl_surface().clone();
        self.activation.activate(token.to_owned(), &surface);
        self.roundtrip();
    }
}
