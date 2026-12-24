//! vaht's short-lived notifications, shown by the user's notification daemon.
//!
//! A notification goes to `org.freedesktop.Notifications` on the session bus
//! (mako and the like), so it looks and lasts as the user's other
//! notifications do. A daemon is not required: when none answers, the
//! caller draws the notification itself.
//!
//! A new notification of a kind replaces the last of it rather than stacking.
//! While one is being sent, only the newest of those that follow is kept, to
//! be sent once the daemon has answered and named what it replaces.

use std::collections::HashMap;
use std::time::Duration;

use futures_util::stream;
use smithay::utils::{Logical, Rectangle};
use zbus::Variant;

use crate::Compositor;
use crate::bus::Bus;
use crate::event_loop_handles::EventLoopHandles;
use crate::event_source::StreamSource;

/// The notification daemon's name on the bus, and its interface.
const SERVER: &str = "org.freedesktop.Notifications";

/// Where the daemon serves it.
const SERVER_PATH: &str = "/org/freedesktop/Notifications";

/// How long the daemon is waited for before vaht draws the notification itself.
const ANSWER_WAIT: Duration = Duration::from_secs(5);

/// How long the daemon shows a notification: as long as its own rules say.
const DAEMONS_CHOICE: i32 = -1;

/// What a notification is about: a new one replaces the last of its kind.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) enum NotificationKind {
    /// A screenshot saved, or not.
    Screenshot,
    /// The backlight's level.
    Brightness,
    /// A press that bindings tie for.
    Binding,
    /// A program the person asked for that vaht cannot start.
    Program,
}

impl NotificationKind {
    /// Returns the name of the icon a notification of this kind has.
    const fn icon(self) -> &'static str {
        match self {
            Self::Screenshot => "camera-photo",
            Self::Brightness => "display-brightness",
            Self::Binding => "input-keyboard",
            Self::Program => "dialog-warning",
        }
    }
}

/// Something to tell the user.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Notification {
    /// What it is about.
    pub(crate) kind: NotificationKind,
    /// What happened, in a line.
    pub(crate) summary: String,
    /// More about it; may be empty.
    pub(crate) body: String,
    /// A level it reports, in percent, which a daemon may draw as a bar.
    pub(crate) level: Option<u8>,
    /// How long it stays, when that is vaht's to say; else as long as the
    /// daemon's rules say.
    pub(crate) shown_for: Option<Duration>,
    /// The area of the output it is about, where vaht draws it if no daemon
    /// does.
    pub(crate) bounds: Rectangle<i32, Logical>,
}

impl Notification {
    /// Returns the notification in one line, as vaht draws it.
    pub(crate) fn line(&self) -> String {
        if self.body.is_empty() {
            self.summary.clone()
        } else {
            format!("{}: {}", self.summary, self.body)
        }
    }

    /// Sends the notification to the daemon on `bus`, and returns its number
    /// for it.
    ///
    /// It takes the place of the one the daemon numbered `replaces`, 0 for
    /// none.
    async fn deliver(&self, bus: &Bus, replaces: u32) -> zbus::Result<u32> {
        let connection = bus.builder().method_timeout(ANSWER_WAIT).build().await?;
        let server = zbus::Proxy::new(&connection, SERVER, SERVER_PATH, SERVER).await?;
        let capabilities: Vec<String> = server.call("GetCapabilities", &()).await?;
        // A daemon that reads markup in bodies would read a path's `&` too.
        let body = if capabilities.iter().any(|name| name == "body-markup") {
            self.body
                .replace('&', "&amp;")
                .replace('<', "&lt;")
                .replace('>', "&gt;")
        } else {
            self.body.clone()
        };
        let mut hints: HashMap<&str, Variant<'_>> = HashMap::new();
        let timeout = self.shown_for.map_or(DAEMONS_CHOICE, |shown_for| {
            i32::try_from(shown_for.as_millis()).unwrap_or(i32::MAX)
        });
        if let Some(level) = self.level {
            // A level is news only while it is new. Each replaces the last by
            // its number alone: mako 1.11 crashes when a tag hint comes with
            // one (upstream.md, issue 17).
            hints.insert("value", Variant::from(i32::from(level)));
            hints.insert("transient", Variant::from(true));
        }
        let actions: &[&str] = &[];
        server
            .call(
                "Notify",
                &(
                    "vaht",
                    replaces,
                    self.kind.icon(),
                    self.summary.as_str(),
                    body.as_str(),
                    actions,
                    hints,
                    timeout,
                ),
            )
            .await
    }
}

/// What is known of the notifications of one kind: which of them to send, and in
/// place of which.
#[derive(Debug, Default)]
struct Sent {
    /// The daemon's number for the last, 0 for none.
    number: u32,
    /// Whether the daemon has yet to answer.
    is_waiting: bool,
    /// The newest notification waiting for that answer.
    next: Option<Notification>,
}

impl Sent {
    /// Returns `notification` with the number it replaces if it is to be sent
    /// now.
    ///
    /// Otherwise it keeps it until the daemon has answered.
    fn offer(&mut self, notification: Notification) -> Option<(Notification, u32)> {
        if self.is_waiting {
            self.next = Some(notification);
            return None;
        }
        self.is_waiting = true;
        Some((notification, self.number))
    }

    /// Takes the daemon's answer, its number for the notification if it showed it;
    /// returns the notification that waited for it.
    fn answered(&mut self, number: Option<u32>) -> Option<Notification> {
        self.is_waiting = false;
        self.number = number.unwrap_or(0);
        self.next.take()
    }
}

/// The notifications sent to the daemon.
#[derive(Debug)]
pub(crate) struct Notifications {
    /// The bus the daemon is on.
    bus: Bus,
    /// What is known of each kind sent.
    sent: HashMap<NotificationKind, Sent>,
    /// The send of each kind not yet answered.
    sends: HashMap<NotificationKind, StreamSource<Compositor>>,
}

impl Notifications {
    /// Notifications for the daemon on `bus` (normally [`Bus::Session`]).
    pub(crate) fn new(bus: Bus) -> Self {
        Self {
            bus,
            sent: HashMap::new(),
            sends: HashMap::new(),
        }
    }

    /// Sends `notification`, or keeps it for when the daemon has answered the
    /// last of its kind.
    ///
    /// [`Compositor::notification_answered`] hears how it went.
    ///
    /// # Errors
    ///
    /// Returns the notification if it cannot be sent at all.
    pub(crate) fn send(
        &mut self,
        notification: Notification,
        event_loop: EventLoopHandles<'_>,
    ) -> Result<(), Notification> {
        let EventLoopHandles { handle, ledger } = event_loop;
        let kind = notification.kind;
        let Some((notification, replaces)) = self.sent.entry(kind).or_default().offer(notification)
        else {
            return Ok(());
        };
        let bus = self.bus.clone();
        let sending = notification.clone();
        let answer = stream::once(async move {
            let number = sending.deliver(&bus, replaces).await;
            (sending, number)
        });
        let heard = StreamSource::start(
            handle,
            ledger,
            answer,
            |(notification, number), compositor| {
                // Heard outside this callback, as it releases the source.
                let posted =
                    compositor
                        .mailbox
                        .post("a notification's answer", move |compositor| {
                            compositor.notification_answered(&notification, number);
                        });
                if !posted {
                    tracing::debug!("a notification was answered after vaht stopped");
                }
            },
        );
        match heard {
            Ok(source) => {
                self.sends.insert(kind, source);
                Ok(())
            }
            Err(error) => {
                tracing::warn!(
                    error = &error as &dyn std::error::Error,
                    "a notification cannot be sent"
                );
                // Nothing is coming: the next notification is sent at once.
                self.sent.entry(kind).or_default().answered(None);
                Err(notification)
            }
        }
    }

    /// Takes the daemon's answer for `kind`, and returns the notification that
    /// waited for it.
    ///
    /// The answer is its number for the notification, if it showed it.
    pub(crate) fn answered(
        &mut self,
        kind: NotificationKind,
        number: Option<u32>,
    ) -> Option<Notification> {
        self.sends.remove(&kind);
        self.sent.entry(kind).or_default().answered(number)
    }
}

#[cfg(test)]
mod tests {
    use std::sync::{Arc, Mutex};

    use zbus::OwnedVariant;

    use super::*;
    use crate::bus::PrivateBus;

    /// A notification as a server was asked to show it.
    #[derive(Debug)]
    struct Shown {
        /// The number it replaces.
        replaces: u32,
        /// Its summary.
        summary: String,
        /// Its body.
        body: String,
        /// The names of its hints, sorted.
        hints: Vec<String>,
        /// How long it asks to be shown, in milliseconds.
        timeout: i32,
    }

    /// A notification daemon that keeps what it is asked to show.
    #[derive(Debug, Default)]
    struct Daemon {
        /// What it was asked to show.
        shown: Arc<Mutex<Vec<Shown>>>,
        /// Whether it says it reads markup in bodies.
        reads_markup: bool,
    }

    #[zbus::interface(name = "org.freedesktop.Notifications")]
    impl Daemon {
        fn get_capabilities(&self) -> Vec<&str> {
            if self.reads_markup {
                vec!["body", "body-markup"]
            } else {
                vec!["body"]
            }
        }

        #[expect(clippy::too_many_arguments, reason = "the protocol's arguments")]
        #[expect(unused_variables, reason = "arguments a test does not look at")]
        #[expect(
            clippy::needless_pass_by_value,
            reason = "zbus hands a method's arguments over owned"
        )]
        fn notify(
            &self,
            application: &str,
            replaces: u32,
            icon: &str,
            summary: &str,
            body: &str,
            actions: Vec<String>,
            hints: HashMap<String, OwnedVariant>,
            timeout: i32,
        ) -> u32 {
            let mut hints: Vec<String> = hints.into_keys().collect();
            hints.sort();
            let mut shown = self.shown.lock().expect("no holder of the lock panics");
            shown.push(Shown {
                replaces,
                summary: summary.to_owned(),
                body: body.to_owned(),
                hints,
                timeout,
            });
            u32::try_from(shown.len()).expect("the test's numbers fit the type")
        }
    }

    /// A notification of `kind`.
    fn notification(kind: NotificationKind, level: Option<u8>) -> Notification {
        Notification {
            kind,
            summary: "Screenshot saved".to_owned(),
            body: "/a & <b>".to_owned(),
            level,
            shown_for: level.map(|_| Duration::from_secs(3)),
            bounds: Rectangle::default(),
        }
    }

    #[test]
    fn a_daemon_is_told_and_markup_is_escaped_only_for_one_that_reads_it() {
        let bus = PrivateBus::start();
        for (reads_markup, body) in [(false, "/a & <b>"), (true, "/a &amp; &lt;b&gt;")] {
            let daemon = Daemon {
                reads_markup,
                ..Daemon::default()
            };
            let shown = Arc::clone(&daemon.shown);
            zbus::block_on(async {
                let server = bus
                    .bus()
                    .builder()
                    .serve_at(SERVER_PATH, daemon)
                    .name(SERVER)
                    .build()
                    .await
                    .expect("a daemon");
                let number = notification(NotificationKind::Screenshot, None)
                    .deliver(&bus.bus(), 7)
                    .await
                    .expect("the test's daemon is on the bus");
                assert_eq!(number, 1);
                notification(NotificationKind::Brightness, Some(40))
                    .deliver(&bus.bus(), number)
                    .await
                    .expect("the test's daemon is on the bus");
                server
                    .release_name(SERVER)
                    .await
                    .expect("the test's daemon holds the name");
            });
            let shown = shown.lock().expect("no holder of the lock panics");
            assert_eq!(shown[0].replaces, 7);
            assert_eq!(shown[0].summary, "Screenshot saved");
            assert_eq!(shown[0].body, body);
            assert!(shown[0].hints.is_empty(), "{:?}", shown[0].hints);
            assert_eq!((shown[0].timeout, shown[1].timeout), (DAEMONS_CHOICE, 3000));
            assert_eq!(shown[1].replaces, 1);
            assert_eq!(shown[1].hints, ["transient", "value"]);
        }
    }

    #[test]
    fn with_no_daemon_the_send_fails() {
        // No bus at all: a private one would start the installed daemon.
        let bus = Bus::At("unix:path=/nonexistent/bus".to_owned());
        let sent =
            zbus::block_on(notification(NotificationKind::Screenshot, None).deliver(&bus, 0));
        assert!(sent.is_err(), "{sent:?}");
    }

    #[test]
    fn only_the_newest_notification_waits_for_the_daemons_answer() {
        let mut sent = Sent::default();
        let level = |level| notification(NotificationKind::Brightness, Some(level));
        assert_eq!(sent.offer(level(10)), Some((level(10), 0)));
        assert_eq!(sent.offer(level(20)), None);
        assert_eq!(sent.offer(level(30)), None);
        assert_eq!(sent.answered(Some(3)), Some(level(30)));
        assert_eq!(sent.offer(level(30)), Some((level(30), 3)));
        assert_eq!(sent.answered(None), None);
        assert_eq!(
            sent.offer(level(40)),
            Some((level(40), 0)),
            "a failure replaces nothing"
        );
    }

    #[test]
    fn a_notification_in_one_line_says_its_summary_and_body() {
        let mut told = notification(NotificationKind::Screenshot, None);
        assert_eq!(told.line(), "Screenshot saved: /a & <b>");
        told.body.clear();
        assert_eq!(told.line(), "Screenshot saved");
    }
}
