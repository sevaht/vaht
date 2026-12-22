//! The client's side of a window, as the window manager sees it.
//!
//! It is what the client last committed, and what vaht asks of it.
//!
//! These are plain values. The compositor builds a [`CommittedState`] from
//! the protocol on every commit and carries out each [`RequestedState`] and
//! [`Ending`] the window manager asks for; the window manager never touches
//! a protocol object (M12).

use smithay::utils::{Logical, Rectangle, Size};

use super::placement::Axes;
use super::resize::SizeLimits;
use crate::window_manager::StackLayer;

/// The icon a client chose for its window.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum ClientIcon {
    /// An icon by name, from the icon theme.
    Named(String),
    /// A picture the client drew.
    Pixels(vaht_ui::Icon),
}

/// What a client last committed for its window.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub(crate) struct CommittedState {
    /// The title; empty when the client set none.
    pub(crate) title: String,
    /// The application id (or X11 class); empty when the client set none.
    pub(crate) app_id: String,
    /// The program's name for which of its windows this is (xdg-toplevel-tag),
    /// such as `main window`; empty when it gave none.
    pub(crate) tag: String,
    /// What the program says the window is for (xdg-toplevel-tag), for people
    /// and screen readers; empty when it said none.
    pub(crate) tag_description: String,
    /// A second name for finding the application's icon: an X11 window's
    /// instance name.
    ///
    /// The class is `Firefox`, the instance `Navigator`; it is empty when
    /// there is none.
    pub(crate) app_id_alternate: String,
    /// The icon the client chose for the window (xdg-toplevel-icon), if
    /// it chose one.
    pub(crate) icon: Option<ClientIcon>,
    /// The content area within the client's surface.
    ///
    /// It has its size, and where it starts past any shadow the client draws
    /// around it.
    pub(crate) geometry: Rectangle<i32, Logical>,
    /// The content sizes the client accepts.
    pub(crate) size_limits: SizeLimits,
    /// Whether the client draws its own frame and asks for none, as Fluxbox
    /// honors.
    ///
    /// An X11 window's Motif hints say no decorations.
    pub(crate) is_self_decorated: bool,
    /// Whether the commit follows the client's answer to the last it was asked.
    ///
    /// The size committed is then the client's choice, whatever was asked.
    /// X11 windows never say.
    pub(crate) answers_asked: bool,
}

/// What vaht asks a client to make of its window.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) struct RequestedState {
    /// The content size asked for; `None` lets the client choose.
    pub(crate) size: Option<Size<i32, Logical>>,
    /// How the window is placed, so the client can drop its shadows and
    /// rounded corners where it touches an edge.
    pub(crate) placement: PlacementKind,
    /// Whether it has keyboard focus, so the client styles itself so.
    pub(crate) is_activated: bool,
    /// Whether the user is resizing it, so the client can redraw cheaply.
    pub(crate) is_resizing: bool,
    /// The largest content size that fits its output, if known.
    ///
    /// A client that reads it need not open larger than the screen.
    pub(crate) bounds: Option<Size<i32, Logical>>,
    /// Whether the window is in sight.
    pub(crate) visibility: Visibility,
    /// What an X11 window is also told of where it stands.
    pub(crate) standing: WindowStanding,
    /// Whether the window's edges can be resized.
    pub(crate) edges: Edges,
}

/// Whether a window's edges can be resized, so a client can show no resize there.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) enum Edges {
    /// Each can.
    #[default]
    Free,
    /// None can: the window covers its output.
    Fixed,
}

/// What a window's program says of the kind of window it is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) struct ProgramTraits {
    /// What the window is for.
    pub(crate) role: WindowRole,
    /// Whether it asks to be left off taskbars.
    pub(crate) is_unlisted: bool,
}

/// What a window is for, as an X program says (`_NET_WM_WINDOW_TYPE`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) enum WindowRole {
    /// An ordinary window, or a kind treated as one.
    #[default]
    Normal,
    /// Shown while a program starts.
    Splash,
    /// A message of the program's own.
    Notification,
    /// A tool palette or torn-off toolbar.
    Utility,
    /// A panel at a screen edge.
    Dock,
    /// The desktop's own window.
    Desktop,
}

/// Whether a window is in sight, so a client out of sight can stop drawing.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) enum Visibility {
    /// Shown, on the workspace shown.
    #[default]
    Shown,
    /// Rolled up into its titlebar.
    Shaded,
    /// Minimized.
    Minimized,
    /// On a workspace not shown.
    OnAnotherWorkspace,
}

/// Where a window stands among the others.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) struct WindowStanding {
    /// Whether it is rolled up into its titlebar.
    pub(crate) is_shaded: bool,
    /// Whether it shows on every workspace.
    pub(crate) is_sticky: bool,
    /// Whether it wants attention it has not had.
    pub(crate) wants_attention: bool,
    /// The stacking layer it is in.
    pub(crate) layer: StackLayer,
}

/// How a window is placed, without the areas it returns to.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub(crate) enum PlacementKind {
    /// Wherever it was put.
    #[default]
    Floating,
    /// Filling the usable area along the axes.
    Maximized(Axes),
    /// Covering one cell of the usable area.
    Tiled,
    /// Covering the whole output.
    Fullscreen,
}

/// How a window is asked to end.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) enum Ending {
    /// Its client is asked to close it, and may ask the user first.
    Close,
    /// Its program is ended at once, as Fluxbox's `Kill` does.
    Kill,
}
