//! A modifier pressed and let go on its own.
//!
//! A tap of Super is one, as the Windows key opens the start menu.
//!
//! A modifier pressed with nothing else down is a candidate. Letting go of
//! that same key, with no other key pressed, mouse button pressed or wheel
//! turned meanwhile, is a tap. Any of those makes it an ordinary modifier
//! of what follows, which is no tap. There is no limit on how long it is
//! held, as Windows has none.
//!
//! It is plain values fed each key's press and release, so tests follow it
//! alone (GENERAL T7).

use std::collections::HashSet;

use smithay::input::keyboard::{Keycode, Keysym};

use crate::config::ModifierKey;

/// The keys down, and the modifier among them that may yet be a tap.
#[derive(Debug, Clone, Default)]
pub(crate) struct ModifierTap {
    /// Every key down, modifiers included.
    down: HashSet<Keycode>,
    /// The key and modifier pressed alone and not yet let go or interrupted.
    candidate: Option<(Keycode, ModifierKey)>,
}

impl ModifierTap {
    /// Returns the modifier `keysym` is either key of, if it is one.
    pub(crate) fn modifier_of(keysym: Keysym) -> Option<ModifierKey> {
        match keysym {
            Keysym::Super_L | Keysym::Super_R => Some(ModifierKey::Super),
            Keysym::Alt_L | Keysym::Alt_R => Some(ModifierKey::Alt),
            Keysym::Control_L | Keysym::Control_R => Some(ModifierKey::Ctrl),
            Keysym::Shift_L | Keysym::Shift_R => Some(ModifierKey::Shift),
            _ => None,
        }
    }

    /// Takes the press of `keycode`, which is the modifier `modifier` if it
    /// is one.
    pub(crate) fn press(&mut self, keycode: Keycode, modifier: Option<ModifierKey>) {
        if !self.down.insert(keycode) {
            // The same key pressed again: nothing new is down.
            return;
        }
        self.candidate = match (modifier, self.down.len()) {
            (Some(modifier), 1) => Some((keycode, modifier)),
            _ => None,
        };
    }

    /// Takes the release of `keycode`; returns the modifier tapped, if it
    /// was.
    pub(crate) fn release(&mut self, keycode: Keycode) -> Option<ModifierKey> {
        self.down.remove(&keycode);
        match self.candidate {
            Some((candidate, modifier)) if candidate == keycode => {
                self.candidate = None;
                Some(modifier)
            }
            _ => None,
        }
    }

    /// Takes a mouse button pressed, the wheel turned or a touch: a modifier
    /// held through it was used with it.
    pub(crate) fn interrupt(&mut self) {
        self.candidate = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SUPER: Keycode = Keycode::new(133);
    const SHIFT: Keycode = Keycode::new(50);
    const LETTER_T: Keycode = Keycode::new(28);

    fn press(tap: &mut ModifierTap, keycode: Keycode, modifier: Option<ModifierKey>) {
        tap.press(keycode, modifier);
    }

    #[test]
    fn a_modifier_pressed_and_let_go_on_its_own_is_a_tap() {
        let mut tap = ModifierTap::default();
        press(&mut tap, SUPER, Some(ModifierKey::Super));
        assert_eq!(tap.release(SUPER), Some(ModifierKey::Super));
        assert_eq!(tap.release(SUPER), None, "once");
    }

    #[test]
    fn a_modifier_held_as_long_as_you_like_is_still_a_tap() {
        let mut tap = ModifierTap::default();
        press(&mut tap, SUPER, Some(ModifierKey::Super));
        // The same press again, as a repeat, changes nothing.
        press(&mut tap, SUPER, Some(ModifierKey::Super));
        assert_eq!(tap.release(SUPER), Some(ModifierKey::Super));
    }

    #[test]
    fn a_key_pressed_while_it_is_down_makes_it_a_modifier_not_a_tap() {
        let mut tap = ModifierTap::default();
        press(&mut tap, SUPER, Some(ModifierKey::Super));
        press(&mut tap, LETTER_T, None);
        assert_eq!(tap.release(LETTER_T), None);
        assert_eq!(tap.release(SUPER), None);
    }

    #[test]
    fn two_modifiers_together_are_no_tap_of_either() {
        let mut tap = ModifierTap::default();
        press(&mut tap, SUPER, Some(ModifierKey::Super));
        press(&mut tap, SHIFT, Some(ModifierKey::Shift));
        assert_eq!(tap.release(SHIFT), None);
        assert_eq!(tap.release(SUPER), None);
    }

    #[test]
    fn a_modifier_pressed_while_another_key_is_down_is_no_tap() {
        let mut tap = ModifierTap::default();
        press(&mut tap, LETTER_T, None);
        press(&mut tap, SUPER, Some(ModifierKey::Super));
        assert_eq!(tap.release(SUPER), None);
    }

    #[test]
    fn a_mouse_button_or_wheel_while_it_is_down_makes_it_no_tap() {
        let mut tap = ModifierTap::default();
        press(&mut tap, SUPER, Some(ModifierKey::Super));
        tap.interrupt();
        assert_eq!(tap.release(SUPER), None);
        press(&mut tap, SUPER, Some(ModifierKey::Super));
        assert_eq!(
            tap.release(SUPER),
            Some(ModifierKey::Super),
            "the next is fresh"
        );
    }

    #[test]
    fn an_ordinary_key_is_never_a_tap() {
        let mut tap = ModifierTap::default();
        press(&mut tap, LETTER_T, None);
        assert_eq!(tap.release(LETTER_T), None);
    }

    #[test]
    fn keysyms_name_their_modifier_for_either_key() {
        assert_eq!(
            ModifierTap::modifier_of(Keysym::Super_R),
            Some(ModifierKey::Super)
        );
        assert_eq!(
            ModifierTap::modifier_of(Keysym::Control_L),
            Some(ModifierKey::Ctrl)
        );
        assert_eq!(ModifierTap::modifier_of(Keysym::t), None);
    }
}
