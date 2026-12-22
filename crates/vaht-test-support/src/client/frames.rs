//! Frame callbacks and presentation: waiting for frames, and redrawing at a
//! pace.

use std::time::{Duration, Instant};

use smithay_client_toolkit::compositor::FrameCallbackData;
use smithay_client_toolkit::reexports::protocols::wp::commit_timing::v1::client::{
    wp_commit_timer_v1::WpCommitTimerV1,
};
use smithay_client_toolkit::reexports::protocols::wp::fifo::v1::client::wp_fifo_v1::WpFifoV1;
use smithay_client_toolkit::shell::WaylandSurface as _;

use super::state::{FeedbackEvents, NoEvents};
use super::{Presentation, TestClient, WINDOW_SIZE};

impl TestClient {
    /// Waits until vaht tells window `index` it may draw (a frame callback).
    ///
    /// Its first frame, which loads fonts and the cursor theme, is slow, and a
    /// count of frames started before it would count it.
    ///
    /// # Panics
    ///
    /// Panics if no callback comes in time, there is no such window, or the
    /// connection to vaht fails.
    pub fn wait_for_frame_callback(&mut self, index: usize) {
        let handle = self.queue.handle();
        let surface = self.state.windows[index].wl_surface().clone();
        let asked = self.state.frame_callbacks + 1;
        surface.frame(&handle, FrameCallbackData(surface.clone()));
        surface.commit();
        assert!(
            self.dispatch_for(crate::wait::PATIENCE, |state| state.frame_callbacks
                >= asked),
            "vaht never told the window it may draw"
        );
    }

    /// Asks vaht for a frame callback on window `index` again each time one comes, for `duration`.
    ///
    /// A game drawing as fast as it is told it may does the same. Returns how
    /// many came.
    ///
    /// # Panics
    ///
    /// Panics if there is no such window, or the connection to vaht fails.
    pub fn count_frame_callbacks(&mut self, index: usize, duration: Duration) -> usize {
        let handle = self.queue.handle();
        let surface = self.state.windows[index].wl_surface().clone();
        // A callback asked for before, and sent already, is not this count's.
        self.roundtrip();
        let start = self.state.frame_callbacks;
        let deadline = Instant::now() + duration;
        loop {
            let asked = self.state.frame_callbacks + 1;
            surface.frame(&handle, FrameCallbackData(surface.clone()));
            surface.commit();
            let left = deadline.saturating_duration_since(Instant::now());
            if left.is_zero() || !self.dispatch_for(left, |state| state.frame_callbacks >= asked) {
                return self.state.frame_callbacks - start;
            }
        }
    }

    /// Redraws window `index` once for each of `colors`, as fast as it can.
    ///
    /// Each frame waits for the last to show (fifo, as Vulkan's FIFO present
    /// mode does). Returns how vaht reported the last frame.
    ///
    /// # Panics
    ///
    /// Panics if there is no such window, or the connection to vaht fails.
    pub fn redraw_paced(&mut self, index: usize, colors: &[[u8; 3]]) -> Presentation {
        let handle = self.queue.handle();
        let surface = self.state.windows[index].wl_surface().clone();
        let (fifo, _) = self.pacing_of(index);
        self.state.presentation = None;
        for (number, color) in colors.iter().enumerate() {
            fifo.wait_barrier();
            fifo.set_barrier();
            if number + 1 == colors.len() {
                let _feedback = self
                    .presentation
                    .feedback(&surface, &handle, FeedbackEvents);
            }
            self.state.fill(&surface, &handle, WINDOW_SIZE, *color);
        }
        self.wait_for_presentation()
    }

    /// Redraws window `index` all `color`, to show no sooner than `at`.
    ///
    /// `at` is by the monotonic clock (commit timing); it returns how vaht
    /// reported the frame.
    ///
    /// # Panics
    ///
    /// Panics if there is no such window, or the connection to vaht fails.
    pub fn redraw_at(&mut self, index: usize, color: [u8; 3], at: Duration) -> Presentation {
        let handle = self.queue.handle();
        let surface = self.state.windows[index].wl_surface().clone();
        let (_, timer) = self.pacing_of(index);
        let seconds = at.as_secs();
        timer.set_timestamp(
            u32::try_from(seconds >> 32).expect("a 64-bit time's high half"),
            u32::try_from(seconds & u64::from(u32::MAX)).expect("a 64-bit time's low half"),
            at.subsec_nanos(),
        );
        self.state.presentation = None;
        let _feedback = self
            .presentation
            .feedback(&surface, &handle, FeedbackEvents);
        self.state.fill(&surface, &handle, WINDOW_SIZE, color);
        self.wait_for_presentation()
    }

    /// Waits for vaht to report the frame asked about, and returns how.
    pub(super) fn wait_for_presentation(&mut self) -> Presentation {
        let is_reported =
            self.dispatch_for(crate::wait::PATIENCE, |state| state.presentation.is_some());
        assert!(is_reported, "vaht never reported the frame");
        self.state.presentation.expect("vaht reported the frame")
    }

    /// Returns window `index`'s fifo and commit timer, made the first time
    /// (a surface may have one of each).
    pub(super) fn pacing_of(&mut self, index: usize) -> (WpFifoV1, WpCommitTimerV1) {
        if let Some((_, fifo, timer)) = self.pacing.iter().find(|(known, ..)| *known == index) {
            return (fifo.clone(), timer.clone());
        }
        let handle = self.queue.handle();
        let surface = self.state.windows[index].wl_surface().clone();
        let fifo = self.fifo_manager.get_fifo(&surface, &handle, NoEvents);
        let timer = self.commit_timing.get_timer(&surface, &handle, NoEvents);
        self.pacing.push((index, fifo.clone(), timer.clone()));
        (fifo, timer)
    }

    /// Redraws window `index` (in opening order) all `color`, and returns
    /// how vaht reported the frame that showed it (`wp_presentation`).
    ///
    /// # Panics
    ///
    /// Panics if there is no such window, or the connection to vaht fails.
    pub fn redraw_reported(&mut self, index: usize, color: [u8; 3]) -> Presentation {
        let handle = self.queue.handle();
        let surface = self.state.windows[index].wl_surface().clone();
        self.state.presentation = None;
        let _feedback = self
            .presentation
            .feedback(&surface, &handle, FeedbackEvents);
        self.state.fill(&surface, &handle, WINDOW_SIZE, color);
        self.wait_for_presentation()
    }
}
