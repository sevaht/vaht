//! What the control thread may read of an output without asking the render
//! thread.
//!
//! Facts kept with the output's [`Output`](smithay::output::Output) when the
//! render thread makes it.

use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};

use super::scanout::Scanout;
use crate::render::OutputKey;

/// An output's facts. The render thread writes them; the control thread
/// only reads.
#[derive(Debug)]
pub(crate) struct DrmOutputFacts {
    /// What the render thread knows the output by.
    key: OutputKey,
    /// How many values each of its gamma ramps has, if it has any: a fact
    /// of the CRTC, read once.
    gamma_size: Option<u32>,
    /// How the last frame that changed anything reached the output.
    scanout: Mutex<Scanout>,
    /// Whether its last frame was sent to the output and has not been
    /// shown yet.
    has_frame_on_its_way: AtomicBool,
}

impl DrmOutputFacts {
    /// The facts of an output just set up.
    pub(super) fn new(key: OutputKey, gamma_size: Option<u32>) -> Self {
        Self {
            key,
            gamma_size,
            scanout: Mutex::new(Scanout::default()),
            has_frame_on_its_way: AtomicBool::new(false),
        }
    }

    /// Returns what the render thread knows the output by.
    pub(crate) const fn key(&self) -> OutputKey {
        self.key
    }

    /// Returns how many values each gamma ramp has, if the output has any.
    pub(crate) const fn gamma_size(&self) -> Option<u32> {
        self.gamma_size
    }

    /// Returns how the last frame that changed anything reached the output.
    pub(crate) fn scanout(&self) -> Scanout {
        *self.scanout.lock().expect("no holder of the lock panics")
    }

    /// Returns whether a frame is on its way to the output.
    pub(crate) fn has_frame_on_its_way(&self) -> bool {
        self.has_frame_on_its_way.load(Ordering::Acquire)
    }

    /// Notes how the last changed frame reached the output.
    pub(super) fn set_scanout(&self, scanout: Scanout) {
        *self.scanout.lock().expect("no holder of the lock panics") = scanout;
    }

    /// Notes whether a frame is on its way to the output.
    pub(super) fn set_frame_on_its_way(&self, is_on_its_way: bool) {
        self.has_frame_on_its_way
            .store(is_on_its_way, Ordering::Release);
    }
}
