//! The input state that outlives a single event, and its decisions.
//!
//! [`Input`] decides whose a key event is (a bound press, and its release,
//! are vaht's and never reach the client) and what a button press does
//! ([`PressOutcome`]), and keeps the timers that repeat a held key binding
//! and raise a window the pointer rests on. Its decisions are values: the
//! compositor carries them out through the seat (01 §7).

use std::collections::HashSet;
use std::time::{Duration, Instant};

use smithay::backend::input::{
    Axis, AxisSource, Event as _, InputBackend, KeyState, PointerAxisEvent as _,
};
use smithay::input::keyboard::{FilterResult, Keycode, Keysym};
use smithay::input::pointer::AxisFrame;

use smithay::reexports::wayland_server::protocol::wl_surface::WlSurface;

use crate::Compositor;
use crate::button_codes;
use crate::config::{
    Ambiguity, Bindings, ButtonLookup, Command, Config, KeyChord, KeyModeSwitch, KeyboardSettings,
    Modifiers, MouseButton, contexts_under,
};
use crate::event_loop_handles::EventLoopHandles;
use crate::event_source::{RepeatingTimer, Timer};
use crate::execution::ExecutionContext;
use crate::key_chain::{ChordOutcome, KeyChain};
use crate::menu::MenuKey;
use crate::modifier_tap::ModifierTap;
use crate::scene::{PointerTarget, WindowTarget};
use crate::taskbar::TaskbarHit;
use crate::touch::TouchRoutes;
use crate::tray::{TrayAction, TrayItemKey};
use crate::window_manager::{FramePart, WindowDrag, WindowId};

/// One notch of a wheel, in the 120ths that high-resolution wheels report.
pub(crate) const V120_PER_NOTCH: i32 = 120;

/// Scroll distance per wheel notch, in the 120ths that high-resolution wheels
/// report.
///
/// A notch is 120, and libinput maps it to 15 units.
pub(crate) const SCROLL_UNITS_PER_V120: f64 = 15.0 / 120.0;

/// Returns the scroll `event` as the frame a client receives.
pub(crate) fn axis_frame<B: InputBackend>(event: &B::PointerAxisEvent) -> AxisFrame {
    let source = event.source();
    let mut frame = AxisFrame::new(event.time()).source(source);
    for axis in [Axis::Horizontal, Axis::Vertical] {
        let discrete = event.amount_v120(axis);
        let amount = event
            .amount(axis)
            .unwrap_or_else(|| discrete.unwrap_or(0.0) * SCROLL_UNITS_PER_V120);
        if amount != 0.0 {
            // Whether fingers and content move together (natural
            // scrolling), for a program that draws what follows them.
            frame = frame
                .value(axis, amount)
                .relative_direction(axis, event.relative_direction(axis));
            if let Some(discrete) = discrete {
                #[expect(
                    clippy::cast_possible_truncation,
                    reason = "v120 values are whole numbers"
                )]
                let steps = discrete as i32;
                frame = frame.v120(axis, steps);
            }
        }
        // A finger lifted from a touchpad ends kinetic scrolling.
        if source == AxisSource::Finger && event.amount(axis) == Some(0.0) {
            frame = frame.stop(axis);
        }
    }
    frame
}

/// A button press, with what decides what it does.
#[derive(Debug, Clone, Copy)]
pub(crate) struct ButtonPress<'target> {
    /// The button's Linux input code.
    pub(crate) button: u32,
    /// What is under the pointer; none for the bare desktop.
    pub(crate) target: Option<&'target PointerTarget>,
    /// The modifiers held.
    pub(crate) modifiers: Modifiers,
    /// Whether the pointer is on a titlebar button.
    pub(crate) is_on_titlebar_button: bool,
    /// When it happened.
    pub(crate) time: Instant,
}

/// What a press does to focus and stacking, apart from any binding it runs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Claim {
    /// Both stay as they are.
    ///
    /// The press was a binding's, made with modifiers held, and the binding
    /// says what is to happen.
    Nothing,
    /// The window pressed, or with none the desktop, takes focus.
    Focus,
    /// The window pressed is raised, and takes focus.
    FocusAndRaise,
}

impl Claim {
    /// Returns what `press` on `window`, which does `then`, claims.
    fn of(
        press: &ButtonPress<'_>,
        then: &AfterClick,
        window: Option<WindowId>,
        config: &Config,
    ) -> Self {
        let is_modified = press.modifiers != Modifiers::default();
        let is_bindings = matches!(
            then,
            AfterClick::RunBinding { .. } | AfterClick::ReportAmbiguity(_)
        );
        if is_modified && is_bindings {
            Self::Nothing
        } else if window.is_some() && config.settings.focus.raise_on_click {
            Self::FocusAndRaise
        } else {
            Self::Focus
        }
    }
}

/// What a button press does.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum PressOutcome {
    /// A layer surface above the windows (a panel, a notification) was
    /// pressed.
    ///
    /// The press is its client's alone, and the surface may take the keyboard.
    ClickLayer(WlSurface),
    /// An X program's menu or tooltip, or a locker's surface, was pressed.
    ///
    /// The press is its program's, and focus stays where it is.
    ClickUnmanaged,
    /// The taskbar was pressed; focus stays where it is.
    ClickTaskbar {
        /// The window whose entry was pressed, which a binding acts on.
        window: Option<WindowId>,
        /// What happens.
        then: AfterClick,
    },
    /// A window, or the desktop, was pressed.
    Click {
        /// The window pressed, which gets focus; none for the desktop,
        /// which takes it from every window.
        window: Option<WindowId>,
        /// What the press does to focus and stacking first.
        claim: Claim,
        /// What happens then.
        then: AfterClick,
    },
}

/// What a key press vaht takes does.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum KeyPress {
    /// Runs a key binding's command.
    Binding(Command),
    /// Tells of bindings that tie for the key, so none runs.
    Ambiguous(Ambiguity),
    /// Acts on the open menus.
    Menu(MenuKey),
    /// Switches to this virtual terminal (Ctrl+Alt+F1 and so on).
    SwitchTerminal(i32),
    /// Tells the program recording a chord that this one was pressed.
    Recorded(KeyChord),
    /// Ends the window being picked, with none: a key was pressed.
    EndPicking,
}

/// What a press on a window or the desktop does after focusing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum AfterClick {
    /// The titlebar button of this window is held down until released.
    HoldTitlebarButton(WindowId),
    /// The taskbar button pressed is held down until released.
    HoldTaskbarButton,
    /// The tray item pressed is asked for what the button means.
    AskTrayItem(TrayItemKey, TrayAction),
    /// Bindings tie for the press: it is held from the client, and told of.
    ReportAmbiguity(Ambiguity),
    /// The press is bound: `press` runs now.
    ///
    /// The press is held from the client, and `drag` runs if the pointer moves
    /// first.
    RunBinding {
        /// Run on the press.
        press: Option<Box<Command>>,
        /// Run once the press becomes a drag.
        drag: Option<Box<Command>>,
    },
    /// An unbound press on this part of the window's frame drags the window as
    /// the part does.
    ///
    /// A border moves it, the handle or a grip resizes it.
    DragFrame(WindowId, WindowDrag),
    /// Nothing of vaht's: the client under the pointer gets the press.
    PassToClient,
}

/// Counts wheel notches from the turns a wheel reports.
///
/// A high-resolution wheel reports a notch in several small turns (in 120ths
/// of a notch), and a binding must run once for the notch, not once for each
/// turn.
#[derive(Debug, Default)]
pub(crate) struct WheelNotches {
    /// What the turns so far add up to, less the notches already counted,
    /// in 120ths of a notch (positive down).
    remainder: f64,
    /// When the last turn came, in milliseconds.
    last_time: Option<u32>,
}

impl WheelNotches {
    /// How long a pause makes the wheel start over: a part of a notch is
    /// forgotten after it.
    const PAUSE_MS: u32 = 500;

    /// Adds a turn of `steps` at `time` (milliseconds), and returns the whole
    /// notches it completes.
    ///
    /// `steps` are 120ths of a notch, positive down; the notches are negative
    /// up.
    pub(crate) fn turn(&mut self, steps: f64, time: u32) -> i32 {
        let paused = self
            .last_time
            .is_some_and(|last| time.wrapping_sub(last) > Self::PAUSE_MS);
        self.last_time = Some(time);
        // Turning back, or pausing, forgets a part of a notch.
        if paused || self.remainder * steps < 0.0 {
            self.remainder = 0.0;
        }
        self.remainder += steps;
        let notch = f64::from(V120_PER_NOTCH);
        let whole = (self.remainder / notch).trunc();
        self.remainder -= whole * notch;
        #[expect(
            clippy::cast_possible_truncation,
            reason = "a wheel turn is a few notches, far inside i32"
        )]
        let notches = whole as i32;
        notches
    }
}

/// The input state that outlives a single event.
#[derive(Debug, Default)]
pub(crate) struct Input {
    /// The wheel turns that have not yet made a notch.
    pub(crate) wheel: WheelNotches,
    /// Keys whose press was a binding: their releases are vaht's too.
    suppressed_keys: HashSet<Keycode>,
    /// The repeating key binding being held, if any.
    key_repeat: Option<KeyRepeat>,
    /// The last button press, to recognize a double click.
    last_click: Option<Click>,
    /// Raises the window the pointer rests on, with auto-raise.
    auto_raise: Option<Timer<Compositor>>,
    /// The key chain pressed so far, and the key mode.
    key_chain: KeyChain,
    /// The keys down, and the modifier among them that may yet be a tap.
    modifier_tap: ModifierTap,
    /// The command of the modifier tapped by the key event just handled.
    ///
    /// The caller runs it once the keyboard is done with it.
    tapped: Option<Command>,
    /// The touch points down, and where each goes.
    pub(crate) touch: TouchRoutes,
    /// Whether a stylus's tip is down on vaht's own parts, standing in for
    /// the pointer's left button.
    pub(crate) is_stylus_the_pointer: bool,
}

impl Input {
    /// Switches to the key mode `switch` of `bindings`.
    pub(crate) fn switch_key_mode(&mut self, switch: &KeyModeSwitch, bindings: &Bindings) {
        self.key_chain.switch_mode(switch, bindings);
    }

    /// Returns the key mode that is on, if not `[keys]`'s.
    pub(crate) fn key_mode(&self) -> Option<&KeyModeSwitch> {
        self.key_chain.switch()
    }

    /// Follows `bindings` read again.
    pub(crate) fn bindings_changed(&mut self, bindings: &Bindings) {
        self.key_chain.bindings_changed(bindings);
    }

    /// Follows a key event: `keysym` is the key `keycode`, pressed or let go
    /// as `state`. A modifier let go that was pressed on its own, while
    /// `may_run` and in the default key mode with no chain begun, is a tap
    /// of what `bindings` binds it to, which [`Self::take_tapped`] returns.
    pub(crate) fn follow_modifier_tap(
        &mut self,
        keycode: Keycode,
        state: KeyState,
        keysym: Keysym,
        (may_run, bindings): (bool, &Bindings),
    ) {
        match state {
            KeyState::Pressed => self
                .modifier_tap
                .press(keycode, ModifierTap::modifier_of(keysym)),
            KeyState::Released => {
                let tapped = self.modifier_tap.release(keycode);
                if may_run && self.key_chain.mode().is_none() && !self.key_chain.is_waiting() {
                    self.tapped = tapped
                        .and_then(|modifier| bindings.modifier_tap(modifier))
                        .cloned();
                }
            }
        }
    }

    /// Makes a modifier held through a mouse button, the wheel or a touch
    /// no tap.
    pub(crate) fn interrupt_modifier_tap(&mut self) {
        self.modifier_tap.interrupt();
    }

    /// Takes the command of the modifier the last key event tapped.
    pub(crate) const fn take_tapped(&mut self) -> Option<Command> {
        self.tapped.take()
    }

    /// Takes the release of `keycode` from clients, as its press was vaht's
    /// (an open menu's).
    pub(crate) fn claim_release(&mut self, keycode: Keycode) {
        self.key_repeat = None;
        self.suppressed_keys.insert(keycode);
    }

    /// Decides whose a key event is: the client's, or vaht's, with the
    /// command a bound press runs ([`KeyChain`]). `chord` is the press,
    /// at `now`, with its modifiers, if the key has a keysym. A press
    /// vaht takes has its release taken too, and any press or that key's
    /// release ends a repeat.
    pub(crate) fn key(
        &mut self,
        keycode: Keycode,
        (state, now): (KeyState, Instant),
        chord: Option<KeyChord>,
        bindings: &Bindings,
    ) -> FilterResult<Option<KeyPress>> {
        match state {
            KeyState::Pressed => {
                self.key_repeat = None;
                // A fresh press of a key whose release was never seen.
                self.suppressed_keys.remove(&keycode);
                let Some(chord) = chord else {
                    return FilterResult::Forward;
                };
                let taken = match self.key_chain.press(chord, now, bindings) {
                    ChordOutcome::Pass => return FilterResult::Forward,
                    ChordOutcome::Taken => None,
                    ChordOutcome::Ambiguous(ambiguity) => Some(KeyPress::Ambiguous(ambiguity)),
                    ChordOutcome::Run(command) => {
                        tracing::debug!(%chord, "key binding");
                        Some(KeyPress::Binding(command))
                    }
                };
                self.suppressed_keys.insert(keycode);
                FilterResult::Intercept(taken)
            }
            KeyState::Released => {
                if self
                    .key_repeat
                    .as_ref()
                    .is_some_and(|repeat| repeat.keycode == keycode)
                {
                    self.key_repeat = None;
                }
                if self.suppressed_keys.remove(&keycode) {
                    FilterResult::Intercept(None)
                } else {
                    FilterResult::Forward
                }
            }
        }
    }

    /// Decides what `press` does under `config`.
    ///
    /// On a panel, it is the panel's; otherwise the window pressed is focused
    /// (and raised, if the settings say so; neither for a binding pressed with
    /// modifiers held), then a titlebar button pressed
    /// without modifiers is held, a bound press runs its binding, and an
    /// unbound press on a border resizes. A double click is recognized here,
    /// so the press is recorded.
    pub(crate) fn press(&mut self, press: &ButtonPress<'_>, config: &Config) -> PressOutcome {
        let target = press.target;
        if let Some(PointerTarget::Unmanaged { .. } | PointerTarget::Lock { .. }) = target {
            return PressOutcome::ClickUnmanaged;
        }
        if let Some(PointerTarget::Layer {
            surface,
            is_below_windows: false,
            ..
        }) = target
        {
            return PressOutcome::ClickLayer(surface.clone());
        }
        if let Some(PointerTarget::Taskbar(hit)) = target {
            let is_plain = press.modifiers == Modifiers::default();
            let tray_action = TrayAction::for_button(press.button);
            let then = match (hit, tray_action) {
                (Some(TaskbarHit::TrayItem(item)), Some(action)) if is_plain => {
                    AfterClick::AskTrayItem(*item, action)
                }
                // Only the left button presses a button, and a window's entry
                // takes the others as bindings: a right click is its window
                // menu.
                (Some(hit), _)
                    if hit.is_button()
                        && is_plain
                        && (press.button == button_codes::LEFT
                            || !matches!(hit, TaskbarHit::Entry(_))) =>
                {
                    AfterClick::HoldTaskbarButton
                }
                (Some(_) | None, _) => self.bound_or_border(press, config),
            };
            return PressOutcome::ClickTaskbar {
                window: hit.and_then(TaskbarHit::window),
                then,
            };
        }
        let window = target.and_then(PointerTarget::window);
        let then = match target {
            Some(PointerTarget::Window(WindowTarget::Frame {
                window,
                part: FramePart::Titlebar(_),
            })) if press.is_on_titlebar_button && press.modifiers == Modifiers::default() => {
                AfterClick::HoldTitlebarButton(*window)
            }
            _ => self.bound_or_border(press, config),
        };
        PressOutcome::Click {
            window,
            claim: Claim::of(press, &then, window, config),
            then,
        }
    }

    /// Runs `command`, bound to `keycode`, again and again while the key is
    /// held.
    ///
    /// It runs at `rate` per second, or the keyboard's own when `None`.
    pub(crate) fn repeat_key_binding(
        &mut self,
        keycode: Keycode,
        command: Command,
        keyboard: KeyboardSettings,
        event_loop: EventLoopHandles<'_>,
    ) {
        let EventLoopHandles { handle, ledger } = event_loop;
        let interval = Duration::from_secs(1) / keyboard.repeat_rate.get();
        let started = RepeatingTimer::start(
            handle,
            ledger,
            Duration::from_millis(u64::from(keyboard.repeat_delay_milliseconds)),
            interval,
            move |compositor: &mut Compositor| {
                let window = compositor.window_manager.focused();
                compositor.execute(&command, &mut ExecutionContext::for_window(window));
            },
        );
        match started {
            Ok(timer) => {
                self.key_repeat = Some(KeyRepeat {
                    keycode,
                    _timer: timer,
                });
            }
            Err(error) => tracing::warn!(
                error = &error as &dyn std::error::Error,
                "could not repeat a key binding"
            ),
        }
    }

    /// Raises `window` once `delay` has passed, if it still has focus then;
    /// replaces any raise pending.
    pub(crate) fn raise_later(
        &mut self,
        window: WindowId,
        delay: Duration,
        event_loop: EventLoopHandles<'_>,
    ) {
        let EventLoopHandles { handle, ledger } = event_loop;
        let raise = Timer::once(handle, ledger, delay, move |compositor: &mut Compositor| {
            if compositor.window_manager.focused() == Some(window) {
                compositor.window_manager.raise(window);
            }
        });
        match raise {
            Ok(timer) => self.auto_raise = Some(timer),
            Err(error) => tracing::warn!(
                error = &error as &dyn std::error::Error,
                "could not schedule raising a window"
            ),
        }
    }

    /// Cancels a raise pending.
    pub(crate) fn cancel_raise(&mut self) {
        self.auto_raise = None;
    }

    /// Returns what `press`, past the titlebar buttons, does: its binding,
    /// or a border resize, or nothing.
    fn bound_or_border(&mut self, press: &ButtonPress<'_>, config: &Config) -> AfterClick {
        let window = press.target.and_then(PointerTarget::binding_window);
        let interval = config.settings.windows.double_click_interval();
        let is_double = self.is_double_click(press.button, window, press.time, interval);
        let found = MouseButton::from_code(press.button).map_or(ButtonLookup::Unbound, |button| {
            config.bindings.button(
                contexts_under(press.target),
                press.modifiers,
                button,
                is_double,
            )
        });
        match found {
            ButtonLookup::Bound(bindings) => {
                return AfterClick::RunBinding {
                    press: bindings.press.cloned().map(Box::new),
                    drag: bindings.drag.cloned().map(Box::new),
                };
            }
            ButtonLookup::Ambiguous(ambiguity) => return AfterClick::ReportAmbiguity(ambiguity),
            ButtonLookup::Unbound => {}
        }
        match press.target {
            Some(PointerTarget::Window(WindowTarget::Frame { window, part })) => part
                .default_drag()
                .map_or(AfterClick::PassToClient, |drag| {
                    AfterClick::DragFrame(*window, drag)
                }),
            Some(
                PointerTarget::Window(WindowTarget::Surface { .. })
                | PointerTarget::Taskbar(_)
                | PointerTarget::Layer { .. }
                | PointerTarget::Unmanaged { .. }
                | PointerTarget::Lock { .. },
            )
            | None => AfterClick::PassToClient,
        }
    }

    /// Records a press of `button` on `window` (or the desktop) at `now`.
    ///
    /// It returns whether it completes a double click, within `interval` of
    /// the press before. A third quick press starts a new one.
    fn is_double_click(
        &mut self,
        button: u32,
        window: Option<WindowId>,
        now: Instant,
        interval: Duration,
    ) -> bool {
        let is_double = self.last_click.as_ref().is_some_and(|click| {
            click.button == button
                && click.window == window
                && now.duration_since(click.at) <= interval
        });
        self.last_click = (!is_double).then_some(Click {
            button,
            window,
            at: now,
        });
        is_double
    }
}

/// A repeating key binding being held.
#[derive(Debug)]
struct KeyRepeat {
    /// The key held.
    keycode: Keycode,
    /// Runs the binding again until dropped.
    _timer: RepeatingTimer<Compositor>,
}

/// A button press, remembered to recognize a double click.
#[derive(Debug, Clone, Copy)]
struct Click {
    /// The button's Linux input code.
    button: u32,
    /// The window pressed, or none for the desktop.
    window: Option<WindowId>,
    /// When.
    at: Instant,
}

#[cfg(test)]
mod tests {
    use rstest::rstest;

    use super::*;
    use crate::window_manager::{HorizontalEdge, ResizeEdges, VerticalEdge};

    /// The Alt key, as bindings name it.
    fn alt() -> Modifiers {
        Modifiers::held(&smithay::input::keyboard::ModifiersState {
            alt: true,
            ..Default::default()
        })
    }

    /// The window every press lands on.
    fn window() -> WindowId {
        WindowId::new(7)
    }

    /// The edges of the right border.
    fn right_edge() -> ResizeEdges {
        ResizeEdges {
            horizontal: HorizontalEdge::Right,
            vertical: VerticalEdge::None,
        }
    }

    /// What is under the pointer.
    #[derive(Debug, Clone, Copy)]
    enum Under {
        /// A window's taskbar entry.
        TaskbarEntry,
        /// The taskbar's clock.
        TaskbarClock,
        /// A program's icon in the tray.
        TrayItem,
        /// The bare desktop.
        Desktop,
        /// The window's titlebar, off its buttons.
        Titlebar,
        /// One of the window's titlebar buttons.
        TitlebarButton,
        /// The window's right border.
        Border,
    }

    impl Under {
        /// Returns the pointer target, and whether it is a titlebar button.
        fn target(self) -> (Option<PointerTarget>, bool) {
            let frame = |part| {
                Some(PointerTarget::Window(WindowTarget::Frame {
                    window: window(),
                    part,
                }))
            };
            let titlebar = FramePart::Titlebar(vaht_ui::Point::new(5, 5));
            match self {
                Self::TaskbarEntry => (
                    Some(PointerTarget::Taskbar(Some(TaskbarHit::Entry(window())))),
                    false,
                ),
                Self::TaskbarClock => {
                    (Some(PointerTarget::Taskbar(Some(TaskbarHit::Clock))), false)
                }
                Self::TrayItem => (
                    Some(PointerTarget::Taskbar(Some(TaskbarHit::TrayItem(
                        TrayItemKey(1),
                    )))),
                    false,
                ),
                Self::Desktop => (None, false),
                Self::Titlebar => (frame(titlebar), false),
                Self::TitlebarButton => (frame(titlebar), true),
                Self::Border => (frame(FramePart::Border(right_edge())), false),
            }
        }
    }

    /// The configuration with `bindings` and `settings`, as files hold them.
    fn config(bindings: &str, settings: &str) -> Config {
        let mut config = Config::built_in();
        config.bindings =
            toml::from_str::<Bindings>(bindings).expect("the test's TOML is well-formed");
        config.settings = toml::from_str(settings).expect("the test's TOML is well-formed");
        config
    }

    /// Bindings on the titlebar and on windows with Alt.
    const BINDINGS: &str = "[mouse.titlebar]\n\"Double+Left\" = \"maximize\"\n\
                            [mouse.window]\n\"Alt+Left\" = \"start-moving\"\n\
                            [mouse.window-list-entry]\n\"Alt+Left\" = \"lower\"\n";

    /// Presses the left button once on `under` with `modifiers` held.
    fn press(
        input: &mut Input,
        config: &Config,
        under: Under,
        modifiers: Modifiers,
        time: Instant,
    ) -> PressOutcome {
        let (target, is_on_titlebar_button) = under.target();
        input.press(
            &ButtonPress {
                button: button_codes::LEFT,
                target: target.as_ref(),
                modifiers,
                is_on_titlebar_button,
                time,
            },
            config,
        )
    }

    /// Returns what the press does after focusing, and what it claims.
    fn then(outcome: PressOutcome) -> (AfterClick, Claim) {
        match outcome {
            PressOutcome::Click { then, claim, .. } => (then, claim),
            PressOutcome::ClickTaskbar { then, .. } => (then, Claim::Nothing),
            PressOutcome::ClickLayer(_) => panic!("no layer surface was pressed"),
            PressOutcome::ClickUnmanaged => panic!("no X11 menu was pressed"),
        }
    }

    /// The outcome of a press bound to run the action `text`, with no drag.
    fn runs(text: &str) -> AfterClick {
        let action = crate::config::Action::parse(text).expect("a valid action");
        AfterClick::RunBinding {
            press: Some(Box::new(Command::Run(action))),
            drag: None,
        }
    }

    #[rstest]
    #[case::titlebar_button(Under::TitlebarButton, false, AfterClick::HoldTitlebarButton(window()))]
    #[case::titlebar_button_with_alt_runs_the_window_binding(
        Under::TitlebarButton,
        true,
        runs("start-moving")
    )]
    #[case::unbound_titlebar(Under::Titlebar, false, AfterClick::PassToClient)]
    #[case::unbound_border(
        Under::Border,
        false,
        AfterClick::DragFrame(window(), WindowDrag::Move)
    )]
    #[case::bound_border(Under::Border, true, runs("start-moving"))]
    #[case::unbound_desktop(Under::Desktop, false, AfterClick::PassToClient)]
    #[case::taskbar_entry(Under::TaskbarEntry, false, AfterClick::HoldTaskbarButton)]
    #[case::taskbar_entry_with_alt_runs_its_binding(Under::TaskbarEntry, true, runs("lower"))]
    #[case::unbound_clock(Under::TaskbarClock, false, AfterClick::PassToClient)]
    #[case::tray_item(
        Under::TrayItem,
        false,
        AfterClick::AskTrayItem(TrayItemKey(1), TrayAction::Activate)
    )]
    fn a_press_does_what_is_under_it_and_its_bindings_say(
        #[case] under: Under,
        #[case] holds_alt: bool,
        #[case] expected: AfterClick,
    ) {
        let config = config(BINDINGS, "");
        let modifiers = if holds_alt {
            alt()
        } else {
            Modifiers::default()
        };
        let outcome = press(
            &mut Input::default(),
            &config,
            under,
            modifiers,
            Instant::now(),
        );
        assert_eq!(then(outcome).0, expected);
    }

    #[rstest]
    #[case::raised_by_default("", Under::Titlebar, false, Claim::FocusAndRaise)]
    #[case::not_raised_when_the_settings_say_so(
        "[focus]\nraise_on_click = false\n",
        Under::Titlebar,
        false,
        Claim::Focus
    )]
    #[case::nothing_to_raise_on_the_desktop("", Under::Desktop, false, Claim::Focus)]
    #[case::a_modified_binding_takes_neither("", Under::Border, true, Claim::Nothing)]
    #[case::a_modified_press_bound_to_nothing_is_a_click("", Under::Desktop, true, Claim::Focus)]
    fn a_press_claims_focus_and_stacking_unless_it_is_a_modified_binding(
        #[case] settings: &str,
        #[case] under: Under,
        #[case] holds_alt: bool,
        #[case] claim: Claim,
    ) {
        let config = config(BINDINGS, settings);
        let modifiers = if holds_alt {
            alt()
        } else {
            Modifiers::default()
        };
        let outcome = press(
            &mut Input::default(),
            &config,
            under,
            modifiers,
            Instant::now(),
        );
        assert_eq!(then(outcome).1, claim);
    }

    #[test]
    fn a_taskbar_press_leaves_focus_alone_and_acts_on_the_entrys_window() {
        let config = config(BINDINGS, "");
        let outcome = press(
            &mut Input::default(),
            &config,
            Under::TaskbarEntry,
            alt(),
            Instant::now(),
        );
        assert!(matches!(
            outcome,
            PressOutcome::ClickTaskbar { window: Some(entry), .. } if entry == window()
        ));
    }

    #[test]
    fn a_second_quick_press_is_a_double_click_and_a_third_starts_over() {
        let config = config(BINDINGS, "");
        let mut input = Input::default();
        let start = Instant::now();
        let quickly = config.settings.windows.double_click_interval() / 2;
        let outcomes: Vec<AfterClick> = (0..3)
            .map(|count| {
                let time = start + quickly * count;
                then(press(
                    &mut input,
                    &config,
                    Under::Titlebar,
                    Modifiers::default(),
                    time,
                ))
                .0
            })
            .collect();
        assert_eq!(
            outcomes,
            [
                AfterClick::PassToClient,
                runs("maximize"),
                AfterClick::PassToClient,
            ]
        );
    }

    #[test]
    fn presses_too_far_apart_are_not_a_double_click() {
        let config = config(BINDINGS, "");
        let mut input = Input::default();
        let start = Instant::now();
        let slowly = config.settings.windows.double_click_interval() * 2;
        press(
            &mut input,
            &config,
            Under::Titlebar,
            Modifiers::default(),
            start,
        );
        let second = press(
            &mut input,
            &config,
            Under::Titlebar,
            Modifiers::default(),
            start + slowly,
        );
        assert_eq!(then(second).0, AfterClick::PassToClient);
    }

    #[test]
    fn a_titlebar_button_press_does_not_count_toward_a_double_click() {
        let config = config(BINDINGS, "");
        let mut input = Input::default();
        let now = Instant::now();
        press(
            &mut input,
            &config,
            Under::TitlebarButton,
            Modifiers::default(),
            now,
        );
        let next = press(
            &mut input,
            &config,
            Under::Titlebar,
            Modifiers::default(),
            now,
        );
        assert_eq!(then(next).0, AfterClick::PassToClient);
    }

    #[test]
    fn small_wheel_turns_make_one_notch_between_them() {
        let mut wheel = WheelNotches::default();
        let notches: Vec<i32> = (0..4).map(|turn| wheel.turn(30.0, turn * 10)).collect();
        assert_eq!(notches, [0, 0, 0, 1], "a notch is four turns of 30");
        let more: Vec<i32> = (4..8).map(|turn| wheel.turn(30.0, turn * 10)).collect();
        assert_eq!(more, [0, 0, 0, 1], "and the next notch likewise");
    }

    #[test]
    fn a_whole_notch_is_one_and_a_fast_spin_is_several_with_the_direction_kept() {
        let mut wheel = WheelNotches::default();
        assert_eq!(wheel.turn(120.0, 0), 1);
        assert_eq!(wheel.turn(-120.0, 10), -1);
        assert_eq!(wheel.turn(360.0, 20), 3);
        assert_eq!(wheel.turn(-240.0, 30), -2);
    }

    #[test]
    fn turning_back_or_pausing_forgets_part_of_a_notch() {
        let mut wheel = WheelNotches::default();
        assert_eq!(wheel.turn(90.0, 0), 0);
        assert_eq!(wheel.turn(-60.0, 10), 0, "turned back: the 90 is forgotten");
        assert_eq!(wheel.turn(-60.0, 20), -1, "60 and 60 up make a notch");
        assert_eq!(wheel.turn(90.0, 100), 0);
        assert_eq!(wheel.turn(60.0, 2_000), 0, "a pause: the 90 is forgotten");
    }

    /// Scrolling as a backend with one touchpad sends it.
    mod scrolling {
        use std::path::PathBuf;

        use smithay::backend::input::{
            Axis, AxisRelativeDirection, AxisSource, Device, DeviceCapability, Event, InputBackend,
            InputTime, UnusedEvent,
        };

        use super::super::axis_frame;

        /// A backend of one scrolling device, with no other events.
        struct Scrolling;

        /// Its device.
        #[derive(Debug, PartialEq, Eq, Hash)]
        struct Wheel;

        impl Device for Wheel {
            fn id(&self) -> String {
                "wheel".to_owned()
            }

            fn name(&self) -> String {
                "wheel".to_owned()
            }

            fn has_capability(&self, capability: DeviceCapability) -> bool {
                capability == DeviceCapability::Pointer
            }

            fn usb_id(&self) -> Option<(u32, u32)> {
                None
            }

            fn syspath(&self) -> Option<PathBuf> {
                None
            }
        }

        /// A natural-scrolling touchpad moving down.
        struct Natural;

        impl Event<Scrolling> for Natural {
            fn time(&self) -> InputTime {
                InputTime::now()
            }

            fn device(&self) -> Wheel {
                Wheel
            }
        }

        impl smithay::backend::input::PointerAxisEvent<Scrolling> for Natural {
            fn amount(&self, axis: Axis) -> Option<f64> {
                (axis == Axis::Vertical).then_some(5.0)
            }

            fn amount_v120(&self, _axis: Axis) -> Option<f64> {
                None
            }

            fn source(&self) -> AxisSource {
                AxisSource::Finger
            }

            fn relative_direction(&self, _axis: Axis) -> AxisRelativeDirection {
                AxisRelativeDirection::Inverted
            }
        }

        impl InputBackend for Scrolling {
            type Device = Wheel;
            type KeyboardKeyEvent = UnusedEvent;
            type PointerAxisEvent = Natural;
            type PointerButtonEvent = UnusedEvent;
            type PointerMotionEvent = UnusedEvent;
            type PointerMotionAbsoluteEvent = UnusedEvent;
            type GestureSwipeBeginEvent = UnusedEvent;
            type GestureSwipeUpdateEvent = UnusedEvent;
            type GestureSwipeEndEvent = UnusedEvent;
            type GesturePinchBeginEvent = UnusedEvent;
            type GesturePinchUpdateEvent = UnusedEvent;
            type GesturePinchEndEvent = UnusedEvent;
            type GestureHoldBeginEvent = UnusedEvent;
            type GestureHoldEndEvent = UnusedEvent;
            type TouchDownEvent = UnusedEvent;
            type TouchUpEvent = UnusedEvent;
            type TouchMotionEvent = UnusedEvent;
            type TouchCancelEvent = UnusedEvent;
            type TouchFrameEvent = UnusedEvent;
            type TabletToolAxisEvent = UnusedEvent;
            type TabletToolProximityEvent = UnusedEvent;
            type TabletToolTipEvent = UnusedEvent;
            type TabletToolButtonEvent = UnusedEvent;
            type TabletPadButtonEvent = UnusedEvent;
            type TabletPadRingEvent = UnusedEvent;
            type TabletPadStripEvent = UnusedEvent;
            type SwitchToggleEvent = UnusedEvent;
            type SpecialEvent = ();
        }

        #[test]
        fn a_scroll_says_which_way_the_fingers_went() {
            let frame = axis_frame::<Scrolling>(&Natural);
            assert_eq!(frame.relative_direction.1, AxisRelativeDirection::Inverted);
        }
    }
}
