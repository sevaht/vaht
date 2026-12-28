//! What the renderer keeps between frames of one output.

use smithay::backend::renderer::Texture;

use super::{PanelImages, SurfaceTextures};

/// The textures and buffers the renderer imported for one output's frames.
///
/// They are kept while the frames show what they were made from.
#[derive(Debug)]
pub(crate) struct RenderCaches<T: Texture> {
    /// The textures of client surfaces.
    pub(crate) surfaces: SurfaceTextures<T>,
    /// The textures of vaht's own pictures.
    pub(crate) panels: PanelImages<T>,
}

impl<T: Texture> Default for RenderCaches<T> {
    fn default() -> Self {
        Self {
            surfaces: SurfaceTextures::default(),
            panels: PanelImages::default(),
        }
    }
}

impl<T: Texture> RenderCaches<T> {
    /// Starts a frame: nothing has been shown in it yet.
    pub(crate) fn begin_frame(&mut self) {
        self.surfaces.begin_frame();
        self.panels.begin_frame();
    }

    /// Ends a frame, dropping what it did not show.
    pub(crate) fn finish_frame(&mut self) {
        self.surfaces.finish_frame();
        self.panels.finish_frame();
    }

    /// Drops the textures of surfaces that are gone.
    pub(crate) fn drop_dead(&mut self) {
        self.surfaces.drop_dead();
    }
}
