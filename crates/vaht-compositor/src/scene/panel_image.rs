//! Panels' pixels as owned data, and the renderer's copies of them.
//!
//! What vaht paints on the CPU (panels, the pointer's picture, corner arcs)
//! is a [`PanelImage`]: immutable pixels any thread may hold, with the
//! identity that tells the renderer's side when they are new. A
//! [`PanelImages`] lives with the renderer and keeps one buffer per image
//! being shown, filled when the image is new, so a buffer is never shared
//! with the thread that paints (a buffer's lock is held while it uploads).

use std::collections::HashMap;
use std::sync::Arc;

use smithay::backend::allocator::Fourcc;
use smithay::backend::renderer::element::Id;
use smithay::backend::renderer::element::Kind;
use smithay::backend::renderer::element::memory::{
    MemoryRenderBuffer, MemoryRenderBufferRenderElement,
};
use smithay::backend::renderer::{ImportMem, Renderer};
use smithay::utils::{
    Buffer as BufferCoordinates, Logical, Physical, Point, Rectangle, Size, Transform,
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
}

impl PanelImage {
    /// Takes `pixels`, the `generation`th painting of the owner `id`.
    ///
    /// # Panics
    ///
    /// Panics if the picture is wider or taller than `i32::MAX`.
    pub(crate) fn from_pixmap(id: &Id, generation: u64, pixels: &Pixmap) -> Self {
        let ImageBytes { size, bytes } = ImageBytes::of(pixels);
        Self::from_bytes(id, generation, size, bytes)
    }

    /// Takes `pixels`, already laid out as memory holds ARGB8888, of the
    /// `generation`th painting of the owner `id`.
    pub(crate) fn from_bytes(
        id: &Id,
        generation: u64,
        size: Size<i32, BufferCoordinates>,
        pixels: Arc<[u8]>,
    ) -> Self {
        Self {
            id: id.clone(),
            generation,
            size,
            pixels,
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
        Self {
            size: size.into(),
            bytes: bytes.into(),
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

/// The renderer's buffers for the images it shows.
#[derive(Debug, Default)]
pub(crate) struct PanelImages {
    /// One per image owner.
    uploaded: HashMap<Id, Uploaded>,
}

/// One image's buffer.
#[derive(Debug)]
struct Uploaded {
    /// The generation of the pixels in `buffer`, once it holds any.
    filled: Option<u64>,
    /// The pixels, as the renderer takes them.
    buffer: MemoryRenderBuffer,
    /// Whether the frame being drawn showed it.
    is_used: bool,
}

impl PanelImages {
    /// Starts a frame: no image has been shown in it yet.
    pub(crate) fn begin_frame(&mut self) {
        for uploaded in self.uploaded.values_mut() {
            uploaded.is_used = false;
        }
    }

    /// Ends a frame, dropping the buffers of images it did not show.
    pub(crate) fn finish_frame(&mut self) {
        self.uploaded.retain(|_, uploaded| uploaded.is_used);
    }

    /// Returns how many images have a buffer.
    #[cfg(test)]
    pub(crate) fn len(&self) -> usize {
        self.uploaded.len()
    }

    /// Returns the element that draws `placement`.
    ///
    /// It copies the pixels into the image owner's buffer if they are newer
    /// than it has.
    pub(crate) fn element<R>(
        &mut self,
        renderer: &mut R,
        placement: &PanelPlacement,
    ) -> Option<SceneElement<R>>
    where
        R: Renderer + ImportMem,
        R::TextureId: Send + Clone + 'static,
    {
        let image = &placement.image;
        let uploaded = self
            .uploaded
            .entry(image.id.clone())
            .or_insert_with(|| Uploaded {
                filled: None,
                buffer: MemoryRenderBuffer::new(
                    Fourcc::Argb8888,
                    (1, 1),
                    1,
                    Transform::Normal,
                    None,
                ),
                is_used: false,
            });
        if uploaded.filled != Some(image.generation) {
            Self::fill(&mut uploaded.buffer, image);
            uploaded.filled = Some(image.generation);
        }
        uploaded.is_used = true;
        match MemoryRenderBufferRenderElement::from_buffer(
            renderer,
            placement.location,
            &uploaded.buffer,
            placement.alpha,
            placement.source_area,
            placement.size,
            placement.kind,
        ) {
            Ok(element) => Some(match &placement.region {
                Some(id) => SceneElement::Region(RegionElement::new(element, id.clone())),
                None => SceneElement::Panel(element),
            }),
            Err(error) => {
                tracing::warn!(?error, "could not draw a panel");
                None
            }
        }
    }

    /// Copies `image`'s pixels into `buffer`.
    fn fill(buffer: &mut MemoryRenderBuffer, image: &PanelImage) {
        let mut context = buffer.render();
        context.resize(image.size);
        let drawn: Result<(), std::convert::Infallible> = context.draw(|memory| {
            let length = memory.len().min(image.pixels.len());
            memory[..length].copy_from_slice(&image.pixels[..length]);
            Ok(vec![Rectangle::from_size(image.size)])
        });
        match drawn {
            Ok(()) => {}
            Err(never) => match never {},
        }
    }
}

#[cfg(test)]
mod tests {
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

    #[test]
    fn a_new_set_of_images_has_no_buffers() {
        assert_eq!(PanelImages::default().len(), 0);
    }
}
