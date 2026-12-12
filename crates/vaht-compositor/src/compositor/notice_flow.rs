//! Telling the user something: through their notification daemon, else drawn
//! by vaht in the level indicator.

use std::time::Duration;

use crate::Compositor;
use crate::config::Ambiguity;
use crate::event_loop_handles::EventLoopHandles;
use crate::log_fields;
use crate::notices::{Notice, NoticeKind};

/// How long vaht's own drawing of a level stays.
const LEVEL_SHOWN_FOR: Duration = Duration::from_millis(1200);

/// How long vaht's own drawing of words stays: long enough to read a path.
const WORDS_SHOWN_FOR: Duration = Duration::from_secs(5);

impl Compositor {
    /// Tells the user `notice`.
    pub(crate) fn notify(&mut self, notice: Notice) {
        let handles = EventLoopHandles::new(&self.loop_handle, &self.ledger);
        if let Err(notice) = self.notices.send(notice, handles) {
            self.draw_notice(&notice);
        }
    }

    /// Tells the user that bindings tie for what they pressed, and how to
    /// settle it.
    pub(crate) fn report_ambiguity(&mut self, ambiguity: &Ambiguity) {
        let Ambiguity { pressed, bindings } = ambiguity;
        tracing::debug!(%pressed, ?bindings, "bindings tie for a press; none runs");
        self.notify(Notice {
            kind: NoticeKind::Binding,
            summary: format!("No binding runs for {pressed}"),
            body: format!(
                "`{}` match it equally. To say which runs, add `| {pressed}` to that \
                 binding.",
                bindings.join("` and `")
            ),
            level: None,
            bounds: self.pointer_output_bounds(),
        });
    }

    /// Takes the daemon's answer to `notice`: its number for it, or why it
    /// did not show it, in which case vaht draws it.
    pub(crate) fn notice_answered(&mut self, notice: &Notice, number: zbus::Result<u32>) {
        let number = match number {
            Ok(number) => Some(number),
            Err(error) => {
                tracing::debug!(
                    error = log_fields::error_chain(&error),
                    "no notification daemon showed a notice; vaht draws it"
                );
                self.draw_notice(notice);
                None
            }
        };
        if let Some(next) = self.notices.answered(notice.kind, number) {
            self.notify(next);
        }
    }

    /// Draws `notice` in the level indicator low on the output it is about,
    /// for a moment.
    fn draw_notice(&mut self, notice: &Notice) {
        let shown_for = if notice.level.is_some() {
            LEVEL_SHOWN_FOR
        } else {
            WORDS_SHOWN_FOR
        };
        let look = self.look_at(notice.bounds.loc.to_f64());
        self.level_indicator.announce(
            notice.line(),
            (notice.bounds, shown_for),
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
}
