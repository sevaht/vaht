//! What changing an interface variant writes (02 §10.3).

use serde_json::Value;
use vaht_ipc::interface::{InterfaceKey, KEYS, setting_of};
use vaht_ipc::{
    ConfigEdit, ConfigPath, Interface, InterfaceSettings, InterfaceVariantName, InterfaceVariants,
    InterfaceWithVariants, ProfileFields, Scope, VariantFamily as _,
};

use super::variants::Variant;
use super::{OutputsWindow, Part, edit_value};

/// A change to an interface variant, which the person made.
#[derive(Debug, Clone, PartialEq)]
pub enum InterfaceVariantChange {
    /// It has all it leaves out from this other.
    Parent(InterfaceVariantName),
    /// The setting at this key is so.
    Setting {
        /// The key.
        key: InterfaceKey,
        /// All it says there; none to have the parent's.
        value: Option<Value>,
    },
    /// It says itself all it has from its parent, whose parent then is its own.
    AbsorbParent,
    /// It says nothing itself: all is as its parent has it.
    Reset,
}

/// Returns the edit that has the setting `rest` of the variant `name` say
/// `value`, or nothing; none for the built-in one.
fn said<Part: AsRef<str>>(
    name: &InterfaceVariantName,
    rest: &[Part],
    value: Option<Value>,
) -> Option<ConfigEdit> {
    let path = InterfaceVariants::key_of(name, rest)?;
    Some(match value {
        Some(value) => ConfigEdit::Set { path, value },
        None => ConfigEdit::Unset { path },
    })
}

/// Returns `interface`, which variant shows where, with `edits` made, as
/// `settings.toml` would have it.
///
/// # Errors
///
/// Returns what is wrong if an edit is not of it or leaves it unreadable.
pub fn apply_to_shown(interface: &Interface, edits: &[ConfigEdit]) -> Result<Interface, String> {
    edit_value::apply_at(interface, edits, Interface::KEY)
}

/// Returns every setting as the variant `name` has it, the built-in one's being
/// `built_in`.
#[must_use]
pub fn settings_of(
    variants: &InterfaceVariants,
    built_in: &InterfaceSettings,
    name: &InterfaceVariantName,
) -> InterfaceSettings {
    let mut settings = built_in.clone();
    settings.lay(&variants.resolved(name));
    settings
}

/// Returns the settings the variant `name` has from its parent that the parent
/// says itself: those it takes on when it absorbs it.
#[must_use]
pub fn absorbed(variants: &InterfaceVariants, name: &InterfaceVariantName) -> Vec<InterfaceKey> {
    let Some(said) = variants.get(name) else {
        return Vec::new();
    };
    variants
        .parent_of(name)
        .and_then(|parent| variants.get(&parent))
        .map(|parent| {
            parent
                .settings
                .said()
                .map(|(key, _)| key)
                .filter(|key| said.settings.get(key).is_none())
                .collect()
        })
        .unwrap_or_default()
}

/// Returns the change `edit` makes to the variant `name`, whose settings are in
/// the end from the `built_in` ones; none if that is as it is already.
///
/// `edit` is of a setting, or of part of one that is a table, at its key within
/// a variant; taking one away has it as the parent does. A setting is said
/// whole, and is left to the parent where it has the same.
#[must_use]
pub fn setting_change(
    variants: &InterfaceVariants,
    built_in: &InterfaceSettings,
    name: &InterfaceVariantName,
    edit: &ConfigEdit,
) -> Option<InterfaceVariantChange> {
    let path = edit.path().parts();
    let key = setting_of(path)?;
    let now = settings_of(variants, built_in, name);
    let inherited = settings_of(
        variants,
        built_in,
        &variants.parent_of(name).unwrap_or_default(),
    );
    let mut wanted = now.clone();
    match edit {
        ConfigEdit::Set { value, .. } => wanted.set(path, value.clone()),
        ConfigEdit::Unset { .. } => match inherited.get(path) {
            Some(value) => wanted.set(path, value.clone()),
            None => wanted.unset(path),
        },
    }
    let is_said = variants
        .get(name)
        .is_some_and(|variant| variant.settings.get(key).is_some());
    let value = wanted
        .get(key)
        .filter(|value| inherited.get(key) != Some(value))
        .cloned();
    let is_so = wanted.get(key) == now.get(key) && is_said == value.is_some();
    (!is_so).then_some(InterfaceVariantChange::Setting { key, value })
}

impl Variant for InterfaceVariantName {
    type Change = InterfaceVariantChange;
    type Family = InterfaceVariants;
    type Choices = Interface;
    type Shown = InterfaceWithVariants;

    const KIND: &str = "interface variant";
    const PART: Part = Part::Interface;

    fn shown_in(window: &OutputsWindow) -> InterfaceWithVariants {
        window.shown_interface_with_variants()
    }

    fn edit_shown(
        window: &mut OutputsWindow,
        edits: Vec<ConfigEdit>,
    ) -> Result<Vec<ConfigEdit>, String> {
        window.edit_interface(edits)
    }

    fn scopes_in_settings(&self, window: &OutputsWindow) -> Vec<Scope> {
        scopes_assigned(&window.settings_now().general_interface, self)
    }

    fn scopes_in_profile(&self, fields: &ProfileFields) -> Vec<Scope> {
        fields
            .interface
            .as_deref()
            .map(|interface| scopes_assigned(interface, self))
            .unwrap_or_default()
    }

    fn scopes_in(&self, shown: &InterfaceWithVariants) -> Vec<Scope> {
        shown.scopes_assigned(self)
    }

    fn choices(shown: &InterfaceWithVariants) -> &Interface {
        &shown.interface
    }

    fn family(shown: &InterfaceWithVariants) -> &InterfaceVariants {
        &shown.variants
    }

    fn shown_at(shown: &InterfaceWithVariants, scope: &Scope) -> Self {
        shown.variant_of(scope)
    }

    fn assigned_to(shown: &InterfaceWithVariants, scope: &Scope) -> Option<Self> {
        shown.assigned_to(scope)
    }

    fn assigning(
        _shown: &InterfaceWithVariants,
        scope: &Scope,
        variant: Option<&Self>,
    ) -> Vec<ConfigEdit> {
        vec![Interface::assigning(scope, variant)]
    }

    fn given_name(&self) -> Option<&str> {
        (!self.is_built_in()).then(|| self.as_str())
    }

    fn beside(&self, name: &str) -> Self {
        Self::named(name)
    }

    fn said(&self, family: &InterfaceVariants) -> Option<Value> {
        serde_json::to_value(family.get(self)?).ok()
    }

    fn key(&self, rest: &[&str]) -> Option<ConfigPath> {
        InterfaceVariants::key_of(self, rest)
    }

    fn unusable_name(&self) -> Option<String> {
        InterfaceVariants::check_name(self.as_str())
            .err()
            .map(|error| error.to_string())
    }

    fn apply(
        family: &InterfaceVariants,
        edits: &[ConfigEdit],
    ) -> Result<InterfaceVariants, String> {
        edit_value::apply_at(family, edits, InterfaceVariants::KEY)
    }

    fn edits(
        &self,
        family: &InterfaceVariants,
        change: &InterfaceVariantChange,
    ) -> Vec<ConfigEdit> {
        match change {
            InterfaceVariantChange::Parent(parent) => {
                let written = parent.given_name().map(Value::from);
                said(self, &["parent"], written).into_iter().collect()
            }
            InterfaceVariantChange::Setting { key, value } => {
                said(self, key, value.clone()).into_iter().collect()
            }
            InterfaceVariantChange::AbsorbParent => family
                .without_parent(self)
                .map(|variant| {
                    serde_json::to_value(variant).expect("a variant is plain data JSON holds")
                })
                .and_then(|variant| said::<&str>(self, &[], Some(variant)))
                .into_iter()
                .collect(),
            InterfaceVariantChange::Reset => KEYS
                .into_iter()
                .filter(|key| {
                    family
                        .get(self)
                        .is_some_and(|variant| variant.settings.get(key).is_some())
                })
                .filter_map(|key| said(self, key, None))
                .collect(),
        }
    }

    fn having_parent(parent: Self) -> InterfaceVariantChange {
        InterfaceVariantChange::Parent(parent)
    }

    fn absorbing_parent() -> InterfaceVariantChange {
        InterfaceVariantChange::AbsorbParent
    }
}

/// Returns the scopes `interface` assigns `name` to.
fn scopes_assigned(interface: &Interface, name: &InterfaceVariantName) -> Vec<Scope> {
    InterfaceWithVariants {
        interface: interface.clone(),
        ..InterfaceWithVariants::default()
    }
    .scopes_assigned(name)
}

#[cfg(test)]
mod tests {
    use rstest::rstest;
    use serde_json::json;
    use vaht_ipc::DisplayNames;
    use vaht_ipc::interface::{BLUR, TASKBAR_EDGE, TASKBAR_ROWS, TITLEBAR_BUTTONS};

    use super::*;
    use crate::outputs::variants::{NewVariant, parent_once_absorbed};

    /// Returns the variant `name`.
    fn named(name: &str) -> InterfaceVariantName {
        InterfaceVariantName::named(name)
    }

    /// Returns what the built-in variant has of the settings the tests use.
    fn built_in() -> InterfaceSettings {
        InterfaceSettings::of(&json!({
            "taskbar": { "edge": "bottom", "rows": 1 },
            "windows": { "frame": { "titlebar_buttons": { "left": [], "right": ["close"] } } },
        }))
    }

    /// Every output shows `plain`, the parent of `top`.
    fn now() -> InterfaceWithVariants {
        InterfaceWithVariants {
            interface: Interface {
                variant: Some(named("plain")),
                ..Interface::default()
            },
            variants: serde_json::from_value(json!({
                "plain": { "blur": { "enabled": false }, "taskbar": { "rows": 2 } },
                "top": { "parent": "plain", "taskbar": { "edge": "top" } },
            }))
            .expect("the test's JSON has the type's shape"),
            displays: DisplayNames::default(),
        }
    }

    /// Returns the variants of `now` with `change` made to `name`.
    fn changed(name: &str, change: &InterfaceVariantChange) -> InterfaceVariants {
        let variants = now().variants;
        let edits = named(name).edits(&variants, change);
        InterfaceVariantName::apply(&variants, &edits).expect("the edits are of variants")
    }

    /// Returns the change setting `path` to `value` (none: taking it away) makes
    /// to `name`.
    fn setting(name: &str, path: &str, value: Option<Value>) -> Option<InterfaceVariantChange> {
        let path = ConfigPath::parse(path).expect("the test's key is well-formed");
        let edit = match value {
            Some(value) => ConfigEdit::Set { path, value },
            None => ConfigEdit::Unset { path },
        };
        setting_change(&now().variants, &built_in(), &named(name), &edit)
    }

    /// Returns the change that says the taskbar is along `edge` (none: leaves it
    /// to the parent).
    fn edge_change(edge: Option<&str>) -> InterfaceVariantChange {
        InterfaceVariantChange::Setting {
            key: TASKBAR_EDGE,
            value: edge.map(Value::from),
        }
    }

    #[rstest]
    #[case::its_own("top", json!("bottom"), Some(edge_change(None)))]
    #[case::one_as_it_is("top", json!("top"), None)]
    #[case::another("plain", json!("top"), Some(edge_change(Some("top"))))]
    #[case::the_built_in_ones_own("built-in", json!("bottom"), None)]
    #[case::of_the_built_in_one("built-in", json!("top"), Some(edge_change(Some("top"))))]
    fn a_setting_the_parent_has_the_same_is_left_to_it(
        #[case] name: &str,
        #[case] edge: Value,
        #[case] change: Option<InterfaceVariantChange>,
    ) {
        assert_eq!(setting(name, "taskbar.edge", Some(edge)), change);
    }

    #[test]
    fn part_of_a_setting_that_is_a_table_is_said_with_the_rest_of_it() {
        let left = "windows.frame.titlebar_buttons.left";
        assert_eq!(
            setting("top", left, Some(json!(["icon"]))),
            Some(InterfaceVariantChange::Setting {
                key: TITLEBAR_BUTTONS,
                value: Some(json!({ "left": ["icon"], "right": ["close"] })),
            })
        );
        assert_eq!(setting("top", left, None), None, "it is the parent's");
        assert_eq!(setting("top", "taskbar.height", Some(json!(3))), None);
    }

    #[test]
    fn a_setting_taken_away_and_a_reset_leave_all_to_the_parent() {
        let taken = setting("top", "taskbar.edge", None).expect("it says it");
        for change in [taken, InterfaceVariantChange::Reset] {
            let variants = changed("top", &change);
            let after = variants.get(&named("top")).expect("it is there");
            assert!(after.settings.get(TASKBAR_EDGE).is_none(), "{change:?}");
            assert_eq!(after.parent, Some(named("plain")), "{change:?}");
        }
    }

    #[test]
    fn a_variant_that_absorbs_its_parent_has_the_same_and_no_longer_follows_it() {
        let top = named("top");
        let before = now().variants;
        assert_eq!(absorbed(&before, &top), [TASKBAR_ROWS, BLUR]);
        assert_eq!(
            parent_once_absorbed(&before, &top),
            Some(InterfaceVariantName::default())
        );
        assert_eq!(parent_once_absorbed(&before, &named("plain")), None);
        let after = changed("top", &InterfaceVariantChange::AbsorbParent);
        assert_eq!(after.resolved(&top), before.resolved(&top));
        assert_eq!(absorbed(&after, &top), [] as [&[&str]; 0]);
        let changed = InterfaceVariantChange::Setting {
            key: TASKBAR_ROWS,
            value: Some(json!(3)),
        };
        let edits = named("plain").edits(&after, &changed);
        let later = InterfaceVariantName::apply(&after, &edits).expect("the edits are of variants");
        assert_eq!(later.resolved(&top), before.resolved(&top));
    }

    #[test]
    fn a_new_variant_has_the_change_and_is_shown_where_asked() {
        let now = now();
        let dp2 = Scope::output("DP-2");
        let new = NewVariant {
            parent: InterfaceVariantName::default(),
            change: setting("built-in", "taskbar.edge", Some(json!("top"))),
            scope: Some(dp2.clone()),
        };
        assert_eq!(new.edits(&now, "top"), None, "there is one");
        assert_eq!(new.edits(&now, "built-in"), None);
        let edits = new.edits(&now, "mine").expect("the name is free");
        let after = InterfaceWithVariants {
            interface: apply_to_shown(&now.interface, &edits.shown).expect("of the interface"),
            variants: InterfaceVariantName::apply(&now.variants, &edits.variant)
                .expect("of variants"),
            displays: DisplayNames::default(),
        };
        assert_eq!(after.variant_of(&dp2), named("mine"));
        assert_eq!(after.variant_of(&Scope::default()), named("plain"));
        assert_eq!(
            after.variants.resolved(&named("mine")).to_value(),
            json!({ "taskbar": { "edge": "top" } })
        );
    }
}
