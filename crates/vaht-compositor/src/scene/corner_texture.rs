//! The arcs at an outline's rounded corners, as the renderer takes them.
//!
//! The line around a rounded window frame, menu or outline is straight along
//! its sides and an arc at each rounded corner ([`CornerArc`]).
//! [`CornerTextures`] paints each corner's arc when it changes, and makes
//! the elements that draw them.

use smithay::utils::{Logical, Rectangle, Scale};
use vaht_ui::{Color, Corner, CornerArc, CornerRadii};

use super::{PanelTexture, SceneItem};

/// The arcs of an outline's four corners, in [`Corner`]'s order.
#[derive(Debug)]
pub(crate) struct CornerTextures([CornerTexture; 4]);

impl CornerTextures {
    /// Creates corners with no arcs yet.
    pub(crate) fn new() -> Self {
        Self(std::array::from_fn(|_| CornerTexture::new()))
    }

    /// Paints the arcs of `corners`, `line_width` wide in `color`, with
    /// `scale` pixels to a logical one; each only if it changed.
    pub(crate) fn update(
        &mut self,
        corners: CornerRadii,
        line_width: u32,
        color: Color,
        scale: f64,
    ) {
        for (texture, corner) in self
            .0
            .iter_mut()
            .zip(<Corner as strum::IntoEnumIterator>::iter())
        {
            let arc = CornerArc {
                corner,
                radius: corners.radius(corner),
                line_width,
                color,
            };
            texture.update(arc, scale);
        }
    }

    /// Returns the elements that draw the arcs in the corners of `outer`,
    /// as round as `corners` says, at opacity `alpha`.
    pub(crate) fn items(
        &self,
        outer: Rectangle<i32, Logical>,
        corners: CornerRadii,
        scale: Scale<f64>,
        alpha: f32,
    ) -> impl Iterator<Item = SceneItem> + '_ {
        self.0
            .iter()
            .zip(<Corner as strum::IntoEnumIterator>::iter())
            .filter_map(move |(texture, corner)| {
                texture.item(Self::square(outer, corner, corners), scale, alpha)
            })
    }

    /// Returns where the square of `corner`'s arc is: as wide as its
    /// radius, in that corner of `outer`; empty for a square corner.
    pub(crate) fn square(
        outer: Rectangle<i32, Logical>,
        corner: Corner,
        corners: CornerRadii,
    ) -> Rectangle<i32, Logical> {
        let radius = i32::try_from(corners.radius(corner)).unwrap_or(0);
        let x = if corner.is_left() {
            outer.loc.x
        } else {
            outer.loc.x + outer.size.w - radius
        };
        let y = if corner.is_top() {
            outer.loc.y
        } else {
            outer.loc.y + outer.size.h - radius
        };
        Rectangle::new((x, y).into(), (radius, radius).into())
    }
}

/// One corner's arc, painted when it changes.
#[derive(Debug)]
struct CornerTexture {
    /// The arc last painted, and the scale it was painted at; none before
    /// the first.
    arc: Option<(CornerArc, f64)>,
    /// Its pixels; empty for a square corner.
    texture: PanelTexture,
    /// Counts the arcs painted, so the texture knows new pixels.
    generation: u64,
}

impl CornerTexture {
    /// Creates a corner with no arc yet.
    fn new() -> Self {
        Self {
            arc: None,
            texture: PanelTexture::new(),
            generation: 0,
        }
    }

    /// Paints `arc` with `scale` pixels to a logical one, if it is not the one
    /// painted already.
    ///
    /// It is drawn the size of its square.
    fn update(&mut self, arc: CornerArc, scale: f64) {
        #[expect(
            clippy::float_cmp,
            reason = "a scale that is what it was, exactly, paints the same"
        )]
        if self
            .arc
            .is_some_and(|(known, known_scale)| known == arc && known_scale == scale)
        {
            return;
        }
        self.arc = Some((arc, scale));
        if let Some(pixels) = arc.paint_scaled(scale) {
            self.generation += 1;
            let side = i32::try_from(arc.radius).unwrap_or(i32::MAX);
            self.texture
                .upload_sized(&pixels, (side, side).into(), self.generation);
        }
    }

    /// Returns the element that draws the arc in `square` at opacity
    /// `alpha`; none for a square corner.
    fn item(
        &self,
        square: Rectangle<i32, Logical>,
        scale: Scale<f64>,
        alpha: f32,
    ) -> Option<SceneItem> {
        if square.is_empty() {
            return None;
        }
        self.texture.item(square.loc, scale, alpha)
    }
}
