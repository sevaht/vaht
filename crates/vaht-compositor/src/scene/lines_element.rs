//! The lines of a window's frame, drawn as one element.
//!
//! What the damage tracker does in a frame grows with the elements it is
//! given, and with the square of the opaque areas they name. A frame has up to
//! eight lines, all of one color, so they are one [`LinesElement`]: known by
//! one id, and drawing each line by itself, so nothing is drawn between them.

use smithay::backend::renderer::element::{Element, Id, Kind, RenderElement, UnderlyingStorage};
use smithay::backend::renderer::utils::{CommitCounter, OpaqueRegions};
use smithay::backend::renderer::{Color32F, Frame as _, Renderer};
use smithay::utils::user_data::UserDataMap;
use smithay::utils::{Buffer, Logical, Physical, Point, Rectangle, Scale};

/// What the renderer knows a set of lines by, and which color and places they
/// have now.
#[derive(Debug)]
pub(crate) struct LinesBuffer {
    /// What the renderer knows them by.
    id: Id,
    /// Counts the changes of the color or of where the lines are in the frame.
    commit: CommitCounter,
    /// Their color, premultiplied.
    color: Color32F,
    /// Where they are, relative to the frame; none is empty.
    lines: Vec<Rectangle<i32, Logical>>,
}

impl LinesBuffer {
    /// Creates a set of no lines.
    pub(crate) fn new() -> Self {
        Self {
            id: Id::new(),
            commit: CommitCounter::default(),
            color: Color32F::TRANSPARENT,
            lines: Vec::new(),
        }
    }

    /// Takes the `lines` of the frame whose corner is that of `outer`, in
    /// `color`, which is premultiplied; those that are empty are left out.
    pub(crate) fn update(
        &mut self,
        outer: Rectangle<i32, Logical>,
        lines: &[Rectangle<i32, Logical>],
        color: impl Into<Color32F>,
    ) {
        let color = color.into();
        let relative = lines
            .iter()
            .filter(|line| !line.is_empty())
            .map(|line| Rectangle::new(line.loc - outer.loc, line.size));
        if self.color == color && relative.clone().eq(self.lines.iter().copied()) {
            return;
        }
        self.color = color;
        self.lines.clear();
        self.lines.extend(relative);
        self.commit.increment();
    }

    /// Returns the element that draws the lines of the frame covering `outer`,
    /// at `scale` and opacity `alpha`; none if there are none.
    pub(crate) fn element(
        &self,
        outer: Rectangle<i32, Logical>,
        scale: Scale<f64>,
        alpha: f32,
    ) -> Option<LinesElement> {
        // Each as large and where a rectangle of its own would be.
        let mut lines: Vec<Rectangle<i32, Physical>> = self
            .lines
            .iter()
            .map(|line| {
                Rectangle::new(
                    (line.loc + outer.loc).to_physical_precise_round(scale),
                    line.size.to_physical_precise_round(scale),
                )
            })
            .collect();
        let geometry = lines.iter().copied().reduce(Rectangle::merge)?;
        for line in &mut lines {
            line.loc -= geometry.loc;
        }
        let rounded_by = outer.loc.to_f64().to_physical(scale) - geometry.loc.to_f64();
        Some(LinesElement {
            id: self.id.clone(),
            commit: self.commit,
            geometry,
            rounded_by,
            lines,
            color: self.color * alpha,
        })
    }
}

/// Lines of one color, as the renderer draws them.
#[derive(Debug, Clone)]
pub(crate) struct LinesElement {
    /// What the renderer knows them by.
    id: Id,
    /// Which color and places they have.
    commit: CommitCounter,
    /// The area they span, in the output's pixels.
    geometry: Rectangle<i32, Physical>,
    /// How far the frame's corner is from that area's.
    ///
    /// At a fractional scale it is part of a pixel, which decides how each line
    /// is rounded.
    rounded_by: Point<f64, Physical>,
    /// The lines, relative to that area.
    lines: Vec<Rectangle<i32, Physical>>,
    /// Their color, premultiplied.
    color: Color32F,
}

impl LinesElement {
    /// Returns the areas it is opaque over, in the output's pixels.
    pub(crate) fn opaque_areas(&self) -> impl Iterator<Item = Rectangle<i32, Physical>> {
        self.lines
            .iter()
            .filter(|_| self.color.is_opaque())
            .map(|line| Rectangle::new(line.loc + self.geometry.loc, line.size))
    }

    /// Returns this in the color `change` makes of its own.
    pub(crate) fn recolored(self, change: impl FnOnce(Color32F) -> Color32F) -> Self {
        Self {
            color: change(self.color),
            ..self
        }
    }
}

impl Element for LinesElement {
    fn id(&self) -> &Id {
        &self.id
    }

    fn current_commit(&self) -> CommitCounter {
        self.commit
    }

    fn src(&self) -> Rectangle<f64, Buffer> {
        // It has no pixels to take a part of. But the damage tracker draws all
        // of it again if this changes, and it is to: at a scale below one, lines
        // may move within an area that does not.
        let size = self.geometry.size;
        Rectangle::new(
            (self.rounded_by.x, self.rounded_by.y).into(),
            (f64::from(size.w), f64::from(size.h)).into(),
        )
    }

    fn geometry(&self, _scale: Scale<f64>) -> Rectangle<i32, Physical> {
        self.geometry
    }

    fn opaque_regions(&self, _scale: Scale<f64>) -> OpaqueRegions<i32, Physical> {
        // Thin as they are, they hide less than telling them apart costs.
        OpaqueRegions::default()
    }

    fn alpha(&self) -> f32 {
        self.color.a()
    }

    fn kind(&self) -> Kind {
        Kind::Unspecified
    }
}

impl<R: Renderer> RenderElement<R> for LinesElement {
    fn draw(
        &self,
        frame: &mut R::Frame<'_, '_>,
        _src: Rectangle<f64, Buffer>,
        dst: Rectangle<i32, Physical>,
        damage: &[Rectangle<i32, Physical>],
        _opaque_regions: &[Rectangle<i32, Physical>],
        _cache: Option<&UserDataMap>,
    ) -> Result<(), R::Error> {
        for line in &self.lines {
            let damage: Vec<_> = damage
                .iter()
                .filter_map(|damaged| damaged.intersection(*line))
                .map(|damaged| Rectangle::new(damaged.loc - line.loc, damaged.size))
                .collect();
            if !damage.is_empty() {
                let line = Rectangle::new(line.loc + dst.loc, line.size);
                frame.draw_solid(line, &damage, self.color)?;
            }
        }
        Ok(())
    }

    fn underlying_storage(&self, _renderer: &mut R) -> Option<UnderlyingStorage<'_>> {
        // A plane of one color would fill what is between the lines.
        None
    }
}

#[cfg(test)]
mod tests {
    use std::sync::LazyLock;

    use rstest::rstest;
    use smithay::backend::allocator::Fourcc;
    use smithay::backend::renderer::damage::OutputDamageTracker;
    use smithay::backend::renderer::element::solid::SolidColorRenderElement;
    use smithay::backend::renderer::pixman::PixmanRenderer;
    use smithay::backend::renderer::{Bind as _, ExportMem as _, Offscreen as _};
    use smithay::utils::Transform;

    use super::*;

    /// What the frame of the tests covers.
    static OUTER: LazyLock<Rectangle<i32, Logical>> = LazyLock::new(|| area(3, 5, 40, 30));
    /// An opaque color.
    const RED: [f32; 4] = [1.0, 0.0, 0.0, 1.0];

    /// Returns a rectangle.
    fn area(x: i32, y: i32, width: i32, height: i32) -> Rectangle<i32, Logical> {
        Rectangle::new((x, y).into(), (width, height).into())
    }

    /// Returns the lines around [`OUTER`], one pixel wide, the first empty.
    fn lines() -> [Rectangle<i32, Logical>; 5] {
        [
            Rectangle::default(),
            area(3, 5, 40, 1),
            area(3, 34, 40, 1),
            area(3, 5, 1, 30),
            area(42, 5, 1, 30),
        ]
    }

    /// Returns a buffer of [`lines`] in `color`.
    fn buffer(color: [f32; 4]) -> LinesBuffer {
        let mut buffer = LinesBuffer::new();
        buffer.update(*OUTER, &lines(), color);
        buffer
    }

    /// Returns the pixels of 100x100 on which `elements` are drawn at `scale`.
    fn drawn<E: RenderElement<PixmanRenderer>>(elements: &[E], scale: f64) -> Vec<u8> {
        let mut renderer = PixmanRenderer::new().expect("a renderer");
        let mut target = renderer
            .create_buffer(Fourcc::Argb8888, (100, 100).into())
            .expect("a small buffer");
        let mut framebuffer = renderer.bind(&mut target).expect("its own buffer");
        OutputDamageTracker::new((100, 100), scale, Transform::Normal)
            .render_output(
                &mut renderer,
                &mut framebuffer,
                0,
                elements,
                [0.0, 0.0, 1.0, 1.0],
            )
            .expect("solid colors are drawn");
        let whole = Rectangle::from_size((100, 100).into());
        let copy = renderer
            .copy_framebuffer(&framebuffer, whole, Fourcc::Argb8888)
            .expect("a buffer in memory is copied");
        renderer
            .map_texture(&copy)
            .expect("a copy in memory is read")
            .to_vec()
    }

    #[rstest]
    #[case::opaque(RED, 1.0)]
    #[case::scaled(RED, 1.25)]
    #[case::scaled_more(RED, 1.7)]
    #[case::translucent([0.5, 0.0, 0.0, 0.5], 1.0)]
    fn they_look_as_a_rectangle_for_each_does(#[case] color: [f32; 4], #[case] scale: f64) {
        let together = buffer(color)
            .element(*OUTER, scale.into(), 1.0)
            .expect("there are lines");
        let mut separate = lines().map(|line| {
            SolidColorRenderElement::new(
                Id::new(),
                Rectangle::new(
                    line.loc.to_physical_precise_round(scale),
                    line.size.to_physical_precise_round(scale),
                ),
                CommitCounter::default(),
                color,
                Kind::Unspecified,
            )
        });
        separate.reverse();
        let expected = drawn(&separate, scale);
        assert_eq!(drawn(&[together], scale), expected);
        let blue = [255, 0, 0, 255];
        assert!(expected.as_chunks().0.iter().any(|pixel| *pixel != blue));
    }

    #[test]
    fn only_lines_of_an_opaque_color_are_opaque() {
        let opaque = |color| {
            let element = buffer(color).element(*OUTER, 1.0.into(), 1.0);
            element
                .expect("there are lines")
                .opaque_areas()
                .collect::<Vec<_>>()
        };
        assert_eq!(
            opaque(RED),
            lines()[1..]
                .iter()
                .map(|line| line.to_physical(1))
                .collect::<Vec<_>>()
        );
        assert_eq!(opaque([0.5, 0.0, 0.0, 0.5]), []);
    }

    #[test]
    fn a_frame_without_lines_has_no_element() {
        let element = LinesBuffer::new().element(*OUTER, 1.0.into(), 1.0);
        assert!(element.is_none());
    }

    #[test]
    fn they_are_drawn_again_when_they_round_otherwise_in_the_same_area() {
        // The upright one is at 3 of 41 pixels, and lands on another pixel.
        let at = |x| {
            let mut buffer = LinesBuffer::new();
            let outer = area(x, 5, 41, 30);
            let lines = [area(x, 5, 41, 1), area(x + 3, 5, 1, 30)];
            buffer.update(outer, &lines, RED);
            let element = buffer.element(outer, 0.5.into(), 1.0);
            element.expect("there are lines")
        };
        let (first, second) = (at(3), at(4));
        assert_eq!(first.geometry(0.5.into()), second.geometry(0.5.into()));
        assert_ne!(first.lines, second.lines, "a line moved");
        assert_ne!(first.src(), second.src(), "and that is told");
    }

    #[test]
    fn they_are_drawn_again_when_they_change_and_not_when_the_window_moves() {
        let mut buffer = buffer(RED);
        let first = buffer.commit;
        let by =
            |line: Rectangle<i32, Logical>| Rectangle::new(line.loc + Point::new(9, 9), line.size);
        // The empty line stays where it is: no window moves one it lacks.
        let mut moved = lines().map(by);
        moved[0] = Rectangle::default();
        buffer.update(by(*OUTER), &moved, RED);
        assert_eq!(buffer.commit, first, "moved with the window");
        buffer.update(by(*OUTER), &lines().map(by), [0.0, 1.0, 0.0, 1.0]);
        let recolored = buffer.commit;
        assert_ne!(recolored, first);
        buffer.update(by(*OUTER), &lines().map(by)[..3], [0.0, 1.0, 0.0, 1.0]);
        assert_ne!(buffer.commit, recolored, "fewer lines");
    }
}
