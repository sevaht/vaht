//! Where windows can be placed on each output.
//!
//! The window manager knows outputs only as areas: [`OutputAreas`] holds
//! each output's [`OutputArea`] and says which one a window or a point
//! belongs to. A window belongs to the output showing the most of it, so
//! it needs no output of its own to remember: moved across, it belongs to
//! the next; maximized, it fills the one it is on. Outputs are also
//! numbered as heads, from 1, left to right and then top to bottom, as
//! Fluxbox and fluxland number them, for `send-to-output`.

use std::collections::BTreeMap;
use std::fmt;
use std::num::NonZeroUsize;

use smithay::utils::{Logical, Point};

use super::window::{Area, Direction, FrameLook, OutputArea};
use super::workspaces::Workspace;

/// Which output `send-to-output` sends a window to, or `taskbar-to-output` the
/// taskbar.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum OutputTarget {
    /// The next head, after the last the first.
    Next,
    /// The head before, before the first the last.
    Previous,
    /// The head with this number, from 1.
    Number(NonZeroUsize),
    /// The output on this connector.
    Connector(String),
}

impl OutputTarget {
    /// Reads what `action` is given: `next`, `previous`, a head from 1 or a
    /// connector.
    pub(crate) fn parse(action: &str, arguments: &str) -> Result<Self, String> {
        match arguments {
            "" => Err(format!(
                "`{action}` takes next, previous, a head from 1 or a connector"
            )),
            "next" => Ok(Self::Next),
            "previous" => Ok(Self::Previous),
            connector if connector.contains(char::is_whitespace) => {
                Err(format!("`{connector}` is not an output's connector"))
            }
            other => Ok(other
                .parse()
                .map_or_else(|_connector| Self::Connector(other.to_owned()), Self::Number)),
        }
    }
}

impl fmt::Display for OutputTarget {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Next => formatter.write_str("next"),
            Self::Previous => formatter.write_str("previous"),
            Self::Number(head) => head.fmt(formatter),
            Self::Connector(connector) => formatter.write_str(connector),
        }
    }
}

/// Each output's areas, the primary output's first.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct OutputAreas {
    /// The primary output's: where anything on no output goes.
    primary: OutputArea,
    /// The rest.
    others: Vec<OutputArea>,
    /// Each output's connector name, the primary output's first, when
    /// known.
    names: Vec<String>,
}

impl OutputAreas {
    /// The areas of the primary output, `primary`, and of the `others`.
    pub(crate) const fn new(primary: OutputArea, others: Vec<OutputArea>) -> Self {
        Self {
            primary,
            others,
            names: Vec::new(),
        }
    }

    /// Names the outputs: `names` are their connectors', the primary
    /// output's first.
    #[must_use]
    pub(crate) fn named(mut self, names: Vec<String>) -> Self {
        self.names = names;
        self
    }

    /// Returns the areas of the output on the connector `name`, if there
    /// is one.
    pub(crate) fn by_name(&self, name: &str) -> Option<OutputArea> {
        self.names
            .iter()
            .position(|known| known == name)
            .and_then(|index| self.iter().nth(index))
            .copied()
    }

    /// Returns the connector of the output showing the most of `area`.
    ///
    /// It is the primary output's if none shows any; none while no name is
    /// known.
    pub(crate) fn name_for(&self, area: Area) -> Option<&str> {
        let output = self.for_area(area);
        self.iter()
            .position(|known| *known == output)
            .and_then(|index| self.names.get(index))
            .map(String::as_str)
    }

    /// Returns the areas of head `number`, from 1 left to right and then
    /// top to bottom, if there is one.
    pub(crate) fn numbered(&self, number: NonZeroUsize) -> Option<OutputArea> {
        self.heads().get(number.get() - 1).copied()
    }

    /// Returns the primary output's areas.
    #[cfg(test)]
    pub(crate) const fn primary(&self) -> OutputArea {
        self.primary
    }

    /// Returns how frames look on the primary output, as a window's does
    /// before it is placed.
    pub(crate) const fn primary_look(&self) -> FrameLook {
        self.primary.look
    }

    /// Returns every output's areas, the primary output's first.
    pub(crate) fn iter(&self) -> impl Iterator<Item = &OutputArea> {
        std::iter::once(&self.primary).chain(&self.others)
    }

    /// Returns the areas of the output showing the most of `area`, or the
    /// primary output's if none shows any.
    pub(crate) fn for_area(&self, area: Area) -> OutputArea {
        self.iter()
            .filter_map(|output| {
                let shown = output.whole.intersection(area)?;
                Some((output, shown.size.w * shown.size.h))
            })
            .max_by_key(|(_, shown)| *shown)
            .map_or(self.primary, |(output, _)| *output)
    }

    /// Returns the output nearest `area`, the primary one on a tie.
    ///
    /// It is the one with the least gap between it and `area`, none when they
    /// touch.
    pub(crate) fn nearest_to(&self, area: Area) -> OutputArea {
        /// The gap between the spans `start` to `start + length` and `other`
        /// to `other + other_length`, none when they overlap.
        fn gap(start: i32, length: i32, other: i32, other_length: i32) -> i64 {
            i64::from(
                (other - (start + length))
                    .max(start - (other + other_length))
                    .max(0),
            )
        }
        self.iter()
            .min_by_key(|output| {
                let across = gap(
                    area.loc.x,
                    area.size.w,
                    output.whole.loc.x,
                    output.whole.size.w,
                );
                let down = gap(
                    area.loc.y,
                    area.size.h,
                    output.whole.loc.y,
                    output.whole.size.h,
                );
                across * across + down * down
            })
            .copied()
            .unwrap_or(self.primary)
    }

    /// Returns where `area`'s corner goes so that an output shows it.
    ///
    /// It is where it is if one does, else the nearest place in the usable
    /// area of the output nearest it.
    pub(crate) fn corner_shown(&self, area: Area) -> Point<i32, Logical> {
        if self
            .iter()
            .any(|output| output.whole.intersection(area).is_some())
        {
            return area.loc;
        }
        Self::within(area, self.nearest_to(area).usable)
    }

    /// Returns where `area`'s corner goes to lie inside `room`.
    ///
    /// It stays where it is if it does, else goes to the nearest place,
    /// against the start of `room` when `area` is larger.
    pub(crate) fn within(area: Area, room: Area) -> Point<i32, Logical> {
        let along = |start: i32, length: i32, room_start: i32, room_length: i32| {
            start.clamp(
                room_start,
                room_start.max(room_start + room_length - length),
            )
        };
        Point::from((
            along(area.loc.x, area.size.w, room.loc.x, room.size.w),
            along(area.loc.y, area.size.h, room.loc.y, room.size.h),
        ))
    }

    /// Returns the connector and areas of the output showing the most of
    /// `area`.
    ///
    /// It is the primary output's if none shows any; none while no names are
    /// known.
    pub(crate) fn named_for(&self, area: Area) -> Option<(&str, OutputArea)> {
        self.name_for(area).map(|name| (name, self.for_area(area)))
    }

    /// Returns the outputs as heads: left to right, then top to bottom.
    fn heads(&self) -> Vec<OutputArea> {
        let mut heads: Vec<OutputArea> = self.iter().copied().collect();
        heads.sort_by_key(|output| (output.whole.loc.x, output.whole.loc.y));
        heads
    }

    /// Returns the output beside `from` that `direction` points to.
    ///
    /// It is the nearest one that way sharing some of its height; none if
    /// `direction` is not sideways. With none that way it wraps round to the
    /// other end, as Windows does (right of the rightmost output is the
    /// leftmost): the one furthest the other way. The same output, with no
    /// other, is no wrap.
    pub(crate) fn beside(&self, from: OutputArea, direction: Direction) -> Option<OutputArea> {
        let is_right = match direction {
            Direction::Right => true,
            Direction::Left => false,
            Direction::Up | Direction::Down => return None,
        };
        let (top, bottom) = (from.whole.loc.y, from.whole.loc.y + from.whole.size.h);
        let sharing: Vec<OutputArea> = self
            .iter()
            .filter(|output| {
                **output != from
                    && !output.whole.is_empty()
                    && output.whole.loc.y < bottom
                    && output.whole.loc.y + output.whole.size.h > top
            })
            .copied()
            .collect();
        let gap = |output: &OutputArea| {
            if is_right {
                output.whole.loc.x - (from.whole.loc.x + from.whole.size.w)
            } else {
                from.whole.loc.x - (output.whole.loc.x + output.whole.size.w)
            }
        };
        sharing
            .iter()
            .filter(|output| gap(output) >= 0)
            .min_by_key(|output| gap(output))
            .or_else(|| sharing.iter().min_by_key(|output| gap(output)))
            .copied()
    }

    /// Returns the output `target` names, from the output `from`; none if
    /// there is no such output.
    pub(crate) fn target(&self, from: OutputArea, target: &OutputTarget) -> Option<OutputArea> {
        let heads = self.heads();
        let count = heads.len();
        let index = heads.iter().position(|head| *head == from).unwrap_or(0);
        let chosen = match target {
            OutputTarget::Next => (index + 1) % count,
            OutputTarget::Previous => (index + count - 1) % count,
            OutputTarget::Number(number) => number.get() - 1,
            OutputTarget::Connector(connector) => return self.by_name(connector),
        };
        heads.get(chosen).copied()
    }

    /// Returns where `area`'s corner goes, carried from the output `from` to `to`.
    ///
    /// It goes as far into `to`'s usable area as it was into `from`'s, in
    /// proportion, and wholly within it where it fits.
    pub(crate) fn carried(area: Area, from: OutputArea, to: OutputArea) -> Point<i32, Logical> {
        let along = |offset: i32, from_length: i32, length: i32, to_start: i32, to_length: i32| {
            let room_from = i64::from((from_length - length).max(1));
            let room_to = i64::from((to_length - length).max(0));
            let offset = i64::from(offset.clamp(0, from_length - length.min(from_length)));
            let moved = i32::try_from(offset * room_to / room_from).unwrap_or_default();
            to_start + moved.clamp(0, room_to.try_into().unwrap_or_default())
        };
        let (from_usable, to_usable) = (from.usable, to.usable);
        Point::from((
            along(
                area.loc.x - from_usable.loc.x,
                from_usable.size.w,
                area.size.w,
                to_usable.loc.x,
                to_usable.size.w,
            ),
            along(
                area.loc.y - from_usable.loc.y,
                from_usable.size.h,
                area.size.h,
                to_usable.loc.y,
                to_usable.size.h,
            ),
        ))
    }

    /// Returns the areas of the output `point` is on, or the primary
    /// output's if it is on none.
    pub(crate) fn at(&self, point: Point<i32, Logical>) -> OutputArea {
        self.iter()
            .find(|output| output.whole.contains(point))
            .copied()
            .unwrap_or(self.primary)
    }
}

/// The outputs' areas on each workspace.
///
/// A style for a workspace may make them differ: its taskbar's height, its
/// frames' sizes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct WorkspaceAreas {
    /// On a workspace without areas of its own.
    usual: OutputAreas,
    /// On those with them.
    workspace_to_areas: BTreeMap<Workspace, OutputAreas>,
}

impl WorkspaceAreas {
    /// Returns `usual` on every workspace but those `others` gives areas
    /// that differ.
    pub(crate) fn new(
        usual: OutputAreas,
        others: impl IntoIterator<Item = (Workspace, OutputAreas)>,
    ) -> Self {
        let workspace_to_areas = others
            .into_iter()
            .filter(|(_, areas)| *areas != usual)
            .collect();
        Self {
            usual,
            workspace_to_areas,
        }
    }

    /// Returns the areas on `workspace`.
    pub(crate) fn on(&self, workspace: Workspace) -> &OutputAreas {
        self.workspace_to_areas
            .get(&workspace)
            .unwrap_or(&self.usual)
    }

    /// Returns whether every workspace has the same areas.
    pub(crate) fn is_same_everywhere(&self) -> bool {
        self.workspace_to_areas.is_empty()
    }
}

impl From<OutputAreas> for WorkspaceAreas {
    fn from(usual: OutputAreas) -> Self {
        Self::new(usual, [])
    }
}

#[cfg(test)]
mod tests {
    use smithay::utils::Rectangle;

    use super::*;

    /// An output at `x` with `size`, its usable area all of it.
    fn output(x: i32, size: (i32, i32)) -> OutputArea {
        let whole = Rectangle::new((x, 0).into(), size.into());
        OutputArea {
            whole,
            usable: whole,
            look: FrameLook::test(),
        }
    }

    /// Two outputs side by side.
    fn two() -> OutputAreas {
        OutputAreas::new(output(0, (800, 600)), vec![output(800, (640, 480))])
    }

    /// Three outputs in a row, 800 wide each, the middle one taller.
    ///
    /// A fourth, far below, shares no height with them.
    fn row() -> (OutputAreas, [OutputArea; 4]) {
        let at = |x, y, height| {
            let whole = Rectangle::new((x, y).into(), (800, height).into());
            OutputArea {
                whole,
                usable: whole,
                look: FrameLook::test(),
            }
        };
        let areas = [
            at(0, 0, 600),
            at(800, 0, 900),
            at(1600, 0, 600),
            at(0, 2000, 600),
        ];
        (OutputAreas::new(areas[0], areas[1..].to_vec()), areas)
    }

    #[rstest::rstest]
    #[case::right_of_the_first_is_the_middle(0, Direction::Right, Some(1))]
    #[case::left_of_the_middle_is_the_first(1, Direction::Left, Some(0))]
    #[case::right_of_the_middle_is_the_last(1, Direction::Right, Some(2))]
    #[case::right_of_the_last_wraps_to_the_first(2, Direction::Right, Some(0))]
    #[case::left_of_the_first_wraps_to_the_last(0, Direction::Left, Some(2))]
    #[case::up_is_no_side(1, Direction::Up, None)]
    #[case::one_apart_in_height_has_no_neighbor(3, Direction::Right, None)]
    fn the_output_beside_is_the_nearest_sharing_height_and_wraps(
        #[case] from: usize,
        #[case] direction: Direction,
        #[case] expected: Option<usize>,
    ) {
        let (outputs, areas) = row();
        assert_eq!(
            outputs.beside(areas[from], direction),
            expected.map(|index| areas[index])
        );
    }

    #[test]
    fn a_lone_output_has_none_beside_it() {
        let only = output(0, (800, 600));
        let outputs = OutputAreas::new(only, Vec::new());
        assert_eq!(outputs.beside(only, Direction::Right), None);
    }

    #[test]
    fn an_area_belongs_to_the_output_showing_most_of_it() {
        let outputs = two();
        let mostly_second = Rectangle::new((700, 10).into(), (300, 100).into());
        assert_eq!(outputs.for_area(mostly_second), output(800, (640, 480)));
        let nowhere = Rectangle::new((5000, 0).into(), (10, 10).into());
        assert_eq!(outputs.for_area(nowhere), outputs.primary());
    }

    #[test]
    fn an_area_no_output_shows_moves_onto_the_output_nearest_it() {
        let outputs = two();
        let shown = Rectangle::new((900, 10).into(), (100, 100).into());
        assert_eq!(outputs.corner_shown(shown), shown.loc);
        let lost = Rectangle::new((3000, 700).into(), (100, 100).into());
        assert_eq!(outputs.corner_shown(lost), Point::from((1340, 380)));
    }

    #[test]
    fn the_nearest_output_is_the_least_gap_away_and_the_primary_on_a_tie() {
        let outputs = two();
        let above_the_second = Rectangle::new((1000, -500).into(), (10, 10).into());
        assert_eq!(
            outputs.nearest_to(above_the_second),
            output(800, (640, 480))
        );
        let touching_both = Rectangle::new((790, 10).into(), (20, 20).into());
        assert_eq!(outputs.nearest_to(touching_both), outputs.primary());
        let beyond_the_first = Rectangle::new((-900, 10).into(), (20, 20).into());
        assert_eq!(outputs.nearest_to(beyond_the_first), outputs.primary());
    }

    #[test]
    fn heads_go_left_to_right_and_wrap() {
        let left = output(0, (800, 600));
        let right = output(800, (640, 480));
        // The primary output is the right one here.
        let outputs = OutputAreas::new(right, vec![left]);
        assert_eq!(outputs.target(left, &OutputTarget::Next), Some(right));
        assert_eq!(
            outputs.target(right, &OutputTarget::Next),
            Some(left),
            "wraps"
        );
        assert_eq!(outputs.target(left, &OutputTarget::Previous), Some(right));
        let head = |number| OutputTarget::Number(NonZeroUsize::new(number).expect("not 0"));
        assert_eq!(outputs.target(right, &head(1)), Some(left));
        assert_eq!(outputs.target(right, &head(3)), None);
    }

    #[test]
    fn a_window_carried_across_keeps_its_place_in_proportion() {
        let (from, to) = (output(0, (800, 600)), output(800, (640, 480)));
        let centered = Rectangle::new((300, 250).into(), (200, 100).into());
        assert_eq!(
            OutputAreas::carried(centered, from, to),
            Point::from((800 + 220, 190)),
            "still centered"
        );
        let too_wide = Rectangle::new((0, 0).into(), (700, 100).into());
        assert_eq!(
            OutputAreas::carried(too_wide, from, to).x,
            800,
            "against the left edge when it does not fit"
        );
    }

    #[test]
    fn a_point_belongs_to_the_output_under_it() {
        let outputs = two();
        assert_eq!(outputs.at((900, 10).into()), output(800, (640, 480)));
        assert_eq!(outputs.at((900, 590).into()), outputs.primary());
    }
}
