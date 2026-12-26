//! Mouse bindings: what a button or the wheel does where the pointer is
//! (02 §6).

use std::collections::HashMap;
use std::fmt;

use serde::de::{self, Deserializer};
use vaht_ipc::MouseContext;

use super::super::command::Command;
use super::super::unique_map;
use super::matching::Match;
use super::{Ambiguity, ModifierRule, Modifiers};
use crate::button_codes;
use crate::scene::{PointerTarget, WindowTarget};
use crate::taskbar::TaskbarHit;
use crate::window_manager::{FramePart, GripSide};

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

/// What a mouse button press is bound to in one context.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct ButtonBindings<'bindings> {
    /// Run when the button is pressed (or double-clicked).
    pub(crate) press: Option<&'bindings Command>,
    /// Run when the pointer moves while the button is held.
    pub(crate) drag: Option<&'bindings Command>,
}

/// The mouse bindings of every context.
#[derive(Debug, Clone, Default, serde::Deserialize, schemars::JsonSchema)]
#[serde(transparent)]
pub(crate) struct MouseTable(HashMap<MouseContext, MouseBindings>);

impl MouseTable {
    /// Returns every command bound.
    pub(crate) fn commands(&self) -> impl Iterator<Item = &Command> {
        self.0.values().flat_map(|bindings| bindings.0.values())
    }

    /// Returns what turning the wheel `steps` over `target` with `modifiers`
    /// held is bound to.
    ///
    /// `steps` are in 120ths of a notch, negative up.
    pub(crate) fn scroll(
        &self,
        target: Option<&PointerTarget>,
        modifiers: Modifiers,
        steps: f64,
    ) -> ButtonLookup<'_> {
        let Some(button) = MouseButton::for_scroll(steps) else {
            return ButtonLookup::Unbound;
        };
        match self.button(contexts_under(target), modifiers, button, false) {
            // A wheel has no drag to hold for.
            ButtonLookup::Bound(ButtonBindings { press: None, .. }) => ButtonLookup::Unbound,
            found @ (ButtonLookup::Bound(_)
            | ButtonLookup::Ambiguous(_)
            | ButtonLookup::Unbound) => found,
        }
    }

    /// Returns what pressing `button` with `modifiers` is bound to in the first
    /// of `contexts` that binds it at all.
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
            let Some(bindings) = self.0.get(context) else {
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

/// Returns the contexts a press on `target` (none: the desktop) looks in,
/// most specific first.
///
/// A frame part's own comes before `window`; a window list entry's, before
/// `taskbar`. A layer surface below the windows (a wallpaper) counts as the
/// desktop; one above them (a panel) has no bindings: its client handles the
/// press.
pub(crate) const fn contexts_under(target: Option<&PointerTarget>) -> &'static [MouseContext] {
    use MouseContext as Context;
    match target {
        Some(PointerTarget::Window(WindowTarget::Frame {
            part: FramePart::Titlebar(_),
            ..
        })) => &[Context::Titlebar, Context::Window],
        Some(PointerTarget::Window(WindowTarget::Frame {
            part: FramePart::Border(_),
            ..
        })) => &[Context::Border, Context::Window],
        Some(PointerTarget::Window(WindowTarget::Frame {
            part: FramePart::Handle,
            ..
        })) => &[Context::Handle, Context::Border, Context::Window],
        Some(PointerTarget::Window(WindowTarget::Frame {
            part: FramePart::Grip(GripSide::Left),
            ..
        })) => &[Context::GripLeft, Context::Window],
        Some(PointerTarget::Window(WindowTarget::Frame {
            part: FramePart::Grip(GripSide::Right),
            ..
        })) => &[Context::GripRight, Context::Window],
        Some(PointerTarget::Window(WindowTarget::Surface { .. })) => &[Context::Window],
        Some(PointerTarget::Taskbar(Some(TaskbarHit::Entry(_)))) => {
            &[Context::WindowListEntry, Context::Taskbar]
        }
        Some(PointerTarget::Taskbar(_)) => &[Context::Taskbar],
        Some(PointerTarget::Layer {
            is_below_windows: true,
            ..
        })
        | None => &[Context::Desktop],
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

/// A mouse button, or a scroll wheel direction.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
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
    pub(crate) fn named(name: &str) -> Option<Self> {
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

impl serde::Serialize for MouseButton {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_str(self)
    }
}

impl<'de> serde::Deserialize<'de> for MouseButton {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let name = String::deserialize(deserializer)?;
        Self::named(&name).ok_or_else(|| {
            let known: Vec<&str> = Self::NAMES.iter().map(|(name, ..)| *name).collect();
            de::Error::custom(format!(
                "`{name}` is no mouse button; they are {}",
                known.join(", ")
            ))
        })
    }
}

impl schemars::JsonSchema for MouseButton {
    fn schema_name() -> std::borrow::Cow<'static, str> {
        "MouseButton".into()
    }

    fn json_schema(_generator: &mut schemars::SchemaGenerator) -> schemars::Schema {
        let names: Vec<&str> = Self::NAMES.iter().map(|(name, ..)| *name).collect();
        schemars::json_schema!({ "type": "string", "enum": names })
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
pub(super) enum Gesture {
    /// Pressed.
    Press,
    /// Pressed twice in quick succession; the second press.
    Double,
    /// Pressed, then moved while held.
    Drag,
}

/// A mouse binding's trigger, such as `Alt+Drag+Left`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(super) struct MouseTrigger {
    /// The modifiers it needs.
    modifiers: ModifierRule,
    /// How the button is used.
    gesture: Gesture,
    /// Which mouse button it is on.
    button: MouseButton,
}

impl MouseTrigger {
    /// Parses `Alt+Drag+Left`.
    pub(super) fn parse(text: &str) -> Result<Self, String> {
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

impl schemars::JsonSchema for MouseBindings {
    fn schema_name() -> std::borrow::Cow<'static, str> {
        "MouseBindings".into()
    }

    fn json_schema(generator: &mut schemars::SchemaGenerator) -> schemars::Schema {
        schemars::json_schema!({
            "type": "object",
            "description": "Triggers, such as `Alt+Drag+Left`, and what each does.",
            "additionalProperties": generator.subschema_for::<Command>(),
        })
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
