//! Restarting the session's dialogs once the desktop's colors changed.

use super::Compositor;
use crate::bus::Bus;
use crate::desktop_settings::ColorScheme;
use crate::event_loop_handles::EventLoopHandles;
use crate::session_dialogs::{SessionDialog, SessionDialogs};

impl Compositor {
    /// Follows GTK 3 having been told `scheme`, which the programs started
    /// from now on are drawn in.
    ///
    /// The first time, as the session starts, its dialogs start with it.
    pub(crate) fn gtk_3_was_told(&mut self, scheme: ColorScheme) {
        if let Some(dialogs) = &mut self.session_dialogs {
            dialogs.gtk_3_told(scheme);
            self.restart_stale_dialogs();
            return;
        }
        let event_loop = EventLoopHandles::new(&self.loop_handle, &self.ledger);
        match SessionDialogs::start(event_loop, Bus::Session, scheme) {
            Ok(dialogs) => self.session_dialogs = Some(dialogs),
            Err(error) => tracing::warn!(
                error = &error as &dyn std::error::Error,
                "the session's dialogs keep the colors they start with"
            ),
        }
    }

    /// Follows the portal having announced `scheme` to programs.
    pub(crate) fn portal_announced_colors(&mut self, scheme: ColorScheme) {
        if let Some(dialogs) = &mut self.session_dialogs {
            dialogs.portal_announced(scheme);
            self.restart_stale_dialogs();
            tracing::debug!(?scheme, "the portal's color preference is followed");
        }
    }

    /// Follows the file chooser's restart being over: the colors may have
    /// changed again meanwhile.
    pub(crate) fn file_chooser_restarted(&mut self) {
        if let Some(dialogs) = &mut self.session_dialogs {
            dialogs.file_chooser_restarted();
            self.restart_stale_dialogs();
        }
    }

    /// Restarts the session's dialogs that are drawn in other colors than
    /// the desktop's, but for one with a window open.
    ///
    /// It is called whenever one may have become due: the colors changed, or
    /// a window went.
    pub(crate) fn restart_stale_dialogs(&mut self) {
        let Some(dialogs) = &mut self.session_dialogs else {
            return;
        };
        let window_manager = &self.window_manager;
        let stale = dialogs.take_stale(|dialog| {
            window_manager
                .windows_top_down()
                .any(|window| window.app_id().eq_ignore_ascii_case(dialog.app_id()))
        });
        for dialog in stale {
            tracing::debug!(?dialog, "a session dialog is restarted");
            match dialog {
                SessionDialog::FileChooser => dialogs
                    .restart_file_chooser(EventLoopHandles::new(&self.loop_handle, &self.ledger)),
                SessionDialog::PasswordPrompt => self.launcher.restart_password_prompt(),
            }
        }
    }
}
