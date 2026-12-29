//! The results of a benchmark, as they are kept in a file.

use std::path::Path;

use anyhow::Context as _;
use serde::{Deserialize, Serialize};

use crate::client::{BufferKind, ShownOutput};
use crate::compositor::Compositor;
use crate::frames::FrameSummary;
use crate::load::Load;
use crate::usage::{ActivityRate, Memory};

/// All that was measured, and on what.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub(crate) struct Results {
    /// When it began.
    pub(crate) began: String,
    /// Where the compositors ran.
    pub(crate) stage: String,
    /// What of the numbers cannot be compared, taken there.
    pub(crate) caveat: Option<String>,
    /// The kernel's version.
    pub(crate) kernel: String,
    /// How the processors' speed is chosen, if the system says.
    pub(crate) processor_governor: Option<String>,
    /// How long each was measured under each load.
    pub(crate) seconds: u64,
    /// The compositors and their versions, in the order compared.
    pub(crate) versions: Vec<CompositorVersion>,
    /// Every compositor's every round.
    pub(crate) runs: Vec<Run>,
}

/// A compositor and its version.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct CompositorVersion {
    /// The compositor.
    pub(crate) compositor: Compositor,
    /// What it says its version is.
    pub(crate) version: String,
}

/// A compositor measured once, from its start to its end.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub(crate) struct Run {
    /// The compositor.
    pub(crate) compositor: Compositor,
    /// Which round it was, from 1.
    pub(crate) round: u32,
    /// The time from its start until a client's window showed.
    pub(crate) first_window_milliseconds: Option<f64>,
    /// The outputs it showed.
    pub(crate) outputs: Vec<ShownOutput>,
    /// Where the windows' buffers were.
    pub(crate) buffers: Option<BufferKind>,
    /// What was measured, in order.
    pub(crate) measurements: Vec<Measurement>,
    /// Why it stopped early, if it did.
    pub(crate) failure: Option<String>,
}

/// What a compositor used and did under one load.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub(crate) struct Measurement {
    /// The load.
    pub(crate) load: Load,
    /// The processor time and wakeups.
    pub(crate) activity: ActivityRate,
    /// The memory in use at the end.
    pub(crate) memory: Memory,
    /// How the windows' frames showed, if they changed.
    pub(crate) frames: Option<FrameSummary>,
}

impl Run {
    /// Returns one in which nothing was measured yet.
    pub(crate) const fn new(compositor: Compositor, round: u32) -> Self {
        Self {
            compositor,
            round,
            first_window_milliseconds: None,
            outputs: Vec::new(),
            buffers: None,
            measurements: Vec::new(),
            failure: None,
        }
    }
}

impl Results {
    /// Reads those in `file`.
    ///
    /// # Errors
    ///
    /// Returns an error if it has none.
    pub(crate) fn read(file: &Path) -> anyhow::Result<Self> {
        let text = std::fs::read_to_string(file)
            .with_context(|| format!("could not read {}", file.display()))?;
        serde_json::from_str(&text)
            .with_context(|| format!("{} has no results of a benchmark", file.display()))
    }

    /// Writes them to `file`.
    ///
    /// # Errors
    ///
    /// Returns an error if it cannot be written.
    pub(crate) fn write(&self, file: &Path) -> anyhow::Result<()> {
        let text = serde_json::to_string_pretty(self)?;
        std::fs::write(file, text).with_context(|| format!("could not write {}", file.display()))
    }
}
