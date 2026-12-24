//! Every window's frame, as the renderer takes it.
//!
//! The titlebar's and the handle's pixels ([`PanelTexture`]), one colored
//! buffer per line, and an arc at each rounded corner.
//!
//! The window manager paints each titlebar and handle (`Frame`); [`FrameTextures`]
//! copies new pixels into buffers the renderer can draw and turns frames
//! into render elements. A window's buffers go when the window does: each
//! update forgets the windows that are gone.

use std::collections::HashMap;

use smithay::backend::renderer::element::solid::SolidColorBuffer;
use smithay::utils::Scale;
use vaht_ui::{Style, StyleElement};

use super::{CornerTextures, PanelTexture, SceneItem};
use crate::config::Looks;
use crate::resources::{ResourceKind, ResourceLedger, Tracked};
use crate::window_manager::{FrameGeometry, Window, WindowId, WindowManager};

/// The frame buffers of every window, by window.
#[derive(Debug, Default)]
pub(crate) struct FrameTextures {
    /// Each window's buffers.
    by_window: HashMap<WindowId, FrameTexture>,
}

impl FrameTextures {
    /// Brings every window's buffers up to date with its frame, colored by its
    /// style among `looks`.
    ///
    /// It forgets the buffers of windows that are gone.
    pub(crate) fn update(
        &mut self,
        window_manager: &WindowManager,
        looks: &Looks,
        ledger: &ResourceLedger,
    ) {
        self.by_window
            .retain(|window, _| window_manager.window(*window).is_some());
        for window in window_manager.windows_top_down() {
            self.by_window
                .entry(window.id())
                .or_insert_with(|| FrameTexture::new(ledger))
                .update(
                    window,
                    &window.frame_geometry(),
                    looks.style(window.frame().look().id),
                    window_manager.opacity(window),
                );
        }
    }

    /// Returns the elements that draw the frame of `window` at `geometry`,
    /// topmost first; none before its buffers were first updated.
    pub(crate) fn render_elements(
        &self,
        window: WindowId,
        geometry: &FrameGeometry,
        scale: Scale<f64>,
    ) -> Vec<SceneItem> {
        self.by_window
            .get(&window)
            .map(|texture| texture.render_elements(geometry, scale))
            .unwrap_or_default()
    }
}

/// One window's frame buffers.
#[derive(Debug)]
struct FrameTexture {
    /// The titlebar's pixels.
    titlebar: PanelTexture,
    /// The handle's pixels.
    handle: PanelTexture,
    /// One colored buffer per line, in [`FrameGeometry::borders`]' order.
    borders: [SolidColorBuffer; FrameGeometry::LINES],
    /// Each corner's arc.
    corners: CornerTextures,
    /// How opaque the window is drawn, 0.0 to 1.0.
    opacity: f32,
    /// Counts the buffers while they exist.
    _tracked: Tracked,
}

impl FrameTexture {
    /// Creates empty buffers.
    fn new(ledger: &ResourceLedger) -> Self {
        Self {
            titlebar: PanelTexture::new(),
            handle: PanelTexture::new(),
            corners: CornerTextures::new(),
            borders: std::array::from_fn(|_| SolidColorBuffer::default()),
            opacity: 1.0,
            _tracked: ledger.track(ResourceKind::FrameTexture),
        }
    }

    /// Brings the textures of `window`'s frame up to date.
    ///
    /// It copies the titlebar and handle pixels if they are newer than the last
    /// copy, sizes and colors the lines for `geometry`, and takes the window's
    /// `opacity`.
    fn update(&mut self, window: &Window, geometry: &FrameGeometry, style: &Style, opacity: f32) {
        self.opacity = opacity;
        let frame = window.frame();
        self.titlebar.upload(frame.titlebar());
        self.handle.upload(frame.handle());
        let color = style
            .element_style(StyleElement::Border, frame.state())
            .border
            .color;
        for (buffer, rectangle) in self.borders.iter_mut().zip(geometry.borders) {
            buffer.update(rectangle.size, SceneItem::solid_color(color));
        }
        self.corners.update(
            geometry.corners,
            geometry.line_width,
            color,
            frame.titlebar().scale(),
        );
    }

    /// Returns the elements that draw the frame at `geometry`, topmost
    /// first.
    fn render_elements(&self, geometry: &FrameGeometry, scale: Scale<f64>) -> Vec<SceneItem> {
        let mut elements: Vec<SceneItem> = self
            .corners
            .items(geometry.outer, geometry.corners, scale, self.opacity)
            .collect();
        elements.extend(
            self.borders
                .iter()
                .zip(geometry.borders)
                .filter_map(|(buffer, line)| SceneItem::solid(buffer, line, scale, self.opacity)),
        );
        // Below the lines: the grips' lines are drawn over the handle.
        elements.extend(
            self.titlebar
                .item(geometry.titlebar.loc, scale, self.opacity),
        );
        if !geometry.handle.is_empty() {
            elements.extend(self.handle.item(geometry.handle.loc, scale, self.opacity));
        }
        elements
    }
}
