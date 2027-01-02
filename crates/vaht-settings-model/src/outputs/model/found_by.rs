//! What the selected profile finds each output by: its display, or its
//! connector.

use std::collections::BTreeSet;

use vaht_ipc::{OutputKey, ProfileDescription};

use super::OutputsWindow;

impl OutputsWindow {
    /// Returns what the selected profile finds the output `connector` by.
    ///
    /// None where there is nothing to choose: no profile is selected or it turns
    /// the output off, or the output is not connected or its display does not
    /// tell it from the others.
    #[must_use]
    pub fn found_by(&self, connector: &str) -> Option<OutputKey> {
        let is_on = self
            .arranged
            .output(connector)
            .is_some_and(|output| output.setup.is_enabled);
        let has_choice = self.selected_profile().is_some()
            && is_on
            && !self.is_missing(connector)
            && self.displays().table_for_new(connector) != connector;
        has_choice.then(|| {
            if self.fields().by_connector.contains(connector) {
                OutputKey::Connector
            } else {
                OutputKey::Display
            }
        })
    }

    /// Has the selected profile find the output `connector` by what `key` says.
    pub fn set_found_by(&mut self, connector: &str, key: OutputKey) {
        if self.found_by(connector).is_none_or(|now| now == key) {
            return;
        }
        let mut fields = self.fields();
        match key {
            OutputKey::Display => {
                fields.by_connector.remove(connector);
            }
            OutputKey::Connector => {
                fields.by_connector.insert(connector.to_owned());
            }
        }
        self.set_fields(fields);
    }

    /// Has what is changed and not saved of the selected profile name its outputs
    /// as `profiles` now do.
    ///
    /// Saving changes what an output is called, which is what the profile finds
    /// it by, and takes the entry of one turned off away.
    pub(super) fn follow_outputs_in_draft(&mut self, profiles: &[ProfileDescription]) {
        let Some(before) = self.selected_profile() else {
            return;
        };
        let Some(now) = profiles.iter().find(|now| now.name == before.name) else {
            return;
        };
        let renamed: Vec<(String, String)> = before
            .layout
            .iter()
            .filter(|output| output.connector.is_some())
            .filter_map(|output| {
                let same = now
                    .layout
                    .iter()
                    .find(|other| other.connector == output.connector)?;
                Some((output.label.clone(), same.label.clone()))
            })
            .collect();
        let connectors_on = |profile: &ProfileDescription| -> BTreeSet<String> {
            let entries = profile.layout.iter();
            entries
                .filter(|output| output.entry.is_some())
                .filter_map(|output| output.connector.clone())
                .collect()
        };
        let (on_before, on_now) = (connectors_on(before), connectors_on(now));
        let Some(draft) = &mut self.draft else {
            return;
        };
        draft
            .by_connector
            .retain(|connector| on_now.contains(connector) || !on_before.contains(connector));
        for name in &mut draft.when_connected {
            if let Some((_, label)) = renamed.iter().find(|(label, _)| label == name) {
                name.clone_from(label);
            }
        }
    }
}
