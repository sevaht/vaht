//! The interface settings: those a person sets once to suit themselves and
//! keeps whatever the style (02 §10.3). They are ordinary settings of
//! `settings.toml`, by these keys, for every output on every workspace; any
//! output, workspace, or output on a workspace may say others of its own in
//! the `interface` table, each only those that differ. The root menu's
//! Interface list and the Output settings window's Interface tab change them, and an
//! output profile may carry its own: [`InterfaceSettings`].

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use crate::{Scope, WorkspaceNumber};

/// The table, in `settings.toml`, of the interface settings of the scopes
/// narrower than every output on every workspace.
pub const SCOPED_TABLE: &str = "interface";
/// The table, there or in a profile's, of each output's own.
const OUTPUTS: &str = "outputs";
/// The table of each workspace's own, there or in an output's.
const WORKSPACES: &str = "workspaces";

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
/// Whether dragging to the middle of the top edge shows the picker of layouts.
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

/// Returns whether `key` belongs to an interface setting.
///
/// That is so if it is one, or inside one (a titlebar side,
/// `windows.frame.titlebar_buttons.left`), or is the `interface` table of
/// narrower scopes or inside it.
#[must_use]
pub fn is_interface<Part: AsRef<str>>(key: &[Part]) -> bool {
    key.first()
        .is_some_and(|first| first.as_ref() == SCOPED_TABLE)
        || is_every_outputs(key)
}

/// Returns whether `key` is an interface setting's as every output has it,
/// or inside one.
fn is_every_outputs<Part: AsRef<str>>(key: &[Part]) -> bool {
    KEYS.iter().any(|interface| is_within(interface, key))
}

/// Returns whether `key` is the interface key `interface`, or inside it.
fn is_within<Part: AsRef<str>>(interface: InterfaceKey, key: &[Part]) -> bool {
    key.len() >= interface.len()
        && interface
            .iter()
            .zip(key)
            .all(|(wanted, part)| *wanted == part.as_ref())
}

/// Interface settings of every scope, as a profile carries them.
///
/// Some of the interface keys, nested as `settings.toml` nests them, for every
/// output on every workspace (`{ taskbar = { edge = "top" } }`), and beside
/// them the tables of narrower scopes, as `settings.toml`'s `interface` table
/// has them (`outputs = { DP-2 = { taskbar = { edge = "bottom" } } }`). While
/// the profile is in use, a key no scope says is at its default.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(transparent)]
pub struct InterfaceSettings {
    /// The tables and values, by key.
    table: Map<String, Value>,
}

impl InterfaceSettings {
    /// Returns those of the interface settings `settings` (a whole
    /// `settings.toml`, as a value) says, for every scope.
    #[must_use]
    pub fn of(settings: &Value) -> Self {
        let mut picked = Self::default();
        picked.pick(&Scope::default(), settings);
        if let Some(scoped) = settings.get(SCOPED_TABLE) {
            for scope in Self::scopes_in(scoped) {
                let table = scope
                    .interface_table()
                    .iter()
                    .try_fold(scoped, |node, part| node.get(part));
                if let Some(table) = table {
                    picked.pick(&scope, table);
                }
            }
        }
        picked
    }

    /// Takes the interface keys `table` says into the scope's own.
    fn pick(&mut self, scope: &Scope, table: &Value) {
        for key in KEYS {
            let found = key.iter().try_fold(table, |node, part| node.get(part));
            if let Some(value) = found {
                self.set(&Self::key_in(scope, key), value.clone());
            }
        }
    }

    /// Returns the scopes `scoped`, an `interface` table, has a table for,
    /// narrowest last.
    ///
    /// They are each output's, then each of its workspaces', then each
    /// workspace's.
    fn scopes_in(scoped: &Value) -> Vec<Scope> {
        let numbers = |table: Option<&Value>| -> Vec<WorkspaceNumber> {
            table
                .and_then(Value::as_object)
                .into_iter()
                .flat_map(Map::keys)
                .filter_map(|number| number.parse().ok())
                .collect()
        };
        let mut found = Vec::new();
        let outputs = scoped.get(OUTPUTS).and_then(Value::as_object);
        for (connector, own) in outputs.into_iter().flatten() {
            found.push(Scope::output(connector));
            found.extend(
                numbers(own.get(WORKSPACES))
                    .into_iter()
                    .map(|number| Scope {
                        output: Some(connector.clone()),
                        workspace: Some(number),
                    }),
            );
        }
        found.extend(
            numbers(scoped.get(WORKSPACES))
                .into_iter()
                .map(|number| Scope {
                    output: None,
                    workspace: Some(number),
                }),
        );
        found
    }

    /// Returns the key, within these, of the interface setting `key` of
    /// `scope`.
    #[must_use]
    pub fn key_in<Part: AsRef<str>>(scope: &Scope, key: &[Part]) -> Vec<String> {
        let mut parts = scope.interface_table();
        parts.extend(key.iter().map(|part| part.as_ref().to_owned()));
        parts
    }

    /// Returns the scopes narrower than every output on every workspace
    /// that say any interface setting, each output's first.
    #[must_use]
    pub fn scopes(&self) -> Vec<Scope> {
        Self::scopes_in(&self.to_value())
            .into_iter()
            .filter(|scope| !self.own(scope).is_empty())
            .collect()
    }

    /// Returns whether the output `connector` has interface settings of its
    /// own on `workspace`.
    ///
    /// With no workspace it asks about every workspace; with one, only that
    /// one.
    #[must_use]
    pub fn has_own_on(&self, connector: &str, workspace: Option<WorkspaceNumber>) -> bool {
        self.scopes().iter().any(|scope| {
            scope.output.as_deref() == Some(connector)
                && (scope.workspace.is_none() || scope.workspace == workspace)
        })
    }

    /// Returns what `scope` says itself, without what it takes from wider
    /// scopes.
    ///
    /// It is interface keys alone (`{ taskbar = { edge = "top" } }`).
    #[must_use]
    pub fn own(&self, scope: &Scope) -> Self {
        let mut own = Self::default();
        for key in KEYS {
            if let Some(value) = self.get(&Self::key_in(scope, key)) {
                own.set(key, value.clone());
            }
        }
        own
    }

    /// Returns what the output `connector` uses on `workspace`.
    ///
    /// No workspace means one without settings of its own. Each key comes from
    /// the narrowest scope that says it: the output on the workspace, the
    /// output, the workspace, then every output on every workspace. Interface
    /// keys alone; one no scope says is at its default.
    #[must_use]
    pub fn resolved(&self, connector: &str, workspace: Option<WorkspaceNumber>) -> Self {
        let scope = Scope {
            output: Some(connector.to_owned()),
            workspace,
        };
        let mut resolved = Self::default();
        for key in KEYS {
            if let Some((_, value)) = self.said_for(&scope, key) {
                resolved.set(key, value.clone());
            }
        }
        resolved
    }

    /// Returns what `scope` uses at `key` (an interface key, or inside one),
    /// and the scope that says it.
    ///
    /// `scope` itself or the narrowest wider one ([`Scope::widening`]); none if
    /// none does, and it is at its default. A scope saying the interface key
    /// says all of it.
    #[must_use]
    pub fn said_for<Part: AsRef<str>>(
        &self,
        scope: &Scope,
        key: &[Part],
    ) -> Option<(Scope, &Value)> {
        let interface_key = KEYS.iter().find(|interface| is_within(interface, key))?;
        let rest = &key[interface_key.len()..];
        scope.widening().into_iter().find_map(|wider| {
            let whole = self.get(&Self::key_in(&wider, interface_key))?;
            let found = rest
                .iter()
                .try_fold(whole, |node, part| node.get(part.as_ref()));
            Some((wider, found?))
        })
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

    /// Returns the first key it says that is neither an interface setting's
    /// nor a scope's table, if there is one.
    ///
    /// It is written with dots.
    #[must_use]
    pub fn stray_key(&self) -> Option<String> {
        stray_key(&self.to_value())
    }

    /// Returns it as a value: a table.
    #[must_use]
    pub fn to_value(&self) -> Value {
        Value::Object(self.table.clone())
    }

    /// Returns its narrower scopes' tables as `settings.toml`'s `interface`
    /// table has them.
    ///
    /// That is `{ outputs = { ... }, workspaces = { ... } }`.
    ///
    /// None if it has none.
    #[must_use]
    pub fn scoped_table(&self) -> Option<Value> {
        let scoped: Map<String, Value> = [OUTPUTS, WORKSPACES]
            .into_iter()
            .filter_map(|name| Some((name.to_owned(), self.table.get(name)?.clone())))
            .collect();
        (!scoped.is_empty()).then_some(Value::Object(scoped))
    }

    /// Returns it as `settings.toml` would say it: every output's keys as
    /// they are, the narrower scopes' in the `interface` table.
    #[must_use]
    pub fn to_settings_value(&self) -> Value {
        let mut settings = self.own(&Scope::default()).table;
        if let Some(scoped) = self.scoped_table() {
            settings.insert(SCOPED_TABLE.to_owned(), scoped);
        }
        Value::Object(settings)
    }
}

/// Returns the first key in `table` that is no interface setting's, written
/// with dots.
///
/// At its top, the tables of narrower scopes (`outputs`, `workspaces`) holding
/// the same are allowed too. None if every key is one. `table` is a profile's
/// `interface` table, or `settings.toml`'s scoped one (which then has no
/// interface keys at its top).
#[must_use]
pub fn stray_key(table: &Value) -> Option<String> {
    let Value::Object(top) = table else {
        return Some(String::new());
    };
    ScopeTable::Everywhere.stray_in(&mut Vec::new(), top)
}

/// Which scope's table of interface settings a table is: what narrower
/// scopes' it may hold.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ScopeTable {
    /// Every output's on every workspace: it may hold outputs' and
    /// workspaces'.
    Everywhere,
    /// An output's: it may hold its own on workspaces.
    Output,
    /// A workspace's, or an output's on one: it holds no other.
    Workspace,
}

impl ScopeTable {
    /// Returns the scope held by the table `name` within this one, if it may
    /// hold that table.
    ///
    /// The tables are held by their names.
    fn inner(self, name: &str) -> Option<Self> {
        match (self, name) {
            (Self::Everywhere, OUTPUTS) => Some(Self::Output),
            (Self::Everywhere | Self::Output, WORKSPACES) => Some(Self::Workspace),
            (Self::Everywhere | Self::Output | Self::Workspace, _) => None,
        }
    }

    /// Returns whether `name` names a scope of this kind: any connector
    /// names an output, a number a workspace.
    fn is_name(self, name: &str) -> bool {
        match self {
            Self::Everywhere => false,
            Self::Output => true,
            Self::Workspace => name.parse::<WorkspaceNumber>().is_ok(),
        }
    }

    /// Returns the first stray key in `table`, this scope's at `path`.
    fn stray_in(self, path: &mut Vec<String>, table: &Map<String, Value>) -> Option<String> {
        let start = path.len();
        table.iter().find_map(|(name, value)| {
            path.push(name.clone());
            let found = match self.inner(name) {
                Some(inner) => inner.stray_in_each(path, value),
                None => stray_setting(start, path, value),
            };
            path.pop();
            found
        })
    }

    /// Returns the first stray key in `scopes`, at `path`: a table of
    /// scopes of this kind, each by its name.
    fn stray_in_each(self, path: &mut Vec<String>, scopes: &Value) -> Option<String> {
        let Some(scopes) = scopes.as_object() else {
            return Some(path.join("."));
        };
        scopes.iter().find_map(|(name, own)| {
            path.push(name.clone());
            let found = match own.as_object() {
                Some(own) if self.is_name(name) => self.stray_in(path, own),
                Some(_) | None => Some(path.join(".")),
            };
            path.pop();
            found
        })
    }
}

/// Returns the first stray key at `path`, whose scope's table starts after
/// `start` parts, and whose value is `value`.
///
/// One neither an interface key nor a table on the way to one.
fn stray_setting(start: usize, path: &mut Vec<String>, value: &Value) -> Option<String> {
    let key = &path[start..];
    if is_every_outputs(key) {
        return None;
    }
    let leads_to_one = KEYS.iter().any(|interface| {
        interface.len() > key.len()
            && interface
                .iter()
                .zip(key)
                .all(|(wanted, part)| wanted == part)
    });
    match value.as_object() {
        Some(inner) if leads_to_one => inner.iter().find_map(|(name, value)| {
            path.push(name.clone());
            let found = stray_setting(start, path, value);
            path.pop();
            found
        }),
        Some(_) | None => Some(path.join(".")),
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
    fn each_key_comes_from_the_narrowest_scope_that_says_it() {
        let settings = json!({
            "taskbar": { "edge": "bottom", "auto_hide": false, "height": 30 },
            "blur": { "enabled": true },
            "interface": {
                "outputs": {
                    "DP-2": {
                        "taskbar": { "edge": "top" },
                        "workspaces": { "2": { "taskbar": { "auto_hide": true } } },
                    },
                },
                "workspaces": {
                    "2": { "taskbar": { "edge": "left" }, "blur": { "enabled": false } },
                },
            },
        });
        let all = InterfaceSettings::of(&settings);
        let two = "2".parse().ok();
        let resolved = |connector, workspace| all.resolved(connector, workspace).to_value();
        assert_eq!(
            resolved("DP-2", two),
            json!({
                "taskbar": { "edge": "top", "auto_hide": true },
                "blur": { "enabled": false },
            }),
            "the output's edge over the workspace's"
        );
        assert_eq!(
            resolved("DP-2", None),
            json!({
                "taskbar": { "edge": "top", "auto_hide": false },
                "blur": { "enabled": true },
            })
        );
        assert_eq!(
            resolved("HDMI-1", two),
            json!({
                "taskbar": { "edge": "left", "auto_hide": false },
                "blur": { "enabled": false },
            })
        );
        assert_eq!(
            all.scopes(),
            [
                Scope::output("DP-2"),
                Scope {
                    output: Some("DP-2".to_owned()),
                    workspace: two
                },
                Scope {
                    output: None,
                    workspace: two
                },
            ]
        );
        assert_eq!(
            all.own(&Scope::output("DP-2")).to_value(),
            json!({ "taskbar": { "edge": "top" } })
        );
        assert_eq!(all.stray_key(), None);
        let dp2_on_two = Scope {
            output: Some("DP-2".to_owned()),
            workspace: two,
        };
        assert_eq!(
            all.said_for(&dp2_on_two, &["taskbar", "edge"]),
            Some((Scope::output("DP-2"), &json!("top")))
        );
        assert_eq!(
            all.said_for(&dp2_on_two, &["taskbar", "auto_hide"]),
            Some((dp2_on_two.clone(), &json!(true)))
        );
        assert_eq!(
            all.said_for(
                &Scope {
                    output: None,
                    workspace: two
                },
                &["taskbar", "auto_hide"]
            ),
            Some((Scope::default(), &json!(false)))
        );
        assert_eq!(all.said_for(&Scope::default(), &["menus", "icons"]), None);
        assert!(all.has_own_on("DP-2", None));
        assert!(
            !all.has_own_on("HDMI-1", two),
            "workspace 2's is every output's"
        );
        let key = |scope: &Scope| {
            scope
                .interface_key(&["taskbar", "edge"])
                .map(|key| key.to_string())
        };
        assert_eq!(
            key(&Scope::output("DP-2")).as_deref(),
            Some("interface.outputs.DP-2.taskbar.edge")
        );
        assert_eq!(key(&Scope::default()).as_deref(), Some("taskbar.edge"));
    }

    #[test]
    fn a_key_out_of_place_among_the_scopes_is_stray() {
        let stray = |table| stray_key(&table);
        assert_eq!(
            stray(json!({ "outputs": { "DP-2": { "taskbar": { "height": 3 } } } })).as_deref(),
            Some("outputs.DP-2.taskbar.height")
        );
        assert_eq!(
            stray(json!({ "workspaces": { "two": { "taskbar": { "edge": "top" } } } })).as_deref(),
            Some("workspaces.two")
        );
        assert_eq!(
            stray(json!({ "outputs": { "DP-2": { "outputs": {} } } })).as_deref(),
            Some("outputs.DP-2.outputs")
        );
        assert_eq!(
            stray(json!({ "interface": { "taskbar": {} } })).as_deref(),
            Some("interface")
        );
        assert_eq!(
            stray(json!({
                "outputs": { "DP-2": { "workspaces": { "1": { "blur": { "enabled": true } } } } },
            })),
            None
        );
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
        assert!(is_interface(&["interface", "outputs", "DP-2"]));
    }
}
