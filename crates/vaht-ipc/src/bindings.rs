//! `bindings.toml` as the protocol shows and changes it.
//!
//! It has its tables ([`BindingTable`]), what each binds ([`Binding`]) and the
//! changes that can be made ([`BindingEdit`]).
//!
//! A trigger and a command are passed as the file writes them; what they
//! mean is vaht's to check.

use std::collections::BTreeMap;
use std::fmt;
use std::str::FromStr;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// Where the pointer is when a mouse binding applies (Fluxbox's `OnWindow`,
/// `OnTitlebar`…). A press on a frame part looks in that part's context
/// first, then in `window`.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize, JsonSchema,
)]
#[serde(rename_all = "kebab-case")]
pub enum MouseContext {
    /// The desktop: no window.
    Desktop,
    /// A window's titlebar, apart from its buttons.
    ///
    /// It is the strip from the line above it to the line under it, the lines
    /// at its sides included.
    Titlebar,
    /// Anywhere on a window, frame included.
    Window,
    /// A window's border: its lines below the titlebar's.
    Border,
    /// The taskbar.
    Taskbar,
    /// A window's entry in the taskbar's window list.
    WindowListEntry,
    /// A window's handle.
    Handle,
    /// The left grip of a window's handle.
    GripLeft,
    /// The right grip of a window's handle.
    GripRight,
}

impl MouseContext {
    /// Every context, in the order to list them.
    pub const ALL: [Self; 9] = [
        Self::Desktop,
        Self::Titlebar,
        Self::Window,
        Self::Border,
        Self::Taskbar,
        Self::WindowListEntry,
        Self::Handle,
        Self::GripLeft,
        Self::GripRight,
    ];

    /// Returns the name `bindings.toml` gives it: `[mouse.<name>]`.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Desktop => "desktop",
            Self::Titlebar => "titlebar",
            Self::Window => "window",
            Self::Border => "border",
            Self::Taskbar => "taskbar",
            Self::WindowListEntry => "window-list-entry",
            Self::Handle => "handle",
            Self::GripLeft => "grip-left",
            Self::GripRight => "grip-right",
        }
    }
}

/// A switch flipping: a laptop's lid, or a convertible's tablet mode; what
/// `[switches]` binds.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize, JsonSchema,
)]
#[serde(rename_all = "kebab-case")]
pub enum SwitchFlip {
    /// The lid closed.
    LidClose,
    /// The lid opened.
    LidOpen,
    /// The convertible folded into a tablet.
    TabletModeOn,
    /// The convertible unfolded into a laptop.
    TabletModeOff,
}

impl SwitchFlip {
    /// Every flip, in the order to list them.
    pub const ALL: [Self; 4] = [
        Self::LidClose,
        Self::LidOpen,
        Self::TabletModeOn,
        Self::TabletModeOff,
    ];

    /// Returns the name `bindings.toml` gives it.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::LidClose => "lid-close",
            Self::LidOpen => "lid-open",
            Self::TabletModeOn => "tablet-mode-on",
            Self::TabletModeOff => "tablet-mode-off",
        }
    }
}

/// A modifier tapped on its own, pressed and let go with nothing between;
/// what `[modifiers]` binds. Either of a pair of keys is it.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize, JsonSchema,
)]
pub enum ModifierKey {
    /// The Super key, the Windows key.
    Super,
    /// The Alt key.
    Alt,
    /// The Ctrl key.
    Ctrl,
    /// The Shift key.
    Shift,
}

impl ModifierKey {
    /// Every modifier, in the order to list them.
    pub const ALL: [Self; 4] = [Self::Super, Self::Alt, Self::Ctrl, Self::Shift];

    /// Returns the name `bindings.toml` gives it.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Super => "Super",
            Self::Alt => "Alt",
            Self::Ctrl => "Ctrl",
            Self::Shift => "Shift",
        }
    }
}

/// A table of bindings, written as `bindings.toml` heads it: `keys`,
/// `key_modes.<mode>`, `mouse.<context>`, `switches` or `modifiers`.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(try_from = "String", into = "String")]
pub enum BindingTable {
    /// `[keys]`.
    Keys,
    /// The keys of a key mode.
    KeyMode(String),
    /// The mouse bindings of a context.
    Mouse(MouseContext),
    /// `[switches]`, whose triggers are [`SwitchFlip`]s' names.
    Switches,
    /// `[modifiers]`, whose triggers are [`ModifierKey`]s' names.
    Modifiers,
}

impl BindingTable {
    /// The name of `[keys]`.
    const KEYS: &str = "keys";
    /// The table the key modes are in.
    const KEY_MODES: &str = "key_modes";
    /// The table the mouse contexts are in.
    const MOUSE: &str = "mouse";
    /// The name of `[switches]`.
    const SWITCHES: &str = "switches";
    /// The name of `[modifiers]`.
    const MODIFIERS: &str = "modifiers";

    /// Returns the keys that lead to the table, from the top of the file.
    #[must_use]
    pub fn path(&self) -> Vec<&str> {
        match self {
            Self::Keys => vec![Self::KEYS],
            Self::KeyMode(mode) => vec![Self::KEY_MODES, mode],
            Self::Mouse(context) => vec![Self::MOUSE, context.name()],
            Self::Switches => vec![Self::SWITCHES],
            Self::Modifiers => vec![Self::MODIFIERS],
        }
    }
}

/// Why text does not name a [`BindingTable`].
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error(
    "`{0}` is not a table of bindings: keys, key_modes.<mode>, mouse.<context>, switches or \
     modifiers"
)]
pub struct NotABindingTable(pub String);

impl fmt::Display for BindingTable {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.path().join("."))
    }
}

impl From<BindingTable> for String {
    fn from(table: BindingTable) -> Self {
        table.to_string()
    }
}

impl FromStr for BindingTable {
    type Err = NotABindingTable;

    fn from_str(text: &str) -> Result<Self, Self::Err> {
        let table = match text.split_once('.') {
            None => [Self::Keys, Self::Switches, Self::Modifiers]
                .into_iter()
                .find(|table| table.to_string() == text),
            Some((Self::KEY_MODES, mode)) => {
                (!mode.is_empty()).then(|| Self::KeyMode(mode.to_owned()))
            }
            Some((Self::MOUSE, name)) => MouseContext::ALL
                .into_iter()
                .find(|context| context.name() == name)
                .map(Self::Mouse),
            Some(_) => None,
        };
        table.ok_or_else(|| NotABindingTable(text.to_owned()))
    }
}

impl TryFrom<String> for BindingTable {
    type Error = NotABindingTable;

    fn try_from(text: String) -> Result<Self, Self::Error> {
        text.parse()
    }
}

/// When a key mode's popup is on screen.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub enum PopupShow {
    /// As long as the mode is on.
    #[default]
    WhileOn,
    /// A few seconds after entering the mode, and again when a key that
    /// only `[keys]` binds is pressed in it.
    OnEntry,
    /// Never.
    Never,
}

/// What a key mode's popup says: `[key_mode_popups.<mode>]`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct KeyModePopup {
    /// The popup's title; the mode's name if absent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    /// When it is shown.
    ///
    /// It is shown while the mode is on if absent (a mode with no bindings,
    /// which passes every key on, shows it on entry).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub show: Option<PopupShow>,
    /// What each key does, in words, by the key as `[key_modes.<mode>]`
    /// writes it; the action's own phrase if absent.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub labels: BTreeMap<String, String>,
}

/// One binding, as its file writes it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Binding {
    /// What is pressed: `Super+T`, `Drag+Left`, or several separated by `|`.
    pub trigger: String,
    /// What it does: a string, or an array or table for the longer forms.
    pub command: serde_json::Value,
}

/// The bindings of one table.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct BindingList {
    /// Which table.
    pub table: BindingTable,
    /// Its bindings, in the file's order.
    pub bindings: Vec<Binding>,
}

/// One change to `bindings.toml`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "edit", rename_all = "kebab-case", deny_unknown_fields)]
pub enum BindingEdit {
    /// Binds `trigger` to `command`, in place of what it was bound to.
    Set {
        /// Where.
        table: BindingTable,
        /// What is pressed.
        trigger: String,
        /// What it does.
        command: serde_json::Value,
    },
    /// Removes the binding of `trigger`.
    Remove {
        /// Where.
        table: BindingTable,
        /// The trigger, as the file writes it.
        trigger: String,
    },
    /// Gives a binding another trigger, where it is. A switch's cannot be.
    Rename {
        /// Where.
        table: BindingTable,
        /// The trigger, as the file writes it.
        from: String,
        /// Its new trigger, which must not be in use.
        to: String,
    },
    /// Adds a key mode with no bindings.
    AddMode {
        /// Its name.
        mode: String,
    },
    /// Removes a key mode and its bindings.
    RemoveMode {
        /// Its name.
        mode: String,
    },
    /// Says what a key mode's popup says, in place of what it said; one
    /// that says nothing removes it.
    SetPopup {
        /// The key mode.
        mode: String,
        /// What the popup says.
        popup: KeyModePopup,
    },
    /// Puts vaht's built-in bindings in place of every one.
    RestoreBuiltIn {},
    /// Renames a key mode. The commands naming it are left as they are.
    RenameMode {
        /// Its name.
        from: String,
        /// Its new name, which must not be in use.
        to: String,
    },
}

#[cfg(test)]
mod tests {
    use rstest::rstest;

    use super::*;

    #[rstest]
    #[case::keys("keys", BindingTable::Keys)]
    #[case::mode("key_modes.moving", BindingTable::KeyMode("moving".to_owned()))]
    #[case::mouse("mouse.grip-left", BindingTable::Mouse(MouseContext::GripLeft))]
    #[case::switches("switches", BindingTable::Switches)]
    #[case::modifiers("modifiers", BindingTable::Modifiers)]
    fn a_table_is_named_as_the_file_heads_it(#[case] text: &str, #[case] table: BindingTable) {
        assert_eq!(text.parse(), Ok(table.clone()));
        assert_eq!(table.to_string(), text);
    }

    #[rstest]
    #[case::unknown_context("mouse.dock")]
    #[case::no_mode("key_modes.")]
    #[case::other("lid")]
    fn other_text_names_no_table(#[case] text: &str) {
        assert!(text.parse::<BindingTable>().is_err(), "{text}");
    }

    #[test]
    fn every_flip_is_named_as_it_is_written() {
        for flip in SwitchFlip::ALL {
            assert_eq!(
                serde_json::to_value(flip).expect("plain data always converts to JSON"),
                serde_json::Value::String(flip.name().to_owned())
            );
        }
    }

    #[test]
    fn every_modifier_is_named_as_it_is_written() {
        for key in ModifierKey::ALL {
            assert_eq!(
                serde_json::to_value(key).expect("plain data always converts to JSON"),
                serde_json::Value::String(key.name().to_owned())
            );
        }
    }

    #[test]
    fn every_context_is_named_as_it_is_written() {
        for context in MouseContext::ALL {
            assert_eq!(
                serde_json::to_value(context).expect("plain data always converts to JSON"),
                serde_json::Value::String(context.name().to_owned())
            );
        }
    }
}
