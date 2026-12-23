//! What the Wallpaper tab decides: the wallpaper of each scope, its
//! background, image and fit.

use std::path::Path;

use vaht_ipc::{
    Background, Color, ConfigEdit, GradientDirection, Scope, Scoped as _, WallpaperChoice,
    WallpaperFit,
};
use vaht_settings_model::outputs::scoped::ColumnState;
use vaht_settings_model::outputs::wallpaper_changes::{self as changes, Change};

use super::Outputs;
use crate::outputs::link::{Command, Link};

impl<L: Link> Outputs<L> {
    /// Returns the wallpaper of `scope`'s column: whether it has its own, and
    /// what it shows.
    pub(crate) fn wallpaper_column(&self, scope: &Scope) -> (ColumnState, WallpaperChoice) {
        let wallpapers = self.model.shown_wallpapers();
        let connector = scope.output.as_deref().unwrap_or_default();
        let shown = wallpapers.shown_on(connector, scope.workspace).choice;
        (ColumnState::of(&wallpapers, scope), shown)
    }

    /// Makes `edits` to the wallpapers shown: into the profile not in use,
    /// which the window keeps, or by vaht.
    fn edit_wallpapers(&mut self, edits: Vec<ConfigEdit>) {
        match self.model.edit_wallpapers(edits) {
            Ok(edits) if edits.is_empty() => {}
            Ok(edits) => self.send(Command::EditSettings(edits)),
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
    pub(crate) fn set_wallpaper_own(&mut self, scope: &Scope, is_own: bool) {
        let wallpapers = self.model.shown_wallpapers();
        let (_, shown) = self.wallpaper_column(scope);
        let edits = if is_own {
            changes::give(scope, &shown, &wallpapers)
        } else {
            changes::take_away(scope, &wallpapers)
        };
        self.edit_wallpapers(edits);
    }

    /// Makes `scope`'s background `background`.
    pub(crate) fn set_background(&mut self, scope: &Scope, background: Background) {
        if self.wallpaper_column(scope).1.background != background {
            self.change_wallpaper(scope, &Change::Background(background));
        }
    }

    /// Makes `scope`'s background a gradient if `is_gradient`, else a color;
    /// what it is now starts it.
    pub(crate) fn set_gradient(&mut self, scope: &Scope, is_gradient: bool) {
        let background = self.wallpaper_column(scope).1.background;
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
        let written = self.wallpaper_column(scope).1.image;
        if written.as_deref().unwrap_or_default() == typed {
            return;
        }
        let image = (!typed.is_empty()).then(|| typed.to_owned());
        self.change_wallpaper(scope, &Change::Image(image));
    }

    /// Takes the file `path`, picked to browse, as the image of `scope`'s
    /// wallpaper.
    pub(crate) fn pick_image(&mut self, scope: &Scope, path: &Path) {
        self.change_wallpaper(scope, &Change::Image(Some(as_written(path))));
    }

    /// Takes the image away from `scope`'s wallpaper.
    pub(crate) fn clear_image(&mut self, scope: &Scope) {
        self.change_wallpaper(scope, &Change::Image(None));
    }

    /// Has `scope`'s image fill its output as `fit` says.
    pub(crate) fn set_fit(&mut self, scope: &Scope, fit: WallpaperFit) {
        if self.wallpaper_column(scope).1.fit != fit {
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

/// Returns `path` as a setting writes a file: `~/` for the home directory.
fn as_written(path: &Path) -> String {
    std::env::var_os("HOME")
        .and_then(|home| path.strip_prefix(home).ok())
        .map_or_else(
            || path.display().to_string(),
            |rest| format!("~/{}", rest.display()),
        )
}
