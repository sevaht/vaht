//! The picture of the monitors: drawn to scale, fitted to the middle of the
//! window, clicked to select and dragged to arrange.

use eframe::egui::{self, Color32, FontId, Pos2, Rect, Sense, Stroke, Ui, Vec2};
use vaht_settings_model::outputs::{Arrangement, Monitor};

/// How tall the picture is, in points.
const HEIGHT: f32 = 260.0;

/// The room left around the monitors, in points.
const MARGIN: f32 = 24.0;

/// The size of a monitor's connector written on it, in points.
const NAME_SIZE: f32 = 15.0;
/// The size of the lines below it (its model, whether it is primary or off),
/// in points.
const DETAIL_SIZE: f32 = 12.0;
/// The smallest text is made to fit a monitor, in points; lines that would
/// need smaller are left out, the last first.
const SMALLEST_SIZE: f32 = 8.0;
/// The room kept between a monitor's lines and its edges, in points.
const LABEL_PADDING: f32 = 4.0;

/// The picture's state between frames.
#[derive(Debug, Default)]
pub(super) struct Canvas {
    /// The drag going on, if one is.
    drag: Option<Drag>,
}

/// A monitor being dragged.
#[derive(Debug)]
struct Drag {
    /// The monitor, by connector.
    connector: String,
    /// The monitors as they were when it began: each place of the pointer is
    /// tried from these, so passing through leaves nothing moved.
    start: Arrangement,
    /// A monitor that stays where it is drawn meanwhile, by connector.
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
    /// Selected this monitor.
    Select(String),
    /// Dragged a monitor, which makes the monitors this.
    Arrange(Arrangement),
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
        for monitor in arrangement.monitors() {
            bounds = bounds.union(Self::layout_rect(monitor, arrangement));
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

    /// Returns where `monitor` is in the layout; one that is off sits in a
    /// row below those that are on.
    #[expect(
        clippy::cast_precision_loss,
        reason = "a layout's coordinates are small numbers"
    )]
    fn layout_rect(monitor: &Monitor, arrangement: &Arrangement) -> Rect {
        let size = monitor.size();
        let size = Vec2::new(size[0] as f32, size[1] as f32);
        if monitor.setup.is_enabled {
            let [x, y] = monitor.setup.position;
            return Rect::from_min_size(Pos2::new(x as f32, y as f32), size);
        }
        let bottom = arrangement
            .monitors()
            .iter()
            .filter(|monitor| monitor.setup.is_enabled)
            .map(|monitor| monitor.setup.position[1] + monitor.size()[1])
            .max()
            .unwrap_or(0);
        let before: i32 = arrangement
            .monitors()
            .iter()
            .filter(|other| !other.setup.is_enabled)
            .take_while(|other| other.connector() != monitor.connector())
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
    /// Returns a drag of the monitor on `connector`, beginning with
    /// `arrangement` drawn as `view` does.
    fn begin(connector: &str, arrangement: &Arrangement, view: View) -> Option<Self> {
        let anchor = arrangement
            .monitors()
            .iter()
            .find(|other| other.setup.is_enabled && other.connector() != connector)
            .or_else(|| arrangement.monitor(connector))?;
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
        let anchor = arrangement.monitor(&self.anchor)?;
        let layout = View::layout_rect(anchor, arrangement).min;
        Some(View {
            origin: self.anchor_on_screen - layout.to_vec2() * self.zoom,
            zoom: self.zoom,
        })
    }

    /// Returns the monitors with the one dragged where the pointer has taken
    /// it.
    fn arrangement(&self) -> Arrangement {
        let mut arrangement = self.start.clone();
        if let Some(monitor) = self.start.monitor(&self.connector) {
            let [x, y] = monitor.setup.position;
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
    /// Draws `arrangement` with the monitor on `selected` marked, and returns
    /// what the person did.
    pub(super) fn show(
        &mut self,
        ui: &mut Ui,
        arrangement: &Arrangement,
        selected: Option<&str>,
    ) -> Option<Gesture> {
        let (area, _) =
            ui.allocate_exact_size(Vec2::new(ui.available_width(), HEIGHT), Sense::hover());
        ui.painter()
            .rect_filled(area, 4.0, ui.visuals().extreme_bg_color);
        if self
            .drag
            .as_ref()
            .is_some_and(|drag| !drag.start.has_the_monitors_of(arrangement))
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
        for monitor in arrangement.monitors() {
            let connector = monitor.connector();
            let rect = view.on_screen(View::layout_rect(monitor, arrangement));
            let sense = if monitor.setup.is_enabled {
                Sense::click_and_drag()
            } else {
                Sense::click()
            };
            let response = ui.interact(rect, ui.scope_id().with(connector), sense);
            let label = format!("Monitor {connector}");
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
            Self::paint(ui, rect, monitor, selected == Some(connector));
        }
        gesture
    }

    /// Paints `monitor` over `rect`.
    fn paint(ui: &Ui, rect: Rect, monitor: &Monitor, is_selected: bool) {
        let visuals = ui.visuals();
        let (fill, text) = if monitor.setup.is_enabled {
            (
                visuals.widgets.inactive.bg_fill,
                visuals.strong_text_color(),
            )
        } else {
            (Color32::TRANSPARENT, visuals.weak_text_color())
        };
        let stroke = if is_selected {
            Stroke::new(3.0, visuals.selection.bg_fill)
        } else {
            Stroke::new(1.0, visuals.widgets.noninteractive.fg_stroke.color)
        };
        let painter = ui.painter();
        painter.rect(rect, 4.0, fill, stroke, egui::StrokeKind::Inside);
        let state = if !monitor.setup.is_enabled {
            "off"
        } else if monitor.setup.is_primary {
            "primary"
        } else {
            ""
        };
        let lines: Vec<(&str, f32)> = [
            (monitor.connector(), NAME_SIZE),
            (monitor.description.model.as_str(), DETAIL_SIZE),
            (state, DETAIL_SIZE),
        ]
        .into_iter()
        .filter(|(line, _)| !line.is_empty())
        .collect();
        Self::write_lines(&painter.with_clip_rect(rect), rect, &lines, text);
    }

    /// Writes `lines` (each with its size) in the middle of `rect`, as many
    /// as fit, made smaller when they need to be.
    fn write_lines(painter: &egui::Painter, rect: Rect, lines: &[(&str, f32)], color: Color32) {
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
