//! A profile's layout as outputs to show and arrange, and the arrangement
//! made of them written back as a layout.
//!
//! An output the profile uses that is not connected stands in with what the
//! profile says of it: its mode is the only one it offers.

use vaht_ipc::{ModeDescription, OutputDescription, ProfileMode, ProfileOutput};

use super::{ArrangedOutput, Arrangement};

/// The mode a stand-in for an output not connected has when the profile
/// names none.
const STAND_IN_MODE: ModeDescription = ModeDescription {
    width: 1920,
    height: 1080,
    refresh_millihertz: 60_000,
};

/// A profile's layout, ready to arrange.
#[derive(Debug, Clone, PartialEq)]
pub struct ProfileArrangement {
    /// The outputs as the profile sets them up.
    pub arrangement: Arrangement,
    /// The outputs it uses that are not connected, by the name they are
    /// arranged under: what their entries match.
    pub missing: Vec<String>,
}

impl ProfileArrangement {
    /// Returns the outputs as `layout` sets them up, `connected` being the
    /// outputs there are.
    #[must_use]
    pub fn of(layout: &[ProfileOutput], connected: &[OutputDescription]) -> Self {
        let mut missing = Vec::new();
        let mut outputs: Vec<OutputDescription> = layout
            .iter()
            .map(|output| {
                let found = output.connector.as_deref().and_then(|connector| {
                    connected
                        .iter()
                        .find(|description| description.connector == connector)
                });
                let mut description = found.cloned().unwrap_or_else(|| {
                    missing.push(output.label.clone());
                    stand_in(output)
                });
                description.is_enabled = output.is_enabled;
                description.mode = Some(mode_of(output.mode, &description));
                description.position = output.position.unwrap_or_default();
                description.scale = output.scale;
                description.transform = output.transform;
                description.is_primary = output.is_enabled && output.is_primary;
                description
            })
            .collect();
        lay_out_the_unplaced(layout, &mut outputs);
        if !outputs
            .iter()
            .any(|output| output.is_enabled && output.is_primary)
            && let Some(first) = outputs
                .iter_mut()
                .filter(|output| output.is_enabled)
                .min_by_key(|output| (output.position[0], output.position[1]))
        {
            first.is_primary = true;
        }
        Self {
            arrangement: Arrangement::of(&outputs),
            missing,
        }
    }

    /// Returns `arranged`, made from this arrangement, as the layout to give
    /// the profile whose layout is `layout`.
    ///
    /// What is as the profile said stays said as it was (a mode or position
    /// left to vaht stays so).
    #[must_use]
    pub fn layout_of(
        &self,
        arranged: &Arrangement,
        layout: &[ProfileOutput],
    ) -> Vec<ProfileOutput> {
        arranged
            .outputs()
            .iter()
            .filter_map(|output| {
                let name = output.connector();
                let said = layout.iter().find(|said| self.name_of(said) == name)?;
                let base = self.arrangement.output(name)?;
                Some(Self::written(output, base, said))
            })
            .collect()
    }

    /// Returns the name `output` is arranged under: its connector, or what
    /// its entry matches if it is not connected.
    fn name_of<'output>(&self, output: &'output ProfileOutput) -> &'output str {
        output
            .connector
            .as_deref()
            .filter(|_| !self.missing.contains(&output.label))
            .unwrap_or(&output.label)
    }

    /// Returns `output` as a profile writes it, `base` being how the profile
    /// set it up, which `said` says.
    fn written(
        output: &ArrangedOutput,
        base: &ArrangedOutput,
        said: &ProfileOutput,
    ) -> ProfileOutput {
        let setup = &output.setup;
        let mode = if setup.mode == base.setup.mode {
            said.mode
        } else {
            setup.mode.map(|mode| ProfileMode {
                width: mode.width,
                height: mode.height,
                refresh_millihertz: Some(mode.refresh_millihertz),
            })
        };
        let position = if setup.position == base.setup.position {
            said.position
        } else {
            Some(setup.position)
        };
        ProfileOutput {
            mode,
            position,
            is_enabled: setup.is_enabled,
            scale: setup.scale,
            transform: setup.transform,
            is_primary: setup.is_enabled && setup.is_primary,
            ..said.clone()
        }
    }
}

/// Returns an output not connected as the profile says it is.
fn stand_in(output: &ProfileOutput) -> OutputDescription {
    let mode = output.mode.map_or(STAND_IN_MODE, |mode| ModeDescription {
        width: mode.width,
        height: mode.height,
        refresh_millihertz: mode
            .refresh_millihertz
            .unwrap_or(STAND_IN_MODE.refresh_millihertz),
    });
    OutputDescription {
        connector: output.label.clone(),
        make: String::new(),
        model: "not connected".to_owned(),
        serial: String::new(),
        is_enabled: output.is_enabled,
        is_primary: output.is_primary,
        mode: Some(mode),
        modes: vec![mode],
        preferred_mode: Some(mode),
        transform: output.transform,
        position: [0, 0],
        scale: output.scale,
        is_scanned_out: false,
    }
}

/// Returns the mode `description` has for a profile that says `mode`.
///
/// The one it offers at that size and rate, the fastest at that size without a
/// rate, and its preferred one without a mode.
fn mode_of(mode: Option<ProfileMode>, description: &OutputDescription) -> ModeDescription {
    let preferred = description
        .preferred_mode
        .or_else(|| description.modes.first().copied())
        .unwrap_or(STAND_IN_MODE);
    let Some(mode) = mode else {
        return preferred;
    };
    let at_size = description
        .modes
        .iter()
        .filter(|offered| offered.width == mode.width && offered.height == mode.height);
    let offered = match mode.refresh_millihertz {
        Some(rate) => at_size
            .min_by_key(|offered| (offered.refresh_millihertz - rate).abs())
            .copied(),
        None => at_size
            .max_by_key(|offered| offered.refresh_millihertz)
            .copied(),
    };
    offered.unwrap_or(ModeDescription {
        width: mode.width,
        height: mode.height,
        refresh_millihertz: mode
            .refresh_millihertz
            .unwrap_or(preferred.refresh_millihertz),
    })
}

/// Places the outputs whose `layout` entry names no position as vaht does.
///
/// They go in a row, to the right of those placed.
fn lay_out_the_unplaced(layout: &[ProfileOutput], outputs: &mut [OutputDescription]) {
    let size = |description: &OutputDescription| ArrangedOutput::of(description).size();
    let is_placed = |index: usize| {
        layout
            .get(index)
            .is_some_and(|said| said.position.is_some())
    };
    let mut right = outputs
        .iter()
        .enumerate()
        .filter(|(index, output)| output.is_enabled && is_placed(*index))
        .map(|(_, output)| output.position[0] + size(output)[0])
        .max()
        .unwrap_or(0);
    for (index, output) in outputs.iter_mut().enumerate() {
        if output.is_enabled && !is_placed(index) {
            output.position = [right, 0];
            right += size(output)[0];
        }
    }
}
