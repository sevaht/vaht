//! Moving the pointer and pressing its buttons for a script.
//!
//! What a script does goes the way a mouse's motion and buttons do, so
//! bindings, focus and drags treat it alike. A move over a time is a
//! [`Glide`], one at a time; the script is answered once it has ended, so the
//! next thing it does comes after. The buttons a script holds are known, and
//! let go of when the session locks.

use std::time::{Duration, Instant};

use smithay::backend::input::{Axis, AxisSource, ButtonState, InputTime};
use smithay::input::pointer::AxisFrame;
use smithay::utils::{Logical, Point, Rectangle};
use vaht_ipc::{Distance, ErrorCode, PointerButton, PointerFrame, PointerPlace, Reply};

use super::running::NoTarget;
use super::{Answer, IpcClient, IpcServer};
use crate::Compositor;
use crate::button_codes;
use crate::event_loop_handles::EventLoopHandles;
use crate::event_source::Timer;
use crate::input::{SCROLL_UNITS_PER_V120, V120_PER_NOTCH};
use crate::outputs::Outputs;
use crate::pointer_glide::PointerPath;
use crate::presentation;

/// What scripts have the pointer doing.
#[derive(Debug, Default)]
pub(crate) struct PointerScript {
    /// The move under way.
    glide: Option<Glide>,
    /// The buttons held.
    held: Vec<PointerButton>,
}

/// A move of the pointer that a client waits for.
#[derive(Debug)]
struct Glide {
    /// Where it goes.
    path: PointerPath,
    /// When it began.
    started: Instant,
    /// The button held for as long as it lasts.
    holding: Option<PointerButton>,
    /// The IPC connection to answer.
    connection: u64,
    /// The wait for the next step.
    _next_step: Timer<Compositor>,
}

/// A move as a client asks for it.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct PointerMove {
    /// Where to.
    pub(super) to: PointerPlace,
    /// In what time.
    pub(super) over: Duration,
    /// With which button held.
    pub(super) holding: Option<PointerButton>,
}

/// Why the pointer does not do what a script asks.
#[derive(Debug, thiserror::Error)]
enum PointerError {
    /// The session is locked.
    #[error("the session is locked")]
    Locked,
    /// Another move is under way.
    #[error("the pointer is being moved already")]
    Moving,
    /// The next step cannot be waited for.
    #[error("the pointer's move could not go on")]
    Stuck,
    /// The button is pressed already.
    #[error("a script holds that button already")]
    Pressed,
    /// The button is not pressed.
    #[error("no script holds that button")]
    NotPressed,
    /// The output is not there.
    #[error("there is no output {0}")]
    NoOutput(String),
    /// The window is not there.
    #[error("{0}")]
    NoWindow(NoTarget),
}

impl From<PointerError> for Reply {
    fn from(error: PointerError) -> Self {
        let message = error.to_string();
        match error {
            PointerError::NoWindow(reason) => reason.into(),
            PointerError::Locked
            | PointerError::Moving
            | PointerError::Stuck
            | PointerError::Pressed
            | PointerError::NotPressed
            | PointerError::NoOutput(_) => Self::Error {
                code: ErrorCode::Failed,
                message,
            },
        }
    }
}

/// Returns the Linux input code of `button`.
const fn code_of(button: PointerButton) -> u32 {
    match button {
        PointerButton::Left => button_codes::LEFT,
        PointerButton::Middle => button_codes::MIDDLE,
        PointerButton::Right => button_codes::RIGHT,
        PointerButton::Back => button_codes::SIDE,
        PointerButton::Forward => button_codes::EXTRA,
    }
}

impl Compositor {
    /// Returns why `client` may not use the pointer now, if it may not.
    fn refuse_pointer_for(&self, client: IpcClient) -> Option<Reply> {
        self.refuse_commands_from(client.peer).or_else(|| {
            self.session_lock
                .is_locked()
                .then(|| PointerError::Locked.into())
        })
    }

    /// Moves the pointer as `asked` for `client`, and answers once it is there.
    pub(super) fn move_pointer_for(&mut self, client: IpcClient, asked: &PointerMove) -> Answer {
        if let Some(refused) = self.refuse_pointer_for(client) {
            return Answer::Now(refused);
        }
        if self.pointer_script.glide.is_some() {
            return Answer::Now(PointerError::Moving.into());
        }
        let to = match self.pointer_destination(&asked.to) {
            Ok(to) => to,
            Err(error) => return Answer::Now(error.into()),
        };
        if let Some(button) = asked.holding
            && let Err(error) = self.press_for_script(button)
        {
            return Answer::Now(error.into());
        }
        let path = PointerPath {
            from: self.pointer_location(),
            to: self.outputs.nearest_point(to),
            over: asked.over,
        };
        tracing::debug!(?path, holding = ?asked.holding, "a script moves the pointer");
        match self.step_pointer(path, Instant::now(), asked.holding, client.number) {
            Some(reply) => Answer::Now(reply),
            None => Answer::Later,
        }
    }

    /// Puts the pointer where it is on `path`, begun at `started`, and has the
    /// next step follow.
    ///
    /// Returns the answer to `connection` if there is no next step.
    fn step_pointer(
        &mut self,
        path: PointerPath,
        started: Instant,
        holding: Option<PointerButton>,
        connection: u64,
    ) -> Option<Reply> {
        let elapsed = started.elapsed();
        self.note_activity();
        self.settle();
        // The straight way may pass beside outputs that are not in a row.
        let position = self.outputs.nearest_point(path.position_at(elapsed));
        self.move_pointer_to(position, InputTime::now());
        let reply = if path.is_over(elapsed) {
            Reply::Done {}
        } else {
            let interval =
                presentation::frame_interval(self.outputs.primary()) / Self::STEPS_IN_A_FRAME;
            let handles = EventLoopHandles::new(&self.loop_handle, &self.ledger);
            match Timer::once(
                handles.handle,
                handles.ledger,
                interval,
                Self::continue_glide,
            ) {
                Ok(next_step) => {
                    self.pointer_script.glide = Some(Glide {
                        path,
                        started,
                        holding,
                        connection,
                        _next_step: next_step,
                    });
                    return None;
                }
                Err(error) => {
                    tracing::warn!(
                        error = &error as &dyn std::error::Error,
                        "the pointer's move cannot go on"
                    );
                    PointerError::Stuck.into()
                }
            }
        };
        if let Some(button) = holding {
            self.release_for_script(button);
        }
        Some(reply)
    }

    /// Takes the next step of the move under way.
    ///
    /// It ends where it is if nobody waits for it any more, or the session
    /// locked.
    fn continue_glide(&mut self) {
        let Some(glide) = self.pointer_script.glide.take() else {
            return;
        };
        let is_asking = self
            .ipc
            .as_ref()
            .is_some_and(|server| server.is_connected(glide.connection));
        let reply = if self.session_lock.is_locked() {
            Some(PointerError::Locked.into())
        } else if is_asking {
            self.step_pointer(glide.path, glide.started, glide.holding, glide.connection)
        } else {
            tracing::debug!("the script moving the pointer is gone");
            if let Some(button) = glide.holding {
                self.release_for_script(button);
            }
            None
        };
        if let Some(reply) = reply {
            IpcServer::answer_later(self, glide.connection, &reply);
        }
    }

    /// Presses `button` for `client`, until it is released.
    pub(super) fn press_pointer_for(&mut self, client: IpcClient, button: PointerButton) -> Reply {
        if let Some(refused) = self.refuse_pointer_for(client) {
            return refused;
        }
        match self.press_for_script(button) {
            Ok(()) => Reply::Done {},
            Err(error) => error.into(),
        }
    }

    /// Releases `button`, which a script holds, for `client`.
    pub(super) fn release_pointer_for(
        &mut self,
        client: IpcClient,
        button: PointerButton,
    ) -> Reply {
        if let Some(refused) = self.refuse_pointer_for(client) {
            return refused;
        }
        if self.release_for_script(button) {
            Reply::Done {}
        } else {
            PointerError::NotPressed.into()
        }
    }

    /// Turns the wheel `notches` for `client`, down if positive.
    pub(super) fn scroll_pointer_for(&mut self, client: IpcClient, notches: i32) -> Reply {
        if let Some(refused) = self.refuse_pointer_for(client) {
            return refused;
        }
        self.note_activity();
        self.settle();
        // One at a time, as a wheel turns.
        let step = notches.signum() * V120_PER_NOTCH;
        for _ in 0..notches.unsigned_abs().min(Self::MOST_NOTCHES) {
            let frame = AxisFrame::new(InputTime::now())
                .source(AxisSource::Wheel)
                .value(Axis::Vertical, f64::from(step) * SCROLL_UNITS_PER_V120)
                .v120(Axis::Vertical, step);
            self.scroll_pointer(Some(f64::from(step)), notches.signum(), frame);
        }
        Reply::Done {}
    }

    /// Lets go of every button scripts hold: the session locked.
    pub(crate) fn release_scripted_buttons(&mut self) {
        for button in self.pointer_script.held.clone() {
            self.release_for_script(button);
        }
    }

    /// How many steps a move takes while one frame shows.
    ///
    /// With one, a step that comes just after a frame was drawn is not in it,
    /// and what the pointer drags stands still for that frame.
    const STEPS_IN_A_FRAME: u32 = 2;

    /// The most notches the wheel turns at once: a mistyped number is not
    /// carried out for minutes.
    const MOST_NOTCHES: u32 = 1000;

    /// Presses `button`.
    ///
    /// # Errors
    ///
    /// Returns an error if a script holds it already.
    fn press_for_script(&mut self, button: PointerButton) -> Result<(), PointerError> {
        if self.pointer_script.held.contains(&button) {
            return Err(PointerError::Pressed);
        }
        self.note_activity();
        self.settle();
        self.pointer_script.held.push(button);
        self.pointer_button(code_of(button), ButtonState::Pressed, InputTime::now());
        Ok(())
    }

    /// Releases `button`, and returns whether a script held it.
    fn release_for_script(&mut self, button: PointerButton) -> bool {
        let Some(index) = self
            .pointer_script
            .held
            .iter()
            .position(|held| *held == button)
        else {
            return false;
        };
        self.pointer_script.held.swap_remove(index);
        self.settle();
        self.pointer_button(code_of(button), ButtonState::Released, InputTime::now());
        true
    }

    /// Returns where `place` is in the layout.
    ///
    /// # Errors
    ///
    /// Returns an error if what it is within is not there.
    fn pointer_destination(
        &self,
        place: &PointerPlace,
    ) -> Result<Point<f64, Logical>, PointerError> {
        let frame = self.pointer_frame(&place.within)?;
        // The layout's own pixels are counted from its origin, which outputs
        // may be left of or above.
        let from = |distance, start| match (&place.within, distance) {
            (PointerFrame::Layout, Distance::Pixels(_)) => 0.0,
            _ => f64::from(start),
        };
        Ok(Point::from((
            from(place.x, frame.loc.x) + place.x.within(frame.size.w),
            from(place.y, frame.loc.y) + place.y.within(frame.size.h),
        )))
    }

    /// Returns where what `within` means is in the layout.
    ///
    /// # Errors
    ///
    /// Returns an error if there is no such thing in sight.
    fn pointer_frame(
        &self,
        within: &PointerFrame,
    ) -> Result<Rectangle<i32, Logical>, PointerError> {
        match within {
            PointerFrame::Layout => Ok(self.outputs.bounds()),
            PointerFrame::Output(name) => self
                .outputs
                .named(name)
                .map(Outputs::geometry)
                .ok_or_else(|| PointerError::NoOutput(name.clone())),
            PointerFrame::Pointer => Ok(Rectangle::new(
                self.pointer_location().to_i32_round(),
                (0, 0).into(),
            )),
            PointerFrame::Window(target) => self
                .area_of_target(target.clone())
                .map_err(PointerError::NoWindow),
        }
    }
}
