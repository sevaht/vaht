//! What the Outputs window shows and decides: the outputs as arranged, the
//! profiles, the one selected and what is changed about it.

use std::time::{Duration, Instant};

use vaht_ipc::{OutputDescription, ProfileDescription, ProfileEdit, ProfileFields, ProfileLayout};

use super::Arrangement;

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
    /// As a profile's are when nothing is said: in the cycle, applying itself,
    /// no audio.
    Default,
    /// Those shown for the selected profile, changes not saved included.
    Shown,
}

/// The Outputs window's state.
#[derive(Debug, Default)]
pub struct OutputsWindow {
    /// The outputs as vaht says they are.
    live: Arrangement,
    /// The outputs as the person is arranging them.
    arranged: Arrangement,
    /// The profiles, in the order written.
    profiles: Vec<ProfileDescription>,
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
        // What vaht says of an output besides how it is set up (whether a
        // game's frames reach it directly) changes while one is arranged.
        let is_moved = live.request() != self.live.request();
        if is_moved || !live.has_the_outputs_of(&self.arranged) {
            self.arranged = live.clone();
        }
        self.live = live;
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
        self.profiles = profiles;
        if is_newly_applied || is_gone {
            self.choose(applied.clone());
        }
        self.applied = applied;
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

    /// Returns whether the arrangement shown is not the one in effect.
    #[must_use]
    pub fn is_arranged(&self) -> bool {
        self.arranged.request() != self.live.request()
    }

    /// Shows the outputs as they are again.
    pub fn reset_arrangement(&mut self) {
        self.arranged = self.live.clone();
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

    /// Returns the selected profile's name if it can be applied: all its
    /// outputs are connected and it is not the one applied.
    #[must_use]
    pub fn applicable(&self) -> Option<&str> {
        self.selected_profile()
            .filter(|profile| profile.missing.is_empty() && !profile.is_applied)
            .map(|profile| profile.name.as_str())
    }

    /// Returns whether saving the selected profile writes the outputs as
    /// they are into it: its outputs are all here, and what is on them is
    /// it or an arrangement made by hand, not another profile.
    #[must_use]
    pub fn saves_arrangement(&self) -> bool {
        self.selected_profile().is_some_and(|profile| {
            profile.missing.is_empty()
                && self
                    .applied
                    .as_ref()
                    .is_none_or(|applied| applied == &profile.name)
        })
    }

    /// Makes `name` the profile selected, forgetting changes not saved.
    fn choose(&mut self, name: Option<String>) {
        if name != self.selected {
            self.draft = None;
        }
        self.selected = name;
    }

    /// Returns what the selected profile is to say, or what a new one would.
    #[must_use]
    pub fn fields(&self) -> ProfileFields {
        self.draft.clone().unwrap_or_else(|| {
            self.selected_profile()
                .map_or_else(Self::default_fields, |profile| profile.fields.clone())
        })
    }

    /// Returns what a profile says when nothing is said: in the cycle,
    /// applying itself, no audio, no style.
    const fn default_fields() -> ProfileFields {
        ProfileFields {
            is_cycled: true,
            is_automatic: true,
            audio: Vec::new(),
            look: None,
            wallpaper: None,
        }
    }

    /// Changes what the selected profile is to say.
    pub fn set_fields(&mut self, fields: ProfileFields) {
        let is_as_written = self
            .selected_profile()
            .is_some_and(|profile| profile.fields == fields);
        self.draft = (!is_as_written).then_some(fields);
    }

    /// Returns the fields as they are to be written: without a blank audio
    /// line, which would find any device.
    fn fields_to_save(&self) -> ProfileFields {
        let mut fields = self.fields();
        fields.audio.retain(|pattern| !pattern.trim().is_empty());
        fields
    }

    /// Returns whether the selected profile has changes not saved.
    #[must_use]
    pub const fn has_unsaved_fields(&self) -> bool {
        self.draft.is_some()
    }

    /// Returns the edit that saves the selected profile: its layout as the
    /// outputs are now and its fields, or only its fields when the outputs
    /// are not arranged as it ([`Self::saves_arrangement`]).
    #[must_use]
    pub fn save(&self) -> Option<ProfileEdit> {
        let name = self.selected_profile()?.name.clone();
        let fields = self.fields_to_save();
        let layout = if self.saves_arrangement() {
            ProfileLayout::AsTheOutputsAre
        } else {
            ProfileLayout::Unchanged
        };
        Some(ProfileEdit::Save {
            name,
            fields,
            layout,
        })
    }

    /// Returns the edit that saves the outputs as they are as a new profile
    /// `name` whose settings start as `settings` says, which is then
    /// selected; none if the name is empty or taken.
    pub fn save_new(&mut self, name: &str, settings: NewSettings) -> Option<ProfileEdit> {
        let name = name.trim();
        if !self.is_free_name(name) {
            return None;
        }
        let fields = match settings {
            NewSettings::Default => Self::default_fields(),
            NewSettings::Shown => self.fields_to_save(),
        };
        self.selected = Some(name.to_owned());
        self.draft = None;
        Some(ProfileEdit::Save {
            name: name.to_owned(),
            fields,
            layout: ProfileLayout::AsTheOutputsAre,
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
    /// cycle; none at that end.
    #[must_use]
    pub fn move_selected(&self, step: CycleStep) -> Option<ProfileEdit> {
        let name = &self.selected_profile()?.name;
        let index = self
            .profiles
            .iter()
            .position(|profile| &profile.name == name)?;
        let index = match step {
            CycleStep::Earlier => index.checked_sub(1)?,
            CycleStep::Later => Some(index + 1).filter(|&next| next < self.profiles.len())?,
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
