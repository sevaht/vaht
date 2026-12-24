//! Windows following the outputs as they change.
//!
//! A window belongs to the output showing most of it and keeps its place on
//! it: when that output moves or is resized the window goes with it, and
//! when it leaves the window goes to the output nearest the one that left,
//! in proportion, and remembers where it belongs ([`Home`]). When an output
//! of that connector comes back the window goes home, unless the person has
//! placed it since, which ends its home.

use smithay::utils::Logical;

use super::window::Home;
use super::{Area, OutputArea, OutputAreas, Placement, Window, WindowId, WindowManager};
use super::{Point, WorkspaceAreas};

/// What becomes of the places on one output when the outputs change.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Carry {
    /// The output is still there, perhaps moved or resized.
    Stays {
        /// What it was.
        from: OutputArea,
        /// What it is.
        to: OutputArea,
    },
    /// The output is gone: its places go to the nearest one.
    Leaves {
        /// What it was.
        from: OutputArea,
        /// The output nearest it, which the places go to.
        to: OutputArea,
    },
}

impl Carry {
    /// Returns the connector of the output showing the most of `area` among
    /// those `before`.
    ///
    /// It also says what becomes of its places among those `after`; none while
    /// no output is named.
    fn of(before: &OutputAreas, after: &OutputAreas, area: Area) -> Option<(String, Self)> {
        let (name, from) = before.named_for(area)?;
        let carry = match after.by_name(name) {
            Some(to) => Self::Stays { from, to },
            None => Self::Leaves {
                from,
                to: after.nearest_to(from.whole),
            },
        };
        Some((name.to_owned(), carry))
    }

    /// Returns whether the output is as it was, so nothing moves.
    fn is_unchanged(self) -> bool {
        matches!(self, Self::Stays { from, to } if from.whole == to.whole)
    }

    /// Returns the output the places are on now.
    const fn target(self) -> OutputArea {
        match self {
            Self::Stays { to, .. } | Self::Leaves { to, .. } => to,
        }
    }

    /// Returns where the corner of `area` goes.
    ///
    /// On an output that stays, the same place from its corner, brought inside
    /// its usable area if it was resized; on one that left, the same place in
    /// proportion on the output it goes to.
    fn corner(self, area: Area) -> Point<i32, Logical> {
        match self {
            Self::Stays { from, to } => {
                let corner = area.loc + (to.whole.loc - from.whole.loc);
                if from.whole.size == to.whole.size {
                    corner
                } else {
                    OutputAreas::within(Area::new(corner, area.size), to.usable)
                }
            }
            Self::Leaves { from, to } => OutputAreas::carried(area, from, to),
        }
    }

    /// Returns where `area` goes.
    fn area(self, area: Area) -> Area {
        Area::new(self.corner(area), area.size)
    }
}

impl WindowManager {
    /// Brings the placed windows along with the outputs having changed from
    /// `before` to what they are now.
    pub(super) fn carry_windows(&mut self, before: &WorkspaceAreas) {
        let (after, current) = (self.outputs.clone(), self.workspaces.current());
        let ids: Vec<WindowId> = self
            .windows
            .top_down()
            .filter(|window| window.is_placed())
            .map(Window::id)
            .collect();
        for id in ids {
            let Some(window) = self.windows.get_mut(id) else {
                continue;
            };
            let workspace = window.styled_workspace(current);
            let (old, new) = (before.on(workspace), after.on(workspace));
            if old != new {
                carry_window(window, old, new);
            }
        }
        self.is_redraw_needed = true;
    }

    /// Ends the home of `window`: it was placed by the person.
    pub(crate) fn placed_by_person(&mut self, window: Option<WindowId>) {
        self.change_window(window, |target| target.set_home(None));
    }
}

/// Carries `window` from the outputs `before` to those `after`.
fn carry_window(window: &mut Window, before: &OutputAreas, after: &OutputAreas) {
    if let Some(home) = window.home().cloned()
        && let Some(area) = after.by_name(&home.connector)
    {
        window.set_home(None);
        go_home(window, &home, area);
        return;
    }
    let outer = window.outer_area();
    let Some((name, carry)) = Carry::of(before, after, outer) else {
        return;
    };
    if carry.is_unchanged() {
        return;
    }
    if let Carry::Leaves { from, .. } = carry
        && window.home().is_none()
    {
        let placement = window.placement().clone();
        window.set_home(Some(Home::of(&name, from.whole.loc, outer, placement)));
    }
    let delta = carry.corner(outer) - outer.loc;
    let placement = window.placement().clone();
    if placement == Placement::Floating {
        if delta != Point::default() {
            window.move_by(delta);
        }
    } else {
        window.translate_by(delta);
        window.place(
            placement.with_restores_mapped(&|area| carry.area(area)),
            carry.target(),
        );
    }
}

/// Puts `window` back where it belongs on `area`, the output of its home
/// `home`, which has come back.
///
/// A window its program has placed otherwise since (it asked to go fullscreen)
/// is left as it is.
fn go_home(window: &mut Window, home: &Home, area: OutputArea) {
    if window.placement().kind() != home.placement.kind() {
        return;
    }
    let origin = area.whole.loc;
    let outer = window.outer_area();
    let inside = |at: Area| Area::new(OutputAreas::within(at, area.usable), at.size);
    let corner = inside(Area::new(origin + home.offset, outer.size)).loc;
    if home.placement == Placement::Floating {
        window.move_by(corner - outer.loc);
    } else {
        let placement = home
            .placement
            .clone()
            .with_restores_mapped(&|restore| inside(Area::new(origin + restore.loc, restore.size)));
        window.translate_by(corner - outer.loc);
        window.place(placement, area);
    }
}
