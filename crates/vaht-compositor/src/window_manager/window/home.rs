//! Where a window belongs when the output it was on has gone.

use smithay::utils::{Logical, Point};

use super::placement::{Area, Placement};

/// The output a window was on when it had to leave, and where on it.
///
/// Set when the window's output goes and kept through any number of later
/// moves between the outputs left; the window goes back when an output of
/// that connector comes again. It ends when the person places the window
/// themselves, never by comparing where it is now.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Home {
    /// The output's connector.
    pub(crate) connector: String,
    /// Where the window's outer corner was, from the output's corner.
    pub(crate) offset: Point<i32, Logical>,
    /// How it was placed, with the areas it returns to measured from the
    /// output's corner too.
    pub(crate) placement: Placement,
}

impl Home {
    /// Returns the home of a window at `outer`, placed as `placement`.
    ///
    /// It is on the output on `connector` whose corner is at `origin`.
    pub(crate) fn of(
        connector: &str,
        origin: Point<i32, Logical>,
        outer: Area,
        placement: Placement,
    ) -> Self {
        Self {
            connector: connector.to_owned(),
            offset: outer.loc - origin,
            placement: placement
                .with_restores_mapped(&|area| Area::new(area.loc - origin, area.size)),
        }
    }
}
