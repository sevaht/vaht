//! The parts of the desktop setup that are GTK's: the recommended GTK
//! settings, each chosen to apply or not, and the files nwg-look writes.
//!
//! They read gsettings and the files themselves, not vaht, and follow
//! gsettings as nwg-look changes it.

use std::cell::{Cell, RefCell};
use std::rc::Weak;

use gtk::gio;
use gtk::prelude::*;

use super::SettingsWindow;
use crate::desktop_setup::{
    self, ColorScheme, DesktopFiles, EXPORTS, GtkSettings, RECOMMENDED, Recommended,
};
use crate::widgets::{self, column, row};

/// What the search box is matched against.
const SEARCHED: &str = "desktop setup recommended gtk settings theme icons cursor adwaita colors color scheme dark \
     light mode nwg-look exports";

/// What the recommended GTK settings are, under their heading.
const GTK_EXPLANATION: &str = "What every GTK program reads, and the desktop portal tells the \
                               rest. Only those checked are applied.";

/// What nwg-look's exports are, under their heading.
const NWG_LOOK_EXPLANATION: &str = "nwg-look edits the same settings, and also writes files \
                                    for other setups. vaht's needs only these:";

/// A recommended setting's line: whether to apply it, and what it is now.
#[derive(Debug)]
struct SettingRow {
    /// The setting.
    setting: Recommended,
    /// Whether to apply it.
    check: gtk::CheckButton,
    /// What it is now.
    now: gtk::Label,
}

/// The desktop setup's GTK parts.
#[derive(Debug)]
pub(super) struct DesktopRows {
    /// What holds them, hidden while the search asks for something else.
    root: gtk::Box,
    /// GTK's settings, if the schema is installed.
    gtk_settings: Option<GtkSettings>,
    /// The files of the setup, if there is a configuration directory.
    files: Option<DesktopFiles>,
    /// Whether nwg-look is installed, as the window opened.
    has_nwg_look: bool,
    /// Whether nwg-look's config makes the recommended choices, as last
    /// read: when the window opened, and whenever the file changes.
    are_exports_recommended: Cell<bool>,
    /// Hears of changes to nwg-look's config, while it is kept.
    nwg_look_watch: Option<gio::FileMonitor>,
    /// The recommended GTK settings, hidden without gsettings.
    recommended: gtk::Box,
    /// A line for each theme.
    settings: Vec<SettingRow>,
    /// Whether to apply the dark or light preference.
    scheme_check: gtk::CheckButton,
    /// The preference to apply.
    scheme: gtk::DropDown,
    /// What the preference is now.
    scheme_now: gtk::Label,
    /// The preference the person chose here, which outlasts gsettings'
    /// changes.
    chosen_scheme: Cell<Option<ColorScheme>>,
    /// Applies those checked.
    apply: gtk::Button,
    /// Says they are all in use.
    in_use: gtk::Label,
    /// nwg-look's exports, hidden without nwg-look.
    exports: gtk::Box,
    /// Makes nwg-look's choices as recommended.
    recommend_exports: gtk::Button,
    /// Says they are as recommended.
    exports_as_recommended: gtk::Label,
    /// Why the last press did nothing.
    failure: gtk::Label,
    /// The search last shown.
    search: RefCell<String>,
    /// Whether the controls are being brought up to date, when their own
    /// signals are not the person's doing.
    is_showing: Cell<bool>,
}

impl DesktopRows {
    /// Returns the parts, which have `window` act when pressed.
    pub(super) fn new(window: &Weak<SettingsWindow>) -> Self {
        let root = column();
        let recommended = column();
        recommended.append(&widgets::strong("Recommended GTK settings"));
        recommended.append(&widgets::dim(GTK_EXPLANATION));
        let grid = widgets::grid();
        let settings: Vec<SettingRow> = RECOMMENDED
            .iter()
            .zip(0..)
            .map(|(setting, line)| {
                let check = gtk::CheckButton::builder()
                    .label(format!("{}: {}", setting.title, setting.value))
                    .active(true)
                    .build();
                let now = widgets::dim("");
                grid.attach(&check, 0, line, 1, 1);
                grid.attach(&now, 2, line, 1, 1);
                SettingRow {
                    setting: *setting,
                    check,
                    now,
                }
            })
            .collect();
        let line = i32::try_from(settings.len()).unwrap_or(i32::MAX);
        let scheme_check = gtk::CheckButton::builder()
            .label("Colors:")
            .active(true)
            .build();
        let titles: Vec<&str> = ColorScheme::ALL
            .iter()
            .map(|scheme| scheme.title())
            .collect();
        let scheme = gtk::DropDown::from_strings(&titles);
        widgets::labeled_by(&scheme, &scheme_check);
        let scheme_line = row();
        scheme_line.append(&scheme_check);
        scheme_line.append(&scheme);
        let scheme_now = widgets::dim("");
        grid.attach(&scheme_line, 0, line, 1, 1);
        grid.attach(&scheme_now, 2, line, 1, 1);
        recommended.append(&grid);
        let applying = row();
        let apply = gtk::Button::with_label("Apply the checked settings");
        let in_use = widgets::dim("All of them are in use.");
        applying.append(&apply);
        applying.append(&in_use);
        recommended.append(&applying);
        root.append(&recommended);
        let exports = column();
        exports.append(&widgets::strong("nwg-look's exports"));
        exports.append(&widgets::dim(NWG_LOOK_EXPLANATION));
        for export in EXPORTS {
            let mark = if export.is_wanted { "Write" } else { "Skip" };
            let line = widgets::label(&format!("{mark} {}: {}", export.file, export.reason));
            line.set_margin_start(widgets::INDENT_PIXELS);
            line.set_wrap(true);
            exports.append(&line);
        }
        let choosing = row();
        let recommend_exports = gtk::Button::builder()
            .label("Make nwg-look write only these")
            .tooltip_text("nwg-look reads its choices when it opens: close it first")
            .build();
        let open = gtk::Button::with_label("Open nwg-look…");
        let exports_as_recommended = widgets::dim("nwg-look's exports are as recommended.");
        choosing.append(&recommend_exports);
        choosing.append(&open);
        choosing.append(&exports_as_recommended);
        exports.append(&choosing);
        root.append(&exports);
        let failure = widgets::problem("");
        failure.set_visible(false);
        root.append(&failure);
        let mut this = Self {
            root,
            gtk_settings: GtkSettings::from_environment(),
            files: DesktopFiles::from_environment(),
            has_nwg_look: desktop_setup::has_nwg_look(),
            are_exports_recommended: Cell::new(false),
            nwg_look_watch: None,
            recommended,
            settings,
            scheme_check,
            scheme,
            scheme_now,
            chosen_scheme: Cell::new(None),
            apply,
            in_use,
            exports,
            recommend_exports,
            exports_as_recommended,
            failure,
            search: RefCell::default(),
            is_showing: Cell::new(false),
        };
        this.reread_exports();
        this.connect(window, &open);
        this
    }

    /// Has the controls do what they say, and the parts follow gsettings.
    fn connect(&mut self, window: &Weak<SettingsWindow>, open: &gtk::Button) {
        for setting in &self.settings {
            let weak = Weak::clone(window);
            setting
                .check
                .connect_toggled(move |_| with_rows(&weak, Self::refresh));
        }
        let weak = Weak::clone(window);
        self.scheme_check
            .connect_toggled(move |_| with_rows(&weak, Self::refresh));
        let weak = Weak::clone(window);
        self.scheme.connect_selected_notify(move |scheme| {
            let chosen = ColorScheme::ALL
                .get(widgets::index(scheme.selected()).unwrap_or_default())
                .copied();
            with_rows(&weak, |rows| {
                if !rows.is_showing.get() {
                    rows.chosen_scheme.set(chosen);
                    rows.refresh();
                }
            });
        });
        let weak = Weak::clone(window);
        self.apply
            .connect_clicked(move |_| with_rows(&weak, Self::apply_checked));
        let weak = Weak::clone(window);
        self.recommend_exports
            .connect_clicked(move |_| with_rows(&weak, Self::recommend_exports));
        let weak = Weak::clone(window);
        open.connect_clicked(move |_| {
            if let Some(window) = weak.upgrade() {
                window.state.borrow().open_gtk_settings();
            }
        });
        if let Some(gtk_settings) = &self.gtk_settings {
            let weak = Weak::clone(window);
            gtk_settings.on_change(move || with_rows(&weak, Self::refresh));
        }
        // nwg-look saves its choices after it sets gsettings, so they are
        // read again when the file changes, not with gsettings.
        let watch = self.files.as_ref().and_then(|files| {
            gio::File::for_path(files.nwg_look_config())
                .monitor_file(gio::FileMonitorFlags::NONE, gio::Cancellable::NONE)
                .inspect_err(|error| {
                    tracing::warn!(%error, "nwg-look's choices are not followed as they change");
                })
                .ok()
        });
        if let Some(watch) = &watch {
            let weak = Weak::clone(window);
            watch.connect_changed(move |_, _, _, _| {
                with_rows(&weak, |rows| {
                    rows.reread_exports();
                    rows.refresh();
                });
            });
        }
        self.nwg_look_watch = watch;
    }

    /// Returns the parts, to place in the window.
    pub(super) const fn widget(&self) -> &gtk::Box {
        &self.root
    }

    /// Returns whether any part is shown while the search box holds `search`.
    pub(super) fn is_shown(&self, search: &str) -> bool {
        let has_any = self.gtk_settings.is_some() || self.has_nwg_look;
        has_any && SEARCHED.contains(&search.trim().to_lowercase())
    }

    /// Shows the parts, unless `search` asks for something else.
    pub(super) fn show(&self, search: &str) {
        search.clone_into(&mut self.search.borrow_mut());
        self.refresh();
    }

    /// Returns the preference to apply.
    fn scheme_to_apply(&self) -> ColorScheme {
        desktop_setup::scheme_offered(
            self.chosen_scheme.get(),
            self.gtk_settings
                .as_ref()
                .and_then(GtkSettings::color_scheme),
        )
    }

    /// Reads whether nwg-look's config makes the recommended choices.
    fn reread_exports(&self) {
        self.are_exports_recommended.set(
            self.files
                .as_ref()
                .is_some_and(DesktopFiles::nwg_look_exports_as_recommended),
        );
    }

    /// Brings the parts up to date with gsettings and the files.
    fn refresh(&self) {
        self.is_showing.set(true);
        self.root.set_visible(self.is_shown(&self.search.borrow()));
        self.recommended.set_visible(self.gtk_settings.is_some());
        if let Some(gtk_settings) = &self.gtk_settings {
            let mut is_any_to_apply = false;
            for setting in &self.settings {
                let value = gtk_settings.value(setting.setting.key);
                setting
                    .now
                    .set_label(&desktop_setup::state_words(&value, setting.setting.value));
                is_any_to_apply |= setting.check.is_active() && value != setting.setting.value;
            }
            let wanted = self.scheme_to_apply();
            let position = ColorScheme::ALL.iter().position(|scheme| *scheme == wanted);
            if self.scheme.selected() != widgets::position(position) {
                self.scheme.set_selected(widgets::position(position));
            }
            let now = gtk_settings.color_scheme();
            self.scheme_now
                .set_label(&desktop_setup::scheme_words(now, wanted));
            is_any_to_apply |= self.scheme_check.is_active() && now != Some(wanted);
            self.apply.set_sensitive(is_any_to_apply);
            self.in_use.set_visible(!is_any_to_apply);
        }
        self.exports.set_visible(self.has_nwg_look);
        let is_recommended = self.are_exports_recommended.get();
        self.recommend_exports
            .set_sensitive(self.files.is_some() && !is_recommended);
        self.exports_as_recommended.set_visible(is_recommended);
        self.is_showing.set(false);
    }

    /// Applies the recommended settings that are checked and not in use.
    fn apply_checked(&self) {
        let (Some(gtk_settings), Some(files)) = (&self.gtk_settings, &self.files) else {
            return;
        };
        let mut result = self
            .settings
            .iter()
            .filter(|setting| setting.check.is_active())
            .try_for_each(|setting| gtk_settings.set(setting.setting.key, setting.setting.value));
        if result.is_ok() && self.scheme_check.is_active() {
            result = gtk_settings.set_color_scheme(self.scheme_to_apply(), files);
        }
        self.show_failure(result);
    }

    /// Makes nwg-look's choices of files as recommended.
    fn recommend_exports(&self) {
        if let Some(files) = &self.files {
            let result = files.recommend_nwg_look_exports();
            self.reread_exports();
            self.show_failure(result);
        }
    }

    /// Shows why `result` failed, or nothing, then the parts anew.
    fn show_failure(&self, result: anyhow::Result<()>) {
        let failure = result.err().map(|error| format!("{error:#}"));
        widgets::show_words(&self.failure, failure.as_deref());
        self.refresh();
    }
}

/// Has the desktop rows of the window behind `window` do `act`, if it is
/// still open.
fn with_rows(window: &Weak<SettingsWindow>, act: impl FnOnce(&DesktopRows)) {
    if let Some(window) = window.upgrade() {
        act(&window.desktop);
    }
}
