//! Which of the bindings on one key or button the modifiers held run (02 §6).
//!
//! A binding needs exactly the modifiers it names, unless it is marked
//! [`ModifierRule::ANY_WORD`]: then others may be held too. An exact binding
//! wins over a marked one, and of two marked ones the one naming more; two
//! naming as many are a tie, which runs neither.

use std::fmt;

use super::Modifiers;

/// The modifiers a binding needs held.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub(crate) struct ModifierRule {
    /// Those it names, all of which must be held.
    pub(super) named: Modifiers,
    /// Whether others may be held too.
    pub(super) takes_others: bool,
}

/// What the modifiers held pick among candidates.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Match<Candidate> {
    /// This one.
    Bound(Candidate),
    /// Nothing: these tie.
    Ambiguous(Vec<Candidate>),
    /// Nothing: none takes what is held.
    Unbound,
}

/// A press that two bindings or more claim alike, so none of them runs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Ambiguity {
    /// What was pressed, as a binding writes it.
    pub(crate) pressed: String,
    /// The bindings that claim it, as written, in order.
    pub(crate) bindings: Vec<String>,
}

impl Ambiguity {
    /// The ambiguity of `pressed` between `bindings`.
    pub(super) fn new(
        pressed: &impl fmt::Display,
        bindings: impl IntoIterator<Item = impl fmt::Display>,
    ) -> Self {
        let mut bindings: Vec<String> = bindings
            .into_iter()
            .map(|binding| binding.to_string())
            .collect();
        bindings.sort();
        Self {
            pressed: pressed.to_string(),
            bindings,
        }
    }
}

impl ModifierRule {
    /// The word that marks a binding as taking other modifiers too.
    pub(super) const ANY_WORD: &str = "AnyModifiers";

    /// The rule of a binding needing exactly `held`.
    pub(super) const fn exactly(held: Modifiers) -> Self {
        Self {
            named: held,
            takes_others: false,
        }
    }

    /// Splits a trigger's text as [`Modifiers::split_from`] does, taking
    /// [`Self::ANY_WORD`] from the words before the last.
    pub(super) fn split_from(text: &str) -> Result<(Self, Vec<&str>), String> {
        let (named, mut words) = Modifiers::split_from(text)?;
        let count = words.len();
        let last = words.len().saturating_sub(1);
        let mut index = 0;
        words.retain(|word| {
            let is_mark = index < last && word.eq_ignore_ascii_case(Self::ANY_WORD);
            index += 1;
            !is_mark
        });
        let marks = count - words.len();
        if marks > 1 {
            return Err(format!("`{text}` says {} twice", Self::ANY_WORD));
        }
        Ok((
            Self {
                named,
                takes_others: marks == 1,
            },
            words,
        ))
    }

    /// Returns which of `candidates`, each with its rule, `held` picks.
    pub(super) fn pick<Candidate>(
        candidates: impl IntoIterator<Item = (Self, Candidate)>,
        held: Modifiers,
    ) -> Match<Candidate> {
        let mut best = Vec::new();
        let mut most = 0;
        for (rule, candidate) in candidates {
            if rule == Self::exactly(held) {
                return Match::Bound(candidate);
            }
            if !rule.takes_others || !held.contains(rule.named) {
                continue;
            }
            let named = rule.named.count();
            if best.is_empty() || named > most {
                best.clear();
                most = named;
            } else if named < most {
                continue;
            }
            best.push(candidate);
        }
        if best.len() > 1 {
            return Match::Ambiguous(best);
        }
        best.pop().map_or(Match::Unbound, Match::Bound)
    }
}

/// Writes the rule as a binding's prefix: `AnyModifiers+Super+`.
impl fmt::Display for ModifierRule {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.takes_others {
            write!(formatter, "{}+", Self::ANY_WORD)?;
        }
        self.named.fmt(formatter)
    }
}
