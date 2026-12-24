//! Key modes that are ready to add: Move window, Power and the like.
//!
//! A [`Template`] is data: the mode's name, what its popup says, its keys
//! and the hotkey that suggests entering it. A [`TemplateDraft`] is one the
//! user is adding, its fields typed over as they like, which becomes the
//! edits that add it all at once.

use vaht_ipc::{BindingEdit, BindingTable, KeyModePopup, PopupShow};

use super::command::{CommandDraft, Repeat};

/// What pressing a key of a template does after its command.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KeyKind {
    /// It runs and the mode goes on.
    Plain,
    /// It runs again while the key is held: a step of a move or a volume.
    Repeats,
    /// It runs once, then the mode ends.
    OneShot,
}

/// One key of a template.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TemplateKey {
    /// What is pressed.
    pub trigger: &'static str,
    /// What it does, as a command line.
    pub command: &'static str,
    /// What the popup says it does; its own phrase if none.
    pub label: Option<&'static str>,
    /// How it goes on.
    pub kind: KeyKind,
}

/// A key mode ready to add.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Template {
    /// What the list calls it.
    pub name: &'static str,
    /// What it is for, in a line.
    pub description: &'static str,
    /// The name its mode is suggested to have.
    pub mode: &'static str,
    /// What its popup is titled; from its keys if none.
    pub title: Option<&'static str>,
    /// When its popup shows; the usual if none.
    pub show: Option<PopupShow>,
    /// The key suggested to enter the mode.
    pub hotkey: &'static str,
    /// Whether the same key also ends it, as a passthrough mode's does.
    pub hotkey_ends_it: bool,
    /// The keys.
    pub keys: &'static [TemplateKey],
}

/// A key that runs a command again while it is held.
const fn stepping(
    trigger: &'static str,
    command: &'static str,
    label: Option<&'static str>,
) -> TemplateKey {
    TemplateKey {
        trigger,
        command,
        label,
        kind: KeyKind::Repeats,
    }
}

/// A key that runs a command once and ends the mode.
const fn once(trigger: &'static str, command: &'static str, label: &'static str) -> TemplateKey {
    TemplateKey {
        trigger,
        command,
        label: Some(label),
        kind: KeyKind::OneShot,
    }
}

/// Every template, in the order to list them.
pub const TEMPLATES: [Template; 7] = [
    Template {
        name: "Move window",
        description: "The arrow keys move the focused window until Escape.",
        mode: "moving",
        title: None,
        show: None,
        hotkey: "Super+M",
        hotkey_ends_it: false,
        keys: &[
            stepping("Left", "move -10 0", None),
            stepping("Right", "move 10 0", None),
            stepping("Up", "move 0 -10", None),
            stepping("Down", "move 0 10", None),
        ],
    },
    Template {
        name: "Resize window",
        description: "The arrow keys resize the focused window until Escape.",
        mode: "resizing",
        title: None,
        show: None,
        hotkey: "Super+R",
        hotkey_ends_it: false,
        keys: &[
            stepping("Left", "resize -10 0", None),
            stepping("Right", "resize 10 0", None),
            stepping("Up", "resize 0 -10", None),
            stepping("Down", "resize 0 10", None),
        ],
    },
    Template {
        name: "Power",
        description: "One key locks the screen, suspends, restarts or powers off.",
        mode: "power",
        title: Some("Power"),
        show: None,
        hotkey: "Super+End",
        hotkey_ends_it: false,
        keys: &[
            once("L", "exec loginctl lock-session", "Lock the screen"),
            once("S", "exec systemctl suspend", "Suspend"),
            once("R", "exec systemctl reboot", "Restart"),
            once("P", "exec systemctl poweroff", "Power off"),
        ],
    },
    Template {
        name: "Launcher",
        description: "One key opens a program. Change the commands to yours.",
        mode: "open",
        title: Some("Open"),
        show: None,
        hotkey: "Super+O",
        hotkey_ends_it: false,
        keys: &[
            once("B", "exec xdg-open https://", "Browser"),
            once("T", "exec xterm", "Terminal"),
        ],
    },
    Template {
        name: "Screenshot",
        description: "One key takes a screenshot of the screen or the window.",
        mode: "screenshots",
        title: Some("Screenshot"),
        show: None,
        hotkey: "Super+Print",
        hotkey_ends_it: false,
        keys: &[
            once("S", "screenshot all", "Whole screen"),
            once("W", "screenshot window", "Current window"),
        ],
    },
    Template {
        name: "Volume and brightness",
        description: "Up and down change the volume, left and right the brightness.",
        mode: "levels",
        title: Some("Volume and brightness"),
        show: None,
        hotkey: "Super+V",
        hotkey_ends_it: false,
        keys: &[
            stepping(
                "Up",
                "exec wpctl set-volume @DEFAULT_AUDIO_SINK@ 5%+",
                Some("Volume"),
            ),
            stepping(
                "Down",
                "exec wpctl set-volume @DEFAULT_AUDIO_SINK@ 5%-",
                Some("Volume"),
            ),
            stepping("Left", "brightness down 5", Some("Brightness")),
            stepping("Right", "brightness up 5", Some("Brightness")),
        ],
    },
    Template {
        name: "Passthrough",
        description: "Turns every shortcut off, so programs get all keys, until the same key.",
        mode: "passthrough",
        title: None,
        show: Some(PopupShow::OnEntry),
        hotkey: "Super+F12",
        hotkey_ends_it: true,
        keys: &[],
    },
];

/// Why a template draft makes no edits.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum TemplateProblem {
    /// The mode has no name.
    #[error("give the key mode a name")]
    NoName,
    /// There is a key mode of that name already.
    #[error("there is a key mode `{0}` already")]
    NameTaken(String),
    /// The hotkey is bound already.
    #[error("`{0}` is bound already")]
    HotkeyTaken(String),
    /// A key has no key to press.
    #[error("every row needs a key to press")]
    NoKey,
    /// Two rows have the same key.
    #[error("`{0}` is on two rows")]
    TwoRows(String),
    /// A command cannot be read.
    #[error("{0}")]
    Command(String),
}

/// A key of a template, as typed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KeyDraft {
    /// What is pressed.
    pub trigger: String,
    /// What it does.
    pub command: String,
    /// What the popup says it does.
    pub label: String,
    /// How it goes on.
    pub kind: KeyKind,
}

/// A template being added: its fields as typed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TemplateDraft {
    /// Which template.
    pub template: &'static Template,
    /// The mode's name.
    pub mode: String,
    /// The key that enters the mode in `[keys]`; none if it is left empty.
    pub hotkey: String,
    /// The keys of the mode.
    pub keys: Vec<KeyDraft>,
}

impl TemplateDraft {
    /// Returns the draft of `template`, named so that none of the key modes
    /// `modes` is.
    ///
    /// It is `power`, or `power-2` if that is taken.
    #[must_use]
    pub fn of(template: &'static Template, modes: &[&str]) -> Self {
        Self {
            template,
            mode: Self::free_name(template.mode, modes),
            hotkey: template.hotkey.to_owned(),
            keys: template
                .keys
                .iter()
                .map(|key| KeyDraft {
                    trigger: key.trigger.to_owned(),
                    command: key.command.to_owned(),
                    label: key.label.unwrap_or_default().to_owned(),
                    kind: key.kind,
                })
                .collect(),
        }
    }

    /// Returns `base`, or `base-2`, `base-3`... the first that is not in
    /// `taken`.
    fn free_name(base: &str, taken: &[&str]) -> String {
        if !taken.contains(&base) {
            return base.to_owned();
        }
        // Of this many numbers, more than the names taken, one is free.
        (2..=taken.len() + 2)
            .map(|number| format!("{base}-{number}"))
            .find(|name| !taken.contains(&name.as_str()))
            .expect("some number is free")
    }

    /// Returns the edits that add the mode with its keys and popup, and bind
    /// the hotkey.
    ///
    /// `modes` are the key modes there are, and `bound` the keys `[keys]`
    /// binds. They are meant to be made all or none.
    ///
    /// # Errors
    ///
    /// Returns why there are none.
    pub fn edits(
        &self,
        modes: &[&str],
        bound: &[&str],
    ) -> Result<Vec<BindingEdit>, TemplateProblem> {
        let mode = self.mode.trim();
        if mode.is_empty() {
            return Err(TemplateProblem::NoName);
        }
        if modes.contains(&mode) {
            return Err(TemplateProblem::NameTaken(mode.to_owned()));
        }
        let hotkey = self.hotkey.trim();
        if !hotkey.is_empty() && bound.contains(&hotkey) {
            return Err(TemplateProblem::HotkeyTaken(hotkey.to_owned()));
        }
        let mut edits = vec![BindingEdit::AddMode {
            mode: mode.to_owned(),
        }];
        let mut popup = KeyModePopup {
            title: self.template.title.map(str::to_owned),
            show: self.template.show,
            ..KeyModePopup::default()
        };
        let mut seen: Vec<&str> = Vec::new();
        for key in &self.keys {
            let trigger = key.trigger.trim();
            if trigger.is_empty() {
                return Err(TemplateProblem::NoKey);
            }
            if seen.contains(&trigger) {
                return Err(TemplateProblem::TwoRows(trigger.to_owned()));
            }
            seen.push(trigger);
            let command = Self::command(key)?;
            edits.push(BindingEdit::Set {
                table: BindingTable::KeyMode(mode.to_owned()),
                trigger: trigger.to_owned(),
                command,
            });
            let label = key.label.trim();
            if !label.is_empty() {
                popup.labels.insert(trigger.to_owned(), label.to_owned());
            }
        }
        if popup != KeyModePopup::default() {
            edits.push(BindingEdit::SetPopup {
                mode: mode.to_owned(),
                popup,
            });
        }
        if !hotkey.is_empty() {
            let end = if self.template.hotkey_ends_it {
                format!(" {hotkey}")
            } else {
                String::new()
            };
            edits.push(BindingEdit::Set {
                table: BindingTable::Keys,
                trigger: hotkey.to_owned(),
                command: format!("key-mode {mode}{end}").into(),
            });
        }
        Ok(edits)
    }

    /// Returns the command of `key`, as its kind says.
    ///
    /// It is its line, repeating while held or followed by the end of the
    /// mode.
    fn command(key: &KeyDraft) -> Result<serde_json::Value, TemplateProblem> {
        let mut steps = vec![key.command.clone()];
        if key.kind == KeyKind::OneShot {
            steps.push("key-mode default".to_owned());
        }
        CommandDraft::Steps {
            steps,
            repeat: (key.kind == KeyKind::Repeats).then(Repeat::default),
        }
        .value()
        .map_err(TemplateProblem::Command)
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    /// Returns the draft of the template called `name`.
    fn draft(name: &str, modes: &[&str]) -> TemplateDraft {
        let template = TEMPLATES
            .iter()
            .find(|template| template.name == name)
            .expect("a template");
        TemplateDraft::of(template, modes)
    }

    #[test]
    fn a_one_shot_key_ends_the_mode_and_a_stepping_one_repeats() {
        let power = draft("Power", &[])
            .edits(&[], &[])
            .expect("the test's draft is complete");
        assert!(power.contains(&BindingEdit::Set {
            table: BindingTable::KeyMode("power".to_owned()),
            trigger: "L".to_owned(),
            command: json!(["exec loginctl lock-session", "key-mode default"]),
        }));
        let moving = draft("Move window", &[])
            .edits(&[], &[])
            .expect("the test's draft is complete");
        assert!(moving.contains(&BindingEdit::Set {
            table: BindingTable::KeyMode("moving".to_owned()),
            trigger: "Left".to_owned(),
            command: json!({ "repeat": "move -10 0" }),
        }));
    }

    #[test]
    fn the_mode_is_added_first_and_entered_last_with_its_popup_between() {
        let edits = draft("Power", &[])
            .edits(&[], &[])
            .expect("the test's draft is complete");
        assert!(matches!(edits.first(), Some(BindingEdit::AddMode { mode }) if mode == "power"));
        let [
            ..,
            BindingEdit::SetPopup { popup, .. },
            BindingEdit::Set {
                table,
                trigger,
                command,
            },
        ] = edits.as_slice()
        else {
            panic!("the popup, then the hotkey: {edits:?}");
        };
        assert_eq!(popup.title.as_deref(), Some("Power"));
        assert_eq!(popup.labels["P"], "Power off");
        assert_eq!(*table, BindingTable::Keys);
        assert_eq!(trigger, "Super+End");
        assert_eq!(*command, json!("key-mode power"));
    }

    #[test]
    fn a_passthrough_mode_has_no_keys_and_its_hotkey_ends_it() {
        let edits = draft("Passthrough", &[])
            .edits(&[], &[])
            .expect("the test's draft is complete");
        assert_eq!(
            edits.last(),
            Some(&BindingEdit::Set {
                table: BindingTable::Keys,
                trigger: "Super+F12".to_owned(),
                command: json!("key-mode passthrough Super+F12"),
            })
        );
        assert!(edits.iter().any(|edit| matches!(
            edit,
            BindingEdit::SetPopup { popup, .. } if popup.show == Some(PopupShow::OnEntry)
        )));
    }

    #[test]
    fn a_name_that_is_taken_is_suggested_another() {
        assert_eq!(draft("Power", &["power"]).mode, "power-2");
        assert_eq!(draft("Power", &["power", "power-2"]).mode, "power-3");
    }

    #[test]
    fn a_taken_name_or_hotkey_or_a_repeated_key_makes_no_edits() {
        let mut power = draft("Power", &[]);
        assert_eq!(
            power.edits(&["power"], &[]),
            Err(TemplateProblem::NameTaken("power".to_owned()))
        );
        assert_eq!(
            power.edits(&[], &["Super+End"]),
            Err(TemplateProblem::HotkeyTaken("Super+End".to_owned()))
        );
        power.keys[1].trigger = "L".to_owned();
        assert_eq!(
            power.edits(&[], &[]),
            Err(TemplateProblem::TwoRows("L".to_owned()))
        );
        power.mode = " ".to_owned();
        assert_eq!(power.edits(&[], &[]), Err(TemplateProblem::NoName));
    }

    #[test]
    fn an_empty_hotkey_binds_nothing() {
        let mut power = draft("Power", &[]);
        power.hotkey.clear();
        let edits = power.edits(&[], &[]).expect("the test's draft is complete");
        assert!(!edits.iter().any(|edit| matches!(
            edit,
            BindingEdit::Set {
                table: BindingTable::Keys,
                ..
            }
        )));
    }
}
