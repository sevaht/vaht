//! Presses, hovers and releases on a window frame's titlebar buttons.

use smithay::utils::{Logical, Point};

use super::{WindowId, WindowManager};

impl WindowManager {
    /// Returns whether a titlebar button of `window` is at `location`.
    pub(crate) fn has_titlebar_button_at(
        &self,
        window: WindowId,
        location: Point<f64, Logical>,
    ) -> bool {
        self.windows
            .get(window)
            .is_some_and(|target| target.has_titlebar_button_at(location, self.metrics))
    }

    /// Holds down the titlebar button of `window` at `location`, if there
    /// is one; returns whether there was.
    pub(crate) fn press_titlebar_button(
        &mut self,
        window: WindowId,
        location: Point<f64, Logical>,
    ) -> bool {
        let metrics = self.metrics;
        let is_pressed = self
            .window_mut(window)
            .is_some_and(|target| target.press_titlebar_button(location, metrics));
        if is_pressed {
            self.held_titlebar = Some(window);
        }
        is_pressed
    }

    /// Notes the pointer is on a window's titlebar at `at` (a window and the
    /// pointer's place), or on none; the button it is on shows it. Returns
    /// whether anything shown changed.
    pub(crate) fn hover_titlebar(&mut self, at: Option<(WindowId, Point<f64, Logical>)>) -> bool {
        let metrics = self.metrics;
        let mut changed = false;
        if let Some(previous) = self.hovered_titlebar
            && at.map(|(window, _)| window) != Some(previous)
        {
            changed |= self
                .window_mut(previous)
                .is_some_and(|target| target.hover_titlebar_button(None, metrics));
            self.hovered_titlebar = None;
        }
        if let Some((window, location)) = at
            && let Some(target) = self.window_mut(window)
        {
            changed |= target.hover_titlebar_button(Some(location), metrics);
            self.hovered_titlebar = Some(window);
        }
        changed
    }

    /// Lets go of a held titlebar button with the pointer at `location`,
    /// running its action if the pointer is still on it. Returns the window
    /// whose menu button was clicked, which is the compositor's to open.
    pub(crate) fn release_titlebar_button(
        &mut self,
        location: Point<f64, Logical>,
    ) -> Option<WindowId> {
        let window = self.held_titlebar.take()?;
        let metrics = self.metrics;
        let clicked = self
            .window_mut(window)
            .and_then(|target| target.release_titlebar_button(location, metrics));
        match clicked?.action() {
            Some(action) => {
                tracing::debug!(%action, %window, "titlebar button clicked");
                self.run(&action, Some(window));
                None
            }
            None => Some(window),
        }
    }
}
