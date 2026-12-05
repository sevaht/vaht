//! How long input waited before vaht took it up.
//!
//! A key or button carries the time the kernel saw it. When vaht reads it
//! long after, the event loop was held up (a draw waiting on the GPU
//! driver, say), and a client that repeats a held key by its own clock may
//! repeat one whose release was waiting here. The warning tells that this
//! happened, and by how much; the key-by-key trace, which is too much to
//! keep on, is off until asked for.

use std::cell::Cell;
use std::time::{Duration, Instant};

use smithay::backend::input::InputTime;

use crate::presentation;

/// How long input may wait unremarked: more than a frame, less than a key
/// press.
const LATE: Duration = Duration::from_millis(50);

/// The most often a late event is warned of.
const EVERY: Duration = Duration::from_secs(1);

/// A wait longer than this is a timestamp from another clock, not a wait.
const IMPLAUSIBLE: Duration = Duration::from_secs(10);

/// The log target of the trace of every key and button as it is taken up,
/// at debug level: `vaht log-filter "info,vaht_compositor::input_latency::trace=debug"`.
pub(crate) const TRACE_TARGET: &str = "vaht_compositor::input_latency::trace";

thread_local! {
    /// When a late event was last warned of, and how many came since.
    static LAST: Cell<Option<(Instant, u32)>> = const { Cell::new(None) };
}

/// Notes that the key or button `code` (`is_down` or released) that the
/// kernel saw at `time` is taken up now.
pub(crate) fn note(kind: &'static str, code: u32, is_down: bool, time: InputTime) {
    let waited = presentation::now().saturating_sub(Duration::from_micros(time.micros()));
    tracing::debug!(
        target: TRACE_TARGET,
        kind,
        code,
        is_down,
        waited_milliseconds = u64::try_from(waited.as_millis()).unwrap_or(u64::MAX),
        "input taken up"
    );
    if waited < LATE || waited > IMPLAUSIBLE {
        return;
    }
    let now = Instant::now();
    let skipped = LAST.with(|last| match last.get() {
        Some((then, skipped)) if now.duration_since(then) < EVERY => {
            last.set(Some((then, skipped + 1)));
            None
        }
        Some((_, skipped)) => {
            last.set(Some((now, 0)));
            Some(skipped)
        }
        None => {
            last.set(Some((now, 0)));
            Some(0)
        }
    });
    if let Some(skipped) = skipped {
        tracing::warn!(
            kind,
            is_down,
            thread = std::thread::current().name(),
            waited_milliseconds = u64::try_from(waited.as_millis()).unwrap_or(u64::MAX),
            also_late_since_last = skipped,
            "input waited for vaht"
        );
    }
}
