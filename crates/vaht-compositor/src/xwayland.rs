//! X11 programs, through Xwayland.
//!
//! vaht starts Xwayland once at start ([`XwaylandServer::start`]) and
//! becomes its window manager when it is ready: programs started from then
//! on find it in `DISPLAY`. A managed X11 window is a window like any other
//! (its [`crate::toplevels::Toplevel`] hides the protocol); an
//! override-redirect window (an X program's menu, tooltip or drop-down)
//! manages itself, and shows over the windows where it says
//! ([`XwaylandServer::unmanaged`]). The clipboard and primary selection
//! pass both ways between X and Wayland programs.

mod icon;
mod shape;
mod xsettings;

use std::io;
use std::os::fd::{AsFd as _, OwnedFd};
use std::path::Path;
use std::process::Stdio;

use smithay::output::Output;
use smithay::reexports::calloop::generic::Generic;
use smithay::reexports::calloop::{Interest, LoopHandle, Mode, PostAction};
use smithay::reexports::wayland_server::DisplayHandle;
use smithay::reexports::wayland_server::protocol::wl_surface::WlSurface;
use smithay::utils::{Logical, Rectangle};
use smithay::wayland::selection::SelectionTarget;
use smithay::wayland::selection::data_device::{
    clear_data_device_selection, current_data_device_selection_userdata,
    request_data_device_client_selection, set_data_device_selection,
};
use smithay::wayland::selection::primary_selection::{
    clear_primary_selection, current_primary_selection_userdata, request_primary_client_selection,
    set_primary_selection,
};
use smithay::wayland::xwayland_keyboard_grab::XWaylandKeyboardGrabHandler;
use smithay::wayland::xwayland_shell::{XWaylandShellHandler, XWaylandShellState};
use smithay::xwayland::xwm::{Reorder, ResizeEdge, WmWindowProperty, XwmId};
use smithay::xwayland::{X11Surface, X11Wm, XWayland, XWaylandEvent, XwmHandler};
use x11rb::connection::Connection as _;
use x11rb::protocol::xproto::{AtomEnum, ConnectionExt as _, PropMode};
use x11rb::rust_connection::RustConnection;
use x11rb::wrapper::ConnectionExt as _;

use self::icon::IconTracker;
use self::shape::ShapeTracker;
pub(crate) use self::shape::WindowShape;
#[cfg(test)]
pub(crate) use self::xsettings::SettingValue;
pub(crate) use self::xsettings::SettingsTable;
use crate::Compositor;
use crate::compositor::Modality;
use crate::event_loop_handles::EventLoopHandles;
use crate::event_source::EventSource;
use crate::file_watch::FileWatch;
use crate::focus_target::FocusTarget;
use crate::log_fields;
use crate::resources::ResourceLedger;
use crate::signals::ProcessSignals;
use crate::window_manager::DesktopView;
use crate::window_manager::{ClientRequest, HorizontalEdge, ResizeEdges, VerticalEdge, WindowDrag};

/// Whether Xwayland may run, and what one turned off leaves behind.
#[derive(Debug)]
pub(crate) struct XwaylandLifecycle {
    /// Whether Xwayland may run at all: not with `--no-xwayland`.
    pub(crate) is_allowed: bool,
    /// The window manager of an Xwayland just turned off.
    ///
    /// It is kept until its connection reports closed: Smithay sends it events
    /// still queued.
    pub(crate) retired_wm: Option<X11Wm>,
}

impl XwaylandLifecycle {
    /// Returns the lifecycle of an Xwayland that `is_allowed` or not,
    /// which has not run.
    pub(crate) const fn new(is_allowed: bool) -> Self {
        Self {
            is_allowed,
            retired_wm: None,
        }
    }
}

/// Why Xwayland, or a connection to it, did not work.
#[derive(Debug, thiserror::Error)]
pub(crate) enum XwaylandError {
    /// The server could not be started: it is not installed.
    #[error("Xwayland did not start")]
    Spawn(#[source] io::Error),
    /// The server's events could not be registered with the event loop.
    #[error("the events cannot be registered")]
    Register(#[source] calloop::Error),
    /// The display could not be reached.
    #[error("cannot reach {display}")]
    Connect {
        /// The display, such as `:1`.
        display: String,
        /// Why not.
        #[source]
        source: x11rb::errors::ConnectError,
    },
    /// The server did not take a request.
    #[error("the server did not take a request")]
    Request(#[source] x11rb::errors::ConnectionError),
    /// The server's answer was an error, or did not come.
    #[error("the server's answer was an error")]
    Reply(#[source] x11rb::errors::ReplyError),
    /// The display has no Shape extension.
    #[error("the display has no Shape extension")]
    NoShape(#[source] x11rb::errors::ReplyError),
    /// The connection's socket could not be watched.
    #[error("the connection cannot be watched")]
    Watch(#[source] io::Error),
}
/// Xwayland, and vaht as its window manager.
#[derive(Debug)]
pub(crate) struct XwaylandServer {
    /// The window manager's connection, once Xwayland is ready.
    wm: Option<X11Wm>,
    /// The output X programs were last told is the primary one.
    primary_told: Option<String>,
    /// The X display Xwayland serves (`:0`…), once it is ready.
    display_number: Option<u32>,
    /// The override-redirect windows mapped, bottom first.
    unmanaged: Vec<X11Surface>,
    /// The managed windows' stacking the X server was last told, topmost
    /// first (by X window id).
    stacking: Vec<u32>,
    /// Every window's shape, once Xwayland is ready.
    shapes: Option<ShapeTracker>,
    /// Every managed window's icon, once Xwayland is ready.
    icons: Option<IconTracker>,
    /// What the X resources file last loaded tells X programs: its `Xft.*`
    /// lines.
    resource_settings: SettingsTable,
    /// The watch of the X resources file, while one is watched.
    resources_watch: Option<FileWatch<Compositor>>,
    /// Xwayland's readiness, registered while the server lives.
    _source: EventSource<Compositor>,
}

impl XwaylandServer {
    /// Opens a connection of vaht's own to Xwayland on `display` (such as
    /// `:1`), apart from the window manager's, and has `changed` called on
    /// vaht whenever the server sends it something.
    ///
    /// # Errors
    ///
    /// Returns why not: the display cannot be reached, or its socket cannot
    /// be watched.
    fn connect_watched(
        display: &str,
        handle: &LoopHandle<'static, Compositor>,
        ledger: &ResourceLedger,
        changed: fn(&mut Compositor),
    ) -> Result<(RustConnection, EventSource<Compositor>), XwaylandError> {
        let (connection, _) =
            x11rb::connect(Some(display)).map_err(|source| XwaylandError::Connect {
                display: display.to_owned(),
                source,
            })?;
        let readable: OwnedFd = connection
            .stream()
            .as_fd()
            .try_clone_to_owned()
            .map_err(XwaylandError::Watch)?;
        let source = EventSource::insert(
            handle,
            ledger,
            Generic::new(readable, Interest::READ, Mode::Level),
            move |_, _, compositor| {
                changed(compositor);
                Ok(PostAction::Continue)
            },
        )
        .map_err(|error| XwaylandError::Register(error.error))?;
        Ok((connection, source))
    }

    /// Starts Xwayland for `display`; it is ready a moment later, which
    /// [`Compositor::xwayland_ready`] hears.
    ///
    /// # Errors
    ///
    /// Returns why Xwayland could not be started (it is not installed).
    pub(crate) fn start(
        handle: &LoopHandle<'static, Compositor>,
        display: &DisplayHandle,
        ledger: &ResourceLedger,
        input_emulation: Option<&Path>,
    ) -> Result<Self, XwaylandError> {
        // XTest input goes to vaht's EIS socket, if it serves one.
        let environment = input_emulation.map(|socket| {
            (
                "LIBEI_SOCKET".to_owned(),
                socket.to_string_lossy().into_owned(),
            )
        });
        // Smithay starts Xwayland with `std::process::Command`, which passes
        // on the signals vaht blocks (upstream.md, 15).
        let (xwayland, client) = ProcessSignals::unblocked_during(|| {
            XWayland::spawn(
                display,
                None,
                environment,
                std::iter::empty::<String>(),
                true,
                Stdio::null(),
                Stdio::null(),
                |_| (),
            )
        })
        .map_err(XwaylandError::Spawn)?;
        let source =
            EventSource::insert(
                handle,
                ledger,
                xwayland,
                move |event, (), compositor| match event {
                    XWaylandEvent::Ready {
                        x11_socket,
                        display_number,
                    } => compositor.xwayland_ready(x11_socket, display_number, client.clone()),
                    XWaylandEvent::Error => compositor.xwayland_failed(),
                },
            )
            .map_err(|error| XwaylandError::Register(error.error))?;
        Ok(Self {
            wm: None,
            primary_told: None,
            display_number: None,
            unmanaged: Vec::new(),
            stacking: Vec::new(),
            shapes: None,
            icons: None,
            resource_settings: SettingsTable::default(),
            resources_watch: None,
            _source: source,
        })
    }

    /// Becomes the window manager of the ready server on `display_number`.
    ///
    /// It follows its windows' shapes and icons over connections of vaht's
    /// own.
    pub(crate) fn manage(
        &mut self,
        wm: X11Wm,
        display_number: u32,
        EventLoopHandles { handle, ledger }: EventLoopHandles<'_>,
    ) {
        self.wm = Some(wm);
        self.display_number = Some(display_number);
        let display = format!(":{display_number}");
        self.shapes = ShapeTracker::connect(&display, handle, ledger)
            .inspect_err(|error| {
                tracing::warn!(
                    error = log_fields::error_chain(error),
                    "X11 windows' shapes are not followed; shaped windows show whole"
                );
            })
            .ok();
        self.icons = IconTracker::connect(&display, handle, ledger)
            .inspect_err(|error| {
                tracing::warn!(
                    error = log_fields::error_chain(error),
                    "X11 windows' icons are not read"
                );
            })
            .ok();
        tracing::info!(display = display_number, "Xwayland is ready");
    }

    /// Tells the X server how the managed windows are stacked, `top_down`,
    /// if that is not what it was last told.
    ///
    /// The X server hands the pointer to the X window it finds under it
    /// by its own stacking, whichever surface vaht stacked on top, so a
    /// window vaht raised would not get a click over one that was mapped
    /// later.
    pub(crate) fn restack(&mut self, top_down: &[X11Surface]) {
        let order: Vec<u32> = top_down.iter().map(X11Surface::window_id).collect();
        if order == self.stacking {
            return;
        }
        let Some(wm) = &mut self.wm else {
            return;
        };
        match wm.update_stacking_order_downwards(top_down.iter()) {
            Ok(()) => self.stacking = order,
            Err(error) => {
                tracing::debug!(%error, "X windows' stacking could not be sent");
            }
        }
    }

    /// Stops following the shape of `window`, unmapped or gone.
    pub(crate) fn untrack_shape(&mut self, window: &X11Surface) {
        if let Some(shapes) = &mut self.shapes {
            shapes.untrack(window.window_id());
        }
    }

    /// Starts following the icon of `window`, a managed window just mapped.
    fn track_icon(&mut self, window: &X11Surface) {
        if let Some(icons) = &mut self.icons {
            icons.track(window.window_id());
        }
    }

    /// Stops following the icon of `window`, unmapped or gone.
    pub(crate) fn untrack_icon(&mut self, window: &X11Surface) {
        if let Some(icons) = &mut self.icons {
            icons.untrack(window.window_id());
        }
    }

    /// Returns the icon `window` set (`_NET_WM_ICON`), if it set one.
    pub(crate) fn icon_of(&self, window: &X11Surface) -> Option<&vaht_ui::Icon> {
        self.icons.as_ref()?.icon_of(window.window_id())
    }

    /// Reads the icons that changed; returns the ids of the X windows whose
    /// icon did.
    pub(crate) fn follow_icons(&mut self) -> Vec<u32> {
        self.icons
            .as_mut()
            .map_or_else(Vec::new, IconTracker::follow_changes)
    }

    /// Loads the X resources `resources` (an `.Xresources` file's text) into
    /// the server on `display`.
    ///
    /// The root window's `RESOURCE_MANAGER`, which X programs read their
    /// settings from, as xrdb sets it.
    ///
    /// # Errors
    ///
    /// Returns why not: the server cannot be reached or refused.
    pub(crate) fn load_resources(display: &str, resources: &[u8]) -> Result<(), XwaylandError> {
        let (connection, screen) =
            x11rb::connect(Some(display)).map_err(|source| XwaylandError::Connect {
                display: display.to_owned(),
                source,
            })?;
        let root = connection.setup().roots[screen].root;
        connection
            .change_property8(
                PropMode::REPLACE,
                root,
                AtomEnum::RESOURCE_MANAGER,
                AtomEnum::STRING,
                resources,
            )
            .map_err(XwaylandError::Request)?;
        // A round trip: the property is set before the connection closes.
        connection
            .get_input_focus()
            .map_err(XwaylandError::Request)?
            .reply()
            .map_err(XwaylandError::Reply)?;
        Ok(())
    }

    /// Starts following the shape of `window`, just mapped.
    fn track_shape(&mut self, window: &X11Surface) {
        if let Some(shapes) = &mut self.shapes {
            shapes.track(window.window_id(), window.last_configure().size);
        }
    }

    /// Tells X programs that a Wayland client now holds `selection`, offering
    /// `mime_types`, or that it was cleared.
    ///
    /// X programs then paste it; none means it was cleared.
    pub(crate) fn offer_selection(
        &mut self,
        selection: SelectionTarget,
        mime_types: Option<Vec<String>>,
    ) {
        let Some(wm) = &mut self.wm else {
            return;
        };
        // Smithay queues the change of owner without sending it, so an X
        // program pasting before the window manager next writes would find
        // no owner. A stacking update of no windows writes nothing more and
        // sends what is queued.
        let offered = wm
            .new_selection(selection, mime_types)
            .map_err(|error| error.to_string());
        let sent = offered.and_then(|()| {
            wm.update_stacking_order_upwards(std::iter::empty::<&X11Surface>())
                .map_err(|error| error.to_string())
        });
        if let Err(error) = sent {
            tracing::debug!(
                error,
                ?selection,
                "X programs could not be offered the selection"
            );
        }
    }

    /// Asks the X program holding `selection` to write it as `mime_type`
    /// to `fd`, which a Wayland client reads.
    pub(crate) fn give_selection(
        &mut self,
        selection: SelectionTarget,
        mime_type: String,
        fd: OwnedFd,
    ) {
        if let Some(wm) = &mut self.wm
            && let Err(error) = wm.send_selection(selection, mime_type, fd)
        {
            tracing::debug!(%error, ?selection, "an X program's selection could not be read");
        }
    }

    /// Returns the shape of `window`, if it is shaped.
    pub(crate) fn shape_of(&self, window: &X11Surface) -> Option<&WindowShape> {
        self.shapes.as_ref()?.shape_of(window.window_id())
    }

    /// Reads the shapes that changed; returns whether any did. `size_of`
    /// gives an X window's size by its id.
    pub(crate) fn follow_shapes(
        &mut self,
        size_of: impl Fn(u32) -> Option<smithay::utils::Size<i32, Logical>>,
    ) -> bool {
        self.shapes
            .as_mut()
            .is_some_and(|shapes| shapes.follow_changes(size_of))
    }

    /// Returns the number of the X display programs connect to, once
    /// Xwayland is ready.
    pub(crate) const fn display_number(&self) -> Option<u32> {
        self.display_number
    }

    /// Returns the X window manager to change, once it runs.
    pub(crate) fn wm_mut(&mut self) -> Option<&mut X11Wm> {
        self.wm.as_mut()
    }

    /// Sends the X server, at once, what the window manager was asked.
    ///
    /// `X11Wm::set_xsettings` and `X11Wm::set_cursor` leave their requests
    /// queued until something else sends them, which may be long
    /// (upstream.md issue 24). Restacking nothing grabs and lets go of the
    /// server, and sends the queue.
    pub(crate) fn send_queued(&mut self) {
        let Some(wm) = &mut self.wm else {
            return;
        };
        if let Err(error) = wm.update_stacking_order_upwards(std::iter::empty::<&X11Surface>()) {
            tracing::debug!(%error, "the X server is not sent what was asked of it yet");
        }
    }

    /// Returns what the X resources file last loaded tells X programs.
    pub(crate) const fn resource_settings(&self) -> &SettingsTable {
        &self.resource_settings
    }

    /// Notes what the X resources file just loaded tells X programs.
    pub(crate) fn set_resource_settings(&mut self, settings: SettingsTable) {
        self.resource_settings = settings;
    }

    /// Returns the X resources file watched, if one is.
    pub(crate) fn watched_resources(&self) -> Option<&Path> {
        self.resources_watch.as_ref().map(FileWatch::path)
    }

    /// Watches the X resources file by `watch` in place of the one watched
    /// until now, or none.
    pub(crate) fn set_resources_watch(&mut self, watch: Option<FileWatch<Compositor>>) {
        self.resources_watch = watch;
    }

    /// Tells X programs, once, that `output` is the primary one.
    pub(crate) fn tell_primary_output(&mut self, output: &Output) {
        let name = output.name();
        if self.primary_told.as_ref() == Some(&name) {
            return;
        }
        let Some(wm) = &mut self.wm else {
            return;
        };
        match wm.set_randr_primary_output(Some(output)) {
            Ok(()) => self.primary_told = Some(name),
            // Xwayland may not know the output yet: a later pass says it.
            Err(error) => tracing::debug!(%error, "X programs not told the primary output"),
        }
    }

    /// Takes the window manager out of the server, which is about to go.
    pub(crate) fn take_wm(&mut self) -> Option<X11Wm> {
        self.wm.take()
    }

    /// Returns the X display programs connect to, such as `:0`, once
    /// Xwayland is ready.
    pub(crate) fn display_name(&self) -> Option<String> {
        self.display_number.map(|number| format!(":{number}"))
    }

    /// Returns the override-redirect windows shown, topmost first.
    pub(crate) fn unmanaged(&self) -> impl Iterator<Item = &X11Surface> {
        self.unmanaged.iter().rev()
    }

    /// Shows the override-redirect window `window` on top.
    fn show_unmanaged(&mut self, window: X11Surface) {
        self.track_shape(&window);
        self.unmanaged.retain(|known| *known != window);
        self.unmanaged.push(window);
    }

    /// Forgets the override-redirect window `window`; returns whether it
    /// was one.
    pub(crate) fn forget_unmanaged(&mut self, window: &X11Surface) -> bool {
        if self.unmanaged.contains(window) {
            tracing::debug!(x_window = window.window_id(), "an X11 menu unmapped");
        }
        self.untrack_shape(window);
        let count = self.unmanaged.len();
        self.unmanaged.retain(|known| known != window);
        self.unmanaged.len() != count
    }
}

impl XWaylandShellHandler for Compositor {
    fn xwayland_shell_state(&mut self) -> &mut XWaylandShellState {
        &mut self.protocols.xwayland_shell
    }
}

/// An X program grabbing the keyboard (`XGrabKeyboard`, as games and virtual
/// machines do), which Xwayland passes on.
///
/// Honored for the window with the keyboard, until vaht moves focus. vaht's
/// bindings still see each key first.
impl XWaylandKeyboardGrabHandler for Compositor {
    fn keyboard_focus_for_xsurface(&self, surface: &WlSurface) -> Option<FocusTarget> {
        self.x11_keyboard_grab_target(surface)
    }
}

impl XwmHandler for Compositor {
    fn ping_acked(&mut self, _xwm: XwmId, window: X11Surface, _timestamp: u32) {
        if let Some(window) = self.toplevels.window_of_x11(&window) {
            self.program_answered(window);
        }
    }

    fn xwm_state(&mut self, _xwm: XwmId) -> &mut X11Wm {
        self.xwayland
            .as_mut()
            .and_then(|server| server.wm.as_mut())
            .or(self.xwayland_lifecycle.retired_wm.as_mut())
            .expect("Smithay asks for the window manager only once it runs")
    }

    fn new_window(&mut self, _xwm: XwmId, _window: X11Surface) {}

    fn new_override_redirect_window(&mut self, _xwm: XwmId, _window: X11Surface) {}

    fn map_window_request(&mut self, _xwm: XwmId, window: X11Surface) {
        // Xwayland was turned off: this window goes with it.
        if self.xwayland.is_none() {
            return;
        }
        if let Err(error) = window.set_mapped(true) {
            tracing::warn!(%error, "an X11 window could not be mapped");
            return;
        }
        if let Some(server) = &mut self.xwayland {
            server.track_shape(&window);
            server.track_icon(&window);
        }
        self.add_x11_window(window);
    }

    fn mapped_override_redirect_window(&mut self, _xwm: XwmId, window: X11Surface) {
        tracing::debug!(
            x_window = window.window_id(),
            area = ?window.last_configure(),
            "an X11 menu mapped"
        );
        if let Some(server) = &mut self.xwayland {
            server.show_unmanaged(window);
        }
        self.schedule_render();
    }

    fn unmapped_window(&mut self, _xwm: XwmId, window: X11Surface) {
        self.forget_x11_window(&window);
        if !window.is_override_redirect()
            && let Err(error) = window.set_mapped(false)
        {
            tracing::debug!(%error, "an X11 window could not be unmapped");
        }
    }

    fn destroyed_window(&mut self, _xwm: XwmId, window: X11Surface) {
        self.forget_x11_window(&window);
    }

    #[expect(
        clippy::renamed_function_params,
        reason = "Smithay names the size w and h; vaht spells names out (N1)"
    )]
    fn configure_request(
        &mut self,
        _xwm: XwmId,
        window: X11Surface,
        x: Option<i32>,
        y: Option<i32>,
        width: Option<u32>,
        height: Option<u32>,
        _reorder: Option<Reorder>,
    ) {
        let current = window.last_configure();
        let to_i32 = |value: u32| i32::try_from(value).ok();
        let asked = Rectangle::<i32, Logical>::new(
            (x.unwrap_or(current.loc.x), y.unwrap_or(current.loc.y)).into(),
            (
                width.and_then(to_i32).unwrap_or(current.size.w),
                height.and_then(to_i32).unwrap_or(current.size.h),
            )
                .into(),
        );
        self.answer_x11_configure(&window, asked);
    }

    fn configure_notify(
        &mut self,
        _xwm: XwmId,
        window: X11Surface,
        geometry: Rectangle<i32, Logical>,
        _above: Option<u32>,
    ) {
        if window.is_override_redirect() {
            self.schedule_render();
        } else {
            self.x11_position_confirmed(&window, geometry.loc);
        }
    }

    fn property_notify(&mut self, _xwm: XwmId, window: X11Surface, _property: WmWindowProperty) {
        // A title, class, decorations or urgency hint changed.
        self.x11_properties_changed(&window);
        self.follow_urgency_hint(&window);
    }

    fn demands_attention_request(&mut self, _xwm: XwmId, window: X11Surface) {
        self.honor_x11_request(&window, ClientRequest::DemandAttention);
    }

    fn undemands_attention_request(&mut self, _xwm: XwmId, window: X11Surface) {
        self.honor_x11_request(&window, ClientRequest::UndemandAttention);
    }

    fn maximize_request(&mut self, _xwm: XwmId, window: X11Surface) {
        self.honor_x11_request(&window, ClientRequest::Maximize);
    }

    fn unmaximize_request(&mut self, _xwm: XwmId, window: X11Surface) {
        self.honor_x11_request(&window, ClientRequest::Unmaximize);
    }

    fn fullscreen_request(&mut self, _xwm: XwmId, window: X11Surface) {
        self.honor_x11_request(&window, ClientRequest::Fullscreen);
    }

    fn unfullscreen_request(&mut self, _xwm: XwmId, window: X11Surface) {
        self.honor_x11_request(&window, ClientRequest::Unfullscreen);
    }

    fn minimize_request(&mut self, _xwm: XwmId, window: X11Surface) {
        self.honor_x11_request(&window, ClientRequest::Minimize);
    }

    fn unminimize_request(&mut self, _xwm: XwmId, window: X11Surface) {
        self.honor_x11_request(&window, ClientRequest::Unminimize);
    }

    fn shade_request(&mut self, _xwm: XwmId, window: X11Surface) {
        self.honor_x11_request(&window, ClientRequest::Shade);
    }

    fn unshade_request(&mut self, _xwm: XwmId, window: X11Surface) {
        self.honor_x11_request(&window, ClientRequest::Unshade);
    }

    fn stick_request(&mut self, _xwm: XwmId, window: X11Surface) {
        self.honor_x11_request(&window, ClientRequest::Stick);
    }

    fn unstick_request(&mut self, _xwm: XwmId, window: X11Surface) {
        self.honor_x11_request(&window, ClientRequest::Unstick);
    }

    fn above_request(&mut self, _xwm: XwmId, window: X11Surface) {
        self.honor_x11_request(&window, ClientRequest::Above);
    }

    fn unabove_request(&mut self, _xwm: XwmId, window: X11Surface) {
        self.honor_x11_request(&window, ClientRequest::Unabove);
    }

    fn below_request(&mut self, _xwm: XwmId, window: X11Surface) {
        self.honor_x11_request(&window, ClientRequest::Below);
    }

    fn unbelow_request(&mut self, _xwm: XwmId, window: X11Surface) {
        self.honor_x11_request(&window, ClientRequest::Unbelow);
    }

    fn modal_request(&mut self, _xwm: XwmId, window: X11Surface) {
        self.set_x11_modal(&window, Modality::Modal);
    }

    fn unmodal_request(&mut self, _xwm: XwmId, window: X11Surface) {
        self.set_x11_modal(&window, Modality::Modeless);
    }

    fn show_desktop_request(&mut self, _xwm: XwmId) {
        self.set_x11_desktop_view(DesktopView::Desktop);
    }

    fn unshow_desktop_request(&mut self, _xwm: XwmId) {
        self.set_x11_desktop_view(DesktopView::Windows);
    }

    fn resize_request(
        &mut self,
        _xwm: XwmId,
        window: X11Surface,
        _button: u32,
        resize_edge: ResizeEdge,
    ) {
        let (horizontal, vertical) = match resize_edge {
            ResizeEdge::Top => (HorizontalEdge::None, VerticalEdge::Top),
            ResizeEdge::Bottom => (HorizontalEdge::None, VerticalEdge::Bottom),
            ResizeEdge::Left => (HorizontalEdge::Left, VerticalEdge::None),
            ResizeEdge::Right => (HorizontalEdge::Right, VerticalEdge::None),
            ResizeEdge::TopLeft => (HorizontalEdge::Left, VerticalEdge::Top),
            ResizeEdge::TopRight => (HorizontalEdge::Right, VerticalEdge::Top),
            ResizeEdge::BottomLeft => (HorizontalEdge::Left, VerticalEdge::Bottom),
            ResizeEdge::BottomRight => (HorizontalEdge::Right, VerticalEdge::Bottom),
        };
        let edges = ResizeEdges {
            horizontal,
            vertical,
        };
        self.start_x11_drag(&window, WindowDrag::Resize { edges });
    }

    fn move_request(&mut self, _xwm: XwmId, window: X11Surface, _button: u32) {
        self.start_x11_drag(&window, WindowDrag::Move);
    }

    fn active_window_request(
        &mut self,
        _xwm: XwmId,
        window: X11Surface,
        _timestamp: u32,
        currently_active_window: Option<X11Surface>,
    ) {
        self.activate_x11_window(&window, currently_active_window.as_ref());
    }

    fn allow_selection_access(&mut self, _xwm: XwmId, _selection: SelectionTarget) -> bool {
        // Only the X program with the keyboard reads the clipboard, as
        // only the focused Wayland client does.
        matches!(self.keyboard_focus, Some(FocusTarget::X11(_)))
    }

    fn send_selection(
        &mut self,
        _xwm: XwmId,
        selection: SelectionTarget,
        mime_type: String,
        fd: OwnedFd,
    ) {
        let result = match selection {
            SelectionTarget::Clipboard => {
                request_data_device_client_selection(&self.seat, mime_type, fd)
                    .map_err(|error| error.to_string())
            }
            SelectionTarget::Primary => request_primary_client_selection(&self.seat, mime_type, fd)
                .map_err(|error| error.to_string()),
        };
        if let Err(error) = result {
            tracing::debug!(error, "an X program could not read the selection");
        }
    }

    fn new_selection(&mut self, _xwm: XwmId, selection: SelectionTarget, mime_types: Vec<String>) {
        match selection {
            SelectionTarget::Clipboard => {
                set_data_device_selection(&self.display_handle, &self.seat, mime_types, ());
            }
            SelectionTarget::Primary => {
                set_primary_selection(&self.display_handle, &self.seat, mime_types, ());
            }
        }
    }

    fn cleared_selection(&mut self, _xwm: XwmId, selection: SelectionTarget) {
        match selection {
            SelectionTarget::Clipboard => {
                if current_data_device_selection_userdata(&self.seat).is_some() {
                    clear_data_device_selection(&self.display_handle, &self.seat);
                }
            }
            SelectionTarget::Primary => {
                if current_primary_selection_userdata(&self.seat).is_some() {
                    clear_primary_selection(&self.display_handle, &self.seat);
                }
            }
        }
    }

    fn disconnected(&mut self, _xwm: XwmId) {
        tracing::warn!("Xwayland's window manager connection closed");
        self.xwayland_lifecycle.retired_wm = None;
        if let Some(server) = &mut self.xwayland {
            server.wm = None;
            server.unmanaged.clear();
        }
    }
}
