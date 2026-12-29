//! A Wayland client for tests, all on one connection.
//!
//! It opens windows and layer surfaces, drives a virtual pointer and keyboard,
//! and takes screenshots.
//!
//! Requests on one connection reach vaht in order, so a screenshot taken
//! after pointer input shows that input's effect. [`TestClient`] is what
//! tests use; its event handling is in `state`, its virtual devices in
//! `input`, and what it does with windows, layer surfaces, frames and
//! screenshots in modules of those names.

mod frames;
mod input;
mod layers;
mod screenshots;
mod state;
mod windows;

use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::time::Duration;

use smithay_client_toolkit::data_device_manager::DataDeviceManagerState;
use smithay_client_toolkit::data_device_manager::data_device::DataDevice;
use smithay_client_toolkit::data_device_manager::data_source::DragSource;
use smithay_client_toolkit::reexports::client::{Connection, EventQueue};
use smithay_client_toolkit::reexports::client::globals::{GlobalList, registry_queue_init};
use smithay_client_toolkit::reexports::client::{
    protocol::{wl_keyboard, wl_output, wl_pointer, wl_seat},
};
use smithay_client_toolkit::reexports::protocols::ext::background_effect::v1::client::{
    ext_background_effect_manager_v1::ExtBackgroundEffectManagerV1,
};
use smithay_client_toolkit::reexports::protocols::ext::idle_notify::v1::client::{
    ext_idle_notifier_v1::ExtIdleNotifierV1,
};
use smithay_client_toolkit::reexports::protocols::ext::image_copy_capture::v1::client::{
    ext_image_copy_capture_manager_v1::Options,
};
use smithay_client_toolkit::reexports::protocols::ext::session_lock::v1::client::{
    ext_session_lock_manager_v1::ExtSessionLockManagerV1,
    ext_session_lock_v1::ExtSessionLockV1,
};
use smithay_client_toolkit::reexports::protocols::wp::color_management::v1::client::{
    wp_color_manager_v1::WpColorManagerV1,
};
use smithay_client_toolkit::reexports::protocols::wp::commit_timing::v1::client::{
    wp_commit_timing_manager_v1::WpCommitTimingManagerV1,
    wp_commit_timer_v1::WpCommitTimerV1,
};
use smithay_client_toolkit::reexports::protocols::wp::fifo::v1::client::{
    wp_fifo_manager_v1::WpFifoManagerV1,
    wp_fifo_v1::WpFifoV1,
};
use smithay_client_toolkit::reexports::protocols::wp::fractional_scale::v1::client::{
    wp_fractional_scale_manager_v1::WpFractionalScaleManagerV1,
};
use smithay_client_toolkit::reexports::protocols::wp::idle_inhibit::zv1::client::{
    zwp_idle_inhibit_manager_v1::ZwpIdleInhibitManagerV1,
};
use smithay_client_toolkit::reexports::protocols::wp::keyboard_shortcuts_inhibit::zv1::client::{
    zwp_keyboard_shortcuts_inhibit_manager_v1::ZwpKeyboardShortcutsInhibitManagerV1,
};
use smithay_client_toolkit::reexports::protocols::wp::pointer_constraints::zv1::client::{
    zwp_pointer_constraints_v1::{self, ZwpPointerConstraintsV1},
};
use smithay_client_toolkit::reexports::protocols::wp::pointer_warp::v1::client::{
    wp_pointer_warp_v1::WpPointerWarpV1,
};
use smithay_client_toolkit::reexports::protocols::wp::presentation_time::client::{
    wp_presentation::WpPresentation,
};
use smithay_client_toolkit::reexports::protocols::wp::relative_pointer::zv1::client::{
    zwp_relative_pointer_manager_v1::ZwpRelativePointerManagerV1,
    zwp_relative_pointer_v1::ZwpRelativePointerV1,
};
use smithay_client_toolkit::reexports::protocols::wp::text_input::zv3::client::{
    zwp_text_input_manager_v3::ZwpTextInputManagerV3, zwp_text_input_v3::ZwpTextInputV3,
};
use smithay_client_toolkit::reexports::protocols::xdg::activation::v1::client::{
    xdg_activation_token_v1::XdgActivationTokenV1, xdg_activation_v1::XdgActivationV1,
};
use smithay_client_toolkit::reexports::protocols::xdg::toplevel_drag::v1::client::{
    xdg_toplevel_drag_manager_v1::XdgToplevelDragManagerV1,
    xdg_toplevel_drag_v1::XdgToplevelDragV1,
};
use smithay_client_toolkit::reexports::protocols_misc::server_decoration::client::{
    org_kde_kwin_server_decoration_manager::OrgKdeKwinServerDecorationManager,
};
use smithay_client_toolkit::reexports::protocols_wlr::screencopy::v1::client::{
    zwlr_screencopy_manager_v1::ZwlrScreencopyManagerV1,
};
use smithay_client_toolkit::shell::WaylandSurface as _;
use smithay_client_toolkit::shell::wlr_layer::Layer;

pub use self::input::keys;
use self::input::{KeyMotion, VirtualInput};
use self::state::{
    ActivationEvents, ClientState, IdleEvents, KeyboardEvents, LockEvents, NoEvents, PointerEvents,
    PresentationEvents, RelativeMotionEvents, TextFieldEvents, bind,
};
pub use self::windows::SurfaceWithin;
use crate::queue::dispatch_until;

/// When a window asking KDE's way for a frame asks: before its role is
/// made, or after.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KdeAsking {
    /// Before the window's role.
    BeforeTheRole,
    /// After it.
    AfterTheRole,
}

/// What vaht and a window said over KDE's decoration protocol.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KdeExchange {
    /// The modes vaht told the window, in order, by KDE's numbers.
    pub heard: Vec<u32>,
    /// How many times the window asked for one.
    pub requests: u32,
}

/// What a client does with a toplevel it made before it gives the surface
/// a buffer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TheToplevel {
    /// Keeps it.
    Kept,
    /// Destroys it first.
    Destroyed,
}

/// What vaht last told a window of its surroundings.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Told {
    /// The largest content that fits its output, if said.
    pub bounds: Option<(u32, u32)>,
    /// Whether it is out of sight (`suspended`).
    pub is_suspended: bool,
}

/// The key repeat vaht tells a keyboard.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct KeyRepeat {
    /// Keys a second.
    pub rate: i32,
    /// How long a key is held before it repeats, in milliseconds.
    pub delay: i32,
}

/// A layer of the layer shell, for [`TestClient::open_bar`] and
/// [`TestClient::open_backdrop`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TestLayer {
    /// Below everything: wallpapers.
    Background,
    /// Below the windows.
    Bottom,
    /// Above the windows: panels.
    Top,
    /// Above everything: notifications and launchers.
    Overlay,
}

impl From<TestLayer> for Layer {
    fn from(layer: TestLayer) -> Self {
        match layer {
            TestLayer::Background => Self::Background,
            TestLayer::Bottom => Self::Bottom,
            TestLayer::Top => Self::Top,
            TestLayer::Overlay => Self::Overlay,
        }
    }
}

/// The size of every test window, in pixels: large enough for a titlebar
/// with its title and buttons.
pub const WINDOW_SIZE: (u32, u32) = (240, 120);

/// The color test windows fill themselves with: unlike anything vaht draws,
/// so screenshots can find the windows.
pub const WINDOW_COLOR: [u8; 3] = [0x20, 0x60, 0xc0];
/// The color test popups fill themselves with.
pub const POPUP_COLOR: [u8; 3] = [0x80, 0x20, 0x20];
/// The size of a test popup.
const POPUP_SIZE: (i32, i32) = (100, 80);

/// The color a window opened with [`TestClient::open_window_drawing_outside_its_geometry`]
/// draws outside its window geometry.
pub const OUTSIDE_COLOR: [u8; 3] = [0xe0, 0x20, 0x20];

/// The Linux input code of the left mouse button (`BTN_LEFT`).
pub const BUTTON_LEFT: u32 = 0x110;

/// The Linux input code of the right mouse button (`BTN_RIGHT`).
pub const BUTTON_RIGHT: u32 = 0x111;

/// Bytes per pixel of an ARGB8888 buffer.
const BYTES_PER_PIXEL: u32 = 4;

/// What has the client's keyboard focus, as vaht last told it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KeyboardFocus {
    /// None of its surfaces.
    Nothing,
    /// Its window opened at this position, from 0.
    Window(usize),
    /// Its layer surface opened at this position, from 0.
    Layer(usize),
    /// One of its popups.
    Popup,
}

/// What a window asks for before it first draws.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Opening {
    /// Nothing but to be shown.
    Normal,
    /// To be maximized, as a program restoring its window asks.
    Maximized,
}

/// How the drag this client started ended, as its source was told.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DragEnd {
    /// It has not ended, or the source was told nothing.
    Pending,
    /// The drop was performed (`dnd_drop_performed`).
    Dropped,
    /// It was canceled (`cancelled`).
    Canceled,
}

/// A client connected to vaht.
#[derive(Debug)]
pub struct TestClient {
    /// The client's event queue.
    queue: EventQueue<ClientState>,
    /// What the client knows and has.
    state: ClientState,
    /// The virtual pointer and keyboard it drives vaht with.
    input: VirtualInput,
    /// The seat's keyboard, which hears where keyboard focus is.
    _seat_keyboard: wl_keyboard::WlKeyboard,
    /// The seat's pointer, which constraints are made for.
    seat_pointer: wl_pointer::WlPointer,
    /// Hears how the mouse moves.
    _relative_pointer: ZwpRelativePointerV1,
    /// Locks the pointer.
    constraints: ZwpPointerConstraintsV1,
    /// The seat the client's input comes from.
    seat: wl_seat::WlSeat,
    /// Asks for every key.
    shortcut_inhibitors: ZwpKeyboardShortcutsInhibitManagerV1,
    /// Hears when the session goes idle.
    idle_notifier: ExtIdleNotifierV1,
    /// Keeps the session awake.
    idle_inhibitors: ZwpIdleInhibitManagerV1,
    /// Asks for windows to be brought forward, with a token.
    activation: XdgActivationV1,
    /// Asks for the server's frame, KDE's way.
    kde_decorations: OrgKdeKwinServerDecorationManager,
    /// Hears the fractional scale vaht prefers for a surface.
    fractional_scales: WpFractionalScaleManagerV1,
    /// Makes drag sources.
    data_devices: DataDeviceManagerState,
    /// The seat's drag and drop.
    data_device: DataDevice,
    /// Attaches windows to drags.
    toplevel_drags: XdgToplevelDragManagerV1,
    /// Copies the screen as older tools ask (`zwlr_screencopy_v1`).
    screencopy: ZwlrScreencopyManagerV1,
    /// Asks for what is behind surfaces to be blurred.
    background_effects: ExtBackgroundEffectManagerV1,
    /// What vaht offers, to bind another version of.
    globals: GlobalList,
    /// Says what surfaces' pixels mean, and asks what outputs show.
    color_manager: WpColorManagerV1,
    /// The drag this client started, with the window it drags along,
    /// while it lasts.
    drag_source: Option<(DragSource, XdgToplevelDragV1)>,
    /// The global to lock the session through.
    session_locks: ExtSessionLockManagerV1,
    /// The session lock the client holds, if it does.
    session_lock: Option<ExtSessionLockV1>,
    /// Says when frames showed.
    presentation: WpPresentation,
    /// Moves the pointer within the client's surfaces.
    pointer_warp: WpPointerWarpV1,
    /// vaht's IPC socket, if it has one here.
    ///
    /// The client asks it whether vaht is still finding icons and painting the
    /// wallpaper.
    ipc_socket: Option<PathBuf>,
    /// Paces frames (fifo).
    fifo_manager: WpFifoManagerV1,
    /// Times frames (commit timing).
    commit_timing: WpCommitTimingManagerV1,
    /// Each window's fifo and commit timer, by window, once asked for.
    pacing: Vec<(usize, WpFifoV1, WpCommitTimerV1)>,
    /// The text field input methods type into.
    _text_field: ZwpTextInputV3,
}

/// How vaht reported a frame (`wp_presentation`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Presentation {
    /// It showed.
    Shown {
        /// The clock `time` is by, as `clock_gettime` numbers clocks.
        clock: u32,
        /// When it showed.
        time: Duration,
        /// The time between the output's refreshes.
        refresh: Duration,
        /// Which of the output's refreshes showed it.
        sequence: u64,
    },
    /// It never showed: a later frame replaced it.
    Discarded,
}

impl TestClient {
    /// Connects to vaht's socket.
    ///
    /// # Panics
    ///
    /// Panics if the connection fails or vaht lacks a protocol the client
    /// needs.
    #[must_use]
    pub fn connect(socket: &Path) -> Self {
        let stream = UnixStream::connect(socket).expect("vaht accepts connections");
        let connection =
            Connection::from_socket(stream).expect("a connected socket makes a Wayland connection");
        let (globals, mut queue) =
            registry_queue_init(&connection).expect("vaht lists its globals");
        let handle = queue.handle();
        // Version 4 is the first to tell the keyboard how keys repeat.
        let seat: wl_seat::WlSeat = globals
            .bind(&handle, 4..=4, NoEvents)
            .expect("vaht offers wl_seat 4");
        let input = VirtualInput::bind(&globals, &handle, &seat);
        let seat_keyboard = seat.get_keyboard(&handle, KeyboardEvents);
        let seat_pointer = seat.get_pointer(&handle, PointerEvents);
        let relative_pointers: ZwpRelativePointerManagerV1 =
            bind(&globals, &handle, "zwp_relative_pointer_manager_v1");
        let relative_pointer =
            relative_pointers.get_relative_pointer(&seat_pointer, &handle, RelativeMotionEvents);
        let constraints: ZwpPointerConstraintsV1 =
            bind(&globals, &handle, "zwp_pointer_constraints_v1");
        let shortcut_inhibitors: ZwpKeyboardShortcutsInhibitManagerV1 = bind(
            &globals,
            &handle,
            "zwp_keyboard_shortcuts_inhibit_manager_v1",
        );
        let idle_notifier: ExtIdleNotifierV1 = bind(&globals, &handle, "ext_idle_notifier_v1");
        let idle_inhibitors: ZwpIdleInhibitManagerV1 =
            bind(&globals, &handle, "zwp_idle_inhibit_manager_v1");
        let activation: XdgActivationV1 = bind(&globals, &handle, "xdg_activation_v1");
        let kde_decorations: OrgKdeKwinServerDecorationManager =
            bind(&globals, &handle, "org_kde_kwin_server_decoration_manager");
        let fractional_scales: WpFractionalScaleManagerV1 =
            bind(&globals, &handle, "wp_fractional_scale_manager_v1");
        let data_devices = DataDeviceManagerState::bind(&globals, &handle)
            .expect("vaht offers wl_data_device_manager");
        let toplevel_drags: XdgToplevelDragManagerV1 =
            bind(&globals, &handle, "xdg_toplevel_drag_manager_v1");
        let data_device = data_devices.get_data_device(&handle, &seat);
        let screencopy: ZwlrScreencopyManagerV1 = globals
            .bind(&handle, 3..=3, NoEvents)
            .expect("vaht offers zwlr_screencopy_manager_v1");
        let background_effects: ExtBackgroundEffectManagerV1 = globals
            .bind(&handle, 1..=1, state::BackgroundEffectEvents)
            .expect("vaht offers ext_background_effect_manager_v1");
        let color_manager: WpColorManagerV1 = globals
            .bind(&handle, 3..=3, state::ColorEvents)
            .expect("vaht offers version 3 of wp_color_manager_v1");
        let session_locks: ExtSessionLockManagerV1 =
            bind(&globals, &handle, "ext_session_lock_manager_v1");
        let presentation: WpPresentation = globals
            .bind(&handle, 1..=1, PresentationEvents)
            .expect("vaht offers wp_presentation");
        let fifo_manager: WpFifoManagerV1 = bind(&globals, &handle, "wp_fifo_manager_v1");
        let pointer_warp: WpPointerWarpV1 = bind(&globals, &handle, "wp_pointer_warp_v1");
        let commit_timing: WpCommitTimingManagerV1 =
            bind(&globals, &handle, "wp_commit_timing_manager_v1");
        let text_inputs: ZwpTextInputManagerV3 =
            bind(&globals, &handle, "zwp_text_input_manager_v3");
        let text_field = text_inputs.get_text_input(&seat, &handle, TextFieldEvents);
        let mut state = ClientState::bind(&globals, &handle);
        // Learn the outputs before anything needs them.
        queue
            .roundtrip(&mut state)
            .expect("the connection to vaht stays up");
        let mut client = Self {
            ipc_socket: socket
                .parent()
                .zip(socket.file_name())
                .map(|(runtime, display)| vaht_ipc::socket_path(runtime, display)),
            queue,
            state,
            input,
            _seat_keyboard: seat_keyboard,
            seat_pointer,
            _relative_pointer: relative_pointer,
            constraints,
            seat,
            shortcut_inhibitors,
            idle_notifier,
            idle_inhibitors,
            activation,
            kde_decorations,
            fractional_scales,
            data_device,
            data_devices,
            toplevel_drags,
            drag_source: None,
            screencopy,
            background_effects,
            globals,
            color_manager,
            session_locks,
            session_lock: None,
            presentation,
            fifo_manager,
            commit_timing,
            pacing: Vec::new(),
            pointer_warp,
            _text_field: text_field,
        };
        // What vaht finds and paints in the background at the start is
        // there before the test looks.
        client.wait_for_background_work();
        client
    }

    /// Lets vaht find what a picture of the screen needs and paint it.
    ///
    /// The first look asks for the icons and wallpaper windows brought, and
    /// they are there for the next.
    fn settle(&mut self, output: &wl_output::WlOutput) {
        self.wait_for_background_work();
        // This picture only gets vaht to fetch what the next one needs.
        let _ = self.capture_now(output, Options::empty());
        self.wait_for_background_work();
    }

    /// Returns the text an input method typed into the client's text field.
    ///
    /// The field takes text while one of its windows has focus.
    ///
    /// # Panics
    ///
    /// Panics if the connection to vaht fails.
    pub fn typed_text(&mut self) -> String {
        self.roundtrip();
        self.state.typed_text.clone()
    }

    /// Asks vaht to move the pointer to `(x, y)` on window `index`, in opening
    /// order.
    ///
    /// An X game's warp through Xwayland does the same.
    ///
    /// Returns where vaht then says the pointer is on the client's surface, if
    /// on one. Only a window the pointer is over may move it.
    ///
    /// # Panics
    ///
    /// Panics if there is no such window, or the connection to vaht fails.
    pub fn warp_pointer(&mut self, index: usize, x: f64, y: f64) -> Option<(f64, f64)> {
        self.roundtrip();
        let surface = self.state.windows[index].wl_surface().clone();
        let serial = self.state.pointer_entered.unwrap_or_default();
        self.pointer_warp
            .warp_pointer(&surface, &self.seat_pointer, x, y, serial);
        // A warp refused says nothing; one done says where.
        let _ = self.dispatch_for(Duration::from_millis(500), |state| {
            state.pointer_position == Some((x, y))
        });
        self.state.pointer_position
    }

    /// Returns whether vaht has told this client that the pointer is over
    /// one of its surfaces.
    ///
    /// # Panics
    ///
    /// Panics if the connection to vaht fails.
    pub fn pointer_is_over_surface(&mut self) -> bool {
        self.roundtrip();
        self.state.pointer_entered.is_some()
    }

    /// Returns how many times vaht asked this client to close a window.
    #[must_use]
    pub const fn close_requests(&self) -> usize {
        self.state.close_requests
    }

    /// Moves the pointer by `dx`, `dy`, as a mouse does.
    ///
    /// # Panics
    ///
    /// Panics if the connection to vaht fails.
    pub fn move_pointer_by(&mut self, dx: f64, dy: f64) {
        self.input.move_pointer_by((dx, dy));
        self.roundtrip();
    }

    /// Asks vaht to lock the pointer while it is over the first window, as a
    /// game does.
    ///
    /// It returns whether vaht locked it.
    ///
    /// # Panics
    ///
    /// Panics if the client has no window or the connection fails.
    pub fn lock_pointer(&mut self) -> bool {
        let handle = self.queue.handle();
        let surface = self.state.windows[0].wl_surface().clone();
        let _lock = self.constraints.lock_pointer(
            &surface,
            &self.seat_pointer,
            None,
            zwp_pointer_constraints_v1::Lifetime::Persistent,
            &handle,
            LockEvents,
        );
        self.roundtrip();
        self.roundtrip();
        self.state.is_pointer_locked
    }

    /// Asks vaht for every key, bound or not, while the first window has the
    /// keyboard.
    ///
    /// A game or virtual machine does so.
    ///
    /// # Panics
    ///
    /// Panics if the client has no window or the connection fails.
    pub fn inhibit_shortcuts(&mut self) {
        let handle = self.queue.handle();
        let surface = self.state.windows[0].wl_surface().clone();
        let _inhibitor = self
            .shortcut_inhibitors
            .inhibit_shortcuts(&surface, &self.seat, &handle, NoEvents);
        self.roundtrip();
    }

    /// Asks to hear when the session has been idle `timeout` long.
    ///
    /// # Panics
    ///
    /// Panics if the connection to vaht fails.
    pub fn watch_idle(&mut self, timeout: Duration) {
        let handle = self.queue.handle();
        let millis = u32::try_from(timeout.as_millis()).unwrap_or(u32::MAX);
        let _notification = self
            .idle_notifier
            .get_idle_notification(millis, &self.seat, &handle, IdleEvents);
        self.roundtrip();
    }

    /// Asks that the session not go idle while the first window shows, as
    /// a video player does.
    ///
    /// # Panics
    ///
    /// Panics if the client has no window or the connection fails.
    pub fn inhibit_idle(&mut self) {
        let handle = self.queue.handle();
        let surface = self.state.windows[0].wl_surface().clone();
        let _inhibitor = self
            .idle_inhibitors
            .create_inhibitor(&surface, &handle, NoEvents);
        self.roundtrip();
    }

    /// Returns an activation token vaht makes for this client, naming no
    /// input.
    ///
    /// # Panics
    ///
    /// Panics if the connection to vaht fails.
    pub fn activation_token(&mut self) -> String {
        let handle = self.queue.handle();
        let token = self
            .activation
            .get_activation_token(&handle, ActivationEvents);
        self.commit_activation_token(&token)
    }

    /// Returns an activation token vaht makes for this client, naming the last
    /// button press.
    ///
    /// A notification daemon makes one to pass on.
    ///
    /// # Panics
    ///
    /// Panics if no button was pressed on the client's surfaces, or the
    /// connection fails.
    pub fn activation_token_from_click(&mut self) -> String {
        let handle = self.queue.handle();
        let token = self
            .activation
            .get_activation_token(&handle, ActivationEvents);
        self.roundtrip();
        let serial = self.state.last_button_serial.expect("a button was pressed");
        token.set_serial(serial, &self.seat);
        self.commit_activation_token(&token)
    }

    /// Asks for `token` and waits for it.
    fn commit_activation_token(&mut self, token: &XdgActivationTokenV1) -> String {
        token.commit();
        self.state.activation_token = None;
        self.dispatch_until(|state| state.activation_token.is_some());
        self.state
            .activation_token
            .take()
            .expect("the token waited for")
    }

    /// Waits up to `patience` for vaht to say the session is idle; returns
    /// whether it did.
    ///
    /// # Panics
    ///
    /// Panics if the connection to vaht fails.
    pub fn wait_for_idle(&mut self, patience: Duration) -> bool {
        self.dispatch_for(patience, |state| state.is_idle == Some(true))
    }

    /// Returns the keys pressed while the client had the keyboard, as Linux
    /// key codes, in order.
    ///
    /// # Panics
    ///
    /// Panics if the connection to vaht fails.
    pub fn received_keys(&mut self) -> Vec<u32> {
        self.roundtrip();
        self.state.received_keys.clone()
    }

    /// Returns the key repeat vaht last told the client's keyboard, if it
    /// has told.
    ///
    /// # Panics
    ///
    /// Panics if the connection to vaht fails.
    pub fn key_repeat_info(&mut self) -> Option<KeyRepeat> {
        self.roundtrip();
        self.state.repeat_info
    }

    /// Returns whether vaht holds the pointer locked for the client now.
    ///
    /// # Panics
    ///
    /// Panics if the connection to vaht fails.
    pub fn is_pointer_locked(&mut self) -> bool {
        self.roundtrip();
        self.state.is_pointer_locked
    }

    /// Returns how far the mouse moved in all, as relative motion told the
    /// client.
    ///
    /// # Panics
    ///
    /// Panics if the connection to vaht fails.
    pub fn relative_motion(&mut self) -> (f64, f64) {
        self.roundtrip();
        self.state.relative_motion
    }

    /// Moves the pointer to `x`, `y` in global coordinates, which start at
    /// the first output's top left corner.
    ///
    /// # Panics
    ///
    /// Panics if the connection to vaht fails.
    pub fn move_pointer_to(&mut self, x: u32, y: u32) {
        let layout_size = self.layout_size();
        self.input.move_pointer_to(x, y, layout_size);
        self.roundtrip();
    }

    /// Returns how the drag this client started ended, once vaht has handled
    /// everything sent so far.
    ///
    /// # Panics
    ///
    /// Panics if the connection to vaht fails.
    pub fn drag_end(&mut self) -> DragEnd {
        self.roundtrip();
        self.state.drag_end
    }

    /// Returns what has the client's keyboard focus, once vaht has handled
    /// everything sent so far.
    ///
    /// # Panics
    ///
    /// Panics if the connection to vaht fails.
    pub fn keyboard_focus(&mut self) -> KeyboardFocus {
        self.roundtrip();
        let Some(focused) = &self.state.keyboard_focus else {
            return KeyboardFocus::Nothing;
        };
        if let Some(position) = self
            .state
            .windows
            .iter()
            .position(|window| window.wl_surface() == focused)
        {
            return KeyboardFocus::Window(position);
        }
        if self
            .state
            .popups
            .iter()
            .any(|popup| popup.wl_surface() == focused)
        {
            return KeyboardFocus::Popup;
        }
        self.state
            .layers
            .iter()
            .position(|layer| layer.wl_surface() == focused)
            .map_or(KeyboardFocus::Nothing, KeyboardFocus::Layer)
    }

    /// Returns the interface names of the globals vaht advertises, sorted.
    #[must_use]
    pub fn global_interfaces(&self) -> Vec<String> {
        let mut interfaces: Vec<String> = self
            .state
            .registry
            .globals()
            .map(|global| global.interface.clone())
            .collect();
        interfaces.sort();
        interfaces.dedup();
        interfaces
    }

    /// Presses `button` (a Linux input code, such as [`BUTTON_LEFT`]).
    ///
    /// # Panics
    ///
    /// Panics if the connection to vaht fails.
    pub fn press(&mut self, button: u32) {
        self.send_button(button, wl_pointer::ButtonState::Pressed);
    }

    /// Releases `button`.
    ///
    /// # Panics
    ///
    /// Panics if the connection to vaht fails.
    pub fn release(&mut self, button: u32) {
        self.send_button(button, wl_pointer::ButtonState::Released);
    }

    /// Presses and releases `button` at `x`, `y`.
    ///
    /// # Panics
    ///
    /// Panics if the connection to vaht fails.
    pub fn click(&mut self, x: u32, y: u32, button: u32) {
        self.move_pointer_to(x, y);
        self.press(button);
        self.release(button);
    }

    /// Turns the wheel `notches` notches at `x`, `y`: down, or up when
    /// negative.
    ///
    /// # Panics
    ///
    /// Panics if the connection to vaht fails.
    pub fn scroll(&mut self, x: u32, y: u32, notches: i32) {
        self.move_pointer_to(x, y);
        self.input.wheel(notches);
        self.roundtrip();
    }

    /// Presses and holds `button` at `from`, moves to `to`, and releases.
    ///
    /// # Panics
    ///
    /// Panics if the connection to vaht fails.
    pub fn drag(&mut self, from: (u32, u32), to: (u32, u32), button: u32) {
        self.move_pointer_to(from.0, from.1);
        self.press(button);
        self.move_pointer_to(to.0, to.1);
        self.release(button);
    }

    /// Holds Alt down until [`Self::release_modifiers`].
    ///
    /// # Panics
    ///
    /// Panics if the connection to vaht fails.
    pub fn hold_alt(&mut self) {
        self.input.hold_alt();
        self.roundtrip();
    }

    /// Presses `key` (a Linux input code from [`keys`]) and holds it until
    /// [`Self::release_key`].
    ///
    /// # Panics
    ///
    /// Panics if the connection to vaht fails.
    pub fn press_key(&mut self, key: u32) {
        self.input.key(key, KeyMotion::Press);
        self.roundtrip();
    }

    /// Releases `key`.
    ///
    /// # Panics
    ///
    /// Panics if the connection to vaht fails.
    pub fn release_key(&mut self, key: u32) {
        self.input.key(key, KeyMotion::Release);
        self.roundtrip();
    }

    /// Presses `chord`'s keys in order, then releases them in reverse, as a
    /// person types `Super+T`.
    ///
    /// # Panics
    ///
    /// Panics if the connection to vaht fails.
    pub fn type_chord(&mut self, chord: &[u32]) {
        for &key in chord {
            self.press_key(key);
        }
        for &key in chord.iter().rev() {
            self.release_key(key);
        }
    }

    /// Types `text` key by key, each pressed and released.
    ///
    /// # Panics
    ///
    /// Panics if `text` has a character [`keys::typing`] has no key for,
    /// or the connection to vaht fails.
    pub fn type_text(&mut self, text: &str) {
        for character in text.chars() {
            let (key, is_shifted) =
                keys::typing(character).unwrap_or_else(|| panic!("no key types {character:?}"));
            if is_shifted {
                self.type_chord(&[keys::LEFT_SHIFT, key]);
            } else {
                self.type_chord(&[key]);
            }
        }
    }

    /// Lets go of every held modifier.
    ///
    /// # Panics
    ///
    /// Panics if the connection to vaht fails.
    pub fn release_modifiers(&mut self) {
        self.input.release_modifiers();
        self.roundtrip();
    }

    /// Sends a button event and waits until vaht has processed it.
    fn send_button(&mut self, button: u32, state: wl_pointer::ButtonState) {
        self.input.button(button, state);
        self.roundtrip();
    }

    /// Returns vaht's first output.
    fn output(&self) -> wl_output::WlOutput {
        self.state
            .outputs
            .outputs()
            .next()
            .expect("vaht has an output")
    }

    /// Returns the size, in pixels, of the area every output fits in, from the
    /// global origin.
    ///
    /// Absolute pointer motion spans it.
    fn layout_size(&self) -> (u32, u32) {
        let unsigned = |value: i32| {
            u32::try_from(value).expect("the layout lies right of and below the origin")
        };
        self.state
            .outputs
            .outputs()
            .map(|output| {
                let info = self
                    .state
                    .outputs
                    .info(&output)
                    .expect("the output's details arrived");
                let mode = info
                    .modes
                    .iter()
                    .find(|mode| mode.current)
                    .expect("the output has a current mode");
                (
                    unsigned(info.location.0 + mode.dimensions.0),
                    unsigned(info.location.1 + mode.dimensions.1),
                )
            })
            .fold((0, 0), |(width, height), (right, bottom)| {
                (width.max(right), height.max(bottom))
            })
    }

    /// Waits until vaht has processed everything sent so far.
    fn roundtrip(&mut self) {
        self.queue
            .roundtrip(&mut self.state)
            .expect("the connection to vaht stays up");
    }

    /// Reads vaht's events until `done` says so, or `patience` runs out;
    /// returns whether `done` said so. It waits on the connection, never
    /// spinning.
    fn dispatch_for(&mut self, patience: Duration, done: impl Fn(&ClientState) -> bool) -> bool {
        dispatch_until(&mut self.queue, &mut self.state, patience, done)
    }

    /// Handles events until `done` holds; the test fails if it never does.
    fn dispatch_until(&mut self, done: impl Fn(&ClientState) -> bool) {
        assert!(
            self.dispatch_for(crate::wait::PATIENCE, done),
            "vaht answers in time"
        );
    }
}
