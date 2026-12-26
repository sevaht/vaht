//! `bindings.toml`: what keys and mouse buttons do (02 §6).
//!
//! ```toml
//! [keys]
//! "Super+T" = "exec kitty"
//! "Super+X Super+T" = "exec xterm"
//! "Super+M" = "key-mode moving"
//!
//! [key_modes.moving]
//! "Left" = "move -10 0"
//!
//! [mouse.titlebar]
//! "Drag+Left" = "start-moving"
//!
//! [switches]
//! lid-close = "exec swaylock"
//!
//! [modifiers]
//! Super = "click-button root-menu"
//! ```
//!
//! A modifier in `[modifiers]` (Super, Alt, Ctrl or Shift, either key of the
//! pair) runs its command when it is pressed and let go on its own, as the
//! Windows key opens the start menu: another key or a mouse button pressed
//! while it is down makes it a modifier of that, and it runs nothing
//! ([`crate::modifier_tap`]).
//!
//! A key chord is modifiers joined by `+`, then an xkb key name; a chain
//! is chords separated by spaces ([`key_table`]). A mouse
//! trigger is modifiers, optionally `Double` or `Drag`, then a button. Either
//! takes exactly the modifiers it names, unless it says `AnyModifiers`
//! ([`matching`]). The
//! file replaces the built-in bindings as a whole, as Fluxbox's `keys` file
//! does, so what it says is everything that is bound.

mod changes;
mod document;
mod key_table;
mod matching;
mod mouse;
mod popup;

use std::collections::HashMap;
use std::fmt;

use serde::de::{self, Deserializer};
use smithay::input::keyboard::ModifiersState;
use smithay::input::keyboard::{Keysym, xkb};
use vaht_ipc::{KeyModePopup, MouseContext};
pub(crate) use vaht_ipc::{ModifierKey, SwitchFlip};

use super::command::{Command, KeyModeSwitch};

pub(crate) use self::changes::BindingChanges;
use self::key_table::KeyTable;
pub(crate) use self::key_table::{KeyChain, KeyLookup};
pub(crate) use self::matching::Ambiguity;
use self::matching::ModifierRule;
use self::mouse::MouseTable;
pub(crate) use self::mouse::{ButtonLookup, MouseButton, contexts_under};
pub(crate) use self::popup::PopupView;
use crate::scene::PointerTarget;

/// Every binding.
#[derive(Debug, Clone, Default, serde::Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub(crate) struct Bindings {
    /// Key chords and chains, and what they do.
    #[serde(default)]
    keys: KeyTable,
    /// The keys bound in each key mode, by name, instead of `keys`.
    #[serde(default, deserialize_with = "Bindings::deserialize_key_modes")]
    key_modes: HashMap<String, KeyTable>,
    /// What each key mode's popup says, by the mode's name.
    #[serde(default)]
    key_mode_popups: HashMap<String, KeyModePopup>,
    /// Mouse triggers and what they do, by where the pointer is.
    #[serde(default)]
    mouse: MouseTable,
    /// What a laptop's lid or a convertible's tablet mode flipping does.
    #[serde(default)]
    switches: HashMap<SwitchFlip, Command>,
    /// What a modifier pressed and let go on its own does, in the default
    /// key mode.
    #[serde(default)]
    modifiers: HashMap<ModifierKey, Command>,
}

/// Which switch flipped.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum SwitchKind {
    /// A laptop's lid.
    Lid,
    /// A convertible's tablet mode.
    TabletMode,
}

impl SwitchKind {
    /// Returns the flip of this switch to on (`is_on`: the lid closed, or
    /// a tablet) or off.
    pub(crate) const fn flip(self, is_on: bool) -> SwitchFlip {
        match (self, is_on) {
            (Self::Lid, true) => SwitchFlip::LidClose,
            (Self::Lid, false) => SwitchFlip::LidOpen,
            (Self::TabletMode, true) => SwitchFlip::TabletModeOn,
            (Self::TabletMode, false) => SwitchFlip::TabletModeOff,
        }
    }
}

impl Bindings {
    /// Returns every command bound: keys', the mouse's, switches' and modifiers'.
    pub(crate) fn commands(&self) -> impl Iterator<Item = &Command> {
        self.keys
            .commands()
            .chain(self.key_modes.values().flat_map(KeyTable::commands))
            .chain(self.mouse.commands())
            .chain(self.switches.values())
            .chain(self.modifiers.values())
    }

    /// Returns what `key`, pressed and let go on its own, is bound to.
    pub(crate) fn modifier_tap(&self, key: ModifierKey) -> Option<&Command> {
        self.modifiers.get(&key)
    }

    /// Returns what `flip` is bound to.
    pub(crate) fn switch(&self, flip: SwitchFlip) -> Option<&Command> {
        self.switches.get(&flip)
    }

    /// Returns the names of the key modes, `default` (`[keys]`) among them.
    pub(crate) fn key_mode_names(&self) -> impl Iterator<Item = &str> {
        std::iter::once(KeyModeSwitch::DEFAULT).chain(self.key_modes.keys().map(String::as_str))
    }

    /// Returns what `chord` is bound to after the chain `before` matched, in
    /// `mode`.
    ///
    /// With no mode, or no such mode, `[keys]` is used.
    pub(crate) fn key(
        &self,
        mode: Option<&str>,
        before: &[ChordPattern],
        chord: KeyChord,
    ) -> KeyLookup<'_> {
        mode.and_then(|mode| self.key_modes.get(mode))
            .unwrap_or(&self.keys)
            .lookup(before, chord)
    }

    /// Reads `[key_modes]`, refusing a mode named as `[keys]` is.
    fn deserialize_key_modes<'de, D: Deserializer<'de>>(
        deserializer: D,
    ) -> Result<HashMap<String, KeyTable>, D::Error> {
        let modes: HashMap<String, KeyTable> = serde::Deserialize::deserialize(deserializer)?;
        if modes.contains_key(KeyModeSwitch::DEFAULT) {
            return Err(de::Error::custom(format!(
                "[key_modes.{0}] cannot be: `{0}` is the mode [keys] binds",
                KeyModeSwitch::DEFAULT
            )));
        }
        Ok(modes)
    }

    /// Returns what the popup of the key mode `name` says, if the file says
    /// anything of it.
    pub(crate) fn popup(&self, name: &str) -> Option<&KeyModePopup> {
        self.key_mode_popups.get(name)
    }

    /// Makes sure every popup is of a key mode there is, and every label
    /// of a key the mode binds.
    ///
    /// # Errors
    ///
    /// Returns the first that is not.
    pub(crate) fn check_popups(&self) -> Result<(), String> {
        for (name, popup) in &self.key_mode_popups {
            let Some(table) = self.key_modes.get(name) else {
                return Err(format!(
                    "[key_mode_popups.{name}] is of a key mode that is not bound"
                ));
            };
            for key in popup.labels.keys() {
                let chain = KeyChain::parse(key)
                    .map_err(|why| format!("[key_mode_popups.{name}] label `{key}`: {why}"))?;
                if !table.binds(&chain) {
                    return Err(format!(
                        "[key_mode_popups.{name}] labels `{key}`, which `[key_modes.{name}]` does \
                         not bind"
                    ));
                }
            }
        }
        Ok(())
    }

    /// Returns whether the key mode `name` is bound.
    pub(crate) fn has_key_mode(&self, name: &str) -> bool {
        self.key_modes.contains_key(name)
    }

    /// Returns what turning the wheel is bound to ([`MouseTable::scroll`]).
    pub(crate) fn scroll(
        &self,
        target: Option<&PointerTarget>,
        modifiers: Modifiers,
        steps: f64,
    ) -> ButtonLookup<'_> {
        self.mouse.scroll(target, modifiers, steps)
    }

    /// Returns what pressing a button is bound to ([`MouseTable::button`]).
    pub(crate) fn button(
        &self,
        contexts: &[MouseContext],
        modifiers: Modifiers,
        button: MouseButton,
        is_double: bool,
    ) -> ButtonLookup<'_> {
        self.mouse.button(contexts, modifiers, button, is_double)
    }
}

/// A set of modifier keys, one bit each.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub(crate) struct Modifiers(u8);

impl Modifiers {
    /// The modifiers by name, in the order vaht writes them. Fluxbox's names
    /// are accepted too.
    const NAMES: [(&str, &str, Self); 4] = [
        ("Super", "Mod4", Self(1 << 3)),
        ("Ctrl", "Control", Self(1 << 1)),
        ("Alt", "Mod1", Self(1)),
        ("Shift", "Shift", Self::SHIFT),
    ];

    /// Shift.
    pub(crate) const SHIFT: Self = Self(1 << 2);

    /// Returns whether Shift is among these.
    pub(crate) const fn has_shift(self) -> bool {
        self.0 & Self::SHIFT.0 != 0
    }

    /// Returns the modifiers held in `state`.
    pub(crate) fn held(state: &ModifiersState) -> Self {
        let [
            (_, _, super_key),
            (_, _, control),
            (_, _, alt),
            (_, _, shift),
        ] = Self::NAMES;
        let bit = |is_held: bool, modifier: Self| if is_held { modifier.0 } else { 0 };
        Self(
            bit(state.logo, super_key)
                | bit(state.ctrl, control)
                | bit(state.alt, alt)
                | bit(state.shift, shift),
        )
    }

    /// Returns the modifier named `name`, in any letter case.
    fn named(name: &str) -> Option<Self> {
        Self::NAMES
            .iter()
            .find(|(written, alias, _)| {
                name.eq_ignore_ascii_case(written) || name.eq_ignore_ascii_case(alias)
            })
            .map(|&(.., modifier)| modifier)
    }

    /// Splits a binding's text at `+` into modifiers and the remaining words.
    ///
    /// The last word names the key or button.
    fn split_from(text: &str) -> Result<(Self, Vec<&str>), String> {
        if text.trim() != text || text.contains(char::is_whitespace) {
            return Err(format!(
                "`{text}`: only keys chain (several chords, separated by spaces), and names \
                 have no spaces"
            ));
        }
        let mut modifiers = Self::default();
        let mut rest = Vec::new();
        let words: Vec<&str> = text.split('+').collect();
        let Some((last, before)) = words.split_last() else {
            return Err("a binding needs a key or button".to_owned());
        };
        for word in before {
            if word.is_empty() {
                return Err(format!("`{text}` has an empty name between `+`s"));
            }
            if let Some(modifier) = Self::named(word) {
                if !modifiers.insert(modifier) {
                    return Err(format!("`{text}` names a modifier twice"));
                }
            } else {
                rest.push(*word);
            }
        }
        rest.push(last);
        Ok((modifiers, rest))
    }

    /// Returns whether every one of `other` is among these.
    const fn contains(self, other: Self) -> bool {
        self.0 & other.0 == other.0
    }

    /// Returns how many there are.
    const fn count(self) -> u32 {
        self.0.count_ones()
    }

    /// Adds `other`, unless it is already there; returns whether it was new.
    const fn insert(&mut self, other: Self) -> bool {
        let is_new = self.0 & other.0 == 0;
        self.0 |= other.0;
        is_new
    }
}

/// Writes the modifiers as a prefix: `Super+Alt+`.
impl fmt::Display for Modifiers {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        for (name, _, modifier) in Self::NAMES {
            if self.0 & modifier.0 != 0 {
                write!(formatter, "{name}+")?;
            }
        }
        Ok(())
    }
}

/// A key with modifiers, such as `Super+T`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) struct KeyChord {
    /// The modifiers held.
    modifiers: Modifiers,
    /// The key, as the keysym it gives without modifiers.
    key: Keysym,
}

impl KeyChord {
    /// The chord of `key` (as its keysym without modifiers) pressed with
    /// `modifiers` held.
    pub(crate) const fn new(modifiers: Modifiers, key: Keysym) -> Self {
        Self { modifiers, key }
    }

    /// Escape, without modifiers: what ends a key chain or key mode.
    pub(crate) const fn escape() -> Self {
        Self::new(Modifiers(0), Keysym::Escape)
    }

    /// Returns the caps to show for it: a cap for each modifier, then the
    /// key.
    pub(crate) fn caps(self) -> Vec<String> {
        let mut caps = Vec::new();
        for (name, _, modifier) in Modifiers::NAMES {
            if self.modifiers.0 & modifier.0 != 0 {
                caps.push(name.to_owned());
                caps.push("+".to_owned());
            }
        }
        caps.push(xkb::keysym_get_name(self.key));
        caps
    }

    /// Returns whether the key is a modifier, as Shift or Super are.
    pub(crate) const fn is_modifier(self) -> bool {
        self.key.is_modifier_key()
    }

    /// Parses `Super+T`, a chord as it is pressed.
    pub(super) fn parse(text: &str) -> Result<Self, String> {
        let (modifiers, words) = Modifiers::split_from(text)?;
        let key = Self::keysym(text, &words)?;
        Ok(Self::new(modifiers, key))
    }

    /// Returns the keysym `words`, what `text` has besides modifiers, name.
    fn keysym(text: &str, words: &[&str]) -> Result<Keysym, String> {
        let [key] = words else {
            return Err(format!(
                "`{text}`: modifiers are Super, Ctrl, Alt and Shift; `{}` is not one",
                words.first().copied().unwrap_or_default()
            ));
        };
        // xkb panics on names with NUL in them; no key has one.
        let keysym = if key.is_empty() || key.contains('\0') {
            Keysym::NoSymbol
        } else {
            // Case-insensitive, preferring the lower case: that is the keysym
            // the key gives without Shift, which is what a press is matched by.
            xkb::keysym_from_name(key, xkb::KEYSYM_CASE_INSENSITIVE)
        };
        if keysym == Keysym::NoSymbol {
            return Err(format!("`{key}` is not an xkb key name"));
        }
        Ok(keysym)
    }
}

impl fmt::Display for KeyChord {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            formatter,
            "{}{}",
            self.modifiers,
            xkb::keysym_get_name(self.key)
        )
    }
}

impl<'de> serde::Deserialize<'de> for KeyChord {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let text = String::deserialize(deserializer)?;
        Self::parse(&text).map_err(de::Error::custom)
    }
}

/// A chord as a binding writes it: the key, and the modifiers it needs.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) struct ChordPattern {
    /// The modifiers it needs.
    rule: ModifierRule,
    /// The key.
    key: Keysym,
}

impl ChordPattern {
    /// Parses `Super+T` or `AnyModifiers+XF86AudioPlay`.
    fn parse(text: &str) -> Result<Self, String> {
        let (rule, words) = ModifierRule::split_from(text)?;
        let key = KeyChord::keysym(text, &words)?;
        Ok(Self { rule, key })
    }

    /// Returns the chord that presses it with no other modifiers.
    const fn chord(self) -> KeyChord {
        KeyChord::new(self.rule.named, self.key)
    }
}

impl fmt::Display for ChordPattern {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "{}{}", self.rule, xkb::keysym_get_name(self.key))
    }
}

#[cfg(test)]
mod tests {
    use rstest::rstest;

    use super::mouse::{ButtonBindings, MouseTrigger};
    use super::*;
    use crate::scene::WindowTarget;
    use crate::window_manager::FramePart;

    #[test]
    fn a_modifier_tapped_on_its_own_runs_its_binding() {
        let bindings: Bindings =
            toml::from_str("[modifiers]\nSuper = \"click-button root-menu\"\n")
                .expect("the test's TOML is well-formed");
        assert!(bindings.modifier_tap(ModifierKey::Super).is_some());
        assert!(bindings.modifier_tap(ModifierKey::Alt).is_none());
        assert_eq!(bindings.commands().count(), 1);
    }

    #[rstest]
    #[case::a_chord("\"Super+T\"")]
    #[case::an_ordinary_key("T")]
    #[case::the_sides_of_a_key("Super_L")]
    fn only_a_bare_modifier_can_be_tapped(#[case] key: &str) {
        let result = toml::from_str::<Bindings>(&format!("[modifiers]\n{key} = \"exit\"\n"));
        assert!(result.is_err(), "{key}");
    }

    #[test]
    fn a_switch_flipping_runs_its_binding() {
        let bindings: Bindings = toml::from_str("[switches]\nlid-close = \"exec swaylock\"\n")
            .expect("the test's TOML is well-formed");
        let closed = SwitchKind::Lid.flip(true);
        assert!(bindings.switch(closed).is_some(), "the lid closed");
        assert!(bindings.switch(SwitchKind::Lid.flip(false)).is_none());
        assert_eq!(SwitchKind::TabletMode.flip(true), SwitchFlip::TabletModeOn);
        assert_eq!(
            SwitchKind::TabletMode.flip(false),
            SwitchFlip::TabletModeOff
        );
    }

    #[test]
    fn an_unknown_switch_is_refused() {
        assert!(toml::from_str::<Bindings>("[switches]\nlid-shut = \"exit\"\n").is_err());
    }
    use crate::config::command::{Action, WindowManagerAction};

    /// Parses a bindings file.
    fn bindings(text: &str) -> Result<Bindings, String> {
        toml::from_str(text).map_err(|error| error.message().to_owned())
    }

    /// The modifiers with the keys `names` held: "alt", "super", "shift".
    fn held(names: &[&str]) -> Modifiers {
        Modifiers::held(&ModifiersState {
            alt: names.contains(&"alt"),
            logo: names.contains(&"super"),
            shift: names.contains(&"shift"),
            ..ModifiersState::default()
        })
    }

    #[rstest]
    #[case::up_on_the_desktop(-120.0, None, Some("workspace previous"))]
    #[case::down_on_the_desktop(120.0, None, Some("workspace next"))]
    #[case::no_turn(0.0, None, None)]
    #[case::unbound_on_a_window(
        -120.0,
        Some(PointerTarget::Window(WindowTarget::Frame {
            window: crate::window_manager::WindowId::new(1),
            part: FramePart::Titlebar(vaht_ui::Point::new(1, 1)),
        })),
        None
    )]
    fn the_wheel_runs_what_it_is_bound_to_where_it_turns(
        #[case] steps: f64,
        #[case] target: Option<PointerTarget>,
        #[case] expected: Option<&str>,
    ) {
        let bindings = bindings(
            "[mouse.desktop]\n\"ScrollUp\" = \"workspace previous\"\n\
             \"ScrollDown\" = \"workspace next\"\n",
        )
        .expect("the test's input is well-formed");
        let expected = expected.map(|text| {
            Command::Run(Action::parse(text).expect("the test's input is well-formed"))
        });
        let expected = expected.as_ref().map_or(ButtonLookup::Unbound, |command| {
            ButtonLookup::Bound(ButtonBindings {
                press: Some(command),
                drag: None,
            })
        });
        assert_eq!(
            bindings.scroll(target.as_ref(), Modifiers::default(), steps),
            expected
        );
    }

    #[rstest]
    #[case::the_exact_one_in_the_first_context(&["shift"], "raise")]
    #[case::the_marked_one_over_a_later_context(&["super"], "lower")]
    fn a_marked_mouse_binding_takes_other_modifiers(
        #[case] names: &[&str],
        #[case] expected: &str,
    ) {
        let parsed = bindings(
            "[mouse.titlebar]\n\"Shift+Left\" = \"raise\"\n\"AnyModifiers+Left\" = \"lower\"\n\
             [mouse.window]\n\"Super+Left\" = \"start-moving\"\n",
        )
        .expect("the test's input is well-formed");
        let expected =
            Command::Run(Action::parse(expected).expect("the test's input is well-formed"));
        let contexts = [MouseContext::Titlebar, MouseContext::Window];
        assert_eq!(
            parsed.button(&contexts, held(names), MouseButton::Left, false),
            ButtonLookup::Bound(ButtonBindings {
                press: Some(&expected),
                drag: None
            })
        );
    }

    #[test]
    fn mouse_bindings_that_tie_run_neither() {
        let parsed = bindings(
            "[mouse.desktop]\n\"AnyModifiers+Shift+ScrollUp\" = \"reload\"\n\
             \"AnyModifiers+Alt+ScrollUp\" = \"exit\"\n",
        )
        .expect("the test's input is well-formed");
        assert_eq!(
            parsed.scroll(None, held(&["alt", "shift"]), -120.0),
            ButtonLookup::Ambiguous(Ambiguity {
                pressed: "Alt+Shift+ScrollUp".to_owned(),
                bindings: vec![
                    "AnyModifiers+Alt+ScrollUp".to_owned(),
                    "AnyModifiers+Shift+ScrollUp".to_owned()
                ],
            })
        );
    }

    #[test]
    fn chords_are_matched_by_modifiers_and_the_unshifted_key() {
        let parsed =
            bindings("[keys]\n\"Mod4+R\" = \"exec fuzzel\"\n\"Alt+Shift+Tab\" = \"raise\"")
                .expect("valid bindings");
        let super_r = KeyChord::new(held(&["super"]), Keysym::r);
        assert_eq!(
            parsed.key(None, &[], super_r),
            KeyLookup::Bound(&Command::Run(Action::Exec("fuzzel".to_owned())))
        );
        assert_eq!(super_r.to_string(), "Super+r");
        let alt_shift_tab = KeyChord::new(held(&["alt", "shift"]), Keysym::Tab);
        assert_eq!(
            parsed.key(None, &[], alt_shift_tab),
            KeyLookup::Bound(&Command::Run(Action::WindowManager(
                WindowManagerAction::Raise
            )))
        );
        assert_eq!(
            parsed.key(None, &[], KeyChord::new(held(&["alt"]), Keysym::Tab)),
            KeyLookup::Unbound,
            "Alt+Tab is not Alt+Shift+Tab"
        );
    }

    #[test]
    fn alternatives_run_one_command_and_share_its_turns() {
        let parsed = bindings(
            "[keys]\n\"XF86AudioPlay | Super+P|x t\" = { toggle = [\"raise\", \"lower\"] }\n\
             [mouse.desktop]\n\"Left | Super+Right\" = \"reload\"\n",
        )
        .expect("valid bindings");
        let media = KeyChord::new(Modifiers::default(), Keysym::XF86_AudioPlay);
        let super_p = KeyChord::new(held(&["super"]), Keysym::p);
        let KeyLookup::Bound(Command::Toggle(first)) = parsed.key(None, &[], media) else {
            panic!("the media key is bound");
        };
        let KeyLookup::Bound(Command::Toggle(second)) = parsed.key(None, &[], super_p) else {
            panic!("Super+P is bound");
        };
        assert_eq!(first.next(), &first.commands()[0]);
        assert_eq!(second.next(), &second.commands()[1], "one toggle's turns");
        let x = KeyChord::new(Modifiers::default(), Keysym::x);
        assert!(matches!(parsed.key(None, &[], x), KeyLookup::Chain(_)));
        let desktop = |names: &[&str], button| {
            parsed.button(&[MouseContext::Desktop], held(names), button, false)
        };
        let left = desktop(&[], MouseButton::Left);
        assert!(matches!(left, ButtonLookup::Bound(_)), "{left:?}");
        assert_eq!(desktop(&["super"], MouseButton::Right), left);
    }

    #[test]
    fn a_frame_context_comes_before_window_and_double_falls_back_to_press() {
        let parsed = bindings(
            "[mouse.titlebar]\n\"Left\" = \"raise\"\n\"Drag+Left\" = \"start-moving\"\n\
             [mouse.window]\n\"Left\" = \"lower\"\n\"Alt+Left\" = \"start-moving\"",
        )
        .expect("valid bindings");
        let contexts = [MouseContext::Titlebar, MouseContext::Window];
        let none = Modifiers::default();
        let ButtonLookup::Bound(titlebar) = parsed.button(&contexts, none, MouseButton::Left, true)
        else {
            panic!("the titlebar binds Left");
        };
        assert_eq!(
            titlebar.press,
            Some(&Command::Run(Action::WindowManager(
                WindowManagerAction::Raise
            )))
        );
        assert_eq!(titlebar.drag, Some(&Command::Run(Action::StartMoving)));
        let ButtonLookup::Bound(alt) =
            parsed.button(&contexts, held(&["alt"]), MouseButton::Left, false)
        else {
            panic!("the window binds Alt+Left");
        };
        assert_eq!(alt.press, Some(&Command::Run(Action::StartMoving)));
        assert_eq!(
            parsed.button(&contexts, none, MouseButton::Right, false),
            ButtonLookup::Unbound
        );
    }

    #[rstest]
    #[case::unknown_key("[keys]\n\"Super+Banana\" = \"close\"", "not an xkb key name")]
    #[case::alternative_twice("[keys]\n\"a | A\" = \"close\"", "bound twice")]
    #[case::alternative_bound_elsewhere(
        "[keys]\n\"a | b\" = \"close\"\n\"b\" = \"kill\"",
        "bound twice"
    )]
    #[case::empty_alternative("[keys]\n\"a |\" = \"close\"", "nothing on one side")]
    #[case::bad_alternative("[keys]\n\"a | Banana\" = \"close\"", "not an xkb key name")]
    #[case::button_among_keys("[keys]\n\"a | Drag+Left\" = \"close\"", "is not one")]
    #[case::unknown_modifier("[keys]\n\"Hyper+T\" = \"close\"", "is not one")]
    #[case::same_chord_twice(
        "[keys]\n\"Super+T\" = \"close\"\n\"Mod4+t\" = \"kill\"",
        "bound twice"
    )]
    #[case::mode_named_default("[key_modes.default]\n\"a\" = \"close\"", "cannot be")]
    #[case::modifier_twice("[keys]\n\"Alt+Alt+T\" = \"close\"", "twice")]
    #[case::unknown_gesture("[mouse.titlebar]\n\"Triple+Left\" = \"close\"", "neither")]
    #[case::dragged_wheel("[mouse.desktop]\n\"Drag+ScrollUp\" = \"close\"", "wheel")]
    #[case::repeating_button(
        "[mouse.desktop]\n\"Left\" = { repeat = \"close\" }",
        "only key bindings"
    )]
    #[case::chained_buttons("[mouse.desktop]\n\"Left Right\" = \"close\"", "only keys chain")]
    #[case::unknown_context("[mouse.dock]\n\"Left\" = \"close\"", "unknown variant")]
    #[case::unknown_table("[keyz]", "unknown field")]
    fn mistakes_are_explained(#[case] text: &str, #[case] expected: &str) {
        let error = bindings(text).expect_err(text);
        assert!(error.contains(expected), "{error}");
    }

    #[rstest]
    #[case::plain("Left")]
    #[case::modified_double("Super+Alt+Double+Right")]
    #[case::modified_drag("Ctrl+Drag+Middle")]
    #[case::wheel("ScrollDown")]
    fn triggers_write_what_they_read(#[case] text: &str) {
        let trigger = MouseTrigger::parse(text).unwrap_or_else(|error| {
            panic!("`{text}` is a well-formed trigger in the test: {error}")
        });
        assert_eq!(trigger.to_string(), text);
    }
}
