//! What the Wallpaper tab decides: the wallpaper of each scope, its
//! background, image and fit.

use std::path::Path;

use vaht_ipc::{
    Background, Color, ConfigEdit, GradientDirection, Scope, Scoped as _, WallpaperChoice,
    WallpaperFit,
};
use vaht_settings_model::outputs::wallpaper_changes::{self as changes, Change};

use super::Outputs;
use super::columns::Offered;
use crate::outputs::link::Link;

/// Where a scope has its wallpaper from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum WallpaperSource {
    /// It shows the next wider scope's.
    Wider,
    /// It has one of its own.
    Own,
}

/// The wallpaper chosen to edit, in place of the one the selected output shows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct ChosenWallpaper {
    /// The scope that shows it.
    shown_by: Scope,
    /// The scope that was selected: selecting another edits what that shows.
    selected: Scope,
}

impl<L: Link> Outputs<L> {
    /// Returns the wallpaper `scope` shows: its own, or a wider scope's.
    pub(crate) fn wallpaper_of(&self, scope: &Scope) -> WallpaperChoice {
        let connector = scope.output.as_deref().unwrap_or_default();
        self.model
            .shown_wallpapers()
            .shown_on(connector, scope.workspace, &self.model.displays())
            .choice
    }

    /// Returns what the wallpaper `scope` shows is called in the list: its
    /// image's file, or its background.
    pub(crate) fn wallpaper_title(&self, scope: &Scope) -> String {
        let shown = self.wallpaper_of(scope);
        match (&shown.image, shown.background) {
            (Some(image), _) => Path::new(image)
                .file_name()
                .map_or_else(|| image.clone(), |name| name.to_string_lossy().into_owned()),
            (None, Background::Solid(color)) => color.to_string(),
            (None, Background::Gradient { from, to, .. }) => format!("{from} to {to}"),
        }
    }

    /// Returns the scope whose wallpaper `scope` shows: itself, if it has its
    /// own.
    fn wallpaper_owner(&self, scope: &Scope) -> Scope {
        // An empty connector is no output's: what every output shows there.
        let connector = scope.output.as_deref().unwrap_or_default();
        self.model
            .shown_wallpapers()
            .shown_on(connector, scope.workspace, &self.model.displays())
            .scope
    }

    /// Returns where `scope` can have its wallpaper from; nothing for every
    /// output's on every workspace, which always has its own.
    pub(crate) fn wallpaper_sources(&self, scope: &Scope) -> Vec<Offered<WallpaperSource>> {
        let wallpapers = self.model.shown_wallpapers();
        let Some(wider) = wallpapers.wider_title(scope, &self.model.displays()) else {
            return Vec::new();
        };
        vec![
            Offered {
                value: WallpaperSource::Wider,
                title: wider.to_owned(),
            },
            Offered {
                value: WallpaperSource::Own,
                title: "Its own".to_owned(),
            },
        ]
    }

    /// Returns where `scope` has its wallpaper from.
    pub(crate) fn wallpaper_source(&self, scope: &Scope) -> WallpaperSource {
        if self.wallpaper_owner(scope) == *scope {
            WallpaperSource::Own
        } else {
            WallpaperSource::Wider
        }
    }

    /// Has `scope` have its wallpaper from `source`, and edits what it then
    /// shows.
    pub(crate) fn choose_wallpaper_source(&mut self, scope: &Scope, source: WallpaperSource) {
        self.set_wallpaper_own(scope, source == WallpaperSource::Own);
        self.edit_wallpaper_of(scope);
    }

    /// Edits the wallpaper `scope` shows, and selects its output.
    pub(crate) fn edit_wallpaper_of(&mut self, scope: &Scope) {
        self.select_scope(scope);
        self.chosen_wallpaper = Some(ChosenWallpaper {
            shown_by: scope.clone(),
            selected: self.selected_scope(),
        });
    }

    /// Returns the scope whose wallpaper is edited: that of the one chosen, or
    /// the one the selected output shows.
    pub(crate) fn edited_wallpaper(&self) -> Scope {
        let selected = self.selected_scope();
        let shown_by = self
            .chosen_wallpaper
            .as_ref()
            .filter(|chosen| chosen.selected == selected)
            .map_or(&selected, |chosen| &chosen.shown_by);
        self.wallpaper_owner(shown_by)
    }

    /// Returns what shows the wallpaper edited, of the scopes listed.
    pub(crate) fn uses_of_wallpaper(&self) -> Vec<String> {
        let edited = self.edited_wallpaper();
        let wallpapers = self.model.shown_wallpapers();
        self.listed_scopes(&wallpapers)
            .scopes()
            .iter()
            .filter(|scope| self.wallpaper_owner(scope) == edited)
            .map(|scope| self.listed_title(scope, &wallpapers))
            .collect()
    }

    /// Makes `edits` to the wallpapers shown: into the profile not in use,
    /// which the window keeps, or by vaht.
    fn edit_wallpapers(&mut self, edits: Vec<ConfigEdit>) {
        match self.model.edit_wallpapers(edits) {
            Ok(edits) if edits.is_empty() => {}
            Ok(edits) => self.send_settings(edits),
            Err(why) => self.problem = Some(why),
        }
    }

    /// Makes `change` to the wallpaper of `scope`.
    fn change_wallpaper(&mut self, scope: &Scope, change: &Change) {
        let edit = changes::edit(scope, change);
        self.edit_wallpapers(vec![edit]);
    }

    /// Gives `scope` a wallpaper of its own, starting as it shows, or takes
    /// it away.
    fn set_wallpaper_own(&mut self, scope: &Scope, is_own: bool) {
        let wallpapers = self.model.shown_wallpapers();
        let shown = self.wallpaper_of(scope);
        let edits = if is_own {
            changes::give(scope, &shown, &wallpapers)
        } else {
            changes::take_away(scope, &wallpapers)
        };
        self.edit_wallpapers(edits);
    }

    /// Makes `scope`'s background `background`.
    pub(crate) fn set_background(&mut self, scope: &Scope, background: Background) {
        if self.wallpaper_of(scope).background != background {
            self.change_wallpaper(scope, &Change::Background(background));
        }
    }

    /// Makes `scope`'s background a gradient if `is_gradient`, else a color;
    /// what it is now starts it.
    pub(crate) fn set_gradient(&mut self, scope: &Scope, is_gradient: bool) {
        let background = self.wallpaper_of(scope).background;
        let first = match background {
            Background::Solid(color) | Background::Gradient { from: color, .. } => color,
        };
        self.set_background(
            scope,
            if is_gradient {
                match background {
                    Background::Gradient { .. } => background,
                    Background::Solid(_) => Background::Gradient {
                        direction: GradientDirection::Vertical,
                        from: first,
                        to: Color::BLACK,
                    },
                }
            } else {
                Background::Solid(first)
            },
        );
    }

    /// Takes `typed` as the image of `scope`'s wallpaper: a path, or nothing
    /// for none. It changes nothing if it says what the wallpaper has.
    pub(crate) fn type_image(&mut self, scope: &Scope, typed: &str) {
        let typed = typed.trim();
        let written = self.wallpaper_of(scope).image;
        if written.as_deref().unwrap_or_default() == typed {
            return;
        }
        let image = (!typed.is_empty()).then(|| typed.to_owned());
        self.change_wallpaper(scope, &Change::Image(image));
    }

    /// Takes the file `path`, picked to browse, as the image of `scope`'s
    /// wallpaper.
    pub(crate) fn pick_image(&mut self, scope: &Scope, path: &Path) {
        let written = vaht_ipc::places::as_written(path, &self.directory);
        self.change_wallpaper(scope, &Change::Image(Some(written)));
    }

    /// Takes the image away from `scope`'s wallpaper.
    pub(crate) fn clear_image(&mut self, scope: &Scope) {
        self.change_wallpaper(scope, &Change::Image(None));
    }

    /// Has `scope`'s image fill its output as `fit` says.
    pub(crate) fn set_fit(&mut self, scope: &Scope, fit: WallpaperFit) {
        if self.wallpaper_of(scope).fit != fit {
            self.change_wallpaper(scope, &Change::Fit(fit));
        }
    }

    /// Returns whether the image `shown` names is missing: there is no file
    /// where it says.
    pub(crate) fn is_image_missing(&self, shown: &WallpaperChoice) -> bool {
        shown.image.is_some()
            && shown
                .image_path(&self.directory)
                .is_none_or(|path| !path.exists())
    }
}
