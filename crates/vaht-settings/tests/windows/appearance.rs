//! What every window of vaht's is drawn in: the theme vaht names, in the dark
//! or light colors the desktop portal says.

use std::collections::HashMap;

use vaht_test_support::SessionBus;
use zbus::Variant;

use crate::Desktop;

/// The namespace of the dark or light preference in the portal's settings.
const NAMESPACE: &str = "org.freedesktop.appearance";

/// Its key.
const KEY: &str = "color-scheme";

/// The portal's number for dark colors.
const DARK: u32 = 1;

/// The portal's number for light colors.
const LIGHT: u32 = 2;

/// The portal's bus name.
const PORTAL: &str = "org.freedesktop.portal.Desktop";

/// The portal's settings.
struct PortalSettings {
    /// The interface's version, which GTK asks for before it uses it.
    version: u32,
    /// The portal's number for the colors preferred.
    colors: u32,
}

#[zbus::interface(name = "org.freedesktop.portal.Settings")]
impl PortalSettings {
    /// The interface's version.
    #[zbus(property, name = "version")]
    fn version(&self) -> u32 {
        self.version
    }

    /// Returns the preference, if `namespaces` ask for it.
    fn read_all(
        &self,
        namespaces: Vec<String>,
    ) -> HashMap<String, HashMap<&'static str, Variant<'static>>> {
        namespaces
            .into_iter()
            .filter(|namespace| namespace == NAMESPACE)
            .map(|namespace| {
                (
                    namespace,
                    HashMap::from([(KEY, Variant::from(self.colors))]),
                )
            })
            .collect()
    }
}

/// Where the portal's settings are.
const PORTAL_PATH: &str = "/org/freedesktop/portal/desktop";

#[test]
fn a_named_theme_stays_as_the_desktop_goes_from_dark_to_light() {
    // GTK asks the portal only where the bus could start it; it never does
    // here, as the test has its name.
    let bus = SessionBus::start(&[(PORTAL, "exit 1")]);
    let portal = zbus::block_on(async {
        zbus::connection::Builder::address(bus.address())
            .serve_at(
                PORTAL_PATH,
                PortalSettings {
                    version: 2,
                    colors: DARK,
                },
            )
            .name(PORTAL)
            .build()
            .await
    })
    .expect("the test's bus takes the portal");
    let desktop = Desktop::start_with_config(&[(
        "settings.toml",
        "style_variant = \"mine\"\n\
             [style_variants.classic.mine]\ndialog_theme = \"HighContrast\"\n",
    )]);
    let window = desktop.open_with_environment(
        "vaht-settings",
        &[],
        &[("DBUS_SESSION_BUS_ADDRESS", bus.address().as_ref())],
    );
    window.wait_for_said("drawn in the theme HighContrast, colors preferred: dark");
    zbus::block_on(portal.emit_signal(
        None::<zbus::names::BusName<'_>>,
        PORTAL_PATH,
        "org.freedesktop.portal.Settings",
        "SettingChanged",
        &(NAMESPACE, KEY, Variant::from(LIGHT)),
    ))
    .expect("the bus is running");
    window.wait_for_said("drawn in the theme HighContrast, colors preferred: light");
}
