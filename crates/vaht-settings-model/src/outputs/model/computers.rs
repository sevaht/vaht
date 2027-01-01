//! Which computers the profiles are for.
//!
//! The window shows every computer's profiles, and changes them, wherever it
//! runs: those for others are kept apart from those used here.

use vaht_ipc::{
    ComputerName, Computers, KnownComputer, ProfileDescription, ProfileOutput, ThisComputer,
};

use super::OutputsWindow;

impl OutputsWindow {
    /// Follows vaht saying what this computer is called.
    pub fn read_computer(&mut self, computer: ThisComputer) {
        self.computer = computer;
    }

    /// Returns what this computer is called.
    #[must_use]
    pub const fn computer(&self) -> &ThisComputer {
        &self.computer
    }

    /// Returns every computer the profiles name, and this one, which is first.
    #[must_use]
    pub fn known_computers(&self) -> Vec<KnownComputer> {
        KnownComputer::all(&self.profiles, &self.computer)
    }

    /// Returns whether `profile`, as written, is used on this computer.
    #[must_use]
    pub fn is_used_here(&self, profile: &ProfileDescription) -> bool {
        self.computer.uses(profile.fields.computers.as_ref())
    }

    /// Returns the outputs of `profile` to show.
    ///
    /// For one not used on this computer those are its entries alone: what it
    /// would turn off here is not there on the computers it is for.
    pub(super) fn layout_shown(&self, profile: &ProfileDescription) -> Vec<ProfileOutput> {
        let is_used_here = self.is_used_here(profile);
        profile
            .layout
            .iter()
            .filter(|output| is_used_here || output.entry.is_some())
            .cloned()
            .collect()
    }

    /// Makes the selected profile be for some computers only, or for any.
    ///
    /// It is for this one at first, or for the first known if this one has no
    /// name; with none known it stays for any.
    pub fn set_limited(&mut self, is_limited: bool) {
        let mut fields = self.fields();
        if is_limited == fields.computers.is_some() {
            return;
        }
        fields.computers = is_limited
            .then(|| self.known_computers().into_iter().next())
            .flatten()
            .map(|first| Computers::only(first.name));
        self.set_fields(fields);
    }

    /// Makes the selected profile, for some computers only, be for `name` too,
    /// or not; the last one stays.
    pub fn set_used_on(&mut self, name: &ComputerName, is_used: bool) {
        let mut fields = self.fields();
        let Some(computers) = &fields.computers else {
            return;
        };
        let changed = if is_used {
            Some(computers.with(name))
        } else {
            computers.without(name)
        };
        if changed.is_some() && changed != fields.computers {
            fields.computers = changed;
            self.set_fields(fields);
        }
    }

    /// Returns the computers a copy of a profile for `computers` is for.
    ///
    /// A copy of one not used here is made to be used here.
    pub(super) fn computers_of_copy(&self, computers: Option<Computers>) -> Option<Computers> {
        match self.computer.name() {
            Some(name) if !self.computer.uses(computers.as_ref()) => {
                Some(Computers::only(name.clone()))
            }
            Some(_) | None => computers,
        }
    }
}
