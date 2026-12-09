//! The Wallpaper tab: what to choose the wallpaper for (every output or the
//! one selected, on every workspace or one), where the change goes, and what
//! can be set of the wallpaper chosen.

use std::num::NonZeroUsize;
use std::path::{Path, PathBuf};
use std::sync::mpsc;

use eframe::egui::{self, Ui};
use vaht_ipc::{
    Background, Color, ConfigEdit, GradientDirection, Scope, WallpaperChoice, WallpaperFit,
    WorkspaceNumber,
};
use vaht_settings_model::outputs::wallpaper_changes::{self as changes, Change};
use vaht_settings_model::outputs::{OwnWallpaper, WallpaperTarget};

use super::OutputsApp;
use crate::outputs::link::{Command, Link};

/// What the tab calls choosing for every workspace.
const EVERY_WORKSPACE: &str = "All workspaces";

/// The ways an image fills an output, with what the tab calls each.
const FITS: [(WallpaperFit, &str); 5] = [
    (WallpaperFit::Fill, "Fill"),
    (WallpaperFit::Fit, "Fit"),
    (WallpaperFit::Center, "Center"),
    (WallpaperFit::Tile, "Tile"),
    (WallpaperFit::Stretch, "Stretch"),
];

/// The ways a gradient runs, with what the tab calls each.
const DIRECTIONS: [(GradientDirection, &str); 4] = [
    (GradientDirection::Vertical, "Top to bottom"),
    (GradientDirection::Horizontal, "Left to right"),
    (GradientDirection::Diagonal, "Top left to bottom right"),
    (GradientDirection::CrossDiagonal, "Top right to bottom left"),
];

/// What the tab is choosing for, and the image path being picked.
#[derive(Debug, Default)]
pub(super) struct WallpaperChoosing {
    /// Whether the choice is for the output selected alone, not every one.
    is_for_output: bool,
    /// The workspace chosen for, if one is; every one otherwise.
    pub(super) workspace: Option<WorkspaceNumber>,
    /// The image path being typed, while it is; it is made the image when
    /// the field is left.
    path_draft: Option<String>,
    /// The file dialog open, if one is: what it picks arrives here.
    browsing: Option<mpsc::Receiver<Option<PathBuf>>>,
    /// Whether Browse was clicked and the file dialog is yet to open: it opens
    /// as a dialog of this window, which only the frame can say.
    pub(super) wants_to_browse: bool,
}

impl WallpaperChoosing {
    /// Forgets the image path being typed: what it was for changed.
    pub(super) fn forget_draft(&mut self) {
        self.path_draft = None;
    }
}

impl<L: Link> OutputsApp<L> {
    /// Returns what the wallpaper is chosen for.
    fn wallpaper_scope(&self) -> Scope {
        Scope {
            output: self.output.clone().filter(|_| self.wallpaper.is_for_output),
            workspace: self.wallpaper.workspace,
        }
    }

    /// Takes the file the file dialog picked, if it has.
    pub(super) fn take_browsed(&mut self) {
        let Some(browsing) = &self.wallpaper.browsing else {
            return;
        };
        match browsing.try_recv() {
            Ok(picked) => {
                self.wallpaper.browsing = None;
                if let Some(path) = picked {
                    self.change_wallpaper(&Change::Image(Some(Self::as_written(&path))));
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

    /// Has the file dialog open over `window`, if it is not open.
    pub(super) fn browse(&mut self, context: &egui::Context, window: &eframe::Frame) {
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
            Ok(_) => self.wallpaper.browsing = Some(receiver),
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

    /// Makes `change` to the wallpaper chosen for.
    fn change_wallpaper(&mut self, change: &Change) {
        let edit = changes::edit(&self.wallpaper_scope(), change);
        self.edit_wallpapers(vec![edit]);
    }

    /// Draws the Wallpaper tab.
    pub(super) fn wallpaper_tab(&mut self, ui: &mut Ui) {
        self.wallpaper_target(ui);
        let before = self.wallpaper_scope();
        ui.horizontal_wrapped(|ui| {
            ui.label("Change");
            ui.radio_value(&mut self.wallpaper.is_for_output, false, "All outputs");
            if let Some(name) = &self.output {
                ui.radio_value(
                    &mut self.wallpaper.is_for_output,
                    true,
                    format!("{name} only"),
                );
            }
            let on = ui.label("on");
            self.workspace_list(ui).labelled_by(on.id);
        });
        if self.wallpaper_scope() != before {
            self.wallpaper.forget_draft();
        }
        ui.add_space(4.0);
        self.wallpaper_controls(ui);
    }

    /// Draws where a change of wallpaper goes, and the button that gives the
    /// profile wallpapers of its own when it has none.
    fn wallpaper_target(&mut self, ui: &mut Ui) {
        let Some(name) = self
            .window
            .selected_profile()
            .map(|profile| profile.name.clone())
        else {
            ui.weak("Changes here are made to the settings' wallpapers.");
            return;
        };
        match self.window.wallpaper_target() {
            WallpaperTarget::Profile => {
                ui.weak(format!(
                    "Profile \"{name}\" has its own wallpapers: changes here go into it."
                ));
            }
            WallpaperTarget::Settings => {
                ui.horizontal_wrapped(|ui| {
                    ui.weak(format!(
                        "Profile \"{name}\" shows the settings' wallpapers: changes here change \
                         them for every profile without its own."
                    ));
                    if ui
                        .button(format!("Give \"{name}\" its own wallpaper"))
                        .on_hover_text("Starts it with the wallpapers shown")
                        .clicked()
                    {
                        self.window.set_own_wallpaper(OwnWallpaper::AsShown);
                    }
                });
            }
        }
    }

    /// Draws the list of workspaces to choose for.
    fn workspace_list(&mut self, ui: &mut Ui) -> egui::Response {
        let workspaces: Vec<(WorkspaceNumber, String)> = self
            .workspaces
            .iter()
            .filter_map(|workspace| {
                let number = NonZeroUsize::new(workspace.number)?;
                let title = if workspace.name == workspace.number.to_string() {
                    format!("Workspace {}", workspace.number)
                } else {
                    format!("Workspace {} ({})", workspace.number, workspace.name)
                };
                Some((WorkspaceNumber::new(number), title))
            })
            .collect();
        let selected = &mut self.wallpaper.workspace;
        let title = workspaces
            .iter()
            .find(|(number, _)| Some(*number) == *selected)
            .map_or(EVERY_WORKSPACE, |(_, title)| title);
        egui::ComboBox::from_id_salt("wallpaper-workspace")
            .selected_text(title)
            .show_ui(ui, |ui| {
                ui.selectable_value(selected, None, EVERY_WORKSPACE);
                for (number, title) in &workspaces {
                    ui.selectable_value(selected, Some(*number), title);
                }
            })
            .response
    }

    /// Returns what `scope` is called: `DP-2 on workspace 2`.
    fn describe(scope: &Scope) -> String {
        match (&scope.output, scope.workspace) {
            (Some(name), Some(number)) => format!("{name} on workspace {number}"),
            (Some(name), None) => name.clone(),
            (None, Some(number)) => format!("workspace {number}"),
            (None, None) => "all outputs and workspaces".to_owned(),
        }
    }

    /// Draws the wallpaper chosen for, and what can be set of it.
    fn wallpaper_controls(&mut self, ui: &mut Ui) {
        let scope = self.wallpaper_scope();
        let wallpapers = self.window.shown_wallpapers();
        let name = scope.output.clone().unwrap_or_default();
        let (found, shown) = wallpapers.shown_on(&name, scope.workspace);
        let is_own = found == scope;
        if scope != Scope::default() {
            let label = format!("Own wallpaper for {}", Self::describe(&scope));
            let mut is_ticked = is_own;
            ui.checkbox(&mut is_ticked, label);
            if is_ticked != is_own {
                let edits = if is_ticked {
                    changes::give(&scope, &shown, &wallpapers)
                } else {
                    changes::take_away(&scope, &wallpapers)
                };
                self.edit_wallpapers(edits);
            }
            if !is_own {
                ui.weak(format!(
                    "It shows the wallpaper of {}.",
                    Self::describe(&found)
                ));
            }
        }
        ui.add_enabled_ui(is_own, |ui| {
            if let Some(change) = Self::background(ui, shown.background) {
                self.change_wallpaper(&change);
            }
            ui.add_space(8.0);
            if let Some(change) = self.image(ui, &shown) {
                self.change_wallpaper(&change);
            }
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
                egui::ComboBox::from_id_salt("wallpaper-direction")
                    .selected_text(title)
                    .show_ui(ui, |ui| {
                        for (known, title) in DIRECTIONS {
                            ui.selectable_value(&mut picked, known, title);
                        }
                    })
                    .response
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

    /// Draws a button choosing a color, `color` being the one now, and
    /// returns the one chosen.
    fn color_button(ui: &mut Ui, label: &str, color: Color) -> Option<Color> {
        let text = ui.label(label);
        let mut rgb = [color.red, color.green, color.blue];
        let response = ui.color_edit_button_srgb(&mut rgb);
        response.labelled_by(text.id);
        (rgb != [color.red, color.green, color.blue]).then(|| Color::rgb(rgb[0], rgb[1], rgb[2]))
    }

    /// Draws the image's controls, and returns what they change.
    fn image(&mut self, ui: &mut Ui, shown: &WallpaperChoice) -> Option<Change> {
        let mut change = None;
        let written = shown.image.clone().unwrap_or_default();
        ui.horizontal(|ui| {
            let label = ui.label("Image:");
            let draft = self
                .wallpaper
                .path_draft
                .get_or_insert_with(|| written.clone());
            let field = ui
                .add(egui::TextEdit::singleline(draft).desired_width(380.0))
                .labelled_by(label.id);
            if field.lost_focus() {
                if let Some(typed) = self.wallpaper.path_draft.take()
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
            if ui.button("Browse...").clicked() {
                self.wallpaper.wants_to_browse = true;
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
                egui::ComboBox::from_id_salt("wallpaper-fit")
                    .selected_text(title)
                    .show_ui(ui, |ui| {
                        for (known, title) in FITS {
                            ui.selectable_value(&mut picked, known, title);
                        }
                    })
                    .response
                    .labelled_by(label.id)
            });
            if picked != shown.fit {
                change = Some(Change::Fit(picked));
            }
        });
        change
    }
}
