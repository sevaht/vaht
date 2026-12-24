//! What a key mode's popup shows: the keys it binds, each with a phrase
//! (02 §6).

use smithay::input::keyboard::xkb;
use vaht_ipc::PopupShow;

use super::{Bindings, ChordPattern, KeyChain, Modifiers};
use crate::config::command::KeyModeSwitch;

/// The keys in an arrow cluster, in the order they are shown.
const ARROWS: [&str; 4] = ["Up", "Down", "Left", "Right"];

/// One line of a popup: keys, and what they do.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct PopupRow {
    /// The caps to show, a chord or chain by cap, an arrow cluster by arrow.
    pub(crate) keys: Vec<String>,
    /// What they do; empty if the title says it.
    pub(crate) phrase: String,
}

/// What a popup says.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct PopupView {
    /// Its title.
    pub(crate) title: String,
    /// When it is shown.
    pub(crate) show: PopupShow,
    /// What the mode's keys do.
    pub(crate) rows: Vec<PopupRow>,
    /// The key that ends the mode.
    pub(crate) end_keys: Vec<String>,
    /// What the end key does.
    ///
    /// "to finish", "to cancel" for a mode whose keys end it themselves, or
    /// "turns them back on" for a mode that passes every key on.
    pub(crate) end_phrase: String,
    /// A line under the rows, if the popup has one.
    pub(crate) note: Option<String>,
}

impl Bindings {
    /// Returns what the popup of the key mode `switch` says, if the mode is
    /// bound.
    pub(crate) fn popup_view(&self, switch: &KeyModeSwitch) -> Option<PopupView> {
        let table = self.key_modes.get(&switch.name)?;
        let popup = self.popup(&switch.name);
        let label_of = |chain: &KeyChain| {
            popup.and_then(|popup| {
                popup
                    .labels
                    .iter()
                    .find(|(key, _)| KeyChain::parse(key).is_ok_and(|parsed| parsed == *chain))
                    .map(|(_, label)| label.clone())
            })
        };
        let mut singles: Vec<(&KeyChain, String)> = Vec::new();
        let mut ends_itself = false;
        for (chain, command) in table.bindings() {
            ends_itself |= command.key_modes().contains(&KeyModeSwitch::DEFAULT);
            singles.push((chain, label_of(chain).unwrap_or_else(|| command.phrase())));
        }
        singles.sort_by_key(|(chain, _)| chain.to_string());
        let mut rows = Vec::new();
        let mut arrows: Vec<(String, Vec<(&str, &KeyChain)>)> = Vec::new();
        for (chain, phrase) in singles {
            let name = chain.arrow();
            match name {
                Some(arrow) => {
                    if let Some((_, keys)) = arrows.iter_mut().find(|(known, _)| *known == phrase) {
                        keys.push((arrow, chain));
                    } else {
                        arrows.push((phrase, vec![(arrow, chain)]));
                    }
                }
                None => rows.push(PopupRow {
                    keys: chain.caps(),
                    phrase,
                }),
            }
        }
        let clusters = arrows.into_iter().map(|(phrase, mut keys)| {
            keys.sort_by_key(|(arrow, _)| ARROWS.iter().position(|known| known == arrow));
            PopupRow {
                keys: keys
                    .into_iter()
                    .flat_map(|(_, chain)| chain.caps())
                    .collect(),
                phrase,
            }
        });
        rows.splice(0..0, clusters);
        let is_empty = rows.is_empty();
        let title = popup
            .and_then(|popup| popup.title.clone())
            .unwrap_or_else(|| {
                if is_empty {
                    "Shortcuts off".to_owned()
                } else if let [row] = rows.as_slice() {
                    row.phrase.clone()
                } else {
                    Self::mode_title(&switch.name)
                }
            });
        // A lone row says what the title says.
        if let [row] = rows.as_mut_slice() {
            row.phrase.clear();
        }
        Some(PopupView {
            title,
            show: popup.and_then(|popup| popup.show).unwrap_or(if is_empty {
                PopupShow::OnEntry
            } else {
                PopupShow::WhileOn
            }),
            rows,
            end_keys: switch.end.caps(),
            end_phrase: if is_empty {
                "turns them back on"
            } else if ends_itself {
                "to cancel"
            } else {
                "to finish"
            }
            .to_owned(),
            note: is_empty.then(|| "Keys go straight to the program".to_owned()),
        })
    }

    /// Returns a mode's name as a title: "move-window" is "Move window".
    fn mode_title(name: &str) -> String {
        let mut letters = name.replace(['-', '_'], " ");
        if let Some(first) = letters.get_mut(..1) {
            first.make_ascii_uppercase();
        }
        letters
    }
}

impl KeyChain {
    /// Returns the arrow this is, if it is one arrow key alone.
    fn arrow(&self) -> Option<&'static str> {
        let [pattern] = self.0.as_slice() else {
            return None;
        };
        let name = pattern.key_name();
        ARROWS
            .into_iter()
            .find(|arrow| *arrow == name)
            .filter(|_| pattern.rule.named == Modifiers::default())
    }

    /// Returns the caps to show for it.
    fn caps(&self) -> Vec<String> {
        self.0
            .iter()
            .copied()
            .flat_map(ChordPattern::caps)
            .collect()
    }
}

impl ChordPattern {
    /// Returns the caps of the chord: a cap for each modifier, then the key.
    fn caps(self) -> Vec<String> {
        self.chord().caps()
    }

    /// Returns the key's name.
    fn key_name(self) -> String {
        xkb::keysym_get_name(self.key)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Returns the popup view of the key mode `name` in `text`.
    fn view(text: &str, name: &str) -> PopupView {
        let bindings: Bindings = toml::from_str(text).expect("the test's TOML is well-formed");
        let switch = KeyModeSwitch::parse(name).expect("a switch");
        bindings.popup_view(&switch).expect("a bound mode")
    }

    #[test]
    fn a_mode_of_one_action_is_titled_by_it_and_its_arrows_make_one_row() {
        let view = view(
            "[key_modes.moving]\nLeft = \"move -10 0\"\nRight = \"move 10 0\"\n\
             Up = \"move 0 -10\"\nDown = \"move 0 10\"\n",
            "moving",
        );
        assert_eq!(view.title, "Move window");
        assert_eq!(view.rows.len(), 1);
        assert_eq!(view.rows[0].keys, ["Up", "Down", "Left", "Right"]);
        assert_eq!(view.rows[0].phrase, "");
        assert_eq!(view.end_phrase, "to finish");
    }

    #[test]
    fn labels_title_and_cancel_are_taken_from_the_file() {
        let view = view(
            "[key_modes.power]\nL = [\"exec loginctl lock-session\", \"key-mode default\"]\n\
             S = [\"exec systemctl suspend\", \"key-mode default\"]\n\n[key_mode_popups.power]\n\
             title = \"Power\"\nlabels = { L = \"Lock the screen\" }\n",
            "power",
        );
        assert_eq!(view.title, "Power");
        assert_eq!(view.end_phrase, "to cancel");
        let phrases: Vec<_> = view.rows.iter().map(|row| row.phrase.as_str()).collect();
        assert_eq!(phrases, ["Lock the screen", "Systemctl"]);
    }

    #[test]
    fn a_mode_with_no_keys_shows_on_entry() {
        let view = view("[key_modes.off]\n", "off");
        assert_eq!(view.show, PopupShow::OnEntry);
        assert_eq!(view.title, "Shortcuts off");
        assert_eq!(view.end_phrase, "turns them back on");
    }

    #[test]
    fn a_popup_of_no_mode_or_a_label_of_no_key_is_refused() {
        let no_mode: Bindings = toml::from_str("[key_mode_popups.nothing]\ntitle = \"x\"\n")
            .expect("the test's TOML is well-formed");
        assert!(no_mode.check_popups().is_err());
        let no_key: Bindings = toml::from_str(
            "[key_modes.m]\nA = \"exit\"\n[key_mode_popups.m]\nlabels = { B = \"b\" }\n",
        )
        .expect("the test's TOML is well-formed");
        assert!(no_key.check_popups().is_err());
    }
}
