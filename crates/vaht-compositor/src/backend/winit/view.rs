//! Where each output shows in the host window.
//!
//! The window is a view of the whole layout: every output where the others
//! see it, all scaled alike to fit, in the middle of the window. A window of
//! the layout's own size shows each pixel as one.

use smithay::utils::{Logical, Physical, Point, Rectangle, Size};

/// The layout of the outputs, scaled to fit a window.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct WindowView {
    /// The window's size.
    window: Size<i32, Physical>,
    /// The smallest area holding every output, in the layout.
    bounds: Rectangle<i32, Logical>,
    /// How many of the window's pixels a logical one takes.
    scale: f64,
    /// Where the top left corner of `bounds` is in the window.
    origin: Point<f64, Physical>,
}

impl WindowView {
    /// How wide the line between two outputs is, in the window's pixels.
    const SEAM: i32 = 2;

    /// Fits outputs at `areas` in a `window`; none if either has no size.
    pub(super) fn fitting(
        window: Size<i32, Physical>,
        areas: &[Rectangle<i32, Logical>],
    ) -> Option<Self> {
        let bounds = areas.iter().copied().reduce(Rectangle::merge)?;
        if window.is_empty() || bounds.is_empty() {
            return None;
        }
        let (wide, high) = (f64::from(window.w), f64::from(window.h));
        let (layout_wide, layout_high) = (f64::from(bounds.size.w), f64::from(bounds.size.h));
        let scale = (wide / layout_wide).min(high / layout_high);
        // On a whole pixel, so a view that is not scaled is not blurred.
        let origin = Point::from((
            ((wide - layout_wide * scale) / 2.0).floor(),
            ((high - layout_high * scale) / 2.0).floor(),
        ));
        Some(Self {
            window,
            bounds,
            scale,
            origin,
        })
    }

    /// Returns where `area` of the layout shows in the window.
    ///
    /// Areas that touch in the layout touch in the window too.
    pub(super) fn shown(&self, area: Rectangle<i32, Logical>) -> Rectangle<i32, Physical> {
        let in_window = |corner: Point<i32, Logical>| {
            let from_origin = (corner - self.bounds.loc).to_f64();
            Point::<f64, Physical>::from((
                from_origin.x.mul_add(self.scale, self.origin.x),
                from_origin.y.mul_add(self.scale, self.origin.y),
            ))
            .to_i32_round()
        };
        Rectangle::from_extremities(in_window(area.loc), in_window(area.loc + area.size))
    }

    /// Returns the lines that part outputs at `areas` which touch, so that two
    /// that look alike are told apart.
    pub(super) fn seams(&self, areas: &[Rectangle<i32, Logical>]) -> Vec<Rectangle<i32, Physical>> {
        let mut seams = Vec::new();
        for area in areas {
            let shown = self.shown(*area);
            let far = area.loc + area.size;
            let has_one_left = areas.iter().any(|other| {
                let end = other.loc + other.size;
                end.x == area.loc.x && other.loc.y < far.y && area.loc.y < end.y
            });
            let has_one_above = areas.iter().any(|other| {
                let end = other.loc + other.size;
                end.y == area.loc.y && other.loc.x < far.x && area.loc.x < end.x
            });
            if has_one_left {
                seams.push(Rectangle::new(
                    (shown.loc.x - Self::SEAM / 2, shown.loc.y).into(),
                    (Self::SEAM, shown.size.h).into(),
                ));
            }
            if has_one_above {
                seams.push(Rectangle::new(
                    (shown.loc.x, shown.loc.y - Self::SEAM / 2).into(),
                    (shown.size.w, Self::SEAM).into(),
                ));
            }
        }
        seams
    }

    /// Returns the part of the layout the whole window covers.
    ///
    /// It is what a position in the window, as a share of its size, is a
    /// share of.
    pub(super) fn covered(&self) -> Rectangle<i32, Logical> {
        let origin =
            Point::<f64, Logical>::from((self.origin.x / self.scale, self.origin.y / self.scale));
        let size = Size::<f64, Logical>::from((
            f64::from(self.window.w) / self.scale,
            f64::from(self.window.h) / self.scale,
        ));
        Rectangle::new(self.bounds.loc - origin.to_i32_round(), size.to_i32_round())
    }
}

#[cfg(test)]
mod tests {
    use rstest::rstest;

    use super::*;

    /// An area of the layout at `(x, y)` of `(width, height)`.
    fn area(location: (i32, i32), size: (i32, i32)) -> Rectangle<i32, Logical> {
        Rectangle::new(location.into(), size.into())
    }

    /// An area of the window at `(x, y)` of `(width, height)`.
    fn pixels(location: (i32, i32), size: (i32, i32)) -> Rectangle<i32, Physical> {
        Rectangle::new(location.into(), size.into())
    }

    /// Two outputs of 960x600, side by side.
    fn side_by_side() -> [Rectangle<i32, Logical>; 2] {
        [area((0, 0), (960, 600)), area((960, 0), (960, 600))]
    }

    #[rstest]
    #[case::same_size((1920, 600), [pixels((0, 0), (960, 600)), pixels((960, 0), (960, 600))])]
    #[case::half((960, 300), [pixels((0, 0), (480, 300)), pixels((480, 0), (480, 300))])]
    #[case::taller((1920, 1000), [pixels((0, 200), (960, 600)), pixels((960, 200), (960, 600))])]
    #[case::wider((2121, 600), [pixels((100, 0), (960, 600)), pixels((1060, 0), (960, 600))])]
    fn outputs_fit_the_window_side_by_side(
        #[case] window: (i32, i32),
        #[case] expected: [Rectangle<i32, Physical>; 2],
    ) {
        let areas = side_by_side();
        let view = WindowView::fitting(window.into(), &areas).expect("both have a size");
        assert_eq!(areas.map(|area| view.shown(area)), expected);
    }

    #[rstest]
    #[case::same_size((1920, 600), area((0, 0), (1920, 600)))]
    #[case::half((960, 300), area((0, 0), (1920, 600)))]
    #[case::taller((1920, 1000), area((0, -200), (1920, 1000)))]
    fn the_window_covers_the_layout_and_the_space_around_it(
        #[case] window: (i32, i32),
        #[case] expected: Rectangle<i32, Logical>,
    ) {
        let view = WindowView::fitting(window.into(), &side_by_side()).expect("both have a size");
        assert_eq!(view.covered(), expected);
    }

    #[test]
    fn a_layout_that_starts_left_of_the_primary_output_shows_whole() {
        let areas = [area((0, 0), (800, 600)), area((-400, 100), (400, 300))];
        let view = WindowView::fitting((1200, 600).into(), &areas).expect("both have a size");
        assert_eq!(view.shown(areas[1]), pixels((0, 100), (400, 300)));
        assert_eq!(view.shown(areas[0]), pixels((400, 0), (800, 600)));
        assert_eq!(view.covered(), area((-400, 0), (1200, 600)));
    }

    #[test]
    fn a_line_parts_only_outputs_that_touch() {
        let areas = side_by_side();
        let view = WindowView::fitting((1920, 600).into(), &areas).expect("both have a size");
        assert_eq!(view.seams(&areas), [pixels((959, 0), (2, 600))]);

        let stacked = [area((0, 0), (800, 600)), area((0, 600), (800, 600))];
        let view = WindowView::fitting((800, 1200).into(), &stacked).expect("both have a size");
        assert_eq!(view.seams(&stacked), [pixels((0, 599), (800, 2))]);

        let apart = [area((0, 0), (800, 600)), area((900, 0), (800, 600))];
        let view = WindowView::fitting((1700, 600).into(), &apart).expect("both have a size");
        assert_eq!(view.seams(&apart), []);
    }

    #[test]
    fn nothing_shows_in_a_window_or_a_layout_without_a_size() {
        assert_eq!(WindowView::fitting((0, 0).into(), &side_by_side()), None);
        assert_eq!(WindowView::fitting((800, 600).into(), &[]), None);
    }
}
