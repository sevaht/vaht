//! The outputs as they were, to go back to when what was tried is not kept.

use super::{OutputChanges, OutputControl, Outputs};
use crate::config::{LiveOutput, OutputEntry, OutputSettings};

/// How the outputs were set up at one moment.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct OutputsSnapshot {
    /// The profile that was applied, if one was.
    profile: Option<String>,
    /// The primary output the person had chosen, if they had.
    chosen_primary: Option<String>,
    /// Each connected output as it was.
    entries: Vec<OutputEntry>,
}

impl Outputs {
    /// Returns how the outputs are set up now, under `settings`.
    pub(crate) fn snapshot(&self, settings: &OutputSettings) -> OutputsSnapshot {
        OutputsSnapshot {
            profile: self.profile.clone(),
            chosen_primary: self.chosen_primary.clone(),
            entries: self
                .live(settings)
                .iter()
                .map(LiveOutput::to_entry)
                .collect(),
        }
    }

    /// Sets the outputs up as they were in `snapshot`: its profile if that
    /// can still be applied, else each output as it was.
    pub(crate) fn restore(
        &mut self,
        snapshot: OutputsSnapshot,
        settings: &OutputSettings,
        backend: &mut impl OutputControl,
    ) -> OutputChanges {
        let OutputsSnapshot {
            profile,
            chosen_primary,
            entries,
        } = snapshot;
        self.chosen_primary = chosen_primary;
        if let Some(name) = profile
            && let Ok(changes) = self.apply_profile(&name, settings, backend)
        {
            return changes;
        }
        self.arrange_exactly(&settings.exactly(entries), backend)
    }

    /// Sets the outputs up exactly as `entries` say, their primary one
    /// winning over one chosen before.
    pub(crate) fn arrange_afresh(
        &mut self,
        entries: Vec<OutputEntry>,
        settings: &OutputSettings,
        backend: &mut impl OutputControl,
    ) -> OutputChanges {
        self.chosen_primary = None;
        self.arrange_exactly(&settings.exactly(entries), backend)
    }

    /// Counts the profile `name` as the one applied, without setting anything
    /// up: the outputs are what it says, or are about to be saved as it.
    pub(crate) fn name_profile(&mut self, name: &str) {
        self.profile = Some(name.to_owned());
    }
}
