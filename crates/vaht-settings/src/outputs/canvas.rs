//! The picture of the outputs.
//!
//! Drawn to scale, each with its wallpaper, fitted to the middle of the window,
//! clicked to select and dragged to arrange.

use std::collections::HashMap;

use eframe::egui::{self, Color32, FontId, Pos2, Rect, Sense, Stroke, TextureId, Ui, Vec2};
use vaht_ipc::{Background, Color};
use vaht_settings_model::outputs::{ArrangedOutput, Arrangement};

/// How round the corners of the picture and its outputs are, in points.
const CORNER_RADIUS: f32 = 4.0;

/// How far outside an output the ring of its focus is drawn, in points.
const FOCUS_GAP: f32 = 3.0;

/// How thick the ring of the selected output is, in points.
const SELECTED_WIDTH: f32 = 3.0;

/// How far from the accent towards the strongest text the selected output's
/// ring is.
///
/// Some styles' accents are too dim to be seen as they are.
const SELECTED_LIFT: f32 = 0.55;

/// How much an output is darkened while another is selected, as the alpha of
/// black over it.
const PASSED_OVER_SHADE: u8 = 150;

/// How tall the picture is, in points.
const HEIGHT: f32 = 260.0;

/// The room left around the outputs, in points.
const MARGIN: f32 = 24.0;

/// The size of an output's connector written on it, in points.
const NAME_SIZE: f32 = 15.0;
/// The size of the lines below it (its model, whether it is primary or off),
/// in points.
const DETAIL_SIZE: f32 = 12.0;
/// The smallest text is made to fit an output, in points.
///
/// Lines that would need smaller are left out, the last first.
const SMALLEST_SIZE: f32 = 8.0;
/// The room kept between an output's lines and its edges, in points.
const LABEL_PADDING: f32 = 4.0;

/// The length of a dash, and of the gap after it, around an output that is
/// not connected, in points.
const DASH: f32 = 6.0;

/// How an output's face is painted.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct Face {
    /// Its wallpaper painted small, if that is ready.
    pub(super) texture: Option<TextureId>,
    /// The color it shows until then.
    pub(super) stand_in: Color32,
    /// Whether it is not connected: one a profile uses, drawn dashed.
    pub(super) is_missing: bool,
    /// Whether it shows a choice of its own, not the Default's: marked in a
    /// corner.
    pub(super) has_own: bool,
}

/// Returns the color a wallpaper shows before its picture is ready: the
/// background, or the middle of a gradient's ends.
pub(super) fn stand_in(background: Background) -> Color32 {
    let color = |color: Color| Color32::from_rgb(color.red, color.green, color.blue);
    match background {
        Background::Solid(solid) => color(solid),
        Background::Gradient { from, to, .. } => Color32::from_rgb(
            from.red.midpoint(to.red),
            from.green.midpoint(to.green),
            from.blue.midpoint(to.blue),
        ),
    }
}

/// The size of the "own" tag's text, in points.
const OWN_TAG_TEXT_SIZE: f32 = 11.0;

/// The room around the "own" tag's text, across and down, in points.
const OWN_TAG_PADDING: Vec2 = Vec2::new(5.0, 1.0);

/// How far the "own" tag sits in from its output's edges, in points.
const OWN_TAG_INSET: f32 = 4.0;

/// How an output's lines are written.
#[derive(Debug, Clone, Copy)]
struct Ink {
    /// The text's color.
    color: Color32,
    /// Whether the text sits on a dark plate, to be read over a wallpaper.
    has_plate: bool,
}

/// The picture's state between frames.
#[derive(Debug, Default)]
pub(super) struct Canvas {
    /// The drag going on, if one is.
    drag: Option<Drag>,
}

/// An output being dragged.
#[derive(Debug)]
struct Drag {
    /// The output, by connector.
    connector: String,
    /// The outputs as they were when it began.
    ///
    /// Each place of the pointer is tried from these, so passing through
    /// leaves nothing moved.
    start: Arrangement,
    /// An output that stays where it is drawn meanwhile, by connector.
    anchor: String,
    /// Where the anchor is drawn.
    anchor_on_screen: Pos2,
    /// Points to a logical pixel, as when it began.
    zoom: f32,
    /// How far the pointer has gone, in points.
    moved: Vec2,
}

/// What the person did to the picture.
#[derive(Debug, Clone, PartialEq)]
pub(super) enum Gesture {
    /// Selected this output.
    Select(String),
    /// Dragged an output, which makes the outputs this.
    Arrange(Arrangement),
}

/// How an output is marked, given which is selected.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Mark {
    /// It is the one selected.
    Selected,
    /// Another is selected.
    PassedOver,
    /// None is selected.
    Unmarked,
}

impl Mark {
    /// Returns the mark of the output on `connector` while `selected` is.
    fn of(connector: &str, selected: Option<&str>) -> Self {
        match selected {
            Some(selected) if selected == connector => Self::Selected,
            Some(_) => Self::PassedOver,
            None => Self::Unmarked,
        }
    }
}

/// How the layout's logical pixels become points on screen.
#[derive(Debug, Clone, Copy)]
struct View {
    /// Where the layout's origin is drawn.
    origin: Pos2,
    /// Points to a logical pixel.
    zoom: f32,
}

impl View {
    /// Returns the view that fits all of `arrangement` in the middle of
    /// `area`.
    fn fitting(arrangement: &Arrangement, area: Rect) -> Self {
        let mut bounds = Rect::NOTHING;
        for output in arrangement.outputs() {
            bounds = bounds.union(Self::layout_rect(output, arrangement));
        }
        let room = area.size() - Vec2::splat(MARGIN * 2.0);
        let zoom = (room.x / bounds.width()).min(room.y / bounds.height());
        let zoom = if zoom.is_finite() {
            zoom.max(0.01)
        } else {
            0.1
        };
        Self {
            origin: area.center() - bounds.center().to_vec2() * zoom,
            zoom,
        }
    }

    /// Returns where `output` is in the layout; one that is off sits in a
    /// row below those that are on.
    #[expect(
        clippy::cast_precision_loss,
        reason = "a layout's coordinates are small numbers"
    )]
    fn layout_rect(output: &ArrangedOutput, arrangement: &Arrangement) -> Rect {
        let size = output.size();
        let size = Vec2::new(size[0] as f32, size[1] as f32);
        if output.setup.is_enabled {
            let [x, y] = output.setup.position;
            return Rect::from_min_size(Pos2::new(x as f32, y as f32), size);
        }
        let bottom = arrangement
            .outputs()
            .iter()
            .filter(|output| output.setup.is_enabled)
            .map(|output| output.setup.position[1] + output.size()[1])
            .max()
            .unwrap_or(0);
        let before: i32 = arrangement
            .outputs()
            .iter()
            .filter(|other| !other.setup.is_enabled)
            .take_while(|other| other.connector() != output.connector())
            .map(|other| other.size()[0] / 2 + 80)
            .sum();
        Rect::from_min_size(Pos2::new(before as f32, (bottom + 120) as f32), size / 2.0)
    }

    /// Returns where `layout` is drawn.
    fn on_screen(self, layout: Rect) -> Rect {
        Rect::from_min_size(
            self.origin + layout.min.to_vec2() * self.zoom,
            layout.size() * self.zoom,
        )
    }
}

impl Drag {
    /// Returns a drag of the output on `connector`, beginning with
    /// `arrangement` drawn as `view` does.
    fn begin(connector: &str, arrangement: &Arrangement, view: View) -> Option<Self> {
        let anchor = arrangement
            .outputs()
            .iter()
            .find(|other| other.setup.is_enabled && other.connector() != connector)
            .or_else(|| arrangement.output(connector))?;
        Some(Self {
            connector: connector.to_owned(),
            start: arrangement.clone(),
            anchor: anchor.connector().to_owned(),
            anchor_on_screen: view.on_screen(View::layout_rect(anchor, arrangement)).min,
            zoom: view.zoom,
            moved: Vec2::ZERO,
        })
    }

    /// Returns the view that draws the anchor of `arrangement` where it was.
    fn view(&self, arrangement: &Arrangement) -> Option<View> {
        let anchor = arrangement.output(&self.anchor)?;
        let layout = View::layout_rect(anchor, arrangement).min;
        Some(View {
            origin: self.anchor_on_screen - layout.to_vec2() * self.zoom,
            zoom: self.zoom,
        })
    }

    /// Returns the outputs with the one dragged where the pointer has taken
    /// it.
    fn arrangement(&self) -> Arrangement {
        let mut arrangement = self.start.clone();
        if let Some(output) = self.start.output(&self.connector) {
            let [x, y] = output.setup.position;
            let moved = self.moved / self.zoom;
            #[expect(
                clippy::cast_possible_truncation,
                reason = "a drag within the window is a small number of pixels"
            )]
            let by = [moved.x.round() as i32, moved.y.round() as i32];
            arrangement.move_to(&self.connector, [x + by[0], y + by[1]]);
        }
        arrangement
    }
}

impl Canvas {
    /// Draws `arrangement`, each output with its face in `faces`, and returns
    /// what the person did.
    ///
    /// The output on `selected` is marked.
    pub(super) fn show(
        &mut self,
        ui: &mut Ui,
        arrangement: &Arrangement,
        selected: Option<&str>,
        faces: &HashMap<String, Face>,
    ) -> Option<Gesture> {
        let (area, _) =
            ui.allocate_exact_size(Vec2::new(ui.available_width(), HEIGHT), Sense::hover());
        ui.painter()
            .rect_filled(area, CORNER_RADIUS, ui.visuals().extreme_bg_color);
        if self
            .drag
            .as_ref()
            .is_some_and(|drag| !drag.start.has_the_outputs_of(arrangement))
        {
            self.drag = None;
        }
        // While one is dragged, the picture neither rescales nor recenters.
        let view = self
            .drag
            .as_ref()
            .and_then(|drag| drag.view(arrangement))
            .unwrap_or_else(|| View::fitting(arrangement, area));
        let mut gesture = None;
        for output in arrangement.outputs() {
            let connector = output.connector();
            let rect = view.on_screen(View::layout_rect(output, arrangement));
            let sense = if output.setup.is_enabled {
                Sense::click_and_drag()
            } else {
                Sense::click()
            };
            let response = ui.interact(rect, ui.scope_id().with(connector), sense);
            let label = format!("Output {connector}");
            response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, &label));
            if response.clicked() || response.drag_started() {
                gesture = Some(Gesture::Select(connector.to_owned()));
            }
            if response.drag_started() {
                self.drag = Drag::begin(connector, arrangement, view);
            }
            if let Some(drag) = &mut self.drag
                && drag.connector == connector
            {
                drag.moved += response.drag_delta();
                if !response.drag_started() {
                    gesture = Some(Gesture::Arrange(drag.arrangement()));
                }
                if response.drag_stopped() {
                    self.drag = None;
                }
            }
            let face = faces.get(connector).copied();
            Self::paint(ui, rect, output, face, Mark::of(connector, selected));
            if response.has_focus() {
                let ring = ui.visuals().widgets.active.bg_stroke;
                ui.painter().rect_stroke(
                    rect.expand(FOCUS_GAP),
                    CORNER_RADIUS,
                    ring,
                    egui::StrokeKind::Outside,
                );
            }
        }
        gesture
    }

    /// Paints `output` over `rect`, its wallpaper as `face` says while it is
    /// on.
    fn paint(ui: &Ui, rect: Rect, output: &ArrangedOutput, face: Option<Face>, mark: Mark) {
        let visuals = ui.visuals();
        let painter = ui.painter();
        let is_on = output.setup.is_enabled;
        let text = if is_on {
            Color32::WHITE
        } else {
            visuals.weak_text_color()
        };
        match face.filter(|_| is_on) {
            Some(Face {
                texture: Some(texture),
                ..
            }) => {
                let whole = Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0));
                painter.image(texture, rect, whole, Color32::WHITE);
            }
            Some(Face { stand_in, .. }) => {
                painter.rect_filled(rect, CORNER_RADIUS, stand_in);
            }
            None if is_on => {
                painter.rect_filled(rect, CORNER_RADIUS, visuals.widgets.inactive.bg_fill);
            }
            None => {}
        }
        if mark == Mark::PassedOver && is_on {
            let shade = Color32::from_black_alpha(PASSED_OVER_SHADE);
            painter.rect_filled(rect, CORNER_RADIUS, shade);
        }
        let stroke = if mark == Mark::Selected {
            let accent = visuals.selection.bg_fill;
            let ring = accent.lerp_to_gamma(visuals.strong_text_color(), SELECTED_LIFT);
            Stroke::new(SELECTED_WIDTH, ring)
        } else {
            Stroke::new(1.0, visuals.widgets.noninteractive.bg_stroke.color)
        };
        if face.is_some_and(|face| face.is_missing) {
            let corners = [
                rect.left_top(),
                rect.right_top(),
                rect.right_bottom(),
                rect.left_bottom(),
                rect.left_top(),
            ];
            painter.extend(egui::Shape::dashed_line(&corners, stroke, DASH, DASH));
        } else {
            painter.rect_stroke(rect, CORNER_RADIUS, stroke, egui::StrokeKind::Inside);
        }
        if face.is_some_and(|face| face.has_own) {
            Self::mark_own(painter, rect, visuals.selection.bg_fill);
        }
        // One not connected says so in place of its model.
        let state = if !is_on {
            "off"
        } else if output.setup.is_primary {
            "primary"
        } else {
            ""
        };
        let lines: Vec<(&str, f32)> = [
            (output.connector(), NAME_SIZE),
            (output.known_as(), DETAIL_SIZE),
            (state, DETAIL_SIZE),
        ]
        .into_iter()
        .filter(|(line, _)| !line.is_empty())
        .collect();
        let ink = Ink {
            color: text,
            has_plate: is_on,
        };
        Self::write_lines(&painter.with_clip_rect(rect), rect, &lines, ink);
    }

    /// Marks `rect`'s top right corner with an "own" tag in `color`: its
    /// output has a choice of its own.
    fn mark_own(painter: &egui::Painter, rect: Rect, color: Color32) {
        let galley = painter.layout_no_wrap(
            "own".to_owned(),
            FontId::proportional(OWN_TAG_TEXT_SIZE),
            Color32::WHITE,
        );
        let size = galley.size() + 2.0 * OWN_TAG_PADDING;
        let tag = Rect::from_min_size(
            rect.right_top() + Vec2::new(-size.x - OWN_TAG_INSET, OWN_TAG_INSET),
            size,
        );
        painter.rect_filled(tag, tag.height() / 2.0, color);
        painter.galley(tag.min + OWN_TAG_PADDING, galley, Color32::WHITE);
    }

    /// Writes `lines` (each with its size) in the middle of `rect`, in `ink`.
    ///
    /// As many as fit are drawn, made smaller when they need to be.
    fn write_lines(painter: &egui::Painter, rect: Rect, lines: &[(&str, f32)], ink: Ink) {
        let color = ink.color;
        let room = rect.shrink(LABEL_PADDING).size();
        let galleys = |shown: &[(&str, f32)], fit: f32| -> Vec<_> {
            shown
                .iter()
                .map(|&(line, size)| {
                    painter.layout_no_wrap(line.to_owned(), FontId::proportional(size * fit), color)
                })
                .collect()
        };
        for count in (1..=lines.len()).rev() {
            let shown = &lines[..count];
            let natural = galleys(shown, 1.0);
            let width = natural
                .iter()
                .map(|galley| galley.size().x)
                .fold(0.0, f32::max);
            let height: f32 = natural.iter().map(|galley| galley.size().y).sum();
            let fit = (room.x / width).min(room.y / height).min(1.0);
            let smallest = shown.iter().map(|&(_, size)| size).fold(f32::MAX, f32::min);
            if fit * smallest < SMALLEST_SIZE && count > 1 {
                continue;
            }
            let fitted = galleys(shown, fit);
            let mut top = rect.center().y - height * fit / 2.0;
            if ink.has_plate {
                let plate = Rect::from_center_size(rect.center(), Vec2::new(width, height) * fit)
                    .expand(LABEL_PADDING);
                painter.rect_filled(plate, 3.0, Color32::from_black_alpha(160));
            }
            for galley in fitted {
                let size = galley.size();
                painter.galley(
                    Pos2::new(rect.center().x - size.x / 2.0, top),
                    galley,
                    color,
                );
                top += size.y;
            }
            return;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_selected_output_is_marked_and_the_others_passed_over() {
        assert_eq!(Mark::of("DP-1", Some("DP-1")), Mark::Selected);
        assert_eq!(Mark::of("DP-2", Some("DP-1")), Mark::PassedOver);
        assert_eq!(Mark::of("DP-2", None), Mark::Unmarked);
    }
}
