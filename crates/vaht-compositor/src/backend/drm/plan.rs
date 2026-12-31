//! The DRM backend's decisions, made from plain values (R-TEST8).
//!
//! What the kernel reports goes in as data (a connector's modes, a GPU
//! driver's name, a key) and what to do comes out as data; the driver in
//! the rest of the backend only reads the devices and carries the answers
//! out. Every case is tested here, without hardware.

use std::collections::HashMap;

use smithay::input::keyboard::Keysym;

use crate::config::{HdrRequest, Vrr, WantedMode};
use crate::render::OutputKey;

/// One mode a connector offers.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct ConnectorMode {
    /// Its width, in pixels.
    pub(crate) width: i32,
    /// Its height, in pixels.
    pub(crate) height: i32,
    /// Its refresh rate, in millihertz.
    pub(crate) refresh_millihertz: i32,
    /// Whether the output prefers it: its native resolution.
    pub(crate) is_preferred: bool,
}

/// How well the mode chosen matches the one asked for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ModeFit {
    /// No mode was asked for: the output's preferred one.
    Preferred,
    /// The size and refresh rate asked for, or the size asked for at its
    /// fastest refresh rate.
    ///
    /// The refresh rate must be within half a hertz.
    Exact,
    /// The size asked for, at the refresh rate nearest the one asked for.
    NearestRefresh,
    /// The output has no mode of the size asked for: its preferred one.
    Unavailable,
}

/// How often vaht looks again, at most, while it waits after a frame that
/// changed nothing.
///
/// An empty commit takes two when it comes as vaht draws, and the picture
/// after it a third.
const MOST_LOOKS: u8 = 3;

/// Where an output's frames are, between vaht drawing them and the
/// output showing them.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) enum FrameState {
    /// Nothing to draw, nothing on its way.
    #[default]
    Idle,
    /// A frame should be drawn as soon as vaht gets to it.
    Due,
    /// A frame is on its way to the output, which shows it at its next
    /// vertical blank.
    ///
    /// `is_again_due` says another was asked for since.
    Queued {
        /// Whether a frame was asked for while this one was on its way.
        is_again_due: bool,
    },
    /// The last frame changed nothing, so nothing went to the output.
    ///
    /// vaht waits a refresh interval before drawing again, so a client
    /// committing unchanged frames does not make vaht spin. Up to
    /// [`MOST_LOOKS`] times in that wait it looks again as soon as it is
    /// asked: a program that commits first nothing and then its picture has
    /// it shown at the next refresh.
    Throttled {
        /// Whether a frame was asked for while waiting.
        is_again_due: bool,
        /// How often vaht has looked again in this wait.
        looks: u8,
    },
    /// A frame should be drawn as soon as vaht gets to it, though the wait
    /// after one that changed nothing is not over.
    LookingAgain {
        /// How often vaht has looked again in this wait, this time included.
        looks: u8,
    },
}

/// What the window on top of an output is, as variable refresh asks.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum TopWindow {
    /// A fullscreen window: a game or a video.
    Fullscreen,
    /// Any other window, or none.
    Other,
}

/// How an output is to show its frames, as its settings and windows ask.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct DisplayWants {
    /// When its refresh rate is to follow what is shown.
    pub(crate) vrr: Vrr,
    /// What is on top there.
    pub(crate) top: TopWindow,
    /// What HDR asks for; none for SDR.
    pub(crate) hdr: Option<HdrRequest>,
}

/// How each output was last asked to show its frames.
#[derive(Debug, Default)]
pub(super) struct DisplayRequests {
    /// What was asked of each.
    asked: HashMap<OutputKey, DisplayWants>,
}

impl DisplayRequests {
    /// Notes that `wants` is asked of `key`; returns whether it was not yet.
    pub(super) fn is_news(&mut self, key: OutputKey, wants: DisplayWants) -> bool {
        self.asked.insert(key, wants) != Some(wants)
    }

    /// Forgets `key`, which is unplugged.
    pub(super) fn forget(&mut self, key: OutputKey) {
        self.asked.remove(&key);
    }
}

/// Where a GPU's connector rescan is. A rescan probes each connector, which
/// reads the output's identity over its cable and takes a tenth of a second
/// or more, so it runs on a thread, one at a time; a change reported while one
/// runs is not lost, but asks for one more once it is done.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(super) enum Rescan {
    /// None runs.
    #[default]
    Idle,
    /// One runs.
    Running,
    /// One runs, and another change came after it began.
    Again,
}

impl Rescan {
    /// Notes that a rescan is wanted; returns whether to start one now,
    /// which is so unless one runs.
    pub(super) fn ask(&mut self) -> bool {
        match self {
            Self::Idle => {
                *self = Self::Running;
                true
            }
            Self::Running | Self::Again => {
                *self = Self::Again;
                false
            }
        }
    }

    /// Notes that the rescan that ran is done, and returns whether to start
    /// another.
    ///
    /// That is so if one was asked for meanwhile.
    pub(super) fn finish(&mut self) -> bool {
        match self {
            Self::Again => {
                *self = Self::Running;
                true
            }
            Self::Running | Self::Idle => {
                *self = Self::Idle;
                false
            }
        }
    }
}

/// What one GPU driver needs done differently.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct GpuQuirks {
    /// Whether windows may be shown on overlay planes, sparing the GPU
    /// from compositing them. NVIDIA's driver shows them wrongly.
    pub(crate) allows_overlay_planes: bool,
    /// Whether the kernel accepts the display state vaht found, put back
    /// as vaht lets go of the GPU. NVIDIA's driver refuses it every time
    /// (`Invalid argument`), after waiting out a flip still on its way for
    /// up to three seconds; the console is restored without it.
    pub(crate) restores_state_at_exit: bool,
    /// Whether an output's picture is taken away before it is turned off.
    ///
    /// Turning off an output that shows something, NVIDIA's driver waits for
    /// an event that it can itself hold back for three seconds
    /// (`upstream.md`, issue 4). With nothing shown there is no such event.
    pub(crate) clears_plane_before_turning_off: bool,
}

/// Picks the mode of `modes` that `wanted` asks for, or the preferred one
/// without it.
///
/// It is none if the connector offers no mode at all.
pub(crate) fn choose_mode(
    modes: &[ConnectorMode],
    wanted: Option<WantedMode>,
) -> Option<(usize, ModeFit)> {
    let preferred = modes
        .iter()
        .position(|mode| mode.is_preferred)
        .or_else(|| (!modes.is_empty()).then_some(0))?;
    let Some(wanted) = wanted else {
        return Some((preferred, ModeFit::Preferred));
    };
    let same_size: Vec<(usize, &ConnectorMode)> = modes
        .iter()
        .enumerate()
        .filter(|(_, mode)| mode.width == wanted.width && mode.height == wanted.height)
        .collect();
    let Some(&(fastest, _)) = same_size
        .iter()
        .max_by_key(|(_, mode)| mode.refresh_millihertz)
    else {
        return Some((preferred, ModeFit::Unavailable));
    };
    let Some(refresh) = wanted.refresh_millihertz else {
        return Some((fastest, ModeFit::Exact));
    };
    let (nearest, distance) = same_size
        .iter()
        .map(|(index, mode)| (*index, mode.refresh_millihertz.abs_diff(refresh)))
        .min_by_key(|(_, distance)| *distance)?;
    let fit = if distance <= 500 {
        ModeFit::Exact
    } else {
        ModeFit::NearestRefresh
    };
    Some((nearest, fit))
}

/// Returns whether an output's refresh rate should follow what is shown.
///
/// The `vrr` setting decides, when the output `is_supported`, with `top` the
/// window on top of it.
pub(crate) const fn wants_vrr(vrr: Vrr, is_supported: bool, top: TopWindow) -> bool {
    is_supported
        && match vrr {
            Vrr::Off => false,
            Vrr::On => true,
            Vrr::Fullscreen => matches!(top, TopWindow::Fullscreen),
        }
}

/// Returns the virtual terminal `keysym` switches to (Ctrl+Alt+F1 gives
/// `XF86Switch_VT_1`), if it is one of those keys.
pub(crate) fn virtual_terminal(keysym: Keysym) -> Option<i32> {
    let first = Keysym::XF86_Switch_VT_1.raw();
    let last = Keysym::XF86_Switch_VT_12.raw();
    let raw = keysym.raw();
    (first..=last)
        .contains(&raw)
        .then(|| i32::try_from(raw - first + 1).ok())
        .flatten()
}

impl FrameState {
    /// Asks for a frame; returns whether the output just became due, so a
    /// draw must be arranged. While a frame is on its way, the next waits
    /// for it. After one that changed nothing, it is drawn at once a few
    /// times ([`MOST_LOOKS`]).
    pub(crate) const fn request(&mut self) -> bool {
        match self {
            Self::Idle => {
                *self = Self::Due;
                true
            }
            Self::Throttled { looks, .. } if *looks < MOST_LOOKS => {
                *self = Self::LookingAgain { looks: *looks + 1 };
                true
            }
            Self::Due | Self::LookingAgain { .. } => false,
            Self::Queued { is_again_due } | Self::Throttled { is_again_due, .. } => {
                *is_again_due = true;
                false
            }
        }
    }

    /// Returns whether a frame should be drawn now.
    pub(crate) const fn is_due(self) -> bool {
        matches!(self, Self::Due | Self::LookingAgain { .. })
    }

    /// Notes that a frame was drawn: `is_queued` if it went to the output.
    ///
    /// Otherwise it changed nothing and vaht waits a refresh interval.
    pub(crate) const fn drawn(&mut self, is_queued: bool) {
        *self = if is_queued {
            Self::Queued {
                is_again_due: false,
            }
        } else {
            Self::Throttled {
                is_again_due: false,
                looks: match self {
                    Self::LookingAgain { looks } => *looks,
                    Self::Idle | Self::Due | Self::Queued { .. } | Self::Throttled { .. } => 0,
                },
            }
        };
    }

    /// Notes that the wait after a frame that changed nothing is over; returns
    /// whether a frame is due.
    pub(crate) const fn wait_over(&mut self) -> bool {
        match self {
            Self::Throttled { is_again_due, .. } => {
                let is_due = *is_again_due;
                *self = if is_due { Self::Due } else { Self::Idle };
                is_due
            }
            // The next frame that changes nothing starts a wait of its own.
            Self::LookingAgain { .. } => {
                *self = Self::Due;
                true
            }
            Self::Due => true,
            Self::Idle | Self::Queued { .. } => false,
        }
    }

    /// Returns whether vaht waits, having looked again and found nothing.
    pub(crate) const fn has_looked_again(self) -> bool {
        matches!(self, Self::Throttled { looks: 1.., .. })
    }

    /// Notes that the frame on its way was shown (a vertical blank).
    ///
    /// Returns whether a frame is due.
    ///
    /// The one shown may be forgotten already ([`Self::reset`]): it then says
    /// nothing of a frame asked for since.
    pub(crate) const fn finished(&mut self) -> bool {
        if let Self::Queued { is_again_due } = *self {
            *self = if is_again_due { Self::Due } else { Self::Idle };
        }
        self.is_due()
    }

    /// Forgets any frame due or on its way: the output is turned off or on, or
    /// the session was paused, and what follows is drawn anew.
    pub(crate) const fn reset(&mut self) {
        *self = Self::Idle;
    }
}

impl GpuQuirks {
    /// The quirks of the driver called `name`, described by
    /// `description`, as the kernel gives them.
    pub(crate) fn for_driver(name: &str, description: &str) -> Self {
        let is_nvidia = [name, description]
            .iter()
            .any(|text| text.to_ascii_lowercase().contains("nvidia"));
        Self {
            allows_overlay_planes: !is_nvidia,
            restores_state_at_exit: !is_nvidia,
            clears_plane_before_turning_off: is_nvidia,
        }
    }
}

#[cfg(test)]
mod tests {
    use rstest::rstest;

    use super::*;

    #[test]
    fn an_output_is_asked_again_only_for_something_else() {
        let (first, second) = (OutputKey::new(1), OutputKey::new(2));
        let usual = DisplayWants {
            vrr: Vrr::Fullscreen,
            top: TopWindow::Other,
            hdr: None,
        };
        let game = DisplayWants {
            top: TopWindow::Fullscreen,
            ..usual
        };
        let mut requests = DisplayRequests::default();
        assert!(requests.is_news(first, usual));
        assert!(!requests.is_news(first, usual), "each frame asks this");
        assert!(requests.is_news(second, usual), "another output");
        assert!(requests.is_news(first, game));
        assert!(requests.is_news(first, usual), "the game was closed");
        requests.forget(first);
        assert!(requests.is_news(first, usual), "it was unplugged");
    }

    /// An output's modes: 1920×1080 at 60 (preferred), 144 and 59.94 Hz,
    /// and 1280×720 at 60 Hz.
    const MODES: [ConnectorMode; 4] = [
        mode(1920, 1080, 60_000, true),
        mode(1920, 1080, 144_000, false),
        mode(1920, 1080, 59_940, false),
        mode(1280, 720, 60_000, false),
    ];

    /// A mode.
    const fn mode(
        width: i32,
        height: i32,
        refresh_millihertz: i32,
        is_preferred: bool,
    ) -> ConnectorMode {
        ConnectorMode {
            width,
            height,
            refresh_millihertz,
            is_preferred,
        }
    }

    /// A mode asked for.
    const fn wanted(width: i32, height: i32, refresh_millihertz: Option<i32>) -> WantedMode {
        WantedMode {
            width,
            height,
            refresh_millihertz,
        }
    }

    #[rstest]
    #[case::nothing_asked(None, (0, ModeFit::Preferred))]
    #[case::size_alone_takes_the_fastest(Some(wanted(1920, 1080, None)), (1, ModeFit::Exact))]
    #[case::size_and_rate(Some(wanted(1920, 1080, Some(144_000))), (1, ModeFit::Exact))]
    #[case::a_rate_written_roughly(Some(wanted(1920, 1080, Some(59_900))), (2, ModeFit::Exact))]
    #[case::a_rate_it_lacks(Some(wanted(1920, 1080, Some(120_000))), (1, ModeFit::NearestRefresh))]
    #[case::a_size_it_lacks(Some(wanted(2560, 1440, None)), (0, ModeFit::Unavailable))]
    #[case::a_smaller_size(Some(wanted(1280, 720, Some(60_000))), (3, ModeFit::Exact))]
    fn the_mode_asked_for_is_found(
        #[case] asked: Option<WantedMode>,
        #[case] expected: (usize, ModeFit),
    ) {
        assert_eq!(choose_mode(&MODES, asked), Some(expected));
    }

    #[test]
    fn a_change_asked_for_after_a_frame_was_drawn_is_due_once_it_is_shown() {
        let mut frames = FrameState::Due;
        frames.drawn(true);
        assert!(!frames.request());
        assert!(frames.finished());
        assert!(frames.is_due());
    }

    #[test]
    fn a_change_asked_for_after_an_unchanged_frame_is_due_once_the_wait_is_over() {
        let mut frames = FrameState::Due;
        frames.drawn(false);
        for _ in 0..MOST_LOOKS {
            assert!(frames.request(), "it is looked at again");
            frames.drawn(false);
        }
        assert!(!frames.request());
        assert!(frames.wait_over());
        assert!(frames.is_due());
    }

    #[test]
    fn a_picture_that_follows_an_empty_commit_shows_at_the_next_refresh() {
        let mut frames = FrameState::Due;
        frames.drawn(false);
        assert!(frames.request(), "drawn at once, not after the wait");
        frames.drawn(true);
        assert!(!frames.wait_over(), "the wait has no say any more");
        assert_eq!(
            frames,
            FrameState::Queued {
                is_again_due: false
            }
        );
    }

    #[test]
    fn a_picture_is_drawn_at_once_though_an_empty_commit_was_looked_at_twice() {
        let mut frames = FrameState::Queued { is_again_due: true };
        assert!(frames.finished());
        frames.drawn(false);
        assert!(frames.request(), "the empty commit came as vaht drew");
        frames.drawn(false);
        assert!(frames.request(), "the picture");
    }

    #[test]
    fn a_wait_that_ends_during_the_second_look_lets_it_go_on() {
        let mut frames = FrameState::Due;
        frames.drawn(false);
        let _ = frames.request();
        assert!(frames.wait_over());
        frames.drawn(false);
        assert!(
            !frames.has_looked_again(),
            "it starts a wait, with a second look of its own"
        );
    }

    #[test]
    fn a_connector_without_modes_has_no_mode_to_choose() {
        assert_eq!(choose_mode(&[], None), None);
        let without_preference = [mode(800, 600, 60_000, false)];
        assert_eq!(
            choose_mode(&without_preference, None),
            Some((0, ModeFit::Preferred))
        );
    }

    #[test]
    fn a_frame_asked_for_while_one_is_on_its_way_follows_it() {
        let mut state = FrameState::default();
        assert!(state.request(), "an idle output becomes due");
        assert!(!state.request(), "asking again changes nothing");
        assert!(state.is_due());
        state.drawn(true);
        assert!(!state.request(), "waits for the frame on its way");
        assert!(state.finished(), "and is due again once it is shown");
        state.drawn(true);
        assert!(!state.finished(), "with nothing asked, it rests");
        assert_eq!(state, FrameState::Idle);
    }

    #[test]
    fn a_forgotten_frame_shown_late_leaves_the_one_asked_for_since_due() {
        let mut state = FrameState::default();
        state.request();
        state.drawn(true);
        state.reset();
        assert!(state.request(), "the output is on again");
        assert!(state.finished(), "the frame from before was shown");
        assert!(state.is_due());
    }

    #[test]
    fn a_frame_that_changed_nothing_waits_a_refresh_before_the_next() {
        let mut state = FrameState::default();
        let _ = state.request();
        state.drawn(false);
        assert!(!state.wait_over(), "nothing was asked for");
        let _ = state.request();
        state.drawn(false);
        for _ in 0..MOST_LOOKS {
            assert!(state.request(), "drawn at once a few times");
            state.drawn(false);
            assert!(state.has_looked_again());
        }
        assert!(!state.request(), "and not again");
        assert!(state.wait_over(), "but after the wait");
        state.reset();
        assert!(state.request(), "after a pause it starts over");
    }

    #[rstest]
    #[case::nvidias_name("nvidia-drm", "NVIDIA DRM driver", false)]
    #[case::amd("amdgpu", "AMD GPU", true)]
    #[case::intel("i915", "Intel Graphics", true)]
    fn overlay_planes_are_used_except_on_nvidia(
        #[case] name: &str,
        #[case] description: &str,
        #[case] expected: bool,
    ) {
        assert_eq!(
            GpuQuirks::for_driver(name, description).allows_overlay_planes,
            expected
        );
    }

    #[test]
    fn a_change_reported_while_a_rescan_runs_asks_for_one_more_once_and_only_one() {
        let mut rescan = Rescan::default();
        assert!(rescan.ask(), "none ran: start one");
        assert!(!rescan.ask(), "one runs: it is asked to run again");
        assert!(!rescan.ask(), "however many changes came");
        assert!(rescan.finish(), "the one more starts");
        assert!(!rescan.finish(), "and when it is done there is no more");
        assert_eq!(rescan, Rescan::Idle);
        assert!(!rescan.finish(), "nothing to finish is nothing to start");
        assert!(rescan.ask(), "and the next change starts one at once");
    }

    #[rstest]
    #[case::nvidias_name("nvidia-drm", "NVIDIA DRM driver", true)]
    #[case::amd("amdgpu", "AMD GPU", false)]
    #[case::intel("i915", "Intel Graphics", false)]
    fn turning_off_and_exiting_differ_on_nvidia_alone(
        #[case] name: &str,
        #[case] description: &str,
        #[case] is_nvidia: bool,
    ) {
        let quirks = GpuQuirks::for_driver(name, description);
        assert_eq!(quirks.restores_state_at_exit, !is_nvidia);
        assert_eq!(quirks.clears_plane_before_turning_off, is_nvidia);
    }

    #[rstest]
    #[case::off(Vrr::Off, true, TopWindow::Fullscreen, false)]
    #[case::on(Vrr::On, true, TopWindow::Other, true)]
    #[case::fullscreen_with_one(Vrr::Fullscreen, true, TopWindow::Fullscreen, true)]
    #[case::fullscreen_without(Vrr::Fullscreen, true, TopWindow::Other, false)]
    #[case::unsupported(Vrr::On, false, TopWindow::Fullscreen, false)]
    fn vrr_follows_the_setting(
        #[case] vrr: Vrr,
        #[case] is_supported: bool,
        #[case] top: TopWindow,
        #[case] expected: bool,
    ) {
        assert_eq!(wants_vrr(vrr, is_supported, top), expected);
    }

    #[test]
    fn the_terminal_switch_keys_name_their_terminal() {
        assert_eq!(virtual_terminal(Keysym::XF86_Switch_VT_1), Some(1));
        assert_eq!(virtual_terminal(Keysym::XF86_Switch_VT_12), Some(12));
        assert_eq!(virtual_terminal(Keysym::F1), None);
    }
}
