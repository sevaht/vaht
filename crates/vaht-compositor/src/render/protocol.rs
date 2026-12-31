//! What the control thread and the render thread say to each other.
//!
//! Every type here is owned, `Send`, and has no part of the renderer or of
//! a client's state in it.

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::mpsc;
use std::time::Duration;

use smithay::backend::allocator::dmabuf::Dmabuf;
use smithay::backend::drm::{DrmDeviceFd, DrmNode};
use smithay::output::Mode;
use smithay::reexports::drm::control::connector;
use smithay::wayland::drm_lease::DrmLeaseBuilder;
use smithay_drm_extras::drm_scanner::DrmScanResult;

use smithay::backend::renderer::element::RenderElementStates;
use smithay::utils::{Physical, Size, Transform};

use super::ChangedOutputs;
use crate::backend::OutputEvent;
use crate::backend::drm::{DisplayWants, Headset, RenderCapabilities};
use crate::capture::{CaptureError, CaptureShape, CapturedImage};
use crate::config::WantedMode;
use crate::gamma::GammaRamps;
use crate::presentation::{FrameShown, PresentationTicket};
use crate::scene::{Picture, SurfaceDmabufFeedback};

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

/// Which capture or dmabuf import an answer from the render thread is for.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) struct RenderTicket(u64);

impl RenderTicket {
    /// Returns the ticket `self` is, and sets `self` to the one after it: the
    /// first ticket issued is `RenderTicket::default()`.
    pub(crate) const fn next(&mut self) -> Self {
        let issued = *self;
        self.0 += 1;
        issued
    }
}

/// A capture to draw.
#[derive(Debug)]
pub(crate) struct CaptureRequest {
    /// Which capture, in the answer.
    pub(crate) ticket: RenderTicket,
    /// What it shows.
    pub(crate) picture: Picture,
    /// How its image is laid out.
    pub(crate) shape: CaptureShape,
}

/// What the control thread asks of the render thread.
#[derive(Debug)]
pub(crate) enum RenderRequest {
    /// What shows on these outputs changed: a frame of each is wanted.
    SceneChanged(ChangedOutputs),
    /// The pictures asked for by [`RenderEvent::SnapshotWanted`].
    Frame {
        /// The frame they are for.
        frame: FrameId,
        /// One for each output asked for.
        outputs: Vec<FrameInput>,
    },
    /// An output exists, `size` pixels, refreshing at `refresh` millihertz.
    AddOutput {
        /// Which output it is, for the requests that follow.
        key: OutputKey,
        /// Its size in pixels.
        size: Size<i32, Physical>,
        /// Its refresh rate.
        refresh: i32,
    },
    /// An output is gone.
    RemoveOutput(OutputKey),
    /// An output has another size, and refresh rate.
    Resize {
        /// Which output it is.
        key: OutputKey,
        /// Its new size in pixels.
        size: Size<i32, Physical>,
        /// Its refresh rate.
        refresh: i32,
    },
    /// An output is on, or off: only those on are drawn.
    SetEnabled {
        /// Which output it is.
        key: OutputKey,
        /// Whether it is on.
        is_enabled: bool,
    },
    /// An output is awake, or asleep: only those awake are drawn.
    SetPower {
        /// Which output it is.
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
    /// The seat gave vaht a GPU: its display device, opened by the control
    /// thread, which holds the seat.
    AddGpu {
        /// The GPU.
        node: DrmNode,
        /// Its display device, opened through the seat.
        fd: DrmDeviceFd,
        /// Where its device node is.
        path: PathBuf,
    },
    /// A GPU's connectors may have changed.
    RescanGpu(DrmNode),
    /// What a thread probing a GPU's connectors found.
    Rescanned {
        /// The GPU.
        node: DrmNode,
        /// What the probe found.
        found: Box<Probed>,
    },
    /// The GPU went away.
    RemoveGpu(DrmNode),
    /// Says, once everything asked before it is done, what there is.
    Settle(mpsc::Sender<Settled>),
    /// Another terminal is shown: the devices are let go of.
    Pause,
    /// vaht's terminal is shown again.
    Resume,
    /// Puts an output in the mode nearest `wanted`.
    SetMode {
        /// The output.
        key: OutputKey,
        /// The mode asked for; the preferred one without.
        wanted: Option<WantedMode>,
    },
    /// Changes an output's colors, or back to normal without ramps.
    SetGamma {
        /// The output.
        key: OutputKey,
        /// The colors; normal without.
        ramps: Option<GammaRamps>,
    },
    /// Has an output show its frames as asked from the next one on: with
    /// variable refresh, or in HDR.
    SetDisplayWants {
        /// The output.
        key: OutputKey,
        /// What is asked of it.
        wants: DisplayWants,
    },
    /// Tries a client's GPU buffer.
    ImportDmabuf {
        /// Which one it is.
        ticket: RenderTicket,
        /// The buffer.
        dmabuf: Dmabuf,
    },
    /// Draws a capture into a client's GPU buffer.
    CaptureInto {
        /// Which one it is.
        ticket: RenderTicket,
        /// What HDR asks for; none for SDR.
        request: Box<CaptureRequest>,
        /// The buffer.
        dmabuf: Dmabuf,
    },
    /// Claims what a lease of each of these headsets takes, so a program's
    /// request for one is answered at once.
    PrepareLeases {
        /// The GPU.
        node: DrmNode,
        /// The headsets.
        connectors: Vec<connector::Handle>,
    },
    /// Draws nothing more: vaht is stopping. The sender is told once no
    /// frame is on its way to an output, those sent having been shown.
    StopDrawing(mpsc::Sender<()>),
    /// Gets the devices ready to be let go of for good.
    PrepareToLetGo,
    /// Stop.
    Shutdown,
}

/// What probing a GPU's connectors found.
pub(crate) struct Probed(pub(crate) std::io::Result<DrmScanResult>);

impl std::fmt::Debug for Probed {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("Probed")
    }
}

/// What the render thread has once everything asked of it before has been
/// done.
///
/// That is the outputs found, and what the renderer can do.
#[derive(Debug)]
pub(crate) struct Settled {
    /// The outputs found.
    pub(crate) outputs: Vec<OutputEvent>,
    /// What the primary GPU's renderer can do, if it has one.
    pub(crate) capabilities: Option<RenderCapabilities>,
}

/// What an output drew.
#[derive(Debug)]
pub(crate) struct DrawnOutput {
    /// The output.
    pub(crate) key: OutputKey,
    /// How each element of its frame was drawn.
    pub(crate) states: RenderElementStates,
    /// What the clients' presentation feedback waits under, if the frame was
    /// sent to the output.
    ///
    /// One that changed nothing was not.
    pub(crate) ticket: Option<PresentationTicket>,
    /// When it showed, if it showed as soon as it was drawn.
    pub(crate) shown: Option<FrameShown>,
    /// The buffers that suit the output now, if it is to tell clients.
    pub(crate) dmabuf_feedback: Option<Arc<SurfaceDmabufFeedback>>,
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
        /// Which frame it was.
        frame: FrameId,
        /// The outputs due.
        outputs: Vec<OutputKey>,
    },
    /// A frame was drawn.
    FrameDrawn(Box<FrameDone>),
    /// A capture is done.
    CaptureDone {
        /// Which capture.
        ticket: RenderTicket,
        /// Its image, or why not.
        result: Result<CapturedImage, CaptureError>,
    },
    /// Outputs came, went or changed.
    Outputs(Vec<OutputEvent>),
    /// An output's frame showed, when it was a frame clients wait on.
    FrameShown {
        /// The output.
        key: OutputKey,
        /// When and how it showed, if clients wait on it.
        shown: Option<FrameShown>,
    },
    /// An output went dark, or to another terminal: a frame on its way to it
    /// is never shown.
    FrameForgotten(OutputKey),
    /// An output waited out a refresh after a frame that changed nothing.
    WaitOver(OutputKey),
    /// An output could not be put in the mode it was told it had; it stays
    /// in `mode`.
    ModeRefused {
        /// The output.
        key: OutputKey,
        /// The mode it stays in.
        mode: Mode,
    },
    /// An output went into HDR or out of it.
    HdrChanged(OutputKey),
    /// The answer to a client's GPU buffer.
    DmabufImported {
        /// Which one it is.
        ticket: RenderTicket,
        /// Whether it can be drawn.
        is_imported: bool,
    },
    /// A capture into a client's GPU buffer is drawn.
    CaptureIntoDone {
        /// Which one it is.
        ticket: RenderTicket,
        /// How it went.
        result: Result<(), CaptureError>,
    },
    /// A GPU's headsets, and a lease prepared for each.
    Headsets {
        /// The GPU.
        node: DrmNode,
        /// The headsets plugged in.
        headsets: Vec<Headset>,
    },
    /// What a lease of a headset takes, claimed; none if it could not be.
    LeaseReady {
        /// The GPU.
        node: DrmNode,
        /// The headset's connector.
        connector: connector::Handle,
        /// What a lease takes, if it was claimed.
        builder: Option<DrmLeaseBuilder>,
    },
    /// The thread stopped.
    Stopped,
}

impl RenderEvent {
    /// Returns what the event is, for the log's account of work that held
    /// the control thread up.
    pub(crate) const fn describe(&self) -> &'static str {
        match self {
            Self::SnapshotWanted { .. } => "the render event SnapshotWanted",
            Self::FrameDrawn(..) => "the render event FrameDrawn",
            Self::CaptureDone { .. } => "the render event CaptureDone",
            Self::Outputs(..) => "the render event Outputs",
            Self::FrameShown { .. } => "the render event FrameShown",
            Self::FrameForgotten(..) => "the render event FrameForgotten",
            Self::WaitOver(..) => "the render event WaitOver",
            Self::ModeRefused { .. } => "the render event ModeRefused",
            Self::HdrChanged(..) => "the render event HdrChanged",
            Self::DmabufImported { .. } => "the render event DmabufImported",
            Self::CaptureIntoDone { .. } => "the render event CaptureIntoDone",
            Self::Headsets { .. } => "the render event Headsets",
            Self::LeaseReady { .. } => "the render event LeaseReady",
            Self::Stopped => "the render event Stopped",
        }
    }
}
