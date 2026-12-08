//! Where the monitors are, as the person arranging them moves them: each
//! beside another, none over another, starting at the origin.

use std::ops::RangeInclusive;

use vaht_ipc::{ModeDescription, OutputArrangement, OutputDescription, OutputTransform};

/// How close, in logical pixels, a dragged monitor's edge comes to another's
/// to line up with it.
const SNAP_DISTANCE: i32 = 80;

/// One connected monitor and how it is to be set up.
#[derive(Debug, Clone, PartialEq)]
pub struct Monitor {
    /// What it is and what it can do, as vaht said.
    pub description: OutputDescription,
    /// How it is to be set up.
    pub setup: OutputArrangement,
}

impl Monitor {
    /// Returns the monitor as `description` says it is now.
    fn of(description: &OutputDescription) -> Self {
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

    /// Returns the width and height the monitor says suit it best: its
    /// panel's own, which a larger mode is cut or squeezed down to.
    #[must_use]
    pub fn recommended_resolution(&self) -> Option<[i32; 2]> {
        self.description
            .preferred_mode
            .map(|mode| [mode.width, mode.height])
    }

    /// Returns the refresh rate the monitor says suits it best at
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

    /// Returns where an area of `size` wanted at `wanted` goes: against one
    /// side of one of `others`, over none of them, as near as can be, its
    /// ends lining up with that one's when within `snap` of them.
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

    /// Returns where along `axis` a side of length `length` wanted at
    /// `wanted` goes to touch this area, lining its ends up when within
    /// `snap`.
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

/// Every connected monitor.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Arrangement {
    /// The monitors, in the order vaht found them.
    monitors: Vec<Monitor>,
}

impl Arrangement {
    /// Returns the monitors as `outputs` say they are now.
    #[must_use]
    pub fn of(outputs: &[OutputDescription]) -> Self {
        Self {
            monitors: outputs.iter().map(Monitor::of).collect(),
        }
    }

    /// Returns the monitors, in the order vaht found them.
    #[must_use]
    pub fn monitors(&self) -> &[Monitor] {
        &self.monitors
    }

    /// Returns the monitor on `connector`.
    #[must_use]
    pub fn monitor(&self, connector: &str) -> Option<&Monitor> {
        self.monitors
            .iter()
            .find(|monitor| monitor.connector() == connector)
    }

    /// Returns what to ask vaht for.
    #[must_use]
    pub fn request(&self) -> Vec<OutputArrangement> {
        self.monitors
            .iter()
            .map(|monitor| monitor.setup.clone())
            .collect()
    }

    /// Returns whether `other` has the same monitors connected.
    #[must_use]
    pub fn has_the_monitors_of(&self, other: &Self) -> bool {
        self.monitors
            .iter()
            .map(Monitor::connector)
            .eq(other.monitors.iter().map(Monitor::connector))
    }

    /// Drags the monitor on `connector` as near to `wanted` as it can be
    /// while against another and over none, its edges catching on theirs.
    pub fn move_to(&mut self, connector: &str, wanted: [i32; 2]) {
        self.put(connector, wanted, SNAP_DISTANCE);
    }

    /// Returns how far the monitor on `connector` is right of and below the
    /// primary one.
    #[must_use]
    pub fn offset(&self, connector: &str) -> [i32; 2] {
        let origin = self.primary_position();
        self.monitor(connector).map_or([0; 2], |monitor| {
            [0, 1].map(|axis| monitor.setup.position[axis] - origin[axis])
        })
    }

    /// Returns the offsets the monitor on `connector` can slide between along
    /// `axis` (0 across, 1 down) while still touching: none if it is the
    /// primary one, which the offsets are from, or has no neighbor to slide
    /// along that way.
    #[must_use]
    pub fn offset_range(&self, connector: &str, axis: usize) -> Option<RangeInclusive<i32>> {
        let monitor = self.monitor(connector)?;
        if monitor.setup.is_primary || !monitor.setup.is_enabled {
            return None;
        }
        let area = Self::area(monitor);
        let origin = self.primary_position()[axis];
        self.monitors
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

    /// Puts the monitor on `connector` exactly `offset` from the primary one,
    /// if that is against another and over none; else as near as can be.
    pub fn set_offset(&mut self, connector: &str, offset: [i32; 2]) {
        let origin = self.primary_position();
        self.put(connector, [0, 1].map(|axis| origin[axis] + offset[axis]), 0);
    }

    /// Returns where the primary monitor is.
    fn primary_position(&self) -> [i32; 2] {
        self.monitors
            .iter()
            .find(|monitor| monitor.setup.is_primary)
            .map_or([0; 2], |monitor| monitor.setup.position)
    }

    /// Moves the monitor on `connector` towards `wanted`, lining edges up
    /// within `snap`.
    fn put(&mut self, connector: &str, wanted: [i32; 2], snap: i32) {
        let Some(index) = self.index(connector) else {
            return;
        };
        let others: Vec<Area> = self
            .monitors
            .iter()
            .enumerate()
            .filter(|&(other, monitor)| other != index && monitor.setup.is_enabled)
            .map(|(_, monitor)| Self::area(monitor))
            .collect();
        let monitor = &mut self.monitors[index];
        let size = monitor.size();
        monitor.setup.position = Area::beside(wanted, size, &others, snap);
        self.settle();
    }

    /// Turns the monitor on `connector` on, at the right of the others, or
    /// off; the last one on stays on.
    pub fn set_enabled(&mut self, connector: &str, is_enabled: bool) {
        let Some(index) = self.index(connector) else {
            return;
        };
        let enabled_count = self
            .monitors
            .iter()
            .filter(|monitor| monitor.setup.is_enabled)
            .count();
        if !is_enabled && enabled_count <= 1 && self.monitors[index].setup.is_enabled {
            return;
        }
        let right = self
            .monitors
            .iter()
            .filter(|monitor| monitor.setup.is_enabled)
            .map(|monitor| monitor.setup.position[0] + monitor.size()[0])
            .max()
            .unwrap_or(0);
        let monitor = &mut self.monitors[index];
        if is_enabled && !monitor.setup.is_enabled {
            monitor.setup.position = [right, 0];
        }
        monitor.setup.is_enabled = is_enabled;
        self.settle();
    }

    /// Makes the monitor on `connector` the primary one, if it is on.
    pub fn set_primary(&mut self, connector: &str) {
        if self
            .monitor(connector)
            .is_some_and(|monitor| monitor.setup.is_enabled)
        {
            for monitor in &mut self.monitors {
                monitor.setup.is_primary = monitor.setup.connector == connector;
            }
        }
    }

    /// Sets the mode of the monitor on `connector`.
    pub fn set_mode(&mut self, connector: &str, mode: ModeDescription) {
        self.reshape(connector, |setup| setup.mode = Some(mode));
    }

    /// Sets the width and height of the monitor on `connector`, at the rate it
    /// has now if it has that one there, else its fastest.
    pub fn set_resolution(&mut self, connector: &str, resolution: [i32; 2]) {
        let Some(monitor) = self.monitor(connector) else {
            return;
        };
        let rates = monitor.refresh_rates(resolution);
        let current = monitor.setup.mode.map(|mode| mode.refresh_millihertz);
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

    /// Sets how the monitor on `connector` is turned.
    pub fn set_transform(&mut self, connector: &str, transform: OutputTransform) {
        self.reshape(connector, |setup| setup.transform = transform);
    }

    /// Changes what `connector` covers with `change`, and closes up around it:
    /// each monitor past its right or bottom edge moves with that edge, so
    /// every one stays on the side it was on.
    fn reshape(&mut self, connector: &str, change: impl FnOnce(&mut OutputArrangement)) {
        let Some(index) = self.index(connector) else {
            return;
        };
        let before = Self::area(&self.monitors[index]);
        change(&mut self.monitors[index].setup);
        let after = Self::area(&self.monitors[index]);
        if self.monitors[index].setup.is_enabled {
            let ends = [0, 1].map(|axis| before.position[axis] + before.size[axis]);
            let growth = [0, 1].map(|axis| after.size[axis] - before.size[axis]);
            for (other, monitor) in self.monitors.iter_mut().enumerate() {
                if other == index || !monitor.setup.is_enabled {
                    continue;
                }
                for axis in [0, 1] {
                    if monitor.setup.position[axis] >= ends[axis] {
                        monitor.setup.position[axis] += growth[axis];
                    }
                }
            }
        }
        self.settle();
    }

    /// Returns where the monitor on `connector` is in the list.
    fn index(&self, connector: &str) -> Option<usize> {
        self.monitors
            .iter()
            .position(|monitor| monitor.connector() == connector)
    }

    /// Returns what `monitor` covers.
    fn area(monitor: &Monitor) -> Area {
        Area {
            position: monitor.setup.position,
            size: monitor.size(),
        }
    }

    /// Puts each monitor that is on against those before it, left to right,
    /// starts the layout at the origin, and gives one the primary place.
    fn settle(&mut self) {
        let mut order: Vec<usize> = (0..self.monitors.len())
            .filter(|&index| self.monitors[index].setup.is_enabled)
            .collect();
        order.sort_by_key(|&index| self.monitors[index].setup.position);
        let mut placed: Vec<Area> = Vec::new();
        for &index in &order {
            let monitor = &mut self.monitors[index];
            let size = monitor.size();
            if !placed.is_empty() {
                monitor.setup.position = Area::beside(monitor.setup.position, size, &placed, 0);
            }
            placed.push(Self::area(monitor));
        }
        let origin = [0, 1].map(|axis| {
            placed
                .iter()
                .map(|area| area.position[axis])
                .min()
                .unwrap_or(0)
        });
        for &index in &order {
            let position = &mut self.monitors[index].setup.position;
            *position = [position[0] - origin[0], position[1] - origin[1]];
        }
        let has_primary = self
            .monitors
            .iter()
            .any(|monitor| monitor.setup.is_enabled && monitor.setup.is_primary);
        let first = order.first().copied();
        for (index, monitor) in self.monitors.iter_mut().enumerate() {
            if !has_primary {
                monitor.setup.is_primary = Some(index) == first;
            } else if !monitor.setup.is_enabled {
                monitor.setup.is_primary = false;
            }
        }
    }
}
