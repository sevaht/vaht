//! Pointer constraints: locks and confinements a client asks for, and the
//! motion that honors them.

use smithay::backend::input::InputTime;
use smithay::input::pointer::RelativeMotionEvent;
use smithay::reexports::wayland_server::protocol::wl_surface::WlSurface;
use smithay::utils::{Logical, Point};
use smithay::wayland::pointer_constraints::{PointerConstraint, with_pointer_constraint};

use super::Compositor;
use crate::focus_target::FocusTarget;
use crate::pointer_lock;
use crate::pointer_lock::PointerHold;

impl Compositor {
    /// Tells the surface under the pointer how the mouse moved, before any
    /// constraint or edge holds the pointer.
    ///
    /// A game aiming reads it.
    pub(crate) fn send_relative_motion(&mut self, event: &RelativeMotionEvent) {
        let from = self.pointer_location();
        let under = self
            .scene()
            .target_at(from)
            .and_then(|target| target.client_surface());
        let pointer = self
            .seat
            .get_pointer()
            .expect("the seat gets a pointer at startup");
        pointer.relative_motion(self, under, event);
    }

    /// Returns where the pointer at `from` goes when the mouse moves it by
    /// `delta`.
    ///
    /// It goes there unless a constraint holds it (`pointer_lock`).
    pub(crate) fn constrained_motion(
        &self,
        from: Point<f64, Logical>,
        delta: Point<f64, Logical>,
    ) -> Point<f64, Logical> {
        let Some((surface, origin)) = self
            .scene()
            .target_at(from)
            .and_then(|target| target.client_surface())
        else {
            return from + delta;
        };
        let pointer = self
            .seat
            .get_pointer()
            .expect("the seat gets a pointer at startup");
        let active = with_pointer_constraint(&surface, &pointer, |constraint| {
            let constraint = constraint.filter(|constraint| constraint.is_active())?;
            let hold = match &*constraint {
                PointerConstraint::Locked(_) => PointerHold::Locked,
                PointerConstraint::Confined(_) => PointerHold::Confined,
            };
            Some((hold, constraint.region().cloned()))
        });
        let Some((hold, region)) = active else {
            return from + delta;
        };
        let scene = self.scene();
        pointer_lock::constrain(hold, from, delta, |point| {
            let on_surface = (point - origin).to_i32_round();
            region
                .as_ref()
                .is_none_or(|region| region.contains(on_surface))
                && scene
                    .target_at(point)
                    .and_then(|target| target.client_surface())
                    .is_some_and(|(under, _)| under == surface)
        })
    }

    /// Lets the constraint of the surface under the pointer at `location`
    /// hold the pointer, if its surface has the keyboard.
    pub(crate) fn activate_pointer_constraint_under(&mut self, location: Point<f64, Logical>) {
        if let Some((surface, _)) = self
            .scene()
            .target_at(location)
            .and_then(|target| target.client_surface())
        {
            self.activate_pointer_constraint(&surface);
        }
    }

    /// Lets `surface`'s pointer constraint hold the pointer, if `surface` is
    /// under the pointer and has the keyboard.
    ///
    /// A game in the background never takes the pointer.
    pub(crate) fn activate_pointer_constraint(&mut self, surface: &WlSurface) {
        let has_keyboard = self
            .keyboard_focus
            .as_ref()
            .and_then(FocusTarget::surface)
            .is_some_and(|focused| focused == *surface);
        let pointer = self
            .seat
            .get_pointer()
            .expect("the seat gets a pointer at startup");
        let is_under = pointer
            .current_focus()
            .is_some_and(|under| under == *surface);
        if has_keyboard && is_under {
            with_pointer_constraint(surface, &pointer, |constraint| {
                if let Some(constraint) = constraint.filter(|constraint| !constraint.is_active()) {
                    constraint.activate();
                    tracing::debug!("pointer constraint active");
                }
            });
        }
    }

    /// Lets go of `surface`'s pointer constraint: it lost the keyboard.
    pub(crate) fn deactivate_pointer_constraint(&mut self, surface: &WlSurface) {
        let pointer = self
            .seat
            .get_pointer()
            .expect("the seat gets a pointer at startup");
        with_pointer_constraint(surface, &pointer, |constraint| {
            if let Some(constraint) = constraint.filter(|constraint| constraint.is_active()) {
                constraint.deactivate();
                tracing::debug!("pointer constraint released");
            }
        });
        self.end_pointer_lock(surface);
    }

    /// Puts the pointer where the game whose lock on `surface` ended last
    /// said it is, if it said.
    pub(crate) fn end_pointer_lock(&mut self, surface: &WlSurface) {
        let Some((hinted, location)) = self.pointer_lock_hint.take() else {
            return;
        };
        if hinted != *surface {
            self.pointer_lock_hint = Some((hinted, location));
            return;
        }
        let origin = self
            .scene()
            .target_at(self.pointer_location())
            .and_then(|target| target.client_surface())
            .filter(|(under, _)| under == surface)
            .map(|(_, origin)| origin);
        if let Some(origin) = origin {
            self.move_pointer_to(origin + location, InputTime::now());
        }
    }
}
