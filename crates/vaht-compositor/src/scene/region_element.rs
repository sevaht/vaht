//! A region of a picture drawn elsewhere in the same frame.
//!
//! The damage tracker knows each element by its id, and an element drawing
//! a vaht picture takes the id of the picture's buffer. A second drawing of
//! part of that picture (the wallpaper under a pseudo-transparent window)
//! would share the id, and the tracker would take the two for one. A
//! [`RegionElement`] is that second drawing under an id of its own: it
//! draws from the same texture, and moving it changes only which part it
//! draws, so nothing is copied or uploaded.

use smithay::backend::renderer::Renderer;
use smithay::backend::renderer::element::{Element, Id, Kind, RenderElement, UnderlyingStorage};
use smithay::backend::renderer::utils::{CommitCounter, DamageSet, OpaqueRegions};
use smithay::utils::{Buffer, Physical, Point, Rectangle, Scale, Transform};

/// An element drawn under an id of its own.
#[derive(Debug)]
pub(crate) struct RegionElement<E> {
    /// What draws the region.
    inner: E,
    /// What the damage tracker knows this drawing by.
    id: Id,
}

impl<E> RegionElement<E> {
    /// `inner`, known as `id`.
    pub(crate) const fn new(inner: E, id: Id) -> Self {
        Self { inner, id }
    }
}

impl<E: Element> Element for RegionElement<E> {
    fn id(&self) -> &Id {
        &self.id
    }

    fn current_commit(&self) -> CommitCounter {
        self.inner.current_commit()
    }

    fn location(&self, scale: Scale<f64>) -> Point<i32, Physical> {
        self.inner.location(scale)
    }

    fn src(&self) -> Rectangle<f64, Buffer> {
        self.inner.src()
    }

    fn transform(&self) -> Transform {
        self.inner.transform()
    }

    fn geometry(&self, scale: Scale<f64>) -> Rectangle<i32, Physical> {
        self.inner.geometry(scale)
    }

    fn damage_since(
        &self,
        scale: Scale<f64>,
        commit: Option<CommitCounter>,
    ) -> DamageSet<i32, Physical> {
        self.inner.damage_since(scale, commit)
    }

    fn opaque_regions(&self, scale: Scale<f64>) -> OpaqueRegions<i32, Physical> {
        self.inner.opaque_regions(scale)
    }

    fn alpha(&self) -> f32 {
        self.inner.alpha()
    }

    fn kind(&self) -> Kind {
        self.inner.kind()
    }
}

impl<R: Renderer, E: RenderElement<R>> RenderElement<R> for RegionElement<E> {
    fn draw(
        &self,
        frame: &mut R::Frame<'_, '_>,
        src: Rectangle<f64, Buffer>,
        dst: Rectangle<i32, Physical>,
        damage: &[Rectangle<i32, Physical>],
        opaque_regions: &[Rectangle<i32, Physical>],
        cache: Option<&smithay::utils::user_data::UserDataMap>,
    ) -> Result<(), R::Error> {
        self.inner
            .draw(frame, src, dst, damage, opaque_regions, cache)
    }

    fn underlying_storage(&self, _renderer: &mut R) -> Option<UnderlyingStorage<'_>> {
        // The buffer is the whole picture's, shown already beneath.
        None
    }
}

#[cfg(test)]
mod tests {
    use smithay::backend::renderer::element::solid::SolidColorRenderElement;

    use super::*;

    #[test]
    fn a_region_is_known_by_its_own_id_and_draws_as_its_picture_does() {
        let picture = SolidColorRenderElement::new(
            Id::new(),
            Rectangle::new((10, 20).into(), (30, 40).into()),
            CommitCounter::default(),
            [1.0, 0.0, 0.0, 1.0],
            Kind::Unspecified,
        );
        let picture_id = picture.id().clone();
        let geometry = picture.geometry(Scale::from(1.0));
        let id = Id::new();
        let region = RegionElement::new(picture, id.clone());
        assert_eq!(region.id(), &id);
        assert_ne!(region.id(), &picture_id);
        assert_eq!(region.geometry(Scale::from(1.0)), geometry);
    }
}
