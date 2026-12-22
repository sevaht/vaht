//! A spin box: a whole number in a field with arrows to step it.
//!
//! The keyboard's arrows step it too while the field has focus.

use std::ops::RangeInclusive;

use eframe::egui::{self, Align2, Key, Modifiers, Rect, Response, Sense, Shape, Ui, Vec2};

/// How wide the number is, in points.
///
/// It is wide enough for any position, so the arrows never move as the number
/// grows.
const FIELD_WIDTH: f32 = 64.0;

/// How wide the arrows are, in points.
const ARROW_WIDTH: f32 = 16.0;

/// How long an arrow is held before it repeats, in seconds.
const REPEAT_DELAY: f64 = 0.4;

/// How often a held arrow steps, in seconds.
const REPEAT_INTERVAL: f64 = 0.05;

/// How far a step goes with Shift held, or with Page Up and Page Down.
const LONG_STEP: i32 = 10;

/// A number to be stepped within a range.
#[derive(Debug)]
pub(crate) struct Spinner<'value> {
    /// What it is called.
    name: &'value str,
    /// The label already drawn that names it, if one is: else it draws its
    /// own.
    named_by: Option<egui::Id>,
    /// What the number counts, drawn after the arrows.
    unit: Option<&'value str>,
    /// The number.
    value: &'value mut i32,
    /// What it can be; none if it cannot be changed.
    range: Option<RangeInclusive<i32>>,
}

/// Which way an arrow steps.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum Arrow {
    /// Towards larger numbers.
    Up,
    /// Towards smaller ones.
    Down,
}

/// What is being typed into the field, kept between frames while it has
/// focus.
#[derive(Debug, Clone)]
struct Typing {
    /// The text so far.
    text: String,
    /// The number when the text was last written from it.
    ///
    /// Another number there means it changed from elsewhere, and the text
    /// follows.
    from: i32,
}

impl<'value> Spinner<'value> {
    /// Returns a spinner called `name` for `value`, which can be any of
    /// `range`, or is only shown without one.
    pub(crate) fn new(
        name: &'value str,
        value: &'value mut i32,
        range: Option<RangeInclusive<i32>>,
    ) -> Self {
        Self {
            name,
            named_by: None,
            unit: None,
            value,
            range,
        }
    }

    /// Has it labeled by `label`, already drawn, instead of drawing its own.
    pub(crate) fn labelled_by(mut self, label: egui::Id) -> Self {
        self.named_by = Some(label);
        self
    }

    /// Has it show what the number counts after the arrows.
    pub(crate) fn unit(mut self, unit: Option<&'value str>) -> Self {
        self.unit = unit;
        self
    }

    /// Draws it, and returns whether the number changed.
    pub(crate) fn show(self, ui: &mut Ui) -> bool {
        let before = *self.value;
        let label = self.named_by.unwrap_or_else(|| ui.label(self.name).id);
        let Self {
            name,
            unit,
            value,
            range,
            ..
        } = self;
        ui.add_enabled_ui(range.is_some(), |ui| {
            let within = range.unwrap_or(before..=before);
            let step_to = |value: &mut i32, change: i32| {
                *value = value
                    .saturating_add(change)
                    .clamp(*within.start(), *within.end());
            };
            // The field and its arrows are one control: nothing between them.
            ui.spacing_mut().item_spacing.x = 0.0;
            let id = ui.make_persistent_id(name);
            let field = Self::field(ui, id, value, &within).labelled_by(label);
            let (area, _) =
                ui.allocate_exact_size(Vec2::new(ARROW_WIDTH, field.rect.height()), Sense::hover());
            let (top, bottom) = area.split_top_bottom_at_fraction(0.5);
            let step = if ui.input(|input| input.modifiers.shift) {
                LONG_STEP
            } else {
                1
            };
            for (arrow, rect, change) in [(Arrow::Up, top, step), (Arrow::Down, bottom, -step)] {
                if Self::arrow(ui, name, arrow, rect, &field) {
                    step_to(value, change);
                }
            }
            if let Some(unit) = unit {
                ui.add_space(4.0);
                ui.weak(unit);
            }
        });
        *value != before
    }

    /// Draws the number to be typed, stepped by the keyboard's arrows while it
    /// has focus.
    ///
    /// Page Up and Page Down step it too.
    ///
    /// What is typed is taken on Enter or on leaving, and Escape leaves it as
    /// it was.
    fn field(ui: &mut Ui, id: egui::Id, value: &mut i32, within: &RangeInclusive<i32>) -> Response {
        let field_id = id.with("field");
        let has_focus = ui.memory(|memory| memory.has_focus(field_id));
        if has_focus {
            let change = ui.input_mut(|input| {
                let count = |input: &mut egui::InputState, modifiers, key| {
                    i32::try_from(input.count_and_consume_key(modifiers, key)).unwrap_or(i32::MAX)
                };
                count(input, Modifiers::NONE, Key::ArrowUp)
                    - count(input, Modifiers::NONE, Key::ArrowDown)
                    + LONG_STEP
                        * (count(input, Modifiers::SHIFT, Key::ArrowUp)
                            - count(input, Modifiers::SHIFT, Key::ArrowDown)
                            + count(input, Modifiers::NONE, Key::PageUp)
                            - count(input, Modifiers::NONE, Key::PageDown))
            });
            if change != 0 {
                *value = value
                    .saturating_add(change)
                    .clamp(*within.start(), *within.end());
            }
        }
        let typing: Option<Typing> = ui.data(|data| data.get_temp(id));
        let mut text = match typing {
            Some(typing) if has_focus && typing.from == *value => typing.text,
            _ => value.to_string(),
        };
        let response = ui.add(
            egui::TextEdit::singleline(&mut text)
                .id(field_id)
                .desired_width(FIELD_WIDTH)
                .align(Align2::RIGHT_CENTER),
        );
        crate::keyboard::keeps_arrows(ui, &response);
        if response.lost_focus() {
            ui.data_mut(|data| data.remove::<Typing>(id));
            let is_cancelled = ui.input(|input| input.key_pressed(Key::Escape));
            if !is_cancelled && let Ok(typed) = text.trim().parse::<i32>() {
                *value = typed.clamp(*within.start(), *within.end());
            }
        } else if response.has_focus() {
            let from = *value;
            ui.data_mut(|data| data.insert_temp(id, Typing { text, from }));
        }
        response
    }

    /// Draws an arrow over `rect`, and returns whether to step now.
    ///
    /// It steps when pressed, and again and again while the button stays down.
    fn arrow(ui: &mut Ui, name: &str, arrow: Arrow, rect: Rect, field: &Response) -> bool {
        let id = field.id.with(arrow);
        // For the pointer only: the keyboard's arrows step the field itself,
        // so Tab does not stop here, and a press leaves the focus there.
        let response = ui.interact(rect, id, Sense::CLICK);
        if response.is_pointer_button_down_on() || response.clicked() {
            field.request_focus();
        }
        let label = match arrow {
            Arrow::Up => format!("Increase {name}"),
            Arrow::Down => format!("Decrease {name}"),
        };
        let is_enabled = ui.is_enabled();
        response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, is_enabled, &label));
        Self::paint(ui, &response, arrow, rect);
        let now = ui.input(|input| input.time);
        // When it steps next, while held.
        let next: Option<f64> = ui.data(|data| data.get_temp(id));
        let is_down = ui.input(|input| input.pointer.primary_down());
        match next {
            // Held: what is under the pointer does not matter until it is let
            // go.
            Some(next) if is_down => {
                ui.ctx()
                    .request_repaint_after(std::time::Duration::from_secs_f64(REPEAT_INTERVAL));
                if now < next {
                    return false;
                }
                ui.data_mut(|data| data.insert_temp(id, now + REPEAT_INTERVAL));
                true
            }
            // Let go: the press already stepped.
            Some(_) => {
                ui.data_mut(|data| data.remove::<f64>(id));
                false
            }
            None if response.is_pointer_button_down_on() => {
                ui.data_mut(|data| data.insert_temp(id, now + REPEAT_DELAY));
                ui.ctx()
                    .request_repaint_after(std::time::Duration::from_secs_f64(REPEAT_DELAY));
                true
            }
            // Pressed and let go between frames, or by a screen reader.
            None => response.clicked(),
        }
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
