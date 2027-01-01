//! The computers the profiles in `outputs.toml` are for, renamed and removed.

use toml_edit::{Array, Item, Table};
use vaht_ipc::{ComputerName, Computers, NotAComputerName, ProfilesOfRemoved};

use super::ProfileList;

impl ProfileList<'_> {
    /// The key of a profile that says which computers it is for.
    const COMPUTERS: &'static str = "computers";

    /// Calls the computer `from` `to` in every profile for it.
    ///
    /// # Errors
    ///
    /// Returns an error if no profile is for `from`, or one is for `to`: the two
    /// could not be told apart again.
    pub(crate) fn rename_computer(
        &mut self,
        from: &ComputerName,
        to: &ComputerName,
    ) -> Result<(), String> {
        if from == to {
            return Ok(());
        }
        let named = self.computers()?;
        let is_named = |name| named.iter().flatten().any(|each| each.contains(name));
        if !is_named(from) {
            return Err(format!("no profile is for the computer {from}"));
        }
        if is_named(to) {
            return Err(format!("there are already profiles for a computer {to}"));
        }
        for (table, computers) in self.profiles.iter_mut().zip(named) {
            let renamed: Option<Vec<ComputerName>> = computers
                .filter(|computers| computers.contains(from))
                .map(|computers| {
                    let other = |name: &ComputerName| if name == from { to } else { name }.clone();
                    computers.iter().map(other).collect()
                });
            if let Some(Ok(renamed)) = renamed.map(Computers::try_from) {
                Self::set_computers(table, Some(&renamed));
            }
        }
        Ok(())
    }

    /// Takes the computer `name` out of every profile for it. `own` says what
    /// becomes of those for no other.
    ///
    /// # Errors
    ///
    /// Returns an error if no profile is for it, or some are for it alone and
    /// are not to be deleted.
    pub(crate) fn remove_computer(
        &mut self,
        name: &ComputerName,
        own: ProfilesOfRemoved,
    ) -> Result<(), String> {
        let named = self.computers()?;
        let is_for_it = |computers: &Option<Computers>| {
            computers.as_ref().is_some_and(|each| each.contains(name))
        };
        if !named.iter().any(is_for_it) {
            return Err(format!("no profile is for the computer {name}"));
        }
        let mut only_for_it = Vec::new();
        for (table, computers) in self.profiles.iter_mut().zip(&named) {
            let Some(computers) = computers.as_ref().filter(|each| each.contains(name)) else {
                continue;
            };
            match computers.without(name) {
                Some(others) => Self::set_computers(table, Some(&others)),
                None => {
                    only_for_it.extend(table.get("name").and_then(Item::as_str).map(str::to_owned));
                }
            }
        }
        match own {
            ProfilesOfRemoved::Refuse if !only_for_it.is_empty() => Err(format!(
                "only for the computer {name}, and deleted with it: {}",
                only_for_it.join(", ")
            )),
            ProfilesOfRemoved::Refuse | ProfilesOfRemoved::Delete => only_for_it
                .iter()
                .try_for_each(|profile| self.remove(profile)),
        }
    }

    /// Returns the computers each profile is for; none for one for any.
    ///
    /// # Errors
    ///
    /// Returns what is wrong with a list that is not one of computers.
    fn computers(&self) -> Result<Vec<Option<Computers>>, String> {
        self.profiles
            .iter()
            .map(|table| {
                table
                    .get(Self::COMPUTERS)
                    .map(|written| {
                        let names = written.as_array().into_iter().flatten().map(|name| {
                            let name = name.as_str().ok_or("`computers` holds only text")?;
                            name.parse()
                                .map_err(|error: NotAComputerName| error.to_string())
                        });
                        let names = names.collect::<Result<Vec<ComputerName>, String>>()?;
                        Computers::try_from(names).map_err(|error| error.to_string())
                    })
                    .transpose()
            })
            .collect()
    }

    /// Makes `table`'s profile be for `computers`, or for any without.
    pub(super) fn set_computers(table: &mut Table, computers: Option<&Computers>) {
        let Some(computers) = computers else {
            table.remove(Self::COMPUTERS);
            return;
        };
        let names: Array = computers.iter().map(ComputerName::as_str).collect();
        table.insert(Self::COMPUTERS, toml_edit::value(names));
    }
}

#[cfg(test)]
mod tests {
    use toml_edit::DocumentMut;

    use super::*;

    /// Returns the computer `name`.
    fn computer(name: &str) -> ComputerName {
        name.parse().expect("the test's names are names")
    }

    /// A file with a profile for `legion`, one for it and `desk`, and one for
    /// any computer.
    const FILE: &str = "\
# At the desk.
[[profile]]
name = \"single\"
computers = [\"legion\"]
outputs = []

# The television.
[[profile]]
name = \"hdmi\"
computers = [\"legion\", \"desk\"]
outputs = []

[[profile]]
name = \"office\"
outputs = []
";

    /// Returns [`FILE`] after `change`, or what is wrong.
    fn with_computers_changed(
        change: impl FnOnce(&mut ProfileList<'_>) -> Result<(), String>,
    ) -> Result<String, String> {
        let mut document: DocumentMut = FILE.parse().expect("the test's TOML is well-formed");
        change(&mut ProfileList::of(&mut document)?)?;
        Ok(document.to_string())
    }

    #[test]
    fn a_computer_is_renamed_in_every_profile_for_it_and_never_into_another() {
        let study = computer("study");
        let text = with_computers_changed(|profiles| {
            profiles.rename_computer(&computer("legion"), &study)
        });
        assert_eq!(text, Ok(FILE.replace("legion", "study")));
        for (from, to, problem) in [
            ("legion", "desk", "already profiles for a computer desk"),
            ("attic", "study", "no profile is for the computer attic"),
        ] {
            let error = with_computers_changed(|profiles| {
                profiles.rename_computer(&computer(from), &computer(to))
            })
            .expect_err(problem);
            assert!(error.contains(problem), "{error}");
        }
    }

    #[test]
    fn a_computer_removed_leaves_what_others_share_and_takes_its_own_only_if_told() {
        let legion = computer("legion");
        let remove =
            |own| with_computers_changed(|profiles| profiles.remove_computer(&legion, own));
        let error = remove(ProfilesOfRemoved::Refuse).expect_err("single is only for it");
        assert!(
            error.contains("single") && !error.contains("hdmi"),
            "{error}"
        );
        let text = remove(ProfilesOfRemoved::Delete).expect("the profiles may go");
        assert!(!text.contains("single"), "{text}");
        assert!(
            text.contains("office"),
            "one for any computer stays: {text}"
        );
        assert!(text.contains("computers = [\"desk\"]"), "{text}");
        assert!(!text.contains("legion"), "{text}");
        let desk = with_computers_changed(|profiles| {
            profiles.remove_computer(&computer("desk"), ProfilesOfRemoved::Refuse)
        });
        assert_eq!(
            desk,
            Ok(FILE.replace("[\"legion\", \"desk\"]", "[\"legion\"]"))
        );
    }
}
