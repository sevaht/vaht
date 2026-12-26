//! Whether dark or light colors are preferred, for every program: gsettings'
//! `color-scheme`, which the desktop portal and vaht pass on.
//!
//! [`ColorPreferenceRow`] is the control the windows offer it with. It reads
//! and sets gsettings itself, not vaht's configuration, so every one of them,
//! and any other program that changes it, shows the same.

use anyhow::Context as _;
use gtk::gio;
use gtk::prelude::*;

use crate::widgets::{self, column, row};

/// What the control's search matches against.
const SEARCHED: &str = "colors color scheme dark light mode preference theme every program";

/// What the control is for, beside it.
const EXPLANATION: &str = "For every output and every program, not only vaht's windows.";

/// Whether dark or light colors are preferred.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ColorScheme {
    /// Dark colors.
    Dark,
    /// Light colors.
    Light,
}

impl ColorScheme {
    /// Both, as offered.
    const ALL: [Self; 2] = [Self::Dark, Self::Light];

    /// Returns the preference as gsettings writes it.
    const fn nick(self) -> &'static str {
        match self {
            Self::Dark => "prefer-dark",
            Self::Light => "prefer-light",
        }
    }

    /// Returns what the windows call it.
    const fn title(self) -> &'static str {
        match self {
            Self::Dark => "Dark",
            Self::Light => "Light",
        }
    }
}

/// The preference in gsettings.
#[derive(Debug, Clone)]
struct ColorPreference {
    /// The schema's settings.
    settings: gio::Settings,
}

impl ColorPreference {
    /// The schema it is in.
    const SCHEMA: &str = "org.gnome.desktop.interface";

    /// Its key.
    const KEY: &str = "color-scheme";

    /// Returns the preference, if its schema is installed.
    fn from_environment() -> Option<Self> {
        let schema = gio::SettingsSchemaSource::default()?.lookup(Self::SCHEMA, true)?;
        schema.has_key(Self::KEY).then(|| Self {
            settings: gio::Settings::new(Self::SCHEMA),
        })
    }

    /// Returns whether `scheme` is preferred; neither may be.
    fn is(&self, scheme: ColorScheme) -> bool {
        self.settings.string(Self::KEY) == scheme.nick()
    }

    /// Prefers `scheme`.
    ///
    /// # Errors
    ///
    /// Returns why gsettings refused it.
    fn prefer(&self, scheme: ColorScheme) -> anyhow::Result<()> {
        self.settings
            .set_string(Self::KEY, scheme.nick())
            .context("the preference for dark or light colors cannot be changed")
    }

    /// Calls `changed` whenever the preference changes, for as long as this
    /// or a copy of it is kept.
    fn on_change(&self, changed: impl Fn(&Self) + 'static) {
        self.settings
            .connect_changed(Some(Self::KEY), move |settings, _| {
                changed(&Self {
                    settings: settings.clone(),
                });
            });
    }
}

/// The control that says which colors are preferred, and changes it at once.
#[derive(Debug)]
pub(crate) struct ColorPreferenceRow {
    /// What holds it, hidden without the preference's schema.
    root: gtk::Box,
    /// The preference, if its schema is installed.
    preference: Option<ColorPreference>,
}

impl ColorPreferenceRow {
    /// Returns the control, showing the preference as it is now and as it
    /// changes.
    pub(crate) fn new() -> Self {
        let root = column();
        let preference = ColorPreference::from_environment();
        root.set_visible(preference.is_some());
        if let Some(preference) = &preference {
            Self::lay_out(&root, preference);
        }
        Self { root, preference }
    }

    /// Puts the control of `preference` in `root`.
    fn lay_out(root: &gtk::Box, preference: &ColorPreference) {
        let failure = widgets::problem("");
        failure.set_visible(false);
        // Each button nearer its own words than the next one.
        let choices = gtk::Box::new(gtk::Orientation::Horizontal, widgets::INDENT_PIXELS);
        choices.set_margin_end(widgets::INDENT_PIXELS);
        let buttons = ColorScheme::ALL.map(|scheme| gtk::CheckButton::with_label(scheme.title()));
        let [first, others @ ..] = &buttons;
        for other in others {
            other.set_group(Some(first));
        }
        for (button, scheme) in buttons.iter().zip(ColorScheme::ALL) {
            button.set_active(preference.is(scheme));
            choices.append(button);
            let (chosen, refusal) = (preference.clone(), failure.downgrade());
            button.connect_toggled(move |button| {
                // The other was chosen, or this shows what is preferred.
                if !button.is_active() || chosen.is(scheme) {
                    return;
                }
                let refused = chosen.prefer(scheme).err();
                button.set_active(chosen.is(scheme));
                if let Some(refusal) = refusal.upgrade() {
                    let why = refused.map(|error| format!("{error:#}"));
                    widgets::show_words(&refusal, why.as_deref());
                }
            });
            let shown = button.downgrade();
            preference.on_change(move |preference| {
                if let Some(button) = shown.upgrade() {
                    button.set_active(preference.is(scheme));
                }
            });
        }
        let line = row();
        line.append(&widgets::labeled("Colors:", &choices));
        line.append(&widgets::dim(EXPLANATION));
        root.append(&line);
        root.append(&failure);
    }

    /// Returns the control, to place in a window.
    pub(crate) const fn widget(&self) -> &gtk::Box {
        &self.root
    }

    /// Shows the control while a search for `search` finds it.
    pub(crate) fn show_for(&self, search: &str) {
        self.root
            .set_visible(self.preference.is_some() && is_found(search));
    }
}

/// Returns whether a search for `search` finds the control.
fn is_found(search: &str) -> bool {
    SEARCHED.contains(&search.trim().to_lowercase())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_search_finds_the_control_by_what_people_call_it() {
        for search in ["", " Dark ", "light mode", "color"] {
            assert!(is_found(search), "{search:?}");
        }
        assert!(!is_found("taskbar"));
    }
}
