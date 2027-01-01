//! What is decided of computers: which one this is, which the profiles are for,
//! and the window that lists them.

use vaht_ipc::{
    ComputerEdit, ComputerName, Computers, KnownComputer, ProfilesOfRemoved, ThisComputer,
};

use super::{Asked, Naming, Outputs};
use crate::outputs::link::{Command, Link};

/// What the window that lists the computers holds while it is open.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub(crate) struct ComputersListed {
    /// What is typed for this computer to be called; none until something is,
    /// and what it is called shows.
    typed: Option<String>,
}

/// Returns what the window calls `computer`: its name, and whether it is this
/// one.
pub(crate) fn computer_title(computer: &KnownComputer) -> String {
    if computer.is_this {
        format!("{} (this computer)", computer.name)
    } else {
        computer.name.to_string()
    }
}

impl<L: Link> Outputs<L> {
    /// Lists the computers, in a window of their own.
    pub(crate) fn list_computers(&mut self) {
        self.naming = None;
        self.problem = None;
        self.computers = Some(ComputersListed::default());
    }

    /// Puts the list of computers away.
    pub(crate) fn put_computers_away(&mut self) {
        self.naming = None;
        self.computers = None;
    }

    /// Returns whether the computers are listed.
    pub(crate) const fn lists_computers(&self) -> bool {
        self.computers.is_some()
    }

    /// Returns what the field of this computer's name says.
    pub(crate) fn typed_computer(&self) -> String {
        self.computers
            .as_ref()
            .and_then(|listed| listed.typed.clone())
            .or_else(|| self.model.computer().name().map(ToString::to_string))
            .unwrap_or_default()
    }

    /// Takes `typed` as what this computer is to be called.
    pub(crate) fn type_computer(&mut self, typed: &str) {
        if let Some(listed) = &mut self.computers {
            listed.typed = Some(typed.to_owned());
        }
    }

    /// Returns the alias typed, if it is a name this computer does not have as
    /// its alias.
    pub(crate) fn alias_typed(&self) -> Option<ComputerName> {
        let name: ComputerName = self.typed_computer().parse().ok()?;
        match self.model.computer() {
            ThisComputer::Alias { name: now } | ThisComputer::HostName { name: now }
                if *now == name =>
            {
                None
            }
            ThisComputer::Alias { .. }
            | ThisComputer::HostName { .. }
            | ThisComputer::Nothing { .. } => Some(name),
        }
    }

    /// Calls this computer what is typed, if that is another name.
    pub(crate) fn call_as_typed(&mut self) {
        if let Some(name) = self.alias_typed() {
            self.call_this_computer(name);
        }
    }

    /// Calls this computer `name`, by an alias.
    pub(crate) fn call_this_computer(&mut self, name: ComputerName) {
        self.edit_computer(ComputerEdit::Call { name });
    }

    /// Takes this computer's alias away.
    pub(crate) fn call_by_host_name(&mut self) {
        self.edit_computer(ComputerEdit::CallByHostName {});
    }

    /// Has vaht make `edit`; the name's field then says what vaht does.
    fn edit_computer(&mut self, edit: ComputerEdit) {
        if let Some(listed) = &mut self.computers {
            listed.typed = None;
        }
        self.send(Command::EditComputer(edit));
    }

    /// Returns whether a computer can be renamed or removed now: that is
    /// written at once, so nothing may wait to be saved.
    pub(crate) fn can_rewrite_computers(&self) -> bool {
        self.model.unsaved().is_empty()
    }

    /// Starts typing what the profiles are to call the computer `from`.
    pub(crate) fn start_rename_computer(&mut self, from: &ComputerName) {
        self.naming = Some(Naming::Computer(from.clone(), from.to_string()));
    }

    /// Returns the name `typed` gives the computer `from`, if it can have it:
    /// no profile is for another of that name.
    pub(super) fn new_computer_name(
        &self,
        from: &ComputerName,
        typed: &str,
    ) -> Option<ComputerName> {
        let to: ComputerName = typed.parse().ok()?;
        let is_taken = self.model.known_computers().iter().any(|known| {
            known.name == to && !(known.own_profiles.is_empty() && known.shared_profiles.is_empty())
        });
        (to != *from && !is_taken && self.can_rewrite_computers()).then_some(to)
    }

    /// Calls the computer `from` what is `typed` in every profile, if it can be.
    pub(super) fn rename_computer(&mut self, from: ComputerName, typed: &str) {
        if let Some(to) = self.new_computer_name(&from, typed) {
            self.edit_computer(ComputerEdit::Rename { from, to });
        }
    }

    /// Returns what to ask before `computer` is removed: what becomes of each
    /// of its profiles.
    pub(crate) fn removal_asked(computer: &KnownComputer) -> Asked {
        let quoted = |names: &[String]| {
            let names: Vec<String> = names.iter().map(|name| format!("\"{name}\"")).collect();
            names.join(", ")
        };
        let own = &computer.own_profiles;
        let shared = &computer.shared_profiles;
        let mut says = Vec::new();
        if !own.is_empty() {
            says.push(format!("Deleted, being only for it: {}.", quoted(own)));
        }
        if !shared.is_empty() {
            says.push(format!(
                "Kept for the others it is for: {}.",
                quoted(shared)
            ));
        }
        says.push("outputs.toml is written now; there is no undoing it.".to_owned());
        Asked {
            headline: format!("Remove the computer \"{}\"?", computer.name),
            consequence: says.join("\n"),
        }
    }

    /// Takes the computer `name` out of every profile, and deletes those only
    /// for it.
    pub(crate) fn remove_computer(&mut self, name: ComputerName) {
        self.naming = None;
        self.edit_computer(ComputerEdit::Remove {
            name,
            profiles: ProfilesOfRemoved::Delete,
        });
    }

    /// Returns the computers the selected profile is for, if this is none of
    /// them.
    pub(crate) fn selected_for_others(&self) -> Option<Computers> {
        self.model
            .selected_profile()
            .filter(|profile| !self.model.is_used_here(profile))
            .and_then(|profile| profile.fields.computers.clone())
    }

    /// Has the selected profile be for some computers only, or for any.
    pub(crate) fn set_limited(&mut self, is_limited: bool) {
        self.model.set_limited(is_limited);
    }

    /// Has the selected profile be for the computer `name` too, or not.
    pub(crate) fn set_used_on(&mut self, name: &ComputerName, is_used: bool) {
        self.model.set_used_on(name, is_used);
    }

    /// Returns why the profile's name typed cannot be given, if another has it:
    /// whose that is.
    pub(crate) fn whose_name(&self) -> Option<String> {
        let (Naming::New(typed, _) | Naming::Rename(typed)) = self.naming.as_ref()? else {
            return None;
        };
        let typed = typed.trim();
        if self.selected_name() == Some(typed) && matches!(self.naming, Some(Naming::Rename(_))) {
            return None;
        }
        let taken = self
            .model
            .profiles()
            .iter()
            .find(|profile| profile.name == typed)?;
        Some(match &taken.fields.computers {
            Some(computers) => format!("There is a \"{typed}\" already, for {computers}."),
            None => format!("There is a \"{typed}\" already."),
        })
    }
}
