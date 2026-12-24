//! A mouse trigger as the window's boxes and drop-downs hold it.

use std::fmt;

/// How the button is used.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Gesture {
    /// Pressed.
    #[default]
    Click,
    /// Pressed twice.
    Double,
    /// Held and moved.
    Drag,
}

impl Gesture {
    /// Every gesture, in the order offered.
    pub const ALL: [Self; 3] = [Self::Click, Self::Double, Self::Drag];

    /// Returns what a drop-down says.
    #[must_use]
    pub const fn title(self) -> &'static str {
        match self {
            Self::Click => "Click",
            Self::Double => "Double click",
            Self::Drag => "Drag",
        }
    }

    /// Returns the word a trigger has for it.
    const fn word(self) -> Option<&'static str> {
        match self {
            Self::Click => None,
            Self::Double => Some("Double"),
            Self::Drag => Some("Drag"),
        }
    }
}

/// A button with what is held and how it is used, such as `Alt+Drag+Left`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MouseChord {
    /// Whether each of [`MouseChord::MODIFIERS`] is held.
    pub modifiers: [bool; 4],
    /// Whether other modifiers may be held too.
    pub takes_any: bool,
    /// How the button is used.
    pub gesture: Gesture,
    /// The button, one of [`MouseChord::BUTTONS`].
    pub button: &'static str,
}

impl Default for MouseChord {
    fn default() -> Self {
        Self {
            modifiers: [false; 4],
            takes_any: false,
            gesture: Gesture::Click,
            button: Self::BUTTONS[0],
        }
    }
}

impl MouseChord {
    /// The modifiers, in the order vaht writes them.
    pub const MODIFIERS: [&str; 4] = ["Super", "Ctrl", "Alt", "Shift"];

    /// The buttons and wheel turns.
    pub const BUTTONS: [&str; 7] = [
        "Left",
        "Middle",
        "Right",
        "Back",
        "Forward",
        "ScrollUp",
        "ScrollDown",
    ];

    /// The word that lets other modifiers be held.
    const ANY_WORD: &str = "AnyModifiers";

    /// Reads `text`; none if the boxes cannot say all of it.
    #[must_use]
    pub fn parse(text: &str) -> Option<Self> {
        let mut words: Vec<&str> = text.trim().split('+').collect();
        let button = words.pop()?;
        let mut chord = Self {
            button: Self::BUTTONS
                .into_iter()
                .find(|name| name.eq_ignore_ascii_case(button))?,
            ..Self::default()
        };
        for word in words {
            if let Some(at) = Self::MODIFIERS
                .iter()
                .position(|name| name.eq_ignore_ascii_case(word))
            {
                chord.modifiers[at] = true;
            } else if word.eq_ignore_ascii_case(Self::ANY_WORD) {
                chord.takes_any = true;
            } else {
                chord.gesture = Gesture::ALL.into_iter().find(|gesture| {
                    gesture
                        .word()
                        .is_some_and(|name| name.eq_ignore_ascii_case(word))
                })?;
            }
        }
        Some(chord)
    }
}

impl fmt::Display for MouseChord {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.takes_any {
            write!(formatter, "{}+", Self::ANY_WORD)?;
        }
        for (name, is_held) in Self::MODIFIERS.iter().zip(self.modifiers) {
            if is_held {
                write!(formatter, "{name}+")?;
            }
        }
        if let Some(word) = self.gesture.word() {
            write!(formatter, "{word}+")?;
        }
        formatter.write_str(self.button)
    }
}

#[cfg(test)]
mod tests {
    use rstest::rstest;

    use super::*;

    #[rstest]
    #[case::plain("Left")]
    #[case::held("Super+Alt+Drag+Right")]
    #[case::any("AnyModifiers+Shift+Double+Middle")]
    #[case::wheel("ScrollDown")]
    fn a_trigger_reads_into_boxes_and_back(#[case] text: &str) {
        let chord = MouseChord::parse(text)
            .unwrap_or_else(|| panic!("`{text}` is a well-formed chord in the test"));
        assert_eq!(chord.to_string(), text);
    }

    #[rstest]
    #[case::key("Super+T")]
    #[case::unknown_word("Hyper+Left")]
    fn what_the_boxes_cannot_say_is_left_as_text(#[case] text: &str) {
        assert_eq!(MouseChord::parse(text), None);
    }
}
