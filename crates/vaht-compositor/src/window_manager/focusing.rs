//! Moving focus and the stacking order: activating, raising, cycling and marks.

use super::{
    CycleDirection, Direction, Exemption, FocusPlace, Window, WindowId, WindowManager, direction,
};
use crate::config::{CycleOrder, WindowCycle};
use crate::not_done::NotDone;

impl WindowManager {
    /// Gives keyboard focus to `window`, or with `None` to nothing. A
    /// window out of sight cannot have it, so focus stays where it is.
    pub(crate) fn focus(&mut self, window: Option<WindowId>) {
        // A modal dialog keeps the focus from the window it belongs to.
        let window = window.map(|id| self.focus_for(id));
        if window.is_some_and(|id| !self.is_in_sight(id)) {
            return;
        }
        let current = self.workspaces.current();
        let previous = self.focused();
        if previous != window {
            if let Some(unfocused) = previous.and_then(|id| self.window_mut(id)) {
                unfocused.set_focused(false);
            }
            if let Some(focused) = window.and_then(|id| self.window_mut(id)) {
                focused.set_focused(true);
                focused.attend();
                // The application, not the title: titles name documents,
                // pages and people, and the log keeps them on disk.
                tracing::debug!(window = %focused.id(), app_id = focused.app_id(), "focused");
            }
        }
        // A window taken up again: the desktop is no longer what is wanted.
        if window.is_some() {
            self.desktops.forget(current);
        }
        self.focus.set(window);
    }

    /// Returns whether `window` shows on the current workspace.
    fn is_in_sight(&self, window: WindowId) -> bool {
        self.windows
            .get(window)
            .is_some_and(|window| window.is_shown_on(self.workspaces.current()))
    }

    /// Gives keyboard focus to `window`, as [`WindowManager::focus`] does.
    ///
    /// # Errors
    ///
    /// Returns an error if it is out of sight, where it cannot have it.
    pub(super) fn focus_in_sight(&mut self, window: WindowId) -> Result<(), NotDone> {
        if !self.is_in_sight(self.focus_for(window)) {
            return Err(NotDone::OutOfSight);
        }
        self.focus(Some(window));
        Ok(())
    }

    /// Brings `window` into view and gives it focus.
    ///
    /// It restores it, with its dialogs, if it is minimized, shows its
    /// workspace, and raises it.
    pub(crate) fn activate(&mut self, window: WindowId) {
        for member in self.family_bottom_up(window) {
            if let Some(member) = self.window_mut(member) {
                member.set_minimized(false);
            }
        }
        let Some(target) = self.windows.get(window) else {
            return;
        };
        let (workspace, is_sticky) = (target.workspace(), target.state().is_sticky);
        if !is_sticky {
            self.show(workspace);
        }
        self.raise(window);
        self.focus(Some(window));
    }

    /// Minimizes `window` if it has focus and is shown, as clicking the focused
    /// window's taskbar entry does.
    ///
    /// Otherwise brings it into view and gives it focus.
    pub(crate) fn activate_or_minimize(&mut self, window: WindowId) {
        let current = self.workspaces.current();
        let is_in_front = self.focused() == Some(window)
            && self
                .windows
                .get(window)
                .is_some_and(|target| target.is_shown_on(current));
        if is_in_front {
            self.minimize(Some(window));
        } else {
            self.activate(window);
        }
    }

    /// Returns which of `windows` last had focus; none if none ever did.
    pub(crate) fn last_focused_among(&self, windows: &[WindowId]) -> Option<WindowId> {
        self.focus.last_among(windows)
    }

    /// Returns where `window` stands in the order windows had focus in.
    pub(crate) fn focus_place_of(&self, window: WindowId) -> FocusPlace {
        self.focus.place_of(window)
    }

    /// Puts `window` where `place` was in the order windows had focus in.
    pub(crate) fn give_focus_place(&mut self, window: WindowId, place: FocusPlace) {
        self.focus.give_place(window, place);
    }

    /// Returns the window directly above `window`, if one is.
    pub(crate) fn window_above(&self, window: WindowId) -> Option<WindowId> {
        self.windows.above(window)
    }

    /// Moves `window` to directly below `other`, if both are in the same
    /// layer.
    pub(crate) fn place_below(&mut self, window: WindowId, other: WindowId) {
        self.is_redraw_needed |= self.windows.place_below(window, other);
    }

    /// Moves `window` above all others, its dialogs above it.
    pub(crate) fn raise(&mut self, window: WindowId) {
        for member in self.family_bottom_up(window) {
            self.is_redraw_needed |= self.windows.raise(member);
        }
    }

    /// Moves `window` below all others, its dialogs still above it.
    pub(crate) fn lower(&mut self, window: WindowId) {
        for member in self.family_bottom_up(window).into_iter().rev() {
            self.is_redraw_needed |= self.windows.lower(member);
        }
    }

    /// Focuses and raises the next window in `direction` among those the
    /// cycle's matcher matches, in its order. Minimized windows count only
    /// if the matcher asks for them.
    pub(crate) fn cycle_focus(&mut self, cycle: &WindowCycle, direction: CycleDirection) {
        let current = self.workspaces.current();
        let windows = &cycle.windows;
        let mut candidates = self
            .windows
            .top_down()
            .filter(|window| {
                (windows.admits_minimized() || !window.state().is_minimized)
                    && !window.is_exempt(Exemption::Cycling)
                    && windows.matches(window, current)
            })
            .map(Window::id)
            .collect::<Vec<_>>();
        let next = match cycle.order {
            CycleOrder::Focus => {
                let ordered = self.focus.by_recency(candidates);
                self.focus.step(ordered, direction)
            }
            CycleOrder::Opening => {
                candidates.sort();
                Self::step_from(&candidates, self.focused(), direction)
            }
        };
        if let Some(next) = next {
            self.activate(next);
        }
    }

    /// Returns the window a step in `direction` from `from` goes to among
    /// `windows`, wrapping around.
    ///
    /// It is the first or last when `from` is not among them.
    pub(crate) fn step_from(
        windows: &[WindowId],
        from: Option<WindowId>,
        direction: CycleDirection,
    ) -> Option<WindowId> {
        let count = windows.len();
        let position = from.and_then(|from| windows.iter().position(|id| *id == from));
        let index = match (position, direction) {
            (_, _) if count == 0 => return None,
            (Some(position), CycleDirection::Forward) => (position + 1) % count,
            (Some(position), CycleDirection::Backward) => (position + count - 1) % count,
            (None, CycleDirection::Forward) => 0,
            (None, CycleDirection::Backward) => count - 1,
        };
        windows.get(index).copied()
    }

    /// Takes focus from `window`, a new window whose rule refuses it.
    ///
    /// It gives it back to the most recently focused other window shown.
    pub(crate) fn give_focus_back(&mut self, window: WindowId) {
        if self.focused() != Some(window) {
            return;
        }
        self.focus.forget(window);
        let current = self.workspaces.current();
        let others = self
            .windows
            .shown_top_down(current)
            .map(Window::id)
            .filter(|id| *id != window)
            .collect::<Vec<_>>();
        let most_recent = self.focus.by_recency(others).first().copied();
        self.focus(most_recent);
    }

    /// Gives focus to the window that had it most recently among those shown,
    /// if the focused one is not shown.
    ///
    /// It was minimized, closed, or left on another workspace.
    pub(crate) fn focus_most_recent(&mut self) {
        let current = self.workspaces.current();
        let is_shown = |id| {
            self.windows
                .get(id)
                .is_some_and(|window| window.is_shown_on(current))
        };
        if self.focused().is_some_and(is_shown) {
            return;
        }
        let shown = self
            .windows
            .shown_top_down(current)
            .map(Window::id)
            .collect::<Vec<_>>();
        let most_recent = self.focus.by_recency(shown).first().copied();
        self.focus(most_recent);
    }

    /// Ends what lasts while modifiers are held, now that none is: window
    /// cycling, and undoing a snap step's minimize.
    pub(crate) fn modifiers_released(&mut self) {
        self.focus.finish_cycle();
        self.snap_minimized = None;
    }

    /// Ends window cycling, as a click does.
    pub(crate) fn finish_cycle(&mut self) {
        self.focus.finish_cycle();
    }

    /// Focuses and raises the nearest window shown in `direction` from the
    /// focused one.
    pub(crate) fn focus_direction(&mut self, direction: Direction) {
        let Some(from) = self.focused().and_then(|focused| self.window(focused)) else {
            return;
        };
        let (from_id, from_area) = (from.id(), from.content_area());
        let shown = self
            .shown_top_down()
            .filter(|window| window.id() != from_id)
            .map(|window| (window.id(), window.content_area()));
        if let Some(window) = direction::nearest_in(from_area, direction, shown) {
            self.focus(Some(window));
            self.raise(window);
        }
    }

    /// Marks `window` with `key`, which then marks it alone.
    pub(crate) fn mark(&mut self, window: Option<WindowId>, key: &str) {
        if let Some(window) = window {
            self.marks
                .retain(|(known, marked)| *marked != window && known != key);
            self.marks.push((key.to_owned(), window));
        }
    }

    /// Brings forward the window `key` marks.
    ///
    /// # Errors
    ///
    /// Returns an error if it marks none.
    pub(crate) fn go_to_marked(&mut self, key: &str) -> Result<(), NotDone> {
        let marked = self
            .marks
            .iter()
            .find(|(known, _)| known == key)
            .map(|(_, window)| *window)
            .ok_or_else(|| NotDone::NotMarked(key.to_owned()))?;
        self.activate(marked);
        Ok(())
    }
}
