//! A client surface as the scene sees it, taken without the GPU.
//!
//! Smithay's `WaylandSurfaceRenderElement` imports the surface's buffer as a
//! texture while it holds the surface's lock, so a driver that stalls the
//! import stalls every commit the client makes. vaht splits that in two
//! (see `docs/design/05-render-thread.md`):
//!
//! - [`SurfaceSnapshot`] copies what the surface shows at one instant: its
//!   buffer, view, damage and opaque regions. It needs no renderer, owns
//!   everything it holds, and is the same data, with the same arithmetic
//!   for where it is drawn and what of it is damaged, as Smithay's element.
//! - [`SurfaceTextures`] imports the snapshot's buffer once per commit, with
//!   no surface locked, and makes the [`SurfaceElement`] that draws it.
//!
//! The element hands the renderer the client's buffer
//! (`UnderlyingStorage::Wayland`) exactly as Smithay's does, so a surface
//! can still go straight to a plane.

use std::collections::HashMap;

use smithay::backend::renderer::element::{Element, Id, Kind, RenderElement, UnderlyingStorage};
use smithay::backend::renderer::utils::{
    Buffer, CommitCounter, DamageSet, DamageSnapshot, OpaqueRegions, RendererSurfaceStateUserData,
    SurfaceView,
};
use smithay::backend::renderer::{
    Color32F, Frame, ImportAll, ImportMem, Renderer, Texture, buffer_dimensions,
};
use smithay::desktop::{LayerSurface, PopupManager};
use smithay::reexports::wayland_server::protocol::wl_surface::WlSurface;
use smithay::reexports::wayland_server::{Resource as _, Weak};
use smithay::utils::user_data::UserDataMap;
use smithay::utils::{
    Buffer as BufferCoords, Logical, Physical, Point, Rectangle, Scale, Size, Transform,
};
use smithay::wayland::alpha_modifier::AlphaModifierSurfaceCachedState;
use smithay::wayland::compositor::{TraversalAction, with_surface_tree_downward};
use smithay::wayland::single_pixel_buffer::get_single_pixel_buffer;

use super::{PanelPlacement, RenderCaches, SceneElement};
use crate::color::ImageDescription;
use crate::protocols::color_management;

/// What one surface of a client's tree shows, at the moment it was taken.
#[derive(Debug, Clone)]
pub(crate) struct SurfaceSnapshot {
    /// What the renderer knows the surface by.
    id: Id,
    /// The surface, to tell when it is gone.
    surface: Weak<WlSurface>,
    /// How it is drawn (for a plane or composited).
    kind: Kind,
    /// The client's buffer.
    buffer: Buffer,
    /// Where and how much of the buffer is drawn.
    placement: Placement,
    /// What the surface said its pixels mean.
    description: ImageDescription,
}

/// Where a surface is drawn and what of its buffer.
///
/// It is the arithmetic that needs no buffer, so it can be tested without one.
#[derive(Debug, Clone)]
struct Placement {
    /// Where its corner is, in physical pixels.
    location: Point<f64, Physical>,
    /// How opaque it is drawn.
    alpha: f32,
    /// Which part of the buffer shows, and how large.
    view: SurfaceView,
    /// The buffer's scale.
    buffer_scale: i32,
    /// How the buffer is turned.
    buffer_transform: Transform,
    /// The buffer's size in its own pixels.
    buffer_dimensions: Size<i32, BufferCoords>,
    /// What changed in the buffer at each commit.
    damage: DamageSnapshot<i32, BufferCoords>,
    /// The parts of it known to be opaque.
    opaque_regions: Vec<Rectangle<i32, Logical>>,
}

/// How a surface's tree is taken: where it is and how it is drawn.
#[derive(Debug, Clone, Copy)]
pub(crate) struct TreeLook {
    /// The scale of the output it is drawn for.
    pub(crate) scale: Scale<f64>,
    /// How opaque it is drawn.
    pub(crate) alpha: f32,
    /// How it is drawn.
    pub(crate) kind: Kind,
}

impl SurfaceSnapshot {
    /// Takes the surfaces with a buffer in `root`'s tree, in drawing order.
    ///
    /// It goes from the root up through its subsurfaces, as Smithay's
    /// `render_elements_from_surface_tree` does, with the root's corner at
    /// `location`.
    pub(crate) fn tree(
        root: &WlSurface,
        location: Point<i32, Physical>,
        look: TreeLook,
    ) -> Vec<Self> {
        let scale = look.scale;
        let mut taken = Vec::new();
        with_surface_tree_downward(
            root,
            location.to_f64(),
            |_, states, location| {
                let mut location = *location;
                let view = states
                    .data_map
                    .get::<RendererSurfaceStateUserData>()
                    .and_then(|data| data.lock().ok()?.view());
                match view {
                    Some(view) => {
                        location += view.offset.to_f64().to_physical(scale);
                        TraversalAction::DoChildren(location)
                    }
                    None => TraversalAction::SkipChildren,
                }
            },
            |surface, states, location| {
                let Some(data) = states.data_map.get::<RendererSurfaceStateUserData>() else {
                    return;
                };
                let Ok(state) = data.lock() else {
                    return;
                };
                let (Some(view), Some(buffer)) = (state.view(), state.buffer()) else {
                    return;
                };
                let location = *location + view.offset.to_f64().to_physical(scale);
                let Some(buffer_dimensions) = buffer_dimensions(buffer) else {
                    return;
                };
                let alpha_multiplier = states
                    .cached_state
                    .get::<AlphaModifierSurfaceCachedState>()
                    .current()
                    .multiplier_f32()
                    .unwrap_or(1.0);
                taken.push(Self {
                    description: color_management::surface_description(states),
                    id: Id::from_wayland_resource(surface),
                    surface: surface.downgrade(),
                    kind: look.kind,
                    buffer: buffer.clone(),
                    placement: Placement {
                        location,
                        alpha: look.alpha * alpha_multiplier,
                        view,
                        buffer_scale: state.buffer_scale(),
                        buffer_transform: state.buffer_transform(),
                        buffer_dimensions,
                        damage: state.damage(),
                        opaque_regions: state
                            .opaque_regions()
                            .map(<[_]>::to_vec)
                            .unwrap_or_default(),
                    },
                });
            },
            |_, _, _| true,
        );
        taken
    }

    /// Takes a layer surface's popups, then the surface itself, with its
    /// corner at `origin`.
    pub(crate) fn layer(
        layer: &LayerSurface,
        origin: Point<i32, Physical>,
        look: TreeLook,
    ) -> Vec<Self> {
        let mut taken: Vec<Self> = PopupManager::popups_for_surface(layer.wl_surface())
            .flat_map(|(popup, popup_offset)| {
                let offset = (popup_offset - popup.geometry().loc)
                    .to_f64()
                    .to_physical(look.scale)
                    .to_i32_round();
                Self::tree(popup.wl_surface(), origin + offset, look)
            })
            .collect();
        taken.extend(Self::tree(layer.wl_surface(), origin, look));
        taken
    }

    /// Returns what the renderer knows the surface by.
    pub(crate) const fn id(&self) -> &Id {
        &self.id
    }

    /// Returns where it is known to be opaque, in the output's pixels.
    pub(crate) fn opaque_areas(
        &self,
        scale: Scale<f64>,
    ) -> impl Iterator<Item = Rectangle<i32, Physical>> {
        let corner = self.placement.geometry(scale).loc;
        self.placement
            .opaque_regions(scale)
            .into_iter()
            .map(move |region| Rectangle::new(region.loc + corner, region.size))
    }

    /// Returns what the surface said its pixels mean when it was taken.
    pub(crate) const fn description(&self) -> ImageDescription {
        self.description
    }

    /// Returns what the surface draws as one color, if its buffer is one
    /// pixel (a single-pixel buffer): nothing to import.
    fn solid_color(&self) -> Option<Color32F> {
        get_single_pixel_buffer(&self.buffer)
            .ok()
            .map(|pixel| Color32F::from(pixel.rgba32f()))
    }
}

impl Placement {
    /// Returns the surface's size in physical pixels, rounded so that
    /// neighbors drawn at fractional locations still meet.
    fn size(&self, scale: Scale<f64>) -> Size<i32, Physical> {
        ((self.view.dst.to_f64().to_physical(scale).to_point() + self.location).to_i32_round()
            - self.location.to_i32_round())
        .to_size()
    }

    /// Returns the buffer's size in logical pixels.
    fn buffer_size(&self) -> Size<i32, Logical> {
        self.buffer_dimensions
            .to_logical(self.buffer_scale, self.buffer_transform)
    }

    /// Returns where the surface is drawn.
    pub(crate) fn geometry(&self, scale: Scale<f64>) -> Rectangle<i32, Physical> {
        Rectangle::new(self.location.to_i32_round(), self.size(scale))
    }

    /// Returns the part of the buffer that is drawn, in buffer pixels.
    pub(crate) fn source_in_buffer(&self) -> Rectangle<f64, BufferCoords> {
        self.view.src.to_buffer(
            f64::from(self.buffer_scale),
            self.buffer_transform,
            &self.buffer_size().to_f64(),
        )
    }

    /// Returns what changed since `commit`, in physical pixels at `scale`;
    /// all of it if `commit` is unknown or too old.
    pub(crate) fn damage_since(
        &self,
        scale: Scale<f64>,
        commit: Option<CommitCounter>,
    ) -> DamageSet<i32, Physical> {
        let dst_size = self.size(scale);
        self.damage
            .damage_since(commit)
            .unwrap_or_else(|| {
                DamageSet::from_slice(&[Rectangle::from_size(self.buffer_dimensions)])
            })
            .iter()
            .filter_map(|rect| {
                rect.to_f64()
                    // Into logical space first, in f64: the damage may not
                    // divide by the buffer scale evenly.
                    .to_logical(
                        f64::from(self.buffer_scale),
                        self.buffer_transform,
                        &self.buffer_dimensions.to_f64(),
                    )
                    // Cropped by the view (a viewport's source rectangle).
                    .intersection(self.view.src)
                    // Moved and scaled (a viewport's destination size).
                    .map(|rect| self.rect_to_global(rect).to_i32_up::<i32>())
                    // Then into physical space, by the scale between the
                    // rounded surface size and the scaled one.
                    .map(|rect| {
                        let surface_scale =
                            dst_size.to_f64() / self.view.dst.to_f64().to_physical(scale);
                        rect.to_physical_precise_up(surface_scale * scale)
                    })
            })
            .collect::<DamageSet<_, _>>()
    }

    /// Returns the parts known to be opaque, relative to the surface, in
    /// physical pixels; none while it is drawn translucent.
    pub(crate) fn opaque_regions(&self, scale: Scale<f64>) -> OpaqueRegions<i32, Physical> {
        if self.alpha < 1.0 {
            return OpaqueRegions::default();
        }
        self.opaque_regions
            .iter()
            .map(|region| {
                let loc = region.loc.to_physical_precise_round(scale);
                let size = ((region.size.to_f64().to_physical(scale).to_point() + self.location)
                    .to_i32_round()
                    - self.location.to_i32_round())
                .to_size();
                Rectangle::new(loc, size)
            })
            .collect::<OpaqueRegions<_, _>>()
    }

    /// Returns `rect`, in the surface's own logical coordinates, moved to
    /// where the view puts it in the surface's drawn area.
    fn rect_to_global(&self, rect: Rectangle<f64, Logical>) -> Rectangle<f64, Logical> {
        let scale = Scale::from((
            f64::from(self.view.dst.w) / self.view.src.size.w,
            f64::from(self.view.dst.h) / self.view.src.size.h,
        ));
        let mut rect = rect;
        rect.loc -= self.view.src.loc;
        rect.upscale(scale)
    }
}

/// What a surface is drawn from.
#[derive(Debug)]
enum Drawn<R: Renderer> {
    /// A texture of its buffer.
    Texture(R::TextureId),
    /// One color: its buffer is a single pixel.
    Color(Color32F),
}

/// A surface drawn: its [`SurfaceSnapshot`] and the texture imported from it.
pub(crate) struct SurfaceElement<R: Renderer> {
    /// What the surface showed.
    snapshot: SurfaceSnapshot,
    /// What draws it.
    drawn: Drawn<R>,
}

impl<R: Renderer> std::fmt::Debug for SurfaceElement<R> {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("SurfaceElement")
            .field("id", &self.snapshot.id)
            .field("location", &self.snapshot.placement.location)
            .finish_non_exhaustive()
    }
}

impl<R: Renderer + ImportAll> Element for SurfaceElement<R> {
    fn id(&self) -> &Id {
        &self.snapshot.id
    }

    fn current_commit(&self) -> CommitCounter {
        self.snapshot.placement.damage.current_commit()
    }

    fn geometry(&self, scale: Scale<f64>) -> Rectangle<i32, Physical> {
        self.snapshot.placement.geometry(scale)
    }

    fn src(&self) -> Rectangle<f64, BufferCoords> {
        self.snapshot.placement.source_in_buffer()
    }

    fn transform(&self) -> Transform {
        self.snapshot.placement.buffer_transform
    }

    fn damage_since(
        &self,
        scale: Scale<f64>,
        commit: Option<CommitCounter>,
    ) -> DamageSet<i32, Physical> {
        self.snapshot.placement.damage_since(scale, commit)
    }

    fn opaque_regions(&self, scale: Scale<f64>) -> OpaqueRegions<i32, Physical> {
        self.snapshot.placement.opaque_regions(scale)
    }

    fn alpha(&self) -> f32 {
        self.snapshot.placement.alpha
    }

    fn kind(&self) -> Kind {
        self.snapshot.kind
    }
}

impl<R> RenderElement<R> for SurfaceElement<R>
where
    R: Renderer + ImportAll,
    R::TextureId: Texture + 'static,
{
    fn underlying_storage(&self, _renderer: &mut R) -> Option<UnderlyingStorage<'_>> {
        Some(UnderlyingStorage::Wayland(&self.snapshot.buffer))
    }

    fn draw(
        &self,
        frame: &mut R::Frame<'_, '_>,
        src: Rectangle<f64, BufferCoords>,
        dst: Rectangle<i32, Physical>,
        damage: &[Rectangle<i32, Physical>],
        opaque_regions: &[Rectangle<i32, Physical>],
        _cache: Option<&UserDataMap>,
    ) -> Result<(), R::Error> {
        match &self.drawn {
            Drawn::Texture(texture) => frame.render_texture_from_to(
                texture,
                src,
                dst,
                damage,
                opaque_regions,
                self.snapshot.placement.buffer_transform,
                self.snapshot.placement.alpha,
            ),
            Drawn::Color(color) => {
                frame.draw_solid(dst, damage, *color * self.snapshot.placement.alpha)
            }
        }
    }
}

/// A renderer and the textures it imported for one frame's surfaces: what
/// makes a frame's elements from snapshots.
///
/// Making one starts the frame, and dropping it ends it, dropping the
/// textures of surfaces the frame did not show.
pub(crate) struct Realizer<'frame, R: Renderer> {
    /// What imports.
    renderer: &'frame mut R,
    /// What was imported.
    caches: &'frame mut RenderCaches<R::TextureId>,
}

impl<'frame, R> Realizer<'frame, R>
where
    R: Renderer + ImportAll,
    R::TextureId: Clone,
{
    /// Starts a frame drawn by `renderer`, which keeps its surfaces'
    /// textures in `textures`.
    pub(crate) fn new(
        renderer: &'frame mut R,
        caches: &'frame mut RenderCaches<R::TextureId>,
    ) -> Self {
        caches.begin_frame();
        Self { renderer, caches }
    }

    /// Returns the element that draws `placement`.
    pub(crate) fn panel(&mut self, placement: &PanelPlacement) -> Option<SceneElement<R>>
    where
        R: ImportMem,
        R::TextureId: Send + 'static,
    {
        self.caches.panels.element(self.renderer, placement)
    }

    /// Returns the element that draws `snapshot`.
    pub(crate) fn surface(&mut self, snapshot: SurfaceSnapshot) -> Option<SurfaceElement<R>> {
        self.caches.surfaces.element(self.renderer, snapshot)
    }
}

impl<R: Renderer> Drop for Realizer<'_, R> {
    fn drop(&mut self) {
        self.caches.finish_frame();
    }
}

/// The textures imported from surfaces' buffers, kept while their surfaces
/// show the same commit.
///
/// One belongs to one renderer's context: a texture is imported by the
/// renderer that draws it. Each frame is bracketed by
/// [`Self::begin_frame`] and [`Self::finish_frame`], which drops the
/// textures of surfaces that no longer show.
#[derive(Debug)]
pub(crate) struct SurfaceTextures<Texture> {
    /// The texture of each surface, with the commit it was imported at.
    imported: HashMap<Id, Imported<Texture>>,
}

/// One surface's texture.
#[derive(Debug)]
struct Imported<Texture> {
    /// The surface it is of.
    surface: Weak<WlSurface>,
    /// The commit of the surface the texture was imported at.
    commit: CommitCounter,
    /// The surface's pixels, on the GPU.
    texture: Texture,
    /// Whether the frame being drawn used it.
    is_used: bool,
}

impl<Texture> Default for SurfaceTextures<Texture> {
    fn default() -> Self {
        Self {
            imported: HashMap::new(),
        }
    }
}

impl<Texture> SurfaceTextures<Texture> {
    /// Starts a frame: no texture has been used in it yet.
    pub(crate) fn begin_frame(&mut self) {
        for imported in self.imported.values_mut() {
            imported.is_used = false;
        }
    }

    /// Ends a frame, dropping the textures it did not use.
    pub(crate) fn finish_frame(&mut self) {
        self.imported.retain(|_, imported| imported.is_used);
    }

    /// Drops the textures of surfaces that are gone, without waiting for the next frame.
    ///
    /// A texture of a client's shared memory keeps that memory open, and a
    /// client that left should not.
    pub(crate) fn drop_dead(&mut self) {
        self.imported
            .retain(|_, imported| imported.surface.upgrade().is_ok());
    }
}

impl<Texture: Clone> SurfaceTextures<Texture> {
    /// Returns the element that draws `snapshot`, importing its buffer if its
    /// commit is new.
    ///
    /// It is none if the buffer cannot be imported.
    pub(crate) fn element<R>(
        &mut self,
        renderer: &mut R,
        snapshot: SurfaceSnapshot,
    ) -> Option<SurfaceElement<R>>
    where
        R: Renderer<TextureId = Texture> + ImportAll,
    {
        let drawn = match snapshot.solid_color() {
            Some(color) => Drawn::Color(color),
            None => Drawn::Texture(self.texture_of(renderer, &snapshot)?),
        };
        Some(SurfaceElement { snapshot, drawn })
    }

    /// Returns the texture of `snapshot`'s buffer, imported if the one kept
    /// is of an earlier commit.
    fn texture_of<R>(&mut self, renderer: &mut R, snapshot: &SurfaceSnapshot) -> Option<Texture>
    where
        R: Renderer<TextureId = Texture> + ImportAll,
    {
        let commit = snapshot.placement.damage.current_commit();
        let kept = self.imported.get_mut(&snapshot.id);
        if let Some(imported) = kept
            && imported.commit == commit
        {
            imported.is_used = true;
            return Some(imported.texture.clone());
        }
        let whole = [Rectangle::from_size(snapshot.placement.buffer_dimensions)];
        match renderer.import_buffer(&snapshot.buffer, None, &whole) {
            Some(Ok(texture)) => {
                self.imported.insert(
                    snapshot.id.clone(),
                    Imported {
                        surface: snapshot.surface.clone(),
                        commit,
                        texture: texture.clone(),
                        is_used: true,
                    },
                );
                Some(texture)
            }
            Some(Err(error)) => {
                tracing::warn!(%error, "a surface's buffer could not be imported");
                None
            }
            None => {
                tracing::warn!("a surface's buffer is of a kind the renderer cannot import");
                None
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use smithay::backend::renderer::utils::DamageBag;

    use super::*;

    /// A placement of a `buffer`-pixel buffer shown `shown` large (logical),
    /// with its corner at `location`.
    ///
    /// `damage` is since its first commit.
    fn placement(
        buffer: (i32, i32),
        shown: (i32, i32),
        location: (f64, f64),
        damage: &[Rectangle<i32, BufferCoords>],
    ) -> Placement {
        let mut bag = DamageBag::new(4);
        bag.add(damage.iter().copied());
        Placement {
            location: location.into(),
            alpha: 1.0,
            view: SurfaceView {
                src: Rectangle::from_size((f64::from(shown.0), f64::from(shown.1)).into()),
                dst: shown.into(),
                offset: Point::default(),
            },
            buffer_scale: 1,
            buffer_transform: Transform::Normal,
            buffer_dimensions: buffer.into(),
            damage: bag.snapshot(),
            opaque_regions: Vec::new(),
        }
    }

    #[test]
    fn a_surface_is_drawn_where_its_corner_is_at_its_size() {
        let at = placement((100, 50), (100, 50), (10.0, 20.0), &[]);
        assert_eq!(
            at.geometry(Scale::from(1.0)),
            Rectangle::<i32, Physical>::new((10, 20).into(), (100, 50).into())
        );
        assert_eq!(
            at.geometry(Scale::from(2.0)),
            Rectangle::<i32, Physical>::new((10, 20).into(), (200, 100).into())
        );
    }

    #[test]
    fn a_fractional_corner_rounds_so_neighbors_still_meet() {
        // Two 10-wide surfaces side by side at 1.5: the first ends at
        // 15.0 + 0.25 = 15.25 -> 15, where the second starts: 15.25 -> 15.
        let first = placement((10, 10), (10, 10), (0.25, 0.0), &[]);
        let second = placement((10, 10), (10, 10), (15.25, 0.0), &[]);
        let end = first.geometry(Scale::from(1.5)).loc.x + first.geometry(Scale::from(1.5)).size.w;
        assert_eq!(end, second.geometry(Scale::from(1.5)).loc.x);
    }

    #[test]
    fn the_source_is_the_whole_buffer_without_a_viewport() {
        let at = placement((100, 50), (100, 50), (0.0, 0.0), &[]);
        assert_eq!(
            at.source_in_buffer(),
            Rectangle::<f64, BufferCoords>::new((0.0, 0.0).into(), (100.0, 50.0).into())
        );
    }

    #[test]
    fn damage_is_moved_into_physical_pixels_at_the_scale() {
        let damage = [Rectangle::<i32, BufferCoords>::new(
            (10, 10).into(),
            (20, 5).into(),
        )];
        let at = placement((100, 50), (100, 50), (0.0, 0.0), &damage);
        let seen: Vec<_> = at
            .damage_since(Scale::from(2.0), None)
            .into_iter()
            .collect();
        // With no commit to compare with, all of the buffer is damaged.
        assert_eq!(
            seen,
            vec![Rectangle::<i32, Physical>::new(
                (0, 0).into(),
                (200, 100).into()
            )]
        );
        let commit = at.damage.current_commit();
        assert!(at.damage_since(Scale::from(2.0), Some(commit)).is_empty());
    }

    #[test]
    fn a_translucent_surface_has_no_opaque_regions() {
        let mut at = placement((10, 10), (10, 10), (0.0, 0.0), &[]);
        at.opaque_regions = vec![Rectangle::<i32, Logical>::from_size((10, 10).into())];
        assert_eq!(at.opaque_regions(Scale::from(1.0)).iter().count(), 1);
        at.alpha = 0.5;
        assert_eq!(at.opaque_regions(Scale::from(1.0)).iter().count(), 0);
    }
}
