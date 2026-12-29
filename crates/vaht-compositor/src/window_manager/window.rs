//! One managed window as the window manager sees it.
//!
//! It has what its client committed, where it is and why, and what vaht asks
//! of the client.
//!
//! A [`Window`] is owned only by [`Windows`](super::windows::Windows);
//! everything else refers to it by its [`WindowId`], so a closed window can
//! never be reached through a stale reference (01 §1). It holds no protocol
//! object: the compositor gives it each [`CommittedState`] and carries out
//! the [`RequestedState`] it asks for.
//!
//! What vaht asks and what the client has are kept apart on purpose: a
//! client takes a moment to apply a new size, and need not apply it
//! exactly. Areas follow the committed size, and a resize keeps the edges
//! opposite the dragged ones still as each new size arrives
//! ([`ResizeAnchor`]).

mod alpha;
mod client;
mod edge_snap;
mod exemptions;
mod frame;
mod home;
mod placement;
mod resize;
mod titlebar_buttons;

use std::borrow::Cow;
use std::fmt;

use smithay::utils::{Logical, Point, Rectangle, Size};
use vaht_ui::style::Metrics;
use vaht_ui::{CornerRadii, Style, Typesetter};

pub(crate) use alpha::{AlphaChange, WindowAlpha};
pub(crate) use client::{
    ClientIcon, CommittedState, Edges, Ending, PlacementKind, ProgramTraits, RequestedState,
    Visibility, WindowRole, WindowStanding,
};
pub(crate) use edge_snap::EdgeSnap;
pub(crate) use exemptions::{Exemption, Exemptions};
pub(crate) use frame::{
    Frame, FrameGeometry, FramePart, FrameShape, GripSide, OuterLines, TitlebarButton, Urgency,
};
pub(crate) use home::Home;
pub(crate) use placement::{
    Area, Axes, Direction, FrameLook, OutputArea, Placement, SnapStep, TileCell,
};
pub(crate) use resize::{HorizontalEdge, ResizeAnchor, ResizeEdges, SizeLimits, VerticalEdge};
pub(crate) use titlebar_buttons::{TitlebarArrangement, TitlebarButtons};

use super::windows::StackLayer;
use super::workspaces::Workspace;
use crate::config::FocusStealing;
use crate::resources::{ResourceKind, ResourceLedger, Tracked};

/// Identifies a window for as long as vaht runs; never reused.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct WindowId(u64);

impl WindowId {
    /// Wraps a raw id.
    #[must_use]
    pub const fn new(id: u64) -> Self {
        Self(id)
    }

    /// Returns the raw id, as IPC reports it.
    #[must_use]
    pub const fn get(self) -> u64 {
        self.0
    }
}

impl fmt::Display for WindowId {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "{}", self.0)
    }
}

/// What dragging a window with the pointer does to it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum WindowDrag {
    /// Moves it.
    Move,
    /// Resizes it by dragging `edges`.
    Resize {
        /// The edges that follow the pointer.
        edges: ResizeEdges,
    },
}

/// Whether what is behind a window is blurred where its program asks.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum BlurPermission {
    /// It is.
    Allowed,
    /// It is not: a rule or the window menu refused it.
    Refused,
}

/// What the user has done to a window besides placing it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub(crate) struct WindowState {
    /// Hidden until restored.
    pub(crate) is_minimized: bool,
    /// Shown on every workspace.
    pub(crate) is_sticky: bool,
    /// Rolled up into its titlebar.
    pub(crate) is_shaded: bool,
    /// When it asked for attention it has not had, as a count of the asks;
    /// none when it wants none.
    pub(crate) attention: Option<u64>,
}

/// Whether vaht frames a window, as `toggle-frame` leaves it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) enum FrameChoice {
    /// Framed, unless fullscreen or drawing its own.
    #[default]
    Framed,
    /// Framed even when it draws its own (a rule's `frame = "full"`, as
    /// Fluxbox's `[Deco]` forces one), unless fullscreen.
    Forced,
    /// Never framed.
    Frameless,
}

/// How far the pointer must move, in pixels, before a drag of a window begins.
///
/// It is for a window that is not floating (maximized, tiled).
///
/// A click on its edge is no drag.
const DRAG_THRESHOLD: i32 = 4;

/// A drag of the window in progress.
#[derive(Debug, Clone, Copy, PartialEq)]
enum DragProgress {
    /// A press that may become a drag of a window that is not floating.
    ///
    /// The window is restored only once the pointer has moved: a click on its
    /// edge leaves it as it is.
    Pending {
        /// What the drag will be.
        drag: WindowDrag,
        /// Where the pointer was pressed.
        pointer: Point<f64, Logical>,
        /// How a resize will be shown.
        style: ResizeStyle,
    },
    /// A move, which began with the content's corner at `origin`.
    Move {
        /// Where the content's corner was when the move began.
        origin: Point<i32, Logical>,
    },
    /// A resize, or one just finished whose last size is still to arrive.
    Resize(ResizeAnchor),
    /// A resize shown as an outline: the client is asked for nothing until
    /// it ends, at `size`.
    Outline {
        /// The edges dragged, and the content area it began with.
        anchor: ResizeAnchor,
        /// The content size reached.
        size: Size<i32, Logical>,
    },
}

/// How a resize by hand is shown while it lasts.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ResizeStyle {
    /// The window itself takes each size the drag reaches.
    Live,
    /// An outline shows the size, which the window takes when the drag
    /// ends (Fluxbox's `opaqueResize: false`).
    Outline,
}

/// Whether a window's program answers when it is pinged.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Responsiveness {
    /// It has not been found to have stopped.
    Answering,
    /// It left a ping unanswered too long.
    Hung,
}

/// A managed window.
#[derive(Debug)]
pub(crate) struct Window {
    /// Its identity.
    id: WindowId,
    /// Whether vaht frames it.
    frame_choice: FrameChoice,
    /// What its client last committed.
    committed: CommittedState,
    /// What vaht asks of its client.
    requested: RequestedState,
    /// Whether `requested` changed since the compositor last took it.
    is_request_pending: bool,
    /// Where the top-left corner of its content is, in global coordinates.
    location: Point<i32, Logical>,
    /// What vaht draws around it.
    frame: Frame,
    /// The drag in progress, if any.
    drag: Option<DragProgress>,
    /// Where it is and why.
    placement: Placement,
    /// Minimized, sticky, shaded.
    state: WindowState,
    /// The workspace it is on; ignored while it is sticky.
    workspace: Workspace,
    /// Whether it still waits for its first place, which needs its size.
    awaits_placement: bool,
    /// What its program says of the kind of window it is.
    program_traits: ProgramTraits,
    /// The connector of the output its client asked to open on, if any.
    asked_output: Option<String>,
    /// Whether only the wallpaper shows through it where it is
    /// translucent, as a rule says.
    is_pseudo_transparent: bool,
    /// Whether what is behind it is blurred where its program asks; a rule
    /// or the window menu turns it off.
    blur: BlurPermission,
    /// Its opacity, as `set-alpha` set it; the settings' when none.
    alpha: Option<WindowAlpha>,
    /// Whether its program answers pings.
    responsiveness: Responsiveness,
    /// Its title, as `set-title` set it; its client's when none.
    title: Option<String>,
    /// Whether it may come forward when its program asks, as a rule says.
    focus_stealing: FocusStealing,
    /// What window it is a dialog of, if it is one.
    dialog: Option<Dialog>,
    /// What rules exempt it from.
    exemptions: Exemptions,
    /// Where it belongs, once the output it was on has gone.
    home: Option<Home>,
    /// Whether it has borders while maximized along both axes.
    maximized_borders: MaximizedBorders,
    /// Whether its frame has the style's handle.
    handle: FrameHandle,
    /// Counts the window while it exists.
    _tracked: Tracked,
}

/// What makes a window a dialog: the window it belongs to, and whether it
/// keeps the focus from that one.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Dialog {
    /// The window it is a dialog of (its transient parent).
    pub(crate) parent: WindowId,
    /// Whether it keeps the focus from its parent while shown (a modal
    /// dialog).
    pub(crate) is_modal: bool,
}

/// Whether a window's frame has the style's handle along its bottom.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum FrameHandle {
    /// The frame has it, as tall as the style says.
    Shown,
    /// The frame ends below the content.
    Hidden,
}

impl FrameHandle {
    /// Returns what the setting `handle` asks for.
    pub(crate) const fn of_setting(has_handle: bool) -> Self {
        if has_handle {
            Self::Shown
        } else {
            Self::Hidden
        }
    }

    /// Returns `metrics` as a frame with or without the handle is laid out.
    pub(crate) const fn applied_to(self, mut metrics: Metrics) -> Metrics {
        match self {
            Self::Shown => {}
            Self::Hidden => metrics.handle_height = 0,
        }
        metrics
    }
}

/// Whether a window has borders while it is maximized along both axes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum MaximizedBorders {
    /// The frame's lines stay.
    Shown,
    /// No lines along the outer edges, and square corners: the lines inside
    /// stay.
    Hidden,
}

impl MaximizedBorders {
    /// Returns what the setting `hide_outer_borders_when_maximized` asks for.
    pub(crate) const fn of_setting(hides: bool) -> Self {
        if hides { Self::Hidden } else { Self::Shown }
    }
}

impl Window {
    /// Creates the window `id` with `frame`, on `workspace`. It waits for
    /// its first place until its client commits a size.
    pub(crate) fn new(
        id: WindowId,
        frame: Frame,
        workspace: Workspace,
        ledger: &ResourceLedger,
    ) -> Self {
        Self {
            id,
            committed: CommittedState::default(),
            requested: RequestedState::default(),
            is_request_pending: false,
            location: Point::default(),
            frame,
            drag: None,
            placement: Placement::Floating,
            state: WindowState::default(),
            frame_choice: FrameChoice::Framed,
            workspace,
            awaits_placement: true,
            home: None,
            program_traits: ProgramTraits::default(),
            asked_output: None,
            is_pseudo_transparent: false,
            blur: BlurPermission::Allowed,
            alpha: None,
            title: None,
            responsiveness: Responsiveness::Answering,
            focus_stealing: FocusStealing::Default,
            dialog: None,
            exemptions: Exemptions::default(),
            maximized_borders: MaximizedBorders::Shown,
            handle: FrameHandle::Shown,
            _tracked: ledger.track(ResourceKind::Window),
        }
    }

    /// Returns the window's identity.
    pub(crate) const fn id(&self) -> WindowId {
        self.id
    }

    /// Returns its title: the one `set-title` gave it, else its client's.
    pub(crate) fn title(&self) -> &str {
        self.title.as_deref().unwrap_or(&self.committed.title)
    }

    /// Gives the window `title` in place of its client's, or with none its
    /// client's again.
    pub(crate) fn set_title(&mut self, title: Option<String>) {
        self.title = title;
        self.retitle_frame();
    }

    /// Returns the title as vaht shows it, which says if its program is hung.
    pub(crate) fn shown_title(&self) -> Cow<'_, str> {
        if self.is_unresponsive() {
            Cow::Owned(format!("{} (not responding)", self.title()))
        } else {
            Cow::Borrowed(self.title())
        }
    }

    /// Returns whether its program has stopped answering.
    pub(crate) const fn is_unresponsive(&self) -> bool {
        matches!(self.responsiveness, Responsiveness::Hung)
    }

    /// Sets whether its program is answering.
    pub(crate) fn set_responsiveness(&mut self, responsiveness: Responsiveness) {
        self.responsiveness = responsiveness;
        self.frame.set_responsiveness(responsiveness);
        self.retitle_frame();
    }

    /// Puts the title shown on the frame.
    fn retitle_frame(&mut self) {
        let shown = self.shown_title().into_owned();
        self.frame.set_title(&shown);
    }

    /// Returns the window's icon at `size` pixels, looked up in `store`.
    ///
    /// It is the one its client named or drew, else its application's.
    pub(crate) fn icon_in(
        &self,
        store: &mut vaht_ui::IconStore,
        size: u32,
    ) -> Option<vaht_ui::Icon> {
        match self.icon() {
            Some(ClientIcon::Named(name)) => store.named(name, size),
            Some(ClientIcon::Pixels(icon)) => Some(icon.clone()),
            None => None,
        }
        .or_else(|| store.app_icon(self.app_id(), size))
        .or_else(|| {
            let alternate = &self.committed.app_id_alternate;
            (alternate != self.app_id())
                .then(|| store.app_icon(alternate, size))
                .flatten()
        })
    }

    /// Returns the application id its client set.
    pub(crate) fn app_id(&self) -> &str {
        &self.committed.app_id
    }

    /// Returns the icon its client chose, if it chose one.
    pub(crate) const fn icon(&self) -> Option<&ClientIcon> {
        self.committed.icon.as_ref()
    }

    /// Returns where the content's top-left corner is.
    pub(crate) const fn location(&self) -> Point<i32, Logical> {
        self.location
    }

    /// Returns where the window is and why.
    pub(crate) const fn placement(&self) -> &Placement {
        &self.placement
    }

    /// Returns whether it is minimized, sticky or shaded.
    pub(crate) const fn state(&self) -> WindowState {
        self.state
    }

    /// Returns the workspace it is on (all of them, while sticky).
    pub(crate) const fn workspace(&self) -> Workspace {
        self.workspace
    }

    /// Returns the frame.
    pub(crate) const fn frame(&self) -> &Frame {
        &self.frame
    }

    /// Returns whether the window has had its first place.
    pub(crate) const fn is_placed(&self) -> bool {
        !self.awaits_placement
    }

    /// Returns whether the window may come forward when its program asks.
    pub(crate) const fn focus_stealing(&self) -> FocusStealing {
        self.focus_stealing
    }

    /// Says whether the window may come forward when its program asks.
    pub(crate) const fn set_focus_stealing(&mut self, focus_stealing: FocusStealing) {
        self.focus_stealing = focus_stealing;
    }

    /// Returns how opaque the window is drawn, 0.0 to 1.0.
    ///
    /// It is as `set-alpha` set it, else as `defaults` say, for whether it has
    /// focus.
    pub(crate) fn opacity(&self, defaults: WindowAlpha) -> f32 {
        f32::from(self.alpha(defaults)) / 255.0
    }

    /// Returns whether the window has the keyboard focus.
    pub(crate) fn is_focused(&self) -> bool {
        self.frame.state() == vaht_ui::WidgetState::Focused
    }

    /// Returns the window's opacity as [`Window::opacity`] does, 0 to 255.
    pub(crate) fn alpha(&self, defaults: WindowAlpha) -> u8 {
        self.alpha.unwrap_or(defaults).shown(self.is_focused())
    }

    /// Changes the window's opacity as `change` says, from what it is with
    /// `defaults`.
    pub(crate) fn change_alpha(&mut self, change: AlphaChange, defaults: WindowAlpha) {
        self.alpha = change.applied(self.alpha.unwrap_or(defaults));
    }

    /// Returns whether what is behind the window is blurred where its program
    /// asks for that.
    pub(crate) const fn is_blur_allowed(&self) -> bool {
        matches!(self.blur, BlurPermission::Allowed)
    }

    /// Returns whether only the wallpaper shows through the window where it
    /// is translucent, not the windows below it.
    pub(crate) const fn is_pseudo_transparent(&self) -> bool {
        self.is_pseudo_transparent
    }

    /// Returns whether the window still waits for its first place and has
    /// a size to choose it by.
    pub(crate) fn is_ready_for_placement(&self) -> bool {
        self.awaits_placement && !self.committed.geometry.size.is_empty()
    }

    /// Notes what its program says of the kind of window it is, before it is placed.
    pub(crate) fn set_program_traits(&mut self, traits: ProgramTraits) {
        self.program_traits = traits;
    }

    /// Returns its program's name for which of its windows it is; empty for none.
    pub(crate) fn tag(&self) -> &str {
        &self.committed.tag
    }

    /// Returns what its program says the window is for; empty for nothing.
    pub(crate) fn tag_description(&self) -> &str {
        &self.committed.tag_description
    }

    /// Returns what its program says of the kind of window it is.
    pub(crate) const fn program_traits(&self) -> ProgramTraits {
        self.program_traits
    }

    /// Notes that its client asks to open on the output `connector`.
    pub(crate) fn ask_output(&mut self, connector: &str) {
        self.asked_output = Some(connector.to_owned());
    }

    /// Returns the connector of the output its client asked to open on.
    pub(crate) fn asked_output(&self) -> Option<&str> {
        self.asked_output.as_deref()
    }

    /// Returns whether the window is shown while `current` is.
    pub(crate) fn is_shown_on(&self, current: Workspace) -> bool {
        !self.state.is_minimized && (self.state.is_sticky || self.workspace == current)
    }

    /// Returns whether vaht draws a frame around it.
    ///
    /// It does not while fullscreen, nor around a window that draws its own
    /// and asks for none.
    pub(crate) const fn has_frame(&self) -> bool {
        self.is_framed_when(&self.placement)
    }

    /// Returns whether it has a frame when placed as `placement`.
    const fn is_framed_when(&self, placement: &Placement) -> bool {
        !placement.is_fullscreen()
            && match self.frame_choice {
                FrameChoice::Forced => true,
                FrameChoice::Framed => !self.committed.is_self_decorated,
                FrameChoice::Frameless => false,
            }
    }

    /// Returns the sizes and outer lines of the window's frame when placed as `placement`.
    ///
    /// It is the style's own or, if the window is maximized along both axes
    /// and its borders are hidden then, with no lines along its outer edges
    /// and square corners.
    fn drawn_sizes(&self, placement: &Placement) -> (Metrics, OuterLines) {
        let metrics = self.handle.applied_to(self.frame.look().metrics);
        if self.maximized_borders == MaximizedBorders::Hidden && placement.is_fully_maximized() {
            (
                Metrics {
                    frame_corners: CornerRadii::SQUARE,
                    ..metrics
                },
                OuterLines::Hidden,
            )
        } else {
            (metrics, OuterLines::Shown)
        }
    }

    /// Hides the borders of the window while it is maximized along both axes,
    /// or shows them.
    ///
    /// The window is placed again for it to take effect.
    pub(crate) const fn set_maximized_borders(&mut self, borders: MaximizedBorders) {
        self.maximized_borders = borders;
    }

    /// Returns where its content goes when its frame (if it has one when
    /// placed as `placement`) covers `outer`.
    fn content_within(&self, outer: Area, placement: &Placement) -> Area {
        if self.is_framed_when(placement) {
            let (metrics, outer_lines) = self.drawn_sizes(placement);
            FrameGeometry::content_within(outer, metrics, outer_lines)
        } else {
            outer
        }
    }

    /// Returns whether its content is shown: not while shaded.
    pub(crate) const fn shows_content(&self) -> bool {
        !self.state.is_shaded
    }

    /// Returns the area the window's content covers, in global coordinates.
    pub(crate) fn content_area(&self) -> Rectangle<i32, Logical> {
        Rectangle::new(self.location, self.committed.geometry.size)
    }

    /// Returns the area the window covers on screen, frame included.
    pub(crate) fn outer_area(&self) -> Area {
        if self.has_frame() {
            self.frame_geometry().outer
        } else {
            self.content_area()
        }
    }

    /// Returns where each part of the frame goes.
    ///
    /// A shaded window's frame closes up beneath its titlebar.
    pub(crate) fn frame_geometry(&self) -> FrameGeometry {
        let shape = if self.shows_content() {
            FrameShape::Open
        } else {
            FrameShape::Shaded
        };
        let (metrics, outer_lines) = self.drawn_sizes(&self.placement);
        FrameGeometry::around(self.content_area(), metrics, shape, outer_lines)
    }

    /// Returns where the client's surface is drawn.
    ///
    /// It is the content location, moved by the margin a client-side shadow
    /// adds around its content.
    pub(crate) fn surface_origin(&self) -> Point<i32, Logical> {
        self.location - self.committed.geometry.loc
    }

    /// Returns whether a titlebar button is at global `location`.
    pub(crate) fn has_titlebar_button_at(&self, location: Point<f64, Logical>) -> bool {
        self.frame.has_button_at(self.titlebar_point(location))
    }

    /// Brings the window up to date with what its client committed.
    ///
    /// That is its title, its size, and its position while a resize keeps
    /// edges still.
    ///
    /// Returns whether anything but what its client drew may show differently.
    pub(crate) fn commit(&mut self, committed: CommittedState) -> bool {
        let is_changed = self.drag.is_some() || self.committed != committed;
        self.committed = committed;
        self.take_clients_size();
        self.retitle_frame();
        if let Some(DragProgress::Resize(anchor)) = self.drag {
            let size = self.committed.geometry.size;
            self.location = anchor.edges.anchored_location(anchor.initial, size);
            // A client that answers with the size it had has nothing more to send.
            if anchor
                .finishing_from
                .is_some_and(|before| before != self.committed.geometry.size || self.is_answer())
            {
                self.drag = None;
            }
        }
        is_changed
    }

    /// Returns whether the last commit answers all that has been asked of the client.
    const fn is_answer(&self) -> bool {
        self.committed.answers_asked && !self.is_request_pending
    }

    /// Asks a floating window from now on for the size its client answered with.
    ///
    /// A client may choose another size than the one asked, as one keeping an
    /// aspect ratio does, or change size by itself. Asking again for the old
    /// one, as every later configure would, undoes that. A window that fills
    /// an area goes on being asked for the area.
    fn take_clients_size(&mut self) {
        let size = self.committed.geometry.size;
        if self.placement == Placement::Floating
            && self.is_answer()
            && self.requested.size.is_some()
            && !size.is_empty()
        {
            self.requested.size = Some(size);
        }
    }

    /// Tells its client the room for a window on the output whose free area is `usable`.
    pub(crate) fn fit_within(&mut self, usable: Area) {
        let room = self.content_within(usable, &Placement::Floating).size;
        self.request(|requested| requested.bounds = Some(room));
    }

    /// Tells its client whether it is in sight and where it stands.
    ///
    /// `current` is the workspace shown, and `layer` the window's.
    pub(crate) fn report_standing(&mut self, current: Workspace, layer: StackLayer) {
        let visibility = if self.state.is_minimized {
            Visibility::Minimized
        } else if !self.is_shown_on(current) {
            Visibility::OnAnotherWorkspace
        } else if self.state.is_shaded {
            Visibility::Shaded
        } else {
            Visibility::Shown
        };
        let standing = WindowStanding {
            is_shaded: self.state.is_shaded,
            is_sticky: self.state.is_sticky,
            wants_attention: self.state.attention.is_some(),
            layer,
        };
        let edges = if self.placement.is_fullscreen() {
            Edges::Fixed
        } else {
            Edges::Free
        };
        self.request(|requested| {
            requested.edges = edges;
            requested.visibility = visibility;
            requested.standing = standing;
        });
    }

    /// Shows the window as focused or not, and tells its client.
    pub(crate) fn set_focused(&mut self, is_focused: bool) {
        self.frame.set_focused(is_focused);
        self.request(|requested| requested.is_activated = is_focused);
    }

    /// Lays the titlebar's buttons out as `buttons`.
    pub(crate) fn set_titlebar_buttons(&mut self, buttons: &TitlebarButtons) {
        self.frame.set_buttons(buttons);
    }

    /// Marks the frame for painting again.
    pub(crate) fn invalidate_frame(&mut self) {
        self.frame.invalidate();
    }

    /// Returns the workspace whose styles the window takes: its own, or for
    /// one on every workspace, `current`, the one shown.
    pub(crate) const fn styled_workspace(&self, current: Workspace) -> Workspace {
        if self.state.is_sticky {
            current
        } else {
            self.workspace
        }
    }

    /// Draws and sizes the frame as `look`, if it is not so already.
    pub(crate) fn adopt_look(&mut self, look: FrameLook) {
        self.frame.adopt(look);
    }

    /// Gives its frame the style's handle, or leaves it out; returns
    /// whether that changed.
    pub(crate) fn set_handle(&mut self, handle: FrameHandle) -> bool {
        let has_changed = self.handle != handle;
        if has_changed {
            self.handle = handle;
            self.invalidate_frame();
        }
        has_changed
    }

    /// Paints the frame if anything changed.
    pub(crate) fn paint_frame(&mut self, style: &Style, typesetter: &mut Typesetter) {
        // Its maximize button is a restore button while the window fills the
        // usable area; read here, where every placement change has landed.
        self.frame
            .set_maximized(self.placement.is_fully_maximized());
        self.frame.set_sticky(self.state.is_sticky);
        self.frame.set_shaded(self.state.is_shaded);
        let geometry = self.frame_geometry();
        self.frame.paint(&geometry, style, typesetter);
    }

    /// Shows its icon at `size` pixels, looked up in `store`, on its titlebar.
    ///
    /// It shows none if `store` is none, or no icon is found.
    pub(crate) fn show_frame_icon(&mut self, store: Option<&mut vaht_ui::IconStore>, size: u32) {
        let icon = store.and_then(|store| self.icon_in(store, size));
        self.frame.set_icon(icon);
    }

    /// Holds down the titlebar button at global `location`, if there is one
    /// there; returns whether there was.
    pub(crate) fn press_titlebar_button(&mut self, location: Point<f64, Logical>) -> bool {
        let point = self.titlebar_point(location);
        self.frame.press_button(point)
    }

    /// Notes the pointer at global `location` (none: off the titlebar);
    /// returns whether a button's look changed.
    pub(crate) fn hover_titlebar_button(&mut self, location: Option<Point<f64, Logical>>) -> bool {
        let point = location.map(|location| self.titlebar_point(location));
        self.frame.hover_button(point)
    }

    /// Lets go of the held titlebar button with the pointer at global
    /// `location`; returns the button if that clicks it.
    pub(crate) fn release_titlebar_button(
        &mut self,
        location: Point<f64, Logical>,
    ) -> Option<TitlebarButton> {
        let point = self.titlebar_point(location);
        self.frame.release_button(point)
    }

    /// Puts the window where it first goes: its frame at `outer`. If that
    /// is not its size, the client is asked for the content size that fits.
    pub(crate) fn place_initially(&mut self, outer: Area, look: FrameLook) {
        self.adopt_look(look);
        let content = self.content_within(outer, &self.placement);
        self.location = content.loc;
        if content.size != self.content_area().size {
            self.request_size(content.size);
        }
        self.awaits_placement = false;
        tracing::debug!(window = %self.id, area = ?outer, "placed first");
    }

    /// Places the window so on `output`: moves it, and asks the client for
    /// the size and to show the placement. A drag in progress ends: the window
    /// is no longer the user's to drag.
    pub(crate) fn place(&mut self, placement: Placement, output: OutputArea) {
        let current = self.outer_area();
        let outer = match placement {
            Placement::Floating => self.placement.restore_area(current),
            Placement::Maximized { .. }
            | Placement::Tiled { .. }
            | Placement::Fullscreen { .. } => placement.area(current, output.usable, output.whole),
        };
        self.adopt_look(output.look);
        let content = self.content_within(outer, &placement);
        tracing::debug!(window = %self.id, ?placement, "placed");
        self.drag = None;
        self.location = content.loc;
        self.request(|requested| {
            requested.placement = placement.kind();
            requested.is_resizing = false;
        });
        self.placement = placement;
        self.request_size(content.size);
    }

    /// Marks it as wanting attention, as of the ask numbered `asked`.
    pub(crate) fn want_attention(&mut self, asked: u64) {
        self.state.attention = Some(asked);
        self.frame.set_urgency(Urgency::Wanting);
    }

    /// Takes the mark off: it has had attention, or no longer wants it.
    pub(crate) fn attend(&mut self) {
        self.state.attention = None;
        self.frame.set_urgency(Urgency::Calm);
    }

    /// Minimizes the window, or restores it.
    pub(crate) const fn set_minimized(&mut self, is_minimized: bool) {
        self.state.is_minimized = is_minimized;
    }

    /// Shows the window on every workspace, or only its own.
    pub(crate) const fn set_sticky(&mut self, is_sticky: bool) {
        self.state.is_sticky = is_sticky;
    }

    /// Lets what is behind the window be blurred where its program asks, or
    /// not.
    pub(crate) const fn set_blur_allowed(&mut self, is_blur_allowed: bool) {
        self.blur = if is_blur_allowed {
            BlurPermission::Allowed
        } else {
            BlurPermission::Refused
        };
    }

    /// Lets only the wallpaper show through the window where it is
    /// translucent, or the windows below it too.
    pub(crate) const fn set_pseudo_transparent(&mut self, is_pseudo_transparent: bool) {
        self.is_pseudo_transparent = is_pseudo_transparent;
    }

    /// Returns the window it is a dialog of, if any.
    pub(crate) fn parent(&self) -> Option<WindowId> {
        self.dialog.map(|dialog| dialog.parent)
    }

    /// Returns whether it is a modal dialog of its parent.
    pub(crate) fn is_modal(&self) -> bool {
        self.dialog.is_some_and(|dialog| dialog.is_modal)
    }

    /// Returns what window it is a dialog of, if it is one.
    pub(crate) const fn dialog(&self) -> Option<Dialog> {
        self.dialog
    }

    /// Makes the window `dialog`, or with `None` a window of its own.
    pub(crate) const fn set_dialog(&mut self, dialog: Option<Dialog>) {
        self.dialog = dialog;
    }

    /// Returns whether a rule exempts it from `exemption`.
    pub(crate) const fn is_exempt(&self, exemption: Exemption) -> bool {
        self.exemptions.has(exemption)
    }

    /// Exempts it from `exemption` if `is_exempt`, or not.
    pub(crate) const fn set_exempt(&mut self, exemption: Exemption, is_exempt: bool) {
        self.exemptions = self.exemptions.with(exemption, is_exempt);
    }

    /// Gives it the opacities `alpha`, as a rule says.
    pub(crate) const fn set_alpha(&mut self, alpha: WindowAlpha) {
        self.alpha = Some(alpha);
    }

    /// Frames the window, even if it draws its own, or with `false` not.
    ///
    /// It does so whatever it was before: as a rule says.
    pub(crate) fn set_framed(&mut self, is_framed: bool) {
        let choice = if is_framed {
            FrameChoice::Forced
        } else {
            FrameChoice::Frameless
        };
        if self.frame_choice != choice {
            self.frame_choice = choice;
            self.invalidate_frame();
        }
    }

    /// Returns the content sizes its resizing by hand is held to: its
    /// client's, unless a rule exempts it.
    fn size_limits(&self) -> SizeLimits {
        if self.is_exempt(Exemption::SizeHints) {
            SizeLimits::default()
        } else {
            self.committed.size_limits
        }
    }

    /// Rolls the window up into its titlebar, or down again.
    pub(crate) const fn set_shaded(&mut self, is_shaded: bool) {
        self.state.is_shaded = is_shaded;
    }

    /// Takes the window's frame away if it shows one, or gives it one if it
    /// shows none (`toggle-frame`).
    ///
    /// It does so even if the window draws its own.
    pub(crate) fn toggle_frame(&mut self) {
        self.frame_choice = if self.is_framed_when(&Placement::Floating) {
            FrameChoice::Frameless
        } else {
            FrameChoice::Forced
        };
        self.invalidate_frame();
    }

    /// Puts the window on `workspace`.
    pub(crate) const fn move_to_workspace(&mut self, workspace: Workspace) {
        self.workspace = workspace;
    }

    /// Returns where it belongs, once the output it was on has gone.
    pub(crate) const fn home(&self) -> Option<&Home> {
        self.home.as_ref()
    }

    /// Sets where it belongs, once the output it was on has gone; none when
    /// it is placed by the person.
    pub(crate) fn set_home(&mut self, home: Option<Home>) {
        self.home = home;
    }

    /// Moves the window by `delta`, however it is placed: the output it is
    /// on moved.
    pub(crate) fn translate_by(&mut self, delta: Point<i32, Logical>) {
        self.location += delta;
    }

    /// Moves the window by `delta`, as a floating window.
    pub(crate) fn move_by(&mut self, delta: Point<i32, Logical>) {
        self.float(None);
        self.location += delta;
    }

    /// Asks the client to make the content `size`, as a floating window,
    /// brought within the sizes it accepts.
    ///
    /// A window asked to be smaller than its client's minimum would be drawn
    /// wrongly, as it draws more than it was given.
    pub(crate) fn resize_to(&mut self, size: Size<i32, Logical>) {
        self.float(None);
        let limits = self.size_limits();
        self.request_size(limits.clamp(size.w, size.h));
    }

    /// Starts `drag` with the pointer at `pointer`. A maximized or tiled
    /// window floats first: for a move, at its floating size under the
    /// pointer.
    pub(crate) fn begin_drag(
        &mut self,
        drag: WindowDrag,
        pointer: Point<f64, Logical>,
        style: ResizeStyle,
    ) {
        // A fullscreen window's edges are fixed; moving it still restores it.
        if self.placement.is_fullscreen() && matches!(drag, WindowDrag::Resize { .. }) {
            return;
        }
        if self.placement == Placement::Floating {
            self.start_drag(drag, pointer, style);
        } else {
            // Restoring the window waits for the pointer to move.
            self.drag = Some(DragProgress::Pending {
                drag,
                pointer,
                style,
            });
        }
    }

    /// Starts the drag the pointer, pressed at `pointer`, has begun.
    fn start_drag(&mut self, drag: WindowDrag, pointer: Point<f64, Logical>, style: ResizeStyle) {
        match drag {
            WindowDrag::Move => {
                self.float(Some(pointer));
                self.drag = Some(DragProgress::Move {
                    origin: self.location,
                });
            }
            WindowDrag::Resize { edges } => {
                self.float(None);
                let anchor = ResizeAnchor {
                    edges,
                    initial: self.content_area(),
                    finishing_from: None,
                };
                match style {
                    ResizeStyle::Live => {
                        self.drag = Some(DragProgress::Resize(anchor));
                        self.request(|requested| requested.is_resizing = true);
                    }
                    ResizeStyle::Outline => {
                        self.drag = Some(DragProgress::Outline {
                            anchor,
                            size: anchor.initial.size,
                        });
                    }
                }
            }
        }
    }

    /// Returns where the frame would be if an outline resize ended now;
    /// none unless one is in progress.
    pub(crate) fn outline(&self) -> Option<Area> {
        let Some(DragProgress::Outline { anchor, size }) = self.drag else {
            return None;
        };
        let location = anchor.edges.anchored_location(anchor.initial, size);
        let content = Rectangle::new(location, size);
        Some(if self.has_frame() {
            FrameGeometry::around(
                content,
                self.drawn_sizes(&Placement::Floating).0,
                FrameShape::Open,
                OuterLines::Shown,
            )
            .outer
        } else {
            content
        })
    }

    /// Follows the drag in progress after the pointer moved `delta` since it began.
    ///
    /// It moves the window, its edges snapping as `snap` says, or asks the
    /// client for the size the resize has reached.
    pub(crate) fn follow_drag(&mut self, delta: Point<i32, Logical>, snap: &EdgeSnap) {
        if let Some(DragProgress::Pending {
            drag,
            pointer,
            style,
        }) = self.drag
        {
            if delta.x.abs().max(delta.y.abs()) < DRAG_THRESHOLD {
                return;
            }
            self.drag = None;
            self.start_drag(drag, pointer, style);
        }
        match self.drag {
            Some(DragProgress::Move { origin }) => {
                let outer = self.outer_area();
                let moved = origin + delta;
                let moved_outer = Rectangle::new(outer.loc + (moved - self.location), outer.size);
                self.location = moved + (snap.snap(moved_outer) - moved_outer.loc);
            }
            Some(DragProgress::Resize(anchor)) if anchor.finishing_from.is_none() => {
                let limits = self.size_limits();
                self.request_size(anchor.edges.resize(anchor.initial.size, delta, limits));
            }
            Some(DragProgress::Outline { anchor, .. }) => {
                let limits = self.size_limits();
                let size = anchor.edges.resize(anchor.initial.size, delta, limits);
                self.drag = Some(DragProgress::Outline { anchor, size });
            }
            Some(DragProgress::Resize(_) | DragProgress::Pending { .. }) | None => {}
        }
    }

    /// Returns whether the window is being moved by hand.
    pub(crate) const fn is_moving(&self) -> bool {
        matches!(self.drag, Some(DragProgress::Move { .. }))
    }

    /// Ends a move, putting the window back where it began.
    pub(crate) fn cancel_move(&mut self) {
        if let Some(DragProgress::Move { origin }) = self.drag {
            self.location = origin;
            self.drag = None;
        }
    }

    /// Ends the drag in progress; a resize's last size from the client is
    /// still anchored when it arrives.
    pub(crate) fn end_drag(&mut self) {
        match &mut self.drag {
            Some(DragProgress::Move { .. } | DragProgress::Pending { .. }) => self.drag = None,
            Some(DragProgress::Resize(anchor)) => {
                let (before, asked) = (self.committed.geometry.size, self.requested.size);
                if asked.is_none_or(|asked| asked == before) {
                    // Nothing is left to arrive.
                    self.drag = None;
                } else {
                    anchor.finishing_from = Some(before);
                }
                self.request(|requested| requested.is_resizing = false);
            }
            Some(DragProgress::Outline { anchor, size }) => {
                let (anchor, size) = (*anchor, *size);
                if size == anchor.initial.size {
                    self.drag = None;
                } else {
                    // The size arrives as a live resize's last one does.
                    self.drag = Some(DragProgress::Resize(ResizeAnchor {
                        finishing_from: Some(self.committed.geometry.size),
                        ..anchor
                    }));
                    self.request_size(size);
                }
            }
            None => {}
        }
    }

    /// Returns what vaht asks of the client, if that changed since it was
    /// last taken: the compositor carries it out.
    pub(crate) const fn take_request(&mut self) -> Option<RequestedState> {
        if self.is_request_pending {
            self.is_request_pending = false;
            Some(self.requested)
        } else {
            None
        }
    }

    /// Makes the window float where it is, so it can be moved or resized by
    /// hand. For a move with the pointer at `pointer`, a window that was
    /// maximized or tiled goes back to its floating size, the pointer at
    /// the same place across it, and as far below its top as it was, or, if
    /// that is below the smaller window, at the same fraction of its height:
    /// grabbed by its titlebar, a window keeps its top; grabbed anywhere
    /// lower (Alt and a drag), it must not leave the pointer beneath it.
    fn float(&mut self, pointer: Option<Point<f64, Logical>>) {
        if self.placement == Placement::Floating {
            return;
        }
        let current = self.outer_area();
        let outer = match pointer {
            Some(pointer) => {
                let restore = self.placement.restore_area(current);
                let across = (pointer.x - f64::from(current.loc.x)) / f64::from(current.size.w);
                let down = (pointer.y - f64::from(current.loc.y)).max(0.0);
                let offset_down = if down < f64::from(restore.size.h) {
                    down
                } else {
                    down / f64::from(current.size.h) * f64::from(restore.size.h)
                };
                #[expect(
                    clippy::cast_possible_truncation,
                    reason = "an offset within a window's width fits in i32"
                )]
                let offset = (across * f64::from(restore.size.w)).round() as i32;
                #[expect(
                    clippy::cast_possible_truncation,
                    reason = "an offset within a window's height fits in i32"
                )]
                let offset_down = offset_down.round() as i32;
                #[expect(
                    clippy::cast_possible_truncation,
                    reason = "pointer coordinates fit in i32"
                )]
                let (left, top) = (
                    pointer.x.round() as i32 - offset,
                    pointer.y.round() as i32 - offset_down,
                );
                Rectangle::new((left, top).into(), restore.size)
            }
            None => current,
        };
        let content = self.content_within(outer, &Placement::Floating);
        self.placement = Placement::Floating;
        self.location = content.loc;
        self.request(|requested| requested.placement = PlacementKind::Floating);
        self.request_size(content.size);
    }

    /// Changes what vaht asks of the client; it is sent if that changed.
    fn request(&mut self, change: impl FnOnce(&mut RequestedState)) {
        let before = self.requested;
        change(&mut self.requested);
        self.is_request_pending |= self.requested != before;
    }

    /// Asks the client for content of `size`. It is sent even when the
    /// size asked last was the same: the client may since have chosen
    /// another.
    const fn request_size(&mut self, size: Size<i32, Logical>) {
        self.requested.size = Some(size);
        self.is_request_pending = true;
    }

    /// Returns global `location` in the titlebar's own pixels.
    ///
    /// Those of its lines are the nearest of the titlebar's, so its buttons
    /// reach them.
    fn titlebar_point(&self, location: Point<f64, Logical>) -> vaht_ui::Point {
        self.frame_geometry()
            .titlebar_point(location.to_i32_floor())
    }
}
