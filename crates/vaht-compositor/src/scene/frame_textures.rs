//! Every window's frame, as the renderer takes it.
//!
//! The titlebar's and the handle's pixels ([`PanelTexture`]), the lines
//! ([`LinesBuffer`]), and an arc at each rounded corner.
//!
//! The window manager paints each titlebar and handle (`Frame`); [`FrameTextures`]
//! copies new pixels into buffers the renderer can draw and turns frames
//! into render elements. A window's buffers go when the window does: each
//! update forgets the windows that are gone.

use std::collections::BTreeMap;

use smithay::backend::renderer::element::Id;
use smithay::utils::Scale;
use vaht_ui::{Style, StyleElement};

use super::{CornerTextures, LinesBuffer, PanelTexture, SceneItem, UnderlayElement};
use crate::config::Looks;
use crate::resources::{ResourceKind, ResourceLedger, Tracked};
use crate::window_manager::{FrameGeometry, Window, WindowId, WindowManager};

/// The frame buffers of every window, by window.
#[derive(Debug, Default)]
pub(crate) struct FrameTextures {
    /// Each window's buffers.
    by_window: BTreeMap<WindowId, FrameTexture>,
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
    ///
    /// They are drawn under the window's `content`, at `scale`.
    pub(crate) fn render_elements(
        &self,
        window: WindowId,
        geometry: &FrameGeometry,
        (scale, content): (Scale<f64>, &[SceneItem]),
    ) -> Vec<SceneItem> {
        self.by_window
            .get(&window)
            .map(|texture| texture.render_elements(geometry, (scale, content)))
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
    /// The lines, around and between its parts.
    lines: LinesBuffer,
    /// What the renderer knows the window's [`UnderlayElement`] by.
    underlay: Id,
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
            lines: LinesBuffer::new(),
            underlay: Id::new(),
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
        self.lines.update(
            geometry.outer,
            &geometry.borders,
            SceneItem::solid_color(color),
        );
        self.corners.update(
            geometry.corners,
            geometry.line_width,
            color,
            frame.titlebar().scale(),
        );
    }

    /// Returns the elements that draw the frame at `geometry`, topmost
    /// first, under the window's `content`.
    fn render_elements(
        &self,
        geometry: &FrameGeometry,
        (scale, content): (Scale<f64>, &[SceneItem]),
    ) -> Vec<SceneItem> {
        let mut elements: Vec<SceneItem> = self
            .corners
            .items(geometry.outer, geometry.corners, scale, self.opacity)
            .collect();
        elements.extend(
            self.lines
                .element(geometry.outer, scale, self.opacity)
                .map(SceneItem::Lines),
        );
        // Below the lines: the grips' lines are drawn over the handle, and at a
        // fractional scale a line may round to one pixel over what it borders.
        elements.extend(
            self.titlebar
                .item(geometry.titlebar.loc, scale, self.opacity),
        );
        if !geometry.handle.is_empty() {
            elements.extend(self.handle.item(geometry.handle.loc, scale, self.opacity));
        }
        let above = content.iter().chain(&elements);
        let underlay = UnderlayElement::hidden_by(
            above.flat_map(|item| item.opaque_areas(scale)),
            &self.underlay,
            geometry.outer.to_physical_precise_round(scale),
        );
        elements.extend(underlay.map(SceneItem::Underlay));
        elements
    }
}

#[cfg(test)]
mod tests {
    use smithay::utils::{Logical, Rectangle};
    use vaht_ui::style::Metrics;
    use vaht_ui::{Corner, CornerRadii, Pixmap};

    use super::*;
    use crate::window_manager::{FrameShape, OuterLines};

    /// Returns a picture as large as `area`, each byte of which is `value`.
    fn painted(area: Rectangle<i32, Logical>, value: u8) -> PanelTexture {
        let extent = |side| u32::try_from(side).expect("a size is not negative");
        let mut pixels =
            Pixmap::new(extent(area.size.w), extent(area.size.h)).expect("it is not empty");
        pixels.data_mut().fill(value);
        let mut texture = PanelTexture::new();
        texture.upload_pixels(&pixels, 1);
        texture
    }

    /// Returns the elements of a frame laid out by `metrics`, below a content
    /// each byte of which is `content`.
    fn elements(metrics: Metrics, content: u8) -> Vec<SceneItem> {
        let area = Rectangle::new((50, 60).into(), (300, 200).into());
        let geometry = FrameGeometry::around(area, metrics, FrameShape::Open, OuterLines::Shown);
        let mut texture = FrameTexture::new(&ResourceLedger::default());
        texture.titlebar = painted(geometry.titlebar, u8::MAX);
        texture.handle = painted(geometry.handle, u8::MAX);
        texture
            .lines
            .update(geometry.outer, &geometry.borders, [1.0; 4]);
        let scale = Scale::from(1.0);
        let content = painted(area, content).item(area.loc, scale, 1.0);
        texture.render_elements(&geometry, (scale, content.as_slice()))
    }

    #[test]
    fn an_opaque_window_hides_all_that_is_under_it() {
        let elements = elements(Style::built_in().metrics(), u8::MAX);
        // The lines are over what they border, which they may round onto.
        assert!(
            matches!(
                elements.as_slice(),
                [
                    SceneItem::Lines(_),
                    SceneItem::Panel(_),
                    SceneItem::Panel(_),
                    SceneItem::Underlay(_)
                ]
            ),
            "{elements:?}"
        );
    }

    #[test]
    fn a_window_that_can_be_seen_through_hides_nothing_as_a_whole() {
        let has_underlay = |metrics, content| {
            elements(metrics, content)
                .iter()
                .any(|item| matches!(item, SceneItem::Underlay(_)))
        };
        let square = Style::built_in().metrics();
        assert!(!has_underlay(square, 0x80), "through its content");
        let rounded = Metrics {
            frame_corners: CornerRadii::of(8, <Corner as strum::IntoEnumIterator>::iter()),
            ..square
        };
        assert!(!has_underlay(rounded, u8::MAX), "at its corners");
    }
}
