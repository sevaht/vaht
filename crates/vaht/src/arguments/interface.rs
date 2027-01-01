//! `vaht interface`: the interface variants.

use vaht_ipc::{InterfaceVariantEdit, InterfaceVariantName, Request, UsesOfRemoved};

/// What `vaht interface` does.
#[derive(Debug, clap::Subcommand)]
pub enum InterfaceCommand {
    /// Gives an interface variant another name, in the settings and in every
    /// output profile that names it: `vaht interface rename-variant compact
    /// small`.
    ///
    /// It is written at once, so save or revert what is changed first.
    RenameVariant {
        /// The variant.
        from: String,
        /// Its new name.
        to: String,
    },
    /// Removes an interface variant: `vaht interface remove-variant compact`.
    ///
    /// One in use is not removed, and what uses it is said, without
    /// `--use-parent`. It is written at once, so save or revert what is changed first.
    RemoveVariant {
        /// The variant.
        name: String,
        /// Parts it from all that uses it first: outputs, workspaces and output
        /// profiles show its parent, and the variants whose parent it is keep
        /// all they had from it as their own.
        #[arg(long)]
        use_parent: bool,
    },
    /// Has an interface variant absorb its parent: `vaht interface
    /// absorb-parent compact`.
    ///
    /// It stays the same: what it has from its parent becomes its own, and its
    /// parent is then its parent's. Later changes to the old parent no longer
    /// reach it. It is written at once, so save or revert what is changed first.
    AbsorbParent {
        /// The variant.
        name: String,
    },
}

impl InterfaceCommand {
    /// Returns the request that asks vaht for this.
    #[must_use]
    pub fn to_request(&self) -> Request {
        let named = |name: &String| InterfaceVariantName::named(name);
        let edit = match self {
            Self::RenameVariant { from, to } => InterfaceVariantEdit::Rename {
                from: named(from),
                to: named(to),
            },
            Self::RemoveVariant { name, use_parent } => InterfaceVariantEdit::Remove {
                name: named(name),
                uses: uses_of_removed(*use_parent),
            },
            Self::AbsorbParent { name } => InterfaceVariantEdit::AbsorbParent { name: named(name) },
        };
        Request::EditInterfaceVariant { edit }
    }
}

/// Returns what becomes of all that uses a variant removed with `--use-parent`,
/// if `use_parent`, or without it.
pub(super) const fn uses_of_removed(use_parent: bool) -> UsesOfRemoved {
    if use_parent {
        UsesOfRemoved::UseParent
    } else {
        UsesOfRemoved::Refuse
    }
}
