//! The GTK theme vaht's own windows are drawn in, as vaht says (a style
//! variant's `dialog_theme`).
//!
//! GTK draws them, at a size of vaht's in every case (tighter than GTK's own
//! theme). The desktop's theme, and its dark or light preference, are what
//! every GTK program has; a theme vaht names is set on this program's
//! settings alone, so the user's own GTK settings and other programs never
//! change. A window follows changes while it is open.

use std::cell::Cell;
use std::rc::Rc;

use gtk::prelude::*;
use gtk::{gdk, glib};
use vaht_ipc::{ClientError, DialogTheme, Event, EventKind};

use crate::connection::Connection;

/// The room between controls, and round a window's edge, in pixels: as tight
/// as the controls' sizes.
pub(crate) const SPACING_PIXELS: i32 = 4;

/// The theme of a window of vaht's.
///
/// A clone is the same settings: GTK's objects are shared.
#[derive(Debug, Clone)]
pub(crate) struct Appearance {
    /// This program's GTK settings, where the theme is named.
    settings: gtk::Settings,
    /// The display, which says the desktop's theme.
    display: gdk::Display,
    /// Whether the windows are in the desktop's theme, which they then
    /// follow as it changes.
    is_matching_system: Rc<Cell<bool>>,
}

impl Appearance {
    /// The setting that names the theme, in GTK and on the display.
    const THEME_SETTING: &str = "gtk-theme-name";

    /// The setting that says whether dark or light colors are preferred.
    const COLORS_SETTING: &str = "gtk-interface-color-scheme";

    /// The settings of the preferences a theme is loaded with.
    const PREFERENCES: [&str; 2] = [Self::COLORS_SETTING, "gtk-interface-contrast"];

    /// Where the sizes stand: above the GTK theme's, below the user's own
    /// `gtk.css`, which may size them otherwise.
    const SIZES_PRIORITY: u32 = gtk::STYLE_PROVIDER_PRIORITY_APPLICATION;

    /// How large controls are, whatever colors they have: tighter than GTK's
    /// own theme, whose controls are made for touch, so a window of many
    /// settings fits.
    const SIZES: &str = "
button { min-height: 20px; min-width: 20px; padding: 1px 8px; }
entry { min-height: 22px; padding-left: 8px; padding-right: 8px; }
spinbutton { min-height: 22px; padding: 0; }
spinbutton > text { padding-left: 8px; padding-right: 8px; }
spinbutton:not(.vertical) > button { min-height: 18px; min-width: 18px; padding: 0 4px; }
dropdown > button { padding: 1px 6px; }
dropdown > button row { min-height: 0; padding: 0; }
checkbutton { min-height: 0; padding: 1px 0; }
check, radio { min-width: 14px; min-height: 14px; margin: 0 6px 0 0; }
switch > slider { min-width: 18px; min-height: 18px; margin: 1px; }
notebook > header > tabs > tab { min-height: 20px; padding: 2px 10px; }
row { min-height: 20px; padding: 1px 6px; }
label.heading { margin-top: 4px; margin-bottom: 4px; }
";

    /// Draws the windows of `display` in the theme vaht says, from now on,
    /// and follows what vaht says later.
    ///
    /// Without a vaht that says, the windows are in the desktop's theme.
    pub(crate) fn follow(display: &gdk::Display) -> Self {
        let sizes = gtk::CssProvider::new();
        sizes.load_from_string(Self::SIZES);
        gtk::style_context_add_provider_for_display(display, &sizes, Self::SIZES_PRIORITY);
        let appearance = Self {
            settings: gtk::Settings::for_display(display),
            display: display.clone(),
            is_matching_system: Rc::new(Cell::new(true)),
        };
        // A theme this program names hides the desktop's from GTK, which then
        // no longer follows it: the desktop's is set here instead.
        let following = appearance.clone();
        display.connect_setting_changed(move |_, name| {
            if name == Self::THEME_SETTING && following.is_matching_system.get() {
                following.match_system();
            }
        });
        appearance.say_changes();
        match Self::subscribe() {
            Ok((events, first)) => {
                appearance.apply(&first);
                appearance.hear(events);
            }
            Err(error) => {
                tracing::warn!(
                    error = &error as &dyn std::error::Error,
                    "vaht does not say what theme the window is to have"
                );
            }
        }
        appearance
    }

    /// Logs what the windows are drawn in, whenever it changes.
    fn say_changes(&self) {
        for setting in [Self::THEME_SETTING, Self::COLORS_SETTING] {
            self.settings
                .connect_notify_local(Some(setting), |settings, _| {
                    let colors = settings.property_value(Self::COLORS_SETTING);
                    let colors = glib::EnumValue::from_value(&colors);
                    tracing::debug!(
                        "drawn in the theme {}, colors preferred: {}",
                        settings.gtk_theme_name().as_deref().unwrap_or_default(),
                        colors.as_ref().map_or("none", |(_, colors)| colors.nick()),
                    );
                });
        }
    }

    /// Draws the windows in `theme`.
    fn apply(&self, theme: &DialogTheme) {
        self.is_matching_system
            .set(*theme == DialogTheme::MatchSystem);
        match theme {
            DialogTheme::MatchSystem => self.match_system(),
            DialogTheme::Named(name) => self.name_theme(Some(name)),
        }
    }

    /// Draws the windows in the desktop's theme, as the display says it now.
    ///
    /// Resetting GTK's setting would not do: that is GTK's own default,
    /// until the desktop's next changes.
    fn match_system(&self) {
        let desktops = self
            .display
            .get_setting(Self::THEME_SETTING)
            .and_then(|value| value.get::<String>().ok());
        self.name_theme(desktops.as_deref());
    }

    /// Draws the windows in the theme `name`, or GTK's default for none.
    ///
    /// GTK 4.24 has a theme it loads overwrite its own copy of the dark and
    /// contrast preferences (a high-contrast one says more contrast, an
    /// alias such as `Adwaita-dark` dark), and loads the next theme with
    /// them: after `HighContrast`, `Adwaita` is drawn in high contrast too.
    /// Saying the preferences again first copies the real ones back
    /// (upstream.md, issue 25).
    fn name_theme(&self, name: Option<&str>) {
        for preference in Self::PREFERENCES {
            self.settings.notify(preference);
        }
        match name {
            Some(name) => self.settings.set_gtk_theme_name(Some(name)),
            None => self.settings.reset_property(Self::THEME_SETTING),
        }
    }

    /// Applies each theme `events` brings, on the main loop, while the
    /// program runs.
    fn hear(&self, events: Connection) {
        let applied = self.clone();
        glib::spawn_future_local(async move {
            while let Ok(event) = events.next_event().await {
                if let Event::DialogTheme { theme } = event {
                    applied.apply(&theme);
                }
            }
        });
    }

    /// Asks vaht to be told the theme, and returns the line it tells it on
    /// and what it is now.
    ///
    /// It waits for it, so the window's first frame has it: it must be
    /// called before the main loop runs.
    fn subscribe() -> Result<(Connection, DialogTheme), ClientError> {
        let events = Connection::open()?;
        glib::MainContext::default()
            .block_on(async {
                events.subscribe(vec![EventKind::DialogTheme]).await?;
                loop {
                    if let Event::DialogTheme { theme } = events.next_event().await? {
                        return Ok(theme);
                    }
                }
            })
            .map(|theme| (events, theme))
    }
}
