//! The Wallpaper tab.
//!
//! It has where a change goes, the workspace chosen, and side by side the
//! Default wallpaper and the selected output's. Each shows what can be set of
//! it, or what it shows without its own.

use std::path::{Path, PathBuf};
use std::sync::mpsc;

use eframe::egui::{self, Ui};
use vaht_ipc::{
    Background, Color, ConfigEdit, GradientDirection, Scope, Scoped, WallpaperChoice, WallpaperFit,
    Wallpapers,
};
use vaht_settings_model::outputs::Part;
use vaht_settings_model::outputs::scoped::{self, ColumnState, ScopeColumns};
use vaht_settings_model::outputs::wallpaper_changes::{self as changes, Change};

use super::OutputsApp;
use super::scoped::COLUMNS_SPACE;
use crate::keyboard::ListItems;
use crate::outputs::link::{Command, Link};

/// The ways an image fills an output, with what the tab calls each.
const FITS: [(WallpaperFit, &str); 5] = [
    (WallpaperFit::Fill, "Fill"),
    (WallpaperFit::Fit, "Fit"),
    (WallpaperFit::Center, "Center"),
    (WallpaperFit::Tile, "Tile"),
    (WallpaperFit::Stretch, "Stretch"),
];

/// How wide the field a color is typed in is, in points.
const COLOR_FIELD_WIDTH: f32 = 70.0;

/// The ways a gradient runs, with what the tab calls each.
const DIRECTIONS: [(GradientDirection, &str); 4] = [
    (GradientDirection::Vertical, "Top to bottom"),
    (GradientDirection::Horizontal, "Left to right"),
    (GradientDirection::Diagonal, "Top left to bottom right"),
    (GradientDirection::CrossDiagonal, "Top right to bottom left"),
];

/// The image path being typed and the file dialog, for the wallpaper of a
/// scope.
#[derive(Debug, Default)]
pub(super) struct WallpaperChoosing {
    /// The image path being typed, while it is: it is made the image when
    /// the field is left.
    path_draft: Option<PathDraft>,
    /// The file dialog open, if one is.
    browsing: Option<Browsing>,
    /// The scope Browse was clicked for, while the file dialog is yet to open.
    ///
    /// It opens as a dialog of this window, which only the frame can say.
    pub(super) wants_to_browse: Option<Scope>,
}

/// An image path being typed.
#[derive(Debug)]
struct PathDraft {
    /// The scope whose image it is.
    scope: Scope,
    /// What is typed so far.
    text: String,
}

/// The file dialog, open to choose an image.
#[derive(Debug)]
struct Browsing {
    /// The scope it chooses for.
    scope: Scope,
    /// Where what it picks arrives: a file, or none when it is closed.
    picked: mpsc::Receiver<Option<PathBuf>>,
}

impl WallpaperChoosing {
    /// Forgets the image path being typed: what it was for changed.
    pub(super) fn forget_draft(&mut self) {
        self.path_draft = None;
    }
}

impl<L: Link> OutputsApp<L> {
    /// Takes the file the file dialog picked, if it has.
    pub(super) fn take_browsed(&mut self) {
        let Some(browsing) = &self.wallpaper.browsing else {
            return;
        };
        match browsing.picked.try_recv() {
            Ok(picked) => {
                let scope = browsing.scope.clone();
                self.wallpaper.browsing = None;
                if let Some(path) = picked {
                    self.change_wallpaper(&scope, &Change::Image(Some(Self::as_written(&path))));
                }
            }
            Err(mpsc::TryRecvError::Empty) => {}
            Err(mpsc::TryRecvError::Disconnected) => self.wallpaper.browsing = None,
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

    /// Has the file dialog open over `window`, choosing for `scope`, if it is
    /// not open.
    pub(super) fn browse(&mut self, context: &egui::Context, window: &eframe::Frame, scope: Scope) {
        if self.wallpaper.browsing.is_some() {
            return;
        }
        let dialog = rfd::FileDialog::new().set_parent(window);
        let (sender, receiver) = mpsc::channel();
        let context = context.clone();
        let spawned = std::thread::Builder::new()
            .name("vaht-outputs browse".to_owned())
            .spawn(move || {
                let picked = dialog
                    .set_title("Choose a wallpaper image")
                    .add_filter(
                        "Images",
                        &[
                            "png", "jpg", "jpeg", "gif", "webp", "bmp", "tif", "tiff", "tga",
                            "qoi", "ico", "pnm", "ppm",
                        ],
                    )
                    .pick_file();
                if sender.send(picked).is_ok() {
                    context.request_repaint();
                }
            });
        match spawned {
            Ok(_) => {
                self.wallpaper.browsing = Some(Browsing {
                    scope,
                    picked: receiver,
                });
            }
            Err(error) => self.problem = Some(format!("the file dialog cannot open: {error}")),
        }
    }

    /// Makes `edits` to the wallpapers shown: into the profile not in use,
    /// which the window keeps, or by vaht.
    fn edit_wallpapers(&mut self, edits: Vec<ConfigEdit>) {
        match self.window.edit_wallpapers(edits) {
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

    /// Draws the Wallpaper tab.
    pub(super) fn wallpaper_tab(&mut self, ui: &mut Ui) {
        self.target_note(ui, Part::Wallpaper);
        let wallpapers = self.window.shown_wallpapers();
        self.workspace_row(ui, &wallpapers.workspaces_with_own());
        let columns = ScopeColumns::of(self.output.as_deref(), self.scoped_workspace);
        ui.add_space(COLUMNS_SPACE);
        ui.columns(2, |halves| {
            for (half, scope) in halves.iter_mut().zip(columns.scopes()) {
                self.wallpaper_column(half, scope, &wallpapers);
            }
        });
        self.also_set_row(ui, &columns.also_set(&wallpapers));
    }

    /// Draws the wallpaper of `scope` among `wallpapers`.
    ///
    /// It shows its name, whether it has its own or which it shows, and what
    /// can be set of it.
    fn wallpaper_column(&mut self, ui: &mut Ui, scope: &Scope, wallpapers: &Wallpapers) {
        ui.push_id(scoped::scope_name(scope), |ui| {
            let state = ColumnState::of(wallpapers, scope);
            let connector = scope.output.as_deref().unwrap_or_default();
            let shown = wallpapers.shown_on(connector, scope.workspace).choice;
            if let Some(is_own) = Self::column_head(ui, scope, &state, "Own wallpaper") {
                let edits = if is_own {
                    changes::give(scope, &shown, wallpapers)
                } else {
                    changes::take_away(scope, wallpapers)
                };
                self.edit_wallpapers(edits);
            }
            ui.add_enabled_ui(state == ColumnState::Own, |ui| {
                if let Some(change) = Self::background(ui, shown.background) {
                    self.change_wallpaper(scope, &change);
                }
                ui.add_space(8.0);
                if let Some(change) = self.image(ui, scope, &shown) {
                    self.change_wallpaper(scope, &change);
                }
            });
        });
    }

    /// Draws the background's controls, and returns what they change.
    fn background(ui: &mut Ui, background: Background) -> Option<Change> {
        let mut changed = None;
        let is_gradient = matches!(background, Background::Gradient { .. });
        ui.horizontal(|ui| {
            ui.label("Background:");
            let first = match background {
                Background::Solid(color) | Background::Gradient { from: color, .. } => color,
            };
            if ui.radio(!is_gradient, "Solid").clicked() && is_gradient {
                changed = Some(Background::Solid(first));
            }
            if ui.radio(is_gradient, "Gradient").clicked() && !is_gradient {
                changed = Some(Background::Gradient {
                    direction: GradientDirection::Vertical,
                    from: first,
                    to: Color::BLACK,
                });
            }
        });
        ui.horizontal(|ui| match background {
            Background::Solid(color) => {
                if let Some(color) = Self::color_button(ui, "Color", color) {
                    changed = Some(Background::Solid(color));
                }
            }
            Background::Gradient {
                direction,
                from,
                to,
            } => {
                if let Some(from) = Self::color_button(ui, "From", from) {
                    changed = Some(Background::Gradient {
                        direction,
                        from,
                        to,
                    });
                }
                if let Some(to) = Self::color_button(ui, "To", to) {
                    changed = Some(Background::Gradient {
                        direction,
                        from,
                        to,
                    });
                }
                let label = ui.label("Direction");
                let mut picked = direction;
                let title = DIRECTIONS
                    .iter()
                    .find(|(known, _)| *known == direction)
                    .map_or("", |(_, title)| title);
                ListItems::drop_down(
                    ui,
                    egui::ComboBox::from_id_salt("wallpaper-direction").selected_text(title),
                    |ui, items| {
                        for (known, title) in DIRECTIONS {
                            items.value(ui, &mut picked, known, title);
                        }
                    },
                )
                .labelled_by(label.id);
                if picked != direction {
                    changed = Some(Background::Gradient {
                        direction: picked,
                        from,
                        to,
                    });
                }
            }
        });
        changed.map(Change::Background)
    }

    /// Draws a button choosing a color, `color` being the one now, and a field
    /// to type it in.
    ///
    /// The button's picker takes a pointer.
    ///
    /// Returns the one chosen.
    fn color_button(ui: &mut Ui, label: &str, color: Color) -> Option<Color> {
        let text = ui.label(label);
        let mut rgb = [color.red, color.green, color.blue];
        let response = ui.color_edit_button_srgb(&mut rgb);
        response.labelled_by(text.id);
        let picked = (rgb != [color.red, color.green, color.blue])
            .then(|| Color::rgb(rgb[0], rgb[1], rgb[2]));
        Self::color_field(ui, label, text.id, color).or(picked)
    }

    /// Draws the field `color` is typed in, named by `label`.
    ///
    /// It returns the color typed once the field is left: `#rrggbb`, or a
    /// color's name. What is no color changes nothing.
    fn color_field(ui: &mut Ui, label: &str, named_by: egui::Id, color: Color) -> Option<Color> {
        let key = ui.scope_id().with(("color typed", label));
        let mut typed: String = ui
            .data(|data| data.get_temp(key))
            .unwrap_or_else(|| color.to_string());
        let field = ui
            .add(egui::TextEdit::singleline(&mut typed).desired_width(COLOR_FIELD_WIDTH))
            .labelled_by(named_by);
        if field.has_focus() {
            ui.data_mut(|data| data.insert_temp(key, typed));
            return None;
        }
        ui.data_mut(|data| data.remove::<String>(key));
        let is_cancelled = ui.input(|input| input.key_pressed(egui::Key::Escape));
        (field.lost_focus() && !is_cancelled)
            .then(|| typed.trim().parse::<Color>().ok())
            .flatten()
            .filter(|typed| *typed != color)
    }

    /// Draws the image's controls for `scope`, `shown` being its wallpaper,
    /// and returns what they change.
    fn image(&mut self, ui: &mut Ui, scope: &Scope, shown: &WallpaperChoice) -> Option<Change> {
        let mut change = None;
        let written = shown.image.clone().unwrap_or_default();
        let label = ui.label("Image:");
        let is_mine = |choosing: &WallpaperChoosing| {
            choosing
                .path_draft
                .as_ref()
                .is_none_or(|draft| draft.scope == *scope)
        };
        // While the other column's path is being typed, this one's field
        // shows its wallpaper's.
        let mut shown_path = written.clone();
        let draft = if is_mine(&self.wallpaper) {
            &mut self
                .wallpaper
                .path_draft
                .get_or_insert_with(|| PathDraft {
                    scope: scope.clone(),
                    text: written.clone(),
                })
                .text
        } else {
            &mut shown_path
        };
        let field = ui
            .add(egui::TextEdit::singleline(draft).desired_width(f32::INFINITY))
            .labelled_by(label.id);
        if is_mine(&self.wallpaper) {
            if field.lost_focus() {
                if let Some(PathDraft { text: typed, .. }) = self.wallpaper.path_draft.take()
                    && typed != written
                {
                    let typed = typed.trim().to_owned();
                    change = Some(Change::Image((!typed.is_empty()).then_some(typed)));
                }
            } else if !field.has_focus() {
                // Only a path being typed is kept: else the field follows
                // the wallpaper shown.
                self.wallpaper.path_draft = None;
            }
        }
        ui.horizontal(|ui| {
            if ui.button("Browse...").clicked() {
                self.wallpaper.wants_to_browse = Some(scope.clone());
            }
            if ui
                .add_enabled(shown.image.is_some(), egui::Button::new("Clear"))
                .clicked()
            {
                self.wallpaper.forget_draft();
                change = Some(Change::Image(None));
            }
        });
        if shown.image.is_some()
            && shown
                .image_path(&self.directory)
                .is_none_or(|path| !path.exists())
        {
            ui.colored_label(ui.visuals().error_fg_color, "There is no such file.");
        }
        ui.horizontal(|ui| {
            let label = ui.label("Fit:");
            let title = FITS
                .iter()
                .find(|(known, _)| *known == shown.fit)
                .map_or("", |(_, title)| title);
            let mut picked = shown.fit;
            ui.add_enabled_ui(shown.image.is_some(), |ui| {
                ListItems::drop_down(
                    ui,
                    egui::ComboBox::from_id_salt("wallpaper-fit").selected_text(title),
                    |ui, items| {
                        for (known, title) in FITS {
                            items.value(ui, &mut picked, known, title);
                        }
                    },
                )
                .labelled_by(label.id)
            });
            if picked != shown.fit {
                change = Some(Change::Fit(picked));
            }
        });
        change
    }
}
