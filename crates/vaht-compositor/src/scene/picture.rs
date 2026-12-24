//! What one output, or one captured window, shows, as owned data.
//!
//! A [`Scene`](super::Scene) is built from the state of the compositor's
//! control thread, and reading a client's surface for it takes that
//! surface's lock. A [`Picture`] is what the scene reads, copied: every
//! part of a frame as a [`SceneItem`] that needs no renderer and shares no
//! lock, in the order they are drawn. Realizing it, with the renderer, makes
//! the elements the damage tracker draws; that is the only step that talks
//! to the GPU, so it can happen elsewhere than where the scene was read.

use smithay::backend::renderer::element::solid::{SolidColorBuffer, SolidColorRenderElement};
use smithay::backend::renderer::element::utils::{Relocate, RelocateRenderElement};
use smithay::backend::renderer::element::{Id, Kind, RenderElementStates};
use smithay::utils::{Logical, Physical, Point, Rectangle, Scale};
use vaht_ui::Color;

use super::color_element::{self, ColorElement};
use super::{
    BlurElement, OutputElement, PanelPlacement, Realizer, SceneElement, SceneRenderer,
    ShapedElement, SurfaceSnapshot,
};
use crate::color::{Conversion, ImageDescription};

/// One drawable part of a frame, before any renderer has seen it.
#[derive(Debug)]
pub(crate) enum SceneItem {
    /// A client surface: a window, one of its subsurfaces, or a popup.
    Surface(SurfaceSnapshot),
    /// A picture vaht painted itself, such as a titlebar.
    Panel(PanelPlacement),
    /// A plain colored rectangle, such as a border line.
    Solid(SolidColorRenderElement),
    /// A client surface drawn only inside its window's shape (an X11
    /// window's X Shape).
    Shaped {
        /// The client surface drawn, as it was when the scene was made.
        surface: SurfaceSnapshot,
        /// The shape's rectangles, relative to the window.
        clip: Vec<Rectangle<i32, Physical>>,
        /// Where the window's top left corner is.
        window_corner: Point<i32, Physical>,
        /// What the renderer knows the clipped surface by: the shape's.
        id: Id,
        /// How much larger than logical sizes it is drawn.
        scale: Scale<f64>,
    },
    /// What is behind part of a surface, blurred, as its program asks.
    Blur(BlurElement),
}

impl SceneItem {
    /// Returns the item that draws `buffer` over `area` at opacity `alpha`;
    /// none for an empty area.
    pub(crate) fn solid(
        buffer: &SolidColorBuffer,
        area: Rectangle<i32, Logical>,
        scale: Scale<f64>,
        alpha: f32,
    ) -> Option<Self> {
        (!area.is_empty()).then(|| {
            Self::Solid(SolidColorRenderElement::from_buffer(
                buffer,
                area.loc.to_physical_precise_round(scale),
                scale,
                alpha,
                Kind::Unspecified,
            ))
        })
    }

    /// Returns `color` as a solid buffer takes it: premultiplied by its
    /// alpha, as Smithay draws such colors.
    pub(crate) fn solid_color(color: Color) -> [f32; 4] {
        let alpha = f32::from(color.alpha) / f32::from(u8::MAX);
        let [red, green, blue] = [color.red, color.green, color.blue]
            .map(|channel| f32::from(channel) / f32::from(u8::MAX) * alpha);
        [red, green, blue, alpha]
    }

    /// Returns what the client surface this draws said its pixels mean;
    /// none for anything vaht draws, which is in sRGB.
    const fn description(&self) -> Option<ImageDescription> {
        match self {
            Self::Surface(surface) | Self::Shaped { surface, .. } => Some(surface.description()),
            Self::Panel(_) | Self::Solid(_) | Self::Blur(_) => None,
        }
    }

    /// Returns the element that draws this; none for a surface whose buffer
    /// could not be imported.
    fn realize<R>(self, realizer: &mut Realizer<'_, R>) -> Option<SceneElement<R>>
    where
        R: SceneRenderer,
        R::TextureId: Send + Clone + 'static,
    {
        match self {
            Self::Surface(surface) => realizer.surface(surface).map(SceneElement::Surface),
            Self::Panel(placement) => realizer.panel(&placement),
            Self::Solid(solid) => Some(SceneElement::Solid(solid)),
            Self::Shaped {
                surface,
                clip,
                window_corner,
                id,
                scale,
            } => realizer.surface(surface).map(|element| {
                SceneElement::Shaped(ShapedElement::new(
                    element,
                    &clip,
                    window_corner,
                    (id, scale),
                ))
            }),
            Self::Blur(blur) => Some(SceneElement::Blur(blur)),
        }
    }
}

/// What one output or window shows, topmost first.
///
/// It also says how its colors and place are to be turned into the target's.
#[derive(Debug)]
pub(crate) struct Picture {
    /// The parts, topmost first, as damage tracking expects.
    pub(crate) items: Vec<SceneItem>,
    /// The colors the picture is drawn in.
    pub(crate) target: ImageDescription,
    /// How far everything is moved: to be relative to the target's corner.
    pub(crate) offset: Point<i32, Physical>,
    /// How much larger than logical sizes it is drawn.
    pub(crate) scale: Scale<f64>,
}

/// The client surfaces of a picture drawn clipped to their windows' shapes,
/// each by what the renderer knows the clipped element by.
///
/// Smithay finds the output a surface shows on, for its presentation and
/// buffer feedback, by the surface's own element in a frame's states; a
/// clipped surface is drawn by an element of the shape's instead.
#[derive(Debug, Default)]
pub(crate) struct ClippedSurfaces(Vec<(Id, Id)>);

impl ClippedSurfaces {
    /// Gives each clipped surface, in `states`, the state of the element
    /// that drew it.
    pub(crate) fn add_to(&self, states: &mut RenderElementStates) {
        for (clipped, surface) in &self.0 {
            if let Some(state) = states.states.get(clipped).copied() {
                states.states.insert(surface.clone(), state);
            }
        }
    }
}

impl Picture {
    /// Returns the surfaces it draws clipped to their windows' shapes.
    pub(crate) fn clipped_surfaces(&self) -> ClippedSurfaces {
        ClippedSurfaces(
            self.items
                .iter()
                .filter_map(|item| match item {
                    SceneItem::Shaped { surface, id, .. } => {
                        Some((id.clone(), surface.id().clone()))
                    }
                    SceneItem::Surface(_)
                    | SceneItem::Panel(_)
                    | SceneItem::Solid(_)
                    | SceneItem::Blur(_) => None,
                })
                .collect(),
        )
    }

    /// Returns the elements that draw it, moved by its offset and in its
    /// target's colors.
    ///
    /// Each surface's, clipped or not, from what it said its pixels mean,
    /// everything else from sRGB.
    pub(crate) fn realize<R>(self, realizer: &mut Realizer<'_, R>) -> Vec<OutputElement<R>>
    where
        R: SceneRenderer,
        R::TextureId: Send + Clone + 'static,
    {
        let from_srgb = Conversion::new(ImageDescription::SRGB, self.target);
        let (offset, scale, target) = (self.offset, self.scale, self.target);
        let moved =
            |element| RelocateRenderElement::from_element(element, offset, Relocate::Relative);
        self.items
            .into_iter()
            .filter_map(|item| {
                let described = item.description();
                Some((item.realize(realizer)?, described))
            })
            .map(|(element, described)| match element {
                // A blur copies what is drawn: it is in the output's
                // colors already.
                SceneElement::Blur(_) => ColorElement::unconverted(moved(element)),
                // A solid color is drawn without a texture: converted now.
                SceneElement::Solid(solid) if !from_srgb.is_identity() => {
                    ColorElement::unconverted(moved(SceneElement::Solid(
                        color_element::convert_solid(&solid, &from_srgb, scale),
                    )))
                }
                other @ (SceneElement::Surface(_)
                | SceneElement::Shaped(_)
                | SceneElement::Panel(_)
                | SceneElement::Region(_)
                | SceneElement::Solid(_)
                | SceneElement::_GenericCatcher(_)) => {
                    let conversion = described
                        .filter(|source| *source != ImageDescription::SRGB)
                        .map_or(from_srgb, |source| Conversion::new(source, target));
                    ColorElement::new(moved(other), &conversion)
                }
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Fails to compile unless `T` may move to another thread.
    const fn is_send<T: Send>() {}

    #[test]
    fn a_picture_may_move_to_the_thread_that_draws_it() {
        is_send::<Picture>();
    }

    #[test]
    fn a_solid_color_is_premultiplied_as_smithay_draws_it() {
        let [red, green, blue, alpha] = SceneItem::solid_color(Color::rgba(255, 0, 102, 51));
        assert!((alpha - 0.2).abs() < 1e-6);
        assert!((red - 0.2).abs() < 1e-6, "{red}");
        assert!(green.abs() < 1e-6);
        assert!((blue - 0.08).abs() < 1e-6, "{blue}");
        assert_eq!(SceneItem::solid_color(Color::rgb(255, 255, 255)), [1.0; 4]);
    }
}
