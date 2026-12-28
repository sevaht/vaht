//! What an action asks of a state a window is in or not, such as shaded.

use std::fmt;

/// How an action changes a state that is on or off.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub(crate) enum StateChange {
    /// On if it is off, off if it is on: the action's name alone.
    #[default]
    Toggle,
    /// On, whatever it is (`shade on`).
    On,
    /// Off, whatever it is (`shade off`).
    Off,
}

impl StateChange {
    /// The words that set a state, whatever it is.
    pub(crate) const WORDS: [&str; 2] = ["on", "off"];

    /// Reads the word after an action's name, if it is one of these.
    pub(crate) fn parse(word: &str) -> Option<Self> {
        match word {
            "" => Some(Self::Toggle),
            "on" => Some(Self::On),
            "off" => Some(Self::Off),
            _ => None,
        }
    }

    /// Returns whether the state is on after the change, given whether it is
    /// before.
    pub(crate) const fn applied_to(self, is_on: bool) -> bool {
        match self {
            Self::Toggle => !is_on,
            Self::On => true,
            Self::Off => false,
        }
    }
}

/// What follows the action's name, its space included.
impl fmt::Display for StateChange {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Toggle => Ok(()),
            Self::On => formatter.write_str(" on"),
            Self::Off => formatter.write_str(" off"),
        }
    }
}
