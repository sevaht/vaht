//! What the window does alike with style variants and with interface variants:
//! making one, naming it, and saying what uses it.
//!
//! A variant is in `settings.toml`, and what shows it in the settings or in an
//! output profile, so a new one's two parts are edited apart
//! ([`NewVariantEdits`]).

use std::fmt;

use serde_json::Value;
use vaht_ipc::{ConfigEdit, ConfigPath, ProfileFields, Scope, Scoped, VariantFamily};

use super::{OutputsWindow, Part};

/// What names a variant of a kind that the window assigns and edits.
pub trait Variant: Clone + PartialEq + fmt::Debug + fmt::Display + 'static {
    /// A change to one, which the person made.
    type Change: Clone + PartialEq + fmt::Debug;

    /// The variants there are.
    type Family: VariantFamily<Name = Self>;

    /// Which shows where.
    type Choices: Scoped;

    /// Which shows where, with the variants there are.
    type Shown;

    /// What people are told one is: `style variant`.
    const KIND: &str;

    /// The part of a profile that says which shows where.
    const PART: Part;

    /// Returns what `window` shows.
    fn shown_in(window: &OutputsWindow) -> Self::Shown;

    /// Makes `edits` to which shows where in `window`, and returns those for
    /// vaht to make.
    ///
    /// # Errors
    ///
    /// Returns what is wrong if the edits cannot be made to the profile's.
    fn edit_shown(
        window: &mut OutputsWindow,
        edits: Vec<ConfigEdit>,
    ) -> Result<Vec<ConfigEdit>, String>;

    /// Returns the scopes of the settings' own, beneath any profile's, assigned
    /// this one in `window`.
    fn scopes_in_settings(&self, window: &OutputsWindow) -> Vec<Scope>;

    /// Returns the scopes of what `fields` carry assigned this one; none where
    /// they carry nothing of the kind.
    fn scopes_in_profile(&self, fields: &ProfileFields) -> Vec<Scope>;

    /// Returns the scopes `shown` assigns this one to.
    fn scopes_in(&self, shown: &Self::Shown) -> Vec<Scope>;

    /// Returns which shows where in `shown`.
    fn choices(shown: &Self::Shown) -> &Self::Choices;

    /// Returns the variants there are in `shown`.
    fn family(shown: &Self::Shown) -> &Self::Family;

    /// Returns the variant `scope` shows in `shown`.
    fn shown_at(shown: &Self::Shown, scope: &Scope) -> Self;

    /// Returns the variant assigned to `scope` itself in `shown`.
    fn assigned_to(shown: &Self::Shown, scope: &Scope) -> Option<Self>;

    /// Returns the edits that have `scope` show `variant`, or without one what
    /// the next wider scope does.
    fn assigning(shown: &Self::Shown, scope: &Scope, variant: Option<&Self>) -> Vec<ConfigEdit>;

    /// Returns the name a person gave it; none for a built-in one.
    fn given_name(&self) -> Option<&str>;

    /// Returns the one called `name` that this could be the parent of.
    #[must_use]
    fn beside(&self, name: &str) -> Self;

    /// Returns what it says itself in `family`; none for a built-in one, and
    /// where it is not there.
    fn said(&self, family: &Self::Family) -> Option<Value>;

    /// Returns the key of the setting `rest` of it, or without one its own;
    /// none for a built-in one.
    fn key(&self, rest: &[&str]) -> Option<ConfigPath>;

    /// Returns why none can have its name, whatever there is already.
    fn unusable_name(&self) -> Option<String>;

    /// Returns `family` with `edits` made, as `settings.toml` would have it.
    ///
    /// # Errors
    ///
    /// Returns what is wrong if an edit is not of a variant or leaves one
    /// unreadable.
    fn apply(family: &Self::Family, edits: &[ConfigEdit]) -> Result<Self::Family, String>;

    /// Returns the edits that make `change` to it, in `family`; none for a
    /// built-in one, which cannot be changed.
    fn edits(&self, family: &Self::Family, change: &Self::Change) -> Vec<ConfigEdit>;

    /// Returns the change that gives one `parent`.
    fn having_parent(parent: Self) -> Self::Change;

    /// Returns the change that has one say itself all it has from its parent,
    /// whose parent then is its own.
    fn absorbing_parent() -> Self::Change;
}

/// Returns the parent `name` would have once it has absorbed the one it has.
///
/// None where that is a built-in one, or not there: there is nothing to absorb.
#[must_use]
pub fn parent_once_absorbed<Name: Variant>(family: &Name::Family, name: &Name) -> Option<Name> {
    let edits = name.edits(family, &Name::absorbing_parent());
    if edits.is_empty() {
        return None;
    }
    Name::apply(family, &edits).ok()?.parent_of(name)
}

/// Returns the edits that call the variant `name`, which nothing uses, `to`.
///
/// None for a built-in one, and where it is not there.
#[must_use]
pub fn renaming_unused<Name: Variant>(
    family: &Name::Family,
    name: &Name,
    to: &Name,
) -> Option<Vec<ConfigEdit>> {
    Some(vec![
        ConfigEdit::Set {
            path: to.key(&[])?,
            value: name.said(family)?,
        },
        removing_unused(name)?,
    ])
}

/// Returns the edit that takes out the variant `name`, which nothing uses; none
/// for a built-in one.
#[must_use]
pub fn removing_unused<Name: Variant>(name: &Name) -> Option<ConfigEdit> {
    Some(ConfigEdit::Unset {
        path: name.key(&[])?,
    })
}

/// Returns why no variant can be made that is called `name`; none if one can.
#[must_use]
pub fn name_problem<Name: Variant>(family: &Name::Family, name: &Name) -> Option<String> {
    name.unusable_name().or_else(|| {
        family
            .contains(name)
            .then(|| format!("there is {name} already, as a {}", Name::KIND))
    })
}

/// Returns a name no variant beside `beside` has: `wanted`, or that and a
/// number.
#[must_use]
pub fn unused_name<Name: Variant>(family: &Name::Family, beside: &Name, wanted: &str) -> String {
    vaht_ipc::unused_variant_name(wanted, |name| !family.contains(&beside.beside(name)))
}

/// A variant to make.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewVariant<Name: Variant> {
    /// Its parent.
    pub parent: Name,
    /// What it has otherwise, if anything yet.
    pub change: Option<Name::Change>,
    /// The scope that is to show it, if one is.
    pub scope: Option<Scope>,
}

/// The edits that make a variant and have a scope show it.
#[derive(Debug, Clone, PartialEq)]
pub struct NewVariantEdits {
    /// Of the variant, in `settings.toml`.
    pub variant: Vec<ConfigEdit>,
    /// Of what shows where; none if nothing is to show it.
    pub shown: Vec<ConfigEdit>,
}

impl<Name: Variant> NewVariant<Name> {
    /// Returns the edits that make it, called `name`; none if no variant can
    /// have the name.
    #[must_use]
    pub fn edits(&self, now: &Name::Shown, name: &str) -> Option<NewVariantEdits> {
        let family = Name::family(now);
        let variant = self.parent.beside(name);
        if name_problem(family, &variant).is_some() {
            return None;
        }
        let bare = ConfigEdit::Set {
            path: variant.key(&[])?,
            value: Value::Object(serde_json::Map::new()),
        };
        let mut edits = vec![bare];
        let changes =
            std::iter::once(Name::having_parent(self.parent.clone())).chain(self.change.clone());
        for change in changes {
            let made = Name::apply(family, &edits).ok()?;
            edits.extend(variant.edits(&made, &change));
        }
        // One just made has nothing to take out.
        edits.retain(|edit| matches!(edit, ConfigEdit::Set { .. }));
        let shown = self
            .scope
            .as_ref()
            .map(|scope| Name::assigning(now, scope, Some(&variant)))
            .unwrap_or_default();
        Some(NewVariantEdits {
            variant: edits,
            shown,
        })
    }
}

/// What uses a variant, as people are told.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct VariantUses {
    /// What shows it: scopes of what is shown, other profiles, the settings.
    pub shown_by: Vec<String>,
    /// The variants whose parent it is.
    pub parent_of: Vec<String>,
}

impl VariantUses {
    /// Returns whether nothing uses it.
    #[must_use]
    pub const fn is_empty(&self) -> bool {
        self.shown_by.is_empty() && self.parent_of.is_empty()
    }

    /// Returns what becomes of them once it is removed, in words; `parent` is
    /// what its parent is called.
    #[must_use]
    pub fn once_removed(&self, parent: &str) -> String {
        let shown = (!self.shown_by.is_empty()).then(|| {
            format!(
                "{} will show its parent, {parent}.",
                self.shown_by.join(", ")
            )
        });
        let children = (!self.parent_of.is_empty()).then(|| {
            format!(
                "{} will stay the same, keeping what came from it.",
                self.parent_of.join(", ")
            )
        });
        shown
            .into_iter()
            .chain(children)
            .collect::<Vec<_>>()
            .join(" ")
    }

    /// Returns them in words: `Used by DP-2. Parent of night.`
    #[must_use]
    pub fn sentence(&self) -> String {
        if self.is_empty() {
            return "Not used anywhere.".to_owned();
        }
        [("Used by", &self.shown_by), ("Parent of", &self.parent_of)]
            .into_iter()
            .filter(|(_, names)| !names.is_empty())
            .map(|(what, names)| format!("{what} {}.", names.join(", ")))
            .collect::<Vec<_>>()
            .join(" ")
    }
}
