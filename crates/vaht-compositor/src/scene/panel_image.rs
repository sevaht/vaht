//! Panels' pixels as owned data, and the renderer's copies of them.
//!
//! What vaht paints on the CPU (panels, the pointer's picture, corner arcs)
//! is a [`PanelImage`]: immutable pixels any thread may hold, with the
//! identity that tells the renderer's side when they are new. A
//! [`PanelImages`] lives with the renderer and keeps one texture per image
//! being shown, filled when the image is new. The pointer's picture is kept in
//! main memory instead, from where it is put on the output's cursor plane.

use std::collections::HashMap;
use std::sync::Arc;

use smithay::backend::allocator::Fourcc;
use smithay::backend::renderer::element::Id;
use smithay::backend::renderer::element::Kind;
use smithay::backend::renderer::element::memory::{
    MemoryRenderBuffer, MemoryRenderBufferRenderElement,
};
use smithay::backend::renderer::element::texture::{TextureRenderBuffer, TextureRenderElement};
use smithay::backend::renderer::{ContextId, ImportMem, Renderer, Texture};
use smithay::utils::{
    Buffer as BufferCoordinates, Logical, Physical, Point, Rectangle, Scale, Size, Transform,
};
use vaht_ui::Pixmap;

use super::{RegionElement, SceneElement};

/// A picture painted on the CPU, as the renderer takes it.
///
/// It is premultiplied ARGB8888, which is blue, green, red, alpha in memory.
#[derive(Debug, Clone)]
pub(crate) struct PanelImage {
    /// What the renderer's side knows the picture's owner by.
    id: Id,
    /// Which painting of the owner this is; a higher one replaces a lower.
    generation: u64,
    /// The size of the picture, in pixels.
    size: Size<i32, BufferCoordinates>,
    /// The pixels, four bytes each.
    pixels: Arc<[u8]>,
    /// Whether every pixel is known to be opaque.
    is_opaque: bool,
}

impl PanelImage {
    /// How the pixels are laid out.
    const FORMAT: Fourcc = Fourcc::Argb8888;

    /// Takes `pixels`, the `generation`th painting of the owner `id`.
    ///
    /// # Panics
    ///
    /// Panics if the picture is wider or taller than `i32::MAX`.
    pub(crate) fn from_pixmap(id: &Id, generation: u64, pixels: &Pixmap) -> Self {
        Self::from_bytes(id, generation, ImageBytes::of(pixels))
    }

    /// Takes `pixels`, already laid out as memory holds ARGB8888, of the
    /// `generation`th painting of the owner `id`.
    pub(crate) fn from_bytes(
        id: &Id,
        generation: u64,
        ImageBytes {
            size,
            bytes,
            is_opaque,
        }: ImageBytes,
    ) -> Self {
        Self {
            id: id.clone(),
            generation,
            size,
            pixels: bytes,
            is_opaque,
        }
    }

    /// Returns which painting of its owner this is.
    pub(crate) const fn generation(&self) -> u64 {
        self.generation
    }

    /// Returns the size of the picture, in pixels.
    pub(crate) const fn size(&self) -> Size<i32, BufferCoordinates> {
        self.size
    }

    /// Returns the pixels, four bytes each.
    #[cfg(test)]
    pub(crate) fn bytes(&self) -> &[u8] {
        &self.pixels
    }
}

/// A picture's pixels laid out as memory holds ARGB8888, with no owner yet.
///
/// Any thread may make them, so a big picture's are made off the compositor's.
#[derive(Debug, Clone)]
pub(crate) struct ImageBytes {
    /// The size of the picture, in pixels.
    pub(crate) size: Size<i32, BufferCoordinates>,
    /// The pixels, four bytes each.
    pub(crate) bytes: Arc<[u8]>,
    /// Whether every pixel is known to be opaque.
    pub(crate) is_opaque: bool,
}

impl ImageBytes {
    /// Returns `pixels` laid out as memory holds ARGB8888.
    ///
    /// # Panics
    ///
    /// Panics if the picture is wider or taller than `i32::MAX`.
    pub(crate) fn of(pixels: &Pixmap) -> Self {
        let size = (
            i32::try_from(pixels.width()).expect("a picture is far narrower than i32::MAX"),
            i32::try_from(pixels.height()).expect("a picture is far shorter than i32::MAX"),
        );
        // tiny-skia is premultiplied RGBA; Wayland's ARGB8888 is
        // premultiplied BGRA in memory: red and blue trade places.
        let mut bytes = pixels.data().to_vec();
        for pixel in bytes.as_chunks_mut::<4>().0 {
            pixel.swap(0, 2);
        }
        let is_opaque = bytes
            .as_chunks::<4>()
            .0
            .iter()
            .all(|[.., alpha]| *alpha == u8::MAX);
        Self {
            size: size.into(),
            bytes: bytes.into(),
            is_opaque,
        }
    }
}

/// Where and how a [`PanelImage`] is drawn.
#[derive(Debug, Clone)]
pub(crate) struct PanelPlacement {
    /// The picture.
    pub(crate) image: PanelImage,
    /// Where its top-left corner is, in the output's pixels.
    pub(crate) location: Point<f64, Physical>,
    /// How opaque it is drawn, if not entirely.
    pub(crate) alpha: Option<f32>,
    /// The part of it drawn, if not all.
    pub(crate) source_area: Option<Rectangle<f64, Logical>>,
    /// How large it is drawn, in logical pixels, if not as it is.
    pub(crate) size: Option<Size<i32, Logical>>,
    /// How it is drawn: on a plane or composited.
    pub(crate) kind: Kind,
    /// What the renderer knows this drawing by, if not the picture's own id.
    ///
    /// It is for a region of a picture the frame draws elsewhere too.
    pub(crate) region: Option<Id>,
}

impl PanelPlacement {
    /// Returns the area it is drawn over, at `scale`, in the output's pixels.
    pub(crate) fn area(&self, scale: Scale<f64>) -> Rectangle<i32, Physical> {
        let size = self
            .size
            .unwrap_or_else(|| self.image.size.to_logical(1, Transform::Normal));
        Rectangle::new(
            self.location.to_i32_round(),
            size.to_physical_precise_round(scale),
        )
    }

    /// Returns the area it is known to be opaque over, if it is: all it is
    /// drawn over.
    pub(crate) fn opaque_area(&self, scale: Scale<f64>) -> Option<Rectangle<i32, Physical>> {
        (self.image.is_opaque && self.alpha.is_none_or(|alpha| alpha >= 1.0))
            .then(|| self.area(scale))
    }
}

/// The renderer's textures and buffers for the images it shows.
#[derive(Debug)]
pub(crate) struct PanelImages<T: Texture> {
    /// One per image owner.
    uploaded: HashMap<Id, Uploaded<T>>,
}

impl<T: Texture> Default for PanelImages<T> {
    fn default() -> Self {
        Self {
            uploaded: HashMap::new(),
        }
    }
}

/// One image, as the renderer has it.
#[derive(Debug)]
struct Uploaded<T: Texture> {
    /// The generation of the pixels held.
    generation: u64,
    /// The size of the pixels held.
    size: Size<i32, BufferCoordinates>,
    /// The pixels.
    pixels: UploadedPixels<T>,
    /// Whether the frame being drawn showed it.
    is_used: bool,
}

/// An image's pixels, where the renderer takes them from.
#[derive(Debug)]
enum UploadedPixels<T: Texture> {
    /// On the GPU alone.
    Texture {
        /// The texture.
        buffer: TextureRenderBuffer<T>,
        /// The renderer it is of.
        context: ContextId<T>,
    },
    /// In main memory as well, for what may go on the cursor plane.
    Memory(MemoryRenderBuffer),
}

impl<T: Texture> PanelImages<T> {
    /// Starts a frame: no image has been shown in it yet.
    pub(crate) fn begin_frame(&mut self) {
        for uploaded in self.uploaded.values_mut() {
            uploaded.is_used = false;
        }
    }

    /// Ends a frame, dropping the images it did not show.
    pub(crate) fn finish_frame(&mut self) {
        self.uploaded.retain(|_, uploaded| uploaded.is_used);
    }

    /// Returns the element that draws `placement`.
    ///
    /// It uploads the pixels if they are newer than those of the image's owner
    /// it has.
    pub(crate) fn element<R>(
        &mut self,
        renderer: &mut R,
        placement: &PanelPlacement,
    ) -> Option<SceneElement<R>>
    where
        R: Renderer<TextureId = T> + ImportMem,
        T: Send + Clone + 'static,
    {
        let uploaded = self
            .upload(renderer, placement)
            .inspect_err(|error| tracing::warn!(?error, "could not upload a panel"))
            .ok()?;
        uploaded.is_used = true;
        match &uploaded.pixels {
            UploadedPixels::Texture { buffer, .. } => {
                let element = TextureRenderElement::from_texture_render_buffer(
                    placement.location,
                    buffer,
                    placement.alpha,
                    placement.source_area,
                    placement.size,
                    placement.kind,
                );
                Some(match &placement.region {
                    Some(id) => SceneElement::Region(RegionElement::new(element, id.clone())),
                    None => SceneElement::Panel(element),
                })
            }
            UploadedPixels::Memory(buffer) => MemoryRenderBufferRenderElement::from_buffer(
                renderer,
                placement.location,
                buffer,
                placement.alpha,
                placement.source_area,
                placement.size,
                placement.kind,
            )
            .inspect_err(|error| tracing::warn!(?error, "could not draw the pointer"))
            .ok()
            .map(SceneElement::Pointer),
        }
    }

    /// Returns `placement`'s image as `renderer` has it, uploading its pixels
    /// if they are new.
    fn upload<R>(
        &mut self,
        renderer: &mut R,
        placement: &PanelPlacement,
    ) -> Result<&mut Uploaded<T>, R::Error>
    where
        R: Renderer<TextureId = T> + ImportMem,
    {
        let image = &placement.image;
        let kept = match self.uploaded.remove(&image.id) {
            Some(kept) => kept.updated(renderer, placement)?,
            None => Uploaded::new(renderer, placement)?,
        };
        Ok(self
            .uploaded
            .entry(image.id.clone())
            .insert_entry(kept)
            .into_mut())
    }
}

impl<T: Texture> Uploaded<T> {
    /// Uploads the image of `placement` to `renderer`.
    fn new<R>(renderer: &mut R, placement: &PanelPlacement) -> Result<Self, R::Error>
    where
        R: Renderer<TextureId = T> + ImportMem,
    {
        let image = &placement.image;
        let pixels = if placement.kind == Kind::Cursor {
            UploadedPixels::Memory(MemoryRenderBuffer::from_slice(
                &image.pixels,
                PanelImage::FORMAT,
                image.size,
                1,
                Transform::Normal,
                None,
            ))
        } else {
            UploadedPixels::Texture {
                buffer: TextureRenderBuffer::from_memory(
                    renderer,
                    &image.pixels,
                    PanelImage::FORMAT,
                    image.size,
                    false,
                    1,
                    Transform::Normal,
                    None,
                )?,
                context: renderer.context_id(),
            }
        };
        Ok(Self {
            generation: image.generation,
            size: image.size,
            pixels,
            is_used: false,
        })
    }

    /// Returns this with the image of `placement`, which has the same owner.
    ///
    /// A new painting goes into the texture it has, if it fits.
    fn updated<R>(self, renderer: &mut R, placement: &PanelPlacement) -> Result<Self, R::Error>
    where
        R: Renderer<TextureId = T> + ImportMem,
    {
        let image = &placement.image;
        let is_same = self.generation == image.generation;
        match self.pixels {
            UploadedPixels::Memory(_) if is_same && placement.kind == Kind::Cursor => Ok(self),
            UploadedPixels::Texture {
                mut buffer,
                context,
            } if self.size == image.size && context == renderer.context_id() => {
                if !is_same {
                    let whole = Rectangle::from_size(image.size);
                    buffer.update_from_memory(renderer, &image.pixels, whole, None)?;
                }
                Ok(Self {
                    generation: image.generation,
                    pixels: UploadedPixels::Texture { buffer, context },
                    ..self
                })
            }
            UploadedPixels::Memory(_) | UploadedPixels::Texture { .. } => {
                Self::new(renderer, placement)
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use smithay::backend::renderer::pixman::PixmanRenderer;
    use tiny_skia::PremultipliedColorU8;

    use super::*;

    #[test]
    fn a_pixmap_is_taken_as_premultiplied_blue_green_red_alpha() {
        let mut pixmap = Pixmap::new(2, 1).expect("a pixmap of two pixels");
        let pixels = pixmap.pixels_mut();
        pixels[0] = PremultipliedColorU8::from_rgba(10, 20, 30, 255)
            .expect("the test's input is well-formed");
        pixels[1] =
            PremultipliedColorU8::from_rgba(1, 2, 3, 4).expect("the test's input is well-formed");
        let image = PanelImage::from_pixmap(&Id::new(), 7, &pixmap);
        assert_eq!(image.size(), Size::from((2, 1)));
        assert_eq!(image.generation(), 7);
        assert_eq!(image.bytes(), [30, 20, 10, 255, 3, 2, 1, 4]);
    }

    /// Returns `image` placed at the origin, to be drawn as `kind`.
    fn placed(image: PanelImage, kind: Kind) -> PanelPlacement {
        PanelPlacement {
            image,
            location: Point::default(),
            alpha: None,
            source_area: None,
            size: None,
            kind,
            region: None,
        }
    }

    /// Returns the `generation`th painting of `id`, `width` pixels wide.
    fn painting(id: &Id, generation: u64, width: i32) -> PanelImage {
        let bytes = vec![0; usize::try_from(width).expect("a width") * 4];
        PanelImage::from_bytes(
            id,
            generation,
            ImageBytes {
                size: (width, 1).into(),
                bytes: bytes.into(),
                is_opaque: false,
            },
        )
    }

    #[test]
    fn an_image_is_one_texture_whatever_is_painted_until_a_frame_leaves_it_out() {
        let mut renderer = PixmanRenderer::new().expect("a renderer");
        let mut images = PanelImages::default();
        let id = Id::new();
        for (generation, width) in [(1, 4), (1, 4), (2, 4), (3, 8)] {
            images.begin_frame();
            let placement = placed(painting(&id, generation, width), Kind::Unspecified);
            let element = images.element(&mut renderer, &placement);
            assert!(matches!(element, Some(SceneElement::Panel(_))));
            images.finish_frame();
            assert_eq!(images.uploaded.len(), 1);
            let uploaded = &images.uploaded[&id];
            assert_eq!(uploaded.generation, generation);
            assert_eq!(uploaded.size.w, width);
        }
        images.begin_frame();
        images.finish_frame();
        assert!(images.uploaded.is_empty());
    }

    #[test]
    fn the_pointers_picture_is_in_main_memory_for_the_cursor_plane() {
        let mut renderer = PixmanRenderer::new().expect("a renderer");
        let mut images = PanelImages::default();
        let placement = placed(painting(&Id::new(), 1, 4), Kind::Cursor);
        let element = images.element(&mut renderer, &placement);
        assert!(matches!(element, Some(SceneElement::Pointer(_))));
    }
}
