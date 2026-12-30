//! Telling windows' programs to draw their next frames, some a little later
//! than they could be (see [`crate::draw_prompt`]).

use std::time::Duration;

use smithay::output::Output;

use super::Compositor;
use crate::draw_prompt::{LEAST_WAIT, MissedByWaiting};
use crate::event_loop_handles::EventLoopHandles;
use crate::event_source::Timer;
use crate::window_manager::WindowId;
use crate::{log_fields, presentation};

/// A window whose program may draw its next frame.
#[derive(Debug, Clone)]
pub(super) struct DuePrompt {
    /// The window.
    pub(super) window: WindowId,
    /// The output that paces it.
    pub(super) output: Output,
}

/// One whose program is told a little later.
#[derive(Debug)]
struct HeldPrompt {
    /// Whom to tell.
    prompt: DuePrompt,
    /// When, by the monotonic clock.
    at: Duration,
    /// The time to tell of, which programs move what is animated by.
    ///
    /// It is that of the frame shown, so it is as even as the refreshes
    /// whatever the wait.
    frame_time: Duration,
}

/// The windows whose programs are told to draw a little later.
#[derive(Debug, Default)]
pub(super) struct HeldPrompts {
    /// The windows.
    held: Vec<HeldPrompt>,
    /// Wakes vaht for the first.
    timer: Option<Timer<Compositor>>,
}

impl HeldPrompts {
    /// Takes those to tell at `now`, or so soon after that it is not worth
    /// waking again for them.
    fn take_due(&mut self, now: Duration) -> Vec<HeldPrompt> {
        self.held
            .extract_if(.., |held| held.at <= now + LEAST_WAIT)
            .collect()
    }

    /// Wakes vaht at `now` for the first, if there is any.
    ///
    /// Without a timer to wait by, all are due now.
    fn wake_for_first(
        &mut self,
        now: Duration,
        EventLoopHandles { handle, ledger }: EventLoopHandles<'_>,
    ) {
        self.timer = self.held.iter().map(|held| held.at).min().and_then(|at| {
            let delay = at.saturating_sub(now);
            Timer::once(handle, ledger, delay, Compositor::tell_held_prompts)
                .inspect_err(|error| {
                    tracing::warn!(
                        error = error as &dyn std::error::Error,
                        "could not wait to tell programs to draw"
                    );
                })
                .ok()
        });
    }
}

impl Compositor {
    /// Tells the programs of `due` that they may draw their next frame, each at
    /// once or as late as is safe for it.
    ///
    /// `frame_time` is that of the frame just drawn.
    pub(super) fn prompt_windows(&mut self, due: Vec<DuePrompt>, frame_time: Duration) {
        let mut is_any_held = false;
        for prompt in due {
            let now = presentation::now();
            let Some(at) = self.plan_prompt(&prompt, now) else {
                continue;
            };
            if at <= now {
                self.tell_to_draw(&prompt, frame_time);
            } else {
                is_any_held = true;
                tracing::trace!(
                    window = ?prompt.window,
                    wait = ?at.saturating_sub(now),
                    "a program is told to draw a little later"
                );
                self.held_prompts.held.push(HeldPrompt {
                    prompt,
                    at,
                    frame_time,
                });
            }
        }
        if is_any_held {
            self.wake_for_held_prompts();
        }
    }

    /// Returns when to tell the program of `prompt`, which it could be at
    /// `now`; none if it is about to be.
    fn plan_prompt(&mut self, prompt: &DuePrompt, now: Duration) -> Option<Duration> {
        let window = self.window_manager.window(prompt.window)?;
        // Under a fullscreen window vaht's own drawing waits.
        let refresh = (!window.placement().is_fullscreen())
            .then(|| presentation::last_refresh(&prompt.output))
            .flatten();
        let toplevel = self.toplevels.get_mut(prompt.window)?;
        if let Some(MissedByWaiting { cost, waited }) = toplevel.draw_prompt.judge() {
            tracing::info!(
                window = %prompt.window,
                app_id = window.app_id(),
                took_milliseconds = log_fields::milliseconds(cost),
                waited_milliseconds = log_fields::milliseconds(waited),
                "a program told to draw late, to show what is newest, missed a \
                 refresh; it is told at once until its frames prove quick again"
            );
        }
        toplevel.draw_prompt.plan(now, refresh)
    }

    /// Tells the program of `prompt` to draw now.
    fn tell_to_draw(&mut self, prompt: &DuePrompt, frame_time: Duration) {
        let Some(toplevel) = self.toplevels.get_mut(prompt.window) else {
            return;
        };
        tracing::trace!(window = ?prompt.window, "frame callbacks sent");
        toplevel.send_frame(&prompt.output, frame_time);
        toplevel.draw_prompt.told(presentation::now());
    }

    /// Tells the programs whose time has come to draw, and waits for the rest.
    ///
    /// Those whose windows were hidden meanwhile are not told, as hidden ones
    /// never are.
    fn tell_held_prompts(&mut self) {
        for held in self.held_prompts.take_due(presentation::now()) {
            let window = held.prompt.window;
            if self.window_manager.shown_window(window).is_some() {
                self.tell_to_draw(&held.prompt, held.frame_time);
            } else if let Some(toplevel) = self.toplevels.get_mut(window) {
                toplevel.draw_prompt.forget();
            }
        }
        self.wake_for_held_prompts();
    }

    /// Wakes vaht when the first of the programs still to be told is; tells
    /// them all now if it cannot be woken.
    fn wake_for_held_prompts(&mut self) {
        self.held_prompts.wake_for_first(
            presentation::now(),
            EventLoopHandles::new(&self.loop_handle, &self.ledger),
        );
        if self.held_prompts.timer.is_none() {
            for held in std::mem::take(&mut self.held_prompts.held) {
                self.tell_to_draw(&held.prompt, held.frame_time);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use smithay::output::{PhysicalProperties, Subpixel};

    use super::*;

    /// Returns a program of window `number` to be told at `at`.
    fn held(number: u64, at: Duration) -> HeldPrompt {
        let properties = PhysicalProperties {
            size: (0, 0).into(),
            subpixel: Subpixel::Unknown,
            make: "test".to_owned(),
            model: "test".to_owned(),
            serial_number: String::new(),
        };
        HeldPrompt {
            prompt: DuePrompt {
                window: WindowId::new(number),
                output: Output::new("test".to_owned(), properties),
            },
            at,
            frame_time: Duration::ZERO,
        }
    }

    #[test]
    fn those_due_about_now_are_told_together_and_the_rest_wait() {
        let now = Duration::from_secs(1);
        let mut prompts = HeldPrompts::default();
        prompts.held.push(held(1, now + LEAST_WAIT * 2));
        prompts.held.push(held(2, now));
        prompts.held.push(held(3, now + LEAST_WAIT));
        let told: Vec<_> = prompts
            .take_due(now)
            .iter()
            .map(|held| held.prompt.window)
            .collect();
        assert_eq!(told, [2, 3].map(WindowId::new));
        assert_eq!(prompts.held.len(), 1);
    }
}
