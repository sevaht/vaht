//! The outputs as they were, to go back to when what was tried is not kept.

use super::{OutputChanges, OutputControl, Outputs};
use crate::config::{LiveOutput, OutputEntry, OutputSettings};

/// How the outputs were set up at one moment.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct OutputsSnapshot {
    /// The profile that was applied, if one was.
    profile: Option<String>,
    /// Whether the outputs were arranged otherwise than that profile says.
    is_rearranged: bool,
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
            is_rearranged: self.is_rearranged,
            chosen_primary: self.chosen_primary.clone(),
            entries: self
                .live(settings)
                .iter()
                .map(LiveOutput::to_entry)
                .collect(),
        }
    }

    /// Sets the outputs up as they were in `snapshot`.
    ///
    /// Its profile, if they were as it says and it can still be applied, else
    /// each output as it was.
    pub(crate) fn restore(
        &mut self,
        snapshot: OutputsSnapshot,
        settings: &OutputSettings,
        backend: &mut impl OutputControl,
    ) -> OutputChanges {
        let OutputsSnapshot {
            profile,
            is_rearranged,
            chosen_primary,
            entries,
        } = snapshot;
        self.chosen_primary = chosen_primary;
        if !is_rearranged
            && let Some(name) = &profile
            && let Ok(changes) = self.apply_profile(name, settings, backend)
        {
            return changes;
        }
        let is_new = profile != self.profile;
        let mut changes = self.arrange_exactly(&settings.exactly(entries), backend);
        if is_rearranged {
            self.profile = profile;
            self.is_rearranged = true;
            changes.applied_profile = self.profile.clone().filter(|_| is_new);
        }
        changes
    }

    /// Sets the outputs up exactly as `entries` say, their primary one
    /// winning over one chosen before. The profile in use stays in use, for
    /// the arrangement to be saved into it or gone back from.
    pub(crate) fn arrange_afresh(
        &mut self,
        entries: Vec<OutputEntry>,
        settings: &OutputSettings,
        backend: &mut impl OutputControl,
    ) -> OutputChanges {
        self.chosen_primary = None;
        let profile = self.profile.clone();
        let changes = self.arrange_exactly(&settings.exactly(entries), backend);
        self.is_rearranged = profile.is_some();
        self.profile = profile;
        changes
    }

    /// Counts the profile `name` as the one applied, without setting anything
    /// up.
    ///
    /// The outputs are what it says, or are about to be saved as it.
    pub(crate) fn name_profile(&mut self, name: &str) {
        self.profile = Some(name.to_owned());
        self.is_rearranged = false;
    }
}
