//! The panel that shows a level (brightness, volume) low on the screen for
//! a moment after it changes.

use std::time::Duration;

use smithay::utils::{Logical, Point, Rectangle};
use vaht_ui::{Style, Typesetter};

use crate::Compositor;
use crate::event_loop_handles::EventLoopHandles;
use crate::event_source::Timer;
use crate::tooltip::Tooltip;

/// The level panel and the timer that hides it.
#[derive(Debug, Default)]
pub(crate) struct LevelIndicator {
    /// The panel drawn.
    panel: Tooltip,
    /// Hides the panel when it runs out; held so a new level replaces it.
    hide_timer: Option<Timer<Compositor>>,
}

impl LevelIndicator {
    /// How long the panel stays after a change.
    const SHOWN_FOR: Duration = Duration::from_millis(1200);

    /// How far above the bottom of the screen the panel is.
    const RISE: i32 = 120;

    /// Returns the panel, to draw.
    pub(crate) const fn panel(&self) -> &Tooltip {
        &self.panel
    }

    /// Shows `text` low on the output covering `bounds`, and hides it after
    /// a moment, through `handles`.
    pub(crate) fn announce(
        &mut self,
        text: String,
        bounds: Rectangle<i32, Logical>,
        style: (&Style, &mut Typesetter),
        handles: EventLoopHandles<'_>,
    ) {
        let anchor = Point::from((
            bounds.loc.x + bounds.size.w / 2,
            bounds.loc.y + bounds.size.h - Self::RISE,
        ));
        self.panel.announce(text, anchor, bounds, style);
        match Timer::once(
            handles.handle,
            handles.ledger,
            Self::SHOWN_FOR,
            Compositor::hide_level_indicator,
        ) {
            Ok(timer) => self.hide_timer = Some(timer),
            Err(error) => tracing::warn!(
                error = &error as &dyn std::error::Error,
                "the level panel cannot wait to hide"
            ),
        }
    }

    /// Hides the panel; returns whether it was shown.
    pub(crate) fn hide(&mut self) -> bool {
        self.hide_timer = None;
        self.panel.hide()
    }
}
