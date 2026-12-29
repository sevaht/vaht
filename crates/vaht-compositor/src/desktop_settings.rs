//! The desktop's settings GTK programs follow, which vaht follows too.
//!
//! GTK programs on Wayland take their theme, icon theme, cursor and fonts
//! from `GSettings` (`org.gnome.desktop.interface`), which `gsettings` and
//! the desktop's settings programs write. vaht reads the same keys, so its icons and cursor
//! match those programs, and tells X programs them over XSETTINGS, as
//! GNOME's settings daemon does. [`DesktopSettingsWatch`] reads them and
//! follows their changes on a thread of its own, where `GSettings` has the
//! main loop it needs to hear of them: its backend is made once a process,
//! and hears of changes on the main context current when it was, so it is
//! never used on another thread.
//!
//! Without the schema (no `gsettings-desktop-schemas`) every setting is
//! unknown, and vaht keeps to the GTK settings files and the environment.

use std::sync::mpsc;
use std::thread::JoinHandle;

use gio::glib;
use gio::prelude::*;

use crate::mailbox::Mailbox;
use crate::xwayland::SettingsTable;

/// The schema of the settings GTK programs follow.
const SCHEMA: &str = "org.gnome.desktop.interface";

/// What the desktop's settings say, each none where they say nothing.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct DesktopSettings {
    /// The icon theme (`icon-theme`).
    pub(crate) icon_theme: Option<String>,
    /// The cursor theme (`cursor-theme`).
    pub(crate) cursor_theme: Option<String>,
    /// The cursor size in pixels (`cursor-size`).
    pub(crate) cursor_size: Option<u32>,
    /// The GTK theme (`gtk-theme`).
    pub(crate) gtk_theme: Option<String>,
    /// The font of programs' text, as Pango describes it (`font-name`).
    pub(crate) font_name: Option<String>,
    /// How text is smoothed (`font-antialiasing`).
    pub(crate) antialiasing: Option<Antialiasing>,
    /// How strongly glyphs are fitted to pixels (`font-hinting`).
    pub(crate) hinting: Option<Hinting>,
    /// The order of a pixel's parts, for subpixel smoothing
    /// (`font-rgba-order`).
    pub(crate) subpixel_order: Option<SubpixelOrder>,
    /// Whether dark or light colors are preferred (`color-scheme`).
    pub(crate) color_scheme: Option<ColorScheme>,
}

/// Whether dark or light colors are preferred, as `color-scheme` names it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, strum::EnumString)]
pub(crate) enum ColorScheme {
    /// The person chose to have no preference.
    #[strum(serialize = "default")]
    Unstated,
    /// Dark colors.
    #[strum(serialize = "prefer-dark")]
    Dark,
    /// Light colors.
    #[strum(serialize = "prefer-light")]
    Light,
}

impl ColorScheme {
    /// The preference where the person has chosen none.
    ///
    /// Programs are told it by the schema's default for vaht
    /// (`data/50_vaht.gschema.override`).
    const DEFAULT: Self = Self::Dark;

    /// Returns the preference `color-scheme` says with `name`, where
    /// `is_chosen` says whether the person set it.
    ///
    /// vaht, started from a terminal, may not have the variable that has
    /// `GSettings` give its programs vaht's default: it knows that itself.
    fn of(name: &str, is_chosen: bool) -> Option<Self> {
        match name.parse().ok()? {
            Self::Unstated if !is_chosen => Some(Self::DEFAULT),
            stated @ (Self::Unstated | Self::Dark | Self::Light) => Some(stated),
        }
    }

    /// Returns the preference the desktop portal says with `number`, its
    /// `color-scheme` in `org.freedesktop.appearance`.
    ///
    /// The portal has any other number mean no preference.
    pub(crate) const fn from_portal(number: u32) -> Self {
        match number {
            1 => Self::Dark,
            2 => Self::Light,
            _ => Self::Unstated,
        }
    }

    /// Returns whether GTK 3 is dark with this preference: without one, its
    /// colors are light.
    pub(crate) const fn is_dark(self) -> bool {
        match self {
            Self::Dark => true,
            Self::Light | Self::Unstated => false,
        }
    }
}

/// How text is smoothed, as `font-antialiasing` names it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, strum::EnumString)]
#[strum(serialize_all = "lowercase")]
pub(crate) enum Antialiasing {
    /// Not at all: each pixel is the glyph's color or not.
    None,
    /// In shades of the glyph's color.
    Grayscale,
    /// Each of a pixel's parts on its own, as an LCD shows them
    /// (`rgba`).
    Rgba,
}

/// How strongly glyphs are fitted to pixels, as `font-hinting` names it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, strum::EnumString, strum::IntoStaticStr)]
#[strum(serialize_all = "lowercase")]
pub(crate) enum Hinting {
    /// Not at all.
    None,
    /// Only up and down.
    Slight,
    /// More.
    Medium,
    /// Wholly.
    Full,
}

/// The order of a pixel's parts on the screen, as `font-rgba-order` names
/// it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, strum::EnumString, strum::IntoStaticStr)]
#[strum(serialize_all = "lowercase")]
pub(crate) enum SubpixelOrder {
    /// Red, green, blue, left to right.
    Rgb,
    /// Blue, green, red, left to right.
    Bgr,
    /// Red, green, blue, top to bottom.
    Vrgb,
    /// Blue, green, red, top to bottom.
    Vbgr,
}

impl DesktopSettings {
    /// Returns what `settings` say.
    fn of(settings: &gio::Settings) -> Self {
        let schema = settings.settings_schema();
        let has = |key: &str| schema.as_ref().is_some_and(|schema| schema.has_key(key));
        let text = |key: &str| {
            has(key)
                .then(|| settings.string(key).to_string())
                .filter(|text| !text.is_empty())
        };
        Self {
            icon_theme: text("icon-theme"),
            cursor_theme: text("cursor-theme"),
            cursor_size: has("cursor-size")
                .then(|| settings.int("cursor-size"))
                .and_then(|size| u32::try_from(size).ok())
                .filter(|size| *size > 0),
            gtk_theme: text("gtk-theme"),
            font_name: text("font-name"),
            antialiasing: text("font-antialiasing").and_then(|name| name.parse().ok()),
            hinting: text("font-hinting").and_then(|name| name.parse().ok()),
            subpixel_order: text("font-rgba-order").and_then(|name| name.parse().ok()),
            color_scheme: text("color-scheme").and_then(|name| {
                ColorScheme::of(&name, settings.user_value("color-scheme").is_some())
            }),
        }
    }

    /// Returns what X programs are told of these settings, as GNOME's
    /// settings daemon tells them: the names GTK and Qt read.
    pub(crate) fn x_settings(&self) -> SettingsTable {
        let mut table = SettingsTable::default();
        let texts = [
            ("Net/ThemeName", &self.gtk_theme),
            ("Net/IconThemeName", &self.icon_theme),
            ("Gtk/FontName", &self.font_name),
        ];
        for (name, value) in texts {
            if let Some(value) = value {
                table = table.with_text(name, value);
            }
        }
        if let Some(antialiasing) = self.antialiasing {
            let is_smoothed = antialiasing != Antialiasing::None;
            let order: &str = match antialiasing {
                Antialiasing::Rgba => self.subpixel_order.unwrap_or(SubpixelOrder::Rgb).into(),
                Antialiasing::None | Antialiasing::Grayscale => "none",
            };
            table = table
                .with_integer("Xft/Antialias", i32::from(is_smoothed))
                .with_text("Xft/RGBA", order);
        }
        if let Some(hinting) = self.hinting {
            let name: &str = hinting.into();
            table = table
                .with_integer("Xft/Hinting", i32::from(hinting != Hinting::None))
                .with_text("Xft/HintStyle", &format!("hint{name}"));
        }
        table
    }
}

/// Opens the settings GTK programs follow; none without their schema.
fn open() -> Option<gio::Settings> {
    let Some(schema) =
        gio::SettingsSchemaSource::default().and_then(|source| source.lookup(SCHEMA, true))
    else {
        tracing::info!(
            schema = SCHEMA,
            "no desktop settings schema: icons and cursor follow the GTK settings files and the \
             environment"
        );
        return None;
    };
    Some(gio::Settings::new_full(
        &schema,
        None::<&gio::SettingsBackend>,
        None,
    ))
}

/// The thread following the desktop's settings, for as long as it lives.
#[derive(Debug)]
pub(crate) struct DesktopSettingsWatch {
    /// What runs on the thread, to stop it.
    main_loop: glib::MainLoop,
    /// The thread.
    thread: Option<JoinHandle<()>>,
}

impl DesktopSettingsWatch {
    /// Starts reading the desktop's settings and following them: each change
    /// has `mailbox` deliver them all, read anew, to
    /// [`crate::Compositor::follow_desktop_settings`].
    ///
    /// Reading them takes long enough (50 ms) to do something else meanwhile.
    pub(crate) fn start(mailbox: Mailbox) -> StartingWatch {
        let (started, read) = mpsc::channel();
        let thread = std::thread::Builder::new()
            .name("vaht-desktop-settings".to_owned())
            .spawn(move || follow(&mailbox, &started))
            .inspect_err(|error| {
                tracing::warn!(%error, "the desktop's settings are not followed");
            })
            .ok();
        StartingWatch { thread, read }
    }

    /// Runs `work` on the watch's thread, after what it was given before.
    ///
    /// It is for carrying a setting to a file, which the compositor's thread
    /// does not wait for.
    pub(crate) fn run(&self, work: impl FnOnce() + Send + 'static) {
        self.main_loop.context().invoke(work);
    }
}

impl Drop for DesktopSettingsWatch {
    fn drop(&mut self) {
        self.main_loop.quit();
        if let Some(thread) = self.thread.take()
            && thread.join().is_err()
        {
            tracing::warn!("the desktop settings thread panicked");
        }
    }
}

/// A watch whose thread is still reading the settings.
#[derive(Debug)]
pub(crate) struct StartingWatch {
    /// The thread; none if it could not start.
    thread: Option<JoinHandle<()>>,
    /// Where the thread says that it has read them.
    read: mpsc::Receiver<Started>,
}

impl StartingWatch {
    /// Waits for the settings to be read.
    ///
    /// Returns the watch, none without their schema or if the thread could
    /// not start, and the settings as they are, all unknown without a watch.
    pub(crate) fn wait(self) -> (Option<DesktopSettingsWatch>, DesktopSettings) {
        let Some(thread) = self.thread else {
            return (None, DesktopSettings::default());
        };
        // The thread says first what they are, if it follows them.
        if let Ok(Some((main_loop, settings))) = self.read.recv() {
            let watch = DesktopSettingsWatch {
                main_loop,
                thread: Some(thread),
            };
            (Some(watch), settings)
        } else {
            let _ = thread.join();
            (None, DesktopSettings::default())
        }
    }
}

/// What the watch's thread says once it has started: what to stop, and the
/// settings as they are; none if there is nothing to follow.
type Started = Option<(glib::MainLoop, DesktopSettings)>;

/// Runs on the watch's thread: says over `started` what to stop and what the
/// settings are, or none if there is nothing to follow, then has `mailbox`
/// deliver the settings at each change until stopped.
fn follow(mailbox: &Mailbox, started: &mpsc::Sender<Started>) {
    let context = glib::MainContext::new();
    let followed = context.with_thread_default(|| {
        let Some(settings) = open() else {
            let _ = started.send(None);
            return;
        };
        let mailbox = mailbox.clone();
        // `GSettings` tells of a key's change only once it has been read with a
        // handler connected: connected first, then read.
        settings.connect_changed(None, move |settings, _key| {
            let now = DesktopSettings::of(settings);
            mailbox.post("desktop settings changed", move |compositor| {
                compositor.follow_desktop_settings(now);
            });
        });
        let now = DesktopSettings::of(&settings);
        let main_loop = glib::MainLoop::new(Some(&context), false);
        if started.send(Some((main_loop.clone(), now))).is_ok() {
            main_loop.run();
        }
    });
    if followed.is_err() {
        tracing::warn!("the desktop's settings are not followed: their thread has no main context");
        let _ = started.send(None);
    }
}

#[cfg(test)]
mod tests {
    use rstest::rstest;

    use super::*;
    use crate::xwayland::SettingValue;

    /// The settings GNOME starts with, but a font smoothed for an LCD.
    fn gnome() -> DesktopSettings {
        DesktopSettings {
            icon_theme: Some("Adwaita".to_owned()),
            cursor_theme: Some("Adwaita".to_owned()),
            cursor_size: Some(24),
            gtk_theme: Some("Adwaita-dark".to_owned()),
            font_name: Some("Cantarell 11".to_owned()),
            antialiasing: Some(Antialiasing::Rgba),
            hinting: Some(Hinting::Slight),
            subpixel_order: Some(SubpixelOrder::Bgr),
            color_scheme: Some(ColorScheme::Dark),
        }
    }

    /// A text setting of `value`.
    fn text(value: &str) -> SettingValue {
        SettingValue::Text(value.to_owned())
    }

    #[test]
    fn x_programs_are_told_the_desktops_theme_icons_and_fonts() {
        let table = gnome().x_settings();
        assert_eq!(
            table.value("Net/ThemeName").cloned(),
            Some(text("Adwaita-dark"))
        );
        assert_eq!(
            table.value("Net/IconThemeName").cloned(),
            Some(text("Adwaita"))
        );
        assert_eq!(
            table.value("Gtk/FontName").cloned(),
            Some(text("Cantarell 11"))
        );
        assert_eq!(
            table.value("Xft/Antialias").cloned(),
            Some(SettingValue::Integer(1))
        );
        assert_eq!(table.value("Xft/RGBA").cloned(), Some(text("bgr")));
        assert_eq!(
            table.value("Xft/Hinting").cloned(),
            Some(SettingValue::Integer(1))
        );
        assert_eq!(
            table.value("Xft/HintStyle").cloned(),
            Some(text("hintslight"))
        );
    }

    #[test]
    fn grayscale_text_has_no_subpixel_order_and_unhinted_text_no_hinting() {
        let settings = DesktopSettings {
            antialiasing: Some(Antialiasing::Grayscale),
            hinting: Some(Hinting::None),
            ..gnome()
        };
        let table = settings.x_settings();
        assert_eq!(table.value("Xft/RGBA").cloned(), Some(text("none")));
        assert_eq!(
            table.value("Xft/Hinting").cloned(),
            Some(SettingValue::Integer(0))
        );
        assert_eq!(
            table.value("Xft/HintStyle").cloned(),
            Some(text("hintnone"))
        );
    }

    #[test]
    fn the_x_resources_lines_override_the_desktops_settings_for_x_programs() {
        let resources = SettingsTable::from_resources("Xft.dpi: 96\nXft.hintstyle: hintfull\n");
        let table = gnome().x_settings().overridden_by(resources.clone());
        assert_eq!(
            table.value("Xft/DPI").cloned(),
            Some(SettingValue::Integer(98_304))
        );
        assert_eq!(
            table.value("Xft/HintStyle").cloned(),
            Some(text("hintfull"))
        );
        assert_eq!(
            table.value("Net/ThemeName").cloned(),
            Some(text("Adwaita-dark")),
            "what the resources say nothing of is the desktop's"
        );
        assert_eq!(
            DesktopSettings::default()
                .x_settings()
                .overridden_by(resources.clone()),
            resources
        );
    }

    #[rstest]
    #[case::nothing_chosen("default", false, Some(ColorScheme::Dark))]
    #[case::no_preference_chosen("default", true, Some(ColorScheme::Unstated))]
    #[case::light_chosen("prefer-light", true, Some(ColorScheme::Light))]
    #[case::light_by_the_system("prefer-light", false, Some(ColorScheme::Light))]
    #[case::dark("prefer-dark", false, Some(ColorScheme::Dark))]
    #[case::unknown("prefer-sepia", true, None)]
    fn colors_are_dark_unless_something_else_was_chosen(
        #[case] name: &str,
        #[case] is_chosen: bool,
        #[case] expected: Option<ColorScheme>,
    ) {
        assert_eq!(ColorScheme::of(name, is_chosen), expected);
    }

    #[test]
    fn programs_are_told_the_default_vaht_has_where_the_desktop_is_vaht() {
        let defaults = include_str!("../../../data/50_vaht.gschema.override");
        let section = format!("[{SCHEMA}:{}]", crate::launcher::DESKTOP_NAME);
        let value = defaults
            .lines()
            .skip_while(|line| *line != section)
            .find_map(|line| line.strip_prefix("color-scheme="))
            .expect("the file gives vaht's default");
        assert_eq!(value.trim_matches('\'').parse(), Ok(ColorScheme::DEFAULT));
    }

    #[test]
    fn the_font_settings_are_read_by_the_names_the_schema_gives_them() {
        assert_eq!("rgba".parse(), Ok(Antialiasing::Rgba));
        assert_eq!("grayscale".parse(), Ok(Antialiasing::Grayscale));
        assert_eq!("medium".parse(), Ok(Hinting::Medium));
        assert_eq!("vbgr".parse(), Ok(SubpixelOrder::Vbgr));
        assert!("subpixel".parse::<Antialiasing>().is_err());
    }
}
