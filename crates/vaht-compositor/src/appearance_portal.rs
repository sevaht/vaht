//! Telling programs whether the user prefers dark or light colors.
//!
//! Programs ask xdg-desktop-portal for `color-scheme` in
//! `org.freedesktop.appearance` and are told when it changes. vaht is the
//! portal's backend for it (`data/vaht.portal`), answering with
//! `[session] color_scheme`.

use std::collections::HashMap;

use futures_channel::mpsc;
use futures_util::{StreamExt, stream};
use smithay::reexports::calloop::LoopHandle;
use zbus::fdo::{RequestNameFlags, RequestNameReply};
use zbus::object_server::SignalEmitter;
use zbus::{OwnedVariant, Variant};

use crate::Compositor;
use crate::bus::Bus;
use crate::config::ColorScheme;
use crate::event_source::StreamSource;
use crate::resources::ResourceLedger;

/// The name vaht's portal backend has on the session bus.
const NAME: &str = "org.freedesktop.impl.portal.desktop.vaht";

/// Where every portal backend's objects are.
const PATH: &str = "/org/freedesktop/portal/desktop";

/// The namespace of the settings every desktop shares.
const NAMESPACE: &str = "org.freedesktop.appearance";

/// The setting saying which colors the user prefers.
const KEY: &str = "color-scheme";

/// The version of the backend interface served.
const VERSION: u32 = 2;

/// Why a setting cannot be read.
#[derive(Debug, zbus::DBusError)]
#[zbus(prefix = "org.freedesktop.portal.Error")]
enum PortalError {
    /// vaht has no setting of that name.
    NotFound(String),
    /// The bus failed.
    #[zbus(error)]
    ZBus(zbus::Error),
}

/// The portal's settings as vaht answers for them.
#[derive(Debug)]
struct PortalSettings {
    /// The colors preferred now.
    scheme: ColorScheme,
}

impl PortalSettings {
    /// Returns the preference as the portal numbers it.
    fn value(&self) -> Variant<'static> {
        let number: u32 = match self.scheme {
            ColorScheme::Dark => 1,
            ColorScheme::Light => 2,
        };
        Variant::from(number)
    }

    /// Returns [`Self::value`] as a reply holds it.
    fn owned_value(&self) -> Result<OwnedVariant, PortalError> {
        OwnedVariant::try_from(self.value()).map_err(PortalError::ZBus)
    }
}

#[zbus::interface(name = "org.freedesktop.impl.portal.Settings")]
impl PortalSettings {
    /// Returns the settings in `namespaces`.
    ///
    /// Each is a name, a name ending in `*` for those it starts, or empty for
    /// all.
    ///
    /// None given also asks for all.
    #[expect(
        clippy::needless_pass_by_value,
        reason = "zbus hands a method's arguments over owned"
    )]
    fn read_all(
        &self,
        namespaces: Vec<String>,
    ) -> Result<HashMap<String, HashMap<String, OwnedVariant>>, PortalError> {
        let is_asked = namespaces.is_empty()
            || namespaces.iter().any(|asked| {
                asked.is_empty()
                    || asked == NAMESPACE
                    || asked
                        .strip_suffix('*')
                        .is_some_and(|start| NAMESPACE.starts_with(start))
            });
        if !is_asked {
            return Ok(HashMap::new());
        }
        let settings = HashMap::from([(KEY.to_owned(), self.owned_value()?)]);
        Ok(HashMap::from([(NAMESPACE.to_owned(), settings)]))
    }

    /// Returns the setting `key` of `namespace`.
    fn read(&self, namespace: &str, key: &str) -> Result<OwnedVariant, PortalError> {
        if namespace == NAMESPACE && key == KEY {
            self.owned_value()
        } else {
            Err(PortalError::NotFound(format!("{namespace} {key}")))
        }
    }

    /// Says that a setting is now `value`.
    #[zbus(signal)]
    async fn setting_changed(
        emitter: &SignalEmitter<'_>,
        namespace: &str,
        key: &str,
        value: Variant<'_>,
    ) -> zbus::Result<()>;

    /// Returns the version of the interface served.
    #[zbus(property, name = "version")]
    #[expect(clippy::unused_self, reason = "a property is read from its object")]
    fn version(&self) -> u32 {
        VERSION
    }
}

/// The portal backend, serving for as long as this lives.
#[derive(Debug)]
pub(crate) struct AppearancePortal {
    /// Where each new preference goes.
    changes: mpsc::UnboundedSender<ColorScheme>,
    /// The serving, on the event loop.
    _serving: StreamSource<Compositor>,
}

impl AppearancePortal {
    /// Starts serving `scheme` on `bus` (normally [`Bus::Session`]); a bus
    /// that cannot be served on is logged.
    ///
    /// # Errors
    ///
    /// Returns an error if the serving cannot be put on the event loop.
    pub(crate) fn start(
        handle: &LoopHandle<'static, Compositor>,
        ledger: &ResourceLedger,
        bus: Bus,
        scheme: ColorScheme,
    ) -> Result<Self, calloop::Error> {
        let (changes, received) = mpsc::unbounded();
        let serving = stream::once(serve(bus, scheme, received));
        let serving = StreamSource::start(handle, ledger, serving, |served, _compositor| {
            if let Err(error) = served {
                tracing::warn!(
                    error = &error as &dyn std::error::Error,
                    "programs are not told whether dark or light colors are preferred"
                );
            }
        })?;
        Ok(Self {
            changes,
            _serving: serving,
        })
    }

    /// Tells programs that `scheme` is preferred now, if it is news.
    pub(crate) fn prefer(&self, scheme: ColorScheme) {
        // A serving that has ended has been logged.
        let _ = self.changes.unbounded_send(scheme);
    }
}

impl Compositor {
    /// Tells programs which colors the settings prefer, starting to serve
    /// them the first time.
    pub(crate) fn follow_color_scheme(&mut self) {
        let scheme = self.config.settings.session.color_scheme;
        if let Some(portal) = &self.appearance_portal {
            portal.prefer(scheme);
            return;
        }
        match AppearancePortal::start(&self.loop_handle, &self.ledger, Bus::Session, scheme) {
            Ok(portal) => self.appearance_portal = Some(portal),
            Err(error) => tracing::warn!(
                error = &error as &dyn std::error::Error,
                "programs are not told whether dark or light colors are preferred"
            ),
        }
    }
}

/// Serves the preference on `bus`, `scheme` at first and then each that
/// `changes` brings, until they end. Returns at once, having served
/// nothing, if another vaht has the name.
///
/// # Errors
///
/// Returns zbus's error if the bus cannot be reached or refuses.
pub(crate) async fn serve(
    bus: Bus,
    scheme: ColorScheme,
    mut changes: mpsc::UnboundedReceiver<ColorScheme>,
) -> zbus::Result<()> {
    let connection = bus
        .builder()
        .serve_at(PATH, PortalSettings { scheme })
        .build()
        .await?;
    match connection
        .request_name_with_flags(NAME, RequestNameFlags::DO_NOT_QUEUE)
        .await
    {
        Ok(RequestNameReply::PrimaryOwner) => {}
        Ok(_) | Err(zbus::Error::NameTaken) => return Ok(()),
        Err(error) => return Err(error),
    }
    while let Some(scheme) = changes.next().await {
        let served = connection
            .object_server()
            .interface::<_, PortalSettings>(PATH)
            .await?;
        let mut settings = served.get_mut().await;
        if settings.scheme == scheme {
            continue;
        }
        settings.scheme = scheme;
        let value = settings.value();
        PortalSettings::setting_changed(served.signal_emitter(), NAMESPACE, KEY, value).await?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::thread;

    use zbus::{Proxy, fdo::DBusProxy};

    use super::*;
    use crate::bus::PrivateBus;

    /// The interface as xdg-desktop-portal calls it.
    const INTERFACE: &str = "org.freedesktop.impl.portal.Settings";

    /// Every setting read, by namespace and key.
    type All = HashMap<String, HashMap<String, OwnedVariant>>;

    #[test]
    fn a_program_reads_the_preference_and_hears_it_change() {
        let bus = PrivateBus::start();
        let (changes, received) = mpsc::unbounded();
        zbus::block_on(async {
            let connection = bus
                .bus()
                .connect()
                .await
                .expect("the test's private bus is running");
            let names = DBusProxy::new(&connection).await.expect("the bus");
            let mut owners = names
                .receive_name_owner_changed_with_args(&[(0, NAME)])
                .await
                .expect("the test's private bus is running");
            let served = bus.bus();
            let serving =
                thread::spawn(move || zbus::block_on(serve(served, ColorScheme::Dark, received)));
            owners.next().await.expect("vaht takes its name");
            let portal = Proxy::new(&connection, NAME, PATH, INTERFACE)
                .await
                .expect("a proxy");
            let read = || async {
                let value: OwnedVariant = portal
                    .call("Read", &(NAMESPACE, KEY))
                    .await
                    .expect("the preference");
                u32::try_from(value).expect("the test's numbers fit the type")
            };
            assert_eq!(read().await, 1);
            let all: All = portal
                .call("ReadAll", &(vec!["org.freedesktop.*"],))
                .await
                .expect("the portal serves ReadAll");
            assert!(all[NAMESPACE].contains_key(KEY), "{all:?}");
            let others: All = portal
                .call("ReadAll", &(vec!["org.gnome.*"],))
                .await
                .expect("the portal serves ReadAll");
            assert!(others.is_empty(), "{others:?}");
            let unknown: zbus::Result<OwnedVariant> =
                portal.call("Read", &(NAMESPACE, "contrast")).await;
            assert!(unknown.is_err(), "{unknown:?}");

            let mut signals = portal
                .receive_signal("SettingChanged")
                .await
                .expect("the test's private bus is running");
            changes
                .unbounded_send(ColorScheme::Light)
                .expect("the portal is serving while the test runs");
            let signal = signals
                .next()
                .await
                .expect("a change of preference is signaled");
            let (namespace, key, value): (String, String, OwnedVariant) =
                signal.body().deserialize().expect("its arguments");
            assert_eq!((namespace.as_str(), key.as_str()), (NAMESPACE, KEY));
            assert_eq!(
                u32::try_from(value).expect("the test's numbers fit the type"),
                2
            );
            assert_eq!(read().await, 2);
            drop(changes);
            serving
                .join()
                .expect("no panic")
                .expect("the portal serves until the test ends");
        });
    }
}
