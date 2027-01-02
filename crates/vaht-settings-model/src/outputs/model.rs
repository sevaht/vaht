//! What the Output settings window shows and decides.
//!
//! That is the outputs as arranged, the profiles, the one selected and what is
//! changed about it.
//!
//! The window edits one thing at a time. With no profile selected, or the
//! one in use, it edits the outputs as they are: an arrangement is applied to
//! try it, and a wallpaper changes at once. With a profile not in use it edits
//! that profile, as it would set the outputs up: nothing changes until it is
//! saved, and the outputs stay as they are.

use std::collections::{BTreeSet, VecDeque};
use std::time::{Duration, Instant};

use vaht_ipc::{
    ConfigEdit, DisplayNames, OutputDescription, OutputKey, ProfileDescription, ProfileEdit,
    ProfileFields, ProfileLayout, Scope, Scoped, ThisComputer,
};

use super::scoped::scope_name;
use super::{Arrangement, ProfileArrangement};

mod auto_apply;
mod computers;
mod found_by;
mod saving;

pub use auto_apply::{AutoApply, Outranking};
pub use saving::{
    Carry, ChangeTarget, OutlineNow, Part, Reverting, Saving, SavingSettings, SettingsNow, Unsaved,
    VariantsNow,
};

/// How long an arrangement tried waits to be kept before vaht goes back.
pub const REVERT_AFTER_SECONDS: u32 = 15;

/// Which way a profile moves in the cycle.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CycleStep {
    /// One place sooner.
    Earlier,
    /// One place later.
    Later,
}

/// What a new profile's settings (its cycle, whether it applies itself, its
/// audio) start as.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NewSettings {
    /// In the cycle, applied by itself when the outputs it turns on are
    /// connected, no audio.
    Default,
    /// Those shown for the selected profile, changes not saved included.
    Shown,
}

/// The Output settings window's state.
#[derive(Debug, Default)]
pub struct OutputsWindow {
    /// The outputs as vaht says they are.
    live: Arrangement,
    /// What vaht says of each output connected.
    connected: Vec<OutputDescription>,
    /// The selected profile's layout, while it is not in use: what is
    /// arranged instead of the outputs as they are.
    profile_layout: Option<ProfileArrangement>,
    /// The outputs as the person is arranging them.
    arranged: Arrangement,
    /// The look, wallpapers and interface settings now, and the settings' own,
    /// with the changes vaht has not answered yet made.
    settings_now: SettingsNow,
    /// The changes of the settings vaht has not answered yet, each as it was
    /// sent, oldest first.
    unanswered: VecDeque<Vec<ConfigEdit>>,
    /// The profiles, in the order written.
    profiles: Vec<ProfileDescription>,
    /// What this computer is called, which some of them may not be for.
    computer: ThisComputer,
    /// The profile selected, by name.
    selected: Option<String>,
    /// The profile vaht last said it applies.
    applied: Option<String>,
    /// What the person has chosen for the selected profile, where it differs
    /// from what the file says.
    draft: Option<ProfileFields>,
    /// When vaht goes back on what was tried, unless kept.
    revert_at: Option<Instant>,
}

impl OutputsWindow {
    /// Follows vaht saying what the outputs are. What the person is arranging
    /// stays while the same outputs are connected and nothing else moved
    /// them.
    pub fn read_outputs(&mut self, outputs: &[OutputDescription]) {
        let live = Arrangement::of(outputs);
        if !live.has_the_outputs_of(&self.live) {
            // vaht sets the outputs up afresh for an output come or gone,
            // and goes back from nothing.
            self.revert_at = None;
        }
        self.connected = outputs.to_vec();
        if self.profile_layout.is_some() {
            self.live = live;
            self.follow_profile_layout();
            return;
        }
        // What vaht says of an output besides how it is set up (whether a
        // game's frames reach it directly) changes while one is arranged.
        let is_moved = live.request() != self.live.request();
        if is_moved || !live.has_the_outputs_of(&self.arranged) {
            self.arranged = live.clone();
        }
        self.live = live;
    }

    /// Returns whether the window edits the outputs as they are: no profile
    /// is selected, or the one in use is.
    #[must_use]
    pub fn edits_live(&self) -> bool {
        self.selected.is_none() || self.selected == self.applied
    }

    /// Returns whether the outputs as they are differ from how the selected
    /// profile, in use, sets them up.
    ///
    /// Another arrangement was tried and kept, so saving changes its layout and
    /// reverting applies it again.
    #[must_use]
    pub fn is_live_layout_unsaved(&self) -> bool {
        self.edits_live()
            && self.selected_profile().is_some_and(|profile| {
                let said = ProfileArrangement::of(&profile.layout, &self.connected);
                !said.arrangement.sets_up_as(&self.live)
            })
    }

    /// Returns whether the output arranged as `name` is one the selected
    /// profile uses that is not connected.
    #[must_use]
    pub fn is_missing(&self, name: &str) -> bool {
        self.profile_layout
            .as_ref()
            .is_some_and(|layout| layout.missing.iter().any(|missing| missing == name))
    }

    /// Returns what the displays of the outputs arranged are called, which the
    /// tables of what one output is given may be named after.
    ///
    /// One not connected has the table the selected profile says.
    #[must_use]
    pub fn displays(&self) -> DisplayNames {
        let mut names = DisplayNames::of(&self.connected);
        let layout = self
            .selected_profile()
            .map_or(&[][..], |profile| &profile.layout);
        for output in layout {
            if self.is_missing(&output.label) {
                names.insert(&output.label, output.table.clone());
            }
        }
        names
    }

    /// Returns what the output with the table `table` in `choices` is called, if
    /// it is connected: its connector.
    ///
    /// `key` is what new choices are made for. A table of the other kind says
    /// which it is: `DP-2 (Dell Inc. DELL E2416H)` for the display's, and
    /// `DP-2 (the connector)` for the connector's. One for a display that is on
    /// several outputs is called `Every Dell Inc. DELL E2416H`.
    #[must_use]
    pub fn output_title(
        &self,
        table: &str,
        choices: &impl Scoped,
        key: OutputKey,
    ) -> Option<String> {
        let is_there = |connector: &&str| {
            self.arranged.output(connector).is_some() && !self.is_missing(connector)
        };
        let displays = self.displays();
        if is_there(&table) {
            let is_by_display = key == OutputKey::Display && displays.table_for_new(table) != table;
            return Some(if is_by_display {
                format!("{table} (the connector)")
            } else {
                table.to_owned()
            });
        }
        let mut connectors = displays.connectors_of(table).filter(is_there);
        let connector = connectors.next()?;
        if connectors.next().is_some() {
            return Some(format!("Every {table}"));
        }
        let own = choices.own_scope(&Scope::output(connector), &displays, key);
        Some(if own.output.as_deref() == Some(table) {
            connector.to_owned()
        } else {
            format!("{connector} ({table})")
        })
    }

    /// Returns what `scope` of `choices` is called, as [`scope_name`] does, its
    /// output as [`Self::output_title`] does.
    #[must_use]
    pub fn scope_title(&self, scope: &Scope, choices: &impl Scoped) -> String {
        let output = scope.output.as_ref().map(|table| {
            self.output_title(table, choices, OutputKey::Display)
                .unwrap_or_else(|| table.clone())
        });
        scope_name(&Scope {
            output,
            workspace: scope.workspace,
        })
    }

    /// Returns the arrangement the one shown is changed from: the outputs as
    /// they are, or the selected profile's layout.
    fn base(&self) -> &Arrangement {
        self.profile_layout
            .as_ref()
            .map_or(&self.live, |layout| &layout.arrangement)
    }

    /// Makes the selected profile's layout what is arranged, if it is not in
    /// use.
    ///
    /// A layout being changed is kept while its outputs stay the same.
    fn follow_profile_layout(&mut self) {
        let was_arranged = self.is_arranged();
        self.profile_layout = if self.edits_live() {
            None
        } else {
            self.selected_profile()
                .map(|profile| ProfileArrangement::of(&self.layout_shown(profile), &self.connected))
        };
        if !was_arranged || !self.arranged.has_the_outputs_of(self.base()) {
            self.arranged = self.base().clone();
        }
    }

    /// Follows vaht saying what the profiles are. The selection follows the
    /// profile applied when that changes.
    pub fn read_profiles(&mut self, profiles: Vec<ProfileDescription>) {
        let applied = profiles
            .iter()
            .find(|profile| profile.is_applied)
            .map(|profile| profile.name.clone());
        let is_newly_applied = applied.is_some() && applied != self.applied;
        let is_gone = self
            .selected
            .as_ref()
            .is_some_and(|name| !profiles.iter().any(|profile| &profile.name == name));
        self.follow_outputs_in_draft(&profiles);
        self.profiles = profiles;
        self.applied.clone_from(&applied);
        if is_newly_applied || is_gone {
            self.choose(applied);
        } else {
            self.follow_profile_layout();
        }
        if self.draft.as_ref() == self.selected_profile().map(|profile| &profile.fields) {
            self.draft = None;
        }
    }

    /// Returns the outputs as the person is arranging them.
    #[must_use]
    pub const fn arrangement(&self) -> &Arrangement {
        &self.arranged
    }

    /// Returns the outputs, to arrange.
    pub const fn arrangement_mut(&mut self) -> &mut Arrangement {
        &mut self.arranged
    }

    /// Returns whether the arrangement shown is changed: from the outputs as
    /// they are, or from the selected profile's layout.
    #[must_use]
    pub fn is_arranged(&self) -> bool {
        self.arranged.request() != self.base().request()
    }

    /// Shows the outputs as they are, or as the selected profile sets them
    /// up, again.
    pub fn reset_arrangement(&mut self) {
        self.arranged = self.base().clone();
    }

    /// Returns the profiles, in the order written.
    #[must_use]
    pub fn profiles(&self) -> &[ProfileDescription] {
        &self.profiles
    }

    /// Returns the profile selected, if one is.
    #[must_use]
    pub fn selected_profile(&self) -> Option<&ProfileDescription> {
        let selected = self.selected.as_ref()?;
        self.profiles
            .iter()
            .find(|profile| &profile.name == selected)
    }

    /// Selects the profile `name`, to see and change it; it is not applied.
    pub fn select(&mut self, name: &str) {
        self.choose(Some(name.to_owned()));
    }

    /// Returns the selected profile's name if it can be applied.
    ///
    /// It must be for this computer and not the one applied, and all its outputs
    /// connected.
    #[must_use]
    pub fn applicable(&self) -> Option<&str> {
        self.selected_profile()
            .filter(|profile| profile.missing.is_empty() && !profile.is_applied)
            .filter(|profile| self.is_used_here(profile))
            .map(|profile| profile.name.as_str())
    }

    /// Makes `name` the profile selected, forgetting changes not saved.
    fn choose(&mut self, name: Option<String>) {
        if name != self.selected {
            self.draft = None;
            self.selected = name;
            self.profile_layout = None;
            self.arranged = self.live.clone();
        }
        self.follow_profile_layout();
    }

    /// Selects no profile: the window edits the outputs as they are.
    pub fn select_live(&mut self) {
        self.choose(None);
    }

    /// Returns what the selected profile is to say, or what a new one would.
    #[must_use]
    pub fn fields(&self) -> ProfileFields {
        let fields = self.draft.clone().unwrap_or_else(|| {
            self.selected_profile()
                .map_or_else(Self::default_fields, |profile| profile.fields.clone())
        });
        self.with_required_connections(fields)
    }

    /// Returns `fields` listing every output the layout turns on, among those
    /// the profile applies by itself for.
    ///
    /// It cannot apply without them. What the profile's file lacks of them is
    /// written when it is next saved.
    fn with_required_connections(&self, mut fields: ProfileFields) -> ProfileFields {
        for name in self.required_connections() {
            if !fields.when_connected.contains(&name) {
                fields.when_connected.push(name);
            }
        }
        fields
    }

    /// Returns what a profile says when nothing is said: in the cycle, applied
    /// only when asked, no audio, no style.
    const fn default_fields() -> ProfileFields {
        ProfileFields {
            computers: None,
            is_cycled: true,
            when_connected: Vec::new(),
            by_connector: BTreeSet::new(),
            audio: Vec::new(),
            look: None,
            wallpaper: None,
            interface: None,
        }
    }

    /// Changes what the selected profile is to say.
    pub fn set_fields(&mut self, fields: ProfileFields) {
        let is_as_written = self.selected_profile().is_some_and(|profile| {
            self.with_required_connections(profile.fields.clone())
                == self.with_required_connections(fields.clone())
        });
        self.draft = (!is_as_written).then_some(fields);
    }

    /// Returns the edit that saves the outputs arranged as a new profile
    /// `name`, which is then selected.
    ///
    /// Its settings start as `settings` says.
    ///
    /// None if the name is empty or taken. The outputs are as they are, or as
    /// the profile not in use shown sets them up.
    pub fn save_new(&mut self, name: &str, settings: NewSettings) -> Option<ProfileEdit> {
        let name = name.trim();
        if !self.is_free_name(name) {
            return None;
        }
        let fields = match settings {
            // Applied by itself when the outputs it turns on are connected.
            NewSettings::Default => ProfileFields {
                when_connected: self
                    .arranged
                    .outputs()
                    .iter()
                    .filter(|output| output.setup.is_enabled)
                    .map(|output| output.connector().to_owned())
                    .collect(),
                // It finds the outputs as the one shown does.
                by_connector: self.fields().by_connector,
                ..Self::default_fields()
            },
            NewSettings::Shown => {
                let shown = self.fields_to_save();
                ProfileFields {
                    computers: self.computers_of_copy(shown.computers.clone()),
                    ..shown
                }
            }
        };
        let layout = match &self.profile_layout {
            // A copy of the profile shown, which finds its outputs as that does.
            Some(shown) => {
                let profile = self.selected_profile()?;
                ProfileLayout::Given {
                    outputs: shown.layout_of(&self.arranged, &profile.layout),
                    copied_from: Some(profile.name.clone()),
                }
            }
            None => ProfileLayout::AsTheOutputsAre,
        };
        self.selected = Some(name.to_owned());
        self.draft = None;
        Some(ProfileEdit::Save {
            name: name.to_owned(),
            fields: Box::new(fields),
            layout,
        })
    }

    /// Returns the edit that renames the selected profile to `name`; none if
    /// the name is empty or taken.
    pub fn rename(&mut self, name: &str) -> Option<ProfileEdit> {
        let name = name.trim();
        if !self.is_free_name(name) {
            return None;
        }
        let from = self.selected_profile()?.name.clone();
        // Followed at once, so the selection is not lost when vaht tells.
        for profile in &mut self.profiles {
            if profile.name == from {
                name.clone_into(&mut profile.name);
            }
        }
        if self.applied.as_deref() == Some(from.as_str()) {
            self.applied = Some(name.to_owned());
        }
        self.selected = Some(name.to_owned());
        Some(ProfileEdit::Rename {
            from,
            to: name.to_owned(),
        })
    }

    /// Returns whether a profile could be called `name`.
    #[must_use]
    pub fn is_free_name(&self, name: &str) -> bool {
        let name = name.trim();
        !name.is_empty() && !self.profiles.iter().any(|profile| profile.name == name)
    }

    /// Returns the edit that removes the selected profile.
    #[must_use]
    pub fn delete(&self) -> Option<ProfileEdit> {
        Some(ProfileEdit::Delete {
            name: self.selected_profile()?.name.clone(),
        })
    }

    /// Returns the edit that moves the selected profile one place along the
    /// cycle, past the next that is used here as it is, or not as it is not;
    /// none at that end.
    #[must_use]
    pub fn move_selected(&self, step: CycleStep) -> Option<ProfileEdit> {
        let selected = self.selected_profile()?;
        let name = &selected.name;
        let index = self
            .profiles
            .iter()
            .position(|profile| &profile.name == name)?;
        let is_passed = |&other: &usize| {
            self.is_used_here(&self.profiles[other]) == self.is_used_here(selected)
        };
        let index = match step {
            CycleStep::Earlier => (0..index).rev().find(is_passed)?,
            CycleStep::Later => (index + 1..self.profiles.len()).find(is_passed)?,
        };
        Some(ProfileEdit::Move {
            name: name.clone(),
            index,
        })
    }

    /// Notes that vaht made the change tried at `now`, and waits to be told
    /// to keep it.
    pub fn tried(&mut self, now: Instant) {
        self.revert_at = Some(now + Duration::from_secs(REVERT_AFTER_SECONDS.into()));
    }

    /// Notes that what was tried is kept or gone back from.
    pub const fn settled(&mut self) {
        self.revert_at = None;
    }

    /// Returns how many seconds, rounded up, are left to keep what was tried;
    /// none if nothing waits.
    #[must_use]
    pub fn seconds_to_keep(&self, now: Instant) -> Option<u64> {
        let left = self.revert_at?.checked_duration_since(now)?;
        Some(
            left.as_millis()
                .div_ceil(1000)
                .try_into()
                .unwrap_or(u64::MAX),
        )
        .filter(|&seconds| seconds > 0)
    }
}
