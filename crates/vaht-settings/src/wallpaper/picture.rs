//! The picture of the outputs: drawn to scale, each with its wallpaper, and
//! clicked to choose the output to change.

use std::path::Path;

use eframe::egui::{
    self, Color32, FontId, Pos2, Rect, Sense, Stroke, TextureHandle, TextureId, Ui, Vec2,
};
use vaht_ipc::{Background, Color, WallpaperChoice};

use super::thumbnails::Thumbnails;

/// How tall the picture is, in points.
const HEIGHT: f32 = 240.0;

/// The room left around the outputs, in points.
const MARGIN: f32 = 16.0;

/// The size of an output's connector written on it, in points.
const NAME_SIZE: f32 = 14.0;

/// An output in the picture.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct Placed {
    /// The output's connector.
    pub(super) connector: String,
    /// Where it is in the layout, in logical pixels.
    pub(super) layout: Rect,
    /// How many pixels it has, which its wallpaper is painted for.
    pub(super) pixels: [u32; 2],
    /// The wallpaper it shows.
    pub(super) choice: WallpaperChoice,
}

/// Returns `color` for egui.
fn egui_color(color: Color) -> Color32 {
    Color32::from_rgb(color.red, color.green, color.blue)
}

/// Returns the color a wallpaper shows before its picture is ready: the
/// background, or the middle of a gradient's ends.
fn stand_in(background: Background) -> Color32 {
    match background {
        Background::Solid(color) => egui_color(color),
        Background::Gradient { from, to, .. } => Color32::from_rgb(
            from.red.midpoint(to.red),
            from.green.midpoint(to.green),
            from.blue.midpoint(to.blue),
        ),
    }
}

/// Draws `placed`, each with its wallpaper, with the output on `selected`
/// marked (every output is, for none), and returns the output clicked.
pub(super) fn show(
    ui: &mut Ui,
    placed: &[Placed],
    selected: Option<&str>,
    thumbnails: &mut Thumbnails,
    directory: &Path,
) -> Option<String> {
    let (area, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), HEIGHT), Sense::hover());
    ui.painter()
        .rect_filled(area, 4.0, ui.visuals().extreme_bg_color);
    let bounds = placed
        .iter()
        .fold(Rect::NOTHING, |bounds, output| bounds.union(output.layout));
    if !bounds.is_positive() {
        return None;
    }
    let room = area.size() - Vec2::splat(MARGIN * 2.0);
    let zoom = (room.x / bounds.width()).min(room.y / bounds.height());
    let origin = area.center() - bounds.center().to_vec2() * zoom;
    let mut clicked = None;
    for output in placed {
        let rect = Rect::from_min_size(
            origin + output.layout.min.to_vec2() * zoom,
            output.layout.size() * zoom,
        );
        let response = ui.interact(rect, ui.scope_id().with(&output.connector), Sense::click());
        let label = format!("Output {}", output.connector);
        response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, &label));
        if response.clicked() {
            clicked = Some(output.connector.clone());
        }
        let is_selected = selected.is_none_or(|connector| connector == output.connector);
        let texture = thumbnails
            .get(&output.choice, output.pixels, directory)
            .map(TextureHandle::id);
        paint(ui, rect, output, texture, is_selected);
    }
    clicked
}

/// Paints `output` over `rect`, with its wallpaper's `texture` if that is
/// ready.
fn paint(ui: &Ui, rect: Rect, output: &Placed, texture: Option<TextureId>, is_selected: bool) {
    let painter = ui.painter();
    match texture {
        Some(texture) => {
            let whole = Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0));
            painter.image(texture, rect, whole, Color32::WHITE);
        }
        None => {
            painter.rect_filled(rect, 4.0, stand_in(output.choice.background));
        }
    }
    let visuals = ui.visuals();
    let stroke = if is_selected {
        Stroke::new(3.0, visuals.selection.bg_fill)
    } else {
        Stroke::new(1.0, visuals.widgets.noninteractive.fg_stroke.color)
    };
    painter.rect_stroke(rect, 4.0, stroke, egui::StrokeKind::Inside);
    // The name sits on a plate of its own, whatever the wallpaper is.
    let galley = painter.layout_no_wrap(
        output.connector.clone(),
        FontId::proportional(NAME_SIZE),
        Color32::WHITE,
    );
    let plate = Rect::from_min_size(
        rect.min + Vec2::splat(6.0),
        galley.size() + Vec2::splat(6.0),
    );
    painter.rect_filled(plate, 3.0, Color32::from_black_alpha(160));
    painter.galley(plate.min + Vec2::splat(3.0), galley, Color32::WHITE);
}
