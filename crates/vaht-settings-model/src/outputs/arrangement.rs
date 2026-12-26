//! Where the outputs are, as the person arranging them moves them.
//!
//! Each is beside another and none over another, starting at the origin.

use std::ops::RangeInclusive;

use vaht_ipc::{ModeDescription, OutputChange, OutputDescription, OutputTransform, WantedMode};

/// How close, in logical pixels, a dragged output's edge comes to another's
/// to line up with it.
const SNAP_DISTANCE: i32 = 80;

/// How one output is to be set up.
#[derive(Debug, Clone, PartialEq)]
pub struct OutputArrangement {
    /// Its connector's name, such as `HDMI-A-1`.
    pub connector: String,
    /// Whether it is on; the rest is not looked at when it is not.
    pub is_enabled: bool,
    /// One of the modes it offers; the one it has without it.
    pub mode: Option<ModeDescription>,
    /// Where its top left corner goes in the layout, in logical pixels.
    pub position: [i32; 2],
    /// How much larger everything is drawn on it, 0.25 to 8.
    pub scale: f64,
    /// How it is turned.
    pub transform: OutputTransform,
    /// Whether it is the primary output.
    pub is_primary: bool,
}

impl From<&OutputArrangement> for OutputChange {
    /// What makes the output so, whatever it is now.
    fn from(arrangement: &OutputArrangement) -> Self {
        let change = Self {
            is_enabled: Some(arrangement.is_enabled),
            ..Self::to(arrangement.connector.clone())
        };
        if !arrangement.is_enabled {
            return change;
        }
        Self {
            mode: arrangement.mode.map(WantedMode::from),
            position: Some(arrangement.position),
            scale: Some(arrangement.scale),
            transform: Some(arrangement.transform),
            is_primary: arrangement.is_primary,
            ..change
        }
    }
}

/// One connected output and how it is to be set up.
#[derive(Debug, Clone, PartialEq)]
pub struct ArrangedOutput {
    /// What it is and what it can do, as vaht said.
    pub description: OutputDescription,
    /// How it is to be set up.
    pub setup: OutputArrangement,
}

impl ArrangedOutput {
    /// Returns the output as `description` says it is now.
    pub(super) fn of(description: &OutputDescription) -> Self {
        let mode = description
            .mode
            .or(description.preferred_mode)
            .or_else(|| description.modes.first().copied());
        Self {
            setup: OutputArrangement {
                connector: description.connector.clone(),
                is_enabled: description.is_enabled,
                mode,
                position: description.position,
                scale: description.scale,
                transform: description.transform,
                is_primary: description.is_primary,
            },
            description: description.clone(),
        }
    }

    /// Returns its connector's name.
    #[must_use]
    pub fn connector(&self) -> &str {
        &self.setup.connector
    }

    /// Returns whether it is the screen built into the computer, by the kind
    /// of its connector.
    fn is_built_in(&self) -> bool {
        ["eDP-", "LVDS-", "DSI-"]
            .iter()
            .any(|kind| self.connector().starts_with(kind))
    }

    /// Returns whether all it says of its model is a product number.
    ///
    /// That stands where a name is missing and means nothing to a person.
    fn has_only_a_product_number(&self) -> bool {
        self.description.model.starts_with("0x")
    }

    /// Returns what to call it besides its connector.
    ///
    /// It is that it is built in, else its model; nothing for a model that is
    /// only a number.
    #[must_use]
    pub fn known_as(&self) -> &str {
        if self.is_built_in() {
            "Built-in display"
        } else if self.has_only_a_product_number() {
            ""
        } else {
            &self.description.model
        }
    }

    /// Returns its heading: the connector, then what it is, its maker named
    /// only along with a model.
    #[must_use]
    pub fn title(&self) -> String {
        let connector = self.connector();
        let known_as = self.known_as();
        if self.is_built_in() {
            format!("{connector} · {known_as}")
        } else if known_as.is_empty() {
            connector.to_owned()
        } else {
            format!("{connector} · {} {known_as}", self.description.make)
        }
    }

    /// Returns the width and height the output says suit it best.
    ///
    /// They are its panel's own, which a larger mode is cut or squeezed down
    /// to.
    #[must_use]
    pub fn recommended_resolution(&self) -> Option<[i32; 2]> {
        self.description
            .preferred_mode
            .map(|mode| [mode.width, mode.height])
    }

    /// Returns the refresh rate the output says suits it best at
    /// `resolution`, if it names one there.
    #[must_use]
    pub fn recommended_rate(&self, resolution: [i32; 2]) -> Option<i32> {
        self.description
            .preferred_mode
            .filter(|mode| [mode.width, mode.height] == resolution)
            .map(|mode| mode.refresh_millihertz)
    }

    /// Returns the widths and heights its modes have, each once: the
    /// recommended one first, then the largest first.
    #[must_use]
    pub fn resolutions(&self) -> Vec<[i32; 2]> {
        let mut resolutions: Vec<[i32; 2]> = self
            .description
            .modes
            .iter()
            .map(|mode| [mode.width, mode.height])
            .collect();
        resolutions.sort_by_key(|&[width, height]| {
            std::cmp::Reverse((i64::from(width) * i64::from(height), width))
        });
        resolutions.dedup();
        if let Some(recommended) = self.recommended_resolution()
            && let Some(index) = resolutions
                .iter()
                .position(|&offered| offered == recommended)
        {
            let recommended = resolutions.remove(index);
            resolutions.insert(0, recommended);
        }
        resolutions
    }

    /// Returns the refresh rates it has at `resolution`, in millihertz, each
    /// once, the fastest first.
    #[must_use]
    pub fn refresh_rates(&self, resolution: [i32; 2]) -> Vec<i32> {
        let mut rates: Vec<i32> = self
            .description
            .modes
            .iter()
            .filter(|mode| [mode.width, mode.height] == resolution)
            .map(|mode| mode.refresh_millihertz)
            .collect();
        rates.sort_by_key(|&rate| std::cmp::Reverse(rate));
        rates.dedup();
        rates
    }

    /// Returns the width and height it covers in the layout, in logical
    /// pixels.
    #[must_use]
    pub fn size(&self) -> [i32; 2] {
        let (width, height) = self
            .setup
            .mode
            .map_or((1920, 1080), |mode| (mode.width, mode.height));
        let scaled = |pixels: i32| {
            #[expect(
                clippy::cast_possible_truncation,
                reason = "a screen's size over a scale of at least a quarter fits"
            )]
            let logical = (f64::from(pixels) / self.setup.scale).round() as i32;
            logical.max(1)
        };
        let size = [scaled(width), scaled(height)];
        if self.setup.transform.swaps_sides() {
            [size[1], size[0]]
        } else {
            size
        }
    }
}

/// A rectangle of the layout.
#[derive(Debug, Clone, Copy)]
struct Area {
    /// Its top left corner.
    position: [i32; 2],
    /// Its width and height.
    size: [i32; 2],
}

impl Area {
    /// Returns whether it and `other` share any of the layout.
    fn overlaps(self, other: Self) -> bool {
        [0, 1].into_iter().all(|axis| {
            self.position[axis] < other.position[axis] + other.size[axis]
                && other.position[axis] < self.position[axis] + self.size[axis]
        })
    }

    /// Returns whether it lies against `other` such that it can move along
    /// `axis` and stay against it.
    fn slides_along(self, other: Self, axis: usize) -> bool {
        let across = 1 - axis;
        let is_against = self.position[across] + self.size[across] == other.position[across]
            || other.position[across] + other.size[across] == self.position[across];
        is_against
            && self.position[axis] < other.position[axis] + other.size[axis]
            && other.position[axis] < self.position[axis] + self.size[axis]
    }

    /// Returns where an area of `size` wanted at `wanted` goes.
    ///
    /// Against one side of one of `others`, over none of them, as near as can
    /// be, its ends lining up with that one's when within `snap` of them.
    fn beside(wanted: [i32; 2], size: [i32; 2], others: &[Self], snap: i32) -> [i32; 2] {
        others
            .iter()
            .flat_map(|other| {
                [0, 1].into_iter().flat_map(move |axis| {
                    let along = 1 - axis;
                    let slid = other.slide(along, wanted[along], size[along], snap);
                    [
                        other.position[axis] - size[axis],
                        other.position[axis] + other.size[axis],
                    ]
                    .map(|against| {
                        let mut position = [0; 2];
                        position[axis] = against;
                        position[along] = slid;
                        position
                    })
                })
            })
            .filter(|&position| {
                let area = Self { position, size };
                !others.iter().any(|other| area.overlaps(*other))
            })
            .min_by_key(|position| {
                let across = i64::from(position[0] - wanted[0]);
                let down = i64::from(position[1] - wanted[1]);
                across * across + down * down
            })
            .unwrap_or(wanted)
    }

    /// Returns where along `axis` a side of length `length`, wanted at
    /// `wanted`, goes to touch this area.
    ///
    /// Its ends line up when within `snap`.
    fn slide(self, axis: usize, wanted: i32, length: i32, snap: i32) -> i32 {
        let start = self.position[axis];
        let end = start + self.size[axis];
        let slid = wanted.clamp(start - length + 1, end - 1);
        if (slid - start).abs() <= snap {
            start
        } else if (slid + length - end).abs() <= snap {
            end - length
        } else {
            slid
        }
    }
}

/// Every connected output.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Arrangement {
    /// The outputs, in the order vaht found them.
    outputs: Vec<ArrangedOutput>,
}

impl Arrangement {
    /// Returns the outputs as `outputs` say they are now.
    #[must_use]
    pub fn of(outputs: &[OutputDescription]) -> Self {
        Self {
            outputs: outputs.iter().map(ArrangedOutput::of).collect(),
        }
    }

    /// Returns the outputs, in the order vaht found them.
    #[must_use]
    pub fn outputs(&self) -> &[ArrangedOutput] {
        &self.outputs
    }

    /// Returns the output on `connector`.
    #[must_use]
    pub fn output(&self, connector: &str) -> Option<&ArrangedOutput> {
        self.outputs
            .iter()
            .find(|output| output.connector() == connector)
    }

    /// Returns what to ask vaht for.
    #[must_use]
    pub fn request(&self) -> Vec<OutputChange> {
        self.outputs
            .iter()
            .map(|output| OutputChange::from(&output.setup))
            .collect()
    }

    /// Returns whether `other` sets the outputs up as this does, whatever
    /// order it lists them in.
    ///
    /// An output off is only off.
    #[must_use]
    pub fn sets_up_as(&self, other: &Self) -> bool {
        let setups = |arrangement: &Self| {
            let mut setups: Vec<OutputArrangement> = arrangement
                .outputs
                .iter()
                .map(|output| {
                    let setup = &output.setup;
                    if setup.is_enabled {
                        setup.clone()
                    } else {
                        OutputArrangement {
                            connector: setup.connector.clone(),
                            is_enabled: false,
                            mode: None,
                            position: [0, 0],
                            scale: 1.0,
                            transform: OutputTransform::Normal,
                            is_primary: false,
                        }
                    }
                })
                .collect();
            setups.sort_by(|one, another| one.connector.cmp(&another.connector));
            setups
        };
        setups(self) == setups(other)
    }

    /// Returns whether `other` has the same outputs connected.
    #[must_use]
    pub fn has_the_outputs_of(&self, other: &Self) -> bool {
        self.outputs
            .iter()
            .map(ArrangedOutput::connector)
            .eq(other.outputs.iter().map(ArrangedOutput::connector))
    }

    /// Drags the output on `connector` as near to `wanted` as it can be.
    ///
    /// It stays against another output and over none, its edges catching on
    /// theirs.
    pub fn move_to(&mut self, connector: &str, wanted: [i32; 2]) {
        self.put(connector, wanted, SNAP_DISTANCE);
    }

    /// Returns how far the output on `connector` is right of and below the
    /// primary one.
    #[must_use]
    pub fn offset(&self, connector: &str) -> [i32; 2] {
        let origin = self.primary_position();
        self.output(connector).map_or([0; 2], |output| {
            [0, 1].map(|axis| output.setup.position[axis] - origin[axis])
        })
    }

    /// Returns the offsets the output on `connector` can slide between along
    /// `axis` (0 across, 1 down) while still touching.
    ///
    /// None if it is the primary one, which the offsets are from, or has no
    /// neighbor to slide along that way.
    #[must_use]
    pub fn offset_range(&self, connector: &str, axis: usize) -> Option<RangeInclusive<i32>> {
        let output = self.output(connector)?;
        if output.setup.is_primary || !output.setup.is_enabled {
            return None;
        }
        let area = Self::area(output);
        let origin = self.primary_position()[axis];
        self.outputs
            .iter()
            .filter(|other| other.connector() != connector && other.setup.is_enabled)
            .map(Self::area)
            .filter(|other| area.slides_along(*other, axis))
            .map(|other| {
                let start = other.position[axis] - area.size[axis] + 1 - origin;
                let end = other.position[axis] + other.size[axis] - 1 - origin;
                start..=end
            })
            .reduce(|one, two| *one.start().min(two.start())..=*one.end().max(two.end()))
    }

    /// Puts the output on `connector` exactly `offset` from the primary one,
    /// if that is allowed.
    ///
    /// It must be against another and over none; else it goes as near as can
    /// be.
    pub fn set_offset(&mut self, connector: &str, offset: [i32; 2]) {
        let origin = self.primary_position();
        self.put(connector, [0, 1].map(|axis| origin[axis] + offset[axis]), 0);
    }

    /// Returns where the primary output is.
    fn primary_position(&self) -> [i32; 2] {
        self.outputs
            .iter()
            .find(|output| output.setup.is_primary)
            .map_or([0; 2], |output| output.setup.position)
    }

    /// Moves the output on `connector` towards `wanted`, lining edges up
    /// within `snap`.
    fn put(&mut self, connector: &str, wanted: [i32; 2], snap: i32) {
        let Some(index) = self.index(connector) else {
            return;
        };
        let others: Vec<Area> = self
            .outputs
            .iter()
            .enumerate()
            .filter(|&(other, output)| other != index && output.setup.is_enabled)
            .map(|(_, output)| Self::area(output))
            .collect();
        let output = &mut self.outputs[index];
        let size = output.size();
        output.setup.position = Area::beside(wanted, size, &others, snap);
        self.settle();
    }

    /// Turns the output on `connector` on, at the right of the others, or
    /// off; the last one on stays on.
    pub fn set_enabled(&mut self, connector: &str, is_enabled: bool) {
        let Some(index) = self.index(connector) else {
            return;
        };
        let enabled_count = self
            .outputs
            .iter()
            .filter(|output| output.setup.is_enabled)
            .count();
        if !is_enabled && enabled_count <= 1 && self.outputs[index].setup.is_enabled {
            return;
        }
        let right = self
            .outputs
            .iter()
            .filter(|output| output.setup.is_enabled)
            .map(|output| output.setup.position[0] + output.size()[0])
            .max()
            .unwrap_or(0);
        let output = &mut self.outputs[index];
        if is_enabled && !output.setup.is_enabled {
            output.setup.position = [right, 0];
        }
        output.setup.is_enabled = is_enabled;
        self.settle();
    }

    /// Makes the output on `connector` the primary one, if it is on.
    pub fn set_primary(&mut self, connector: &str) {
        if self
            .output(connector)
            .is_some_and(|output| output.setup.is_enabled)
        {
            for output in &mut self.outputs {
                output.setup.is_primary = output.setup.connector == connector;
            }
        }
    }

    /// Sets the mode of the output on `connector`.
    pub fn set_mode(&mut self, connector: &str, mode: ModeDescription) {
        self.reshape(connector, |setup| setup.mode = Some(mode));
    }

    /// Sets the width and height of the output on `connector`.
    ///
    /// It keeps the rate it has now if it has that one at the size, else takes
    /// its fastest.
    pub fn set_resolution(&mut self, connector: &str, resolution: [i32; 2]) {
        let Some(output) = self.output(connector) else {
            return;
        };
        let rates = output.refresh_rates(resolution);
        let current = output.setup.mode.map(|mode| mode.refresh_millihertz);
        let rate = current
            .filter(|rate| rates.contains(rate))
            .or_else(|| rates.first().copied());
        if let Some(refresh_millihertz) = rate {
            let [width, height] = resolution;
            self.set_mode(
                connector,
                ModeDescription {
                    width,
                    height,
                    refresh_millihertz,
                },
            );
        }
    }

    /// Sets how much larger everything is drawn on `connector`.
    pub fn set_scale(&mut self, connector: &str, scale: f64) {
        self.reshape(connector, |setup| setup.scale = scale);
    }

    /// Sets how the output on `connector` is turned.
    pub fn set_transform(&mut self, connector: &str, transform: OutputTransform) {
        self.reshape(connector, |setup| setup.transform = transform);
    }

    /// Changes what `connector` covers with `change`, and closes up around it.
    ///
    /// Each output past its right or bottom edge moves with that edge, so every
    /// one stays on the side it was on.
    fn reshape(&mut self, connector: &str, change: impl FnOnce(&mut OutputArrangement)) {
        let Some(index) = self.index(connector) else {
            return;
        };
        let before = Self::area(&self.outputs[index]);
        change(&mut self.outputs[index].setup);
        let after = Self::area(&self.outputs[index]);
        if self.outputs[index].setup.is_enabled {
            let ends = [0, 1].map(|axis| before.position[axis] + before.size[axis]);
            let growth = [0, 1].map(|axis| after.size[axis] - before.size[axis]);
            for (other, output) in self.outputs.iter_mut().enumerate() {
                if other == index || !output.setup.is_enabled {
                    continue;
                }
                for axis in [0, 1] {
                    if output.setup.position[axis] >= ends[axis] {
                        output.setup.position[axis] += growth[axis];
                    }
                }
            }
        }
        self.settle();
    }

    /// Returns where the output on `connector` is in the list.
    fn index(&self, connector: &str) -> Option<usize> {
        self.outputs
            .iter()
            .position(|output| output.connector() == connector)
    }

    /// Returns what `output` covers.
    fn area(output: &ArrangedOutput) -> Area {
        Area {
            position: output.setup.position,
            size: output.size(),
        }
    }

    /// Puts each output that is on against those before it, left to right.
    ///
    /// It starts the layout at the origin and gives one the primary place.
    fn settle(&mut self) {
        let mut order: Vec<usize> = (0..self.outputs.len())
            .filter(|&index| self.outputs[index].setup.is_enabled)
            .collect();
        order.sort_by_key(|&index| self.outputs[index].setup.position);
        let mut placed: Vec<Area> = Vec::new();
        for &index in &order {
            let output = &mut self.outputs[index];
            let size = output.size();
            if !placed.is_empty() {
                output.setup.position = Area::beside(output.setup.position, size, &placed, 0);
            }
            placed.push(Self::area(output));
        }
        let origin = [0, 1].map(|axis| {
            placed
                .iter()
                .map(|area| area.position[axis])
                .min()
                .unwrap_or(0)
        });
        for &index in &order {
            let position = &mut self.outputs[index].setup.position;
            *position = [position[0] - origin[0], position[1] - origin[1]];
        }
        let has_primary = self
            .outputs
            .iter()
            .any(|output| output.setup.is_enabled && output.setup.is_primary);
        let first = order.first().copied();
        for (index, output) in self.outputs.iter_mut().enumerate() {
            if !has_primary {
                output.setup.is_primary = Some(index) == first;
            } else if !output.setup.is_enabled {
                output.setup.is_primary = false;
            }
        }
    }
}
