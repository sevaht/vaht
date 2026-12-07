//! A whole number with arrows beside it to step it, which can also be typed
//! or dragged.

use std::ops::RangeInclusive;

use eframe::egui::{self, Rect, Response, Sense, Shape, Ui, Vec2};

/// How wide the arrows are, in points.
const ARROW_WIDTH: f32 = 16.0;

/// How long an arrow is held before it repeats, in seconds.
const REPEAT_DELAY: f64 = 0.4;

/// How often a held arrow steps, in seconds.
const REPEAT_INTERVAL: f64 = 0.05;

/// How far a step goes with Shift held.
const LONG_STEP: i32 = 10;

/// A number to be stepped within a range.
#[derive(Debug)]
pub(super) struct Spinner<'value> {
    /// What it is called.
    name: &'static str,
    /// The number.
    value: &'value mut i32,
    /// What it can be; none if it cannot be changed.
    range: Option<RangeInclusive<i32>>,
}

/// Which way an arrow steps.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Arrow {
    /// Towards larger numbers.
    Up,
    /// Towards smaller ones.
    Down,
}

impl<'value> Spinner<'value> {
    /// Returns a spinner called `name` for `value`, which can be any of
    /// `range`, or is only shown without one.
    pub(super) fn new(
        name: &'static str,
        value: &'value mut i32,
        range: Option<RangeInclusive<i32>>,
    ) -> Self {
        Self { name, value, range }
    }

    /// Draws it, and returns whether the number changed.
    pub(super) fn show(self, ui: &mut Ui) -> bool {
        let before = *self.value;
        let label = ui.label(self.name);
        let range = self.range;
        ui.add_enabled_ui(range.is_some(), |ui| {
            let within = range.unwrap_or(before..=before);
            // Taken when done: "1" on the way to "1920" is no place.
            let field = egui::DragValue::new(self.value)
                .range(within.clone())
                .update_while_editing(false);
            let height = ui.add(field).labelled_by(label.id).rect.height();
            let (area, _) = ui.allocate_exact_size(Vec2::new(ARROW_WIDTH, height), Sense::hover());
            let (top, bottom) = area.split_top_bottom_at_fraction(0.5);
            let step = ui.input(|input| if input.modifiers.shift { LONG_STEP } else { 1 });
            for (arrow, rect, change) in [(Arrow::Up, top, step), (Arrow::Down, bottom, -step)] {
                if Self::arrow(ui, self.name, arrow, rect) {
                    *self.value = (*self.value + change).clamp(*within.start(), *within.end());
                }
            }
        });
        *self.value != before
    }

    /// Draws an arrow over `rect`, and returns whether to step now: when
    /// pressed, and again and again while held.
    fn arrow(ui: &mut Ui, name: &str, arrow: Arrow, rect: Rect) -> bool {
        let id = ui.scope_id().with((name, arrow == Arrow::Up));
        let response = ui.interact(rect, id, Sense::click());
        let label = match arrow {
            Arrow::Up => format!("Increase {name}"),
            Arrow::Down => format!("Decrease {name}"),
        };
        let is_enabled = ui.is_enabled();
        response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, is_enabled, &label));
        Self::paint(ui, &response, arrow, rect);
        let now = ui.input(|input| input.time);
        let next: Option<f64> = ui.data(|data| data.get_temp(id));
        if response.is_pointer_button_down_on() {
            ui.ctx()
                .request_repaint_after(std::time::Duration::from_secs_f64(REPEAT_INTERVAL));
            let is_due = next.is_none_or(|next| now >= next);
            if is_due {
                let wait = if next.is_none() {
                    REPEAT_DELAY
                } else {
                    REPEAT_INTERVAL
                };
                ui.data_mut(|data| data.insert_temp(id, now + wait));
            }
            return is_due;
        }
        if next.is_some() {
            // The release of a press already counted.
            ui.data_mut(|data| data.remove::<f64>(id));
            return false;
        }
        // Pressed and released between frames, or by a screen reader.
        response.clicked()
    }

    /// Paints an arrow's triangle.
    fn paint(ui: &Ui, response: &Response, arrow: Arrow, rect: Rect) {
        let visuals = ui.style().interact(response);
        ui.painter()
            .rect_filled(rect.shrink(0.5), 2.0, visuals.weak_bg_fill);
        let middle = rect.center();
        let (half_width, half_height) = (rect.width() / 4.0, rect.height() / 4.0);
        let tip = match arrow {
            Arrow::Up => -half_height,
            Arrow::Down => half_height,
        };
        ui.painter().add(Shape::convex_polygon(
            vec![
                middle + Vec2::new(0.0, tip),
                middle + Vec2::new(half_width, -tip),
                middle + Vec2::new(-half_width, -tip),
            ],
            visuals.fg_stroke.color,
            egui::Stroke::NONE,
        ));
    }
}
