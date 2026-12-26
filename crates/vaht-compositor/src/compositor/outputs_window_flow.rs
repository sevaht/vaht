//! What the Output settings window asks.
//!
//! That is arrangements and profiles to try, kept or gone back from, and
//! changes to the profiles written.

use std::time::Duration;

use smithay::utils::Point;
use vaht_ipc::{
    InterfaceSettings, Look, OutputArrangement, ProfileDescription, ProfileEdit, ProfileFields,
    ProfileLayout, Wallpapers,
};

use crate::Compositor;
use crate::config::{
    OutputIdentity, ProfileList, SettingOverrides, SmithayTransform, profile_table,
};
use crate::config_state::ConfigState;
use crate::event_source::Timer;
use crate::output_management::HeadRequest;
use crate::outputs::OutputsSnapshot;

/// What goes back unless it is kept in time.
#[derive(Debug)]
pub(crate) struct PendingRevert {
    /// The outputs as they were; none once gone back to.
    snapshot: Option<OutputsSnapshot>,
    /// Goes back when it runs out; dropping it stops that.
    _timer: Timer<Compositor>,
}

impl Compositor {
    /// Applies the profile `name`.
    ///
    /// # Errors
    ///
    /// Returns why not, for a person.
    pub(crate) fn apply_profile(&mut self, name: &str) -> Result<(), String> {
        let changes = self
            .outputs
            .apply_profile(name, &self.config.outputs, &mut self.backend)?;
        self.follow_output_changes(&changes);
        Ok(())
    }

    /// Sets the outputs up as `wanted` says, those it leaves out staying as
    /// they are.
    ///
    /// # Errors
    ///
    /// Returns why not, for a person; nothing changes then.
    pub(crate) fn arrange_outputs(&mut self, wanted: &[OutputArrangement]) -> Result<(), String> {
        let connected: Vec<_> = self.outputs.connected().cloned().collect();
        if let Some(missing) = wanted.iter().find(|arrangement| {
            !connected
                .iter()
                .any(|output| output.name() == arrangement.connector)
        }) {
            return Err(format!("{} is not connected", missing.connector));
        }
        let asked: Vec<_> = connected
            .iter()
            .map(|output| {
                let arrangement = wanted
                    .iter()
                    .find(|arrangement| arrangement.connector == output.name());
                let request = match arrangement {
                    Some(arrangement) => arrangement.is_enabled.then(|| HeadRequest {
                        adaptive_sync: None,
                        mode: arrangement
                            .mode
                            .map(|mode| (mode.width, mode.height, Some(mode.refresh_millihertz))),
                        position: Some(Point::from(<(i32, i32)>::from(arrangement.position))),
                        transform: Some(arrangement.transform.to_smithay()),
                        scale: Some(arrangement.scale),
                    }),
                    None => self
                        .outputs
                        .iter()
                        .any(|on| on == output)
                        .then(HeadRequest::default),
                };
                (output.clone(), request)
            })
            .collect();
        let mut entries = self.output_entries(&asked)?;
        if let Some(primary) = wanted
            .iter()
            .find(|arrangement| arrangement.is_primary && arrangement.is_enabled)
        {
            for (entry, (output, _)) in entries.iter_mut().zip(&asked) {
                entry.primary = output.name() == primary.connector;
            }
        }
        let changes = self
            .outputs
            .arrange_afresh(entries, &self.config.outputs, &mut self.backend);
        self.follow_output_changes(&changes);
        Ok(())
    }

    /// Makes `change` to the outputs, to be gone back from after
    /// `revert_after_seconds` unless kept.
    ///
    /// A change made while an earlier one waits goes back to what was there
    /// before the earlier one: the last arrangement the person kept.
    ///
    /// # Errors
    ///
    /// Returns what `change` does; nothing waits then that did not before.
    pub(crate) fn try_outputs(
        &mut self,
        revert_after_seconds: Option<u32>,
        change: impl FnOnce(&mut Self) -> Result<(), String>,
    ) -> Result<(), String> {
        let before = self
            .pending_revert
            .as_ref()
            .and_then(|pending| pending.snapshot.clone())
            .unwrap_or_else(|| self.outputs.snapshot(&self.config.outputs));
        change(self)?;
        let Some(seconds) = revert_after_seconds else {
            self.keep_outputs();
            return Ok(());
        };
        let timer = Timer::once(
            &self.loop_handle,
            &self.ledger,
            Duration::from_secs(seconds.into()),
            Self::revert_outputs,
        );
        match timer {
            Ok(timer) => {
                self.pending_revert = Some(PendingRevert {
                    snapshot: Some(before),
                    _timer: timer,
                });
                Ok(())
            }
            Err(error) => {
                // It could not be gone back from later, so go back now.
                self.restore_outputs(before);
                Err(format!("the way back could not be timed: {error}"))
            }
        }
    }

    /// Keeps the outputs as they are.
    pub(crate) fn keep_outputs(&mut self) {
        self.pending_revert = None;
    }

    /// Goes back to the outputs as they were, if something waits to be kept.
    pub(crate) fn revert_outputs(&mut self) {
        // The timer stays until replaced: this may be its own call.
        let snapshot = self
            .pending_revert
            .as_mut()
            .and_then(|pending| pending.snapshot.take());
        if let Some(snapshot) = snapshot {
            tracing::info!("the outputs go back to what they were");
            self.restore_outputs(snapshot);
        }
    }

    /// Sets the outputs up as `snapshot` has them.
    fn restore_outputs(&mut self, snapshot: OutputsSnapshot) {
        let changes = self
            .outputs
            .restore(snapshot, &self.config.outputs, &mut self.backend);
        self.follow_output_changes(&changes);
    }

    /// Describes each output profile, in the order written.
    pub(crate) fn profile_descriptions(&self) -> Vec<ProfileDescription> {
        let owned = self.outputs.connected_identities(&self.config.outputs);
        let connected: Vec<OutputIdentity<'_>> = owned
            .iter()
            .map(|identity| identity.as_identity())
            .collect();
        self.config
            .outputs
            .profiles()
            .iter()
            .map(|profile| {
                profile.describe(&connected, self.outputs.profile() == Some(profile.name()))
            })
            .collect()
    }

    /// Writes `edit` into `outputs.toml` and reads the file again, so what is
    /// asked next sees it.
    ///
    /// # Errors
    ///
    /// Returns what is wrong, for a person; nothing is written then.
    pub(crate) fn edit_profiles(&mut self, edit: ProfileEdit) -> Result<(), String> {
        match edit {
            ProfileEdit::Save {
                name,
                fields,
                layout,
            } => self.save_profile_edit(name.trim(), &fields, layout)?,
            ProfileEdit::Rename { from, to } => {
                let to = to.trim();
                self.change_profiles(|profiles| profiles.rename(&from, to))?;
                if self.outputs.profile() == Some(from.as_str()) {
                    self.outputs.name_profile(to);
                }
            }
            ProfileEdit::Delete { name } => {
                self.change_profiles(|profiles| profiles.remove(&name))?;
            }
            ProfileEdit::Move { name, index } => {
                self.change_profiles(|profiles| profiles.move_to(&name, index))?;
            }
        }
        self.reload_configuration();
        Ok(())
    }

    /// Makes `change` to the profiles in `outputs.toml`, and in what is changed
    /// of the file in place, which goes on waiting to be saved.
    ///
    /// # Errors
    ///
    /// Returns what is wrong, for a person; nothing is written then.
    fn change_profiles(
        &mut self,
        change: impl Fn(&mut ProfileList<'_>) -> Result<(), String>,
    ) -> Result<(), String> {
        let ConfigState {
            source, changes, ..
        } = &mut self.config_state;
        let in_place = changes
            .outputs
            .after_file_change(source.directory(), |document| {
                change(&mut ProfileList::of(document)?)
            })?;
        source.edit_profiles(&change)?;
        changes.outputs = in_place;
        Ok(())
    }

    /// Writes the profile `name`: its layout as `layout` says, and
    /// `fields`.
    ///
    /// # Errors
    ///
    /// Returns what is wrong, for a person; nothing is written then.
    fn save_profile_edit(
        &mut self,
        name: &str,
        fields: &ProfileFields,
        layout: ProfileLayout,
    ) -> Result<(), String> {
        match layout {
            ProfileLayout::AsTheOutputsAre => {
                let live = self.live_outputs_for(name)?;
                self.change_profiles(|profiles| {
                    profiles.put(profile_table(name, &live));
                    profiles.set_fields(name, fields)
                })?;
                // What is saved is what shows, so the reload keeps it.
                self.outputs.name_profile(name);
            }
            ProfileLayout::Given(outputs) => self.change_profiles(|profiles| {
                profiles.add_if_absent(name)?;
                profiles.set_layout(name, &outputs)?;
                profiles.set_fields(name, fields)
            })?,
            ProfileLayout::Unchanged => {
                self.change_profiles(|profiles| profiles.set_fields(name, fields))?;
            }
        }
        Ok(())
    }

    /// Returns the wallpapers the settings say, without those of the profile
    /// in use.
    ///
    /// It is the file with the changes made in place.
    pub(crate) fn general_wallpaper(&self) -> Wallpapers {
        if !self.config_state.changes.settings.lays_wallpaper() {
            return self.config.settings.wallpaper.clone();
        }
        self.general_part(&["wallpaper"], "wallpapers")
            .and_then(|mut table| table.remove("wallpaper"))
            .map_or_else(|| Ok(Wallpapers::default()), toml::Value::try_into)
            .unwrap_or_else(|error| {
                tracing::warn!(%error, "the settings' own wallpapers cannot be read");
                Wallpapers::default()
            })
    }

    /// Returns the look the settings say, without that of the profile in use.
    ///
    /// It is the file with the changes made in place.
    pub(crate) fn general_look(&self) -> Look {
        if !self.config_state.changes.settings.lays_look() {
            return self.config.settings.whole_look();
        }
        self.general_part(&Look::KEYS, "look")
            .map_or_else(
                || Ok(Look::default()),
                |table| toml::Value::Table(table).try_into(),
            )
            .unwrap_or_else(|error| {
                tracing::warn!(%error, "the settings' own look cannot be read");
                Look::default()
            })
    }

    /// Returns the interface settings set now: by `settings.toml`, a change
    /// in place, or the profile in use.
    pub(crate) fn current_interface(&self) -> InterfaceSettings {
        self.interface_of(SettingOverrides::apply_to)
    }

    /// Returns the interface settings the settings say, without those of the
    /// profile in use.
    ///
    /// It is the file with the changes made in place.
    pub(crate) fn general_interface(&self) -> InterfaceSettings {
        self.interface_of(SettingOverrides::apply_changes_to)
    }

    /// Returns the interface settings of `settings.toml` once `lay` has laid
    /// the changes over it.
    ///
    /// It is none, said in the log, when the file cannot be read.
    fn interface_of(
        &self,
        lay: impl FnOnce(&SettingOverrides, &mut toml::Table) -> Result<(), String>,
    ) -> InterfaceSettings {
        let Ok(mut table) = self.config_state.source.settings_table() else {
            return InterfaceSettings::default();
        };
        if let Err(message) = lay(&self.config_state.changes.settings, &mut table) {
            tracing::warn!(message, "the interface settings cannot be read");
            return InterfaceSettings::default();
        }
        serde_json::to_value(&table).map_or_else(
            |error| {
                tracing::warn!(%error, "the interface settings cannot be read");
                InterfaceSettings::default()
            },
            |settings| InterfaceSettings::of(&settings),
        )
    }

    /// Returns the settings' own `keys`, beneath what the profile in use lays
    /// over them, as a table.
    ///
    /// None, said in the log as `what`, when the file cannot be read.
    fn general_part(&self, keys: &[&str], what: &str) -> Option<toml::Table> {
        let mut table = self.config_state.source.settings_table().ok()?;
        if let Err(message) = self
            .config_state
            .changes
            .settings
            .apply_changes_to(&mut table)
        {
            tracing::warn!(message, what, "the settings' own cannot be read");
            return None;
        }
        table.retain(|key, _| keys.contains(&key));
        Some(table)
    }

    /// Writes the outputs as they are now as the output profile `name`.
    ///
    /// It keeps what else a profile of that name says.
    ///
    /// # Errors
    ///
    /// Returns what is wrong: no name, no outputs, or a file that cannot be
    /// read or written.
    pub(crate) fn save_profile(&mut self, name: &str) -> Result<(), String> {
        let name = name.trim();
        let live = self.live_outputs_for(name)?;
        self.change_profiles(|profiles| {
            profiles.put(profile_table(name, &live));
            Ok(())
        })?;
        self.outputs.name_profile(name);
        tracing::info!(name, "the outputs were saved as a profile");
        Ok(())
    }

    /// Returns the outputs to save as the profile `name`.
    fn live_outputs_for(&self, name: &str) -> Result<Vec<crate::config::LiveOutput>, String> {
        if name.is_empty() {
            return Err("a profile needs a name".to_owned());
        }
        let live = self.outputs.live(&self.config.outputs);
        if live.is_empty() {
            return Err("there are no outputs to save".to_owned());
        }
        Ok(live)
    }
}
