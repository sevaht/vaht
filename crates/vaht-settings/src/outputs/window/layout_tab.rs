//! The Layout tab: what can be set of the output selected, besides where
//! the picture puts it.

use std::rc::Weak;

use gtk::prelude::*;
use vaht_ipc::{ModeDescription, OutputKey, OutputTransform};
use vaht_settings_model::outputs::ArrangedOutput;

use super::scoped::OUTPUT_KEYS;
use super::{OutputsWindow, changed};
use crate::outputs::link::VahtLink;
use crate::outputs::state::Outputs;
use crate::widgets::{self, Choice, ChoiceList, column, labeled_by, row};

/// The scales offered, besides the one an output has.
const SCALES: [f64; 13] = [
    1.0, 1.25, 1.5, 1.75, 2.0, 2.25, 2.5, 2.75, 3.0, 3.25, 3.5, 3.75, 4.0,
];

/// How many logical pixels a page of a position's spin button steps.
const POSITION_PAGE: f64 = 10.0;

/// The Layout tab.
#[derive(Debug)]
pub(super) struct LayoutTab {
    /// What holds it.
    root: gtk::Box,
    /// The output's name and model.
    title: gtk::Label,
    /// Whether it is on.
    on: gtk::CheckButton,
    /// What can be set of one that is on.
    settings: gtk::Grid,
    /// Its resolution.
    resolution: ChoiceList<[i32; 2]>,
    /// Its refresh rate, at that resolution.
    rate: ChoiceList<i32>,
    /// Its scale.
    scale: ChoiceList<u32>,
    /// How it is turned.
    rotation: ChoiceList<OutputTransform>,
    /// What a scale other than 1 makes of its room.
    scale_note: gtk::Label,
    /// Where it is from the primary one, across.
    across: gtk::SpinButton,
    /// And down.
    down: gtk::SpinButton,
    /// What the position is from.
    position_note: gtk::Label,
    /// Whether it is the primary one.
    primary: gtk::CheckButton,
    /// What the selected profile finds it by.
    found_by: FoundBy,
}

/// What the selected profile finds an output by: its display or its connector.
#[derive(Debug)]
struct FoundBy {
    /// What names the list.
    name: gtk::Label,
    /// The list.
    list: ChoiceList<OutputKey>,
}

impl FoundBy {
    /// Returns that of `window`, on line `line` of `grid`.
    fn new(window: &Weak<OutputsWindow>, grid: &gtk::Grid, line: i32) -> Self {
        let weak = Weak::clone(window);
        let list = ChoiceList::new(move |key| {
            changed(&weak, |state| state.find_selected_by(key));
        });
        list.widget().set_tooltip_text(Some(
            "Whether the profile sets up this display wherever it is connected, or whatever \
             display is on this connector",
        ));
        let name = named(grid, line, "Profile finds it by", list.widget());
        Self { name, list }
    }

    /// Shows `key`; none hides it, as there is nothing to choose.
    fn show(&self, key: Option<OutputKey>) {
        self.name.set_visible(key.is_some());
        self.list.widget().set_visible(key.is_some());
        if let Some(key) = key {
            let keys = OUTPUT_KEYS.map(|(key, title)| Choice::of(key, title.to_owned()));
            self.list.show(keys.into(), &key);
        }
    }
}

impl LayoutTab {
    /// Returns the tab of `window`.
    pub(super) fn new(window: &Weak<OutputsWindow>) -> Self {
        let root = column();
        let title = widgets::strong("");
        let on = gtk::CheckButton::with_label("On");
        let weak = Weak::clone(window);
        on.connect_toggled(move |on| {
            let is_on = on.is_active();
            changed(&weak, |state| {
                if let Some(connector) = state.output().map(str::to_owned) {
                    state.arrange(|arrangement| arrangement.set_enabled(&connector, is_on));
                }
            });
        });
        let settings = widgets::grid();
        let weak = Weak::clone(window);
        let resolution = ChoiceList::new(move |resolution| {
            arranged(&weak, |arrangement, connector| {
                arrangement.set_resolution(connector, resolution);
            });
        });
        let weak = Weak::clone(window);
        let rate = ChoiceList::new(move |rate| {
            arranged(&weak, |arrangement, connector| {
                let Some(mode) = arrangement
                    .output(connector)
                    .and_then(|output| output.setup.mode)
                else {
                    return;
                };
                arrangement.set_mode(
                    connector,
                    ModeDescription {
                        refresh_millihertz: rate,
                        ..mode
                    },
                );
            });
        });
        named(&settings, 0, "Resolution", resolution.widget());
        named(&settings, 1, "Refresh rate", rate.widget());
        let weak = Weak::clone(window);
        let scale = ChoiceList::new(move |percent: u32| {
            arranged(&weak, |arrangement, connector| {
                arrangement.set_scale(connector, f64::from(percent) / 100.0);
            });
        });
        let weak = Weak::clone(window);
        let rotation = ChoiceList::new(move |transform| {
            arranged(&weak, |arrangement, connector| {
                arrangement.set_transform(connector, transform);
            });
        });
        named(&settings, 2, "Scale", scale.widget());
        named(&settings, 3, "Rotation", rotation.widget());
        let scale_note = widgets::dim("");
        settings.attach(&scale_note, 1, 4, 1, 1);
        let position = row();
        let across = position_spin(window, 0);
        let down = position_spin(window, 1);
        let y = widgets::label("Y");
        labeled_by(&down, &y);
        position.append(&across);
        position.append(&y);
        position.append(&down);
        let across_name = named(&settings, 5, "Position X", &position);
        labeled_by(&across, &across_name);
        let position_note = widgets::dim("");
        settings.attach(&position_note, 1, 6, 1, 1);
        let primary = gtk::CheckButton::with_label("Primary");
        let weak = Weak::clone(window);
        primary.connect_toggled(move |primary| {
            if primary.is_active() {
                arranged(&weak, |arrangement, connector| {
                    arrangement.set_primary(connector);
                });
            }
        });
        settings.attach(&primary, 0, 7, 2, 1);
        let found_by = FoundBy::new(window, &settings, 8);
        root.append(&title);
        root.append(&on);
        root.append(&settings);
        Self {
            root,
            title,
            on,
            settings,
            resolution,
            rate,
            scale,
            rotation,
            scale_note,
            across,
            down,
            position_note,
            primary,
            found_by,
        }
    }

    /// Returns what holds it, to place in a window.
    pub(super) const fn widget(&self) -> &gtk::Box {
        &self.root
    }

    /// Shows the output selected in `state`.
    pub(super) fn show(&self, state: &Outputs<VahtLink>) {
        let Some(output) = state.selected_output() else {
            self.root.set_visible(false);
            return;
        };
        self.root.set_visible(true);
        let setup = &output.setup;
        self.title.set_label(&output.title());
        self.on.set_active(setup.is_enabled);
        self.settings.set_sensitive(setup.is_enabled);
        self.show_modes(output);
        let now = percent(setup.scale);
        let offered = SCALES.map(percent);
        let scales = offered
            .into_iter()
            .chain((!offered.contains(&now)).then_some(now))
            .map(|scale| Choice::of(scale, format!("{scale}%")))
            .collect();
        self.scale.show(scales, &now);
        let rotations = OutputTransform::ALL
            .into_iter()
            .map(|transform| Choice::of(transform, transform_name(transform)))
            .collect();
        self.rotation.show(rotations, &setup.transform);
        widgets::show_words(
            &self.scale_note,
            ((setup.scale - 1.0).abs() > f64::EPSILON)
                .then(|| {
                    format!(
                        "Everything is drawn larger: the desktop here is {} of space.",
                        resolution_name(output.size())
                    )
                })
                .as_deref(),
        );
        self.show_position(state, output);
        self.primary.set_active(setup.is_primary);
        self.found_by
            .show(state.model().found_by(output.connector()));
    }

    /// Shows the resolutions `output` has, and its refresh rates at the one
    /// it is at.
    fn show_modes(&self, output: &ArrangedOutput) {
        let mode = output.setup.mode;
        let resolution = mode.map(|mode| [mode.width, mode.height]);
        let recommended = output.recommended_resolution();
        let resolutions = output
            .resolutions()
            .into_iter()
            .map(|offered| {
                Choice::of(
                    offered,
                    recommendation(resolution_name(offered), recommended == Some(offered)),
                )
            })
            .collect();
        self.resolution
            .show(resolutions, &resolution.unwrap_or_default());
        let rates = resolution.map_or_else(Vec::new, |resolution| {
            let recommended = output.recommended_rate(resolution);
            output
                .refresh_rates(resolution)
                .into_iter()
                .map(|offered| {
                    Choice::of(
                        offered,
                        recommendation(rate_name(offered), recommended == Some(offered)),
                    )
                })
                .collect()
        });
        self.rate.show(
            rates,
            &mode.map(|mode| mode.refresh_millihertz).unwrap_or_default(),
        );
    }

    /// Shows where `output` is from the primary one, to be stepped along the
    /// side it shares with another.
    fn show_position(&self, state: &Outputs<VahtLink>, output: &ArrangedOutput) {
        let arrangement = state.model().arrangement();
        let connector = output.connector();
        let offset = arrangement.offset(connector);
        for (axis, spin) in [&self.across, &self.down].into_iter().enumerate() {
            let range = arrangement.offset_range(connector, axis);
            spin.set_sensitive(range.is_some());
            let (least, most) = range.map_or((0, 0), |range| (*range.start(), *range.end()));
            let (shown_least, shown_most) = spin.range();
            if (shown_least, shown_most) != (f64::from(least), f64::from(most)) {
                spin.set_range(f64::from(least), f64::from(most));
            }
            let value = f64::from(offset[axis]);
            if (spin.value() - value).abs() > f64::EPSILON {
                spin.set_value(value);
            }
        }
        widgets::show_words(
            &self.position_note,
            Some(if output.setup.is_primary {
                "The other outputs are placed from the primary one: select one to move it."
            } else {
                "From the primary output. It slides along the side it shares; drag it to \
                 another side."
            }),
        );
    }
}

/// Puts `control` on line `line` of `grid`, after a label of `name`, which
/// names it, and returns the label.
fn named(grid: &gtk::Grid, line: i32, name: &str, control: &impl IsA<gtk::Widget>) -> gtk::Label {
    let label = widgets::label(name);
    labeled_by(control.upcast_ref::<gtk::Widget>(), &label);
    control.set_halign(gtk::Align::Start);
    grid.attach(&label, 0, line, 1, 1);
    grid.attach(control, 1, line, 1, 1);
    label
}

/// Returns the spin button of the selected output's position along `axis`
/// (0 across, 1 down) in `window`.
fn position_spin(window: &Weak<OutputsWindow>, axis: usize) -> gtk::SpinButton {
    let spin = gtk::SpinButton::with_range(0.0, 0.0, 1.0);
    spin.set_increments(1.0, POSITION_PAGE);
    spin.set_numeric(true);
    let weak = Weak::clone(window);
    spin.connect_value_changed(move |spin| {
        let value = spin.value_as_int();
        arranged(&weak, |arrangement, connector| {
            let mut offset = arrangement.offset(connector);
            offset[axis] = value;
            arrangement.set_offset(connector, offset);
        });
    });
    spin
}

/// Changes how `window`'s outputs are arranged through `edit` of the output
/// selected, if it is still open and one is.
fn arranged(
    window: &Weak<OutputsWindow>,
    edit: impl FnOnce(&mut vaht_settings_model::outputs::Arrangement, &str),
) {
    changed(window, |state| {
        if let Some(connector) = state.output().map(str::to_owned) {
            state.arrange(|arrangement| edit(arrangement, &connector));
        }
    });
}

/// Returns `scale` as a percent: `150` for 1.5.
fn percent(scale: f64) -> u32 {
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "a scale is between a fraction and a few times"
    )]
    let percent = (scale * 100.0).round().max(0.0) as u32;
    percent
}

/// Returns `name`, marked as what the output recommends if it is.
fn recommendation(name: String, is_recommended: bool) -> String {
    if is_recommended {
        format!("{name} (recommended)")
    } else {
        name
    }
}

/// Returns how a resolution is listed: `1920×1080`.
fn resolution_name([width, height]: [i32; 2]) -> String {
    format!("{width}×{height}")
}

/// Returns how a refresh rate is listed: `59.95 Hz`.
fn rate_name(millihertz: i32) -> String {
    let rate = format!("{:.2}", f64::from(millihertz) / 1000.0);
    let rate = rate.trim_end_matches('0').trim_end_matches('.');
    format!("{rate} Hz")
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolutions_rates_and_scales_are_named_apart() {
        assert_eq!(resolution_name([1920, 1080]), "1920×1080");
        assert_eq!(rate_name(59_951), "59.95 Hz");
        assert_eq!(rate_name(60_000), "60 Hz");
        assert_eq!(percent(1.25), 125);
    }
}
