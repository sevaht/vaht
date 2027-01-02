//! Which computer this is, and which computers an output profile is for.
//!
//! One configuration directory can serve several computers. A profile that is
//! only for some of them names them, and each computer knows its own name: an
//! alias kept on it alone, outside the configuration, else its host name.

use std::borrow::Cow;
use std::collections::BTreeMap;
use std::fmt;
use std::str::FromStr;

use schemars::{JsonSchema, Schema, SchemaGenerator, json_schema};
use serde::{Deserialize, Serialize};

use crate::ProfileDescription;

/// What profiles call a computer.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct ComputerName(String);

/// Why text is not a [`ComputerName`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[error("a computer's name is one line of text, not blank")]
pub struct NotAComputerName;

impl ComputerName {
    /// The names a host has that say nothing of which it is: what an installer
    /// leaves, and what the kernel has for none.
    const SAYING_NOTHING: [&'static str; 2] = ["localhost", "(none)"];

    /// Returns the name the host name `host_name` gives: up to its first dot.
    ///
    /// None for one every computer without a name has.
    #[must_use]
    pub fn of_host(host_name: &str) -> Option<Self> {
        let own = host_name.split('.').next().unwrap_or_default();
        own.parse()
            .ok()
            .filter(|_| !Self::SAYING_NOTHING.contains(&own))
    }

    /// Returns it as text.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl FromStr for ComputerName {
    type Err = NotAComputerName;

    fn from_str(text: &str) -> Result<Self, NotAComputerName> {
        let name = text.trim();
        if name.is_empty() || name.contains(char::is_control) {
            return Err(NotAComputerName);
        }
        Ok(Self(name.to_owned()))
    }
}

impl TryFrom<String> for ComputerName {
    type Error = NotAComputerName;

    fn try_from(text: String) -> Result<Self, NotAComputerName> {
        text.parse()
    }
}

impl From<ComputerName> for String {
    fn from(name: ComputerName) -> Self {
        name.0
    }
}

impl fmt::Display for ComputerName {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.0)
    }
}

impl JsonSchema for ComputerName {
    fn schema_name() -> Cow<'static, str> {
        "ComputerName".into()
    }

    fn json_schema(_generator: &mut SchemaGenerator) -> Schema {
        json_schema!({
            "type": "string",
            "minLength": 1,
            "description": "What profiles call a computer: its alias, else its host name.",
        })
    }
}

/// The computers a profile is for, each once; at least one.
///
/// A profile for any computer has none of these instead: an empty list would
/// say either that or the opposite.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "Vec<ComputerName>", into = "Vec<ComputerName>")]
pub struct Computers(Vec<ComputerName>);

/// Why a list is not [`Computers`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[error("`computers` names no computer; leave it out for a profile for any computer")]
pub struct NoComputers;

impl Computers {
    /// Returns `name` alone.
    #[must_use]
    pub fn only(name: ComputerName) -> Self {
        Self(vec![name])
    }

    /// Returns whether `name` is one of them.
    #[must_use]
    pub fn contains(&self, name: &ComputerName) -> bool {
        self.0.contains(name)
    }

    /// Returns each, in the order written.
    pub fn iter(&self) -> impl Iterator<Item = &ComputerName> {
        self.0.iter()
    }

    /// Returns these with `name` too.
    #[must_use]
    pub fn with(&self, name: &ComputerName) -> Self {
        let mut names = self.0.clone();
        if !names.contains(name) {
            names.push(name.clone());
        }
        Self(names)
    }

    /// Returns these without `name`; none if there is no other.
    #[must_use]
    pub fn without(&self, name: &ComputerName) -> Option<Self> {
        let others: Vec<ComputerName> = self
            .iter()
            .filter(|other| *other != name)
            .cloned()
            .collect();
        Self::try_from(others).ok()
    }
}

impl TryFrom<Vec<ComputerName>> for Computers {
    type Error = NoComputers;

    fn try_from(names: Vec<ComputerName>) -> Result<Self, NoComputers> {
        let mut each: Vec<ComputerName> = Vec::with_capacity(names.len());
        for name in names {
            if !each.contains(&name) {
                each.push(name);
            }
        }
        if each.is_empty() {
            return Err(NoComputers);
        }
        Ok(Self(each))
    }
}

impl From<Computers> for Vec<ComputerName> {
    fn from(computers: Computers) -> Self {
        computers.0
    }
}

impl fmt::Display for Computers {
    /// The names, as a person lists them.
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let names: Vec<&str> = self.iter().map(ComputerName::as_str).collect();
        formatter.write_str(&names.join(", "))
    }
}

impl JsonSchema for Computers {
    fn schema_name() -> Cow<'static, str> {
        "Computers".into()
    }

    fn json_schema(generator: &mut SchemaGenerator) -> Schema {
        let name = generator.subschema_for::<ComputerName>();
        json_schema!({
            "type": "array",
            "items": name,
            "minItems": 1,
            "description": "The computers a profile is for, by name.",
        })
    }
}

/// What this computer is called, and why.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "named_by", rename_all = "kebab-case", deny_unknown_fields)]
pub enum ThisComputer {
    /// By the alias kept on it.
    Alias {
        /// The alias.
        name: ComputerName,
    },
    /// By its host name, having no alias.
    HostName {
        /// The host name, up to its first dot.
        name: ComputerName,
    },
    /// By nothing, so that only profiles for any computer are used on it.
    Nothing {
        /// Why, for a person.
        reason: String,
    },
}

impl Default for ThisComputer {
    fn default() -> Self {
        Self::Nothing {
            reason: "what it is called has not been read".to_owned(),
        }
    }
}

impl ThisComputer {
    /// Returns what profiles call it, if it has a name.
    #[must_use]
    pub const fn name(&self) -> Option<&ComputerName> {
        match self {
            Self::Alias { name } | Self::HostName { name } => Some(name),
            Self::Nothing { .. } => None,
        }
    }

    /// Returns whether a profile for `computers`, or for any without them, is
    /// used on it.
    #[must_use]
    pub fn uses(&self, computers: Option<&Computers>) -> bool {
        computers.is_none_or(|computers| self.is_among(computers))
    }

    /// Returns whether it is one of `computers`.
    #[must_use]
    pub fn is_among(&self, computers: &Computers) -> bool {
        self.name().is_some_and(|name| computers.contains(name))
    }
}

impl fmt::Display for ThisComputer {
    /// The name and where it is from, for a person.
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Alias { name } => write!(formatter, "{name} (its alias)"),
            Self::HostName { name } => write!(formatter, "{name} (its host name)"),
            Self::Nothing { reason } => write!(formatter, "no name: {reason}"),
        }
    }
}

/// What becomes of the profiles that are only for a computer removed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub enum ProfilesOfRemoved {
    /// With any, nothing is removed, and the answer names them.
    Refuse,
    /// They are deleted.
    Delete,
}

/// A change to what computers are called, here or in the profiles.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "edit", rename_all = "kebab-case", deny_unknown_fields)]
pub enum ComputerEdit {
    /// Gives this computer an alias, which no profile follows.
    ///
    /// It decides which profiles are used here from the next time one is
    /// chosen; the outputs stay as they are.
    Call {
        /// The alias.
        name: ComputerName,
    },
    /// Takes this computer's alias away: it goes by its host name.
    CallByHostName {},
    /// Calls a computer something else in every profile for it.
    ///
    /// If it is this one, it has the new name as its alias then.
    Rename {
        /// What the profiles call it.
        from: ComputerName,
        /// What they are to call it, which they call no other.
        to: ComputerName,
    },
    /// Takes a computer out of every profile for it.
    Remove {
        /// What the profiles call it.
        name: ComputerName,
        /// What becomes of the profiles for no other.
        profiles: ProfilesOfRemoved,
    },
}

/// A computer that profiles name, or this one.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct KnownComputer {
    /// Its name.
    pub name: ComputerName,
    /// Whether it is this one.
    pub is_this: bool,
    /// The profiles for it alone, in the order written.
    pub own_profiles: Vec<String>,
    /// The profiles for it and others.
    pub shared_profiles: Vec<String>,
}

impl KnownComputer {
    /// Returns every computer `profiles` name, by name, after `this` one, which
    /// is there though none names it.
    #[must_use]
    pub fn all(profiles: &[ProfileDescription], this: &ThisComputer) -> Vec<Self> {
        let mut known: BTreeMap<&ComputerName, Self> = BTreeMap::new();
        let unused = |name: &ComputerName| Self {
            name: name.clone(),
            is_this: this.name() == Some(name),
            own_profiles: Vec::new(),
            shared_profiles: Vec::new(),
        };
        if let Some(name) = this.name() {
            known.insert(name, unused(name));
        }
        for profile in profiles {
            let Some(computers) = &profile.fields.computers else {
                continue;
            };
            for name in computers.iter() {
                let computer = known.entry(name).or_insert_with(|| unused(name));
                if computers.without(name).is_none() {
                    &mut computer.own_profiles
                } else {
                    &mut computer.shared_profiles
                }
                .push(profile.name.clone());
            }
        }
        let mut all: Vec<Self> = known.into_values().collect();
        all.sort_by_key(|computer| !computer.is_this);
        all
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use rstest::rstest;

    use super::*;
    use crate::ProfileFields;

    /// Returns the name `text`.
    fn name(text: &str) -> ComputerName {
        text.parse().expect("the test's names are names")
    }

    /// Returns the computers `names`.
    fn computers(names: &[&str]) -> Computers {
        names
            .iter()
            .map(|text| name(text))
            .collect::<Vec<_>>()
            .try_into()
            .expect("the test names some")
    }

    #[rstest]
    #[case::plain("legion", Some("legion"))]
    #[case::with_a_domain("legion.home.arpa", Some("legion"))]
    #[case::as_installed("localhost", None)]
    #[case::as_installed_with_a_domain("localhost.localdomain", None)]
    #[case::none_set("(none)", None)]
    #[case::empty("", None)]
    fn a_host_name_names_a_computer_unless_any_could_have_it(
        #[case] host_name: &str,
        #[case] expected: Option<&str>,
    ) {
        let named = ComputerName::of_host(host_name);
        assert_eq!(named.as_ref().map(ComputerName::as_str), expected);
    }

    #[test]
    fn a_list_of_no_computers_is_refused() {
        let error = serde_json::from_str::<Computers>("[]").expect_err("neither any nor none");
        assert!(error.to_string().contains("leave it out"), "{error}");
        assert!(serde_json::from_str::<Computers>("[\" \"]").is_err());
        let twice: Computers = serde_json::from_str("[\"legion\", \"desk\", \"legion\"]")
            .expect("two computers, one of them twice");
        assert_eq!(twice, computers(&["legion", "desk"]));
        assert_eq!(twice.without(&name("desk")), Some(computers(&["legion"])));
        assert_eq!(computers(&["legion"]).without(&name("legion")), None);
    }

    #[test]
    fn a_computer_uses_profiles_for_any_and_those_naming_it() {
        let legion = ThisComputer::HostName {
            name: name("legion"),
        };
        assert!(legion.uses(None));
        assert!(legion.uses(Some(&computers(&["desk", "legion"]))));
        assert!(!legion.uses(Some(&computers(&["desk"]))));
        let unnamed = ThisComputer::default();
        assert!(unnamed.uses(None));
        assert!(!unnamed.uses(Some(&computers(&["legion"]))));
    }

    #[test]
    fn every_computer_the_profiles_name_is_known_this_one_first() {
        let profile = |title: &str, names: Option<&[&str]>| ProfileDescription {
            name: title.to_owned(),
            fields: ProfileFields {
                computers: names.map(computers),
                is_cycled: true,
                when_connected: Vec::new(),
                by_connector: BTreeSet::new(),
                audio: Vec::new(),
                look: None,
                wallpaper: None,
                interface: None,
            },
            missing: Vec::new(),
            is_applied: false,
            layout: Vec::new(),
        };
        let profiles = [
            profile("anywhere", None),
            profile("desk", Some(&["desk"])),
            profile("docked", Some(&["desk", "attic"])),
        ];
        let this = ThisComputer::Alias {
            name: name("legion"),
        };
        let said: Vec<_> = KnownComputer::all(&profiles, &this)
            .into_iter()
            .map(|computer| {
                (
                    computer.name.to_string(),
                    computer.own_profiles.join(" "),
                    computer.shared_profiles.join(" "),
                )
            })
            .collect();
        let row = |name: &str, own: &str, shared: &str| {
            (name.to_owned(), own.to_owned(), shared.to_owned())
        };
        assert_eq!(
            said,
            [
                row("legion", "", ""),
                row("attic", "", "docked"),
                row("desk", "desk", "docked"),
            ]
        );
    }
}
