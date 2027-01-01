//! Whether a profile applies by itself.
//!
//! Vaht applies, of the profiles for this computer whose `when_connected`
//! outputs are all connected, the one listing most; on a tie one naming this
//! computer, then the first written.

use vaht_ipc::ProfileDescription;

use super::OutputsWindow;

/// Whether the selected profile applies by itself with the outputs connected
/// now.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AutoApply {
    /// It lists no outputs: it is applied only when asked.
    WhenAsked,
    /// It is for other computers, and not applied on this one.
    Elsewhere,
    /// Not every output it lists is connected now.
    NotConnected,
    /// It would apply by itself now.
    Applies,
    /// Another applies by itself instead.
    Outranked {
        /// The profile that applies.
        by: String,
        /// Why it wins.
        reason: Outranking,
    },
}

/// Why one profile applies by itself instead of another whose outputs are
/// connected too.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Outranking {
    /// It lists more outputs.
    ListsMore,
    /// It lists as many, and names this computer.
    NamesThisComputer,
    /// It lists as many, and is written first.
    WrittenFirst,
}

/// How a profile whose outputs are connected ranks: the highest applies, the
/// first written of those as high.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
struct Rank {
    /// How many outputs it lists.
    listed: usize,
    /// Whether it names this computer, being for some only.
    names_this_computer: bool,
}

impl OutputsWindow {
    /// Returns the outputs the selected profile can be applied by.
    ///
    /// Those it sets up (connected or not, and the connected ones it turns
    /// off), then any other it lists; each as its match names it.
    #[must_use]
    pub fn connection_choices(&self) -> Vec<String> {
        let Some(profile) = self.selected_profile() else {
            return Vec::new();
        };
        let mut names: Vec<String> = self
            .layout_shown(profile)
            .into_iter()
            .map(|output| output.label)
            .collect();
        for name in self.fields().when_connected {
            if !names.contains(&name) {
                names.push(name);
            }
        }
        names
    }

    /// Returns the outputs the selected profile, as arranged, turns on, each as
    /// its match names it.
    ///
    /// It cannot be applied without them, so they are always among those it
    /// applies by itself for.
    #[must_use]
    pub fn required_connections(&self) -> Vec<String> {
        let Some(profile) = self.selected_profile() else {
            return Vec::new();
        };
        profile
            .layout
            .iter()
            .filter(|output| {
                // A connected output is as it is being arranged now.
                output
                    .connector
                    .as_deref()
                    .and_then(|connector| self.arranged.output(connector))
                    .map_or(output.is_enabled, |arranged| arranged.setup.is_enabled)
            })
            .map(|output| output.label.clone())
            .collect()
    }

    /// Returns whether the selected profile, as shown, applies by itself
    /// with the outputs connected now; none with no profile selected.
    #[must_use]
    pub fn auto_apply(&self) -> Option<AutoApply> {
        let selected = self.selected_profile()?;
        let listed = |profile: &ProfileDescription| {
            if profile.name == selected.name {
                self.fields().when_connected
            } else {
                profile.fields.when_connected.clone()
            }
        };
        let computers = |profile: &ProfileDescription| {
            if profile.name == selected.name {
                self.fields().computers
            } else {
                profile.fields.computers.clone()
            }
        };
        let own = listed(selected);
        if own.is_empty() {
            return Some(AutoApply::WhenAsked);
        }
        if !self.computer().uses(computers(selected).as_ref()) {
            return Some(AutoApply::Elsewhere);
        }
        if !own.iter().all(|name| self.is_connected(selected, name)) {
            return Some(AutoApply::NotConnected);
        }
        let own_rank = Rank {
            listed: own.len(),
            names_this_computer: computers(selected).is_some(),
        };
        let mut winner: Option<(&ProfileDescription, Rank)> = None;
        for profile in &self.profiles {
            let names = listed(profile);
            let computers = computers(profile);
            let is_ready = !names.is_empty()
                && self.computer().uses(computers.as_ref())
                && names.iter().all(|name| self.is_connected(profile, name));
            let rank = Rank {
                listed: names.len(),
                names_this_computer: computers.is_some(),
            };
            if is_ready && winner.is_none_or(|(_, best)| rank > best) {
                winner = Some((profile, rank));
            }
        }
        Some(match winner {
            Some((profile, _)) if profile.name == selected.name => AutoApply::Applies,
            Some((profile, rank)) => AutoApply::Outranked {
                by: profile.name.clone(),
                reason: if rank.listed > own_rank.listed {
                    Outranking::ListsMore
                } else if rank.names_this_computer && !own_rank.names_this_computer {
                    Outranking::NamesThisComputer
                } else {
                    Outranking::WrittenFirst
                },
            },
            None => AutoApply::NotConnected,
        })
    }

    /// Returns whether the output `name` names, as `profile` lists it, is
    /// connected.
    ///
    /// One of its layout's that matched a connected output, or a connected
    /// output's connector.
    fn is_connected(&self, profile: &ProfileDescription, name: &str) -> bool {
        profile
            .layout
            .iter()
            .any(|output| output.label == name && output.connector.is_some())
            || self.connected.iter().any(|output| output.connector == name)
    }
}
