//! The client's side of a window: the only code that knows its protocol.
//!
//! A [`Toplevel`] translates both ways between the protocol and the window
//! manager's values: it reads a commit as a [`CommittedState`], and carries
//! out a [`RequestedState`] or an [`Ending`]. A toplevel is an xdg-shell
//! surface or an X11 window (through Xwayland); nothing outside this module
//! needs to know which (01 §4.1). The differences it hides: an X11 window
//! is told its position whenever it moves, its title and class are X
//! properties, and it is killed by the process its `_NET_WM_PID` names,
//! never by its connection's, which is Xwayland's.

use std::sync::PoisonError;
use std::time::Duration;

use nix::sys::signal::{self, Signal};
use nix::unistd::Pid;
use smithay::desktop::space::SpaceElement as _;
use smithay::desktop::{PopupManager, Window as SurfaceWindow, WindowSurface, WindowSurfaceType};
use smithay::output::Output;
use smithay::reexports::wayland_protocols::xdg::{
    decoration::zv1::server::zxdg_toplevel_decoration_v1, shell::server::xdg_toplevel,
};
use smithay::reexports::wayland_server::protocol::wl_buffer::WlBuffer;
use smithay::reexports::wayland_server::protocol::wl_surface::WlSurface;
use smithay::reexports::wayland_server::{DisplayHandle, Resource as _};
use smithay::utils::Serial;
use smithay::utils::{Logical, Physical, Point, Rectangle};
use smithay::wayland::compositor::{get_parent, with_states};
use smithay::wayland::seat::WaylandFocus as _;
use smithay::wayland::shell::PingError;
use smithay::wayland::shell::xdg::ShellClient;
use smithay::wayland::shell::xdg::dialog::ToplevelDialogHint;
use smithay::wayland::shell::xdg::{
    SurfaceCachedState, ToplevelCachedState, ToplevelSurface, XdgToplevelSurfaceData,
};
use smithay::wayland::xdg_toplevel_icon::ToplevelIconCachedState;
use smithay::wayland::xdg_toplevel_tag::XdgToplevelTagSurfaceData;
use smithay::xwayland::X11Surface;
use smithay::xwayland::xwm::PingError as X11PingError;

use crate::draw_prompt::DrawPrompt;
use crate::focus_target::FocusTarget;
use crate::outputs::Outputs;
use crate::scene::{SurfaceSnapshot, TreeLook};
use crate::window_manager::{
    Axes, ClientIcon, CommittedState, Edges, Ending, PlacementKind, RequestedState, SizeLimits,
    StackLayer, Visibility,
};
use crate::xwayland::WindowShape;

/// How a client names the window another is a dialog of.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum ParentLink {
    /// A Wayland toplevel, by its surface.
    Wayland(WlSurface),
    /// An X11 window, by its id.
    X11(u32),
}

/// The client's side of a window.
#[derive(Debug)]
pub(crate) struct Toplevel {
    /// Smithay's surface-agnostic window, which tracks the surface tree.
    window: SurfaceWindow,
    /// The icon picture last read, with the buffer it was read from, so an
    /// unchanged icon is not read again.
    read_icon: Option<(WlBuffer, vaht_ui::Icon)>,
    /// The area an X11 window was last told it covers, so it is told only
    /// when that changes.
    told_area: Option<Rectangle<i32, Logical>>,
    /// Where the X server last confirmed an X11 window's content is
    /// (`ConfigureNotify`).
    ///
    /// It may lag where vaht has put it while it moves (04 §8.2).
    confirmed_origin: Option<Point<i32, Logical>>,
    /// What shows of a Wayland window's surface tree, for the geometry and
    /// extent it was last worked out for.
    visible: std::cell::RefCell<Option<VisibleParts>>,
    /// Where the window it took the place of was, if it took one's.
    ///
    /// It is first placed there, not by the pointer.
    placement_hint: Option<Point<i32, Logical>>,
    /// Whether its X11 urgency hint was set when last read.
    was_urgent: bool,
    /// When its program is told to draw.
    pub(crate) draw_prompt: DrawPrompt,
}

/// The part of a Wayland window's surface tree that shows.
///
/// It is its window geometry, as a shape, if anything it draws lies outside
/// it.
#[derive(Debug)]
struct VisibleParts {
    /// The window geometry the shape was made for.
    geometry: Rectangle<i32, Logical>,
    /// The extent of the surface tree it was made for.
    extent: Rectangle<i32, Logical>,
    /// None where nothing lies outside the geometry.
    shape: Option<WindowShape>,
}

impl Toplevel {
    /// Wraps a new xdg-shell toplevel.
    pub(crate) fn from_xdg(surface: ToplevelSurface) -> Self {
        Self {
            window: SurfaceWindow::new_wayland_window(surface),
            read_icon: None,
            told_area: None,
            confirmed_origin: None,
            visible: std::cell::RefCell::default(),
            placement_hint: None,
            was_urgent: false,
            draw_prompt: DrawPrompt::default(),
        }
    }

    /// Wraps an X11 window that asked to be mapped.
    pub(crate) fn from_x11(surface: X11Surface) -> Self {
        Self {
            window: SurfaceWindow::new_x11_window(surface),
            read_icon: None,
            told_area: None,
            confirmed_origin: None,
            visible: std::cell::RefCell::default(),
            placement_hint: None,
            was_urgent: false,
            draw_prompt: DrawPrompt::default(),
        }
    }

    /// Returns the root surface of the window; an X11 window has none
    /// until Xwayland pairs it with one.
    pub(crate) fn wl_surface(&self) -> Option<WlSurface> {
        self.window.wl_surface().map(std::borrow::Cow::into_owned)
    }

    /// Returns whether `surface` is this window's root surface.
    pub(crate) fn has_surface(&self, surface: &WlSurface) -> bool {
        self.window
            .wl_surface()
            .is_some_and(|own| own.as_ref() == surface)
    }

    /// Notes that the X server has the window's content at `origin`.
    pub(crate) const fn confirm_position(&mut self, origin: Point<i32, Logical>) {
        self.confirmed_origin = Some(origin);
    }

    /// Returns where the client's surface is for the pointer.
    ///
    /// For an X11 window it is where the X server last confirmed it, so the
    /// pointer the window sees agrees with where it thinks it is; else, or
    /// before any confirmation, `placed`, where vaht put it.
    pub(crate) fn pointer_origin(&self, placed: Point<i32, Logical>) -> Point<i32, Logical> {
        self.x11().and(self.confirmed_origin).unwrap_or(placed)
    }

    /// Has the window first placed where `point` is, if there is one.
    ///
    /// `point` is the middle of the window it takes the place of.
    pub(crate) const fn place_near(&mut self, point: Option<Point<i32, Logical>>) {
        self.placement_hint = point;
    }

    /// Returns where the window is to be first placed, in place of the
    /// pointer, if it took another's place.
    pub(crate) const fn placement_hint(&self) -> Option<Point<i32, Logical>> {
        self.placement_hint
    }

    /// Returns the X11 side of the window, if it is an X11 window.
    pub(crate) fn x11(&self) -> Option<&X11Surface> {
        self.window.x11_surface()
    }

    /// Returns what gets the keyboard when the window has the focus.
    pub(crate) fn focus_target(&self) -> FocusTarget {
        match self.window.underlying_surface() {
            WindowSurface::Wayland(toplevel) => FocusTarget::Surface(toplevel.wl_surface().clone()),
            WindowSurface::X11(surface) => FocusTarget::X11(Box::new(surface.clone())),
        }
    }

    /// Returns what the client last committed; `read` reads the picture
    /// in a buffer, for an icon the client drew.
    pub(crate) fn committed_state(
        &mut self,
        read: impl FnOnce(&WlBuffer) -> Option<vaht_ui::Icon>,
    ) -> CommittedState {
        if let Some(surface) = self.x11() {
            // An X11 window's class is what Fluxbox and its rules match,
            // as a Wayland window's app id is.
            return CommittedState {
                title: surface.title(),
                app_id: surface.class(),
                app_id_alternate: surface.instance(),
                tag: String::new(),
                tag_description: String::new(),
                icon: None,
                geometry: self.window.geometry(),
                size_limits: self.size_limits(),
                is_self_decorated: surface.is_decorated(),
                answers_asked: false,
            };
        }
        let Some(root) = self.wl_surface() else {
            return CommittedState::default();
        };
        let (title, app_id) = self
            .with_attributes(|attributes| {
                (
                    attributes.title.clone().unwrap_or_default(),
                    attributes.app_id.clone().unwrap_or_default(),
                )
            })
            .unwrap_or_default();
        let (tag, tag_description) = with_states(&root, |states| {
            let data = states.data_map.get::<XdgToplevelTagSurfaceData>();
            let text = |text: Option<std::sync::Arc<str>>| {
                text.map_or_else(String::new, |text| text.to_string())
            };
            (
                text(data.and_then(XdgToplevelTagSurfaceData::tag)),
                text(data.and_then(XdgToplevelTagSurfaceData::description)),
            )
        });
        let (icon_name, icon_buffer) = with_states(&root, |states| {
            let mut cached = states.cached_state.get::<ToplevelIconCachedState>();
            let icon = cached.current();
            (
                // Wine's driver names its icons "" besides drawing them:
                // no name at all, so the picture shows.
                icon.icon_name()
                    .filter(|name| !name.is_empty())
                    .map(str::to_owned),
                Self::largest_buffer(icon.buffers()),
            )
        });
        // A name scales with the style, so it comes before a picture.
        let icon = match (icon_name, icon_buffer) {
            (Some(name), _) => Some(ClientIcon::Named(name)),
            (None, Some(buffer)) => self.icon_in(&buffer, read).map(ClientIcon::Pixels),
            (None, None) => None,
        };
        CommittedState {
            title,
            app_id,
            app_id_alternate: String::new(),
            tag,
            tag_description,
            icon,
            geometry: self.window.geometry(),
            size_limits: self.size_limits(),
            // A window that agreed with vaht to draw its own frame
            // (xdg-decoration's client side), or that never spoke of
            // decorations (no decoration object, which means it draws its
            // own: Wine's windows without a caption), gets none from vaht.
            is_self_decorated: self.xdg().is_some_and(|toplevel| {
                toplevel.with_committed_state(|state| {
                    matches!(
                        state.and_then(|state| state.decoration_mode),
                        None | Some(zxdg_toplevel_decoration_v1::Mode::ClientSide)
                    )
                })
            }),
            answers_asked: self.has_answered(),
        }
    }

    /// Returns whether its last commit followed its ack of the last configure sent.
    fn has_answered(&self) -> bool {
        let Some(xdg) = self.xdg() else {
            return false;
        };
        with_states(xdg.wl_surface(), |states| {
            let Some(role) = states.data_map.get::<XdgToplevelSurfaceData>() else {
                return false;
            };
            let role = role.lock().unwrap_or_else(PoisonError::into_inner);
            let committed = states
                .cached_state
                .get::<ToplevelCachedState>()
                .current()
                .last_acked
                .as_ref()
                .map(|configure| configure.serial);
            role.pending_configures().is_empty()
                && committed.is_some()
                && committed == role.last_acked.as_ref().map(|configure| configure.serial)
        })
    }

    /// Returns the picture in `buffer`: the one read before, if it is the
    /// same buffer, else what `read` reads now.
    fn icon_in(
        &mut self,
        buffer: &WlBuffer,
        read: impl FnOnce(&WlBuffer) -> Option<vaht_ui::Icon>,
    ) -> Option<vaht_ui::Icon> {
        if let Some((known, icon)) = &self.read_icon
            && known == buffer
        {
            return Some(icon.clone());
        }
        let icon = read(buffer)?;
        self.read_icon = Some((buffer.clone(), icon.clone()));
        Some(icon)
    }

    /// Returns the widest of a client's icon `buffers` (each with its
    /// scale), which reads best scaled down.
    fn largest_buffer(buffers: &[(WlBuffer, i32)]) -> Option<WlBuffer> {
        buffers
            .iter()
            .max_by_key(|(buffer, scale)| {
                // Only the description is read here, never the memory.
                let width =
                    smithay::wayland::shm::with_buffer_contents(buffer, |_, _, data| data.width)
                        .unwrap_or(0);
                (width, *scale)
            })
            .map(|(buffer, _)| buffer.clone())
    }

    /// Returns the surface under `point` (relative to the surface origin) and
    /// that surface's offset from the origin.
    pub(crate) fn surface_under(
        &self,
        point: Point<f64, Logical>,
    ) -> Option<(WlSurface, Point<i32, Logical>)> {
        self.window.surface_under(point, WindowSurfaceType::ALL)
    }

    /// Returns the shape a Wayland window shows through: its window geometry,
    /// if its surfaces draw anything outside it.
    ///
    /// That is a client's shadows, or a part of its interface that it laid out
    /// beyond the size it was given, as the compositors built on wlroots show
    /// it. None for a window all of whose surfaces are inside it, and for an
    /// X11 window, whose own shape is a different matter.
    pub(crate) fn geometry_shape(&self) -> Option<WindowShape> {
        if self.x11().is_some() {
            return None;
        }
        let geometry = self.window.geometry();
        let extent = self.window.bbox();
        let mut visible = self.visible.borrow_mut();
        if let Some(known) = visible.as_ref()
            && known.geometry == geometry
            && known.extent == extent
        {
            return known.shape.clone();
        }
        let shape = (geometry.size.w > 0 && geometry.size.h > 0 && !geometry.contains_rect(extent))
            .then(|| WindowShape::within(geometry));
        *visible = Some(VisibleParts {
            geometry,
            extent,
            shape: shape.clone(),
        });
        shape
    }

    /// Returns what the window's surfaces and popups cover, relative to its
    /// surface origin: where it may draw, its frame aside.
    pub(crate) fn drawn_extent(&self) -> Rectangle<i32, Logical> {
        self.window.bbox_with_popups()
    }

    /// Returns whether `surface`, found under the pointer, is one the window
    /// shows at `point` (relative to the surface origin).
    ///
    /// A popup always is, and a surface of the window's own tree is where its
    /// shape shows it.
    pub(crate) fn shows_surface_at(&self, surface: &WlSurface, point: Point<f64, Logical>) -> bool {
        let Some(shape) = self.geometry_shape() else {
            return true;
        };
        let root = self.wl_surface();
        let is_popup = root.is_some_and(|root| {
            let mut top = surface.clone();
            while let Some(parent) = get_parent(&top) {
                top = parent;
            }
            top != root
        });
        is_popup || shape.contains(point)
    }

    /// Takes the window's popups and, apart, its own surfaces, with the surface
    /// origin at `origin`, as `look` says.
    ///
    /// The popups may lie anywhere, the rest only show inside
    /// [`Toplevel::geometry_shape`].
    pub(crate) fn surface_snapshots(
        &self,
        origin: Point<i32, Physical>,
        look: TreeLook,
    ) -> (Vec<SurfaceSnapshot>, Vec<SurfaceSnapshot>) {
        match self.window.underlying_surface() {
            WindowSurface::Wayland(toplevel) => {
                let surface = toplevel.wl_surface();
                let popups = PopupManager::popups_for_surface(surface)
                    .flat_map(|(popup, popup_offset)| {
                        let offset = (self.window.geometry().loc + popup_offset
                            - popup.geometry().loc)
                            .to_physical_precise_round(look.scale);
                        SurfaceSnapshot::tree(popup.wl_surface(), origin + offset, look)
                    })
                    .collect();
                (popups, SurfaceSnapshot::tree(surface, origin, look))
            }
            WindowSurface::X11(surface) => (Vec::new(), Self::x11_snapshots(surface, origin, look)),
        }
    }

    /// Takes an X11 window's surfaces, as translucent as its program asks
    /// (`_NET_WM_WINDOW_OPACITY`) on top of `look`.
    pub(crate) fn x11_snapshots(
        surface: &X11Surface,
        origin: Point<i32, Physical>,
        mut look: TreeLook,
    ) -> Vec<SurfaceSnapshot> {
        let Some(root) = surface.wl_surface() else {
            return Vec::new();
        };
        if let Some(opacity) = surface.opacity() {
            #[expect(
                clippy::cast_possible_truncation,
                reason = "a fraction of one fits f32"
            )]
            let fraction = (f64::from(opacity) / f64::from(u32::MAX)) as f32;
            look.alpha *= fraction;
        }
        SurfaceSnapshot::tree(&root, origin, look)
    }

    /// Lets the client know a frame including it was shown on `output`.
    pub(crate) fn send_frame(&self, output: &Output, time: Duration) {
        self.window
            .send_frame(output, time, Some(Duration::ZERO), |_, _| {
                Some(output.clone())
            });
    }

    /// Tells the client which of `outputs` show its window, whose content
    /// covers `area` (global coordinates) with its surface at `origin`.
    pub(crate) fn enter_outputs(
        &self,
        outputs: &Outputs,
        area: Rectangle<i32, Logical>,
        origin: Point<i32, Logical>,
    ) {
        for output in outputs.iter() {
            match Outputs::geometry(output).intersection(area) {
                Some(mut overlap) => {
                    overlap.loc -= origin;
                    self.window.output_enter(output, overlap);
                }
                None => self.window.output_leave(output),
            }
        }
    }

    /// Tells a Wayland window, and its popups, to draw at `output`'s scale.
    ///
    /// That is the output it is mostly on; an X11 window draws at 1.
    pub(crate) fn tell_output_scale(&self, output: &Output) {
        if let Some(xdg) = self.xdg() {
            crate::protocols::tell_output_scale(xdg.wl_surface(), output);
        }
    }

    /// Updates what is known about the surface tree after a commit.
    pub(crate) fn on_commit(&self) {
        self.window.on_commit();
    }

    /// Returns whether its client waits for the first configure, before which
    /// it may not draw.
    pub(crate) fn is_unconfigured(&self) -> bool {
        self.xdg()
            .is_some_and(|xdg| !xdg.is_initial_configure_sent())
    }

    /// Sends the first configure, unless it was sent.
    pub(crate) fn configure_if_unconfigured(&self) {
        if let Some(xdg) = self.xdg()
            && self.is_unconfigured()
        {
            xdg.send_configure();
        }
    }

    /// Tells an X11 window that its content now covers `area` (global
    /// coordinates), unless it was told so last.
    ///
    /// An X11 program places its menus by where it thinks its window is. A
    /// Wayland window needs no telling.
    pub(crate) fn place(&mut self, area: Rectangle<i32, Logical>) {
        let Some(surface) = self.x11() else {
            return;
        };
        if self.told_area == Some(area) || area.size.w <= 0 || area.size.h <= 0 {
            return;
        }
        tracing::debug!(
            x_window = surface.window_id(),
            ?area,
            "an X11 window told where it is"
        );
        if let Err(error) = surface.configure(area) {
            tracing::debug!(%error, "an X11 window could not be told where it is");
            return;
        }
        self.told_area = Some(area);
    }

    /// [`Self::place`] for a window being resized by the pointer.
    ///
    /// A program that counts its repaints (`_NET_WM_SYNC_REQUEST`) is given
    /// its next size once it has drawn the last, so its edge shows no gap.
    fn place_paced(&mut self, area: Rectangle<i32, Logical>) {
        let Some(surface) = self.x11() else {
            return;
        };
        if self.told_area == Some(area) || area.size.w <= 0 || area.size.h <= 0 {
            return;
        }
        if let Err(error) = surface.configure_with_sync(area, None) {
            tracing::debug!(%error, "an X11 window could not be resized");
            return;
        }
        self.told_area = Some(area);
    }

    /// Tells an X11 window that its content is now at `location` (global coordinates).
    ///
    /// It is as big as it was last told, or as it is if it was never told: its
    /// size is changed only by asking ([`Self::request`]) and by answering its
    /// own asking ([`Self::answer`]).
    pub(crate) fn move_to(&mut self, location: Point<i32, Logical>) {
        let Some(surface) = self.x11() else {
            return;
        };
        let size = self
            .told_area
            .map_or_else(|| surface.geometry().size, |told| told.size);
        self.place(Rectangle::new(location, size));
    }

    /// Answers an X11 window that asked to cover an area: its content now
    /// covers `area`. X expects an answer even when nothing changes, so it
    /// is sent even if the window was told so last.
    pub(crate) fn answer(&mut self, area: Rectangle<i32, Logical>) {
        let Some(surface) = self.x11() else {
            return;
        };
        if let Err(error) = surface.configure(area) {
            tracing::debug!(%error, "an X11 window could not be configured");
            return;
        }
        self.told_area = Some(area);
    }

    /// Asks the client to make its window as `requested` says; an X11
    /// window's content is at `location` (global coordinates).
    pub(crate) fn request(&mut self, requested: &RequestedState, location: Point<i32, Logical>) {
        if let Some(surface) = self.x11().cloned() {
            Self::request_x11(&surface, requested);
            let size = requested.size.unwrap_or_else(|| surface.geometry().size);
            let area = Rectangle::new(location, size);
            if requested.is_resizing {
                self.place_paced(area);
            } else {
                self.place(area);
            }
            return;
        }
        let Some(xdg) = self.xdg() else {
            return;
        };
        let (maximized, fullscreen, tiled) = match requested.placement {
            PlacementKind::Floating => (false, false, [false; 4]),
            PlacementKind::Maximized(axes) => {
                let horizontal = matches!(axes, Axes::Horizontal | Axes::Both);
                let vertical = matches!(axes, Axes::Vertical | Axes::Both);
                (
                    axes == Axes::Both,
                    false,
                    [horizontal, horizontal, vertical, vertical],
                )
            }
            PlacementKind::Tiled => (false, false, [true; 4]),
            PlacementKind::Fullscreen => (false, true, [false; 4]),
        };
        let tiled_states = [
            xdg_toplevel::State::TiledLeft,
            xdg_toplevel::State::TiledRight,
            xdg_toplevel::State::TiledTop,
            xdg_toplevel::State::TiledBottom,
        ];
        xdg.with_pending_state(|state| {
            let mut set = |flag: xdg_toplevel::State, is_on: bool| {
                if is_on {
                    state.states.set(flag);
                } else {
                    state.states.unset(flag);
                }
            };
            set(xdg_toplevel::State::Maximized, maximized);
            set(xdg_toplevel::State::Fullscreen, fullscreen);
            for (flag, is_on) in tiled_states.into_iter().zip(tiled) {
                set(flag, is_on);
            }
            set(xdg_toplevel::State::Activated, requested.is_activated);
            set(xdg_toplevel::State::Resizing, requested.is_resizing);
            set(
                xdg_toplevel::State::Suspended,
                requested.visibility != Visibility::Shown,
            );
            let is_fixed = requested.edges == Edges::Fixed;
            for edge in [
                xdg_toplevel::State::ConstrainedLeft,
                xdg_toplevel::State::ConstrainedRight,
                xdg_toplevel::State::ConstrainedTop,
                xdg_toplevel::State::ConstrainedBottom,
            ] {
                if is_fixed {
                    state.states.set(edge);
                } else {
                    state.states.unset(edge);
                }
            }
            state.size = requested.size;
            state.bounds = requested.bounds;
        });
        self.send_configure_if_ready();
    }

    /// Tells an X11 window the states `requested` asks for: maximized,
    /// fullscreen, focused.
    fn request_x11(surface: &X11Surface, requested: &RequestedState) {
        let (maximized, fullscreen) = match requested.placement {
            PlacementKind::Maximized(axes) => (axes == Axes::Both, false),
            PlacementKind::Fullscreen => (false, true),
            PlacementKind::Floating | PlacementKind::Tiled => (false, false),
        };
        let standing = requested.standing;
        let results = [
            surface.set_maximized(maximized),
            surface.set_fullscreen(fullscreen),
            surface.set_activated(requested.is_activated),
            // EWMH's hidden is minimized, not merely out of sight.
            surface.set_hidden(requested.visibility == Visibility::Minimized),
            surface.set_shaded(standing.is_shaded),
            surface.set_sticky(standing.is_sticky),
            surface.set_demands_attention(standing.wants_attention),
            surface.set_above(standing.layer > StackLayer::Normal),
            surface.set_below(standing.layer < StackLayer::Normal),
        ];
        if let Some(Err(error)) = results.into_iter().find(Result::is_err) {
            tracing::debug!(%error, "an X11 window could not be told its state");
        }
    }

    /// Answers a request the window manager did not act on: xdg-shell
    /// requires a configure in reply even when nothing changes.
    pub(crate) fn acknowledge(&self) {
        self.send_configure_if_ready();
    }

    /// Ends the window as `ending` says.
    pub(crate) fn end(&self, ending: Ending, display: &DisplayHandle) {
        match (ending, self.window.underlying_surface()) {
            (Ending::Close, WindowSurface::Wayland(xdg)) => xdg.send_close(),
            (Ending::Close, WindowSurface::X11(surface)) => {
                if let Err(error) = surface.close() {
                    tracing::warn!(%error, "an X11 window could not be asked to close");
                }
            }
            (Ending::Kill, _) => self.kill_program(display),
        }
    }

    /// Pings the window's program; returns whether an answer is now awaited.
    ///
    /// Not every X11 program answers pings.
    pub(crate) fn ping(&self, serial: Serial) -> bool {
        match self.window.underlying_surface() {
            WindowSurface::Wayland(xdg) => matches!(
                xdg.client().send_ping(serial),
                Ok(()) | Err(PingError::PingAlreadyPending(_))
            ),
            WindowSurface::X11(surface) => matches!(
                surface.send_ping(serial.into()),
                Ok(()) | Err(X11PingError::PingAlreadyPending(_))
            ),
        }
    }

    /// Returns whether this is a window of `client`.
    pub(crate) fn is_of(&self, client: &ShellClient) -> bool {
        self.xdg().is_some_and(|xdg| xdg.client() == *client)
    }

    /// Notes whether its X11 urgency hint is set; returns whether that changed.
    pub(crate) fn take_urgency(&mut self, is_urgent: bool) -> bool {
        std::mem::replace(&mut self.was_urgent, is_urgent) != is_urgent
    }

    /// Returns the process that owns the window.
    ///
    /// For an X11 window it is the one its `_NET_WM_PID` names; for a Wayland
    /// window, the one the kernel says is at the other end of the client's
    /// socket.
    pub(crate) fn program(&self, display: &DisplayHandle) -> Option<i32> {
        if let Some(surface) = self.x11() {
            return surface.pid().and_then(|pid| i32::try_from(pid).ok());
        }
        let client = display.get_client(self.wl_surface()?.id()).ok()?;
        let credentials = client.get_credentials(display).ok()?;
        Some(credentials.pid)
    }

    /// Ends the window's program at once (SIGKILL), as Fluxbox's `Kill`
    /// does. A window of vaht's own is never killed.
    fn kill_program(&self, display: &DisplayHandle) {
        let Some(pid) = self.program(display) else {
            tracing::warn!("a window was not killed: which program owns it is unknown");
            return;
        };
        if pid <= 0 || u32::try_from(pid).is_ok_and(|pid| pid == std::process::id()) {
            tracing::warn!(pid, "not killing the program of a window of vaht's own");
            return;
        }
        tracing::info!(pid, "killing a window's program");
        if let Err(error) = signal::kill(Pid::from_raw(pid), Signal::SIGKILL) {
            tracing::warn!(%error, pid, "could not kill a window's program");
        }
    }

    /// Returns the content sizes the client accepts.
    fn size_limits(&self) -> SizeLimits {
        if let Some(surface) = self.x11() {
            return SizeLimits::from_client(
                surface.min_size().unwrap_or_default(),
                surface.max_size().unwrap_or_default(),
            );
        }
        let Some(root) = self.wl_surface() else {
            return SizeLimits::default();
        };
        with_states(&root, |states| {
            let mut cached = states.cached_state.get::<SurfaceCachedState>();
            let current = cached.current();
            SizeLimits::from_client(current.min_size, current.max_size)
        })
    }

    /// Sends pending changes, once the client has had its first configure;
    /// before that, they go out with it.
    fn send_configure_if_ready(&self) {
        if let Some(xdg) = self.xdg()
            && xdg.is_initial_configure_sent()
        {
            xdg.send_pending_configure();
        }
    }

    /// Returns the xdg-shell side of the window, if it is a Wayland window.
    fn xdg(&self) -> Option<&ToplevelSurface> {
        match self.window.underlying_surface() {
            WindowSurface::Wayland(toplevel) => Some(toplevel),
            WindowSurface::X11(_) => None,
        }
    }

    /// Returns the window the client says this one is a dialog of, and whether it is modal.
    ///
    /// For an xdg toplevel that is its parent and xdg-dialog hint, for an X11
    /// window its `WM_TRANSIENT_FOR` and modal state.
    pub(crate) fn family(&self) -> (Option<ParentLink>, bool) {
        if let Some(surface) = self.x11() {
            return (
                surface.is_transient_for().map(ParentLink::X11),
                surface.is_modal(),
            );
        }
        let Some(toplevel) = self.xdg() else {
            return (None, false);
        };
        let is_modal = self
            .with_attributes(|attributes| attributes.dialog_hint == ToplevelDialogHint::Modal)
            .unwrap_or(false);
        (toplevel.parent().map(ParentLink::Wayland), is_modal)
    }

    /// Returns whether `link` names this window.
    pub(crate) fn is_named_by(&self, link: &ParentLink) -> bool {
        match link {
            ParentLink::Wayland(surface) => self.has_surface(surface),
            ParentLink::X11(id) => self.x11().is_some_and(|surface| surface.window_id() == *id),
        }
    }

    /// Reads the toplevel's attributes (title, app id).
    fn with_attributes<T>(
        &self,
        read: impl FnOnce(&smithay::wayland::shell::xdg::XdgToplevelSurfaceRoleAttributes) -> T,
    ) -> Option<T> {
        let root = self.wl_surface()?;
        with_states(&root, |states| {
            states
                .data_map
                .get::<XdgToplevelSurfaceData>()
                .map(|attributes| {
                    read(
                        &attributes
                            .lock()
                            .expect("no thread panics while holding toplevel attributes"),
                    )
                })
        })
    }
}
