//! The picture of the outputs and what can be set of the one selected.

use eframe::egui::{self, Ui};
use vaht_ipc::{ModeDescription, OutputTransform};
use vaht_settings_model::outputs::{ArrangedOutput, Arrangement};

use super::OutputsApp;
use super::spinner::Spinner;
use crate::outputs::canvas::Gesture;
use crate::outputs::link::Link;

/// The scales offered, besides the one an output has.
const SCALES: [f64; 5] = [1.0, 1.25, 1.5, 1.75, 2.0];

impl<L: Link> OutputsApp<L> {
    /// Draws the picture of the outputs and the selected one's settings.
    pub(super) fn outputs(&mut self, ui: &mut Ui) {
        let gesture = self
            .canvas
            .show(ui, self.window.arrangement(), self.output.as_deref());
        match gesture {
            Some(Gesture::Select(connector)) => self.output = Some(connector),
            Some(Gesture::Arrange(arrangement)) => {
                *self.window.arrangement_mut() = arrangement;
            }
            None => {}
        }
        let Some(output) = self
            .output
            .as_deref()
            .and_then(|connector| self.window.arrangement().output(connector))
            .cloned()
        else {
            return;
        };
        self.output_settings(ui, &output);
    }

    /// Draws what can be set of `output`.
    fn output_settings(&mut self, ui: &mut Ui, output: &ArrangedOutput) {
        let connector = output.connector();
        let description = &output.description;
        ui.strong(format!(
            "{connector} · {} {}",
            description.make, description.model
        ));
        let arrangement = self.window.arrangement_mut();
        let setup = &output.setup;
        let mut is_enabled = setup.is_enabled;
        if ui.checkbox(&mut is_enabled, "On").changed() {
            arrangement.set_enabled(connector, is_enabled);
        }
        ui.add_enabled_ui(setup.is_enabled, |ui| {
            Self::mode_row(ui, output, arrangement);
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
                    Self::resolution_name(output.size())
                ));
            }
            Self::position_row(ui, output, arrangement);
            if ui.radio(setup.is_primary, "Primary").clicked() {
                arrangement.set_primary(connector);
            }
        });
    }

    /// Draws where `output` is from the primary one, to be stepped along the
    /// side it shares with another.
    fn position_row(ui: &mut Ui, output: &ArrangedOutput, arrangement: &mut Arrangement) {
        let connector = output.connector();
        let mut offset = arrangement.offset(connector);
        // One output's half-typed number is not another's.
        ui.push_id(connector, |ui| {
            ui.horizontal(|ui| {
                let mut is_changed = false;
                for (axis, (name, value)) in
                    ["Position X", "Y"].into_iter().zip(&mut offset).enumerate()
                {
                    let range = arrangement.offset_range(connector, axis);
                    is_changed |= Spinner::new(name, value, range).show(ui);
                }
                if is_changed {
                    arrangement.set_offset(connector, offset);
                }
            });
        });
        ui.weak(if output.setup.is_primary {
            "The other outputs are placed from the primary one: select one to move it."
        } else {
            "From the primary output. It slides along the side it shares; drag it to \
             another side."
        });
    }

    /// Draws the choice of `output`'s resolution, and then of the rates it
    /// has at that resolution.
    fn mode_row(ui: &mut Ui, output: &ArrangedOutput, arrangement: &mut Arrangement) {
        let connector = output.connector();
        ui.horizontal(|ui| {
            let label = ui.label("Resolution");
            let resolution = output.setup.mode.map(|mode| [mode.width, mode.height]);
            egui::ComboBox::from_id_salt("resolution")
                .selected_text(resolution.map_or_else(String::new, Self::resolution_name))
                .show_ui(ui, |ui| {
                    let recommended = output.recommended_resolution();
                    for offered in output.resolutions() {
                        let is_current = resolution == Some(offered);
                        let name = Self::recommended(
                            Self::resolution_name(offered),
                            recommended == Some(offered),
                        );
                        if ui.selectable_label(is_current, name).clicked() {
                            arrangement.set_resolution(connector, offered);
                        }
                    }
                })
                .response
                .labelled_by(label.id);
            let label = ui.label("Refresh rate");
            let rate = output.setup.mode.map(|mode| mode.refresh_millihertz);
            egui::ComboBox::from_id_salt("refresh")
                .selected_text(rate.map_or_else(String::new, Self::rate_name))
                .show_ui(ui, |ui| {
                    let Some(mode) = output.setup.mode else {
                        return;
                    };
                    let recommended = output.recommended_rate([mode.width, mode.height]);
                    for offered in output.refresh_rates([mode.width, mode.height]) {
                        let is_current = rate == Some(offered);
                        let name = Self::recommended(
                            Self::rate_name(offered),
                            recommended == Some(offered),
                        );
                        if ui.selectable_label(is_current, name).clicked() {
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

    /// Returns `name`, marked as what the output recommends if it is.
    fn recommended(name: String, is_recommended: bool) -> String {
        if is_recommended {
            format!("{name} (recommended)")
        } else {
            name
        }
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
