//! Following the desktop's settings: the icon theme, the cursor, and what X
//! programs are told.

use super::Compositor;
use crate::desktop_settings::DesktopSettings;

impl Compositor {
    /// Follows the desktop's settings, as they are `now`.
    ///
    /// Icons are looked up again in a new icon theme; a new cursor theme
    /// shows at once, on X programs' empty spaces too, and programs started
    /// from now on are told it; X programs are told every change.
    pub(crate) fn follow_desktop_settings(&mut self, now: DesktopSettings) {
        if now == self.desktop {
            return;
        }
        let before = std::mem::replace(&mut self.desktop, now);
        if self.desktop.icon_theme != before.icon_theme {
            tracing::info!(theme = ?self.desktop.icon_theme, "icon theme changed");
            self.icons.set_theme(self.desktop.icon_theme.clone());
            self.forget_desktop_entries();
        }
        if self.cursor.follow_theme(&self.desktop) {
            self.tell_programs_the_cursor();
            self.tell_x_cursor();
            self.schedule_render();
        }
        self.publish_x_settings();
        tracing::debug!(settings = ?self.desktop, "the desktop's settings are followed");
    }

    /// Tells programs started from now on the cursor theme the desktop's
    /// settings name (`XCURSOR_THEME`, `XCURSOR_SIZE`), for those that draw
    /// their own pointer; without one, they keep the environment's.
    pub(crate) fn tell_programs_the_cursor(&mut self) {
        if self.desktop.cursor_theme.is_some() {
            self.launcher.set_environment(
                "XCURSOR_THEME".to_owned(),
                self.cursor.theme_name().to_owned(),
            );
        }
        if self.desktop.cursor_size.is_some() {
            self.launcher.set_environment(
                "XCURSOR_SIZE".to_owned(),
                self.cursor.theme_size().to_string(),
            );
        }
    }
}
