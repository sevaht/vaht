//! The picture of the monitors and what can be set of the one selected.

use eframe::egui::{self, Ui};
use vaht_ipc::{ModeDescription, OutputTransform};
use vaht_settings_model::displays::Monitor;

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
        let setup = &monitor.setup;
        let mut is_enabled = setup.is_enabled;
        if ui.checkbox(&mut is_enabled, "On").changed() {
            arrangement.set_enabled(connector, is_enabled);
        }
        ui.add_enabled_ui(setup.is_enabled, |ui| {
            ui.horizontal(|ui| {
                let label = ui.label("Mode");
                let current = setup.mode.map_or_else(String::new, Self::mode_name);
                egui::ComboBox::from_id_salt("mode")
                    .selected_text(current)
                    .show_ui(ui, |ui| {
                        for &mode in &description.modes {
                            let is_current = setup.mode == Some(mode);
                            if ui
                                .selectable_label(is_current, Self::mode_name(mode))
                                .clicked()
                            {
                                arrangement.set_mode(connector, mode);
                            }
                        }
                    })
                    .response
                    .labelled_by(label.id);
                let label = ui.label("Scale");
                egui::ComboBox::from_id_salt("scale")
                    .selected_text(format!("{}", setup.scale))
                    .show_ui(ui, |ui| {
                        for scale in SCALES {
                            let is_current = (setup.scale - scale).abs() < f64::EPSILON;
                            if ui
                                .selectable_label(is_current, format!("{scale}"))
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
            if ui.radio(setup.is_primary, "Primary").clicked() {
                arrangement.set_primary(connector);
            }
        });
    }

    /// Returns how a mode is listed: `1920×1080 @ 60 Hz`.
    pub(super) fn mode_name(mode: ModeDescription) -> String {
        let refresh = format!("{:.2}", f64::from(mode.refresh_millihertz) / 1000.0);
        let refresh = refresh.trim_end_matches('0').trim_end_matches('.');
        format!("{}×{} @ {refresh} Hz", mode.width, mode.height)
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
