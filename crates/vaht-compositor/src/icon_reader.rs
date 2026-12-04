//! Reading a window's icon out of the client's shared memory.
//!
//! A window's icon (set over xdg-toplevel-icon) is a shared-memory buffer,
//! and vaht needs its pixels as an [`Icon`]. The software renderer reads it:
//! it takes the buffer in as an image and hands its pixels back, which needs
//! no `unsafe` in vaht (R-X3), as reading the client's memory directly
//! would. It is a renderer of its own, never the GPU's, so reading an icon
//! cannot wait on the driver (see `docs/design/05-render-thread.md`).

use std::fmt;

use smithay::backend::allocator::Fourcc;
use smithay::backend::renderer::pixman::PixmanRenderer;
use smithay::backend::renderer::{ExportMem, ImportMemWl, Texture as _};
use smithay::reexports::wayland_server::protocol::wl_buffer::WlBuffer;
use smithay::utils::Rectangle;
use vaht_ui::Icon;

/// Reads icons with the software renderer.
pub(crate) struct IconReader {
    /// The renderer; none if it could not be made, when no icon is read.
    renderer: Option<PixmanRenderer>,
}

impl IconReader {
    /// Creates a reader, or one that reads nothing if the software renderer
    /// cannot start.
    pub(crate) fn new() -> Self {
        let renderer = PixmanRenderer::new()
            .inspect_err(|error| {
                tracing::warn!(%error, "windows' icons cannot be read: no software renderer");
            })
            .ok();
        Self { renderer }
    }

    /// Returns the picture in a client's shared-memory `buffer` as an icon,
    /// if it can be read.
    pub(crate) fn read(&mut self, buffer: &WlBuffer) -> Option<Icon> {
        let renderer = self.renderer.as_mut()?;
        let texture = renderer
            .import_shm_buffer(buffer, None, &[])
            .inspect_err(|error| tracing::debug!(%error, "a window's icon could not be taken in"))
            .ok()?;
        let size = texture.size();
        let mapping = renderer
            .copy_texture(&texture, Rectangle::from_size(size), Fourcc::Argb8888)
            .inspect_err(|error| tracing::debug!(%error, "a window's icon could not be read"))
            .ok()?;
        let bytes = renderer.map_texture(&mapping).ok()?;
        let (width, height) = (u32::try_from(size.w).ok()?, u32::try_from(size.h).ok()?);
        Icon::from_argb8888(width, height, bytes)
    }
}

impl fmt::Debug for IconReader {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("IconReader")
            .field("can_read", &self.renderer.is_some())
            .finish()
    }
}
