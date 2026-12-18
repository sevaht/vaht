//! The screens of a locked session (`[lock]`).
//!
//! Asleep once nobody uses them, the input that wakes them swallowed, and the
//! outputs left as they are when an output comes or goes.
//!
//! Screens go to sleep as `wlopm --off` puts them, through the same power
//! control: the outputs stay connected, so no profile changes, and any
//! input wakes them ([`Compositor::note_activity`]). The wait is counted
//! from the last input, which is only noted: one timer is armed for the
//! moment the wait could end, and finding input since, it waits the rest.
//!
//! An output switched off at its button looks to vaht like one unplugged,
//! so while locked such a change is held: a gone output is dropped and a
//! new one left off, and nothing else lights. The outputs are set up as
//! usual (at least one on) at the first input, or when the session is
//! unlocked.

use std::time::{Duration, Instant};

use smithay::backend::input::{
    ButtonState, InputBackend, InputEvent, KeyState, KeyboardKeyEvent as _, PointerButtonEvent as _,
};
use smithay::output::Output;

use crate::Compositor;
use crate::event_source::Timer;
use crate::outputs::OutputChanges;

/// A key or button, by its code: what can wake the screens and be
/// swallowed, its release with it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Swallowed {
    /// A key, by its code.
    Key(u32),
    /// A pointer button, by its code.
    Button(u32),
}

/// An input, as far as the screens of a locked session care.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct LockedInput {
    /// The key or button, if it is one.
    press: Option<Swallowed>,
    /// Whether it was pressed, not let go.
    is_pressed: bool,
}

impl LockedInput {
    /// Returns the key `code` pressed (`is_pressed`) or let go.
    pub(crate) const fn key(code: u32, is_pressed: bool) -> Self {
        Self {
            press: Some(Swallowed::Key(code)),
            is_pressed,
        }
    }

    /// Returns `event` as far as the screens of a locked session care.
    pub(crate) fn of<B: InputBackend>(event: &InputEvent<B>) -> Self {
        #[expect(
            clippy::wildcard_enum_match_arm,
            reason = "only keys and buttons wake and are swallowed; motion and the rest pass"
        )]
        match event {
            InputEvent::Keyboard { event } => {
                Self::key(event.key_code().raw(), event.state() == KeyState::Pressed)
            }
            InputEvent::PointerButton { event } => Self {
                press: Some(Swallowed::Button(event.button_code())),
                is_pressed: event.state() == ButtonState::Pressed,
            },
            _ => Self {
                press: None,
                is_pressed: false,
            },
        }
    }
}

/// What the screens of a locked session are doing.
#[derive(Debug)]
pub(crate) struct LockedScreens {
    /// When the last input came.
    last_input: Instant,
    /// Puts the screens to sleep, or looks again, when the wait could end.
    timer: Option<Timer<Compositor>>,
    /// Whether vaht put the screens to sleep, and no input has woken them.
    is_asleep: bool,
    /// The inputs that woke the screens, until they are let go.
    swallowed: Vec<Swallowed>,
    /// Whether an output came or went while the layout was held, so the
    /// outputs are to be set up again.
    is_layout_pending: bool,
    /// The outputs that came while the layout was held, whose windows go
    /// back to them once they are set up.
    arrived: Vec<Output>,
}

impl Default for LockedScreens {
    fn default() -> Self {
        Self {
            last_input: Instant::now(),
            timer: None,
            is_asleep: false,
            swallowed: Vec::new(),
            is_layout_pending: false,
            arrived: Vec::new(),
        }
    }
}

impl LockedScreens {
    /// Returns how much of `wait` is left at `now` since `last_input`;
    /// none once it is over.
    fn wait_left(last_input: Instant, wait: Duration, now: Instant) -> Option<Duration> {
        wait.checked_sub(now.saturating_duration_since(last_input))
            .filter(|left| !left.is_zero())
    }
}

impl Compositor {
    /// Follows the session locking: the wait for the screens to sleep
    /// starts.
    pub(crate) fn begin_locked_screens(&mut self) {
        self.locked_screens.last_input = Instant::now();
        if let Some(wait) = self.config.settings.lock.screens_off_after() {
            self.wait_to_sleep(wait);
        }
    }

    /// Follows the session unlocking: the screens wake, and the outputs are
    /// set up again if an output came or went while locked.
    pub(crate) fn end_locked_screens(&mut self) {
        self.locked_screens.timer = None;
        self.locked_screens.swallowed.clear();
        if std::mem::take(&mut self.locked_screens.is_asleep) {
            self.note_activity();
        }
        self.set_up_held_outputs();
    }

    /// Returns whether, while the session is locked, outputs coming and
    /// going are held: left as they are until the first input or unlock.
    pub(crate) fn is_layout_held(&self) -> bool {
        self.session_lock.is_locked() && self.config.settings.lock.hold_outputs
    }

    /// Notes that `output` came while the layout is held: it stays off.
    pub(crate) fn hold_connected(&mut self, output: Output) {
        self.outputs.connect_held(output.clone(), &mut self.backend);
        self.locked_screens.is_layout_pending = true;
        self.locked_screens.arrived.push(output);
        self.follow_output_changes(&OutputChanges::default());
    }

    /// Notes that `output` went while the layout is held: no other lights.
    pub(crate) fn hold_disconnected(&mut self, output: &Output) {
        self.outputs.disconnect_held(output);
        self.locked_screens.is_layout_pending = true;
        self.locked_screens
            .arrived
            .retain(|arrived| arrived != output);
        self.follow_output_changes(&OutputChanges::default());
    }

    /// Notes that an output changed while the layout is held.
    pub(crate) fn hold_changed(&mut self) {
        self.locked_screens.is_layout_pending = true;
    }

    /// Sets the outputs up as usual, if one came or went while the layout was
    /// held.
    ///
    /// At least one comes on, and windows go back to outputs that came.
    fn set_up_held_outputs(&mut self) {
        if !std::mem::take(&mut self.locked_screens.is_layout_pending) {
            return;
        }
        tracing::info!("outputs set up again after being held while locked");
        let changes = self
            .outputs
            .configure(&self.config.outputs, &mut self.backend);
        self.follow_output_changes(&changes);
        for output in std::mem::take(&mut self.locked_screens.arrived) {
            self.bring_windows_back_to(&output);
        }
    }

    /// Follows an input while the session is locked, before it is handed on.
    ///
    /// Returns whether it is swallowed: it woke screens vaht put to sleep
    /// (with `swallow_waking_input`), or it lets go of one that did.
    pub(crate) fn follow_locked_input(&mut self, input: LockedInput) -> bool {
        if !self.session_lock.is_locked() {
            return false;
        }
        self.locked_screens.last_input = Instant::now();
        if let Some(press) = input.press
            && !input.is_pressed
            && let Some(index) = self
                .locked_screens
                .swallowed
                .iter()
                .position(|swallowed| *swallowed == press)
        {
            self.locked_screens.swallowed.swap_remove(index);
            return true;
        }
        self.set_up_held_outputs();
        if !std::mem::take(&mut self.locked_screens.is_asleep) {
            return false;
        }
        tracing::info!("locked screens woken by input");
        self.note_activity();
        if let Some(wait) = self.config.settings.lock.screens_off_after() {
            self.wait_to_sleep(wait);
        }
        match input.press {
            Some(press) if input.is_pressed && self.config.settings.lock.swallow_waking_input => {
                self.locked_screens.swallowed.push(press);
                true
            }
            Some(_) | None => false,
        }
    }

    /// Arms the timer for `after` from now, when the wait could end.
    fn wait_to_sleep(&mut self, after: Duration) {
        match Timer::once(&self.loop_handle, &self.ledger, after, Self::look_to_sleep) {
            Ok(timer) => self.locked_screens.timer = Some(timer),
            Err(error) => tracing::warn!(
                error = &error as &dyn std::error::Error,
                "locked screens cannot wait to sleep"
            ),
        }
    }

    /// Puts the screens to sleep if nobody has used the locked session for
    /// the whole wait; else waits the rest.
    fn look_to_sleep(&mut self) {
        self.locked_screens.timer = None;
        let Some(wait) = self.config.settings.lock.screens_off_after() else {
            return;
        };
        if !self.session_lock.is_locked() || self.locked_screens.is_asleep {
            return;
        }
        if let Some(left) =
            LockedScreens::wait_left(self.locked_screens.last_input, wait, Instant::now())
        {
            self.wait_to_sleep(left);
            return;
        }
        self.put_screens_to_sleep();
        self.locked_screens.is_asleep = true;
        tracing::info!("locked screens put to sleep");
    }

    /// Puts every output to sleep, as a program turning them off would;
    /// any input wakes them.
    pub(crate) fn put_screens_to_sleep(&mut self) {
        let outputs: Vec<Output> = self.outputs.iter().cloned().collect();
        for output in &outputs {
            self.set_output_power(output, false);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_wait_is_counted_from_the_last_input() {
        let start = Instant::now();
        let wait = Duration::from_secs(60);
        assert_eq!(
            LockedScreens::wait_left(start, wait, start + Duration::from_secs(20)),
            Some(Duration::from_secs(40))
        );
        assert_eq!(
            LockedScreens::wait_left(start, wait, start + Duration::from_secs(60)),
            None,
            "over exactly at the end"
        );
        assert_eq!(
            LockedScreens::wait_left(start, wait, start + Duration::from_secs(90)),
            None
        );
    }
}
