//! Pinging programs, marking the ones that do not answer, and offering to kill them.

use std::time::{Duration, Instant};

use smithay::utils::SERIAL_COUNTER;

use crate::Compositor;
use crate::event_source::{RepeatingTimer, Timer};
use crate::menu::{MenuChoice, MenuItem, MenuModel};
use crate::window_manager::{Ending, Responsiveness, WindowId};

/// How often the focused window's program is pinged.
///
/// It is the longest a frozen window in use goes unmarked, besides the wait
/// for its answer.
const FOCUSED_PING_INTERVAL: Duration = Duration::from_secs(5);

impl Compositor {
    /// Pings `window`'s program, if it can be pinged.
    pub(crate) fn ping_program(&mut self, window: WindowId) {
        let is_waiting = self
            .toplevels
            .get(window)
            .is_some_and(|toplevel| toplevel.ping(SERIAL_COUNTER.next_serial()));
        if is_waiting {
            self.hang_watch.pinged(window, Instant::now());
            self.await_answers();
        }
    }

    /// Notes that `window`'s program answered a ping.
    pub(crate) fn program_answered(&mut self, window: WindowId) {
        if self.hang_watch.answered(window) {
            self.window_manager
                .set_responsiveness(window, Responsiveness::Answering);
            self.schedule_render();
        }
    }

    /// Arms the timer for the next ping that could run out of time.
    fn await_answers(&mut self) {
        // An armed timer is for an older ping, which runs out first.
        if self
            .hang_deadline
            .as_ref()
            .is_some_and(|timer| !timer.has_fired())
        {
            return;
        }
        let Some(delay) = self.hang_watch.next_expiry(Instant::now()) else {
            return;
        };
        match Timer::once(&self.loop_handle, &self.ledger, delay, Self::expire_pings) {
            Ok(timer) => self.hang_deadline = Some(timer),
            Err(error) => tracing::warn!(
                error = &error as &dyn std::error::Error,
                "cannot wait for a program's answer"
            ),
        }
    }

    /// Marks the windows whose pings ran out of time.
    fn expire_pings(&mut self) {
        for window in self.hang_watch.expire(Instant::now()) {
            tracing::info!(%window, "a window's program is not responding");
            self.window_manager
                .set_responsiveness(window, Responsiveness::Hung);
            self.schedule_render();
        }
        // The timer running this has fired: dropped here, it is replaced.
        self.hang_deadline = None;
        self.await_answers();
    }

    /// Keeps pinging the focused window's program, and only that one.
    pub(crate) fn follow_focus_pings(&mut self) {
        self.hang_watch
            .retain(|window| self.toplevels.get(window).is_some());
        let focused = self.window_manager.focused();
        if self.focus_pings.as_ref().map(|(window, _)| *window) == focused {
            return;
        }
        self.focus_pings = focused.and_then(|window| {
            RepeatingTimer::start(
                &self.loop_handle,
                &self.ledger,
                FOCUSED_PING_INTERVAL,
                FOCUSED_PING_INTERVAL,
                move |state: &mut Self| state.ping_program(window),
            )
            .map_err(|error| {
                tracing::warn!(
                    error = &error as &dyn std::error::Error,
                    "cannot keep pinging the focused window"
                );
            })
            .ok()
            .map(|timer| (window, timer))
        });
    }

    /// Asks a window to close, or, its program not answering, asks whether to kill it.
    pub(crate) fn end_window(&mut self, window: WindowId, ending: Ending) {
        let title = self
            .window_manager
            .window(window)
            .filter(|window| window.is_unresponsive())
            .map(|window| window.title().to_owned());
        if let (Ending::Close, Some(title)) = (ending, title) {
            self.ask_to_kill(window, &title);
            return;
        }
        if let Some(toplevel) = self.toplevels.get(window) {
            toplevel.end(ending, &self.display_handle);
        }
        if ending == Ending::Close {
            self.ping_program(window);
        }
    }

    /// Opens a menu asking whether to kill the program of `window`, titled `title`.
    fn ask_to_kill(&mut self, window: WindowId, title: &str) {
        if self.session_lock.is_locked() {
            return;
        }
        let choice = |label: &str, choice| MenuItem::Choice {
            label: label.to_owned(),
            choice,
            mark: None,
            icon: None,
        };
        self.open_menu_at_pointer(MenuModel {
            title: Some(format!("{title} is not responding. Kill it?")),
            items: vec![
                choice("Kill it", MenuChoice::Kill(window)),
                choice("Keep waiting", MenuChoice::Dismiss),
            ],
        });
    }
}
