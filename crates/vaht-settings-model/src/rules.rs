//! What the Window rules window shows and decides, without drawing anything.
//!
//! [`RulesModel`] holds the rules vaht said (`rules-read`) and gives each a
//! line. A rule being edited is a [`RuleDraft`]: which windows it is for (a
//! [`MatcherDraft`]) and the keys it sets (each a [`Field`] of a [`KeySpec`]),
//! which become the edit to send.

mod draft;
mod keys;
mod matcher;

use serde_json::Value;

pub use draft::RuleDraft;
pub use keys::{Field, FieldKind, KEYS, KeyGroup, KeySpec};
pub use matcher::{MatcherDraft, MatcherFields, State, TextMatch};

/// The rules as vaht says they are.
#[derive(Debug, Clone, Default)]
pub struct RulesModel {
    /// Each rule as the file writes it, in order.
    rules: Vec<Value>,
}

impl RulesModel {
    /// Takes the rules vaht said.
    pub fn read(&mut self, rules: Vec<Value>) {
        self.rules = rules;
    }

    /// Returns the rule at `at`, as the file writes it.
    #[must_use]
    pub fn rule(&self, at: usize) -> Option<&Value> {
        self.rules.get(at)
    }

    /// Returns how many there are.
    #[must_use]
    pub const fn count(&self) -> usize {
        self.rules.len()
    }

    /// Returns each rule's line: which windows, and what happens to them.
    #[must_use]
    pub fn summaries(&self) -> Vec<String> {
        self.rules
            .iter()
            .enumerate()
            .map(|(at, rule)| RuleDraft::of(at, rule).summary())
            .collect()
    }

    /// Returns the draft of the rule at `at`, to change it.
    #[must_use]
    pub fn draft(&self, at: usize) -> Option<RuleDraft> {
        self.rules.get(at).map(|rule| RuleDraft::of(at, rule))
    }
}
