//! The session's own GTK 3 dialogs, and restarting them to change colors.
//!
//! The file chooser (the desktop portal's GTK program) and the password
//! prompt (polkit-gnome's agent) run for as long as the session, and GTK 3
//! reads the dark or light preference only as a program starts
//! ([`crate::gtk_3_settings`]): each is started again after a change.
//! [`DialogColors`] decides when, from plain values. [`SessionDialogs`] hears
//! what it waits for on the session bus and restarts the file chooser there;
//! the password prompt is a program of vaht's own
//! ([`crate::launcher::Launcher::restart_password_prompt`]).
//!
//! The file chooser's program is also what the portal hears the preference
//! from. Stopped before it has passed a change on, GTK 4 programs and
//! browsers would never be told, so it is restarted only once the portal has
//! announced the change, and started again at once rather than when it is
//! next asked for something.

use futures_util::future::Either;
use futures_util::{Stream, StreamExt as _, stream};
use nix::sys::signal::{Signal, kill};
use nix::unistd::Pid;
use zbus::fdo::DBusProxy;

use crate::Compositor;
use crate::bus::Bus;
use crate::desktop_settings::ColorScheme;
use crate::event_loop_handles::EventLoopHandles;
use crate::event_source::StreamSource;
use crate::program_finder::PASSWORD_PROMPT;

/// A GTK 3 program that shows dialogs for as long as the session runs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum SessionDialog {
    /// Picks files, and shows the portal's other dialogs.
    FileChooser,
    /// Asks for the passwords programs need.
    PasswordPrompt,
}

impl SessionDialog {
    /// Every one.
    const ALL: [Self; 2] = [Self::FileChooser, Self::PasswordPrompt];

    /// Returns the application id of its windows.
    pub(crate) const fn app_id(self) -> &'static str {
        match self {
            Self::FileChooser => "xdg-desktop-portal-gtk",
            Self::PasswordPrompt => PASSWORD_PROMPT,
        }
    }
}

/// Which colors each session dialog is drawn in, and which it should be.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct DialogColors {
    /// What GTK 3 was last told, which a program started now is drawn in.
    told: ColorScheme,
    /// What the portal last announced, once it has announced a change.
    announced: Option<ColorScheme>,
    /// What the file chooser was started with.
    file_chooser: ColorScheme,
    /// What the password prompt was started with.
    password_prompt: ColorScheme,
}

impl DialogColors {
    /// Returns the colors of dialogs that start with `scheme`.
    const fn starting_with(scheme: ColorScheme) -> Self {
        Self {
            told: scheme,
            announced: None,
            file_chooser: scheme,
            password_prompt: scheme,
        }
    }

    /// Returns whether `dialog` is drawn in other colors than it should be,
    /// and can be restarted as far as the portal is concerned.
    fn is_stale(self, dialog: SessionDialog) -> bool {
        match dialog {
            SessionDialog::FileChooser => {
                self.file_chooser.is_dark() != self.told.is_dark()
                    && self.announced == Some(self.told)
            }
            SessionDialog::PasswordPrompt => self.password_prompt.is_dark() != self.told.is_dark(),
        }
    }

    /// Takes note that `dialog` is being started with what GTK 3 was told.
    const fn restarted(&mut self, dialog: SessionDialog) {
        match dialog {
            SessionDialog::FileChooser => self.file_chooser = self.told,
            SessionDialog::PasswordPrompt => self.password_prompt = self.told,
        }
    }
}

/// The portal's settings, as programs hear them.
#[zbus::proxy(
    interface = "org.freedesktop.portal.Settings",
    default_service = "org.freedesktop.portal.Desktop",
    default_path = "/org/freedesktop/portal/desktop"
)]
trait PortalSettings {
    /// Announces that the setting `key` of `namespace` is `value` now.
    #[zbus(signal)]
    fn setting_changed(
        &self,
        namespace: &str,
        key: &str,
        value: zbus::Variant<'_>,
    ) -> zbus::Result<()>;
}

/// Keeps the session's dialogs in the desktop's colors, for as long as this
/// lives.
#[derive(Debug)]
pub(crate) struct SessionDialogs {
    /// The colors they have and should have.
    colors: DialogColors,
    /// The session bus.
    bus: Bus,
    /// Hears what the portal announces.
    _announcements: StreamSource<Compositor>,
    /// The file chooser's restart, while it is under way.
    file_chooser_restart: Option<StreamSource<Compositor>>,
}

impl SessionDialogs {
    /// The bus name of the file chooser's program.
    const FILE_CHOOSER: &str = "org.freedesktop.impl.portal.desktop.gtk";

    /// Starts keeping dialogs that start with `scheme` in the desktop's
    /// colors, on `bus`.
    ///
    /// A bus that cannot be heard is logged.
    ///
    /// # Errors
    ///
    /// Returns an error if the listening cannot be put on the event loop.
    pub(crate) fn start(
        event_loop: EventLoopHandles<'_>,
        bus: Bus,
        scheme: ColorScheme,
    ) -> Result<Self, calloop::Error> {
        let EventLoopHandles { handle, ledger } = event_loop;
        let announcements = StreamSource::start(
            handle,
            ledger,
            Self::announcements(bus.clone()),
            |scheme, compositor: &mut Compositor| compositor.portal_announced_colors(scheme),
        )?;
        Ok(Self {
            colors: DialogColors::starting_with(scheme),
            bus,
            _announcements: announcements,
            file_chooser_restart: None,
        })
    }

    /// Takes note that GTK 3 was told `scheme`.
    pub(crate) const fn gtk_3_told(&mut self, scheme: ColorScheme) {
        self.colors.told = scheme;
    }

    /// Takes note that the portal announced `scheme`.
    pub(crate) const fn portal_announced(&mut self, scheme: ColorScheme) {
        self.colors.announced = Some(scheme);
    }

    /// Returns the dialogs to restart now, and counts them as restarted.
    ///
    /// One for which `is_showing` says it has a window open waits until it
    /// has none, and the file chooser until its last restart is done.
    pub(crate) fn take_stale(
        &mut self,
        is_showing: impl Fn(SessionDialog) -> bool,
    ) -> Vec<SessionDialog> {
        let is_restarting = self.file_chooser_restart.is_some();
        let stale: Vec<SessionDialog> = SessionDialog::ALL
            .into_iter()
            .filter(|dialog| *dialog != SessionDialog::FileChooser || !is_restarting)
            .filter(|dialog| self.colors.is_stale(*dialog) && !is_showing(*dialog))
            .collect();
        for dialog in &stale {
            self.colors.restarted(*dialog);
        }
        stale
    }

    /// Restarts the file chooser's program, if it runs.
    pub(crate) fn restart_file_chooser(&mut self, event_loop: EventLoopHandles<'_>) {
        let EventLoopHandles { handle, ledger } = event_loop;
        let bus = self.bus.clone();
        let restart = stream::once(async move { Self::restart_on(&bus).await });
        let started = StreamSource::start(handle, ledger, restart, |result, compositor| {
            match result {
                Ok(Restart::Done) => tracing::info!("the file chooser's program was restarted"),
                Ok(Restart::NotRunning) => {
                    tracing::debug!("the file chooser's program does not run: not restarted");
                }
                Err(error) => tracing::warn!(
                    error = &error as &dyn std::error::Error,
                    "the file chooser keeps its colors: its program was not restarted"
                ),
            }
            // Handled outside this callback, as it releases the source.
            compositor.mailbox.post(
                "the file chooser's restart",
                Compositor::file_chooser_restarted,
            );
        });
        match started {
            Ok(source) => self.file_chooser_restart = Some(source),
            Err(error) => tracing::warn!(
                error = &error as &dyn std::error::Error,
                "the file chooser keeps its colors: its program was not restarted"
            ),
        }
    }

    /// Takes note that the file chooser's restart is over.
    pub(crate) fn file_chooser_restarted(&mut self) {
        self.file_chooser_restart = None;
    }

    /// Restarts the program that owns the file chooser's name on `bus`.
    async fn restart_on(bus: &Bus) -> Result<Restart, RestartError> {
        let connection = bus.connect().await?;
        let daemon = DBusProxy::new(&connection).await?;
        // Subscribed before it is stopped, so its going is heard.
        let mut owners = daemon
            .receive_name_owner_changed_with_args(&[(0, Self::FILE_CHOOSER)])
            .await?;
        let name = zbus::names::WellKnownName::try_from(Self::FILE_CHOOSER)?;
        let process = match daemon
            .get_connection_unix_process_id(name.clone().into())
            .await
        {
            Ok(process) => process,
            Err(zbus::fdo::Error::NameHasNoOwner(_)) => return Ok(Restart::NotRunning),
            Err(error) => return Err(zbus::Error::from(error).into()),
        };
        let process =
            i32::try_from(process).map_err(|_too_large| RestartError::NoSuchProcess { process })?;
        kill(Pid::from_raw(process), Signal::SIGTERM).map_err(RestartError::Stop)?;
        while let Some(change) = owners.next().await {
            if change.args()?.new_owner().is_none() {
                break;
            }
        }
        daemon
            .start_service_by_name(name, 0)
            .await
            .map_err(zbus::Error::from)?;
        Ok(Restart::Done)
    }

    /// Returns each dark or light preference the portal announces on `bus`.
    ///
    /// They come until the bus is gone; none if it cannot be reached, which
    /// is logged.
    fn announcements(bus: Bus) -> impl Stream<Item = ColorScheme> + 'static {
        stream::once(async move { Self::subscribe(&bus).await }).flat_map(|subscribed| {
            match subscribed {
                Ok(announcements) => Either::Left(announcements),
                Err(error) => {
                    tracing::info!(
                        error = &error as &dyn std::error::Error,
                        "the desktop portal cannot be heard: the file chooser keeps the colors \
                         it starts with"
                    );
                    Either::Right(stream::empty())
                }
            }
        })
    }

    /// Subscribes on `bus` to the portal's settings, for the preference.
    async fn subscribe(
        bus: &Bus,
    ) -> zbus::Result<impl Stream<Item = ColorScheme> + 'static + use<>> {
        let connection = bus.connect().await?;
        let settings = PortalSettingsProxy::builder(&connection)
            .cache_properties(zbus::proxy::CacheProperties::No)
            .build()
            .await?;
        let changes = settings.receive_setting_changed().await?;
        tracing::debug!("the desktop portal is heard");
        Ok(changes.filter_map(|signal| async move {
            let arguments = signal.args().ok()?;
            let is_preference = *arguments.namespace() == "org.freedesktop.appearance"
                && *arguments.key() == "color-scheme";
            if !is_preference {
                return None;
            }
            let number = arguments.value().downcast_ref::<u32>().ok()?;
            Some(ColorScheme::from_portal(number))
        }))
    }
}

/// How restarting a program went.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Restart {
    /// It was stopped, and runs again.
    Done,
    /// It did not run, and was left so.
    NotRunning,
}

/// Why the file chooser's program could not be restarted.
#[derive(Debug, thiserror::Error)]
enum RestartError {
    /// The bus refused, or could not be reached.
    #[error("the session bus could not restart the program")]
    Bus(#[from] zbus::Error),
    /// The bus named a process there cannot be.
    #[error("the program's process {process} cannot be")]
    NoSuchProcess {
        /// Its number.
        process: u32,
    },
    /// It could not be stopped.
    #[error("the program could not be stopped")]
    Stop(#[source] nix::Error),
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The dialogs that are stale in `colors`.
    fn stale(colors: DialogColors) -> Vec<SessionDialog> {
        SessionDialog::ALL
            .into_iter()
            .filter(|dialog| colors.is_stale(*dialog))
            .collect()
    }

    #[test]
    fn the_file_chooser_waits_for_the_portal_and_the_password_prompt_does_not() {
        let mut colors = DialogColors::starting_with(ColorScheme::Dark);
        assert_eq!(stale(colors), [], "as they started");
        colors.told = ColorScheme::Light;
        assert_eq!(stale(colors), [SessionDialog::PasswordPrompt]);
        colors.restarted(SessionDialog::PasswordPrompt);
        colors.announced = Some(ColorScheme::Light);
        assert_eq!(stale(colors), [SessionDialog::FileChooser]);
        colors.restarted(SessionDialog::FileChooser);
        assert_eq!(stale(colors), []);
    }

    #[test]
    fn an_announcement_before_gtk_3_is_told_restarts_nothing_yet() {
        let mut colors = DialogColors::starting_with(ColorScheme::Dark);
        colors.announced = Some(ColorScheme::Light);
        assert_eq!(stale(colors), []);
    }

    #[test]
    fn a_change_taken_back_restarts_nothing() {
        let mut colors = DialogColors::starting_with(ColorScheme::Dark);
        colors.told = ColorScheme::Light;
        colors.announced = Some(ColorScheme::Light);
        colors.told = ColorScheme::Dark;
        assert_eq!(stale(colors), [], "whatever the portal has yet to say");
        colors.announced = Some(ColorScheme::Dark);
        assert_eq!(stale(colors), []);
    }

    #[test]
    fn a_choice_that_gtk_3_draws_alike_restarts_nothing() {
        let mut colors = DialogColors::starting_with(ColorScheme::Light);
        colors.told = ColorScheme::Unstated;
        colors.announced = Some(ColorScheme::Unstated);
        assert_eq!(stale(colors), []);
    }
}
