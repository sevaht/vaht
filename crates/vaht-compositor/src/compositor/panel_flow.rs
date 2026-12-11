//! The tooltip and the level indicator, and the brightness that the indicator
//! shows.

use smithay::utils::{Logical, Point, Rectangle};
use vaht_ipc::WorkspaceNumber;

use super::Compositor;
use crate::backlight::BrightnessChange;
use crate::config::{LookId, MenuSettings};
use crate::event_loop_handles::EventLoopHandles;
use crate::outputs::Outputs;

impl Compositor {
    /// Changes the laptop screen's brightness by `change` and shows what it is now.
    ///
    /// It is shown on the screen that brightness is of (the laptop's own while
    /// it is on, else the primary output).
    pub(crate) fn change_brightness(&mut self, change: BrightnessChange) {
        let Some(percent) = self.brightness.change(
            change,
            EventLoopHandles::new(&self.loop_handle, &self.ledger),
        ) else {
            tracing::info!("brightness not changed: this machine has no backlight");
            return;
        };
        let bounds = self
            .outputs
            .internal_panel()
            .map_or_else(|| self.outputs.primary_geometry(), Outputs::geometry);
        self.announce_level_on(format!("Brightness {percent}%"), bounds);
    }

    /// Returns which look the output at `point` has, the primary output's
    /// if none is there.
    pub(crate) fn look_at(&self, point: Point<f64, Logical>) -> LookId {
        let output = self
            .outputs
            .at(point)
            .unwrap_or_else(|| self.outputs.primary());
        self.config.looks.id_on(&output.name())
    }

    /// Returns which icons menus show on the output at `point`, on the
    /// workspace shown.
    pub(crate) fn menus_at(&self, point: Point<f64, Logical>) -> MenuSettings {
        let output = self
            .outputs
            .at(point)
            .unwrap_or_else(|| self.outputs.primary());
        let shown = WorkspaceNumber::new(self.window_manager.current_workspace().number());
        self.config.settings.menus_on(&output.name(), Some(shown))
    }

    /// Returns where the output the pointer is on is, where the level
    /// indicator shows by default.
    pub(crate) fn pointer_output_bounds(&self) -> Rectangle<i32, Logical> {
        self.outputs.geometry_at(self.pointer_location())
    }

    /// Shows `text` in the level indicator low on the output covering
    /// `bounds`, for a moment.
    pub(crate) fn announce_level_on(&mut self, text: String, bounds: Rectangle<i32, Logical>) {
        let look = self.look_at(bounds.loc.to_f64());
        self.level_indicator.announce(
            text,
            bounds,
            (self.config.looks.style(look), &mut self.typesetter),
            EventLoopHandles::new(&self.loop_handle, &self.ledger),
        );
        self.schedule_render();
    }

    /// Hides the level indicator.
    pub(crate) fn hide_level_indicator(&mut self) {
        if self.level_indicator.hide() {
            self.schedule_render();
        }
    }

    /// Shows the tooltip for what the pointer has rested on.
    pub(crate) fn show_tooltip(&mut self) {
        let pointer = self.pointer_location();
        let bounds = self.outputs.geometry_at(pointer);
        let style = self.config.looks.style(self.look_at(pointer));
        let pointer = pointer.to_i32_round();
        self.tooltip
            .show(pointer, bounds, (style, &mut self.typesetter));
        tracing::debug!("tooltip shown");
        self.schedule_render();
    }

    /// Notes what has a tooltip under the pointer at `location`: the
    /// taskbar's entries and tray items, while no menu is open.
    pub(crate) fn follow_tooltip(&mut self, location: Point<f64, Logical>) {
        let text = self
            .taskbars
            .at(location)
            .filter(|_| !self.menus.is_open())
            .and_then(|taskbar| {
                let style = self.config.looks.on(taskbar.output());
                taskbar.tooltip_at(location, style, &mut self.typesetter)
            });
        let delay = self.config.settings.taskbar.tooltip_delay();
        if self.tooltip.follow(
            text,
            delay,
            EventLoopHandles::new(&self.loop_handle, &self.ledger),
        ) {
            self.schedule_render();
        }
    }
}
