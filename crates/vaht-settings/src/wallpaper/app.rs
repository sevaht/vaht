//! The window itself: the picture of the outputs, the choice of output and
//! workspace under it, what can be set of the wallpaper chosen, and along the
//! bottom the buttons that save and revert.

use std::path::{Path, PathBuf};
use std::sync::mpsc;

use eframe::egui::{self, Ui};
use vaht_ipc::{
    Background, Color, GradientDirection, ProfileEdit, Scope, WallpaperChoice, WallpaperFit,
    WorkspaceNumber,
};
use vaht_settings_model::outputs::Arrangement;

use super::link::{Command, Link, Reading, Update, VahtLink};
use super::picture::{self, Placed};
use super::thumbnails::Thumbnails;
use vaht_settings_model::outputs::wallpaper_changes::{self as changes, Change};

/// The size the window opens at, in points.
const WINDOW_SIZE: [f32; 2] = [760.0, 720.0];

/// What the window calls choosing for every output.
const EVERY_OUTPUT: &str = "All outputs";

/// What the window calls choosing for every workspace.
const EVERY_WORKSPACE: &str = "All workspaces";

/// The ways an image fills an output, with what the window calls each.
const FITS: [(WallpaperFit, &str); 5] = [
    (WallpaperFit::Fill, "Fill"),
    (WallpaperFit::Fit, "Fit"),
    (WallpaperFit::Center, "Center"),
    (WallpaperFit::Tile, "Tile"),
    (WallpaperFit::Stretch, "Stretch"),
];

/// The ways a gradient runs, with what the window calls each.
const DIRECTIONS: [(GradientDirection, &str); 4] = [
    (GradientDirection::Vertical, "Top to bottom"),
    (GradientDirection::Horizontal, "Left to right"),
    (GradientDirection::Diagonal, "Top left to bottom right"),
    (GradientDirection::CrossDiagonal, "Top right to bottom left"),
];

/// How things are with vaht, as the window shows.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Status {
    /// Nothing is wrong.
    Ready,
    /// A change was refused, for this reason.
    Refused(String),
    /// vaht cannot be reached, for this reason.
    Disconnected(String),
}

/// The Wallpaper window.
#[derive(Debug)]
pub struct WallpaperApp<L: Link> {
    /// The line to vaht.
    link: L,
    /// How things are, as vaht last said.
    reading: Reading,
    /// Whether vaht has said anything yet.
    has_read: bool,
    /// What is being chosen for.
    selected: Scope,
    /// The wallpapers painted small.
    thumbnails: Thumbnails,
    /// The image path being typed, if one is; it is sent when the field is
    /// left.
    path_draft: Option<String>,
    /// The file dialog open, if one is: what it picks arrives here.
    browsing: Option<mpsc::Receiver<Option<PathBuf>>>,
    /// Whether Browse was clicked and the file dialog is yet to open: it opens
    /// as a dialog of this window, which only the frame can say.
    wants_to_browse: bool,
    /// How things are with vaht.
    status: Status,
}

impl WallpaperApp<VahtLink> {
    /// Opens the window on the vaht this runs under, and runs until it is
    /// closed.
    ///
    /// # Errors
    ///
    /// Returns why vaht cannot be reached, or the window cannot open.
    pub fn run() -> anyhow::Result<()> {
        let options = eframe::NativeOptions {
            viewport: egui::ViewportBuilder::default()
                .with_title("Wallpaper")
                .with_app_id("vaht-wallpaper")
                .with_inner_size(WINDOW_SIZE),
            ..eframe::NativeOptions::default()
        };
        eframe::run_native(
            "Wallpaper",
            options,
            Box::new(|creation| {
                crate::fonts::install(&creation.egui_ctx);
                let context = creation.egui_ctx.clone();
                let link = VahtLink::connect({
                    let context = context.clone();
                    move || context.request_repaint()
                })
                .map_err(|error| format!("vaht cannot be reached: {error}"))?;
                link.send(Command::Reload);
                Ok(Box::new(Self::new(link, context)))
            }),
        )
        .map_err(|error| anyhow::anyhow!("the Wallpaper window failed: {error}"))
    }
}

impl<L: Link> WallpaperApp<L> {
    /// Returns a window on `link`, which has not told it anything yet,
    /// drawing in `context`.
    pub fn new(link: L, context: egui::Context) -> Self {
        Self {
            link,
            reading: Reading::default(),
            has_read: false,
            selected: Scope::default(),
            thumbnails: Thumbnails::new(context),
            path_draft: None,
            browsing: None,
            wants_to_browse: false,
            status: Status::Ready,
        }
    }

    /// Takes what vaht has sent.
    fn take_updates(&mut self) {
        while let Some(update) = self.link.receive() {
            match update {
                Update::Reading(reading) => {
                    self.reading = *reading;
                    self.has_read = true;
                    if !matches!(self.status, Status::Disconnected(_)) {
                        self.status = Status::Ready;
                    }
                }
                Update::Refused(message) => self.status = Status::Refused(message),
                Update::Saved => self.status = Status::Ready,
                Update::Disconnected(message) => self.status = Status::Disconnected(message),
            }
        }
    }

    /// Takes the file the file dialog picked, if it has.
    fn take_browsed(&mut self) {
        let Some(browsing) = &self.browsing else {
            return;
        };
        match browsing.try_recv() {
            Ok(picked) => {
                self.browsing = None;
                if let Some(path) = picked {
                    self.change(&Change::Image(Some(Self::as_written(&path))));
                }
            }
            Err(mpsc::TryRecvError::Empty) => {}
            Err(mpsc::TryRecvError::Disconnected) => self.browsing = None,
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
    fn browse(&mut self, context: &egui::Context, window: &eframe::Frame) {
        if self.browsing.is_some() {
            return;
        }
        let dialog = rfd::FileDialog::new().set_parent(window);
        let (sender, receiver) = mpsc::channel();
        let context = context.clone();
        let spawned = std::thread::Builder::new()
            .name("vaht-wallpaper browse".to_owned())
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
            Ok(_) => self.browsing = Some(receiver),
            Err(error) => {
                self.status = Status::Refused(format!("the file dialog cannot open: {error}"));
            }
        }
    }

    /// Sends vaht `command`.
    fn send(&mut self, command: Command) {
        if self.status != Status::Ready {
            self.status = Status::Ready;
        }
        self.link.send(command);
    }

    /// Makes `change` to the wallpaper chosen for.
    fn change(&mut self, change: &Change) {
        let edit = changes::edit(&self.selected, change);
        self.send(Command::Edit(vec![edit]));
    }

    /// Draws the window in `ui`, after taking what vaht has sent.
    pub fn show(&mut self, ui: &mut Ui) {
        self.take_updates();
        self.take_browsed();
        if let Status::Disconnected(why) = &self.status {
            ui.heading("vaht cannot be reached");
            ui.label(why);
            return;
        }
        if !self.has_read {
            ui.label("Reading the wallpapers...");
            return;
        }
        egui::Panel::bottom("actions").show(ui, |ui| self.actions(ui));
        egui::CentralPanel::default().show(ui, |ui| {
            egui::ScrollArea::vertical()
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    self.outputs(ui);
                    ui.separator();
                    self.wallpaper(ui);
                });
        });
    }

    /// Returns what the output `connector` shows on `workspace`.
    fn shown(&self, connector: &str, workspace: Option<WorkspaceNumber>) -> WallpaperChoice {
        self.reading.wallpapers.shown_on(connector, workspace).1
    }

    /// Returns the workspace whose wallpapers the picture shows: the one
    /// chosen for, or the one in view.
    fn pictured_workspace(&self) -> Option<WorkspaceNumber> {
        self.selected.workspace.or_else(|| {
            self.reading
                .workspaces
                .iter()
                .find(|workspace| workspace.is_current)
                .and_then(|workspace| std::num::NonZeroUsize::new(workspace.number))
                .map(WorkspaceNumber::new)
        })
    }

    /// Returns each output that is on, placed in the layout, with the
    /// wallpaper it shows.
    fn placed(&self) -> Vec<Placed> {
        let workspace = self.pictured_workspace();
        Arrangement::of(&self.reading.outputs)
            .outputs()
            .iter()
            .filter(|output| output.setup.is_enabled)
            .map(|output| {
                let [left, top] = output.setup.position;
                let [width, height] = output.size();
                #[expect(
                    clippy::cast_precision_loss,
                    reason = "a layout's coordinates are small numbers"
                )]
                let layout = egui::Rect::from_min_size(
                    egui::Pos2::new(left as f32, top as f32),
                    egui::Vec2::new(width as f32, height as f32),
                );
                let pixels = |logical: i32| {
                    #[expect(
                        clippy::cast_possible_truncation,
                        clippy::cast_sign_loss,
                        reason = "an output is far below u32::MAX pixels across"
                    )]
                    let pixels = (f64::from(logical) * output.setup.scale).round().max(1.0) as u32;
                    pixels
                };
                Placed {
                    connector: output.connector().to_owned(),
                    layout,
                    pixels: [pixels(width), pixels(height)],
                    choice: self.shown(output.connector(), workspace),
                }
            })
            .collect()
    }

    /// Draws the picture of the outputs and the choice of what to change the
    /// wallpaper of.
    fn outputs(&mut self, ui: &mut Ui) {
        let placed = self.placed();
        let clicked = picture::show(
            ui,
            &placed,
            self.selected.output.as_deref(),
            &mut self.thumbnails,
            &self.reading.directory,
        );
        if let Some(connector) = clicked {
            self.selected.output = Some(connector);
            self.path_draft = None;
        }
        let before = self.selected.clone();
        ui.horizontal_wrapped(|ui| {
            ui.label("Change the wallpaper of");
            ui.selectable_value(&mut self.selected.output, None, EVERY_OUTPUT);
            if let Some(connector) = self.selected.output.clone() {
                ui.selectable_value(
                    &mut self.selected.output,
                    Some(connector.clone()),
                    connector,
                );
            }
            let on = ui.label("on");
            self.workspace_list(ui).labelled_by(on.id);
        });
        if self.selected != before {
            self.path_draft = None;
        }
    }

    /// Draws the list of workspaces to choose for.
    fn workspace_list(&mut self, ui: &mut Ui) -> egui::Response {
        let workspaces: Vec<(WorkspaceNumber, String)> = self
            .reading
            .workspaces
            .iter()
            .filter_map(|workspace| {
                let number = std::num::NonZeroUsize::new(workspace.number)?;
                let title = if workspace.name == workspace.number.to_string() {
                    format!("Workspace {}", workspace.number)
                } else {
                    format!("Workspace {} ({})", workspace.number, workspace.name)
                };
                Some((WorkspaceNumber::new(number), title))
            })
            .collect();
        let selected = &mut self.selected.workspace;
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

    /// Returns what the choice is called: `DP-2 on workspace 2`.
    fn describe(scope: &Scope) -> String {
        match (&scope.output, scope.workspace) {
            (Some(connector), Some(number)) => format!("{connector} on workspace {number}"),
            (Some(connector), None) => connector.clone(),
            (None, Some(number)) => format!("workspace {number}"),
            (None, None) => "all outputs and workspaces".to_owned(),
        }
    }

    /// Draws the wallpaper chosen for, and what can be set of it.
    fn wallpaper(&mut self, ui: &mut Ui) {
        let connector = self.selected.output.clone().unwrap_or_default();
        let (found, shown) = self
            .reading
            .wallpapers
            .shown_on(&connector, self.selected.workspace);
        let is_own = found == self.selected;
        if self.selected != Scope::default() {
            let label = format!("Own wallpaper for {}", Self::describe(&self.selected));
            let mut is_ticked = is_own;
            ui.checkbox(&mut is_ticked, label);
            if is_ticked != is_own {
                let edits = if is_ticked {
                    changes::give(&self.selected, &shown, &self.reading.wallpapers)
                } else {
                    changes::take_away(&self.selected, &self.reading.wallpapers)
                };
                self.send(Command::Edit(edits));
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
                self.change(&change);
            }
            ui.add_space(8.0);
            if let Some(change) = self.image(ui, &shown) {
                self.change(&change);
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
            let draft = self.path_draft.get_or_insert_with(|| written.clone());
            let field = ui
                .add(egui::TextEdit::singleline(draft).desired_width(380.0))
                .labelled_by(label.id);
            if field.lost_focus()
                && let Some(typed) = self.path_draft.take()
                && typed != written
            {
                let typed = typed.trim().to_owned();
                change = Some(Change::Image((!typed.is_empty()).then_some(typed)));
            }
            if ui.button("Browse...").clicked() {
                self.wants_to_browse = true;
            }
            if ui
                .add_enabled(shown.image.is_some(), egui::Button::new("Clear"))
                .clicked()
            {
                self.path_draft = None;
                change = Some(Change::Image(None));
            }
        });
        if shown.image.is_some()
            && shown
                .image_path(&self.reading.directory)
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

    /// Draws the buttons along the bottom, and what to know before them.
    fn actions(&mut self, ui: &mut Ui) {
        match &self.status {
            Status::Refused(message) => {
                ui.colored_label(ui.visuals().error_fg_color, message);
            }
            Status::Ready | Status::Disconnected(_) => {}
        }
        if let Some(profile) = self.reading.profile.clone() {
            ui.weak(format!(
                "The output profile \"{profile}\" sets the wallpapers while it is in use, so \
                 changes here last only until it is left, unless they are saved into it."
            ));
            if ui
                .button(format!("Save into profile \"{profile}\""))
                .on_hover_text("Makes the profile carry the wallpapers shown here")
                .clicked()
            {
                self.send(Command::EditProfile(ProfileEdit::SetWallpaper {
                    name: profile,
                    wallpaper: Box::new(self.reading.wallpapers.clone()),
                }));
            }
        }
        ui.horizontal(|ui| {
            let has_changes = self.reading.has_changes;
            if ui
                .add_enabled(has_changes, egui::Button::new("Save"))
                .on_hover_text("Writes the changes into settings.toml")
                .clicked()
            {
                self.send(Command::Save);
            }
            if ui
                .add_enabled(has_changes, egui::Button::new("Revert"))
                .on_hover_text("Puts the wallpapers back to what settings.toml says")
                .clicked()
            {
                self.thumbnails.forget();
                self.send(Command::Revert);
            }
            if has_changes {
                ui.weak("There are changes not saved.");
            }
        });
    }
}

impl<L: Link> eframe::App for WallpaperApp<L> {
    fn ui(&mut self, ui: &mut Ui, frame: &mut eframe::Frame) {
        self.show(ui);
        if std::mem::take(&mut self.wants_to_browse) {
            self.browse(&ui.ctx().clone(), frame);
        }
    }
}

#[cfg(test)]
mod tests;
