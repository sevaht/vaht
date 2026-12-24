//! Issue 1: calloop warns when a source that returned `PostAction::Disable` is
//! removed.

use std::cell::Cell;
use std::io::Write as _;
use std::os::unix::net::UnixStream;
use std::rc::Rc;
use std::time::Duration;

use calloop::generic::Generic;
use calloop::{EventLoop, Interest, Mode, PostAction};

use super::{Verdict, capturing, report};

/// What calloop logs when it cannot unregister a source.
const WARNING: &str = "Failed to unregister source from the polling system";

#[test]
#[ignore = "upstream probe: run tools/upstream-watch --probe"]
#[expect(
    clippy::disallowed_methods,
    reason = "the probe reproduces calloop's own behavior, without vaht's wrapper"
)]
fn a_source_that_disabled_itself_is_removed() {
    let (ran, lines) = capturing(|| {
        let mut event_loop: EventLoop<()> =
            EventLoop::try_new().expect("the system has an epoll descriptor to spare");
        let (mut writer, reader) = UnixStream::pair().expect("the system has descriptors to spare");
        let ran = Rc::new(Cell::new(false));
        let in_callback = Rc::clone(&ran);
        let token = event_loop
            .handle()
            .insert_source(
                Generic::new(reader, Interest::READ, Mode::Level),
                move |_readiness, _stream, ()| {
                    in_callback.set(true);
                    Ok(PostAction::Disable)
                },
            )
            .expect("the source registers");
        writer
            .write_all(b"x")
            .expect("a pipe's other end is open while the test writes");
        event_loop
            .dispatch(Duration::from_millis(200), &mut ())
            .expect("the test's event sources do not fail");
        event_loop.handle().remove(token);
        ran.get()
    });
    if !ran {
        report(1, Verdict::Inconclusive, "the source's callback never ran");
        return;
    }
    if lines.iter().any(|line| line.contains(WARNING)) {
        report(
            1,
            Verdict::Reproduced,
            "removing a source that returned Disable logged the warning",
        );
    } else {
        report(
            1,
            Verdict::Gone,
            "removing a source that returned Disable logged nothing",
        );
    }
}
