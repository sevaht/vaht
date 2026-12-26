//! The desktop setup vaht recommends but never makes on its own: GTK's
//! settings, which every GTK program and the desktop portal read from
//! gsettings (`org.gnome.desktop.interface`), and the files nwg-look, which
//! edits them, writes besides.

use std::path::{Path, PathBuf};

use anyhow::Context as _;
use gtk::gio;
use gtk::prelude::*;

/// The schema of GTK's settings.
const INTERFACE_SCHEMA: &str = "org.gnome.desktop.interface";

/// The key of the dark or light preference.
const COLOR_SCHEME_KEY: &str = "color-scheme";

/// A GTK setting vaht recommends: the Adwaita it is made with.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Recommended {
    /// Its key in gsettings.
    pub(crate) key: &'static str,
    /// What the window calls it.
    pub(crate) title: &'static str,
    /// The value recommended.
    pub(crate) value: &'static str,
}

/// The themes vaht recommends, which its package depends on.
pub(crate) const RECOMMENDED: [Recommended; 3] = [
    Recommended {
        key: "gtk-theme",
        title: "Theme",
        value: "Adwaita",
    },
    Recommended {
        key: "icon-theme",
        title: "Icons",
        value: "Adwaita",
    },
    Recommended {
        key: "cursor-theme",
        title: "Cursor",
        value: "Adwaita",
    },
];

/// Whether dark or light colors are preferred.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ColorScheme {
    /// Dark colors.
    Dark,
    /// Light colors.
    Light,
}

impl ColorScheme {
    /// Both, as offered.
    pub(crate) const ALL: [Self; 2] = [Self::Dark, Self::Light];

    /// Returns the preference as gsettings writes it.
    pub(crate) const fn nick(self) -> &'static str {
        match self {
            Self::Dark => "prefer-dark",
            Self::Light => "prefer-light",
        }
    }

    /// Returns what the window calls it.
    pub(crate) const fn title(self) -> &'static str {
        match self {
            Self::Dark => "Prefer dark",
            Self::Light => "Prefer light",
        }
    }

    /// Returns the preference gsettings' `nick` says, if it says one:
    /// `default` says none.
    pub(crate) fn from_nick(nick: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|scheme| scheme.nick() == nick)
    }
}

/// Returns the preference offered: the one `chosen` in the window, else the
/// one `set` in gsettings, else dark, which vaht's own look is made for.
pub(crate) fn scheme_offered(chosen: Option<ColorScheme>, set: Option<ColorScheme>) -> ColorScheme {
    chosen.or(set).unwrap_or(ColorScheme::Dark)
}

/// Returns what a recommended setting's line says of its `value` now, where
/// `recommended` is what it would be set to.
pub(crate) fn state_words(value: &str, recommended: &str) -> String {
    if value == recommended {
        "in use".to_owned()
    } else if value.is_empty() {
        "now unset".to_owned()
    } else {
        format!("now {value}")
    }
}

/// Returns what the preference's line says of the one `set` now, where
/// `offered` is what it would be set to.
pub(crate) fn scheme_words(set: Option<ColorScheme>, offered: ColorScheme) -> String {
    set.map_or_else(
        || "now no preference".to_owned(),
        |set| state_words(set.title(), offered.title()),
    )
}

/// A file nwg-look can write besides gsettings, and whether vaht's desktop
/// wants it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Export {
    /// Its choice in nwg-look's config.
    pub(crate) key: &'static str,
    /// The file, as nwg-look names it.
    pub(crate) file: &'static str,
    /// Whether it is wanted.
    pub(crate) is_wanted: bool,
    /// Why it is wanted or not.
    pub(crate) reason: &'static str,
}

/// The files nwg-look can write, but for nwg-hello's, which it writes only
/// where nwg-hello is installed, and its Flatpak choices, which are left to
/// the person.
pub(crate) const EXPORTS: [Export; 5] = [
    Export {
        key: "export-settings-ini",
        file: "~/.config/gtk-3.0/settings.ini",
        is_wanted: true,
        reason: "GTK 3's settings where gsettings is not read",
    },
    Export {
        key: "export-index-theme",
        file: "~/.icons/default/index.theme",
        is_wanted: true,
        reason: "the cursor of programs that are not told one",
    },
    Export {
        key: "export-gtkrc-20",
        file: "~/.gtkrc-2.0",
        is_wanted: false,
        reason: "GTK 2's, which vaht tells GTK 2 programs itself",
    },
    Export {
        key: "export-xsettingsd",
        file: "~/.config/xsettingsd/xsettingsd.conf",
        is_wanted: false,
        reason: "xsettingsd's, whose work vaht does itself",
    },
    Export {
        key: "export-gtk4-symlinks",
        file: "~/.config/gtk-4.0/*",
        is_wanted: false,
        reason: "forces one theme on every GTK 4 program, vaht's windows too",
    },
];

/// Returns whether nwg-look's `config` makes every choice of [`EXPORTS`] as
/// wanted; one it leaves out is nwg-look's default, which writes the file.
pub(crate) fn exports_as_recommended(config: &serde_json::Value) -> bool {
    EXPORTS.iter().all(|export| {
        config
            .get(export.key)
            .and_then(serde_json::Value::as_bool)
            .unwrap_or(true)
            == export.is_wanted
    })
}

/// Returns nwg-look's `config` with every choice of [`EXPORTS`] made as
/// wanted, and the rest as it was.
pub(crate) fn with_recommended_exports(mut config: serde_json::Value) -> serde_json::Value {
    if !config.is_object() {
        config = serde_json::Value::Object(serde_json::Map::new());
    }
    if let Some(choices) = config.as_object_mut() {
        for export in EXPORTS {
            choices.insert(export.key.to_owned(), export.is_wanted.into());
        }
    }
    config
}

/// The program that edits GTK's settings.
pub(crate) const NWG_LOOK: &str = "nwg-look";

/// Returns whether nwg-look is installed: on the `PATH`.
pub(crate) fn has_nwg_look() -> bool {
    let path = std::env::var_os("PATH").unwrap_or_default();
    std::env::split_paths(&path).any(|directory| directory.join(NWG_LOOK).is_file())
}

/// The files of the desktop setup, in a configuration directory.
#[derive(Debug, Clone)]
pub(crate) struct DesktopFiles {
    /// nwg-look's config.
    nwg_look_config: PathBuf,
}

impl DesktopFiles {
    /// Returns the files in `config_home`.
    pub(crate) fn new(config_home: &Path) -> Self {
        Self {
            nwg_look_config: config_home.join("nwg-look/config"),
        }
    }

    /// Returns the files in the user's configuration directory, if there is
    /// one.
    pub(crate) fn from_environment() -> Option<Self> {
        vaht_ipc::places::base_directories()
            .get_config_home()
            .map(|config_home| Self::new(&config_home))
    }

    /// Returns nwg-look's config file.
    pub(crate) fn nwg_look_config(&self) -> &Path {
        &self.nwg_look_config
    }

    /// Returns whether nwg-look's config makes the choices [`EXPORTS`]
    /// recommends; without one, nwg-look writes every file.
    pub(crate) fn nwg_look_exports_as_recommended(&self) -> bool {
        std::fs::read_to_string(&self.nwg_look_config)
            .ok()
            .and_then(|text| serde_json::from_str(&text).ok())
            .is_some_and(|config| exports_as_recommended(&config))
    }

    /// Makes the choices [`EXPORTS`] recommends in nwg-look's config.
    ///
    /// # Errors
    ///
    /// Returns why the config cannot be read or written; one that is not
    /// JSON is left as it is.
    pub(crate) fn recommend_nwg_look_exports(&self) -> anyhow::Result<()> {
        let path = &self.nwg_look_config;
        let config = match std::fs::read_to_string(path) {
            Ok(text) => serde_json::from_str(&text)
                .with_context(|| format!("{} is not JSON; it is left as it is", path.display()))?,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => serde_json::Value::Null,
            Err(error) => {
                return Err(error).with_context(|| format!("{} cannot be read", path.display()));
            }
        };
        let text = serde_json::to_string_pretty(&with_recommended_exports(config))
            .context("the config cannot be written as JSON")?;
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)
                .with_context(|| format!("{} cannot be made", parent.display()))?;
        }
        std::fs::write(path, text).with_context(|| format!("{} cannot be written", path.display()))
    }
}

/// GTK's settings in gsettings.
#[derive(Debug, Clone)]
pub(crate) struct GtkSettings {
    /// The schema's settings.
    settings: gio::Settings,
}

impl GtkSettings {
    /// Returns GTK's settings, if the schema is installed with the dark or
    /// light preference.
    pub(crate) fn from_environment() -> Option<Self> {
        let schema = gio::SettingsSchemaSource::default()?.lookup(INTERFACE_SCHEMA, true)?;
        (schema.has_key(COLOR_SCHEME_KEY)
            && RECOMMENDED
                .iter()
                .all(|setting| schema.has_key(setting.key)))
        .then(|| Self {
            settings: gio::Settings::new(INTERFACE_SCHEMA),
        })
    }

    /// Returns the value of `key`.
    pub(crate) fn value(&self, key: &str) -> String {
        self.settings.string(key).into()
    }

    /// Returns the preference set, if one is.
    pub(crate) fn color_scheme(&self) -> Option<ColorScheme> {
        ColorScheme::from_nick(&self.value(COLOR_SCHEME_KEY))
    }

    /// Sets `key` to `value`.
    ///
    /// # Errors
    ///
    /// Returns why gsettings refused it.
    pub(crate) fn set(&self, key: &str, value: &str) -> anyhow::Result<()> {
        self.settings
            .set_string(key, value)
            .with_context(|| format!("{key} cannot be set to {value}"))
    }

    /// Prefers the colors `scheme` says, everywhere: the portal passes it on,
    /// and vaht tells GTK 3, which does not ask the portal.
    ///
    /// # Errors
    ///
    /// Returns why gsettings refused it.
    pub(crate) fn set_color_scheme(&self, scheme: ColorScheme) -> anyhow::Result<()> {
        self.set(COLOR_SCHEME_KEY, scheme.nick())
    }

    /// Calls `changed` whenever any of GTK's settings changes, as nwg-look
    /// changes them, for as long as these settings are kept.
    pub(crate) fn on_change(&self, changed: impl Fn() + 'static) {
        self.settings.connect_changed(None, move |_, _| changed());
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn nwg_looks_exports_are_recommended_without_touching_its_other_choices() {
        let defaults = json!({});
        assert!(
            !exports_as_recommended(&defaults),
            "nwg-look writes every file"
        );
        let recommended = with_recommended_exports(json!({
            "export-gtkrc-20": true,
            "export-nwg-hello-sound-config": true,
            "flatpak-export-gtk-theme-override": true,
        }));
        assert!(exports_as_recommended(&recommended));
        assert_eq!(recommended["export-gtkrc-20"], false);
        assert_eq!(recommended["export-settings-ini"], true);
        assert_eq!(recommended["export-nwg-hello-sound-config"], true);
        assert_eq!(recommended["flatpak-export-gtk-theme-override"], true);
        assert!(exports_as_recommended(&with_recommended_exports(json!([
            1
        ]))));
    }

    #[test]
    fn the_files_are_written_in_place_and_made_where_missing() {
        let home =
            tempfile::tempdir().expect("the system's temporary directory takes new directories");
        let files = DesktopFiles::new(home.path());
        assert!(!files.nwg_look_exports_as_recommended());
        files
            .recommend_nwg_look_exports()
            .expect("a new config can be written");
        assert!(files.nwg_look_exports_as_recommended());
        std::fs::write(home.path().join("nwg-look/config"), "not json")
            .expect("the test's file can be written");
        assert!(files.recommend_nwg_look_exports().is_err());
        assert_eq!(
            std::fs::read_to_string(home.path().join("nwg-look/config")).ok(),
            Some("not json".to_owned()),
            "left as it is"
        );
    }

    #[test]
    fn the_preference_offered_is_the_one_chosen_else_the_one_set_else_dark() {
        let (dark, light) = (Some(ColorScheme::Dark), Some(ColorScheme::Light));
        assert_eq!(scheme_offered(dark, light), ColorScheme::Dark);
        assert_eq!(scheme_offered(None, light), ColorScheme::Light);
        assert_eq!(scheme_offered(None, None), ColorScheme::Dark);
    }

    #[test]
    fn each_line_says_whether_its_setting_is_in_use_or_what_it_is() {
        assert_eq!(state_words("Adwaita", "Adwaita"), "in use");
        assert_eq!(state_words("", "Adwaita"), "now unset");
        assert_eq!(state_words("elementary", "Adwaita"), "now elementary");
        assert_eq!(scheme_words(None, ColorScheme::Dark), "now no preference");
        assert_eq!(
            scheme_words(Some(ColorScheme::Light), ColorScheme::Dark),
            "now Prefer light"
        );
        assert_eq!(
            scheme_words(Some(ColorScheme::Dark), ColorScheme::Dark),
            "in use"
        );
    }

    #[test]
    fn a_preference_is_read_only_where_one_is_set() {
        assert_eq!(
            ColorScheme::from_nick("prefer-dark"),
            Some(ColorScheme::Dark)
        );
        assert_eq!(
            ColorScheme::from_nick("prefer-light"),
            Some(ColorScheme::Light)
        );
        assert_eq!(ColorScheme::from_nick("default"), None);
    }
}
