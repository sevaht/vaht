//! A window's frame painted into one image, without a window or a renderer.
//!
//! The Output settings window draws each output as a window in that output's
//! style, and `vaht style preview` saves one. The parts are a real window's:
//! its [`Frame`] paints the titlebar and the handle, and its
//! [`FrameGeometry`] says where they and the lines go. Only putting them
//! together is done here, in the order the scene draws them.

use smithay::utils::{Logical, Rectangle, Size};
use tiny_skia::{Paint, PixmapPaint, Transform};
use vaht_ipc::FramePreviewRequest;
use vaht_ui::color::ToSkia as _;
use vaht_ui::{Corner, CornerArc, Icon, Pixmap, Style, StyleElement, Typesetter, WidgetIcon};

use crate::config::{FrameSettings, InterfaceId, LookId};
use crate::resources::ResourceLedger;
use crate::scene::CornerTextures;
use crate::window_manager::{
    Frame, FrameGeometry, FrameHandle, FrameLook, FrameShape, OuterLines, TitlebarButtons,
};

/// The icon on a previewed frame: there is no window whose own it could show.
///
/// A real window without an icon shows none.
const ICON: &str = include_str!("frame_preview_icon.svg");

/// The frame to paint.
#[derive(Debug)]
pub(crate) struct PreviewedFrame<'frame> {
    /// The title on its titlebar.
    pub(crate) title: &'frame str,
    /// How large it is, its lines included.
    pub(crate) size: Size<i32, Logical>,
    /// Whether it looks focused.
    pub(crate) is_focused: bool,
    /// What it shows.
    pub(crate) shown: &'frame FrameSettings,
}

impl PreviewedFrame<'_> {
    /// Paints the frame in `style`, at the scale of `typesetter`.
    ///
    /// The titlebar's buttons are left out when they would take more than half
    /// of it, so the title has room, the icon when it would itself, and the handle when the content would have
    /// less than half the height with it. None if the frame has no room for
    /// any content.
    pub(crate) fn paint(
        &self,
        style: &Style,
        typesetter: &mut Typesetter,
        ledger: &ResourceLedger,
    ) -> Option<FramePreview> {
        let outer = Rectangle::from_size(self.size);
        let laid_out = |handle: FrameHandle| {
            let metrics = handle.applied_to(style.metrics());
            let content = FrameGeometry::content_within(outer, metrics, OuterLines::Shown);
            (metrics, content)
        };
        let (metrics, content) = Some(laid_out(FrameHandle::of_setting(self.shown.handle)))
            .filter(|(_, content)| {
                let frame_height = outer.size.h.cast_unsigned();
                FramePreviewRequest::leaves_room(frame_height, content.size.h)
            })
            .unwrap_or_else(|| laid_out(FrameHandle::Hidden));
        let geometry = FrameGeometry::around(content, metrics, FrameShape::Open, OuterLines::Shown);
        if geometry.outer != outer {
            return None;
        }
        let buttons = &self.shown.titlebar_buttons;
        // A button is about as wide as the titlebar is tall.
        let count = i32::try_from(buttons.left.len() + buttons.right.len()).unwrap_or(i32::MAX);
        let have_room =
            |count: i32| geometry.titlebar.size.h.saturating_mul(count) * 2 <= content.size.w;
        let buttons = if have_room(count) {
            buttons.clone()
        } else {
            TitlebarButtons {
                left: Vec::new(),
                right: Vec::new(),
            }
        };
        let look = FrameLook {
            id: LookId::default(),
            metrics,
            interface: InterfaceId::default(),
        };
        let mut frame = Frame::new(buttons, look, ledger);
        frame.set_title(self.title);
        frame.set_focused(self.is_focused);
        // An icon is as wide as the titlebar is tall, too.
        if self.shown.icon && have_room(1) {
            frame.set_icon(Self::icon(metrics.titlebar_height, typesetter.scale()));
        }
        frame.paint(&geometry, style, typesetter);
        let pixels =
            Sheet::new(outer.size, typesetter.scale())?.with_frame(&frame, &geometry, style);
        Some(FramePreview { pixels, content })
    }

    /// Returns [`ICON`] for a titlebar `titlebar_height` tall, with as many
    /// pixels as it covers at `scale`; none if there is no room for any.
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "an icon is at most as large as the preview, a few thousand pixels across"
    )]
    fn icon(titlebar_height: u32, scale: f64) -> Option<Icon> {
        let side = f64::from(WidgetIcon::side(titlebar_height)) * scale;
        Icon::from_svg(ICON, side.round() as u32)
    }
}

/// A frame painted, clear where a window's content goes.
#[derive(Debug)]
pub(crate) struct FramePreview {
    /// Its pixels.
    pub(crate) pixels: Pixmap,
    /// Where the content goes in it.
    pub(crate) content: Rectangle<i32, Logical>,
}

/// The image a frame's parts are put on.
#[derive(Debug)]
struct Sheet {
    /// Its pixels.
    pixels: Pixmap,
    /// How many of them make a logical one.
    scale: f64,
}

impl Sheet {
    /// Returns a clear sheet `size` large, with `scale` pixels to a logical
    /// one; none if that is no size.
    fn new(size: Size<i32, Logical>, scale: f64) -> Option<Self> {
        let size = size.to_f64().to_physical(scale).to_i32_round::<i32>();
        let pixels = Pixmap::new(u32::try_from(size.w).ok()?, u32::try_from(size.h).ok()?)?;
        Some(Self { pixels, scale })
    }

    /// Returns the sheet with `frame`, painted for `geometry`, put on it.
    fn with_frame(mut self, frame: &Frame, geometry: &FrameGeometry, style: &Style) -> Pixmap {
        for (area, painted) in [
            (geometry.titlebar, frame.titlebar().pixels()),
            (geometry.handle, frame.handle().pixels()),
        ] {
            if let Some(painted) = painted {
                self.place(painted, area);
            }
        }
        // Over the panels: the grips' lines are drawn over the handle.
        let color = style
            .element_style(StyleElement::Border, frame.state())
            .border
            .color;
        for line in geometry.borders {
            self.fill(line, color);
        }
        for corner in <Corner as strum::IntoEnumIterator>::iter() {
            let arc = CornerArc {
                corner,
                radius: geometry.corners.radius(corner),
                line_width: geometry.line_width,
                color,
            };
            if let Some(painted) = arc.paint_scaled(self.scale) {
                let square = CornerTextures::square(geometry.outer, corner, geometry.corners);
                self.place(&painted, square);
            }
        }
        self.pixels
    }

    /// Returns `area` in the sheet's pixels; none if it is empty.
    #[expect(
        clippy::cast_possible_truncation,
        reason = "a preview is a few thousand pixels across"
    )]
    fn on_sheet(&self, area: Rectangle<i32, Logical>) -> Option<tiny_skia::Rect> {
        let edge = |logical: i32| (f64::from(logical) * self.scale).round() as f32;
        tiny_skia::Rect::from_ltrb(
            edge(area.loc.x),
            edge(area.loc.y),
            edge(area.loc.x + area.size.w),
            edge(area.loc.y + area.size.h),
        )
        .filter(|on_sheet| on_sheet.width() > 0.0 && on_sheet.height() > 0.0)
    }

    /// Fills `area` with `color`.
    fn fill(&mut self, area: Rectangle<i32, Logical>, color: vaht_ui::Color) {
        let Some(area) = self.on_sheet(area) else {
            return;
        };
        let mut paint = Paint::default();
        paint.set_color(color.to_skia());
        paint.anti_alias = false;
        self.pixels
            .fill_rect(area, &paint, Transform::identity(), None);
    }

    /// Puts `painted` on `area`, stretched the pixel its size may differ by at
    /// a scale that is no whole number.
    #[expect(
        clippy::cast_precision_loss,
        reason = "a preview is a few thousand pixels across"
    )]
    fn place(&mut self, painted: &Pixmap, area: Rectangle<i32, Logical>) {
        let Some(area) = self.on_sheet(area) else {
            return;
        };
        let stretch = Transform::from_scale(
            area.width() / painted.width() as f32,
            area.height() / painted.height() as f32,
        );
        self.pixels.draw_pixmap(
            0,
            0,
            painted.as_ref(),
            &PixmapPaint::default(),
            stretch.post_translate(area.x(), area.y()),
            None,
        );
    }
}
