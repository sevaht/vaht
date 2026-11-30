//! Changing the brightness of the laptop's screen.
//!
//! [`Brightness`] holds the backlight found at start and what it was last
//! set to, so keys pressed in a quick run add up. Writing a level to the
//! kernel takes root; logind does it for the session's user
//! (`SetBrightness`), so vaht asks it on the system bus, on the event loop
//! like its other D-Bus work.

use futures_util::stream;
use smithay::reexports::calloop::LoopHandle;

use crate::Compositor;
use crate::backlight::{BACKLIGHT_DIRECTORY, Backlight, BrightnessChange};
use crate::bus::Bus;
use crate::event_source::StreamSource;
use crate::resources::ResourceLedger;

/// logind's bus name.
const LOGIND: &str = "org.freedesktop.login1";

/// The session of the caller, to logind: `auto` is the calling process's own.
const OWN_SESSION: &str = "/org/freedesktop/login1/session/auto";

/// The interface of a session, which can set a device's brightness.
const SESSION_INTERFACE: &str = "org.freedesktop.login1.Session";

/// The device class logind sets the brightness of here.
const BACKLIGHT_SUBSYSTEM: &str = "backlight";

/// The laptop screen's backlight, if it has one, and its brightness.
#[derive(Debug)]
pub(crate) struct Brightness {
    /// The backlight, as it is after the last change.
    backlight: Option<Backlight>,
    /// The bus logind is on.
    bus: Bus,
    /// The write in flight; a newer one replaces it, as each is a level
    /// and not a step.
    write: Option<StreamSource<Compositor>>,
}

impl Brightness {
    /// Finds the machine's backlight, and will set it through logind on
    /// `bus`.
    pub(crate) fn find(bus: Bus) -> Self {
        let backlight = Backlight::find_in(std::path::Path::new(BACKLIGHT_DIRECTORY));
        if let Some(found) = &backlight {
            tracing::info!(backlight = found.name(), "backlight found");
        } else {
            tracing::debug!("no backlight");
        }
        Self {
            backlight,
            bus,
            write: None,
        }
    }

    /// Returns how bright the screen looks now, in percent, if it has a
    /// backlight.
    pub(crate) fn percent(&self) -> Option<u8> {
        self.backlight.as_ref().map(Backlight::percent)
    }

    /// Returns the name of the backlight, if there is one.
    pub(crate) fn backlight_name(&self) -> Option<&str> {
        self.backlight.as_ref().map(Backlight::name)
    }

    /// Changes the brightness by `change`; returns how bright the screen
    /// looks after it, or none without a backlight.
    pub(crate) fn change(
        &mut self,
        change: BrightnessChange,
        event_loop: (&LoopHandle<'static, Compositor>, &ResourceLedger),
    ) -> Option<u8> {
        let backlight = self.backlight.as_ref()?;
        let level = backlight.level_after(change);
        let name = backlight.name().to_owned();
        let changed = backlight.at_level(level);
        let percent = changed.percent();
        self.backlight = Some(changed);
        let (handle, ledger) = event_loop;
        let bus = self.bus.clone();
        let write = stream::once(async move {
            Self::write(&bus, &name, level)
                .await
                .map_err(|error| (name, error))
        });
        match StreamSource::start(handle, ledger, write, |result, _compositor| {
            if let Err((name, error)) = result {
                tracing::warn!(
                    backlight = name,
                    error = &error as &dyn std::error::Error,
                    "logind would not set the brightness"
                );
            }
        }) {
            Ok(source) => self.write = Some(source),
            Err(error) => tracing::warn!(
                error = &error as &dyn std::error::Error,
                "the brightness cannot be written"
            ),
        }
        Some(percent)
    }

    /// Asks logind on `bus` to set backlight `name` to `level`.
    async fn write(bus: &Bus, name: &str, level: u32) -> zbus::Result<()> {
        let connection = bus.connect().await?;
        let session = zbus::Proxy::new(&connection, LOGIND, OWN_SESSION, SESSION_INTERFACE).await?;
        session
            .call_method("SetBrightness", &(BACKLIGHT_SUBSYSTEM, name, level))
            .await?;
        Ok(())
    }
}
