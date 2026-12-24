//! One open menu, as the renderer takes it.
//!
//! A menu is drawn as a window frame is: its panel's pixels
//! ([`PanelTexture`]), a colored buffer per line (the outline in
//! `menu.frame`'s border color, separators in the color
//! [`vaht_ui::style::ElementStyle::separator`] gives) and an arc at each
//! rounded corner ([`CornerTextures`]).

use smithay::backend::renderer::element::solid::SolidColorBuffer;
use smithay::utils::Scale;
use vaht_ui::{Panel, Style, StyleElement, WidgetState};

use super::{CornerTextures, PanelTexture, SceneItem};
use crate::menu::{MenuContent, MenuGeometry};

/// One open menu's buffers.
#[derive(Debug)]
pub(crate) struct MenuTexture {
    /// The panel's pixels.
    panel: PanelTexture,
    /// The outline's lines and the line under the title, in
    /// [`MenuGeometry::lines`]' order.
    lines: [SolidColorBuffer; 5],
    /// The separators' lines.
    separators: Vec<SolidColorBuffer>,
    /// Each corner's arc.
    corners: CornerTextures,
    /// How opaque the menu is drawn, as the style says.
    opacity: f32,
}

impl MenuTexture {
    /// Creates empty buffers.
    pub(crate) fn new() -> Self {
        Self {
            panel: PanelTexture::new(),
            lines: std::array::from_fn(|_| SolidColorBuffer::default()),
            separators: Vec::new(),
            corners: CornerTextures::new(),
            opacity: 1.0,
        }
    }

    /// Copies `panel`'s pixels if they are newer, and sizes and colors the
    /// lines for `geometry` as `style` styles menus.
    pub(crate) fn update(
        &mut self,
        panel: &Panel<MenuContent>,
        geometry: &MenuGeometry,
        style: &Style,
    ) {
        self.panel.upload(panel);
        let frame = style.element_style(StyleElement::MenuFrame, WidgetState::Focused);
        self.opacity = frame.opacity();
        let outline = frame.border.color;
        for (buffer, line) in self.lines.iter_mut().zip(&geometry.lines) {
            buffer.update(line.size, SceneItem::solid_color(outline));
        }
        self.separators
            .resize_with(geometry.separators.len(), SolidColorBuffer::default);
        for (buffer, line) in self.separators.iter_mut().zip(&geometry.separators) {
            buffer.update(line.size, SceneItem::solid_color(frame.separator()));
        }
        self.corners.update(
            geometry.corners,
            geometry.line_width,
            outline,
            panel.scale(),
        );
    }

    /// Returns the elements that draw the menu at `geometry`, topmost
    /// first.
    pub(crate) fn render_elements(
        &self,
        geometry: &MenuGeometry,
        scale: Scale<f64>,
    ) -> Vec<SceneItem> {
        let mut elements: Vec<SceneItem> = self
            .corners
            .items(geometry.outer, geometry.corners, scale, self.opacity)
            .collect();
        elements.extend(
            self.lines
                .iter()
                .zip(&geometry.lines)
                .chain(self.separators.iter().zip(&geometry.separators))
                .filter_map(|(buffer, line)| SceneItem::solid(buffer, *line, scale, self.opacity)),
        );
        elements.extend(self.panel.item(geometry.panel.loc, scale, self.opacity));
        elements
    }
}
