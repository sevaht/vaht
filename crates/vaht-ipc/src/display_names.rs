//! What the display on each output is called, by which what one output is given
//! finds it on any connector.
//!
//! The tables of one output's style, wallpaper and interface variant
//! (`[outputs.DP-2]`) are named after its connector or after its display
//! (`[outputs."Dell Inc. DELL E2416H"]`). A display's name is its make and
//! model, and never its serial number, which is the owner's business.

use std::collections::BTreeMap;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::OutputDescription;

/// What one output is known by: in the name of the table of a new choice for it,
/// and in what a profile finds it by.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub enum OutputKey {
    /// Its display where that tells it from the others, so that the choice
    /// follows the display to any connector.
    #[default]
    Display,
    /// Its connector, whatever display is on it.
    Connector,
}

impl OutputKey {
    /// Both.
    pub const ALL: [Self; 2] = [Self::Display, Self::Connector];

    /// Returns how a command writes this one.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Display => "display",
            Self::Connector => "connector",
        }
    }
}

/// What the display on each output is called, for those that say what they are.
///
/// Without any, an output is known by its connector alone.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct DisplayNames {
    /// The display's name, by the output's connector.
    connector_to_display: BTreeMap<String, String>,
}

impl DisplayNames {
    /// Returns what a display of `make` and `model` is called; none for one
    /// that does not say both.
    #[must_use]
    pub fn name_of(make: &str, model: &str) -> Option<String> {
        (!make.is_empty() && !model.is_empty()).then(|| format!("{make} {model}"))
    }

    /// Returns those of `outputs`.
    #[must_use]
    pub fn of(outputs: &[OutputDescription]) -> Self {
        let mut names = Self::default();
        for output in outputs {
            if let Some(display) = Self::name_of(&output.make, &output.model) {
                names.insert(&output.connector, display);
            }
        }
        names
    }

    /// Notes that the display on the output `connector` is called `display`.
    pub fn insert(&mut self, connector: &str, display: String) {
        self.connector_to_display
            .insert(connector.to_owned(), display);
    }

    /// Returns the names of the tables the output `connector` may have, the one
    /// that wins first: its connector's, then its display's.
    pub fn tables_of<'name>(
        &'name self,
        connector: &'name str,
    ) -> impl Iterator<Item = &'name str> {
        let display = self
            .connector_to_display
            .get(connector)
            .map(String::as_str)
            .filter(|display| *display != connector);
        std::iter::once(connector).chain(display)
    }

    /// Returns the name of the table a new choice for the output `connector`
    /// goes in.
    ///
    /// It is its display's, or its connector's where the display does not say
    /// what it is, or another output has one that is the same.
    #[must_use]
    pub fn table_for_new<'name>(&'name self, connector: &'name str) -> &'name str {
        self.connector_to_display
            .get(connector)
            .filter(|display| self.connectors_of(display).count() == 1)
            .map_or(connector, String::as_str)
    }

    /// Returns the connector of each output whose display is called `display`.
    pub fn connectors_of<'name>(
        &'name self,
        display: &'name str,
    ) -> impl Iterator<Item = &'name str> {
        self.connector_to_display
            .iter()
            .filter(move |(_, name)| *name == display)
            .map(|(connector, _)| connector.as_str())
    }
}

#[cfg(test)]
mod tests {
    use rstest::rstest;

    use super::*;

    /// Two displays that are the same, one that is not, and one that does not
    /// say what it is.
    fn names() -> DisplayNames {
        let mut names = DisplayNames::default();
        for (connector, make, model) in [
            ("DP-1", "Dell", "U2720Q"),
            ("DP-2", "Dell", "U2720Q"),
            ("HDMI-A-1", "Acme", "TV"),
            ("DP-4", "Acme", ""),
        ] {
            if let Some(display) = DisplayNames::name_of(make, model) {
                names.insert(connector, display);
            }
        }
        names
    }

    #[rstest]
    #[case::one_of_its_kind("HDMI-A-1", &["HDMI-A-1", "Acme TV"], "Acme TV")]
    #[case::one_of_two_the_same("DP-2", &["DP-2", "Dell U2720Q"], "DP-2")]
    #[case::one_saying_no_model("DP-4", &["DP-4"], "DP-4")]
    #[case::a_display_by_its_name("Acme TV", &["Acme TV"], "Acme TV")]
    #[case::one_not_connected("DP-9", &["DP-9"], "DP-9")]
    fn an_outputs_tables_are_its_connectors_then_its_displays(
        #[case] connector: &str,
        #[case] tables: &[&str],
        #[case] for_new: &str,
    ) {
        let names = names();
        assert_eq!(names.tables_of(connector).collect::<Vec<_>>(), tables);
        assert_eq!(names.table_for_new(connector), for_new);
    }
}
