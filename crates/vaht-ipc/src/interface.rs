//! The interface settings: those a person sets once to suit themselves and
//! keeps whatever the style (02 §10.3). They are ordinary settings of
//! `settings.toml`, by these keys; the root menu's Interface list and the
//! Outputs window's Interface tab change them, and an output profile may
//! carry its own: [`InterfaceSettings`].

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

/// A setting's key, its parts.
pub type InterfaceKey = &'static [&'static str];

/// The titlebar's buttons.
pub const TITLEBAR_BUTTONS: InterfaceKey = &["windows", "frame", "titlebar_buttons"];
/// Whether frames have a handle.
pub const HANDLE: InterfaceKey = &["windows", "frame", "handle"];
/// Whether the titlebar shows the window's icon.
pub const TITLEBAR_ICON: InterfaceKey = &["windows", "frame", "icon"];
/// How opaque a focused window is.
pub const FOCUSED_ALPHA: InterfaceKey = &["windows", "focused_alpha"];
/// How opaque an unfocused window is.
pub const UNFOCUSED_ALPHA: InterfaceKey = &["windows", "unfocused_alpha"];
/// Whether dragging to the top edge shows the picker of layouts.
pub const LAYOUT_PICKER: InterfaceKey = &["windows", "snapping", "layout_picker"];
/// The edge the taskbar is on.
pub const TASKBAR_EDGE: InterfaceKey = &["taskbar", "edge"];
/// How many rows the taskbar is.
pub const TASKBAR_ROWS: InterfaceKey = &["taskbar", "rows"];
/// Whether the taskbar hides until the pointer touches its edge.
pub const TASKBAR_AUTO_HIDE: InterfaceKey = &["taskbar", "auto_hide"];
/// What the taskbar shows.
pub const TASKBAR_WIDGETS: InterfaceKey = &["taskbar", "widgets"];
/// How the taskbar's clock writes the time.
pub const CLOCK_FORMAT: InterfaceKey = &["taskbar", "clock", "format"];
/// Whether menus show icons.
pub const MENU_ICONS: InterfaceKey = &["menus", "icons"];
/// Whether lists of windows show each window's icon.
pub const WINDOW_ICONS: InterfaceKey = &["menus", "window_icons"];
/// Whether items that run a program show the program's icon.
pub const INFERRED_ICONS: InterfaceKey = &["menus", "infer_icons"];
/// Whether programs that ask have what is behind them blurred.
pub const BLUR: InterfaceKey = &["blur", "enabled"];

/// Every interface setting, grouped by the table each is in.
pub const KEYS: [InterfaceKey; 15] = [
    TITLEBAR_BUTTONS,
    HANDLE,
    TITLEBAR_ICON,
    FOCUSED_ALPHA,
    UNFOCUSED_ALPHA,
    LAYOUT_PICKER,
    TASKBAR_EDGE,
    TASKBAR_ROWS,
    TASKBAR_AUTO_HIDE,
    TASKBAR_WIDGETS,
    CLOCK_FORMAT,
    MENU_ICONS,
    WINDOW_ICONS,
    INFERRED_ICONS,
    BLUR,
];

/// Returns whether `key` is an interface setting's, or inside one (a
/// titlebar side, `windows.frame.titlebar_buttons.left`).
#[must_use]
pub fn is_interface<Part: AsRef<str>>(key: &[Part]) -> bool {
    KEYS.iter().any(|interface| {
        key.len() >= interface.len()
            && interface
                .iter()
                .zip(key)
                .all(|(wanted, part)| *wanted == part.as_ref())
    })
}

/// Interface settings as a profile carries them: some of the interface
/// keys, nested as `settings.toml` nests them (`{ taskbar = { edge = "top" }
/// }`). Those left out are at their defaults while the profile is in use.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(transparent)]
pub struct InterfaceSettings {
    /// The tables and values, by key.
    table: Map<String, Value>,
}

impl InterfaceSettings {
    /// Returns those of the interface settings `settings` (a whole
    /// `settings.toml`, as a value) says.
    #[must_use]
    pub fn of(settings: &Value) -> Self {
        let mut picked = Self::default();
        for key in KEYS {
            let found = key.iter().try_fold(settings, |node, part| node.get(part));
            if let Some(value) = found {
                picked.set(key, value.clone());
            }
        }
        picked
    }

    /// Returns whether it sets nothing.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.table.is_empty()
    }

    /// Returns what it says at `key`, if anything.
    #[must_use]
    pub fn get<Part: AsRef<str>>(&self, key: &[Part]) -> Option<&Value> {
        let (first, rest) = key.split_first()?;
        rest.iter()
            .try_fold(self.table.get(first.as_ref())?, |node, part| {
                node.get(part.as_ref())
            })
    }

    /// Sets `key` to `value`, making the tables it is in.
    pub fn set<Part: AsRef<str>>(&mut self, key: &[Part], value: Value) {
        let Some((last, tables)) = key.split_last() else {
            return;
        };
        let mut table = &mut self.table;
        for part in tables {
            let node = table
                .entry(part.as_ref())
                .or_insert_with(|| Value::Object(Map::new()));
            if !node.is_object() {
                *node = Value::Object(Map::new());
            }
            let Value::Object(inner) = node else {
                return;
            };
            table = inner;
        }
        table.insert(last.as_ref().to_owned(), value);
    }

    /// Takes away what it says at `key`, and the tables that leaves empty.
    pub fn unset<Part: AsRef<str>>(&mut self, key: &[Part]) {
        /// Takes `key` out of `table`; returns whether `table` is left empty.
        fn remove<Part: AsRef<str>>(table: &mut Map<String, Value>, key: &[Part]) -> bool {
            match key {
                [] => {}
                [last] => {
                    table.remove(last.as_ref());
                }
                [first, rest @ ..] => {
                    if let Some(Value::Object(inner)) = table.get_mut(first.as_ref())
                        && remove(inner, rest)
                    {
                        table.remove(first.as_ref());
                    }
                }
            }
            table.is_empty()
        }
        remove(&mut self.table, key);
    }

    /// Returns the first key it says that is not an interface setting's,
    /// written with dots, if there is one.
    #[must_use]
    pub fn stray_key(&self) -> Option<String> {
        /// Returns the first stray key under `path`, whose table is `table`.
        fn stray(path: &mut Vec<String>, table: &Map<String, Value>) -> Option<String> {
            for (name, value) in table {
                path.push(name.clone());
                let found = if is_interface(path) {
                    None
                } else if let Value::Object(inner) = value {
                    stray(path, inner)
                } else {
                    Some(path.join("."))
                };
                path.pop();
                if found.is_some() {
                    return found;
                }
            }
            None
        }
        stray(&mut Vec::new(), &self.table)
    }

    /// Returns it as a value: a table.
    #[must_use]
    pub fn to_value(&self) -> Value {
        Value::Object(self.table.clone())
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn interface_settings_are_picked_set_and_unset_by_key() {
        let settings = json!({
            "taskbar": { "edge": "top", "height": 30 },
            "focus": { "model": "click" },
            "windows": { "frame": { "titlebar_buttons": { "left": [], "right": ["close"] } } },
        });
        let mut picked = InterfaceSettings::of(&settings);
        assert_eq!(
            picked.to_value(),
            json!({
                "taskbar": { "edge": "top" },
                "windows": { "frame": { "titlebar_buttons": { "left": [], "right": ["close"] } } },
            })
        );
        assert_eq!(picked.get(&["taskbar", "edge"]), Some(&json!("top")));
        picked.unset(&["windows", "frame", "titlebar_buttons"]);
        picked.set(&["blur", "enabled"], json!(false));
        assert_eq!(
            picked.to_value(),
            json!({ "taskbar": { "edge": "top" }, "blur": { "enabled": false } }),
            "the emptied tables are gone"
        );
        assert_eq!(picked.stray_key(), None);
        picked.set(&["taskbar", "height"], json!(30));
        assert_eq!(picked.stray_key().as_deref(), Some("taskbar.height"));
    }

    #[test]
    fn a_key_is_of_the_interface_if_it_is_one_or_is_inside_one() {
        assert!(is_interface(&["taskbar", "edge"]));
        assert!(is_interface(&[
            "windows",
            "frame",
            "titlebar_buttons",
            "left"
        ]));
        assert!(!is_interface(&["taskbar"]), "the table holds more");
        assert!(!is_interface(&["taskbar", "height"]));
    }
}
