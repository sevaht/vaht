//! Where the picture of the outputs draws each one, and how a drag moves one.
//!
//! The outputs are drawn to scale, fitted to the middle of the picture; while
//! one is dragged the picture neither rescales nor recenters, so the others
//! stay where the pointer left them.

use vaht_ipc::AreaDescription;
use vaht_settings_model::outputs::{ArrangedOutput, Arrangement};

use super::state::FramePlace;

/// The room left around the outputs, in pixels.
const MARGIN: f64 = 24.0;

/// How far the pointer moves before a press on an output drags it, in
/// pixels.
pub(super) const DRAG_THRESHOLD: f64 = 4.0;

/// A rectangle, in pixels of the picture or of the layout.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct Area {
    /// Where its left edge is.
    pub(super) x: f64,
    /// Where its top edge is.
    pub(super) y: f64,
    /// How wide it is.
    pub(super) width: f64,
    /// How tall it is.
    pub(super) height: f64,
}

impl Area {
    /// Returns the smallest rectangle holding both.
    fn union(self, other: Self) -> Self {
        let left = self.x.min(other.x);
        let top = self.y.min(other.y);
        let right = (self.x + self.width).max(other.x + other.width);
        let bottom = (self.y + self.height).max(other.y + other.height);
        Self {
            x: left,
            y: top,
            width: right - left,
            height: bottom - top,
        }
    }

    /// Returns its middle.
    fn center(self) -> [f64; 2] {
        [self.x + self.width / 2.0, self.y + self.height / 2.0]
    }

    /// Returns it with its edges on whole pixels, as a widget over it has them.
    pub(super) fn rounded(self) -> Self {
        Self {
            x: self.x.round(),
            y: self.y.round(),
            width: self.width.round().max(1.0),
            height: self.height.round().max(1.0),
        }
    }

    /// Returns the part of it `part` is of a rectangle `size` large that is
    /// drawn over all of it.
    pub(super) fn within(self, part: AreaDescription, size: [u32; 2]) -> Self {
        let across = self.width / f64::from(size[0]);
        let down = self.height / f64::from(size[1]);
        Self {
            x: self.x + f64::from(part.x) * across,
            y: self.y + f64::from(part.y) * down,
            width: f64::from(part.width) * across,
            height: f64::from(part.height) * down,
        }
    }

    /// Returns whether it holds the point `[x, y]`.
    pub(super) fn contains(self, [x, y]: [f64; 2]) -> bool {
        x >= self.x && y >= self.y && x < self.x + self.width && y < self.y + self.height
    }
}

/// How the layout's logical pixels become pixels of the picture.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct View {
    /// Where the layout's origin is drawn.
    origin: [f64; 2],
    /// Pixels of the picture to a logical pixel.
    zoom: f64,
}

impl View {
    /// Returns the view that fits all of `arrangement` in the middle of a
    /// picture `size` across and down.
    pub(super) fn fitting(arrangement: &Arrangement, size: [f64; 2]) -> Self {
        let Some(bounds) = Self::bounds(arrangement) else {
            return Self {
                origin: [0.0, 0.0],
                zoom: 0.1,
            };
        };
        let room = size.map(|side| side - MARGIN * 2.0);
        let zoom = (room[0] / bounds.width).min(room[1] / bounds.height);
        let zoom = if zoom.is_finite() {
            zoom.max(0.01)
        } else {
            0.1
        };
        let middle = bounds.center();
        Self {
            origin: [
                size[0] / 2.0 - middle[0] * zoom,
                size[1] / 2.0 - middle[1] * zoom,
            ],
            zoom,
        }
    }

    /// Returns how large a picture has to be for [`View::fitting`] to draw each
    /// output of `arrangement` at least as large as `places` has it.
    pub(super) fn size_for(arrangement: &Arrangement, places: &[FramePlace]) -> [f64; 2] {
        let zoom = places
            .iter()
            .filter_map(|place| Some((place, arrangement.output(&place.connector)?)))
            .filter(|(_, output)| output.setup.is_enabled)
            .map(|(place, output)| {
                let area = Self::layout_area(output, arrangement);
                let [width, height] = place.size.map(f64::from);
                (width / area.width).max(height / area.height)
            })
            .filter(|zoom| zoom.is_finite())
            .fold(0.0, f64::max);
        Self::bounds(arrangement).map_or([0.0; 2], |bounds| {
            [bounds.width, bounds.height].map(|side| side * zoom + MARGIN * 2.0)
        })
    }

    /// Returns the smallest area of the layout that holds every output; none if
    /// there are none.
    fn bounds(arrangement: &Arrangement) -> Option<Area> {
        arrangement
            .outputs()
            .iter()
            .map(|output| Self::layout_area(output, arrangement))
            .reduce(Area::union)
    }

    /// Returns where `output` is in the layout; one that is off sits in a
    /// row below those that are on, at half its size.
    pub(super) fn layout_area(output: &ArrangedOutput, arrangement: &Arrangement) -> Area {
        let [width, height] = output.size().map(f64::from);
        if output.setup.is_enabled {
            let [x, y] = output.setup.position.map(f64::from);
            return Area {
                x,
                y,
                width,
                height,
            };
        }
        let bottom = arrangement
            .outputs()
            .iter()
            .filter(|output| output.setup.is_enabled)
            .map(|output| output.setup.position[1] + output.size()[1])
            .max()
            .unwrap_or(0);
        let before: i32 = arrangement
            .outputs()
            .iter()
            .filter(|other| !other.setup.is_enabled)
            .take_while(|other| other.connector() != output.connector())
            .map(|other| other.size()[0] / 2 + 80)
            .sum();
        Area {
            x: f64::from(before),
            y: f64::from(bottom + 120),
            width: width / 2.0,
            height: height / 2.0,
        }
    }

    /// Returns where `layout` is drawn.
    pub(super) fn on_screen(self, layout: Area) -> Area {
        Area {
            x: self.origin[0] + layout.x * self.zoom,
            y: self.origin[1] + layout.y * self.zoom,
            width: layout.width * self.zoom,
            height: layout.height * self.zoom,
        }
    }
}

/// An output being dragged.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct Drag {
    /// The output, by connector.
    connector: String,
    /// The outputs as they were when it began.
    ///
    /// Each place of the pointer is tried from these, so passing through
    /// leaves nothing moved.
    start: Arrangement,
    /// An output that stays where it is drawn meanwhile, by connector.
    anchor: String,
    /// Where the anchor is drawn.
    anchor_on_screen: [f64; 2],
    /// Pixels to a logical pixel, as when it began.
    zoom: f64,
}

impl Drag {
    /// Returns a drag of the output on `connector`, beginning with
    /// `arrangement` drawn as `view` does; none if it is not there.
    pub(super) fn begin(connector: &str, arrangement: &Arrangement, view: View) -> Option<Self> {
        let anchor = arrangement
            .outputs()
            .iter()
            .find(|other| other.setup.is_enabled && other.connector() != connector)
            .or_else(|| arrangement.output(connector))?;
        let on_screen = view.on_screen(View::layout_area(anchor, arrangement));
        Some(Self {
            connector: connector.to_owned(),
            start: arrangement.clone(),
            anchor: anchor.connector().to_owned(),
            anchor_on_screen: [on_screen.x, on_screen.y],
            zoom: view.zoom,
        })
    }

    /// Returns whether it still drags among the outputs of `arrangement`.
    pub(super) fn is_of(&self, arrangement: &Arrangement) -> bool {
        self.start.has_the_outputs_of(arrangement)
    }

    /// Returns the view that draws the anchor of `arrangement` where it was.
    pub(super) fn view(&self, arrangement: &Arrangement) -> Option<View> {
        let anchor = arrangement.output(&self.anchor)?;
        let layout = View::layout_area(anchor, arrangement);
        Some(View {
            origin: [
                self.anchor_on_screen[0] - layout.x * self.zoom,
                self.anchor_on_screen[1] - layout.y * self.zoom,
            ],
            zoom: self.zoom,
        })
    }

    /// Returns the outputs with the one dragged where the pointer, `moved`
    /// pixels from where it began, has taken it.
    pub(super) fn arrangement(&self, moved: [f64; 2]) -> Arrangement {
        let mut arrangement = self.start.clone();
        if let Some(output) = self.start.output(&self.connector) {
            let [x, y] = output.setup.position;
            #[expect(
                clippy::cast_possible_truncation,
                reason = "a drag within the window is a small number of pixels"
            )]
            let by = moved.map(|pixels| (pixels / self.zoom).round() as i32);
            arrangement.move_to(&self.connector, [x + by[0], y + by[1]]);
        }
        arrangement
    }
}

#[cfg(test)]
mod tests {
    use vaht_ipc::{ModeDescription, OutputDescription, OutputTransform};

    use super::*;

    /// Returns two outputs of 1920 by 1080 side by side.
    fn side_by_side() -> Arrangement {
        let mode = ModeDescription {
            width: 1920,
            height: 1080,
            refresh_millihertz: 60_000,
        };
        let output = |connector: &str, x: i32| OutputDescription {
            connector: connector.to_owned(),
            make: String::new(),
            model: String::new(),
            serial: String::new(),
            is_enabled: true,
            is_primary: x == 0,
            mode: Some(mode),
            modes: vec![mode],
            preferred_mode: Some(mode),
            position: [x, 0],
            scale: 1.0,
            transform: OutputTransform::Normal,
            vrr: vaht_ipc::Vrr::default(),
            hdr: false,
            is_scanned_out: false,
        };
        Arrangement::of(&[output("DP-1", 0), output("DP-2", 1920)])
    }

    #[test]
    fn the_outputs_are_fitted_to_the_middle_of_the_picture() {
        let arrangement = side_by_side();
        let view = View::fitting(&arrangement, [3840.0 + 48.0, 1080.0 + 48.0 + 200.0]);
        let first = view.on_screen(View::layout_area(&arrangement.outputs()[0], &arrangement));
        assert_eq!(first.width, 1920.0, "full size: the width fits exactly");
        assert_eq!(first.x, MARGIN);
        assert_eq!(first.y, MARGIN + 100.0, "centered down");
    }

    #[test]
    fn a_picture_is_as_large_as_the_output_needing_the_most_has_it() {
        let arrangement = side_by_side();
        let place = |connector: &str, size: [u32; 2]| FramePlace {
            connector: connector.to_owned(),
            size,
        };
        // The first needs a tenth of its size for its width, the second a
        // fifth for its height.
        let places = [
            place("DP-1", [192, 50]),
            place("DP-2", [100, 216]),
            place("unplugged", [9000, 9000]),
        ];
        let size = View::size_for(&arrangement, &places);
        assert_eq!(size, [768.0 + 48.0, 216.0 + 48.0]);
        let view = View::fitting(&arrangement, size);
        let second = view.on_screen(View::layout_area(&arrangement.outputs()[1], &arrangement));
        assert_eq!([second.width, second.height], [384.0, 216.0]);
    }

    #[test]
    fn what_a_frame_holds_is_placed_in_the_output_it_is_stretched_over() {
        let output = Area {
            x: 10.0,
            y: 20.0,
            width: 400.0,
            height: 200.0,
        };
        let content = AreaDescription {
            x: 1,
            y: 25,
            width: 198,
            height: 74,
        };
        let inside = output.within(content, [200, 100]);
        assert_eq!(
            [inside.x, inside.y, inside.width, inside.height],
            [12.0, 70.0, 396.0, 148.0]
        );
    }

    #[test]
    fn a_dragged_output_moves_by_the_pointer_in_logical_pixels_from_where_it_began() {
        let arrangement = side_by_side();
        let view = View::fitting(&arrangement, [1000.0, 300.0]);
        let drag =
            Drag::begin("DP-2", &arrangement, view).expect("the test's arrangement has the output");
        // Past the distance its edges catch at.
        let moved = drag.arrangement([0.0, 200.0 * view.zoom]);
        assert_eq!(
            moved
                .output("DP-2")
                .expect("the test's arrangement has the output")
                .setup
                .position,
            [1920, 200]
        );
        let back = drag.arrangement([0.0, 0.0]);
        assert_eq!(
            back.output("DP-2")
                .expect("the test's arrangement has the output")
                .setup
                .position,
            [1920, 0]
        );
    }

    #[test]
    fn while_dragged_the_other_output_stays_where_it_is_drawn() {
        let arrangement = side_by_side();
        let view = View::fitting(&arrangement, [1000.0, 300.0]);
        let drag =
            Drag::begin("DP-2", &arrangement, view).expect("the test's arrangement has the output");
        let moved = drag.arrangement([-600.0, 200.0]);
        let anchored = drag.view(&moved).expect("the anchor is there");
        let place = |view: View, arrangement: &Arrangement| {
            let output = arrangement
                .output("DP-1")
                .expect("the test's arrangement has the output");
            view.on_screen(View::layout_area(output, arrangement))
        };
        assert_eq!(place(anchored, &moved), place(view, &arrangement));
    }
}
