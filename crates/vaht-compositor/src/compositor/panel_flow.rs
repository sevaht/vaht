//! The tooltip and the level indicator, and the brightness that the indicator
//! shows.

use smithay::utils::{Logical, Point, Rectangle};
use vaht_ipc::WorkspaceNumber;

use super::Compositor;
use crate::backlight::BrightnessChange;
use crate::config::{LookId, MenuSettings};
use crate::event_loop_handles::EventLoopHandles;
use crate::not_done::NotDone;
use crate::notifications::{Notification, NotificationKind};
use crate::outputs::Outputs;
use crate::typesetting::Typesetting;

impl Compositor {
    /// Changes the laptop screen's brightness by `change` and shows what it is now.
    ///
    /// It is shown on the screen that brightness is of (the laptop's own while
    /// it is on, else the primary output).
    ///
    /// # Errors
    ///
    /// Returns an error if this machine has no backlight.
    pub(crate) fn change_brightness(&mut self, change: BrightnessChange) -> Result<(), NotDone> {
        let percent = self
            .brightness
            .change(
                change,
                EventLoopHandles::new(&self.loop_handle, &self.ledger),
            )
            .ok_or(NotDone::NoBacklight)?;
        let bounds = self
            .outputs
            .internal_panel()
            .map_or_else(|| self.outputs.primary_geometry(), Outputs::geometry);
        self.notify(Notification {
            kind: NotificationKind::Brightness,
            summary: format!("Brightness {percent}%"),
            body: String::new(),
            level: Some(percent),
            shown_for: Some(
                self.config
                    .settings
                    .notifications
                    .brightness_seconds
                    .duration(),
            ),
            bounds,
        });
        Ok(())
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

    /// Shows the tooltip for what the pointer has rested on.
    pub(crate) fn show_tooltip(&mut self) {
        let pointer = self.pointer_location();
        let bounds = self.outputs.geometry_at(pointer);
        let style = self.config.looks.style(self.look_at(pointer));
        self.typesetter.set_scale(self.outputs.scale_over(bounds));
        let pointer = pointer.to_i32_round();
        self.tooltip.show(
            pointer,
            bounds,
            Typesetting::new(style, &mut self.typesetter),
        );
        tracing::debug!("tooltip shown");
        self.schedule_render();
    }

    /// Notes what has a tooltip under the pointer at `location`.
    ///
    /// That is the taskbar's entries and tray items, while no menu is open.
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
