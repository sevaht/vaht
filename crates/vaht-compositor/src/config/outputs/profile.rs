//! `outputs.toml`'s output profiles and hooks (02 §9): av-output-switcher's
//! video half.
//!
//! A `[[profile]]` is a whole layout: the outputs it lists, each set up as
//! an `[[output]]` entry would be, with every other output off. One is
//! applied by name or by cycling, or by itself when the outputs its
//! `when_connected` lists are there; the hooks are told.

use vaht_ipc::{
    Computers, Interface, Look, ProfileDescription, ProfileFields, ProfileOutput, Wallpapers,
};

use super::{
    OutputEntry, OutputIdentity, OutputMatcher, OutputMatches, OutputScale, OutputTransform,
};

/// One `[[profile]]`.
#[derive(Debug, Clone, PartialEq, serde::Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub(crate) struct OutputProfile {
    /// Its name, which `apply-profile` takes.
    name: String,
    /// The computers it is for, by alias or host name; on others it is not
    /// used. Any computer without.
    #[serde(default)]
    computers: Option<Computers>,
    /// The outputs whose being connected applies it by itself; never
    /// without any. When several profiles qualify, the one listing the
    /// most outputs wins.
    #[serde(default)]
    when_connected: Vec<OutputMatcher>,
    /// The outputs that can be primary, in order: the first one on is,
    /// and `cycle-primary-output` steps through them.
    #[serde(default)]
    primary: Vec<OutputMatcher>,
    /// Whether `cycle-profile` stops at it; `false` leaves it to be applied
    /// by name (menus list it) or by itself.
    #[serde(default = "OutputProfile::cycles_by_default")]
    cycle: bool,
    /// The outputs it turns on and how; the rest are off.
    outputs: Vec<OutputEntry>,
    /// The audio sinks it prefers, as regular expressions on their names,
    /// best first. `vaht-audio` reads them, to set the default sink when vaht
    /// runs it as the profile is applied, and to cycle among them.
    #[serde(default)]
    audio: Vec<String>,
    /// How the outputs look while it is in use, in place of what the
    /// settings say.
    #[serde(default)]
    look: Option<Look>,
    /// The wallpapers while it is in use, in place of the settings'.
    #[serde(default)]
    wallpaper: Option<Wallpapers>,
    /// Which interface variant shows where while it is in use, in place of what
    /// the settings say of it.
    #[serde(default)]
    interface: Option<Interface>,
}

/// `outputs.toml`'s `[hooks]`: commands run when outputs change, each
/// given what changed as its one argument.
#[derive(Debug, Clone, PartialEq, Eq, Default, serde::Deserialize, schemars::JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub(crate) struct OutputHooks {
    /// Run after a profile is applied, with its name.
    pub(crate) profile_applied: Option<String>,
    /// Run after the primary output changes, with its connector.
    pub(crate) primary_output_changed: Option<String>,
}

impl OutputProfile {
    /// Returns whether a profile that does not say is one `cycle-profile`
    /// stops at.
    const fn cycles_by_default() -> bool {
        true
    }

    /// Returns whether `cycle-profile` stops at it.
    pub(crate) const fn is_cycled(&self) -> bool {
        self.cycle
    }

    /// Describes it for IPC, with `connected` the outputs there are and
    /// `is_applied` whether it is the one applied.
    pub(crate) fn describe(
        &self,
        connected: &[OutputIdentity<'_>],
        is_applied: bool,
    ) -> ProfileDescription {
        let missing = self
            .assigned(connected)
            .into_iter()
            .filter(|(_, output)| output.is_none())
            .map(|(entry, _)| entry.matcher.to_string())
            .collect();
        ProfileDescription {
            name: self.name.clone(),
            fields: ProfileFields {
                computers: self.computers.clone(),
                is_cycled: self.cycle,
                when_connected: self
                    .when_connected
                    .iter()
                    .map(OutputMatcher::to_string)
                    .collect(),
                by_connector: self
                    .outputs
                    .iter()
                    .filter_map(|entry| entry.matcher.connector_alone())
                    .map(str::to_owned)
                    .collect(),
                audio: self.audio.clone(),
                look: self.look.clone(),
                wallpaper: self.wallpaper.clone().map(Box::new),
                interface: self.interface.clone().map(Box::new),
            },
            missing,
            is_applied,
            layout: self.layout(connected),
        }
    }

    /// Returns how it sets the outputs up, with `connected` the outputs there
    /// are.
    ///
    /// That is each entry of its `outputs`, then each connected output it
    /// turns off.
    fn layout(&self, connected: &[OutputIdentity<'_>]) -> Vec<ProfileOutput> {
        let assigned = self.assigned(connected);
        let on: Vec<OutputIdentity<'_>> = assigned
            .iter()
            .filter(|(entry, _)| entry.enabled)
            .filter_map(|(_, output)| *output)
            .collect();
        let primary = self
            .primary_candidates(&on)
            .first()
            .map(|identity| identity.connector);
        let mut layout: Vec<ProfileOutput> = assigned
            .iter()
            .enumerate()
            .map(|(index, (entry, output))| {
                let connector = output.map(|identity| identity.connector);
                ProfileOutput {
                    entry: Some(index),
                    label: entry.matcher.to_string(),
                    table: entry.matcher.table(),
                    connector: connector.map(str::to_owned),
                    is_enabled: entry.enabled,
                    mode: entry.mode,
                    position: entry.position,
                    scale: entry.scale.map_or(1.0, OutputScale::get),
                    transform: entry.transform,
                    is_primary: match primary {
                        Some(primary) => connector == Some(primary),
                        None => entry.primary,
                    },
                }
            })
            .collect();
        let matches = OutputMatches::of(connected, Some(self));
        for output in connected {
            if !assigned.iter().any(|(_, found)| *found == Some(*output)) {
                let found_by = matches.of_connector(output.connector);
                layout.push(ProfileOutput {
                    entry: None,
                    label: found_by.to_string(),
                    table: found_by.table(),
                    connector: Some(output.connector.to_owned()),
                    is_enabled: false,
                    mode: None,
                    position: None,
                    scale: 1.0,
                    transform: OutputTransform::Normal,
                    is_primary: false,
                });
            }
        }
        layout
    }

    /// Returns the computers it is for; none if it is for any.
    pub(crate) const fn computers(&self) -> Option<&Computers> {
        self.computers.as_ref()
    }

    /// Returns how the outputs look while it is in use, if it says.
    pub(crate) const fn look(&self) -> Option<&Look> {
        self.look.as_ref()
    }

    /// Returns the wallpapers while it is in use, if it says.
    pub(crate) const fn wallpaper(&self) -> Option<&Wallpapers> {
        self.wallpaper.as_ref()
    }

    /// Returns which interface variant shows where while it is in use, if it
    /// says.
    pub(crate) const fn interface(&self) -> Option<&Interface> {
        self.interface.as_ref()
    }

    /// Returns whether it prefers any audio sink.
    pub(crate) fn has_audio(&self) -> bool {
        !self.audio.is_empty()
    }

    /// Reads the profile `written` says, as a file writes it.
    ///
    /// # Errors
    ///
    /// Returns what vaht cannot apply of it.
    pub(crate) fn of_written(written: &toml_edit::Table) -> Result<Self, String> {
        let text = toml_edit::DocumentMut::from(written.clone()).to_string();
        toml::from_str(&text).map_err(|error| error.message().to_owned())
    }

    /// Returns its name.
    pub(crate) fn name(&self) -> &str {
        &self.name
    }

    /// Returns each output it lists, with the one of `connected` it is, if it
    /// is there.
    fn assigned<'output>(
        &self,
        connected: &[OutputIdentity<'output>],
    ) -> Vec<(&OutputEntry, Option<OutputIdentity<'output>>)> {
        let matchers: Vec<&OutputMatcher> =
            self.outputs.iter().map(|entry| &entry.matcher).collect();
        self.outputs
            .iter()
            .zip(OutputMatcher::assign(&matchers, connected))
            .collect()
    }

    /// Returns the outputs of `connected` it names, each with the first matcher
    /// that does: of the outputs it lists, then of those that apply it.
    pub(super) fn named_outputs<'output>(
        &self,
        connected: &[OutputIdentity<'output>],
    ) -> Vec<(&OutputMatcher, OutputIdentity<'output>)> {
        let listed = self
            .assigned(connected)
            .into_iter()
            .map(|(entry, output)| (&entry.matcher, output));
        let applying: Vec<&OutputMatcher> = self.when_connected.iter().collect();
        let found = OutputMatcher::assign(&applying, connected);
        listed
            .chain(applying.into_iter().zip(found))
            .filter_map(|(matcher, output)| Some((matcher, output?)))
            .collect()
    }

    /// Returns the entry `output`, one of `connected`, follows while this
    /// profile is applied; none if the profile turns it off.
    pub(crate) fn entry_for(
        &self,
        output: OutputIdentity<'_>,
        connected: &[OutputIdentity<'_>],
    ) -> Option<&OutputEntry> {
        self.assigned(connected)
            .into_iter()
            .find(|(_, found)| *found == Some(output))
            .map(|(entry, _)| entry)
    }

    /// Returns whether every output it lists is among `connected`.
    pub(crate) fn fits(&self, connected: &[OutputIdentity<'_>]) -> bool {
        self.assigned(connected)
            .iter()
            .all(|(_, output)| output.is_some())
    }

    /// Returns how many outputs its `when_connected` lists, if all of them are
    /// among `connected`.
    ///
    /// It is none if it lists none or one is missing.
    pub(crate) fn connected_match(&self, connected: &[OutputIdentity<'_>]) -> Option<usize> {
        let listed: Vec<&OutputMatcher> = self.when_connected.iter().collect();
        let is_all_there = !listed.is_empty()
            && OutputMatcher::assign(&listed, connected)
                .iter()
                .all(Option::is_some);
        is_all_there.then_some(listed.len())
    }

    /// Returns the outputs of `on` that can be primary, in this profile's
    /// order.
    pub(crate) fn primary_candidates<'output>(
        &self,
        on: &[OutputIdentity<'output>],
    ) -> Vec<OutputIdentity<'output>> {
        let listed: Vec<&OutputMatcher> = self.primary.iter().collect();
        OutputMatcher::assign(&listed, on)
            .into_iter()
            .flatten()
            .collect()
    }
}
