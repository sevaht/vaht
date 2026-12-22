//! What a panel shows, described as a tree of widgets.
//!
//! A panel's content builds a [`Widget`] tree from its own state; nothing in
//! the tree draws itself or handles input. Each widget names the
//! [`StyleElement`] that styles it, how much room it wants
//! ([`SizePolicy`]), and optionally the `Hit` value the content wants back
//! when the widget is clicked. A *button* also looks pressed while held; a
//! plain hit region (a title to drag, say) never changes look.

use crate::icon::WidgetIcon;
use crate::style::{StyleElement, WidgetState};

/// One node of a panel's content.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Widget<Hit> {
    /// What it shows.
    pub kind: WidgetKind<Hit>,
    /// What styles it.
    pub element: StyleElement,
    /// How much room it takes along its parent's main axis.
    pub size: SizePolicy,
    /// What clicking it reports, if it can be clicked.
    pub hit: Option<Hit>,
    /// Whether it is a button: drawn pressed while the pointer holds it.
    pub is_button: bool,
    /// The state it is drawn in, when not its panel's: a focused window's
    /// entry among unfocused ones.
    pub state: Option<WidgetState>,
    /// Whether it paints its element's background.
    ///
    /// Not when it sits on its parent's, so a gradient runs unbroken behind
    /// several widgets rather than starting again in each.
    pub has_background: bool,
    /// The icon shown left of its text, if any.
    pub icon: Option<WidgetIcon>,
    /// The mark shown at one end, in a square as tall as it: a submenu's
    /// bullet, a chosen item's check.
    pub mark: Option<Glyph>,
    /// Which end the mark is at.
    pub mark_side: MarkSide,
    /// How it is drawn beyond its element's background and text.
    pub look: WidgetLook,
}

/// How a widget is drawn, beyond its element's background and text.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum WidgetLook {
    /// As its element says.
    #[default]
    Plain,
    /// Its text is the label of a key: bold, centered on a light rounded
    /// cap in the element's text color.
    Keycap,
    /// A thin line across it in the element's separator color.
    Rule,
    /// Its text is drawn faint, without an outline, as a window that is not
    /// responding is.
    Dimmed,
}

impl<Hit> Widget<Hit> {
    /// Returns a text widget that takes the room its text needs.
    #[must_use]
    pub fn text(element: StyleElement, text: impl Into<String>) -> Self {
        Self::new(element, WidgetKind::Text(text.into()), SizePolicy::Fit)
    }

    /// Returns a square widget showing `glyph`.
    #[must_use]
    pub const fn glyph(element: StyleElement, glyph: Glyph) -> Self {
        Self::new(element, WidgetKind::Glyph(glyph), SizePolicy::Square)
    }

    /// Returns a widget that only shows its element's background and takes
    /// the room left over.
    #[must_use]
    pub const fn fill(element: StyleElement) -> Self {
        Self::new(element, WidgetKind::Fill, SizePolicy::Fill { weight: 1 })
    }

    /// Returns a horizontal row of `children` on `element`'s background.
    #[must_use]
    pub const fn row(element: StyleElement, children: Vec<Self>) -> Self {
        Self::new(
            element,
            WidgetKind::Row(children),
            SizePolicy::Fill { weight: 1 },
        )
    }

    /// Returns a vertical column of `children` on `element`'s background.
    #[must_use]
    pub const fn column(element: StyleElement, children: Vec<Self>) -> Self {
        Self::new(
            element,
            WidgetKind::Column(children),
            SizePolicy::Fill { weight: 1 },
        )
    }

    /// Returns the widget taking room according to `size`.
    #[must_use]
    pub fn with_size(mut self, size: SizePolicy) -> Self {
        self.size = size;
        self
    }

    /// Returns the widget reporting `hit` when clicked, without changing its
    /// look while held.
    ///
    /// It is a region to drag or double-click, not a button.
    #[must_use]
    pub fn with_hit(mut self, hit: Hit) -> Self {
        self.hit = Some(hit);
        self.is_button = false;
        self
    }

    /// Returns the widget showing `icon` left of its text.
    #[must_use]
    pub fn with_icon(mut self, icon: WidgetIcon) -> Self {
        self.icon = Some(icon);
        self
    }

    /// Returns the widget showing `mark` at its right end.
    #[must_use]
    pub const fn with_mark(self, mark: Glyph) -> Self {
        self.with_mark_on(mark, MarkSide::Right)
    }

    /// Returns the widget showing `mark` at the end `side` says. A check
    /// is drawn in the style's glyph color, other marks in its text color.
    #[must_use]
    pub const fn with_mark_on(mut self, mark: Glyph, side: MarkSide) -> Self {
        self.mark = Some(mark);
        self.mark_side = side;
        self
    }

    /// Returns the widget drawing its text faint.
    #[must_use]
    pub const fn with_dimmed(mut self) -> Self {
        self.look = WidgetLook::Dimmed;
        self
    }

    /// Returns the widget drawing its text as the label of a key.
    #[must_use]
    pub const fn with_keycap(mut self) -> Self {
        self.look = WidgetLook::Keycap;
        self
    }

    /// Returns a one pixel line across the room it is given, in the
    /// `element`'s separator color.
    #[must_use]
    pub const fn rule(element: StyleElement) -> Self {
        let mut line = Self::new(element, WidgetKind::Fill, SizePolicy::Fixed(1));
        line.look = WidgetLook::Rule;
        line
    }

    /// Returns the widget without a background of its own.
    ///
    /// What it shows (its text, icon or children) goes on what is behind it. A
    /// container's children still paint theirs.
    #[must_use]
    pub const fn without_background(mut self) -> Self {
        self.has_background = false;
        self
    }

    /// Returns the widget painting its element's background again, as
    /// every widget does until told otherwise.
    #[must_use]
    pub const fn with_background(mut self) -> Self {
        self.has_background = true;
        self
    }

    /// Returns the widget drawn in `state` rather than its panel's.
    #[must_use]
    pub const fn with_state(mut self, state: WidgetState) -> Self {
        self.state = Some(state);
        self
    }

    /// Returns the widget as a button: it reports `hit` when clicked and is
    /// drawn pressed while held.
    #[must_use]
    pub fn with_button(mut self, hit: Hit) -> Self {
        self.hit = Some(hit);
        self.is_button = true;
        self
    }

    /// Creates a widget that cannot be clicked.
    const fn new(element: StyleElement, kind: WidgetKind<Hit>, size: SizePolicy) -> Self {
        Self {
            kind,
            element,
            size,
            hit: None,
            is_button: false,
            state: None,
            has_background: true,
            icon: None,
            mark: None,
            mark_side: MarkSide::Right,
            look: WidgetLook::Plain,
        }
    }
}

/// What a widget shows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WidgetKind<Hit> {
    /// A line of text.
    Text(String),
    /// A button picture.
    Glyph(Glyph),
    /// Only the element's background.
    Fill,
    /// Children side by side, left to right.
    Row(Vec<Widget<Hit>>),
    /// Children stacked, top to bottom.
    Column(Vec<Widget<Hit>>),
}

/// How much room a widget takes along its parent's main axis.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SizePolicy {
    /// Exactly this many pixels.
    Fixed(u32),
    /// As much as its content needs (text plus padding).
    Fit,
    /// As long as the parent's cross axis: a square in a row.
    Square,
    /// An equal share of the room the fixed, fitted and square ones leave, but
    /// no more than `max` pixels.
    ///
    /// It is shared with the other sharing siblings.
    ///
    /// A window list's entries.
    Share {
        /// The most room it takes.
        max: u32,
    },
    /// A share of the room the other children leave, by `weight`.
    Fill {
        /// This child's share relative to its fill siblings'.
        weight: u32,
    },
}

/// Which end of a widget its mark is at.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum MarkSide {
    /// The left end.
    Left,
    /// The right end.
    #[default]
    Right,
}

/// A button picture.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Glyph {
    /// An X: close the window.
    Close,
    /// A box: maximize the window.
    Maximize,
    /// Two boxes, one behind the other: the window is maximized, and this
    /// puts it back.
    Restore,
    /// A low bar: minimize the window.
    Minimize,
    /// A high bar: shade the window to its titlebar.
    Shade,
    /// The same, while the window is shaded: this rolls it down again.
    Unshade,
    /// A dot: keep the window on every workspace.
    Stick,
    /// The same, while it is kept there: this takes it off again.
    Stuck,
    /// Three bars: open the window's menu.
    Menu,
    /// A triangle pointing left: the previous one.
    ArrowLeft,
    /// A triangle pointing right: the next one, or a submenu.
    ArrowRight,
    /// A filled square: a chosen menu item.
    Check,
    /// A submenu item's mark when its bullet is none.
    ///
    /// Nothing is drawn of its own, so only a style's image for it shows.
    Submenu,
    /// A menu's submenu bullet: a triangle a third of its square, pointing
    /// right (Fluxbox's `triangle`, on the right).
    BulletRight,
    /// The same, pointing left (on the left).
    BulletLeft,
    /// A square's outline, half its square (Fluxbox's `square`).
    BulletSquare,
    /// A small diamond (Fluxbox's `diamond`).
    BulletDiamond,
    /// A chevron (`>`), pointing right.
    BulletChevron,
    /// Two chevrons (`>>`), pointing right.
    BulletDoubleChevron,
    /// A tick: a chosen menu item, as a style that wants a real checkmark has it.
    Tick,
}

impl Glyph {
    /// Returns whether this is a submenu item's mark, which the style's
    /// `bullet` in the item's state chooses.
    #[must_use]
    pub const fn is_submenu_mark(self) -> bool {
        matches!(
            self,
            Self::Submenu
                | Self::BulletRight
                | Self::BulletLeft
                | Self::BulletSquare
                | Self::BulletDiamond
                | Self::BulletChevron
                | Self::BulletDoubleChevron
        )
    }

    /// Returns the button picture this one is the other look of.
    ///
    /// It is what a button shows once clicked (restore, unshade, stuck), for a
    /// style that has an image for the usual one and none for it.
    #[must_use]
    pub const fn other_look_of(self) -> Option<Self> {
        match self {
            Self::Restore => Some(Self::Maximize),
            Self::Unshade => Some(Self::Shade),
            Self::Stuck => Some(Self::Stick),
            Self::Close
            | Self::Maximize
            | Self::Minimize
            | Self::Shade
            | Self::Stick
            | Self::Menu
            | Self::Submenu
            | Self::ArrowLeft
            | Self::ArrowRight
            | Self::Check
            | Self::BulletRight
            | Self::BulletLeft
            | Self::BulletSquare
            | Self::BulletDiamond
            | Self::BulletChevron
            | Self::BulletDoubleChevron
            | Self::Tick => None,
        }
    }
}
