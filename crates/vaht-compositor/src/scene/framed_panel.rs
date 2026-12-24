//! A panel painted once inside its style's border: a tooltip, the key mode
//! popup.

use smithay::utils::{Logical, Point, Rectangle, Scale};
use vaht_ui::{Panel, PanelContent, Style, StyleElement, Typesetter, WidgetState};

use super::{Outline, PanelTexture, SceneItem};

/// A panel's pixels and the outline around them, as the renderer takes
/// them.
#[derive(Debug)]
pub(crate) struct FramedPanel {
    /// Where it is, its border included.
    area: Rectangle<i32, Logical>,
    /// How wide its border is.
    border: i32,
    /// The panel's pixels.
    texture: PanelTexture,
    /// Its border.
    outline: Outline,
    /// How opaque it is drawn, as the style says.
    opacity: f32,
}

impl FramedPanel {
    /// Paints `panel` with `typesetter`, inside the border, corners and
    /// opacity `element` has in `style`; `area` is where it goes, that
    /// border included.
    pub(crate) fn paint<Content: PanelContent>(
        mut panel: Panel<Content>,
        area: Rectangle<i32, Logical>,
        (style, element): (&Style, StyleElement),
        typesetter: &mut Typesetter,
    ) -> Self {
        let framing = style.element_style(element, WidgetState::Focused);
        let corners = framing.corner_radii();
        panel.set_corners(corners.inset(framing.border.width));
        panel.paint(style, typesetter);
        let mut texture = PanelTexture::new();
        texture.upload(&panel);
        let mut outline = Outline::default();
        outline.update_as(Some(area), style, element, (corners, panel.scale()));
        Self {
            area,
            border: i32::try_from(framing.border.width).unwrap_or(0),
            texture,
            outline,
            opacity: framing.opacity(),
        }
    }

    /// Returns the elements that draw it, topmost first.
    pub(crate) fn render_elements(&self, scale: Scale<f64>) -> Vec<SceneItem> {
        let mut elements = self.outline.render_elements(scale, self.opacity);
        let inside = self.area.loc + Point::from((self.border, self.border));
        elements.extend(self.texture.item(inside, scale, self.opacity));
        elements
    }
}
