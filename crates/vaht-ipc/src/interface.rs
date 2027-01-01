//! The interface settings, in variants that outputs show (02 §10.3).
//!
//! They are those a person sets once to suit themselves and keeps whatever the
//! style: the taskbar's edge, what it holds, the titlebar's buttons. An
//! *interface variant* says some of them under a name, as a style variant says
//! choices of a style's options; `settings.toml` holds them by name
//! (`[interface_variants.compact]`). One variant is *built in*: it has every
//! setting at vaht's own value and cannot be changed. A variant can have
//! another as its *parent*, and has what that has of all it leaves out.
//!
//! Which variant shows where is the `interface` table ([`Interface`]), in
//! `settings.toml` or in an output profile that carries its own.

use std::collections::BTreeMap;
use std::fmt;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use crate::variant_family::unused_variant_name;
use crate::{
    CommonChoices, ConfigEdit, ConfigPath, DisplayNames, OwnChoices, Scope, Scoped, UsesOfRemoved,
    VariantFamily, VariantNameError, VariantProblem, WorkspaceNumber, check_variant_name,
};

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

/// Returns whether `key` is the interface key `interface`, or inside it.
fn is_within<Part: AsRef<str>>(interface: InterfaceKey, key: &[Part]) -> bool {
    key.len() >= interface.len()
        && interface
            .iter()
            .zip(key)
            .all(|(wanted, part)| *wanted == part.as_ref())
}

/// Some of the interface settings, each by its key ([`KEYS`]), nested as a
/// variant nests them: `{ taskbar = { edge = "top" } }`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(transparent)]
pub struct InterfaceSettings {
    /// The tables and values, by key.
    table: Map<String, Value>,
}

impl InterfaceSettings {
    /// Returns the interface settings `table` says, without all else in it.
    #[must_use]
    pub fn of(table: &Value) -> Self {
        let mut picked = Self::default();
        for key in KEYS {
            let found = key.iter().try_fold(table, |node, part| node.get(part));
            if let Some(value) = found {
                picked.set(key, value.clone());
            }
        }
        picked
    }

    /// Says what `over` says too, in place of what these said of it.
    ///
    /// A setting that is a table is said whole.
    pub fn lay(&mut self, over: &Self) {
        for key in KEYS {
            if let Some(value) = over.get(key) {
                self.set(key, value.clone());
            }
        }
    }

    /// Returns the interface settings these say, in the order of [`KEYS`].
    pub fn said(&self) -> impl Iterator<Item = (InterfaceKey, &Value)> {
        KEYS.into_iter()
            .filter_map(|key| Some((key, self.get(key)?)))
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

    /// Returns it as a value: a table.
    #[must_use]
    pub fn to_value(&self) -> Value {
        Value::Object(self.table.clone())
    }
}

/// Returns the interface setting `key` is, or is inside of (a titlebar side,
/// `windows.frame.titlebar_buttons.left`).
#[must_use]
pub fn setting_of<Part: AsRef<str>>(key: &[Part]) -> Option<InterfaceKey> {
    KEYS.into_iter().find(|interface| is_within(interface, key))
}

/// What names an interface variant.
#[derive(
    Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, JsonSchema,
)]
#[serde(transparent)]
pub struct InterfaceVariantName(String);

impl InterfaceVariantName {
    /// The name of the built-in one, which no other can have.
    pub const BUILT_IN: &str = "built-in";

    /// Returns the variant `name`.
    #[must_use]
    pub fn named(name: &str) -> Self {
        Self(name.to_owned())
    }

    /// Returns whether it is the built-in one, which cannot be changed.
    #[must_use]
    pub fn is_built_in(&self) -> bool {
        self.0 == Self::BUILT_IN
    }

    /// Returns it as it is written.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// Returns what people are shown it is called.
    #[must_use]
    pub fn title(&self) -> &str {
        if self.is_built_in() {
            "Built-in"
        } else {
            &self.0
        }
    }
}

impl Default for InterfaceVariantName {
    fn default() -> Self {
        Self::named(Self::BUILT_IN)
    }
}

impl fmt::Display for InterfaceVariantName {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.0)
    }
}

/// What an interface variant says itself.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize, JsonSchema)]
pub struct InterfaceVariant {
    /// The variant it has all it leaves out from; the built-in one when absent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parent: Option<InterfaceVariantName>,
    /// Its settings.
    #[serde(flatten)]
    pub settings: InterfaceSettings,
}

/// What can have another interface variant as its parent.
pub trait ChildVariant {
    /// Returns the parent it names; none for the built-in one.
    fn parent(&self) -> Option<&InterfaceVariantName>;
}

impl ChildVariant for InterfaceVariant {
    fn parent(&self) -> Option<&InterfaceVariantName> {
        self.parent.as_ref()
    }
}

/// Every interface variant there is but the built-in one, by name.
///
/// What each says is `Variant`: the settings as they are sent
/// ([`InterfaceVariant`]), or as vaht reads them.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(transparent)]
pub struct InterfaceVariants<Variant = InterfaceVariant>(BTreeMap<InterfaceVariantName, Variant>);

impl<Variant> Default for InterfaceVariants<Variant> {
    fn default() -> Self {
        Self(BTreeMap::new())
    }
}

impl InterfaceVariants {
    /// The key of `settings.toml` they are at.
    pub const KEY: &str = "interface_variants";

    /// Returns whether the setting at `key`, its parts, is part of an interface
    /// variant.
    #[must_use]
    pub fn is_key<Part: AsRef<str>>(key: &[Part]) -> bool {
        key.first().is_some_and(|first| first.as_ref() == Self::KEY)
    }

    /// Returns the settings the variant `name` or a parent of it says; each
    /// other is as vaht has it built in.
    #[must_use]
    pub fn resolved(&self, name: &InterfaceVariantName) -> InterfaceSettings {
        let mut resolved = InterfaceSettings::default();
        for variant in self
            .lineage(name)
            .iter()
            .rev()
            .filter_map(|name| self.get(name))
        {
            resolved.lay(&variant.settings);
        }
        resolved
    }

    /// Returns what the variant `child` is to say itself to have all it has now
    /// once its parent is removed, and that one's parent is its own.
    ///
    /// None for one that has no parent but the built-in one.
    #[must_use]
    pub fn without_parent(&self, child: &InterfaceVariantName) -> Option<InterfaceVariant> {
        let said = self.get(child)?;
        let removed = self.parent_of(child)?;
        let mut settings = self.get(&removed)?.settings.clone();
        settings.lay(&said.settings);
        let parent = self.heir_of(&removed);
        Some(InterfaceVariant {
            // One that is the parent of its own parent is left with none.
            parent: (!parent.is_built_in() && parent != *child).then_some(parent),
            settings,
        })
    }

    /// Checks that a variant can be called `name`.
    ///
    /// # Errors
    ///
    /// Returns why it cannot.
    pub fn check_name(name: &str) -> Result<(), VariantNameError> {
        if InterfaceVariantName::named(name).is_built_in() {
            return Err(VariantNameError::BuiltIn);
        }
        check_variant_name(name)
    }

    /// Returns a name no variant has: `wanted`, or that and a number.
    #[must_use]
    pub fn unused_name(&self, wanted: &str) -> InterfaceVariantName {
        InterfaceVariantName(unused_variant_name(wanted, |name| {
            !self.contains(&InterfaceVariantName::named(name))
        }))
    }

    /// Returns the key of the setting `rest` of the variant `name`, or without
    /// one the variant's own.
    ///
    /// None for the built-in one, or where a part is empty.
    #[must_use]
    pub fn key_of<Part: AsRef<str>>(
        name: &InterfaceVariantName,
        rest: &[Part],
    ) -> Option<ConfigPath> {
        if name.is_built_in() {
            return None;
        }
        ConfigPath::from_parts(
            [Self::KEY, name.as_str()]
                .into_iter()
                .chain(rest.iter().map(AsRef::as_ref))
                .map(str::to_owned)
                .collect(),
        )
    }
}

impl<Variant: ChildVariant> InterfaceVariants<Variant> {
    /// Returns what the variant `name` says; none for the built-in one, and
    /// where there is no such variant.
    #[must_use]
    pub fn get(&self, name: &InterfaceVariantName) -> Option<&Variant> {
        self.0.get(name).filter(|_| !name.is_built_in())
    }

    /// Returns what each variant but the built-in one says, by name.
    pub fn iter(&self) -> impl Iterator<Item = (&InterfaceVariantName, &Variant)> {
        self.0.iter().filter(|(name, _)| !name.is_built_in())
    }

    /// Returns each variant's name, the built-in one's first.
    pub fn names(&self) -> impl Iterator<Item = InterfaceVariantName> {
        std::iter::once(InterfaceVariantName::default())
            .chain(self.iter().map(|(name, _)| name.clone()))
    }

    /// Returns what is wrong with the variants' names and parents.
    #[must_use]
    pub fn problems(&self) -> Vec<VariantProblem<InterfaceVariantName>> {
        self.0
            .keys()
            .filter_map(|variant| {
                if variant.is_built_in() {
                    let variant = variant.clone();
                    return Some(VariantProblem::BuiltIn { variant });
                }
                self.problem_of(variant)
            })
            .collect()
    }
}

impl<Variant: ChildVariant> VariantFamily for InterfaceVariants<Variant> {
    type Name = InterfaceVariantName;

    fn contains(&self, name: &InterfaceVariantName) -> bool {
        name.is_built_in() || self.0.contains_key(name)
    }

    fn parent_of(&self, name: &InterfaceVariantName) -> Option<InterfaceVariantName> {
        Some(self.get(name)?.parent().cloned().unwrap_or_default())
    }

    fn built_in_for(&self, _name: &InterfaceVariantName) -> InterfaceVariantName {
        InterfaceVariantName::default()
    }

    fn named_beside(&self, _name: &InterfaceVariantName) -> Vec<InterfaceVariantName> {
        self.names().filter(|name| !name.is_built_in()).collect()
    }
}

/// The interface variant a scope shows.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct InterfaceChoice {
    /// The variant; none where it shows a wider scope's.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub variant: Option<InterfaceVariantName>,
}

/// The interface variants one output shows.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct OutputInterface {
    /// The output's usual variant; none where it shows every output's.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub variant: Option<InterfaceVariantName>,
    /// The workspaces on which it shows another, by number.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub workspaces: BTreeMap<WorkspaceNumber, InterfaceChoice>,
}

/// Which interface variant shows where: the `interface` table.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct Interface {
    /// The variant every output shows, by its name in `interface_variants`; the
    /// built-in one when absent.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub variant: Option<InterfaceVariantName>,
    /// The workspaces, by number, on which every output without a variant of its
    /// own shows another.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub workspaces: BTreeMap<WorkspaceNumber, InterfaceChoice>,
    /// The outputs, by connector or display, with variants of their own.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub outputs: BTreeMap<String, OutputInterface>,
}

impl Interface {
    /// The table of `settings.toml` it is.
    pub const KEY: &str = "interface";

    /// Returns whether the setting at `key`, its parts, is of which interface
    /// variant shows where.
    #[must_use]
    pub fn is_key<Part: AsRef<str>>(key: &[Part]) -> bool {
        key.first().is_some_and(|first| first.as_ref() == Self::KEY)
    }

    /// Returns the key that names the variant `scope` shows.
    ///
    /// # Panics
    ///
    /// Never: a setting within any scope's choice is named.
    #[must_use]
    pub fn variant_key(scope: &Scope) -> ConfigPath {
        scope
            .interface_key(&["variant"])
            .expect("a setting within any scope's choice is named")
    }

    /// Returns the edit that has `scope` show `variant`, or without one the
    /// next wider scope's.
    ///
    /// Every output on every workspace shows the built-in one when nothing is
    /// said.
    #[must_use]
    pub fn assigning(scope: &Scope, variant: Option<&InterfaceVariantName>) -> ConfigEdit {
        let path = Self::variant_key(scope);
        match variant {
            Some(variant) if !(variant.is_built_in() && scope.is_everywhere()) => ConfigEdit::Set {
                path,
                value: variant.as_str().into(),
            },
            _ => ConfigEdit::Unset { path },
        }
    }
}

impl Scoped for Interface {
    type Choice = InterfaceChoice;

    fn common_choices(&self) -> CommonChoices<'_, InterfaceChoice> {
        CommonChoices {
            usual: InterfaceChoice {
                variant: self.variant.clone(),
            },
            workspaces: &self.workspaces,
        }
    }

    fn own_choices(&self) -> impl Iterator<Item = (&str, OwnChoices<'_, InterfaceChoice>)> {
        self.outputs.iter().map(|(connector, own)| {
            let choices = OwnChoices {
                usual: own.variant.clone().map(|variant| InterfaceChoice {
                    variant: Some(variant),
                }),
                workspaces: &own.workspaces,
            };
            (connector.as_str(), choices)
        })
    }

    fn says_something(choice: &InterfaceChoice) -> bool {
        choice.variant.is_some()
    }
}

/// Which interface variant shows where, and the variants there are.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct InterfaceWithVariants {
    /// The variant each scope is assigned.
    pub interface: Interface,
    /// Every interface variant there is.
    pub variants: InterfaceVariants,
    /// What the displays are called that the interface may name.
    pub displays: DisplayNames,
}

impl InterfaceWithVariants {
    /// Returns the variant `scope` shows: its own, or the next wider scope's.
    #[must_use]
    pub fn variant_of(&self, scope: &Scope) -> InterfaceVariantName {
        // An empty connector is no output's: what every output shows there.
        let connector = scope.output.as_deref().unwrap_or_default();
        self.interface
            .shown_on(connector, scope.workspace, &self.displays)
            .choice
            .variant
            .unwrap_or_default()
    }

    /// Returns the variant assigned to `scope` itself; none where it shows the
    /// next wider scope's.
    #[must_use]
    pub fn assigned_to(&self, scope: &Scope) -> Option<InterfaceVariantName> {
        (scope.is_everywhere() || self.interface.has_own(scope)).then(|| self.variant_of(scope))
    }

    /// Returns the scopes the variant `name` is assigned to.
    #[must_use]
    pub fn scopes_assigned(&self, name: &InterfaceVariantName) -> Vec<Scope> {
        self.interface
            .scopes()
            .into_iter()
            .filter(|scope| self.assigned_to(scope).as_ref() == Some(name))
            .collect()
    }

    /// Returns each scope assigned a variant there is none of, and its name.
    #[must_use]
    pub fn missing_variants(&self) -> Vec<(Scope, InterfaceVariantName)> {
        self.interface
            .scopes()
            .into_iter()
            .filter_map(|scope| Some((scope.clone(), self.assigned_to(&scope)?)))
            .filter(|(_, name)| !self.variants.contains(name))
            .collect()
    }
}

/// One change to an interface variant that whatever names it follows.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "edit", rename_all = "kebab-case", deny_unknown_fields)]
pub enum InterfaceVariantEdit {
    /// Gives it another name, also in what shows it, in the settings and every
    /// output profile, and in those whose parent it is.
    Rename {
        /// Its name now.
        from: InterfaceVariantName,
        /// Its new name.
        to: InterfaceVariantName,
    },
    /// Has it say itself all it has from its parent, whose parent then is its
    /// own: it is the same, and no longer follows that one.
    AbsorbParent {
        /// Its name.
        name: InterfaceVariantName,
    },
    /// Removes it.
    Remove {
        /// Its name.
        name: InterfaceVariantName,
        /// What becomes of all that uses it.
        #[serde(default)]
        uses: UsesOfRemoved,
    },
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    /// Returns the variant `name`.
    fn named(name: &str) -> InterfaceVariantName {
        InterfaceVariantName::named(name)
    }

    /// DP-2 shows `top`, and on workspace 2 `plain`; every output on workspace 3
    /// shows `gone`, which there is none of. `top` has the rest from `plain`.
    fn told() -> InterfaceWithVariants {
        InterfaceWithVariants {
            interface: toml::from_str(
                "[outputs.DP-2]\nvariant = \"top\"\n\
                 [outputs.DP-2.workspaces.2]\nvariant = \"plain\"\n\
                 [workspaces.3]\nvariant = \"gone\"\n",
            )
            .expect("the test's TOML is well-formed"),
            variants: serde_json::from_value(json!({
                "plain": {
                    "blur": { "enabled": false },
                    "taskbar": { "edge": "bottom", "rows": 2 },
                },
                "top": { "parent": "plain", "taskbar": { "edge": "top" } },
            }))
            .expect("the test's JSON has the type's shape"),
            displays: DisplayNames::default(),
        }
    }

    /// Returns workspace `number`.
    fn workspace(number: usize) -> Option<WorkspaceNumber> {
        number.to_string().parse().ok()
    }

    #[test]
    fn settings_are_picked_set_and_unset_by_key() {
        let mut picked = InterfaceSettings::of(&json!({
            "taskbar": { "edge": "top", "height": 30 },
            "focus": { "model": "click" },
            "windows": { "frame": { "titlebar_buttons": { "left": [], "right": ["close"] } } },
        }));
        assert_eq!(picked.get(&["taskbar", "height"]), None, "not one of them");
        assert_eq!(picked.get(&["taskbar", "edge"]), Some(&json!("top")));
        picked.unset(TITLEBAR_BUTTONS);
        picked.set(BLUR, json!(false));
        assert_eq!(
            picked.to_value(),
            json!({ "taskbar": { "edge": "top" }, "blur": { "enabled": false } }),
            "the emptied tables are gone"
        );
    }

    #[test]
    fn a_variant_has_what_its_parent_has_and_its_own_over_that() {
        let variants = told().variants;
        assert_eq!(
            variants.resolved(&named("top")).to_value(),
            json!({ "blur": { "enabled": false }, "taskbar": { "edge": "top", "rows": 2 } })
        );
        assert!(variants.resolved(&named("gone")).is_empty(), "as built in");
        let titles: Vec<String> = variants
            .names()
            .map(|name| name.title().to_owned())
            .collect();
        assert_eq!(titles, ["Built-in", "plain", "top"]);
        assert_eq!(
            variants.parents_for(&named("plain")),
            [InterfaceVariantName::default()],
            "not top, which has it from plain"
        );
    }

    #[test]
    fn a_variant_has_all_it_had_once_its_parent_is_removed() {
        let mut variants = told().variants;
        let top = named("top");
        let before = variants.resolved(&top);
        let without = variants.without_parent(&top).expect("its parent is plain");
        assert_eq!(without.parent, None, "the built-in one");
        variants.0.remove(&named("plain"));
        variants.0.insert(top.clone(), without);
        assert_eq!(variants.resolved(&top), before);
    }

    #[test]
    fn an_output_shows_the_variant_of_the_narrowest_scope_with_one() {
        let told = told();
        let shown = |output: &str, number| {
            told.variant_of(&Scope {
                output: Some(output.to_owned()),
                workspace: workspace(number),
            })
        };
        assert_eq!(shown("DP-2", 1), named("top"));
        assert_eq!(shown("DP-2", 2), named("plain"));
        assert_eq!(
            shown("DP-2", 3),
            named("top"),
            "its own before a workspace's"
        );
        assert_eq!(shown("HDMI-1", 1), InterfaceVariantName::default());
        assert_eq!(shown("HDMI-1", 3), named("gone"));
        assert_eq!(told.assigned_to(&Scope::output("HDMI-1")), None);
        assert_eq!(told.scopes_assigned(&named("top")), [Scope::output("DP-2")]);
        let third = Scope {
            output: None,
            workspace: workspace(3),
        };
        assert_eq!(told.missing_variants(), [(third.clone(), named("gone"))]);
        assert_eq!(
            third.interface_key(&["variant"]).map(|key| key.to_string()),
            Some("interface.workspaces.3.variant".to_owned())
        );
    }

    #[test]
    fn the_built_in_variant_is_named_and_has_no_settings_of_its_own() {
        let built_in = InterfaceVariantName::default();
        assert!(told().variants.contains(&built_in));
        assert_eq!(InterfaceVariants::key_of(&built_in, TASKBAR_EDGE), None);
        assert_eq!(
            InterfaceVariants::key_of(&named("red tint"), TASKBAR_EDGE).map(|key| key.to_string()),
            Some("interface_variants.\"red tint\".taskbar.edge".to_owned())
        );
        assert_eq!(
            setting_of(&["windows", "frame", "titlebar_buttons", "left"]),
            Some(TITLEBAR_BUTTONS)
        );
        assert_eq!(setting_of(&["taskbar", "height"]), None);
    }
}
