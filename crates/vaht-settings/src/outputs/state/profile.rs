//! What the Profile tab decides: the selected profile's cycle, whether it
//! applies itself, its audio sinks and what it carries.

use vaht_audio::{Sink, select};
use vaht_ipc::{OutputKey, ProfileFields};
use vaht_settings_model::outputs::summary::{self, SummaryLine};
use vaht_settings_model::outputs::{Carry, Part};

use super::Outputs;
use crate::outputs::link::{Command, Link};

/// What a pattern finds among the sinks there are.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct PatternFinds {
    /// What to say of it.
    pub(crate) says: String,
    /// The sink it would get now.
    pub(crate) picked: Option<String>,
    /// Whether it finds exactly one, as a pattern should.
    pub(crate) is_one: bool,
}

impl PatternFinds {
    /// Returns what `pattern` finds among `sinks`.
    pub(crate) fn of(pattern: &str, sinks: &[Sink]) -> Self {
        if pattern.trim().is_empty() {
            return Self {
                says: "type a regular expression; a blank line is not saved".to_owned(),
                picked: None,
                is_one: false,
            };
        }
        let Ok(found) = select::matching(sinks, pattern) else {
            return Self {
                says: "not a valid regular expression".to_owned(),
                picked: None,
                is_one: false,
            };
        };
        let says = match found.as_slice() {
            [] => "matches no device now".to_owned(),
            [one] => format!("matches {}", one.description),
            several => format!(
                "matches {} devices, and the first is used: {}",
                several.len(),
                several
                    .iter()
                    .map(|sink| sink.description.as_str())
                    .collect::<Vec<_>>()
                    .join(", ")
            ),
        };
        Self {
            says,
            picked: found.first().map(|sink| sink.name.clone()),
            is_one: found.len() == 1,
        }
    }
}

impl<L: Link> Outputs<L> {
    /// Changes what the selected profile says through `edit`.
    pub(crate) fn edit_fields(&mut self, edit: impl FnOnce(&mut ProfileFields)) {
        let mut fields = self.model.fields();
        edit(&mut fields);
        if fields != self.model.fields() {
            self.model.set_fields(fields);
        }
    }

    /// Has the selected profile wait for the output `name` to be connected
    /// before it applies by itself, or not.
    pub(crate) fn set_connection(&mut self, name: &str, is_listed: bool) {
        self.edit_fields(|fields| {
            fields.when_connected.retain(|listed| listed != name);
            if is_listed {
                fields.when_connected.push(name.to_owned());
            }
        });
    }

    /// Has the selected profile find the selected output by what `key` says.
    pub(crate) fn find_selected_by(&mut self, key: OutputKey) {
        if let Some(connector) = self.output.clone() {
            self.model.set_found_by(&connector, key);
        }
    }

    /// Returns what the output the selected profile names `name` is called: with
    /// the connector it is on, if it is connected and named otherwise.
    pub(crate) fn connection_title(&self, name: &str) -> String {
        self.model
            .selected_profile()
            .and_then(|profile| profile.layout.iter().find(|output| output.label == name))
            .and_then(|output| output.connector.as_deref())
            .filter(|connector| !name.contains(connector))
            .map_or_else(
                || name.to_owned(),
                |connector| format!("{connector} ({name})"),
            )
    }

    /// Returns whether the output `name` applies the selected profile by
    /// itself by being connected, and whether that cannot be changed: the
    /// layout turns it on, so the profile waits for it always.
    pub(crate) fn connection(&self, name: &str) -> (bool, bool) {
        let is_required = self
            .model
            .required_connections()
            .iter()
            .any(|required| required == name);
        let is_listed = is_required
            || self
                .model
                .fields()
                .when_connected
                .iter()
                .any(|listed| listed == name);
        (is_listed, is_required)
    }

    /// Moves the audio pattern at `at` down one place, past the next.
    pub(crate) fn move_pattern_down(&mut self, at: usize) {
        self.edit_fields(|fields| {
            if at + 1 < fields.audio.len() {
                fields.audio.swap(at, at + 1);
            }
        });
    }

    /// Takes the audio pattern at `at` away.
    pub(crate) fn remove_pattern(&mut self, at: usize) {
        self.edit_fields(|fields| {
            if at < fields.audio.len() {
                fields.audio.remove(at);
            }
        });
    }

    /// Adds the audio pattern `pattern`, last.
    pub(crate) fn add_pattern(&mut self, pattern: &str) {
        self.edit_fields(|fields| fields.audio.push(pattern.to_owned()));
    }

    /// Makes the audio pattern at `at` say `typed`.
    pub(crate) fn type_pattern(&mut self, at: usize, typed: &str) {
        self.edit_fields(|fields| {
            if let Some(pattern) = fields.audio.get_mut(at) {
                typed.clone_into(pattern);
            }
        });
    }

    /// Makes the sink `name` the one that sounds now.
    pub(crate) fn use_sink(&mut self, name: &str) {
        self.send(Command::UseSink(name.to_owned()));
    }

    /// Returns what the selected profile carries of `part`, a line for each
    /// choice; none if it carries none, and the outputs keep the default's.
    pub(crate) fn carried(&self, part: Part) -> Option<Vec<SummaryLine>> {
        let fields = self.model.fields();
        match part {
            Part::Style => {
                let titles = self.style_variant_titles();
                let look = fields.look.as_ref();
                look.map(|look| {
                    summary::look_lines(look, titles, |scope| self.model.scope_title(scope, look))
                })
            }
            Part::Wallpaper => fields.wallpaper.as_deref().map(|own| {
                summary::wallpaper_lines(own, |scope| self.model.scope_title(scope, own))
            }),
            Part::Interface => fields.interface.as_deref().map(|own| {
                summary::interface_lines(own, |scope| self.model.scope_title(scope, own))
            }),
        }
    }

    /// Has the selected profile carry `part` as shown, or carry none of it.
    pub(crate) fn set_carried(&mut self, part: Part, is_carried: bool) {
        self.model.set_carried(
            part,
            if is_carried {
                Carry::AsShown
            } else {
                Carry::None
            },
        );
    }
}
