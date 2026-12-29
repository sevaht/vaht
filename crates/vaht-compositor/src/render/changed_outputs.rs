//! Which outputs a change shows on, so only those are drawn again.

use std::collections::BTreeSet;

use super::OutputKey;

/// The outputs that show something new.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum ChangedOutputs {
    /// These; none if empty.
    These(BTreeSet<OutputKey>),
    /// Any of them may, so all are drawn.
    All,
}

impl Default for ChangedOutputs {
    fn default() -> Self {
        Self::These(BTreeSet::new())
    }
}

impl ChangedOutputs {
    /// Returns the outputs known by `keys`, or all if one is known by none.
    pub(crate) fn known_as(keys: impl IntoIterator<Item = Option<OutputKey>>) -> Self {
        keys.into_iter()
            .collect::<Option<_>>()
            .map_or(Self::All, Self::These)
    }

    /// Returns whether nothing changed.
    pub(crate) fn is_empty(&self) -> bool {
        matches!(self, Self::These(keys) if keys.is_empty())
    }

    /// Returns whether the output `key` shows something new.
    pub(crate) fn contains(&self, key: OutputKey) -> bool {
        match self {
            Self::These(keys) => keys.contains(&key),
            Self::All => true,
        }
    }

    /// Returns whether every output in `others` is in these.
    pub(crate) fn covers(&self, others: &Self) -> bool {
        match (self, others) {
            (Self::All, _) => true,
            (Self::These(_), Self::All) => false,
            (Self::These(keys), Self::These(others)) => others.is_subset(keys),
        }
    }

    /// Adds `others` to these.
    pub(crate) fn add(&mut self, others: &Self) {
        match (&mut *self, others) {
            (Self::These(keys), Self::These(others)) => keys.extend(others),
            (Self::These(_), Self::All) => *self = Self::All,
            (Self::All, _) => {}
        }
    }
}

impl From<OutputKey> for ChangedOutputs {
    fn from(key: OutputKey) -> Self {
        Self::These(BTreeSet::from([key]))
    }
}

#[cfg(test)]
mod tests {
    use rstest::rstest;

    use super::*;

    /// Returns the outputs numbered `numbers`.
    fn these(numbers: &[u32]) -> ChangedOutputs {
        ChangedOutputs::known_as(numbers.iter().map(|&number| Some(OutputKey::new(number))))
    }

    #[test]
    fn an_output_without_a_key_has_all_drawn() {
        let keys = [Some(OutputKey::new(1)), None];
        assert_eq!(ChangedOutputs::known_as(keys), ChangedOutputs::All);
    }

    #[rstest]
    #[case::the_same(these(&[1, 2]), these(&[1, 2]), true)]
    #[case::fewer(these(&[1, 2]), these(&[2]), true)]
    #[case::another(these(&[1]), these(&[1, 2]), false)]
    #[case::all_of_some(these(&[1]), ChangedOutputs::All, false)]
    #[case::some_of_all(ChangedOutputs::All, these(&[1]), true)]
    #[case::none(these(&[]), these(&[]), true)]
    fn outputs_cover_those_among_them(
        #[case] outputs: ChangedOutputs,
        #[case] others: ChangedOutputs,
        #[case] is_covered: bool,
    ) {
        assert_eq!(outputs.covers(&others), is_covered);
    }

    #[rstest]
    #[case::another(these(&[1]), these(&[2]), these(&[1, 2]))]
    #[case::all(these(&[1]), ChangedOutputs::All, ChangedOutputs::All)]
    #[case::to_all(ChangedOutputs::All, these(&[1]), ChangedOutputs::All)]
    fn outputs_are_added(
        #[case] mut outputs: ChangedOutputs,
        #[case] others: ChangedOutputs,
        #[case] both: ChangedOutputs,
    ) {
        outputs.add(&others);
        assert_eq!(outputs, both);
        assert!(outputs.covers(&others));
    }

    #[test]
    fn only_the_outputs_named_are_contained() {
        assert!(these(&[1]).contains(OutputKey::new(1)));
        assert!(!these(&[1]).contains(OutputKey::new(2)));
        assert!(ChangedOutputs::All.contains(OutputKey::new(2)));
        assert!(these(&[]).is_empty() && !ChangedOutputs::All.is_empty());
    }
}
