//! What variants of every kind have in common: parents, names, and what becomes
//! of those that use one removed.
//!
//! Style variants ([`StyleVariants`](crate::StyleVariants)) and interface
//! variants ([`InterfaceVariants`](crate::InterfaceVariants)) are both choices
//! under a name, each with all it leaves out from its *parent*, in the end from
//! a *built-in* one that is always there and cannot be changed.

use std::fmt;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// Variants that can have one another as parents.
pub trait VariantFamily {
    /// What names one.
    type Name: Clone + PartialEq + fmt::Display;

    /// Returns whether there is a variant `name`; the built-in ones always are.
    fn contains(&self, name: &Self::Name) -> bool;

    /// Returns the parent of the variant `name`; none for a built-in one, and
    /// where there is no such variant.
    fn parent_of(&self, name: &Self::Name) -> Option<Self::Name>;

    /// Returns the built-in variant that `name` has in the end what it has from.
    fn built_in_for(&self, name: &Self::Name) -> Self::Name;

    /// Returns the variants that are not built in and can have to do with
    /// `name`, by name, itself among them if it is there.
    fn named_beside(&self, name: &Self::Name) -> Vec<Self::Name>;

    /// Returns the variants whose parent is `name`.
    fn children_of(&self, name: &Self::Name) -> Vec<Self::Name> {
        self.named_beside(name)
            .into_iter()
            .filter(|variant| self.parent_of(variant).as_ref() == Some(name))
            .collect()
    }

    /// Returns `name`, its parent, that one's parent and so on.
    ///
    /// It ends with the built-in variant, or before one there is none of or one
    /// already named.
    fn lineage(&self, name: &Self::Name) -> Vec<Self::Name> {
        let mut lineage = Vec::new();
        let mut next = Some(name.clone());
        while let Some(name) = next.filter(|name| self.contains(name) && !lineage.contains(name)) {
            next = self.parent_of(&name);
            lineage.push(name);
        }
        lineage
    }

    /// Returns what can be the parent of the variant `name`: the built-in one,
    /// then each other that does not have it from `name`.
    fn parents_for(&self, name: &Self::Name) -> Vec<Self::Name> {
        let others = self.named_beside(name);
        std::iter::once(self.built_in_for(name))
            .chain(
                others
                    .into_iter()
                    .filter(|other| !self.lineage(other).contains(name)),
            )
            .collect()
    }

    /// Returns what shows the variant `name` or has it as its parent is to
    /// have in its place once it is removed.
    fn heir_of(&self, name: &Self::Name) -> Self::Name {
        self.parent_of(name)
            .filter(|parent| self.contains(parent) && parent != name)
            .unwrap_or_else(|| self.built_in_for(name))
    }

    /// Returns what is wrong with the parent of `variant`.
    fn problem_of(&self, variant: &Self::Name) -> Option<VariantProblem<Self::Name>> {
        let parent = self.parent_of(variant)?;
        let variant = variant.clone();
        if !self.contains(&parent) {
            return Some(VariantProblem::MissingParent { variant, parent });
        }
        self.lineage(&parent)
            .contains(&variant)
            .then_some(VariantProblem::Loop { variant })
    }
}

/// What is wrong with a variant's parent.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum VariantProblem<Name: fmt::Display> {
    /// It has the name of a built-in one, which cannot be changed.
    #[error("no variant can be called {variant}: that is the built-in one")]
    BuiltIn {
        /// The name.
        variant: Name,
    },
    /// There is no such variant.
    #[error("the parent of {variant} is {parent}, and there is no such variant")]
    MissingParent {
        /// The variant.
        variant: Name,
        /// What it names.
        parent: Name,
    },
    /// It is its own parent, by way of others or not.
    #[error("{variant} is its own parent, or its parent's")]
    Loop {
        /// The variant.
        variant: Name,
    },
}

impl<Name: fmt::Display> VariantProblem<Name> {
    /// Returns the variant whose parent is wrong.
    pub const fn variant(&self) -> &Name {
        match self {
            Self::BuiltIn { variant }
            | Self::MissingParent { variant, .. }
            | Self::Loop { variant } => variant,
        }
    }
}

/// Why a variant cannot have a name.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum VariantNameError {
    /// It is empty, or begins or ends with a space.
    #[error("a variant's name cannot be empty, nor begin or end with a space")]
    Blank,
    /// It has a character no setting's key can be written with.
    #[error("a variant's name cannot have a quotation mark, a backslash or a line break")]
    Unwritable,
    /// It is the built-in one's.
    #[error("that is what the built-in variant is called")]
    BuiltIn,
}

/// Checks that a variant can be called `name`.
///
/// # Errors
///
/// Returns why it cannot.
pub fn check_variant_name(name: &str) -> Result<(), VariantNameError> {
    if name.is_empty() || name.trim() != name {
        return Err(VariantNameError::Blank);
    }
    if name.contains(|character: char| matches!(character, '"' | '\\') || character.is_control()) {
        return Err(VariantNameError::Unwritable);
    }
    Ok(())
}

/// Returns a name of which `is_free`: `wanted`, or that and a number.
///
/// # Panics
///
/// Never: there are fewer variants than numbers.
pub fn unused_variant_name(wanted: &str, is_free: impl Fn(&str) -> bool) -> String {
    std::iter::once(wanted.to_owned())
        .chain((2..=usize::MAX).map(|number| format!("{wanted} {number}")))
        .find(|name| is_free(name))
        .expect("there are fewer variants than numbers")
}

/// What becomes of all that uses a variant being removed: what shows it, in the
/// settings and every output profile, and those whose parent it is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub enum UsesOfRemoved {
    /// It is not removed while there are any.
    #[default]
    Refuse,
    /// What shows it shows its parent in its place, and those whose parent it is
    /// take on all they had from it, and have its parent as theirs.
    UseParent,
}
