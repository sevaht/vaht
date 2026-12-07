//! The picture of the monitors and what can be set of the one selected.

use eframe::egui::{self, Ui};
use vaht_ipc::{ModeDescription, OutputTransform};
use vaht_settings_model::displays::{Arrangement, Monitor};

use super::DisplaysApp;
use crate::displays::canvas::Gesture;
use crate::displays::link::Link;

/// The scales offered, besides the one a monitor has.
const SCALES: [f64; 5] = [1.0, 1.25, 1.5, 1.75, 2.0];

impl<L: Link> DisplaysApp<L> {
    /// Draws the picture of the monitors and the selected one's settings.
    pub(super) fn monitors(&mut self, ui: &mut Ui) {
        let gesture = self
            .canvas
            .show(ui, self.displays.arrangement(), self.monitor.as_deref());
        match gesture {
            Some(Gesture::Select(connector)) => self.monitor = Some(connector),
            Some(Gesture::Move(connector, wanted)) => {
                self.displays.arrangement_mut().move_to(&connector, wanted);
            }
            None => {}
        }
        let Some(monitor) = self
            .monitor
            .as_deref()
            .and_then(|connector| self.displays.arrangement().monitor(connector))
            .cloned()
        else {
            return;
        };
        self.monitor_settings(ui, &monitor);
    }

    /// Draws what can be set of `monitor`.
    fn monitor_settings(&mut self, ui: &mut Ui, monitor: &Monitor) {
        let connector = monitor.connector();
        let description = &monitor.description;
        ui.strong(format!(
            "{connector} · {} {}",
            description.make, description.model
        ));
        let arrangement = self.displays.arrangement_mut();
        let on_count = arrangement
            .monitors()
            .iter()
            .filter(|other| other.setup.is_enabled)
            .count();
        let setup = &monitor.setup;
        let mut is_enabled = setup.is_enabled;
        if ui.checkbox(&mut is_enabled, "On").changed() {
            arrangement.set_enabled(connector, is_enabled);
        }
        ui.add_enabled_ui(setup.is_enabled, |ui| {
            Self::mode_row(ui, monitor, arrangement);
            ui.horizontal(|ui| {
                let label = ui.label("Scale");
                egui::ComboBox::from_id_salt("scale")
                    .selected_text(Self::scale_name(setup.scale))
                    .show_ui(ui, |ui| {
                        for scale in SCALES {
                            let is_current = (setup.scale - scale).abs() < f64::EPSILON;
                            if ui
                                .selectable_label(is_current, Self::scale_name(scale))
                                .clicked()
                            {
                                arrangement.set_scale(connector, scale);
                            }
                        }
                    })
                    .response
                    .labelled_by(label.id);
                let label = ui.label("Rotation");
                egui::ComboBox::from_id_salt("rotation")
                    .selected_text(Self::transform_name(setup.transform))
                    .show_ui(ui, |ui| {
                        for transform in OutputTransform::ALL {
                            let is_current = setup.transform == transform;
                            if ui
                                .selectable_label(is_current, Self::transform_name(transform))
                                .clicked()
                            {
                                arrangement.set_transform(connector, transform);
                            }
                        }
                    })
                    .response
                    .labelled_by(label.id);
            });
            if (setup.scale - 1.0).abs() > f64::EPSILON {
                ui.weak(format!(
                    "Everything is drawn larger: the desktop here is {} of space.",
                    Self::resolution_name(monitor.size())
                ));
            }
            // A monitor alone is always at the top left.
            ui.add_enabled_ui(on_count > 1, |ui| {
                Self::position_row(ui, monitor, arrangement);
            });
            if ui.radio(setup.is_primary, "Primary").clicked() {
                arrangement.set_primary(connector);
            }
        });
    }

    /// Draws where `monitor` is, to be typed or dragged.
    fn position_row(ui: &mut Ui, monitor: &Monitor, arrangement: &mut Arrangement) {
        let mut position = monitor.setup.position;
        // One monitor's half-typed number is not another's.
        ui.push_id(monitor.connector(), |ui| {
            ui.horizontal(|ui| {
                let mut is_changed = false;
                for (name, value) in ["Position X", "Y"].into_iter().zip(&mut position) {
                    let label = ui.label(name);
                    // Taken when done: "1" on the way to "1920" is no place.
                    let field = egui::DragValue::new(value).update_while_editing(false);
                    is_changed |= ui.add(field).labelled_by(label.id).changed();
                }
                if is_changed {
                    arrangement.place_at(monitor.connector(), position);
                }
            });
        });
        ui.weak(
            "Pixels from the desktop's top left corner. Monitors always touch and never \
             overlap, so a number that would break that is adjusted.",
        );
    }

    /// Draws the choice of `monitor`'s resolution, and then of the rates it
    /// has at that resolution.
    fn mode_row(ui: &mut Ui, monitor: &Monitor, arrangement: &mut Arrangement) {
        let connector = monitor.connector();
        ui.horizontal(|ui| {
            let label = ui.label("Resolution");
            let resolution = monitor.setup.mode.map(|mode| [mode.width, mode.height]);
            egui::ComboBox::from_id_salt("resolution")
                .selected_text(resolution.map_or_else(String::new, Self::resolution_name))
                .show_ui(ui, |ui| {
                    for offered in monitor.resolutions() {
                        let is_current = resolution == Some(offered);
                        if ui
                            .selectable_label(is_current, Self::resolution_name(offered))
                            .clicked()
                        {
                            arrangement.set_resolution(connector, offered);
                        }
                    }
                })
                .response
                .labelled_by(label.id);
            let label = ui.label("Refresh rate");
            let rate = monitor.setup.mode.map(|mode| mode.refresh_millihertz);
            egui::ComboBox::from_id_salt("refresh")
                .selected_text(rate.map_or_else(String::new, Self::rate_name))
                .show_ui(ui, |ui| {
                    let Some(mode) = monitor.setup.mode else {
                        return;
                    };
                    for offered in monitor.refresh_rates([mode.width, mode.height]) {
                        let is_current = rate == Some(offered);
                        if ui
                            .selectable_label(is_current, Self::rate_name(offered))
                            .clicked()
                        {
                            arrangement.set_mode(
                                connector,
                                ModeDescription {
                                    refresh_millihertz: offered,
                                    ..mode
                                },
                            );
                        }
                    }
                })
                .response
                .labelled_by(label.id);
        });
    }

    /// Returns how a resolution is listed: `1920×1080`.
    pub(super) fn resolution_name([width, height]: [i32; 2]) -> String {
        format!("{width}×{height}")
    }

    /// Returns how a refresh rate is listed: `59.95 Hz`.
    pub(super) fn rate_name(millihertz: i32) -> String {
        let rate = format!("{:.2}", f64::from(millihertz) / 1000.0);
        let rate = rate.trim_end_matches('0').trim_end_matches('.');
        format!("{rate} Hz")
    }

    /// Returns how a scale is listed: `150%`.
    pub(super) fn scale_name(scale: f64) -> String {
        format!("{:.0}%", scale * 100.0)
    }

    /// Returns how a turn is listed.
    const fn transform_name(transform: OutputTransform) -> &'static str {
        match transform {
            OutputTransform::Normal => "Normal",
            OutputTransform::Turned90 => "90°",
            OutputTransform::Turned180 => "180°",
            OutputTransform::Turned270 => "270°",
            OutputTransform::Flipped => "Mirrored",
            OutputTransform::Flipped90 => "Mirrored, 90°",
            OutputTransform::Flipped180 => "Mirrored, 180°",
            OutputTransform::Flipped270 => "Mirrored, 270°",
        }
    }
}
