//! Telling the user something: through their notification daemon, else drawn
//! by vaht in the level indicator.

use std::time::Duration;

use crate::Compositor;
use crate::config::Ambiguity;
use crate::event_loop_handles::EventLoopHandles;
use crate::log_fields;
use crate::notifications::{Notification, NotificationKind};
use crate::typesetting::Typesetting;

/// How long vaht's own drawing of a notification stays, when nothing says: long
/// enough to read a path.
const WORDS_SHOWN_FOR: Duration = Duration::from_secs(5);

impl Compositor {
    /// Tells the user `notification`.
    pub(crate) fn notify(&mut self, notification: Notification) {
        let handles = EventLoopHandles::new(&self.loop_handle, &self.ledger);
        if let Err(notification) = self.notifications.send(notification, handles) {
            self.draw_notification(&notification);
        }
    }

    /// Tells the user that bindings tie for what they pressed, and how to
    /// settle it.
    pub(crate) fn report_ambiguity(&mut self, ambiguity: &Ambiguity) {
        let Ambiguity { pressed, bindings } = ambiguity;
        tracing::debug!(%pressed, ?bindings, "bindings tie for a press; none runs");
        self.notify(Notification {
            kind: NotificationKind::Binding,
            summary: format!("No binding runs for {pressed}"),
            body: format!(
                "`{}` match it equally. To say which runs, add `| {pressed}` to that \
                 binding.",
                bindings.join("` and `")
            ),
            level: None,
            shown_for: None,
            bounds: self.pointer_output_bounds(),
        });
    }

    /// Takes the daemon's answer to `notification`.
    ///
    /// It is its number for it, or why it did not show it, in which case vaht
    /// draws it.
    pub(crate) fn notification_answered(
        &mut self,
        notification: &Notification,
        number: zbus::Result<u32>,
    ) {
        let number = match number {
            Ok(number) => Some(number),
            Err(error) => {
                tracing::debug!(
                    error = log_fields::error_chain(&error),
                    "no notification daemon showed a notification; vaht draws it"
                );
                self.draw_notification(notification);
                None
            }
        };
        if let Some(next) = self.notifications.answered(notification.kind, number) {
            self.notify(next);
        }
    }

    /// Draws `notification` in the level indicator low on the output it is about,
    /// for a moment.
    fn draw_notification(&mut self, notification: &Notification) {
        let shown_for = notification.shown_for.unwrap_or(WORDS_SHOWN_FOR);
        let look = self.look_at(notification.bounds.loc.to_f64());
        self.typesetter
            .set_scale(self.outputs.scale_over(notification.bounds));
        self.level_indicator.announce(
            notification.line(),
            (notification.bounds, shown_for),
            Typesetting::new(self.config.looks.style(look), &mut self.typesetter),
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
}
