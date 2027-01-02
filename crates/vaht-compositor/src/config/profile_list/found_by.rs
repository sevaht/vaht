//! What a profile finds each of its outputs by: its display, or its connector.

use std::collections::BTreeSet;

use toml_edit::{Item, Table, Value};
use vaht_ipc::OutputKey;

use super::ProfileList;
use crate::config::{OutputMatcher, OutputMatches};

/// The key of the list of the outputs a profile sets up.
const ENTRIES: &str = "outputs";

/// The key of an entry's match, which the other lists write alone.
const MATCH: &str = "match";

/// The keys of the lists of a profile that name outputs.
const LISTS: [&str; 3] = [ENTRIES, "when_connected", "primary"];

impl ProfileList<'_> {
    /// Has the profile `name` find the output `connector` by what `key` says,
    /// `matches` saying what is connected.
    ///
    /// # Errors
    ///
    /// Returns an error if there is no such profile, or the output is not one
    /// that it turns on and that is connected.
    pub(crate) fn find_by(
        &mut self,
        name: &str,
        connector: &str,
        key: OutputKey,
        matches: &OutputMatches,
    ) -> Result<(), String> {
        let table = self.table_named(name)?;
        let found_by = matches
            .by(connector, key)
            .ok_or_else(|| format!("no output is connected to {connector}"))?;
        if position(table, ENTRIES, connector, matches).is_none() {
            return Err(format!(
                "the profile {name} has no entry for the output on {connector}"
            ));
        }
        rewrite(table, connector, &found_by, matches);
        Ok(())
    }
}

/// Makes `connectors` those the profile in `table` names alone, whatever
/// display is on them, `matches` saying what is connected.
///
/// An output that is found so already, or is not and is not to be, keeps its
/// matches as written; so does one that is not connected.
pub(super) fn set_by_connector(
    table: &mut Table,
    connectors: &BTreeSet<String>,
    matches: &OutputMatches,
) {
    let now: BTreeSet<String> = matchers(table, ENTRIES)
        .iter()
        .flatten()
        .filter_map(OutputMatcher::connector_alone)
        .map(str::to_owned)
        .collect();
    for connector in now.symmetric_difference(connectors) {
        let key = if connectors.contains(connector) {
            OutputKey::Connector
        } else {
            OutputKey::Display
        };
        if let Some(found_by) = matches.by(connector, key) {
            rewrite(table, connector, &found_by, matches);
        }
    }
}

/// Returns the match each element of the list `key` of the profile in `table`
/// writes; none for one that is no match.
pub(super) fn matchers(table: &Table, key: &str) -> Vec<Option<OutputMatcher>> {
    table
        .get(key)
        .and_then(Item::as_array)
        .into_iter()
        .flatten()
        .map(|element| {
            let element = element.as_inline_table()?;
            let matcher = element
                .get(MATCH)
                .map_or(Some(element), Value::as_inline_table);
            OutputMatcher::of_written(matcher?)
        })
        .collect()
}

/// Returns which element of the list `key` of the profile in `table` is the
/// output on `connector`, if one is.
fn position(table: &Table, key: &str, connector: &str, matches: &OutputMatches) -> Option<usize> {
    let written = matchers(table, key);
    let (places, written): (Vec<usize>, Vec<&OutputMatcher>) = written
        .iter()
        .enumerate()
        .filter_map(|(place, matcher)| Some((place, matcher.as_ref()?)))
        .unzip();
    OutputMatcher::assign(&written, &matches.identities())
        .iter()
        .position(|output| output.is_some_and(|output| output.connector == connector))
        .map(|found| places[found])
}

/// Writes `found_by` as the match of the output on `connector`, wherever the
/// profile in `table` names it.
fn rewrite(table: &mut Table, connector: &str, found_by: &OutputMatcher, matches: &OutputMatches) {
    for key in LISTS {
        let Some(place) = position(table, key, connector, matches) else {
            continue;
        };
        let element = table
            .get_mut(key)
            .and_then(Item::as_array_mut)
            .and_then(|list| list.get_mut(place));
        let written = match element {
            Some(Value::InlineTable(entry)) if entry.contains_key(MATCH) => entry.get_mut(MATCH),
            element => element,
        };
        if let Some(written) = written {
            // The spacing and comments around it stay.
            let decor = written.decor().clone();
            *written = found_by.to_written().into();
            *written.decor_mut() = decor;
        }
    }
}

#[cfg(test)]
mod tests {
    use rstest::rstest;
    use toml_edit::DocumentMut;

    use super::*;
    use crate::config::OutputIdentity;

    /// A profile for a display on DP-2, and a connector with nothing on it.
    const BY_DISPLAY: &str = "\
[[profile]]
name = \"desk\"
when_connected = [{ make = \"Dell\", model = \"U2720Q\" }]
primary = [
    { make = \"Dell\", model = \"U2720Q\" }, # The good one.
    { connector = \"HDMI-A-1\" },
]
outputs = [
    { match = { make = \"Dell\", model = \"U2720Q\" }, vrr = \"on\" },
    { match = { connector = \"HDMI-A-1\" } },
]
";

    /// The match of the display on DP-2.
    const DISPLAY: &str = "{ make = \"Dell\", model = \"U2720Q\" }";

    /// The match of the connector it is on.
    const CONNECTOR: &str = "{ connector = \"DP-2\" }";

    /// Returns what is connected: a display on DP-2.
    fn connected() -> OutputMatches {
        OutputMatches::of(
            &[OutputIdentity {
                connector: "DP-2",
                make: "Dell",
                model: "U2720Q",
                serial: "G0RH16",
            }],
            None,
        )
    }

    /// Returns `text` after `change` to its profiles.
    fn changed(text: &str, change: impl FnOnce(&mut ProfileList<'_>)) -> String {
        let mut document: DocumentMut = text.parse().expect("the test's TOML is well-formed");
        change(&mut ProfileList::of(&mut document).expect("the test's file has profiles"));
        document.to_string()
    }

    /// Returns `text` with the connectors `names` those its profile names alone.
    fn by_connector(text: &str, names: &[&str]) -> String {
        let names = names.iter().map(|&name| name.to_owned()).collect();
        changed(text, |profiles| {
            let table = profiles.table_named("desk").expect("the file has it");
            set_by_connector(table, &names, &connected());
        })
    }

    #[test]
    fn an_output_is_found_by_its_connector_and_by_its_display_again() {
        let text = by_connector(BY_DISPLAY, &["DP-2", "HDMI-A-1"]);
        assert_eq!(
            text,
            BY_DISPLAY.replace(DISPLAY, CONNECTOR),
            "in every list, and nothing else is changed"
        );
        assert_eq!(by_connector(&text, &["HDMI-A-1"]), BY_DISPLAY);
    }

    #[test]
    fn what_is_found_so_already_or_is_not_connected_stays_as_written() {
        assert_eq!(by_connector(BY_DISPLAY, &["HDMI-A-1"]), BY_DISPLAY);
        assert_eq!(
            by_connector(BY_DISPLAY, &[]),
            BY_DISPLAY,
            "no display there"
        );
        let mixed = BY_DISPLAY.replacen(DISPLAY, CONNECTOR, 1);
        assert_eq!(
            by_connector(&mixed, &["HDMI-A-1"]),
            mixed,
            "the entry is by its display"
        );
    }

    #[rstest]
    #[case::not_connected("desk", "HDMI-A-1", "no output is connected")]
    #[case::no_such_profile("sofa", "DP-2", "no profile called sofa")]
    fn what_cannot_be_found_otherwise_is_explained(
        #[case] profile: &str,
        #[case] connector: &str,
        #[case] expected: &str,
    ) {
        let text = changed(BY_DISPLAY, |profiles| {
            let error = profiles
                .find_by(profile, connector, OutputKey::Display, &connected())
                .expect_err(expected);
            assert!(error.contains(expected), "{error}");
        });
        assert_eq!(text, BY_DISPLAY);
    }
}
