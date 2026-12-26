//! Following the desktop's settings: the icon theme, the cursor, and what X
//! and GTK 3 programs are told.

use super::Compositor;
use crate::desktop_settings::{ColorScheme, DesktopSettings};
use crate::gtk_3_settings::Gtk3Settings;

impl Compositor {
    /// Follows the desktop's settings, as they are `now`.
    ///
    /// Icons are looked up again in a new icon theme; a new cursor theme
    /// shows at once, on X programs' empty spaces too, and programs started
    /// from now on are told it; X programs are told every change, and GTK 3
    /// the dark or light preference.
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
        if self.desktop.color_scheme != before.color_scheme {
            self.tell_gtk_3_the_colors();
        }
        self.publish_x_settings();
        tracing::debug!(settings = ?self.desktop, "the desktop's settings are followed");
    }

    /// Tells GTK 3 the dark or light preference, on the thread following the
    /// desktop's settings; [`Self::gtk_3_was_told`] follows.
    pub(crate) fn tell_gtk_3_the_colors(&self) {
        if let (Some(told), Some(watch)) = (self.gtk_3_colors(), &self.desktop_watch) {
            let mailbox = self.mailbox.clone();
            watch.run(move || {
                if told.tell() {
                    let scheme = told.scheme;
                    mailbox.post("GTK 3's colors", move |compositor| {
                        compositor.gtk_3_was_told(scheme);
                    });
                }
            });
        }
    }

    /// Tells GTK 3 the dark or light preference before returning, so that
    /// the programs started next have it.
    pub(crate) fn tell_gtk_3_the_colors_at_start(&mut self) {
        if let Some(told) = self.gtk_3_colors()
            && told.tell()
        {
            self.gtk_3_was_told(told.scheme);
        }
    }

    /// Returns what GTK 3 is to be told, if anything.
    ///
    /// Only the vaht that runs the session tells it: one nested in another
    /// desktop leaves that desktop's settings alone.
    fn gtk_3_colors(&self) -> Option<Gtk3Colors> {
        if !self.exports_activation_environment() {
            return None;
        }
        Some(Gtk3Colors {
            settings: Gtk3Settings::from_environment()?,
            scheme: self.desktop.color_scheme?,
        })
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

/// A dark or light preference on its way to GTK 3's settings.
#[derive(Debug)]
struct Gtk3Colors {
    /// Where GTK 3 reads it.
    settings: Gtk3Settings,
    /// The preference.
    scheme: ColorScheme,
}

impl Gtk3Colors {
    /// Writes it, and returns whether it is written; why not is logged.
    fn tell(&self) -> bool {
        match self.settings.prefer(self.scheme) {
            Ok(()) => true,
            Err(error) => {
                tracing::warn!(
                    error = &error as &dyn std::error::Error,
                    "GTK 3 programs do not follow the color preference"
                );
                false
            }
        }
    }
}
