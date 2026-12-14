//! `rules.toml` as the protocol changes it ([`RuleEdit`]).
//!
//! A rule is passed as the file writes it, a table such as
//! `{"match": {"app_id": "kitty"}, "sticky": true}`; what it means is vaht's
//! to check. Rules are named by where they are in the file, from 0.

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// One change to `rules.toml`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "edit", rename_all = "kebab-case", deny_unknown_fields)]
pub enum RuleEdit {
    /// Adds a rule.
    Insert {
        /// Where it goes; at the end if none.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        at: Option<usize>,
        /// The rule.
        rule: serde_json::Value,
    },
    /// Puts a rule in place of another.
    Replace {
        /// The one replaced.
        at: usize,
        /// The rule.
        rule: serde_json::Value,
    },
    /// Removes a rule.
    Remove {
        /// The one removed.
        at: usize,
    },
    /// Moves a rule: later rules override earlier ones.
    Move {
        /// The one moved.
        from: usize,
        /// Where it is afterwards.
        to: usize,
    },
    /// Puts vaht's built-in rules, none, in place of every one.
    RestoreBuiltIn {},
}
