//! Which buttons a titlebar shows, on which side of the title, and in what
//! order.
//!
//! The setting is one table (`windows.frame.titlebar_buttons`) so that a
//! whole arrangement is one change. A [`TitlebarArrangement`] is a familiar
//! full order of every button; the buttons a titlebar shows are always those
//! of some arrangement, left out or not, so the menu can offer both the
//! arrangements and each button alone.

use super::frame::TitlebarButton;

/// The buttons on either side of a titlebar's title.
///
/// A side the settings leave out is as vaht's default has it.
#[derive(
    Debug, Clone, PartialEq, Eq, serde::Deserialize, serde::Serialize, schemars::JsonSchema,
)]
#[serde(default, deny_unknown_fields)]
pub(crate) struct TitlebarButtons {
    /// The buttons left of the title, left to right.
    pub(crate) left: Vec<TitlebarButton>,
    /// The buttons right of the title, left to right.
    pub(crate) right: Vec<TitlebarButton>,
}

impl Default for TitlebarButtons {
    fn default() -> Self {
        Self {
            left: Vec::new(),
            right: vec![
                TitlebarButton::Minimize,
                TitlebarButton::Maximize,
                TitlebarButton::Close,
            ],
        }
    }
}

impl TitlebarButtons {
    /// Returns whether the titlebar shows `button`, on either side.
    pub(crate) fn shows(&self, button: TitlebarButton) -> bool {
        self.left.contains(&button) || self.right.contains(&button)
    }

    /// Returns the first arrangement whose order the buttons follow: each
    /// side's buttons are on that side of it, in its order. None for buttons
    /// put in an order of the user's own.
    pub(crate) fn arrangement(&self) -> Option<TitlebarArrangement> {
        TitlebarArrangement::ALL.into_iter().find(|arrangement| {
            let (left, right) = arrangement.sides();
            Self::follows(&self.left, left) && Self::follows(&self.right, right)
        })
    }

    /// Returns the same buttons in `arrangement`'s order and sides.
    pub(crate) fn arranged(&self, arrangement: TitlebarArrangement) -> Self {
        let (left, right) = arrangement.sides();
        let shown = |side: &[TitlebarButton]| {
            side.iter()
                .copied()
                .filter(|&button| self.shows(button))
                .collect()
        };
        Self {
            left: shown(left),
            right: shown(right),
        }
    }

    /// Returns the buttons with `button` shown as well, where the current
    /// arrangement puts it; the order of the others is not touched.
    pub(crate) fn with(&self, button: TitlebarButton) -> Self {
        if self.shows(button) {
            return self.clone();
        }
        let arrangement = self.arrangement().unwrap_or(TitlebarArrangement::Right);
        let (left, right) = arrangement.sides();
        let mut shown = self.clone();
        let (side, order) = if let Some(position) = Self::position(left, button) {
            (&mut shown.left, (left, position))
        } else if let Some(position) = Self::position(right, button) {
            (&mut shown.right, (right, position))
        } else {
            return shown;
        };
        // Before the first button that the arrangement puts after it.
        let index = side
            .iter()
            .position(|other| Self::position(order.0, *other).is_some_and(|at| at > order.1))
            .unwrap_or(side.len());
        side.insert(index, button);
        shown
    }

    /// Returns the buttons without `button`.
    pub(crate) fn without(&self, button: TitlebarButton) -> Self {
        Self {
            left: Self::without_button(&self.left, button),
            right: Self::without_button(&self.right, button),
        }
    }

    /// Returns `side` without `button`.
    fn without_button(side: &[TitlebarButton], button: TitlebarButton) -> Vec<TitlebarButton> {
        side.iter()
            .copied()
            .filter(|&other| other != button)
            .collect()
    }

    /// Returns where `button` is in `order`.
    fn position(order: &[TitlebarButton], button: TitlebarButton) -> Option<usize> {
        order.iter().position(|&other| other == button)
    }

    /// Returns whether `side` is some of `order`'s buttons, in its order.
    fn follows(side: &[TitlebarButton], order: &[TitlebarButton]) -> bool {
        let mut last = None;
        side.iter().all(|&button| {
            let at = Self::position(order, button);
            let is_later = at.is_some() && at > last;
            last = at;
            is_later
        })
    }
}

/// A familiar order of every titlebar button: which side each is on, and
/// where among the others.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum TitlebarArrangement {
    /// The menu on the left; everything else on the right, as Windows has it.
    Right,
    /// Fluxbox's stock arrangement: the menu and stick on the left; shade,
    /// minimize, maximize and close on the right.
    Fluxbox,
    /// Close, minimize and maximize on the left, as macOS has them, then
    /// shade and stick; the menu on the right.
    Left,
}

impl TitlebarArrangement {
    /// Every arrangement, in the order the menu lists them.
    pub(crate) const ALL: [Self; 3] = [Self::Right, Self::Fluxbox, Self::Left];

    /// Returns what the arrangement is called.
    pub(crate) const fn label(self) -> &'static str {
        match self {
            Self::Right => "Buttons on the Right",
            Self::Fluxbox => "Fluxbox",
            Self::Left => "Buttons on the Left",
        }
    }

    /// Returns the buttons left of the title, then those right of it, each
    /// left to right.
    pub(crate) const fn sides(self) -> (&'static [TitlebarButton], &'static [TitlebarButton]) {
        use TitlebarButton::{Close, Maximize, Menu, Minimize, Shade, Stick};
        match self {
            Self::Right => (&[Menu], &[Shade, Stick, Minimize, Maximize, Close]),
            Self::Fluxbox => (&[Menu, Stick], &[Shade, Minimize, Maximize, Close]),
            Self::Left => (&[Close, Minimize, Maximize, Shade, Stick], &[Menu]),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::TitlebarButton::{Close, Maximize, Menu, Minimize, Shade, Stick};
    use super::*;

    #[test]
    fn the_default_buttons_are_those_of_the_right_arrangement() {
        assert_eq!(
            TitlebarButtons::default().arrangement(),
            Some(TitlebarArrangement::Right)
        );
    }

    #[test]
    fn fluxbox_stock_buttons_are_the_fluxbox_arrangement() {
        let buttons = TitlebarButtons {
            left: vec![Stick],
            right: vec![Shade, Minimize, Maximize, Close],
        };
        assert_eq!(buttons.arrangement(), Some(TitlebarArrangement::Fluxbox));
    }

    #[test]
    fn buttons_in_an_order_of_the_users_own_are_no_arrangement() {
        let buttons = TitlebarButtons {
            left: Vec::new(),
            right: vec![Close, Minimize],
        };
        assert_eq!(buttons.arrangement(), None);
    }

    #[test]
    fn arranging_keeps_the_buttons_shown_and_takes_the_arrangements_order() {
        let buttons = TitlebarButtons {
            left: Vec::new(),
            right: vec![Minimize, Maximize, Close],
        };
        assert_eq!(
            buttons.arranged(TitlebarArrangement::Left),
            TitlebarButtons {
                left: vec![Close, Minimize, Maximize],
                right: Vec::new(),
            }
        );
        assert_eq!(
            buttons.arranged(TitlebarArrangement::Fluxbox),
            TitlebarButtons {
                left: Vec::new(),
                right: vec![Minimize, Maximize, Close],
            }
        );
    }

    #[test]
    fn a_shown_button_goes_where_the_arrangement_puts_it() {
        let buttons = TitlebarButtons::default();
        assert_eq!(
            buttons.with(Shade).right,
            [Shade, Minimize, Maximize, Close],
            "before those that come after it"
        );
        assert_eq!(buttons.with(Menu).left, [Menu], "on its own side");
        assert_eq!(buttons.with(Close), buttons, "already shown");
        let fluxbox = TitlebarButtons {
            left: vec![Stick],
            right: vec![Close],
        };
        assert_eq!(fluxbox.with(Menu).left, [Menu, Stick]);
    }

    #[test]
    fn showing_a_button_leaves_the_order_of_the_others_alone() {
        let buttons = TitlebarButtons {
            left: Vec::new(),
            right: vec![Close, Minimize],
        };
        assert_eq!(
            buttons.with(Maximize).right,
            [Maximize, Close, Minimize],
            "before the first that the default arrangement puts after it"
        );
    }

    #[test]
    fn a_hidden_button_is_on_neither_side() {
        let buttons = TitlebarButtons {
            left: vec![Stick],
            right: vec![Shade, Close],
        };
        let hidden = buttons.without(Close).without(Stick);
        assert!(!hidden.shows(Close) && !hidden.shows(Stick));
        assert_eq!(hidden.right, [Shade]);
    }

    #[test]
    fn a_settings_table_leaves_out_the_side_it_does_not_set() {
        let buttons: TitlebarButtons = toml::from_str("left = [\"stick\"]").expect("valid");
        assert_eq!(buttons.left, [Stick]);
        assert_eq!(buttons.right, TitlebarButtons::default().right);
    }
}
