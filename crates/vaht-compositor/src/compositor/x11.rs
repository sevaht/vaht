//! X11 windows under Xwayland: starting and stopping the server, and following
//! the windows, their requests and their drags.

use std::io;
use std::io::Read as _;
use std::path::PathBuf;

use smithay::backend::input::InputTime;
use smithay::input::pointer::GrabStartData;
use smithay::reexports::wayland_server::protocol::wl_surface::WlSurface;
use smithay::utils::{Logical, Point, Rectangle, SERIAL_COUNTER};
use smithay::xwayland::xwm::WmWindowType;
use smithay::xwayland::{X11Surface, X11Wm};

use super::{Activation, Autostart, Compositor};
use crate::config::FocusStealing;
use crate::event_loop_handles::EventLoopHandles;
use crate::file_watch::FileWatch;
use crate::focus_target::FocusTarget;
use crate::input_emulation::InputEmulation;
use crate::toplevels::Toplevel;
use crate::window_manager::{
    ClientRequest, DesktopView, PlacementKind, ProgramTraits, Window, WindowDrag, WindowId,
    WindowRole,
};
use crate::xwayland::{SettingsTable, XwaylandServer};
use crate::{log_fields, session_environment};

/// Whether a dialog keeps the focus from its parent.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Modality {
    /// It does.
    Modal,
    /// It does not.
    Modeless,
}

/// Returns what `surface`'s program says of the kind of window it is.
fn program_traits(surface: &X11Surface) -> ProgramTraits {
    let role = match surface.window_type() {
        Some(WmWindowType::Splash) => WindowRole::Splash,
        Some(WmWindowType::Notification) => WindowRole::Notification,
        Some(WmWindowType::Utility | WmWindowType::Toolbar) => WindowRole::Utility,
        Some(WmWindowType::Dock) => WindowRole::Dock,
        Some(WmWindowType::Desktop) => WindowRole::Desktop,
        // The other kinds are ordinary windows, menus and drag pictures.
        _ => WindowRole::Normal,
    };
    ProgramTraits {
        role,
        is_unlisted: surface.is_skip_taskbar(),
    }
}

/// Returns what `surface`'s program asks of it by the states it starts with.
fn states_asked_at_map(surface: &X11Surface) -> Vec<ClientRequest> {
    [
        (surface.is_maximized(), ClientRequest::Maximize),
        (surface.is_fullscreen(), ClientRequest::Fullscreen),
        (surface.is_shaded(), ClientRequest::Shade),
        (surface.is_sticky(), ClientRequest::Stick),
        (surface.is_above(), ClientRequest::Above),
        (surface.is_below(), ClientRequest::Below),
        (surface.is_hidden(), ClientRequest::Minimize),
    ]
    .into_iter()
    .filter_map(|(is_asked, request)| is_asked.then_some(request))
    .collect()
}

impl Compositor {
    /// Turns Xwayland off with vaht running.
    ///
    /// The X11 windows go, as do their programs' connections, and programs
    /// started from now on find no `DISPLAY`.
    pub(crate) fn stop_xwayland(&mut self) {
        if self.xwayland.is_none() {
            return;
        }
        tracing::info!("turning Xwayland off");
        for surface in self.toplevels.x11_surfaces() {
            self.forget_x11_window(&surface);
        }
        // Dropping the server ends Xwayland's connection to vaht, and so
        // Xwayland; its window manager stays until the X connection closes.
        if let Some(mut server) = self.xwayland.take() {
            self.xwayland_lifecycle.retired_wm = server.take_wm();
        }
        self.input_emulation = None;
        self.launcher.unset_environment("DISPLAY");
        if self.activation != Activation::Left {
            self.launcher
                .run(session_environment::forget_display_command());
        }
        self.schedule_render();
    }

    /// Starts Xwayland, unless the command line or the settings turn it off.
    pub(crate) fn start_xwayland(&mut self) {
        if !self.xwayland_lifecycle.is_allowed {
            tracing::info!("Xwayland is off (--no-xwayland)");
            return;
        }
        if !self.config.settings.xwayland.enabled {
            tracing::info!("Xwayland is off ([xwayland] enabled)");
            return;
        }
        match InputEmulation::start(&self.loop_handle, &self.ledger) {
            Ok(emulation) => self.input_emulation = Some(emulation),
            Err(error) => tracing::warn!(
                error = log_fields::error_chain(&error),
                "no input emulation for X programs"
            ),
        }
        let socket = self.input_emulation.as_ref().map(InputEmulation::socket);
        match XwaylandServer::start(
            &self.loop_handle,
            &self.display_handle,
            &self.ledger,
            socket,
        ) {
            Ok(server) => self.xwayland = Some(server),
            Err(error) => {
                tracing::warn!(error = log_fields::error_chain(&error), "no X11 programs");
            }
        }
    }

    /// Becomes the window manager of Xwayland, ready on `socket` for
    /// `display_number`, whose Wayland client is `client`.
    ///
    /// Programs started from now on, the autostart programs first, find it in
    /// `DISPLAY`.
    pub(crate) fn xwayland_ready(
        &mut self,
        socket: std::os::unix::net::UnixStream,
        display_number: u32,
        client: smithay::reexports::wayland_server::Client,
    ) {
        let wm = match X11Wm::start_wm(
            self.loop_handle.clone(),
            &self.display_handle,
            socket,
            client,
        ) {
            Ok(wm) => wm,
            Err(error) => {
                tracing::warn!(%error, "could not become Xwayland's window manager");
                self.finish_xwayland_start();
                return;
            }
        };
        if let Some(server) = &mut self.xwayland {
            server.manage(
                wm,
                display_number,
                EventLoopHandles::new(&self.loop_handle, &self.ledger),
            );
            if let Some(name) = server.display_name() {
                self.launcher.set_environment("DISPLAY".to_owned(), name);
            }
        }
        self.tell_x_cursor();
        self.load_x_resources(display_number);
        // Services and programs started from now on find X too.
        self.finish_xwayland_start();
    }

    /// Runs the autostart programs held for Xwayland, if they still wait;
    /// else tells the activation environment what changed.
    pub(crate) fn finish_xwayland_start(&mut self) {
        if self.autostart == Autostart::WaitingForXwayland {
            self.run_autostart();
        } else {
            self.update_activation_environment(false);
        }
    }

    /// Hears that Xwayland stopped before it was ready: the autostart
    /// programs run without it.
    pub(crate) fn xwayland_failed(&mut self) {
        tracing::warn!("Xwayland stopped before it was ready; autostart runs without X");
        self.finish_xwayland_start();
    }

    /// Loads the X resources file the settings name into Xwayland on
    /// `display_number`, before programs started from now on read it, and
    /// tells X programs its `Xft.*` lines over XSETTINGS; then watches it,
    /// so that it is loaded again whenever it changes.
    pub(crate) fn load_x_resources(&mut self, display_number: u32) {
        let read = self.read_x_resources();
        if let Some((path, text)) = &read {
            match XwaylandServer::load_resources(&format!(":{display_number}"), text) {
                Ok(()) => tracing::info!(path = %path.display(), "X resources loaded"),
                Err(error) => tracing::warn!(
                    error = log_fields::error_chain(&error),
                    path = %path.display(),
                    "X resources not loaded"
                ),
            }
        }
        let text = read.map(|(_, text)| text).unwrap_or_default();
        if let Some(server) = &mut self.xwayland {
            server.set_resource_settings(SettingsTable::from_resources(&String::from_utf8_lossy(
                &text,
            )));
        }
        self.publish_x_settings();
        self.watch_x_resources();
    }

    /// Watches the X resources file the settings name, unless it is watched
    /// already; watches none when they name none.
    ///
    /// A file whose directory cannot be watched is logged, and is loaded
    /// when Xwayland starts or the session is returned to.
    fn watch_x_resources(&mut self) {
        let path = self
            .config
            .settings
            .xwayland
            .resources_path(self.config_state.source.directory());
        let Some(server) = &self.xwayland else {
            return;
        };
        if server.watched_resources() == path.as_deref() {
            return;
        }
        let watch = path.and_then(|path| {
            match FileWatch::start(
                &self.loop_handle,
                &self.ledger,
                &path,
                "X resources",
                Self::reload_x_resources,
            ) {
                Ok(watch) => Some(watch),
                Err(error) => {
                    tracing::warn!(
                        error = log_fields::error_chain(&error),
                        path = %path.display(),
                        "X resources are not loaded again when edited"
                    );
                    None
                }
            }
        });
        if let Some(server) = &mut self.xwayland {
            server.set_resources_watch(watch);
        }
    }

    /// Loads the X resources file again, as it changed.
    fn reload_x_resources(&mut self) {
        if let Some(number) = self
            .xwayland
            .as_ref()
            .and_then(XwaylandServer::display_number)
        {
            tracing::debug!("the X resources file changed");
            self.load_x_resources(number);
        }
    }

    /// Returns the X resources file the settings name and its text; none if
    /// there is none or it cannot be read.
    fn read_x_resources(&self) -> Option<(PathBuf, Vec<u8>)> {
        /// The largest resources file loaded, as fluxland had it.
        const MAX_BYTES: u64 = 1024 * 1024;
        let path = self
            .config
            .settings
            .xwayland
            .resources_path(self.config_state.source.directory())?;
        let resources = std::fs::File::open(&path).and_then(|file| {
            let mut text = Vec::new();
            file.take(MAX_BYTES).read_to_end(&mut text).map(|_| text)
        });
        // A home with no `.Xresources` is the usual case, and no fault.
        if let Err(error) = &resources
            && error.kind() == io::ErrorKind::NotFound
            && self.config.settings.xwayland.resources.is_default()
        {
            tracing::debug!(path = %path.display(), "no X resources file");
            return None;
        }
        match resources {
            Ok(text) => Some((path, text)),
            Err(error) => {
                tracing::warn!(%error, path = %path.display(), "X resources not loaded");
                None
            }
        }
    }

    /// Tells X programs, over XSETTINGS, the desktop's settings, the
    /// `Xft.*` lines of the X resources file over them, and the cursor,
    /// once Xwayland runs.
    ///
    /// The desktop's are what GTK programs on Wayland follow. GTK takes a
    /// setting from the lines themselves only where XSETTINGS leaves it out,
    /// so for the lines to override the desktop's they are told here too.
    pub(crate) fn publish_x_settings(&mut self) {
        let size = i32::try_from(self.cursor.theme_size()).unwrap_or(i32::MAX);
        let cursor_theme = self.cursor.theme_name().to_owned();
        let Some(server) = &mut self.xwayland else {
            return;
        };
        // The X resources file is X programs' own: its lines override the
        // desktop's settings, which GTK programs on Wayland follow alone.
        let settings = self
            .desktop
            .x_settings()
            .overridden_by(server.resource_settings().clone())
            .with_text("Gtk/CursorThemeName", &cursor_theme)
            .with_integer("Gtk/CursorThemeSize", size);
        let Some(wm) = server.wm_mut() else {
            return;
        };
        if let Err(error) = wm.set_xsettings(settings.into_values()) {
            tracing::warn!(
                error = log_fields::error_chain(&error),
                "X programs are not told their settings"
            );
        }
        server.send_queued();
    }

    /// Shows the cursor theme's arrow where X programs set no pointer, once
    /// Xwayland runs.
    pub(crate) fn tell_x_cursor(&mut self) {
        let frame = self.cursor.default_frame();
        let Some(server) = &mut self.xwayland else {
            return;
        };
        let Some(wm) = server.wm_mut() else {
            return;
        };
        let narrow = |value: u32| u16::try_from(value).unwrap_or(u16::MAX);
        if let Err(error) = wm.set_cursor(
            &frame.pixels,
            (narrow(frame.size.0), narrow(frame.size.1)).into(),
            (narrow(frame.hotspot.0), narrow(frame.hotspot.1)).into(),
        ) {
            tracing::debug!(%error, "X programs keep Xwayland's own pointer");
        }
        server.send_queued();
    }

    /// Starts managing the X11 window `surface`, which asked to be mapped.
    pub(crate) fn add_x11_window(&mut self, surface: X11Surface) {
        // Read first: placing the window tells it its states, over these.
        let asked = states_asked_at_map(&surface);
        let window = self
            .window_manager
            .add_window(&self.config.settings, &self.ledger);
        let traits = program_traits(&surface);
        self.toplevels
            .insert(window, Toplevel::from_x11(surface), &self.ledger);
        self.window_manager.set_program_traits(window, traits);
        // An X11 window's size and class are known already: it is placed
        // now, as an xdg-shell window is at its first commit.
        self.commit_toplevel(window);
        // It is told so before what it asked is, which goes over it.
        self.settle();
        for request in asked {
            self.window_manager.honor(window, request);
        }
        self.settle();
        self.schedule_render();
    }

    /// Stops showing the X11 window `surface`, unmapped or gone.
    pub(crate) fn forget_x11_window(&mut self, surface: &X11Surface) {
        if self
            .xwayland
            .as_mut()
            .is_some_and(|server| server.forget_unmanaged(surface))
        {
            self.schedule_render();
            return;
        }
        if let Some(server) = &mut self.xwayland {
            server.untrack_shape(surface);
            server.untrack_icon(surface);
        }
        if let Some(window) = self.toplevels.remove_x11(surface) {
            self.window_manager.remove_window(window);
            self.restart_stale_dialogs();
            self.settle();
            self.schedule_render();
        }
    }

    /// Reads the X11 windows' icons that changed, and shows them.
    pub(crate) fn xwayland_icons_changed(&mut self) {
        let Some(server) = &mut self.xwayland else {
            return;
        };
        let changed = server.follow_icons();
        let toplevels = &self.toplevels;
        let windows: Vec<WindowId> = self
            .window_manager
            .windows_top_down()
            .map(Window::id)
            .filter(|&window| {
                toplevels
                    .get(window)
                    .and_then(Toplevel::x11)
                    .is_some_and(|surface| changed.contains(&surface.window_id()))
            })
            .collect();
        for window in windows {
            self.commit_toplevel(window);
        }
        self.schedule_render();
    }

    /// Reads the X11 windows' shapes that changed, and draws again if any
    /// did.
    pub(crate) fn xwayland_shapes_changed(&mut self) {
        let toplevels = &self.toplevels;
        let windows: Vec<X11Surface> = self
            .window_manager
            .windows_top_down()
            .filter_map(|window| toplevels.get(window.id())?.x11().cloned())
            .collect();
        let Some(server) = &mut self.xwayland else {
            return;
        };
        let unmanaged: Vec<X11Surface> = server.unmanaged().cloned().collect();
        let size_of = |id: u32| {
            windows
                .iter()
                .chain(&unmanaged)
                .find(|window| window.window_id() == id)
                .map(|window| window.last_configure().size)
        };
        if server.follow_shapes(size_of) {
            self.schedule_render();
        }
    }

    /// Marks the X11 window `surface` as wanting attention, or not, as its urgency
    /// hint says.
    pub(crate) fn follow_urgency_hint(&mut self, surface: &X11Surface) {
        let is_urgent = surface.hints().is_some_and(|hints| hints.urgent);
        let Some(window) = self.toplevels.window_of_x11(surface) else {
            return;
        };
        let Some(toplevel) = self.toplevels.get_mut(window) else {
            return;
        };
        // Only a change counts, so clearing a hint never set takes off no
        // mark made some other way.
        if toplevel.take_urgency(is_urgent) {
            let request = if is_urgent {
                ClientRequest::DemandAttention
            } else {
                ClientRequest::UndemandAttention
            };
            self.window_manager.honor(window, request);
            self.settle();
        }
    }

    /// Follows the X11 window `surface`'s title, class or decorations hint
    /// changing.
    pub(crate) fn x11_properties_changed(&mut self, surface: &X11Surface) {
        if let Some(window) = self.toplevels.window_of_x11(surface) {
            self.commit_toplevel(window);
        }
    }

    /// Answers the X11 window `surface` asking to cover `asked`.
    ///
    /// A window vaht does not manage yet goes where it asks; a managed
    /// floating one takes the size it asks where it is; any other keeps its
    /// place.
    pub(crate) fn answer_x11_configure(
        &mut self,
        surface: &X11Surface,
        asked: Rectangle<i32, Logical>,
    ) {
        let Some(window) = self.toplevels.window_of_x11(surface) else {
            if let Err(error) = surface.configure(asked) {
                tracing::debug!(%error, "an X11 window could not be configured");
            }
            return;
        };
        let Some(managed) = self.window_manager.window(window) else {
            return;
        };
        let area = if managed.placement().kind() == PlacementKind::Floating {
            Rectangle::new(managed.content_area().loc, asked.size)
        } else {
            managed.content_area()
        };
        tracing::debug!(
            x_window = surface.window_id(),
            ?asked,
            answer = ?area,
            "an X11 window asks to be moved or resized"
        );
        // X expects an answer, even one that changes nothing.
        if let Some(toplevel) = self.toplevels.get_mut(window) {
            toplevel.answer(area);
        }
    }

    /// Notes that the X server has the X11 window `surface`'s content at `origin`.
    ///
    /// If the pointer is on it, the window is told where the pointer is again,
    /// now that the X server agrees where the window is.
    pub(crate) fn x11_position_confirmed(
        &mut self,
        surface: &X11Surface,
        origin: Point<i32, Logical>,
    ) {
        let Some(window) = self.toplevels.window_of_x11(surface) else {
            return;
        };
        let Some(toplevel) = self.toplevels.get_mut(window) else {
            return;
        };
        toplevel.confirm_position(origin);
        let own = toplevel.wl_surface();
        let pointer = self
            .seat
            .get_pointer()
            .expect("the seat gets a pointer at startup");
        let is_pointed_at = own.is_some_and(|own| {
            pointer.current_focus().as_ref() == Some(&own)
                || pointer
                    .grab_start_data()
                    .and_then(|start| start.focus)
                    .is_some_and(|(focus, _)| focus == own)
        });
        if is_pointed_at {
            self.move_pointer_to(self.pointer_location(), InputTime::now());
        }
    }

    /// Returns where the pointer goes during a drag of `window` that began at `start`.
    ///
    /// For an X11 window dragged from its own surface (it asked to move), it
    /// is its surface, relative to where the X server has it; none for any
    /// other drag.
    pub(crate) fn x11_drag_focus(
        &self,
        window: WindowId,
        start: &GrabStartData<Self>,
    ) -> Option<(WlSurface, Point<f64, Logical>)> {
        let toplevel = self.toplevels.get(window)?;
        toplevel.x11()?;
        let surface = toplevel.wl_surface()?;
        let (pressed, _) = start.focus.as_ref()?;
        if *pressed != surface {
            return None;
        }
        let placed = self.window_manager.window(window)?.surface_origin();
        Some((surface, toplevel.pointer_origin(placed).to_f64()))
    }

    /// Passes the X11 window `surface`'s `request` on to the window manager.
    pub(crate) fn honor_x11_request(&mut self, surface: &X11Surface, request: ClientRequest) {
        if let Some(window) = self.toplevels.window_of_x11(surface) {
            self.window_manager.honor(window, request);
            self.settle();
        }
    }

    /// Makes the X11 window `surface` modal, or not, as its program asks.
    pub(crate) fn set_x11_modal(&mut self, surface: &X11Surface, modality: Modality) {
        if let Err(error) = surface.set_modal(modality == Modality::Modal) {
            tracing::debug!(%error, "an X11 window could not be told it is modal");
            return;
        }
        if let Some(root) = surface.wl_surface() {
            self.follow_family(&root);
        }
    }

    /// Shows the desktop, or its windows again, as an X program asks.
    pub(crate) fn set_x11_desktop_view(&mut self, view: DesktopView) {
        self.window_manager.set_desktop_view(view);
        self.settle();
    }

    /// Tells X programs which output is the primary one, where games go fullscreen.
    pub(crate) fn tell_x11_primary_output(&mut self) {
        if let Some(server) = &mut self.xwayland {
            server.tell_primary_output(self.outputs.primary());
        }
    }

    /// Tells X programs whether the desktop is showing, however it came to.
    pub(crate) fn tell_x11_desktop_view(&mut self) {
        let is_shown = self.window_manager.desktop_view() == DesktopView::Desktop;
        if let Some(wm) = self.xwayland.as_mut().and_then(XwaylandServer::wm_mut)
            && let Err(error) = wm.set_showing_desktop(is_shown)
        {
            tracing::debug!(%error, "X programs could not be told of the desktop");
        }
    }

    /// Starts `drag` on the X11 window `surface`, as its program asks.
    ///
    /// The program's own title bar is dragged while a button pressed on it is
    /// held.
    pub(crate) fn start_x11_drag(&mut self, surface: &X11Surface, drag: WindowDrag) {
        let x_window = surface.window_id();
        tracing::debug!(x_window, ?drag, "an X11 window asks to be dragged");
        let Some(window) = self.toplevels.window_of_x11(surface) else {
            tracing::debug!(x_window, "not dragged: vaht does not manage it");
            return;
        };
        let Some(pointer) = self.seat.get_pointer() else {
            return;
        };
        let Some(start) = pointer.grab_start_data() else {
            tracing::debug!(x_window, "not dragged: no button is held");
            return;
        };
        let is_on_window = start.focus.as_ref().is_some_and(|(focus, _)| {
            self.toplevels
                .get(window)
                .is_some_and(|toplevel| toplevel.has_surface(focus))
        });
        if is_on_window {
            self.start_window_grab(window, drag, start, SERIAL_COUNTER.next_serial());
        } else {
            tracing::debug!(
                x_window,
                "not dragged: the button held was pressed elsewhere"
            );
        }
    }

    /// Brings the X11 window `surface` forward, as its program asks, if its
    /// focus-stealing rule allows.
    ///
    /// An X program moving between its own windows (the one active is an X11
    /// window) is asked for.
    pub(crate) fn activate_x11_window(
        &mut self,
        surface: &X11Surface,
        currently_active: Option<&X11Surface>,
    ) {
        let Some(window) = self.toplevels.window_of_x11(surface) else {
            return;
        };
        let is_asked_for =
            currently_active.is_some() && matches!(self.keyboard_focus, Some(FocusTarget::X11(_)));
        let policy = self
            .window_manager
            .window(window)
            .map_or(FocusStealing::Default, Window::focus_stealing);
        if policy.honors(is_asked_for) {
            self.window_manager.activate(window);
        } else {
            self.window_manager
                .honor(window, ClientRequest::DemandAttention);
        }
        self.settle();
    }

    /// Tells Xwayland how the X11 windows are stacked, topmost first.
    pub(crate) fn restack_x11_windows(&mut self) {
        if self.xwayland.is_none() {
            return;
        }
        let order: Vec<X11Surface> = self
            .window_manager
            .windows_top_down()
            .filter_map(|window| self.toplevels.get(window.id())?.x11().cloned())
            .collect();
        if let Some(xwayland) = &mut self.xwayland {
            xwayland.restack(&order);
        }
    }

    /// Returns the focus an X program's keyboard grab of its window's `surface`
    /// holds the keyboard on.
    ///
    /// It is the window, if it has the keyboard now; a window in the
    /// background cannot take it.
    pub(crate) fn x11_keyboard_grab_target(&self, surface: &WlSurface) -> Option<FocusTarget> {
        self.keyboard_focus
            .clone()
            .filter(|focus| matches!(focus, FocusTarget::X11(_)))
            .filter(|focus| focus.surface().as_ref() == Some(surface))
    }
}
