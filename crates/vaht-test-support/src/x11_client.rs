//! An X11 program, as tests drive one through Xwayland.
//!
//! [`X11Client`] opens windows filled with one color, with a title, a class
//! and its process id, as an ordinary X program's are, and override-
//! redirect windows (an X program's menus) where it says; it hears vaht
//! ask a window to close, and asks the X server where it thinks a window
//! is, which is where an X program puts its menus. It copies to and pastes
//! from the clipboard and the primary selection, as X programs do.

use std::collections::{BTreeMap, HashMap};
use std::os::fd::{AsFd as _, BorrowedFd, OwnedFd};
use std::time::{Duration, Instant};

use nix::poll::{PollFd, PollFlags, PollTimeout, poll};
use x11rb::connection::Connection as _;
use x11rb::properties::WmHints;
use x11rb::protocol::Event;
use x11rb::protocol::randr::ConnectionExt as _;
use x11rb::protocol::shape::{self, ConnectionExt as _};
use x11rb::protocol::sync::{ConnectionExt as _, Int64};
use x11rb::protocol::xproto::{
    Atom, AtomEnum, ChangeWindowAttributesAux, ConnectionExt as _, CreateWindowAux, EventMask,
    PropMode, SelectionNotifyEvent, SelectionRequestEvent, Window, WindowClass,
};
use x11rb::rust_connection::RustConnection;
use x11rb::wrapper::ConnectionExt as _;

use crate::clipboard::Selection;
use crate::xsettings::{self, XSetting};

/// How long a test waits for the X server or vaht to answer.
const PATIENCE: Duration = Duration::from_secs(10);

/// Whether an X program asks for a state, or to be rid of it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StateChange {
    /// It asks for it.
    Add,
    /// It asks to be rid of it.
    Remove,
}

/// A connection to Xwayland, with the windows it opened.
#[derive(Debug)]
pub struct X11Client {
    /// The connection to Xwayland's display.
    connection: RustConnection,
    /// The root window of its screen.
    root: Window,
    /// The atom of `WM_PROTOCOLS`, which names the protocols a window takes part in.
    wm_protocols: u32,
    /// The atom of `WM_DELETE_WINDOW`, the protocol that asks a window to close itself.
    wm_delete_window: u32,
    /// The atom of `_NET_WM_SYNC_REQUEST`, which asks a window to count a repaint.
    sync_request: u32,
    /// The counter of each window that counts its repaints.
    repaint_counters: Vec<(Window, u32)>,
    /// The repaints vaht asked each to count, with the value to count to.
    repaint_requests: Vec<(Window, Int64)>,
    /// The windows vaht asked to close, so far.
    close_requests: Vec<Window>,
    /// The windows that received a key press, so far, with each key's
    /// code.
    key_presses: Vec<(Window, u8)>,
    /// The windows that received a button press, so far, in order.
    button_presses: Vec<Window>,
    /// The text this program holds on each selection it owns, by the
    /// selection's atom.
    copied: HashMap<Atom, String>,
    /// The answers to this program's pastes, by the window that asked.
    ///
    /// Each is the property the text is in, or none if there was no text.
    pasted: HashMap<Window, Atom>,
}

impl X11Client {
    /// Connects to the X display `display`, such as `:1`.
    ///
    /// # Panics
    ///
    /// Panics if the display cannot be reached.
    #[must_use]
    pub fn connect(display: &str) -> Self {
        let (connection, screen) =
            x11rb::connect(Some(display)).expect("Xwayland accepts the connection");
        let root = connection.setup().roots[screen].root;
        let atom = |name: &[u8]| {
            connection
                .intern_atom(false, name)
                .expect("the request is sent")
                .reply()
                .expect("the atom exists")
                .atom
        };
        let wm_protocols = atom(b"WM_PROTOCOLS");
        let wm_delete_window = atom(b"WM_DELETE_WINDOW");
        let sync_request = atom(b"_NET_WM_SYNC_REQUEST");
        Self {
            connection,
            root,
            wm_protocols,
            wm_delete_window,
            sync_request,
            repaint_counters: Vec::new(),
            repaint_requests: Vec::new(),
            close_requests: Vec::new(),
            key_presses: Vec::new(),
            button_presses: Vec::new(),
            copied: HashMap::new(),
            pasted: HashMap::new(),
        }
    }

    /// Opens and maps a window `size` pixels, all `color`, titled `title`,
    /// of class `class`, which takes `WM_DELETE_WINDOW`.
    ///
    /// # Panics
    ///
    /// Panics if the X server refuses a request.
    pub fn open_window(
        &mut self,
        size: (u16, u16),
        color: [u8; 3],
        title: &str,
        class: &str,
    ) -> Window {
        let window = self.create_window(size, color, title, class);
        self.map(window);
        window
    }

    /// Opens a window like [`Self::open_window`] which has the EWMH state
    /// `state` before it is mapped.
    ///
    /// A program starting does so.
    ///
    /// # Panics
    ///
    /// Panics if the X server refuses a request.
    pub fn open_window_in_state(
        &mut self,
        size: (u16, u16),
        color: [u8; 3],
        state: &str,
    ) -> Window {
        self.open_window_hinting(size, color, "_NET_WM_STATE", state)
    }

    /// Opens a window of the EWMH type `kind`, such as `_NET_WM_WINDOW_TYPE_SPLASH`.
    ///
    /// # Panics
    ///
    /// Panics if the X server refuses a request.
    pub fn open_window_of_type(&mut self, size: (u16, u16), color: [u8; 3], kind: &str) -> Window {
        self.open_window_hinting(size, color, "_NET_WM_WINDOW_TYPE", kind)
    }

    /// Sets the urgency hint of `window` (`WM_HINTS`), as a program that
    /// wants attention does.
    ///
    /// # Panics
    ///
    /// Panics if the X server refuses the request.
    pub fn raise_urgency_hint(&mut self, window: Window) {
        self.write_hints(window, true);
    }

    /// Takes the urgency hint of `window` away.
    ///
    /// # Panics
    ///
    /// Panics if the X server refuses the request.
    pub fn drop_urgency_hint(&mut self, window: Window) {
        self.write_hints(window, false);
    }

    /// Writes `window`'s `WM_HINTS`, urgent or not.
    fn write_hints(&mut self, window: Window, is_urgent: bool) {
        let mut hints = WmHints::new();
        hints.urgent = is_urgent;
        hints
            .set(&self.connection, window)
            .expect("the request is sent");
        self.connection.flush().expect("the request is sent");
    }

    /// Opens a window of the process `pid` that takes part in `_NET_WM_PING`
    /// and never answers, as a hung program's does.
    ///
    /// # Panics
    ///
    /// Panics if the X server refuses a request.
    pub fn open_window_ignoring_pings(&mut self, color: [u8; 3], pid: u32) -> Window {
        let window = self.create_window((300, 200), color, "x", "x");
        self.set_atoms(
            window,
            "WM_PROTOCOLS",
            &["WM_DELETE_WINDOW", "_NET_WM_PING"],
        );
        let property = self.atom(b"_NET_WM_PID");
        self.connection
            .change_property32(
                PropMode::REPLACE,
                window,
                property,
                AtomEnum::CARDINAL,
                &[pid],
            )
            .expect("the request is sent");
        self.map(window);
        window
    }

    /// Opens a window whose list of atoms `property` holds `value` before it is mapped.
    fn open_window_hinting(
        &mut self,
        size: (u16, u16),
        color: [u8; 3],
        property: &str,
        value: &str,
    ) -> Window {
        let window = self.create_window(size, color, "x", "x");
        self.set_atoms(window, property, &[value]);
        self.map(window);
        window
    }

    /// Sets `window`'s property `property` to the atoms `values`.
    fn set_atoms(&mut self, window: Window, property: &str, values: &[&str]) {
        let property = self.atom(property.as_bytes());
        let values: Vec<u32> = values
            .iter()
            .map(|value| self.atom(value.as_bytes()))
            .collect();
        self.connection
            .change_property32(PropMode::REPLACE, window, property, AtomEnum::ATOM, &values)
            .expect("the request is sent");
    }

    /// Opens a window like [`Self::open_window`] that counts its repaints.
    ///
    /// Its program takes part in `_NET_WM_SYNC_REQUEST`: it is asked to say,
    /// with [`Self::finish_repaint`], when it has drawn each new size.
    ///
    /// # Panics
    ///
    /// Panics if the X server refuses a request or has no sync extension.
    pub fn open_window_counting_repaints(&mut self, size: (u16, u16), color: [u8; 3]) -> Window {
        self.connection
            .sync_initialize(3, 1)
            .expect("the request is sent")
            .reply()
            .expect("the X server has the sync extension");
        let window = self.create_window(size, color, "x", "x");
        let counter = self.connection.generate_id().expect("a free id");
        self.connection
            .sync_create_counter(counter, Int64 { hi: 0, lo: 0 })
            .expect("the request is sent");
        let property = self.atom(b"_NET_WM_SYNC_REQUEST_COUNTER");
        self.connection
            .change_property32(
                PropMode::REPLACE,
                window,
                property,
                AtomEnum::CARDINAL,
                &[counter],
            )
            .expect("the request is sent");
        self.set_atoms(
            window,
            "WM_PROTOCOLS",
            &["WM_DELETE_WINDOW", "_NET_WM_SYNC_REQUEST"],
        );
        self.repaint_counters.push((window, counter));
        self.map(window);
        window
    }

    /// Waits until vaht has asked `window` to count `count` repaints in all.
    ///
    /// Returns how many it has asked for.
    pub fn wait_for_repaint_requests(&mut self, window: Window, count: usize) -> usize {
        let deadline = Instant::now() + PATIENCE;
        loop {
            let asked = self
                .repaint_requests
                .iter()
                .filter(|(asked, _)| *asked == window)
                .count();
            let left = deadline.saturating_duration_since(Instant::now());
            if asked >= count || left.is_zero() {
                return asked;
            }
            self.wait_for_events(left, None);
        }
    }

    /// Says `window` has drawn what it was last asked to count.
    ///
    /// # Panics
    ///
    /// Panics if vaht asked for no repaint of `window`.
    pub fn finish_repaint(&mut self, window: Window) {
        let value = self
            .repaint_requests
            .iter()
            .rev()
            .find(|(asked, _)| *asked == window)
            .map(|(_, value)| *value)
            .expect("vaht asked for a repaint");
        let (_, counter) = self
            .repaint_counters
            .iter()
            .find(|(counted, _)| *counted == window)
            .expect("the window counts its repaints");
        self.connection
            .sync_set_counter(*counter, value)
            .expect("the request is sent");
        self.connection.flush().expect("the request is sent");
    }

    /// Returns the name of the output the X server calls primary, if any.
    ///
    /// # Panics
    ///
    /// Panics if the X server does not answer.
    #[must_use]
    pub fn primary_output(&self) -> Option<String> {
        let output = self
            .connection
            .randr_get_output_primary(self.root)
            .expect("the request is sent")
            .reply()
            .expect("the X server answers")
            .output;
        (output != x11rb::NONE).then(|| {
            let info = self
                .connection
                .randr_get_output_info(output, x11rb::CURRENT_TIME)
                .expect("the request is sent")
                .reply()
                .expect("the X server answers");
            String::from_utf8_lossy(&info.name).into_owned()
        })
    }

    /// Maps `window`: the program shows it.
    fn map(&self, window: Window) {
        self.connection
            .map_window(window)
            .expect("the request is sent");
        self.connection.flush().expect("the requests are sent");
    }

    /// Creates a window as [`Self::open_window`] describes, not yet mapped.
    fn create_window(
        &mut self,
        size: (u16, u16),
        color: [u8; 3],
        title: &str,
        class: &str,
    ) -> Window {
        let window = self.create(((0, 0), size), color, false);
        let connection = &self.connection;
        connection
            .change_property8(
                PropMode::REPLACE,
                window,
                AtomEnum::WM_NAME,
                AtomEnum::STRING,
                title.as_bytes(),
            )
            .expect("the request is sent");
        let mut wm_class = format!("{class}\0{class}\0").into_bytes();
        wm_class.shrink_to_fit();
        connection
            .change_property8(
                PropMode::REPLACE,
                window,
                AtomEnum::WM_CLASS,
                AtomEnum::STRING,
                &wm_class,
            )
            .expect("the request is sent");
        connection
            .change_property32(
                PropMode::REPLACE,
                window,
                self.wm_protocols,
                AtomEnum::ATOM,
                &[self.wm_delete_window],
            )
            .expect("the request is sent");
        let pid = self.atom(b"_NET_WM_PID");
        connection
            .change_property32(
                PropMode::REPLACE,
                window,
                pid,
                AtomEnum::CARDINAL,
                &[std::process::id()],
            )
            .expect("the request is sent");
        window
    }

    /// Opens and maps a window like [`Self::open_window`] whose Motif hints
    /// ask for no decorations.
    ///
    /// It draws its own, as a frameless Electron window does.
    ///
    /// # Panics
    ///
    /// Panics if the X server refuses a request.
    pub fn open_self_decorated_window(
        &mut self,
        size: (u16, u16),
        color: [u8; 3],
        title: &str,
    ) -> Window {
        let window = self.create(((0, 0), size), color, false);
        let hints = self.atom(b"_MOTIF_WM_HINTS");
        // flags: decorations given; decorations: none.
        self.connection
            .change_property32(PropMode::REPLACE, window, hints, hints, &[2, 0, 0, 0, 0])
            .expect("the request is sent");
        self.connection
            .change_property8(
                PropMode::REPLACE,
                window,
                AtomEnum::WM_NAME,
                AtomEnum::STRING,
                title.as_bytes(),
            )
            .expect("the request is sent");
        self.connection
            .map_window(window)
            .expect("the request is sent");
        self.connection.flush().expect("the requests are sent");
        window
    }

    /// Shapes `window` to `rectangles` (`(x, y, width, height)` relative
    /// to it), as Wine's layered windows do.
    ///
    /// # Panics
    ///
    /// Panics if the X server refuses the request.
    pub fn shape(&mut self, window: Window, rectangles: &[(i16, i16, u16, u16)]) {
        let rectangles: Vec<_> = rectangles
            .iter()
            .map(
                |&(x, y, width, height)| x11rb::protocol::xproto::Rectangle {
                    x,
                    y,
                    width,
                    height,
                },
            )
            .collect();
        self.connection
            .shape_rectangles(
                shape::SO::SET,
                shape::SK::BOUNDING,
                x11rb::protocol::xproto::ClipOrdering::UNSORTED,
                window,
                0,
                0,
                &rectangles,
            )
            .expect("the request is sent");
        self.connection.flush().expect("the request is sent");
    }

    /// Paints `window` all `color` anew, as a program drawing new content
    /// does.
    ///
    /// # Panics
    ///
    /// Panics if the X server refuses the request.
    pub fn repaint(&mut self, window: Window, color: [u8; 3]) {
        let [red, green, blue] = color;
        let pixel = u32::from_be_bytes([0, red, green, blue]);
        self.connection
            .change_window_attributes(
                window,
                &ChangeWindowAttributesAux::new().background_pixel(pixel),
            )
            .expect("the request is sent");
        self.connection
            .clear_area(false, window, 0, 0, 0, 0)
            .expect("the request is sent");
        self.connection.flush().expect("the request is sent");
    }

    /// Gives `window` an icon (`_NET_WM_ICON`): a `side` × `side` square
    /// all `color`, opaque.
    ///
    /// # Panics
    ///
    /// Panics if the X server refuses the request.
    pub fn set_icon(&mut self, window: Window, side: u32, color: [u8; 3]) {
        let [red, green, blue] = color.map(u32::from);
        let pixel = 0xff00_0000 | red << 16 | green << 8 | blue;
        let count = usize::try_from(side * side).expect("a small icon");
        let values: Vec<u32> = [side, side]
            .into_iter()
            .chain(std::iter::repeat_n(pixel, count))
            .collect();
        let net_wm_icon = self.atom(b"_NET_WM_ICON");
        self.connection
            .change_property32(
                PropMode::REPLACE,
                window,
                net_wm_icon,
                AtomEnum::CARDINAL,
                &values,
            )
            .expect("the request is sent");
        self.connection.flush().expect("the request is sent");
    }

    /// Opens and maps an override-redirect window (a menu) covering `area`,
    /// all `color`.
    ///
    /// `area` is `(x, y)` and `(width, height)` on the X screen.
    ///
    /// # Panics
    ///
    /// Panics if the X server refuses a request.
    pub fn open_menu(&mut self, area: ((i16, i16), (u16, u16)), color: [u8; 3]) -> Window {
        let window = self.create(area, color, true);
        self.connection
            .map_window(window)
            .expect("the request is sent");
        self.connection.flush().expect("the requests are sent");
        window
    }

    /// Opens and maps a 32-bit menu covering `area`, all `rgba`, its color not
    /// premultiplied.
    ///
    /// It is an override-redirect window with an alpha channel, as Chromium's
    /// are.
    ///
    /// # Panics
    ///
    /// Panics if the screen has no 32-bit visual or the X server refuses a
    /// request.
    pub fn open_translucent_menu(
        &mut self,
        area: ((i16, i16), (u16, u16)),
        rgba: [u8; 4],
    ) -> Window {
        let screen = self
            .connection
            .setup()
            .roots
            .iter()
            .find(|screen| screen.root == self.root)
            .expect("the root's screen");
        let visual = screen
            .allowed_depths
            .iter()
            .filter(|depth| depth.depth == 32)
            .flat_map(|depth| &depth.visuals)
            .find(|visual| visual.class == x11rb::protocol::xproto::VisualClass::TRUE_COLOR)
            .expect("a 32-bit visual")
            .visual_id;
        let colormap = self.connection.generate_id().expect("an id is free");
        self.connection
            .create_colormap(
                x11rb::protocol::xproto::ColormapAlloc::NONE,
                colormap,
                self.root,
                visual,
            )
            .expect("the request is sent");
        let [red, green, blue, alpha] = rgba;
        let premultiply = |channel: u8| {
            u8::try_from(u16::from(channel) * u16::from(alpha) / 255).expect("at most 255")
        };
        let pixel = u32::from_be_bytes([
            alpha,
            premultiply(red),
            premultiply(green),
            premultiply(blue),
        ]);
        let ((x, y), (width, height)) = area;
        let window = self.connection.generate_id().expect("an id is free");
        let aux = CreateWindowAux::new()
            .background_pixel(pixel)
            .border_pixel(0)
            .colormap(colormap)
            .override_redirect(1);
        self.connection
            .create_window(
                32,
                window,
                self.root,
                x,
                y,
                width,
                height,
                0,
                WindowClass::INPUT_OUTPUT,
                visual,
                &aux,
            )
            .expect("the request is sent");
        self.connection
            .map_window(window)
            .expect("the request is sent");
        self.connection.flush().expect("the requests are sent");
        window
    }

    /// Asks the window manager to move `window` with the pointer.
    ///
    /// The pointer is at `pointer` on the X screen with its left button held.
    ///
    /// It is what a frameless window's own title bar does
    /// (`_NET_WM_MOVERESIZE`).
    ///
    /// # Panics
    ///
    /// Panics if the X server refuses the request.
    pub fn request_move(&mut self, window: Window, pointer: (i16, i16)) {
        /// `_NET_WM_MOVERESIZE_MOVE`.
        const MOVE: u32 = 8;
        let move_resize = self.atom(b"_NET_WM_MOVERESIZE");
        let to_card = |value: i16| u32::from_ne_bytes(i32::from(value).to_ne_bytes());
        let event = x11rb::protocol::xproto::ClientMessageEvent::new(
            32,
            window,
            move_resize,
            [to_card(pointer.0), to_card(pointer.1), MOVE, 1, 1],
        );
        self.connection
            .send_event(
                false,
                self.root,
                EventMask::SUBSTRUCTURE_REDIRECT | EventMask::SUBSTRUCTURE_NOTIFY,
                event,
            )
            .expect("the request is sent");
        self.connection.flush().expect("the request is sent");
    }

    /// Returns where the X server thinks the pointer is on its screen.
    ///
    /// An X program asks to know what it hovers.
    ///
    /// # Panics
    ///
    /// Panics if the X server does not answer.
    #[must_use]
    pub fn pointer_position(&self) -> (i16, i16) {
        let reply = self
            .connection
            .query_pointer(self.root)
            .expect("the request is sent")
            .reply()
            .expect("the X server answers");
        (reply.root_x, reply.root_y)
    }

    /// Waits until the X server has the pointer at `expected` on its screen.
    ///
    /// It looks again at each event (the pointer moving over this program's
    /// windows sends one), and returns where the server has it in the end.
    ///
    /// # Panics
    ///
    /// Panics if the X server does not answer.
    pub fn wait_for_pointer(&mut self, expected: (i16, i16)) -> (i16, i16) {
        let deadline = Instant::now() + PATIENCE;
        loop {
            let now = self.pointer_position();
            let left = deadline.saturating_duration_since(Instant::now());
            if now == expected || left.is_zero() {
                return now;
            }
            self.wait_for_events(left, None);
        }
    }

    /// Returns the X resources the server holds (`RESOURCE_MANAGER` on the
    /// root window), as X programs read their settings.
    ///
    /// # Panics
    ///
    /// Panics if the X server does not answer.
    #[must_use]
    pub fn resources(&self) -> String {
        let reply = self
            .connection
            .get_property(
                false,
                self.root,
                AtomEnum::RESOURCE_MANAGER,
                AtomEnum::STRING,
                0,
                u32::MAX / 4,
            )
            .expect("the request is sent")
            .reply()
            .expect("the X server answers");
        String::from_utf8_lossy(&reply.value).into_owned()
    }

    /// Returns the settings X programs read over XSETTINGS, by name, or none if
    /// no program publishes them.
    ///
    /// # Panics
    ///
    /// Panics if the X server does not answer, or the settings are not a
    /// well-formed table.
    #[must_use]
    pub fn xsettings(&self) -> Option<BTreeMap<String, XSetting>> {
        let owner = self
            .connection
            .get_selection_owner(self.atom(b"_XSETTINGS_S0"))
            .expect("the request is sent")
            .reply()
            .expect("the X server answers")
            .owner;
        if owner == x11rb::NONE {
            return None;
        }
        let property = self.atom(b"_XSETTINGS_SETTINGS");
        let reply = self
            .connection
            .get_property(false, owner, property, property, 0, u32::MAX / 4)
            .expect("the request is sent")
            .reply()
            .expect("the X server answers");
        Some(xsettings::decode(&reply.value))
    }

    /// Waits until the settings X programs read over XSETTINGS are ones
    /// `accept` accepts, and returns them.
    ///
    /// It looks again whenever their publisher changes them.
    ///
    /// # Panics
    ///
    /// Panics if no program publishes them, the X server does not answer, or
    /// they are not accepted in time.
    pub fn wait_for_xsettings(
        &mut self,
        accept: impl Fn(&BTreeMap<String, XSetting>) -> bool,
    ) -> BTreeMap<String, XSetting> {
        let owner = self
            .connection
            .get_selection_owner(self.atom(b"_XSETTINGS_S0"))
            .expect("the request is sent")
            .reply()
            .expect("the X server answers")
            .owner;
        self.connection
            .change_window_attributes(
                owner,
                &ChangeWindowAttributesAux::new().event_mask(EventMask::PROPERTY_CHANGE),
            )
            .expect("the request is sent")
            .check()
            .expect("the publisher's window can be watched");
        let deadline = Instant::now() + PATIENCE;
        loop {
            let settings = self.xsettings().expect("a program publishes settings");
            if accept(&settings) {
                return settings;
            }
            let left = deadline.saturating_duration_since(Instant::now());
            assert!(
                !left.is_zero(),
                "the settings were not as wanted in time: {settings:?}"
            );
            self.wait_for_events(left, None);
        }
    }

    /// Returns where the X server thinks `window`'s top left corner is on its
    /// screen.
    ///
    /// An X program places its menus by it.
    ///
    /// # Panics
    ///
    /// Panics if the X server does not answer.
    #[must_use]
    pub fn position_of(&self, window: Window) -> (i16, i16) {
        let reply = self
            .connection
            .translate_coordinates(window, self.root, 0, 0)
            .expect("the request is sent")
            .reply()
            .expect("the X server answers");
        (reply.dst_x, reply.dst_y)
    }

    /// Waits until the X server has `window` at `position`, as vaht told
    /// it; returns where it is in the end.
    ///
    /// # Panics
    ///
    /// Panics if the X server does not answer.
    pub fn wait_for_position(&mut self, window: Window, position: (i16, i16)) -> (i16, i16) {
        let deadline = Instant::now() + PATIENCE;
        loop {
            let now = self.position_of(window);
            if now == position || Instant::now() >= deadline {
                return now;
            }
            // A move arrives as an event (ConfigureNotify); wait for one.
            self.wait_for_events(deadline.saturating_duration_since(Instant::now()), None);
        }
    }

    /// Returns how big the X server has `window`.
    ///
    /// # Panics
    ///
    /// Panics if the X server does not answer.
    #[must_use]
    pub fn size_of(&self, window: Window) -> (u16, u16) {
        let reply = self
            .connection
            .get_geometry(window)
            .expect("the request is sent")
            .reply()
            .expect("the X server answers");
        (reply.width, reply.height)
    }

    /// Waits until the X server has `window` at `size`, as vaht told it.
    ///
    /// It returns how big the window is in the end.
    ///
    /// # Panics
    ///
    /// Panics if the X server does not answer.
    pub fn wait_for_size(&mut self, window: Window, size: (u16, u16)) -> (u16, u16) {
        let deadline = Instant::now() + PATIENCE;
        loop {
            let now = self.size_of(window);
            if now == size || Instant::now() >= deadline {
                return now;
            }
            self.wait_for_events(deadline.saturating_duration_since(Instant::now()), None);
        }
    }

    /// Waits until vaht asks `window` to close (`WM_DELETE_WINDOW`);
    /// returns whether it did in time.
    pub fn wait_for_close_request(&mut self, window: Window) -> bool {
        let deadline = Instant::now() + PATIENCE;
        while !self.close_requests.contains(&window) {
            let left = deadline.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return false;
            }
            self.wait_for_events(left, None);
        }
        true
    }

    /// Waits until `window` receives a key press; returns whether it did in
    /// time.
    pub fn wait_for_key_press(&mut self, window: Window) -> bool {
        let deadline = Instant::now() + PATIENCE;
        while !self
            .key_presses
            .iter()
            .any(|(pressed, _)| *pressed == window)
        {
            let left = deadline.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return false;
            }
            self.wait_for_events(left, None);
        }
        true
    }

    /// Waits until `window` has received `count` button presses in all;
    /// returns whether it did in time.
    pub fn wait_for_button_presses(&mut self, window: Window, count: usize) -> bool {
        let deadline = Instant::now() + PATIENCE;
        while self.button_presses_of(window) < count {
            let left = deadline.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return false;
            }
            self.wait_for_events(left, None);
        }
        true
    }

    /// Returns how many button presses `window` received so far.
    #[must_use]
    pub fn button_presses_of(&self, window: Window) -> usize {
        self.button_presses
            .iter()
            .filter(|pressed| **pressed == window)
            .count()
    }

    /// Returns the X keycodes of the keys `window` received so far, in
    /// order.
    #[must_use]
    pub fn key_codes_pressed(&self, window: Window) -> Vec<u8> {
        self.key_presses
            .iter()
            .filter(|(pressed, _)| *pressed == window)
            .map(|(_, code)| *code)
            .collect()
    }

    /// Presses and lets go the key `keycode` through XTest, as Steam Input and
    /// xdotool do.
    ///
    /// `keycode` is an X keycode: evdev's plus 8.
    ///
    /// # Panics
    ///
    /// Panics if the X server refuses the request.
    pub fn emulate_key(&mut self, keycode: u8) {
        use x11rb::protocol::xtest::ConnectionExt as _;
        for kind in [
            x11rb::protocol::xproto::KEY_PRESS_EVENT,
            x11rb::protocol::xproto::KEY_RELEASE_EVENT,
        ] {
            self.connection
                .xtest_fake_input(kind, keycode, x11rb::CURRENT_TIME, self.root, 0, 0, 0)
                .expect("the request is sent");
        }
        self.connection.flush().expect("the requests are sent");
    }

    /// Moves the pointer to `(x, y)` on the X screen through XTest.
    ///
    /// # Panics
    ///
    /// Panics if the X server refuses the request.
    pub fn emulate_motion(&mut self, x: i16, y: i16) {
        use x11rb::protocol::xtest::ConnectionExt as _;
        self.connection
            .xtest_fake_input(
                x11rb::protocol::xproto::MOTION_NOTIFY_EVENT,
                0,
                x11rb::CURRENT_TIME,
                self.root,
                x,
                y,
                0,
            )
            .expect("the request is sent");
        self.connection.flush().expect("the request is sent");
    }

    /// Puts `text` on `selection`, owned by `window`, as an X program's
    /// copy does; [`Self::answer_while`] gives it to whoever pastes.
    ///
    /// # Panics
    ///
    /// Panics if the X server refuses the request.
    pub fn copy(&mut self, window: Window, selection: Selection, text: &str) {
        let selection = self.selection_atom(selection);
        self.connection
            .set_selection_owner(window, selection, x11rb::CURRENT_TIME)
            .expect("the request is sent");
        self.connection.flush().expect("the request is sent");
        self.copied.insert(selection, text.to_owned());
    }

    /// Returns the text on `selection` as UTF-8, pasted into `window`, if
    /// there is any, as an X program's paste does.
    ///
    /// # Panics
    ///
    /// Panics if the X server refuses a request, or does not answer in
    /// time.
    pub fn paste(&mut self, window: Window, selection: Selection) -> Option<String> {
        let selection = self.selection_atom(selection);
        let utf8 = self.atom(b"UTF8_STRING");
        let property = self.atom(b"VAHT_TEST_PASTE");
        self.pasted.remove(&window);
        self.connection
            .convert_selection(window, selection, utf8, property, x11rb::CURRENT_TIME)
            .expect("the request is sent");
        self.connection.flush().expect("the request is sent");
        let deadline = Instant::now() + PATIENCE;
        let answer = loop {
            if let Some(answer) = self.pasted.remove(&window) {
                break answer;
            }
            let left = deadline.saturating_duration_since(Instant::now());
            assert!(!left.is_zero(), "the paste was never answered");
            self.wait_for_events(left, None);
        };
        if answer == x11rb::NONE {
            return None;
        }
        let reply = self
            .connection
            .get_property(true, window, answer, AtomEnum::ANY, 0, u32::MAX / 4)
            .expect("the request is sent")
            .reply()
            .expect("the X server answers");
        Some(String::from_utf8(reply.value).expect("the selection is text"))
    }

    /// Runs `work` on its own thread, answering meanwhile whoever pastes
    /// what this program copied; returns what `work` returns.
    ///
    /// # Panics
    ///
    /// Panics if `work` panics.
    pub fn answer_while<T: Send>(&mut self, work: impl FnOnce() -> T + Send) -> T {
        let (done, finished) = nix::unistd::pipe().expect("the operating system can make a pipe");
        std::thread::scope(|scope| {
            let worker = scope.spawn(move || {
                let result = work();
                drop(finished);
                result
            });
            let deadline = Instant::now() + PATIENCE;
            while !is_closed(&done) {
                let left = deadline.saturating_duration_since(Instant::now());
                if left.is_zero() {
                    break;
                }
                self.wait_for_events(left, Some(done.as_fd()));
            }
            worker.join().expect("the work finishes")
        })
    }

    /// Returns the atom of `selection`.
    fn selection_atom(&self, selection: Selection) -> Atom {
        match selection {
            Selection::Clipboard => self.atom(b"CLIPBOARD"),
            Selection::Primary => AtomEnum::PRIMARY.into(),
        }
    }

    /// Answers `request`, for a selection this program owns: its types or
    /// its text, written where the requestor asked.
    fn answer_selection_request(&self, request: &SelectionRequestEvent) {
        let targets = self.atom(b"TARGETS");
        let utf8 = self.atom(b"UTF8_STRING");
        let text = self.copied.get(&request.selection);
        let property = if request.property == x11rb::NONE {
            request.target
        } else {
            request.property
        };
        let written = match text {
            Some(_) if request.target == targets => {
                let types = [targets, utf8, AtomEnum::STRING.into()];
                self.connection
                    .change_property32(
                        PropMode::REPLACE,
                        request.requestor,
                        property,
                        AtomEnum::ATOM,
                        &types,
                    )
                    .is_ok()
            }
            Some(text)
                if request.target == utf8 || request.target == u32::from(AtomEnum::STRING) =>
            {
                self.connection
                    .change_property8(
                        PropMode::REPLACE,
                        request.requestor,
                        property,
                        request.target,
                        text.as_bytes(),
                    )
                    .is_ok()
            }
            Some(_) | None => false,
        };
        let notify = SelectionNotifyEvent {
            response_type: x11rb::protocol::xproto::SELECTION_NOTIFY_EVENT,
            sequence: 0,
            time: request.time,
            requestor: request.requestor,
            selection: request.selection,
            target: request.target,
            property: if written { property } else { x11rb::NONE },
        };
        // vaht may have gone with the requestor; the paste is then moot.
        let _ = self
            .connection
            .send_event(false, request.requestor, EventMask::NO_EVENT, notify);
        let _ = self.connection.flush();
    }

    /// Creates a window covering `area`, all `color`, override-redirect or
    /// not; it hears structure and
    /// property changes.
    fn create(
        &self,
        area: ((i16, i16), (u16, u16)),
        color: [u8; 3],
        is_override_redirect: bool,
    ) -> Window {
        let ((x, y), (width, height)) = area;
        let window = self.connection.generate_id().expect("an id is free");
        let [red, green, blue] = color;
        let pixel = u32::from_be_bytes([0, red, green, blue]);
        let aux = CreateWindowAux::new()
            .background_pixel(pixel)
            .override_redirect(u32::from(is_override_redirect))
            .event_mask(
                EventMask::STRUCTURE_NOTIFY
                    | EventMask::PROPERTY_CHANGE
                    | EventMask::KEY_PRESS
                    | EventMask::BUTTON_PRESS
                    | EventMask::POINTER_MOTION,
            );
        self.connection
            .create_window(
                x11rb::COPY_DEPTH_FROM_PARENT,
                window,
                self.root,
                x,
                y,
                width,
                height,
                0,
                WindowClass::INPUT_OUTPUT,
                x11rb::COPY_FROM_PARENT,
                &aux,
            )
            .expect("the request is sent");
        window
    }

    /// Asks for `window` to take or drop the EWMH state `state`, such as
    /// `_NET_WM_STATE_SHADED`.
    ///
    /// # Panics
    ///
    /// Panics if the X server refuses the request.
    pub fn request_state(&mut self, window: Window, state: &str, change: StateChange) {
        let action = u32::from(change == StateChange::Add);
        let message = self.atom(b"_NET_WM_STATE");
        let state = self.atom(state.as_bytes());
        self.send_to_window_manager(window, message, [action, state, 0, 1, 0]);
    }

    /// Asks for the minimized `window` to be shown again (ICCCM's
    /// `WM_CHANGE_STATE`).
    ///
    /// # Panics
    ///
    /// Panics if the X server refuses the request.
    pub fn request_unminimize(&mut self, window: Window) {
        /// ICCCM's `NormalState`.
        const NORMAL: u32 = 1;
        let message = self.atom(b"WM_CHANGE_STATE");
        self.send_to_window_manager(window, message, [NORMAL, 0, 0, 0, 0]);
    }

    /// Asks for the desktop to be shown, or the windows again.
    ///
    /// # Panics
    ///
    /// Panics if the X server refuses the request.
    pub fn request_showing_desktop(&mut self, change: StateChange) {
        let message = self.atom(b"_NET_SHOWING_DESKTOP");
        let is_shown = u32::from(change == StateChange::Add);
        self.send_to_window_manager(self.root, message, [is_shown, 0, 0, 0, 0]);
    }

    /// Waits until `window` has the EWMH state `state`, or no longer has it,
    /// as `change` says.
    ///
    /// It returns whether it did in time.
    ///
    /// # Panics
    ///
    /// Panics if the X server does not answer.
    pub fn wait_for_state(&mut self, window: Window, state: &str, change: StateChange) -> bool {
        let property = self.atom(b"_NET_WM_STATE");
        let state = self.atom(state.as_bytes());
        let deadline = Instant::now() + PATIENCE;
        loop {
            let reply = self
                .connection
                .get_property(false, window, property, AtomEnum::ATOM, 0, 64)
                .expect("the request is sent")
                .reply()
                .expect("the X server answers");
            let has_state = reply
                .value32()
                .is_some_and(|mut atoms| atoms.any(|one| one == state));
            if has_state == (change == StateChange::Add) {
                return true;
            }
            if Instant::now() >= deadline {
                return false;
            }
            self.wait_for_events(deadline.saturating_duration_since(Instant::now()), None);
        }
    }

    /// Sends the window manager the client message `message` about `window`.
    fn send_to_window_manager(&self, window: Window, message: Atom, data: [u32; 5]) {
        let event = x11rb::protocol::xproto::ClientMessageEvent::new(32, window, message, data);
        self.connection
            .send_event(
                false,
                self.root,
                EventMask::SUBSTRUCTURE_REDIRECT | EventMask::SUBSTRUCTURE_NOTIFY,
                event,
            )
            .expect("the request is sent");
        self.connection.flush().expect("the request is sent");
    }

    /// Returns the atom `name`.
    fn atom(&self, name: &[u8]) -> u32 {
        self.connection
            .intern_atom(false, name)
            .expect("the request is sent")
            .reply()
            .expect("the X server answers")
            .atom
    }

    /// Waits up to `timeout` for the X server to send something (or `also` to
    /// be readable), then reads every event.
    ///
    /// It notes close requests, key presses and answers to pastes, and answers
    /// requests for what this program copied.
    fn wait_for_events(&mut self, timeout: Duration, also: Option<BorrowedFd<'_>>) {
        let millis = u16::try_from(timeout.as_millis()).unwrap_or(u16::MAX);
        let mut fds = vec![PollFd::new(
            self.connection.stream().as_fd(),
            PollFlags::POLLIN,
        )];
        fds.extend(also.map(|fd| PollFd::new(fd, PollFlags::POLLIN)));
        // An interrupted wait is a short one: what came is read below either way.
        let _ = poll(&mut fds, PollTimeout::from(millis));
        drop(fds);
        while let Some(event) = self
            .connection
            .poll_for_event()
            .expect("the connection holds")
        {
            #[expect(
                clippy::wildcard_enum_match_arm,
                reason = "of the X server's hundred events, a test hears six"
            )]
            match event {
                Event::ClientMessage(message)
                    if message.type_ == self.wm_protocols
                        && message.data.as_data32()[0] == self.wm_delete_window =>
                {
                    self.close_requests.push(message.window);
                }
                Event::ClientMessage(message)
                    if message.type_ == self.wm_protocols
                        && message.data.as_data32()[0] == self.sync_request =>
                {
                    let data = message.data.as_data32();
                    let value = Int64 {
                        hi: i32::from_ne_bytes(data[3].to_ne_bytes()),
                        lo: data[2],
                    };
                    self.repaint_requests.push((message.window, value));
                }
                Event::KeyPress(press) => self.key_presses.push((press.event, press.detail)),
                Event::ButtonPress(press) => self.button_presses.push(press.event),
                Event::SelectionRequest(request) => self.answer_selection_request(&request),
                Event::SelectionNotify(notify) => {
                    self.pasted.insert(notify.requestor, notify.property);
                }
                _ => {}
            }
        }
    }
}

/// Returns whether the pipe `reader` reads from was closed at its other end.
fn is_closed(reader: &OwnedFd) -> bool {
    let mut fds = [PollFd::new(reader.as_fd(), PollFlags::POLLIN)];
    poll(&mut fds, PollTimeout::ZERO).unwrap_or(0) > 0
}
