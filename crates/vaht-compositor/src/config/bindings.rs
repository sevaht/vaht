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
//! ```
//!
//! A key chord is modifiers joined by `+`, then an xkb key name; a chain
//! is chords separated by spaces ([`key_table`]). A mouse
//! trigger is modifiers, optionally `Double` or `Drag`, then a button. Either
//! takes exactly the modifiers it names, unless it says `AnyModifiers`
//! ([`matching`]). The
//! file replaces the built-in bindings as a whole, as Fluxbox's `keys` file
//! does, so what it says is everything that is bound.

mod key_table;
mod matching;

use std::collections::HashMap;
use std::fmt;
use std::hash::Hash;

use serde::de::{self, Deserializer};
use smithay::input::keyboard::ModifiersState;
use smithay::input::keyboard::{Keysym, xkb};

use super::command::{Command, KeyModeSwitch};
use super::unique_map;
use crate::button_codes;
use crate::scene::{PointerTarget, WindowTarget};
use crate::taskbar::TaskbarHit;
use crate::window_manager::{FramePart, GripSide};

pub(crate) use self::key_table::KeyLookup;
use self::key_table::KeyTable;
pub(crate) use self::matching::Ambiguity;
use self::matching::Match;
use self::matching::ModifierRule;

/// What a mouse button press is bound to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum ButtonLookup<'bindings> {
    /// These.
    Bound(ButtonBindings<'bindings>),
    /// Nothing runs, but the press is taken: bindings tie for it.
    Ambiguous(Ambiguity),
    /// Nothing.
    Unbound,
}

/// Every binding.
#[derive(Debug, Clone, Default, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Bindings {
    /// Key chords and chains, and what they do.
    #[serde(default)]
    keys: KeyTable,
    /// The keys bound in each key mode, by name, instead of `keys`.
    #[serde(default, deserialize_with = "Bindings::deserialize_key_modes")]
    key_modes: HashMap<String, KeyTable>,
    /// Mouse triggers and what they do, by where the pointer is.
    #[serde(default)]
    mouse: HashMap<MouseContext, MouseBindings>,
    /// What a laptop's lid or a convertible's tablet mode flipping does.
    #[serde(default)]
    switches: HashMap<SwitchFlip, Command>,
}

/// A switch flipping: a laptop's lid, or a convertible's tablet mode.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Deserialize)]
#[serde(rename_all = "kebab-case")]
pub(crate) enum SwitchFlip {
    /// The lid closed.
    LidClose,
    /// The lid opened.
    LidOpen,
    /// The convertible folded into a tablet.
    TabletModeOn,
    /// The convertible unfolded into a laptop.
    TabletModeOff,
}

/// Which switch flipped.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum SwitchKind {
    /// A laptop's lid.
    Lid,
    /// A convertible's tablet mode.
    TabletMode,
}

impl SwitchFlip {
    /// Returns the flip of the `switch` to on (`is_on`: the lid closed, or
    /// a tablet) or off.
    pub(crate) const fn new(switch: SwitchKind, is_on: bool) -> Self {
        match (switch, is_on) {
            (SwitchKind::Lid, true) => Self::LidClose,
            (SwitchKind::Lid, false) => Self::LidOpen,
            (SwitchKind::TabletMode, true) => Self::TabletModeOn,
            (SwitchKind::TabletMode, false) => Self::TabletModeOff,
        }
    }
}

/// What a mouse button press is bound to in one context.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct ButtonBindings<'bindings> {
    /// Run when the button is pressed (or double-clicked).
    pub(crate) press: Option<&'bindings Command>,
    /// Run when the pointer moves while the button is held.
    pub(crate) drag: Option<&'bindings Command>,
}

impl Bindings {
    /// Returns every command bound: keys', the mouse's and switches'.
    pub(crate) fn commands(&self) -> impl Iterator<Item = &Command> {
        self.keys
            .commands()
            .chain(self.key_modes.values().flat_map(KeyTable::commands))
            .chain(self.mouse.values().flat_map(|bindings| bindings.0.values()))
            .chain(self.switches.values())
    }

    /// Returns what `flip` is bound to.
    pub(crate) fn switch(&self, flip: SwitchFlip) -> Option<&Command> {
        self.switches.get(&flip)
    }

    /// Returns the names of the key modes, `default` (`[keys]`) among them.
    pub(crate) fn key_mode_names(&self) -> impl Iterator<Item = &str> {
        std::iter::once(KeyModeSwitch::DEFAULT).chain(self.key_modes.keys().map(String::as_str))
    }

    /// Returns what `chord` is bound to after the chords of a chain that
    /// `before` matched, in the key mode `mode` (`[keys]` if none, or if
    /// there is no such mode).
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

    /// Returns whether the key mode `name` is bound.
    pub(crate) fn has_key_mode(&self, name: &str) -> bool {
        self.key_modes.contains_key(name)
    }

    /// Returns what turning the wheel `steps` (in 120ths of a notch,
    /// negative up) over `target` with `modifiers` held is bound to.
    pub(crate) fn scroll(
        &self,
        target: Option<&PointerTarget>,
        modifiers: Modifiers,
        steps: f64,
    ) -> ButtonLookup<'_> {
        let Some(button) = MouseButton::for_scroll(steps) else {
            return ButtonLookup::Unbound;
        };
        match self.button(MouseContext::search_order(target), modifiers, button, false) {
            // A wheel has no drag to hold for.
            ButtonLookup::Bound(ButtonBindings { press: None, .. }) => ButtonLookup::Unbound,
            found @ (ButtonLookup::Bound(_)
            | ButtonLookup::Ambiguous(_)
            | ButtonLookup::Unbound) => found,
        }
    }

    /// Returns what pressing `button` with `modifiers` is bound to in the first of `contexts` that binds it at all.
    ///
    /// `is_double` says the press completes a double click, which a `Double`
    /// binding takes over from a plain one.
    pub(crate) fn button(
        &self,
        contexts: &[MouseContext],
        modifiers: Modifiers,
        button: MouseButton,
        is_double: bool,
    ) -> ButtonLookup<'_> {
        for context in contexts {
            let Some(bindings) = self.mouse.get(context) else {
                continue;
            };
            let find = |gesture| bindings.find(modifiers, gesture, button);
            let press = match is_double.then(|| find(Gesture::Double)) {
                None | Some(Match::Unbound) => find(Gesture::Press),
                Some(double) => double,
            };
            let tie = |gesture, tied: Vec<MouseTrigger>| {
                let pressed = MouseTrigger {
                    modifiers: ModifierRule::exactly(modifiers),
                    gesture,
                    button,
                };
                ButtonLookup::Ambiguous(Ambiguity::new(&pressed, tied))
            };
            let press = match press {
                Match::Bound((_, command)) => Some(command),
                Match::Unbound => None,
                Match::Ambiguous(tied) => {
                    return tie(Gesture::Press, tied.iter().map(|tied| tied.0).collect());
                }
            };
            let drag = match find(Gesture::Drag) {
                Match::Bound((_, command)) => Some(command),
                Match::Unbound => None,
                Match::Ambiguous(tied) => {
                    return tie(Gesture::Drag, tied.iter().map(|tied| tied.0).collect());
                }
            };
            if press.is_some() || drag.is_some() {
                return ButtonLookup::Bound(ButtonBindings { press, drag });
            }
        }
        ButtonLookup::Unbound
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

    /// Splits a binding's text at `+` into modifiers and the remaining words,
    /// the last of which names the key or button.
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

/// Where the pointer is when a mouse binding applies (Fluxbox's `OnWindow`,
/// `OnTitlebar`…). A press on a frame part looks in that part's context
/// first, then in `window`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Deserialize)]
#[serde(rename_all = "kebab-case")]
pub(crate) enum MouseContext {
    /// The desktop: no window.
    Desktop,
    /// The taskbar.
    Taskbar,
    /// A window's entry in the taskbar's window list.
    WindowListEntry,
    /// A window's titlebar, apart from its buttons: the strip from the line
    /// above it to the line under it, the lines at its sides included.
    Titlebar,
    /// Anywhere on a window, frame included.
    Window,
    /// A window's border: its lines below the titlebar's.
    Border,
    /// The left grip of a window's handle.
    GripLeft,
    /// The right grip of a window's handle.
    GripRight,
    /// A window's handle.
    Handle,
}

impl MouseContext {
    /// Returns the contexts a press on `target` (none: the desktop) looks
    /// in, most specific first: a frame part's own, then `window`; a window
    /// list entry's, then `taskbar`. A layer
    /// surface below the windows (a wallpaper) counts as the desktop; one
    /// above them (a panel) has no bindings: its client handles the press.
    pub(crate) const fn search_order(target: Option<&PointerTarget>) -> &'static [Self] {
        match target {
            Some(PointerTarget::Window(WindowTarget::Frame {
                part: FramePart::Titlebar(_),
                ..
            })) => &[Self::Titlebar, Self::Window],
            Some(PointerTarget::Window(WindowTarget::Frame {
                part: FramePart::Border(_),
                ..
            })) => &[Self::Border, Self::Window],
            Some(PointerTarget::Window(WindowTarget::Frame {
                part: FramePart::Handle,
                ..
            })) => &[Self::Handle, Self::Border, Self::Window],
            Some(PointerTarget::Window(WindowTarget::Frame {
                part: FramePart::Grip(GripSide::Left),
                ..
            })) => &[Self::GripLeft, Self::Window],
            Some(PointerTarget::Window(WindowTarget::Frame {
                part: FramePart::Grip(GripSide::Right),
                ..
            })) => &[Self::GripRight, Self::Window],
            Some(PointerTarget::Window(WindowTarget::Surface { .. })) => &[Self::Window],
            Some(PointerTarget::Taskbar(Some(TaskbarHit::Entry(_)))) => {
                &[Self::WindowListEntry, Self::Taskbar]
            }
            Some(PointerTarget::Taskbar(_)) => &[Self::Taskbar],
            Some(PointerTarget::Layer {
                is_below_windows: true,
                ..
            })
            | None => &[Self::Desktop],
            Some(
                PointerTarget::Layer {
                    is_below_windows: false,
                    ..
                }
                | PointerTarget::Unmanaged { .. }
                | PointerTarget::Lock { .. },
            ) => &[],
        }
    }
}

/// A mouse button, or a scroll wheel direction.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) enum MouseButton {
    /// The left button.
    Left,
    /// The middle button (the wheel, pressed).
    Middle,
    /// The right button.
    Right,
    /// The back side button.
    Back,
    /// The forward side button.
    Forward,
    /// The wheel, turned up.
    ScrollUp,
    /// The wheel, turned down.
    ScrollDown,
}

impl MouseButton {
    /// The buttons by name, with their Linux input codes (none for the
    /// wheel).
    const NAMES: [(&str, Self, Option<u32>); 7] = [
        ("Left", Self::Left, Some(button_codes::LEFT)),
        ("Right", Self::Right, Some(button_codes::RIGHT)),
        ("Middle", Self::Middle, Some(button_codes::MIDDLE)),
        ("Back", Self::Back, Some(button_codes::SIDE)),
        ("Forward", Self::Forward, Some(button_codes::EXTRA)),
        ("ScrollUp", Self::ScrollUp, None),
        ("ScrollDown", Self::ScrollDown, None),
    ];

    /// Returns the button with Linux input `code`, if bindings can name it.
    pub(crate) fn from_code(code: u32) -> Option<Self> {
        Self::NAMES
            .iter()
            .find(|(.., button_code)| *button_code == Some(code))
            .map(|&(_, button, _)| button)
    }

    /// Returns the wheel direction of a turn of `steps`: negative is up.
    /// None for no turn.
    fn for_scroll(steps: f64) -> Option<Self> {
        if steps < 0.0 {
            Some(Self::ScrollUp)
        } else if steps > 0.0 {
            Some(Self::ScrollDown)
        } else {
            None
        }
    }

    /// Returns the button named `name`, in any letter case.
    fn named(name: &str) -> Option<Self> {
        Self::NAMES
            .iter()
            .find(|(written, ..)| name.eq_ignore_ascii_case(written))
            .map(|&(_, button, _)| button)
    }

    /// Returns whether this is a wheel direction rather than a button.
    const fn is_scroll(self) -> bool {
        matches!(self, Self::ScrollUp | Self::ScrollDown)
    }
}

impl fmt::Display for MouseButton {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let name = Self::NAMES
            .iter()
            .find(|(_, button, _)| button == self)
            .map_or("?", |(name, ..)| *name);
        formatter.write_str(name)
    }
}

/// How a button is used.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum Gesture {
    /// Pressed.
    Press,
    /// Pressed twice in quick succession; the second press.
    Double,
    /// Pressed, then moved while held.
    Drag,
}

/// A mouse binding's trigger, such as `Alt+Drag+Left`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
struct MouseTrigger {
    /// The modifiers it needs.
    modifiers: ModifierRule,
    /// How the button is used.
    gesture: Gesture,
    /// Which mouse button it is on.
    button: MouseButton,
}

impl MouseTrigger {
    /// Parses `Alt+Drag+Left`.
    fn parse(text: &str) -> Result<Self, String> {
        let (modifiers, words) = ModifierRule::split_from(text)?;
        let (button_name, gestures) = words
            .split_last()
            .ok_or_else(|| "a mouse binding needs a button".to_owned())?;
        let button = MouseButton::named(button_name).ok_or_else(|| {
            format!(
                "`{button_name}` is not a button: Left, Middle, Right, Back, Forward, ScrollUp \
                 or ScrollDown"
            )
        })?;
        let gesture = match gestures {
            [] => Gesture::Press,
            [word] if word.eq_ignore_ascii_case("Double") => Gesture::Double,
            [word] if word.eq_ignore_ascii_case("Drag") => Gesture::Drag,
            [word] => {
                return Err(format!(
                    "`{text}`: `{word}` is neither a modifier nor Double or Drag"
                ));
            }
            [..] => return Err(format!("`{text}` names more than one of Double and Drag")),
        };
        if button.is_scroll() && gesture != Gesture::Press {
            return Err(format!(
                "`{text}`: the wheel cannot be double-clicked or dragged"
            ));
        }
        Ok(Self {
            modifiers,
            gesture,
            button,
        })
    }
}

impl fmt::Display for MouseTrigger {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let gesture = match self.gesture {
            Gesture::Press => "",
            Gesture::Double => "Double+",
            Gesture::Drag => "Drag+",
        };
        write!(formatter, "{}{gesture}{}", self.modifiers, self.button)
    }
}

impl<'de> serde::Deserialize<'de> for MouseTrigger {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let text = String::deserialize(deserializer)?;
        Self::parse(&text).map_err(de::Error::custom)
    }
}

/// The mouse bindings of one context.
#[derive(Debug, Clone, Default)]
struct MouseBindings(HashMap<MouseTrigger, Command>);

impl MouseBindings {
    /// Returns which trigger of `button` used as `gesture` the modifiers
    /// `held` pick, with its command.
    fn find(
        &self,
        held: Modifiers,
        gesture: Gesture,
        button: MouseButton,
    ) -> Match<(MouseTrigger, &Command)> {
        let candidates = self
            .0
            .iter()
            .filter(|(trigger, _)| trigger.gesture == gesture && trigger.button == button)
            .map(|(trigger, command)| (trigger.modifiers, (*trigger, command)));
        ModifierRule::pick(candidates, held)
    }
}

impl<'de> serde::Deserialize<'de> for MouseBindings {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let bindings: HashMap<MouseTrigger, Command> = unique_map::deserialize(deserializer)?;
        if let Some((trigger, _)) = bindings.iter().find(|(_, command)| command.repeats()) {
            return Err(de::Error::custom(format!(
                "`{trigger}`: only key bindings repeat"
            )));
        }
        Ok(Self(bindings))
    }
}

#[cfg(test)]
mod tests {
    use rstest::rstest;

    use super::*;

    #[test]
    fn a_switch_flipping_runs_its_binding() {
        let bindings: Bindings =
            toml::from_str("[switches]\nlid-close = \"exec swaylock\"\n").expect("valid");
        let closed = SwitchFlip::new(SwitchKind::Lid, true);
        assert!(bindings.switch(closed).is_some(), "the lid closed");
        assert!(
            bindings
                .switch(SwitchFlip::new(SwitchKind::Lid, false))
                .is_none()
        );
        assert_eq!(
            SwitchFlip::new(SwitchKind::TabletMode, true),
            SwitchFlip::TabletModeOn
        );
        assert_eq!(
            SwitchFlip::new(SwitchKind::TabletMode, false),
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
        .expect("valid");
        let expected = expected.map(|text| Command::Run(Action::parse(text).expect("valid")));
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
        .expect("valid");
        let expected = Command::Run(Action::parse(expected).expect("valid"));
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
        .expect("valid");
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
        let trigger = MouseTrigger::parse(text).expect(text);
        assert_eq!(trigger.to_string(), text);
    }
}
