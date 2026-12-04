//! What the control thread and the render thread say to each other.
//!
//! Every type here is owned, `Send`, and has no part of the renderer or of
//! a client's state in it.

use std::time::Duration;

use smithay::backend::renderer::element::RenderElementStates;
use smithay::utils::{Physical, Size, Transform};

use crate::capture::{CaptureError, CaptureShape, CapturedImage};
use crate::presentation::{FrameShown, PresentationTicket};
use crate::scene::Picture;

/// Which output a message is about. Handed out by the control thread and
/// never used again.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub(crate) struct OutputKey(u32);

impl OutputKey {
    /// Creates the key numbered `number`.
    pub(crate) const fn new(number: u32) -> Self {
        Self(number)
    }
}

/// Which frame a message is about.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct FrameId(u64);

impl FrameId {
    /// Creates the frame numbered `number`.
    pub(crate) const fn new(number: u64) -> Self {
        Self(number)
    }
}

/// How an output is laid out for a frame.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct OutputView {
    /// Its size, in pixels.
    pub(crate) size: Size<i32, Physical>,
    /// How much larger than logical sizes it is drawn.
    pub(crate) scale: f64,
    /// How it is turned.
    pub(crate) transform: Transform,
}

/// What one output is to draw in a frame.
#[derive(Debug)]
pub(crate) struct FrameInput {
    /// The output.
    pub(crate) key: OutputKey,
    /// How it is laid out.
    pub(crate) view: OutputView,
    /// What it shows.
    pub(crate) picture: Picture,
}

/// A capture to draw.
#[derive(Debug)]
pub(crate) struct CaptureRequest {
    /// Which capture, in the answer.
    pub(crate) ticket: u64,
    /// What it shows.
    pub(crate) picture: Picture,
    /// How its image is laid out.
    pub(crate) shape: CaptureShape,
}

/// What the control thread asks of the render thread.
#[derive(Debug)]
pub(crate) enum RenderRequest {
    /// What shows changed: a frame is wanted.
    SceneChanged,
    /// The pictures asked for by [`RenderEvent::SnapshotWanted`].
    Frame {
        /// The frame they are for.
        frame: FrameId,
        /// One for each output asked for.
        outputs: Vec<FrameInput>,
    },
    /// An output exists, `size` pixels, refreshing at `refresh` millihertz.
    AddOutput {
        /// Its key.
        key: OutputKey,
        /// Its size.
        size: Size<i32, Physical>,
        /// Its refresh rate.
        refresh: i32,
    },
    /// An output is gone.
    RemoveOutput(OutputKey),
    /// An output has another size, and refresh rate.
    Resize {
        /// Its key.
        key: OutputKey,
        /// Its size.
        size: Size<i32, Physical>,
        /// Its refresh rate.
        refresh: i32,
    },
    /// An output is on, or off: only those on are drawn.
    SetEnabled {
        /// Its key.
        key: OutputKey,
        /// Whether it is on.
        is_enabled: bool,
    },
    /// An output's monitor is awake, or asleep: only those awake are drawn.
    SetPower {
        /// Its key.
        key: OutputKey,
        /// Whether it is awake.
        is_on: bool,
    },
    /// Free what is kept for buffers that no longer exist.
    ReleaseUnusedTextures,
    /// Draw a capture.
    Capture(Box<CaptureRequest>),
    /// Stall for `Duration`, as a driver lock would (debug hooks only).
    Stall(Duration),
    /// Stop.
    Shutdown,
}

/// What an output drew.
#[derive(Debug)]
pub(crate) struct DrawnOutput {
    /// The output.
    pub(crate) key: OutputKey,
    /// How each element of its frame was drawn.
    pub(crate) states: RenderElementStates,
    /// What the clients' presentation feedback waits under.
    pub(crate) ticket: PresentationTicket,
    /// When it showed, if it showed as soon as it was drawn.
    pub(crate) shown: FrameShown,
}

/// How drawing a frame went.
#[derive(Debug)]
pub(crate) struct FrameDone {
    /// The outputs drawn, in the order asked.
    pub(crate) outputs: Vec<DrawnOutput>,
    /// The first failure, if one output could not be drawn.
    pub(crate) failure: Option<String>,
}

/// What the render thread tells the control thread.
#[derive(Debug)]
pub(crate) enum RenderEvent {
    /// The outputs in `outputs` are due: the pictures of `frame` are wanted.
    SnapshotWanted {
        /// The frame.
        frame: FrameId,
        /// The outputs due.
        outputs: Vec<OutputKey>,
    },
    /// A frame was drawn.
    FrameDrawn(Box<FrameDone>),
    /// A capture is done.
    CaptureDone {
        /// Which capture.
        ticket: u64,
        /// Its image, or why not.
        result: Result<CapturedImage, CaptureError>,
    },
    /// The thread stopped.
    Stopped,
}
