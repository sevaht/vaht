//! Which connected output is which: how `outputs.toml` names an output, which
//! output each entry of a profile sets up, and how a saved profile names them.
//!
//! An output is found by what its display is wherever it can be, so that a
//! profile is right on another connector, and on another computer, and so that
//! another computer's built-in screen is not taken for this one's.

use std::fmt;

use toml_edit::InlineTable;
use vaht_ipc::{DisplayNames, OutputKey};

use super::OutputProfile;

/// Which outputs an entry is for: every field given must be the output's.
#[derive(Debug, Clone, PartialEq, Eq, serde::Deserialize, schemars::JsonSchema)]
#[serde(try_from = "RawOutputMatcher")]
pub(crate) struct OutputMatcher {
    /// The connector's name, such as `HDMI-A-1`.
    connector: Option<String>,
    /// The display's manufacturer, as its EDID gives it.
    make: Option<String>,
    /// The display's model.
    model: Option<String>,
    /// The display's serial number.
    serial: Option<String>,
}

/// An [`OutputMatcher`] as written, before it is checked to say something.
#[derive(Debug, serde::Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
struct RawOutputMatcher {
    /// See [`OutputMatcher::connector`].
    connector: Option<String>,
    /// See [`OutputMatcher::make`].
    make: Option<String>,
    /// See [`OutputMatcher::model`].
    model: Option<String>,
    /// See [`OutputMatcher::serial`].
    serial: Option<String>,
}

/// What identifies an output: its connector, and the display's make,
/// model and serial number.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct OutputIdentity<'output> {
    /// The connector's name.
    pub(crate) connector: &'output str,
    /// The display's manufacturer.
    pub(crate) make: &'output str,
    /// The display's model.
    pub(crate) model: &'output str,
    /// The display's serial number.
    pub(crate) serial: &'output str,
}

/// What identifies an output, owned: see [`OutputIdentity`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct OwnedIdentity {
    /// The connector's name.
    pub(crate) connector: String,
    /// The display's manufacturer.
    pub(crate) make: String,
    /// The display's model.
    pub(crate) model: String,
    /// The display's serial number.
    pub(crate) serial: String,
}

impl OwnedIdentity {
    /// Returns `identity`, owned.
    fn of(identity: OutputIdentity<'_>) -> Self {
        Self {
            connector: identity.connector.to_owned(),
            make: identity.make.to_owned(),
            model: identity.model.to_owned(),
            serial: identity.serial.to_owned(),
        }
    }

    /// Returns it borrowed, as a matcher takes it.
    pub(crate) fn as_identity(&self) -> OutputIdentity<'_> {
        OutputIdentity {
            connector: &self.connector,
            make: &self.make,
            model: &self.model,
            serial: &self.serial,
        }
    }
}

/// How closely a matcher says which output it is for, the closer the greater.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
struct Precision {
    /// Whether it names the connector, which only one output can have.
    names_connector: bool,
    /// How much it says of the display.
    display_parts: usize,
}

/// How a saved profile names each connected output.
#[derive(Debug, Clone)]
pub(crate) struct OutputMatches(Vec<OutputMatch>);

/// How a saved profile names one connected output.
#[derive(Debug, Clone)]
struct OutputMatch {
    /// What it is.
    identity: OwnedIdentity,
    /// The display, as a matcher giving its make and model says it.
    ///
    /// None for one that does not say what it is.
    display: Option<String>,
    /// What the profile finds it by.
    matcher: OutputMatcher,
}

impl OutputMatches {
    /// Returns how `profile` names the `connected` outputs; without one, how a
    /// new profile does.
    ///
    /// One the profile names already is named as it does.
    pub(crate) fn of(connected: &[OutputIdentity<'_>], profile: Option<&OutputProfile>) -> Self {
        let named = profile.map_or_else(Vec::new, |profile| profile.named_outputs(connected));
        Self(
            connected
                .iter()
                .map(|output| OutputMatch {
                    identity: OwnedIdentity::of(*output),
                    display: DisplayNames::name_of(output.make, output.model),
                    matcher: named.iter().find(|(_, found)| found == output).map_or_else(
                        || OutputMatcher::for_output(*output, connected),
                        |(matcher, _)| (*matcher).clone(),
                    ),
                })
                .collect(),
        )
    }

    /// Returns what the output on `connector` is found by.
    ///
    /// That is the connector itself for one not connected.
    pub(crate) fn of_connector(&self, connector: &str) -> OutputMatcher {
        self.0
            .iter()
            .find(|output| output.identity.connector == connector)
            .map_or_else(
                || OutputMatcher::for_connector(connector),
                |output| output.matcher.clone(),
            )
    }

    /// Returns what the output a person calls `name` is found by, if it is
    /// connected: its connector, or what its display is.
    pub(crate) fn named(&self, name: &str) -> Option<OutputMatcher> {
        self.0
            .iter()
            .find(|output| {
                output.identity.connector == name
                    || output.matcher.to_string() == name
                    || output.display.as_deref() == Some(name)
            })
            .map(|output| output.matcher.clone())
    }

    /// Returns what the output on `connector` is found by as `key` says, if it
    /// is connected.
    pub(crate) fn by(&self, connector: &str, key: OutputKey) -> Option<OutputMatcher> {
        let connected = self.identities();
        let output = connected
            .iter()
            .find(|output| output.connector == connector)?;
        Some(match key {
            OutputKey::Display => OutputMatcher::for_output(*output, &connected),
            OutputKey::Connector => OutputMatcher::for_connector(connector),
        })
    }

    /// Returns the connected outputs.
    pub(crate) fn identities(&self) -> Vec<OutputIdentity<'_>> {
        self.0
            .iter()
            .map(|output| output.identity.as_identity())
            .collect()
    }
}

impl fmt::Display for OutputMatcher {
    /// What the matcher is of, for a person: the display, its connector, or
    /// the display on its connector, as it gives them.
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let display: Vec<&str> = [&self.make, &self.model, &self.serial]
            .into_iter()
            .filter_map(|part| part.as_deref())
            .collect();
        let display = display.join(" ");
        match &self.connector {
            Some(connector) if display.is_empty() => formatter.write_str(connector),
            Some(connector) => write!(formatter, "{display} on {connector}"),
            None => formatter.write_str(&display),
        }
    }
}

impl OutputMatcher {
    /// Returns the matcher of whatever is on `connector`.
    pub(crate) fn for_connector(connector: &str) -> Self {
        Self {
            connector: Some(connector.to_owned()),
            make: None,
            model: None,
            serial: None,
        }
    }

    /// Returns the matcher a saved profile finds `output`, one of `connected`,
    /// by.
    ///
    /// It is the display's make and model, on any connector. The connector is
    /// added where another connected display is the same, and is all there is
    /// for one that does not say what it is. The serial number is left out: it
    /// is the owner's business, and the file may be published.
    fn for_output(output: OutputIdentity<'_>, connected: &[OutputIdentity<'_>]) -> Self {
        if output.make.is_empty() || output.model.is_empty() {
            return Self::for_connector(output.connector);
        }
        let is_one_of_several = connected.iter().any(|other| {
            other.connector != output.connector
                && other.make == output.make
                && other.model == output.model
        });
        Self {
            connector: is_one_of_several.then(|| output.connector.to_owned()),
            make: Some(output.make.to_owned()),
            model: Some(output.model.to_owned()),
            serial: None,
        }
    }

    /// Returns the name of the table of an output it finds, in what one output
    /// is given: its connector's if it names one, else its display's.
    ///
    /// It is what it is for a person where it says too little for either.
    pub(crate) fn table(&self) -> String {
        let part = |part: &Option<String>| part.clone().unwrap_or_default();
        self.connector
            .clone()
            .or_else(|| DisplayNames::name_of(&part(&self.make), &part(&self.model)))
            .unwrap_or_else(|| self.to_string())
    }

    /// Returns the connector it names if that is all it says, whatever display
    /// is on it.
    pub(crate) fn connector_alone(&self) -> Option<&str> {
        self.connector
            .as_deref()
            .filter(|_| self.precision().display_parts == 0)
    }

    /// Returns it as a file writes it.
    pub(crate) fn to_written(&self) -> InlineTable {
        [
            ("connector", &self.connector),
            ("make", &self.make),
            ("model", &self.model),
            ("serial", &self.serial),
        ]
        .into_iter()
        .filter_map(|(key, given)| Some((key, given.as_deref()?)))
        .collect()
    }

    /// Returns which of `connected` each of `matchers` is, no output being two
    /// of them.
    ///
    /// Of two displays that are the same, one is thus each of two entries for
    /// such a display. The entries saying most choose first, so that one naming
    /// a connector gets that one; of those saying as much, the first written.
    pub(crate) fn assign<'output>(
        matchers: &[&Self],
        connected: &[OutputIdentity<'output>],
    ) -> Vec<Option<OutputIdentity<'output>>> {
        let mut choosing: Vec<usize> = (0..matchers.len()).collect();
        choosing.sort_by_key(|&index| std::cmp::Reverse(matchers[index].precision()));
        let mut assigned = vec![None; matchers.len()];
        for index in choosing {
            assigned[index] = connected
                .iter()
                .find(|output| {
                    matchers[index].matches(**output) && !assigned.contains(&Some(**output))
                })
                .copied();
        }
        assigned
    }

    /// Returns how closely it says which output it is for, to compare.
    fn precision(&self) -> Precision {
        let display = [&self.make, &self.model, &self.serial];
        Precision {
            names_connector: self.connector.is_some(),
            display_parts: display.into_iter().flatten().count(),
        }
    }

    /// Returns the matcher `written` says, as a file writes it (`{ connector =
    /// "DP-2" }`), if it is one.
    pub(crate) fn of_written(written: &InlineTable) -> Option<Self> {
        /// A document holding only the matcher.
        #[derive(serde::Deserialize)]
        struct Written {
            /// The matcher.
            matcher: OutputMatcher,
        }
        // Without the line it may be on in a list, and a comment there.
        let mut written = written.clone();
        written.decor_mut().clear();
        toml::from_str::<Written>(&format!("matcher = {written}"))
            .ok()
            .map(|written| written.matcher)
    }

    /// Returns whether `output` has every field this matcher gives.
    pub(crate) fn matches(&self, output: OutputIdentity<'_>) -> bool {
        let agrees = |wanted: &Option<String>, actual: &str| {
            wanted.as_deref().is_none_or(|wanted| wanted == actual)
        };
        agrees(&self.connector, output.connector)
            && agrees(&self.make, output.make)
            && agrees(&self.model, output.model)
            && agrees(&self.serial, output.serial)
    }
}

impl TryFrom<RawOutputMatcher> for OutputMatcher {
    type Error = &'static str;

    fn try_from(raw: RawOutputMatcher) -> Result<Self, Self::Error> {
        let RawOutputMatcher {
            connector,
            make,
            model,
            serial,
        } = raw;
        if connector.is_none() && make.is_none() && model.is_none() && serial.is_none() {
            return Err("a match needs a connector, or a make, model or serial");
        }
        Ok(Self {
            connector,
            make,
            model,
            serial,
        })
    }
}

#[cfg(test)]
mod tests {
    use rstest::rstest;

    use super::*;

    /// The display `make` `model` on `connector`, with a serial number.
    const fn display<'output>(
        connector: &'output str,
        make: &'output str,
        model: &'output str,
    ) -> OutputIdentity<'output> {
        OutputIdentity {
            connector,
            make,
            model,
            serial: "G0RH16",
        }
    }

    /// Returns the matcher `text` writes.
    fn matcher(text: &str) -> OutputMatcher {
        let written: toml_edit::Value = text.parse().expect("the test's TOML is well-formed");
        written
            .as_inline_table()
            .and_then(OutputMatcher::of_written)
            .expect("the test writes a match")
    }

    /// Returns the connector each of `matchers` is assigned of two displays
    /// that are the same, `DP-1` found first, and a television.
    fn assigned(matchers: &[&str]) -> Vec<Option<&'static str>> {
        let matchers: Vec<OutputMatcher> = matchers.iter().map(|text| matcher(text)).collect();
        let connected = [
            display("DP-1", "Dell", "U2720Q"),
            display("DP-2", "Dell", "U2720Q"),
            display("HDMI-A-1", "Acme", "TV"),
        ];
        OutputMatcher::assign(&matchers.iter().collect::<Vec<_>>(), &connected)
            .into_iter()
            .map(|output| output.map(|output| output.connector))
            .collect()
    }

    #[rstest]
    #[case::each_of_two_the_same(
        &["{ make = \"Dell\" }", "{ make = \"Dell\" }", "{ make = \"Dell\" }"],
        &[Some("DP-1"), Some("DP-2"), None]
    )]
    #[case::one_naming_its_connector_chooses_first(
        &["{ make = \"Dell\", model = \"U2720Q\" }", "{ connector = \"DP-1\" }"],
        &[Some("DP-2"), Some("DP-1")]
    )]
    #[case::then_the_one_saying_most(
        &["{ make = \"Dell\" }", "{ make = \"Dell\", model = \"U2720Q\" }"],
        &[Some("DP-2"), Some("DP-1")]
    )]
    #[case::a_connector_with_another_display(
        &["{ connector = \"DP-1\", make = \"Acme\" }"],
        &[None]
    )]
    fn an_output_is_only_one_of_the_entries(
        #[case] matchers: &[&str],
        #[case] expected: &[Option<&str>],
    ) {
        assert_eq!(assigned(matchers), expected);
    }

    #[rstest]
    #[case::a_display(
        "{ make = \"Dell\", model = \"U2720Q\", serial = \"1\" }",
        "Dell U2720Q"
    )]
    #[case::a_display_on_its_connector(
        "{ connector = \"DP-3\", make = \"Dell\", model = \"U2720Q\" }",
        "DP-3"
    )]
    #[case::only_a_make("{ make = \"Dell\" }", "Dell")]
    fn what_an_output_is_given_is_in_the_table_of_its_connector_or_display(
        #[case] written: &str,
        #[case] table: &str,
    ) {
        assert_eq!(matcher(written).table(), table);
    }

    #[rstest]
    #[case::any_connector(
        display("DP-2", "Dell", "U2720Q"),
        "{ make = \"Dell\", model = \"U2720Q\" }"
    )]
    #[case::one_of_two_the_same(
        display("DP-3", "Acme", "TV"),
        "{ connector = \"DP-3\", make = \"Acme\", model = \"TV\" }"
    )]
    #[case::one_saying_no_model(display("DP-4", "Acme", ""), "{ connector = \"DP-4\" }")]
    fn a_new_profile_finds_an_output_by_its_display_and_never_its_serial(
        #[case] output: OutputIdentity<'_>,
        #[case] written: &str,
    ) {
        let connected = [output, display("HDMI-A-1", "Acme", "TV")];
        let found_by = OutputMatches::of(&connected, None).of_connector(output.connector);
        assert_eq!(found_by, matcher(written));
        assert_eq!(found_by.to_written().to_string(), written);
        for name in [output.connector, &found_by.to_string()] {
            let named = OutputMatches::of(&connected, None).named(name);
            assert_eq!(named.as_ref(), Some(&found_by), "{name}");
        }
    }
}
