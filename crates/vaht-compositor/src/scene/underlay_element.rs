//! What lies under a window that is opaque all over.
//!
//! The parts of a window's frame and its content are elements of their own, so
//! the damage tracker knows of no single area that hides what is under the
//! window: each part would be told apart from everything below it, each frame.
//! Where the parts leave no gap, the window's lowest element is an
//! [`UnderlayElement`]. It draws nothing, being hidden, and says that the whole
//! window is opaque, so what is under it is not drawn at all.

use smithay::backend::renderer::Renderer;
use smithay::backend::renderer::element::{Element, Id, Kind, RenderElement, UnderlyingStorage};
use smithay::backend::renderer::utils::{CommitCounter, OpaqueRegions};
use smithay::utils::user_data::UserDataMap;
use smithay::utils::{Buffer, Physical, Rectangle, Scale};

/// An area that the elements above it hide.
#[derive(Debug, Clone)]
pub(crate) struct UnderlayElement {
    /// What the renderer knows it by.
    id: Id,
    /// Where it is, in the output's pixels.
    area: Rectangle<i32, Physical>,
}

impl UnderlayElement {
    /// Returns the one known by `id` that covers `area`, if the `opaque` areas
    /// of the elements above it leave no gap in that; all are in the output's
    /// pixels.
    pub(crate) fn hidden_by(
        opaque: impl IntoIterator<Item = Rectangle<i32, Physical>>,
        id: &Id,
        area: Rectangle<i32, Physical>,
    ) -> Option<Self> {
        (!area.is_empty() && area.subtract_rects(opaque).is_empty()).then(|| Self {
            id: id.clone(),
            area,
        })
    }
}

impl Element for UnderlayElement {
    fn id(&self) -> &Id {
        &self.id
    }

    fn current_commit(&self) -> CommitCounter {
        // It never looks like anything, so never like anything else.
        CommitCounter::default()
    }

    fn src(&self) -> Rectangle<f64, Buffer> {
        Rectangle::default()
    }

    fn geometry(&self, _scale: Scale<f64>) -> Rectangle<i32, Physical> {
        self.area
    }

    fn opaque_regions(&self, _scale: Scale<f64>) -> OpaqueRegions<i32, Physical> {
        OpaqueRegions::from_slice(&[Rectangle::from_size(self.area.size)])
    }

    fn kind(&self) -> Kind {
        Kind::Unspecified
    }
}

impl<R: Renderer> RenderElement<R> for UnderlayElement {
    fn draw(
        &self,
        _frame: &mut R::Frame<'_, '_>,
        _src: Rectangle<f64, Buffer>,
        _dst: Rectangle<i32, Physical>,
        _damage: &[Rectangle<i32, Physical>],
        _opaque_regions: &[Rectangle<i32, Physical>],
        _cache: Option<&UserDataMap>,
    ) -> Result<(), R::Error> {
        // What is above it covers every pixel of it.
        Ok(())
    }

    fn underlying_storage(&self, _renderer: &mut R) -> Option<UnderlyingStorage<'_>> {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Returns a rectangle.
    fn area(x: i32, y: i32, width: i32, height: i32) -> Rectangle<i32, Physical> {
        Rectangle::new((x, y).into(), (width, height).into())
    }

    #[test]
    fn it_is_only_under_what_leaves_no_gap() {
        let id = Id::new();
        let window = area(3, 5, 40, 30);
        let under = |opaque: &[_]| UnderlayElement::hidden_by(opaque.iter().copied(), &id, window);
        let whole = under(&[area(0, 0, 50, 15), area(3, 15, 40, 20)]).expect("it is hidden");
        assert_eq!(
            whole.opaque_regions(1.0.into()).as_ref(),
            [Rectangle::from_size((40, 30).into())]
        );
        assert!(under(&[area(0, 0, 50, 15), area(3, 16, 40, 19)]).is_none());
        assert!(under(&[]).is_none());
    }
}
