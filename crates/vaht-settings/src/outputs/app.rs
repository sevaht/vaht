//! The Output settings window itself.
//!
//! Along the top is the profile being edited. Then come the picture of the
//! outputs with their wallpapers, and tabs of what can be set of the output
//! selected, of the style, of the wallpapers, of the interface settings and of
//! the profile. Along the bottom are the buttons that apply, save and revert.

use std::collections::{BTreeMap, HashMap};
use std::num::NonZeroUsize;
use std::path::PathBuf;
use std::time::{Duration, Instant};

use eframe::egui::{self, Ui};
use vaht_audio::Sink;
use vaht_ipc::{ProfileEdit, Scoped, WorkspaceDescription, WorkspaceNumber};
use vaht_settings_model::Form;
use vaht_settings_model::outputs::style_option_lists::StyleOptionLists;
use vaht_settings_model::outputs::{NewSettings, OutputsWindow};

use super::canvas::{self, Canvas, Face, Gesture};
use super::link::{Command, Link, Update, VahtLink};
use super::thumbnails::Thumbnails;
use crate::controls::Drafts;
use closing::Closing;
use taskbar_buttons::ButtonEditing;
use wallpaper_tab::WallpaperChoosing;

mod actions;
mod closing;
mod interface_tab;
mod layout_tab;
mod profile_tab;
mod scoped;
mod style_tab;
mod taskbar_buttons;
mod top_bar;
mod wallpaper_tab;

/// The room between the question to keep and its buttons, in points.
const PROMPT_GAP: f32 = 8.0;

/// The size the window opens at, in points.
const WINDOW_SIZE: [f32; 2] = [920.0, 800.0];

/// A name being typed.
#[derive(Debug, Clone)]
enum Naming {
    /// For a new profile: of the outputs shown with their settings, or with
    /// default ones.
    New(String, NewSettings),
    /// For the selected one.
    Rename(String),
}

/// What the tabs under the picture show.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
enum Tab {
    /// The layout: how the output selected is set up, as the picture
    /// arranges them all.
    #[default]
    Layout,
    /// The style.
    Style,
    /// The wallpapers.
    Wallpaper,
    /// The interface settings.
    Interface,
    /// What the profile says besides its layout.
    Profile,
}

impl Tab {
    /// Every tab, in the order shown.
    const ALL: [Self; 5] = [
        Self::Layout,
        Self::Style,
        Self::Wallpaper,
        Self::Interface,
        Self::Profile,
    ];

    /// Returns what the tab says.
    const fn title(self) -> &'static str {
        match self {
            Self::Layout => "Layout",
            Self::Style => "Style",
            Self::Wallpaper => "Wallpaper",
            Self::Interface => "Interface",
            Self::Profile => "Profile",
        }
    }

    /// Returns the tab `steps` after this one, going round.
    fn after(self, steps: usize) -> Self {
        let at = Self::ALL.iter().position(|tab| *tab == self).unwrap_or(0);
        Self::ALL[(at + steps) % Self::ALL.len()]
    }
}

/// How long the window waits, before its first frame, for vaht to say how
/// things are.
///
/// Long enough for an answer, too short to be felt.
const FIRST_READING_WAIT: Duration = Duration::from_millis(100);

/// The Output settings window.
#[derive(Debug)]
pub struct OutputsApp<L: Link> {
    /// The line to vaht.
    link: L,
    /// What is shown and what is changed.
    window: OutputsWindow,
    /// The picture of the outputs.
    canvas: Canvas,
    /// The output selected, by the name it is arranged under.
    output: Option<String>,
    /// The tab shown.
    tab: Tab,
    /// The audio sinks there are.
    sinks: Vec<Sink>,
    /// The styles that can be chosen.
    styles: Vec<String>,
    /// The options of each style vaht has said.
    style_options: StyleOptionLists,
    /// The workspaces, whose wallpapers can be chosen.
    workspaces: Vec<WorkspaceDescription>,
    /// Where vaht's configuration is, which a relative image path is from.
    directory: PathBuf,
    /// The workspace the Wallpaper tab's columns are for; none for every one.
    scoped_workspace: Option<WorkspaceNumber>,
    /// The Wallpaper tab's image path being typed, and its file dialog.
    wallpaper: WallpaperChoosing,
    /// The wallpapers painted small.
    thumbnails: Thumbnails,
    /// The name being typed, if one is.
    naming: Option<Naming>,
    /// Whether Delete was pressed and waits to be meant.
    is_deleting: bool,
    /// Where closing the window with changes not saved is.
    closing: Closing,
    /// The settings as vaht describes them, which the Interface tab draws
    /// its controls from; none until vaht has said.
    form: Option<Form>,
    /// The settings' schema, as vaht said it.
    schema: Option<serde_json::Value>,
    /// The Interface tab's values being typed.
    drafts: Drafts,
    /// The taskbar buttons of the user's own, as the settings say them.
    buttons: BTreeMap<String, serde_json::Value>,
    /// The buttons vaht describes itself, as it does.
    built_in_buttons: BTreeMap<String, serde_json::Value>,
    /// The names of the menus there are.
    menu_names: Vec<String>,
    /// The taskbar button being added or changed.
    button: Option<ButtonEditing>,
    /// What went wrong last, if anything did.
    problem: Option<String>,
}

impl OutputsApp<VahtLink> {
    /// Opens the window on the vaht this runs under, and runs until it is
    /// closed.
    ///
    /// # Errors
    ///
    /// Returns why vaht cannot be reached, or the window cannot open.
    pub fn run() -> anyhow::Result<()> {
        let options = eframe::NativeOptions {
            viewport: egui::ViewportBuilder::default()
                .with_title("vaht Output Settings")
                .with_app_id("vaht-outputs")
                .with_inner_size(WINDOW_SIZE),
            ..eframe::NativeOptions::default()
        };
        eframe::run_native(
            "vaht Output Settings",
            options,
            Box::new(|creation| {
                crate::fonts::install(&creation.egui_ctx);
                crate::egui_appearance::follow(&creation.egui_ctx);
                let context = creation.egui_ctx.clone();
                let link = VahtLink::connect({
                    let context = context.clone();
                    move || context.request_repaint()
                })
                .map_err(|error| format!("vaht cannot be reached: {error}"))?;
                link.send(Command::Reload);
                let mut window = Self::new(link, context);
                window.prepare(Instant::now() + FIRST_READING_WAIT);
                Ok(Box::new(window))
            }),
        )
        .map_err(|error| anyhow::anyhow!("the Output settings window failed: {error}"))
    }

    /// Waits for how things are, and the wallpaper previews that come first.
    ///
    /// The first frame then shows them; past `deadline` they arrive as they
    /// can.
    fn prepare(&mut self, deadline: Instant) {
        while let Some(update) = self.link.wait(deadline) {
            let is_reading = matches!(update, Update::Reading(_));
            self.take(update);
            if is_reading {
                break;
            }
        }
    }
}

impl<L: Link> OutputsApp<L> {
    /// Returns a window on `link`, which has not told it anything yet,
    /// drawing in `context`.
    pub fn new(link: L, context: egui::Context) -> Self {
        Self {
            link,
            window: OutputsWindow::default(),
            canvas: Canvas::default(),
            output: None,
            tab: Tab::default(),
            sinks: Vec::new(),
            styles: Vec::new(),
            style_options: StyleOptionLists::default(),
            workspaces: Vec::new(),
            directory: PathBuf::new(),
            scoped_workspace: None,
            wallpaper: WallpaperChoosing::default(),
            thumbnails: Thumbnails::new(context),
            naming: None,
            is_deleting: false,
            closing: Closing::Not,
            form: None,
            schema: None,
            drafts: Drafts::default(),
            buttons: BTreeMap::new(),
            built_in_buttons: BTreeMap::new(),
            menu_names: Vec::new(),
            button: None,
            problem: None,
        }
    }

    /// Takes what vaht has sent.
    fn take_updates(&mut self) {
        while let Some(update) = self.link.receive() {
            self.take(update);
        }
    }

    /// Takes one thing vaht has sent.
    fn take(&mut self, update: Update) {
        match update {
            Update::Previews(previews) => {
                for preview in previews {
                    self.thumbnails
                        .offer(preview.wallpaper, preview.output_pixels, preview.image);
                }
            }
            Update::Schema(schema) => {
                self.schema = Some(schema);
                self.build_form();
            }
            Update::Reading(reading) => {
                let reading = *reading;
                self.styles = reading.styles;
                self.workspaces = reading.workspaces;
                self.directory = reading.directory;
                self.built_in_buttons = reading.built_in_buttons;
                self.read_buttons(reading.buttons, reading.menus);
                self.window.read_settings(reading.settings);
                self.read_style_options_again();
                self.window.read_outputs(&reading.outputs);
                self.window.read_profiles(reading.profiles);
                match reading.sinks {
                    Ok(sinks) => self.sinks = sinks,
                    Err(why) => self.problem = Some(why),
                }
            }
            Update::Tried => self.window.tried(Instant::now()),
            Update::StyleOptions(style, options) => self.style_options.read(style, options),
            Update::Completions { line, names } => {
                if let Some(button) = &mut self.button {
                    button.completions(&line, &names);
                }
            }
            Update::Refused(why) | Update::Disconnected(why) => {
                self.closing.refused(&why);
                match &mut self.button {
                    Some(button) if button.is_sent() => button.refused(why),
                    _ => self.problem = Some(why),
                }
            }
        }
    }

    /// Builds the settings form from the schema, offering as widgets only the
    /// taskbar buttons there are.
    fn build_form(&mut self) {
        let Some(schema) = &self.schema else {
            return;
        };
        let mut schema = schema.clone();
        let names: Vec<&str> = self.buttons.keys().map(String::as_str).collect();
        vaht_settings_model::outputs::taskbar_buttons::offer_buttons(&mut schema, &names);
        match Form::from_schema(&schema) {
            Ok(form) => self.form = Some(form),
            Err(error) => self.problem = Some(format!("the settings cannot be shown: {error}")),
        }
    }

    /// Takes the buttons and menus vaht said; a button edit that was sent
    /// and not refused is done.
    fn read_buttons(&mut self, buttons: BTreeMap<String, serde_json::Value>, menus: Vec<String>) {
        let is_new_list = self.buttons.keys().ne(buttons.keys());
        self.buttons = buttons;
        self.menu_names = menus;
        if is_new_list {
            self.build_form();
        }
        if self.button.as_ref().is_some_and(ButtonEditing::is_sent) {
            self.button = None;
        }
    }

    /// Keeps an output selected: the one selected while it is shown, else the
    /// primary one.
    fn follow_selection(&mut self) {
        let arrangement = self.window.arrangement();
        if self
            .output
            .as_deref()
            .is_none_or(|name| arrangement.output(name).is_none())
        {
            self.output = arrangement
                .outputs()
                .iter()
                .find(|output| output.setup.is_primary)
                .or_else(|| arrangement.outputs().first())
                .map(|output| output.connector().to_owned());
        }
    }

    /// Sends `command`, forgetting the last problem.
    fn send(&mut self, command: Command) {
        self.problem = None;
        self.link.send(command);
    }

    /// Sends the edit `edit`, if there is one.
    fn edit(&mut self, edit: Option<ProfileEdit>) {
        if let Some(edit) = edit {
            self.send(Command::Edit(Box::new(edit)));
        }
    }

    /// Closes on Ctrl+W, and goes to another tab on Ctrl+Tab and the like.
    fn take_shortcuts(&mut self, ui: &Ui) {
        crate::keyboard::close_on_shortcut(ui);
        if let Some(steps) = crate::keyboard::tab_steps(ui, Tab::ALL.len()) {
            self.tab = self.tab.after(steps);
        }
    }

    /// Draws the window in `ui`, after taking what vaht has sent.
    pub fn show(&mut self, ui: &mut Ui) {
        self.take_updates();
        self.take_browsed();
        self.follow_selection();
        self.take_shortcuts(ui);
        crate::keyboard::follow_clicks(ui);
        crate::keyboard::step_by_arrows(ui);
        egui::Panel::top("profile").show(ui, |ui| self.top_bar(ui));
        egui::Panel::bottom("actions").show(ui, |ui| self.actions(ui));
        egui::CentralPanel::default().show(ui, |ui| {
            egui::ScrollArea::vertical()
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    crate::keyboard::keep_focus_in_view(ui);
                    self.picture(ui);
                    ui.horizontal(|ui| {
                        for tab in Tab::ALL {
                            ui.selectable_value(&mut self.tab, tab, tab.title());
                        }
                    });
                    ui.separator();
                    crate::keyboard::pane(ui);
                    match self.tab {
                        Tab::Layout => self.layout_tab(ui),
                        Tab::Style => self.style_tab(ui),
                        Tab::Wallpaper => self.wallpaper_tab(ui),
                        Tab::Interface => self.interface_tab(ui),
                        Tab::Profile => self.profile_tab(ui),
                    }
                });
        });
        self.keep_or_go_back(ui);
        self.close_with_care(ui);
    }

    /// Returns whether the tab shown has columns for a workspace and an
    /// output.
    fn is_scoped_tab(&self) -> bool {
        matches!(self.tab, Tab::Style | Tab::Wallpaper)
    }

    /// Returns the workspace whose wallpapers the picture shows.
    ///
    /// On the Style and Wallpaper tabs the one their columns are for (none: as
    /// on a workspace without its own), else the one in view.
    fn pictured_workspace(&self) -> Option<WorkspaceNumber> {
        if self.is_scoped_tab() {
            return self.scoped_workspace;
        }
        self.workspaces
            .iter()
            .find(|workspace| workspace.is_current)
            .and_then(|workspace| NonZeroUsize::new(workspace.number))
            .map(WorkspaceNumber::new)
    }

    /// Returns how each output's face is painted.
    ///
    /// Its wallpaper on the workspace pictured, whether it is connected, and
    /// whether it has a choice of its own of what the tab shown chooses.
    fn faces(&mut self) -> HashMap<String, Face> {
        let workspace = self.pictured_workspace();
        let shown = self.window.shown_wallpapers();
        let look = self.window.shown_look();
        let interface = self.window.shown_interface();
        let has_own = |tab: Tab, name: &str| match tab {
            Tab::Style => look.is_own_on(name, workspace),
            Tab::Wallpaper => shown.is_own_on(name, workspace),
            Tab::Interface => interface.has_own_on(name, workspace),
            Tab::Layout | Tab::Profile => false,
        };
        self.window
            .arrangement()
            .outputs()
            .iter()
            .map(|output| {
                let name = output.connector();
                let choice = shown.shown_on(name, workspace).choice;
                let [width, height] = output.size();
                let pixels = |logical: i32| {
                    #[expect(
                        clippy::cast_possible_truncation,
                        clippy::cast_sign_loss,
                        reason = "an output is far below u32::MAX pixels across"
                    )]
                    let pixels = (f64::from(logical) * output.setup.scale).round().max(1.0) as u32;
                    pixels
                };
                let texture = self
                    .thumbnails
                    .get(&choice, [pixels(width), pixels(height)], &self.directory)
                    .map(egui::TextureHandle::id);
                let face = Face {
                    texture,
                    stand_in: canvas::stand_in(choice.background),
                    is_missing: self.window.is_missing(name),
                    has_own: has_own(self.tab, name),
                };
                (name.to_owned(), face)
            })
            .collect()
    }

    /// Draws the picture of the outputs, each with its wallpaper, and
    /// follows what is done to it.
    fn picture(&mut self, ui: &mut Ui) {
        let faces = self.faces();
        let gesture = self.canvas.show(
            ui,
            self.window.arrangement(),
            self.output.as_deref(),
            &faces,
        );
        match gesture {
            Some(Gesture::Select(name)) => {
                if self.output.as_deref() != Some(name.as_str()) {
                    self.wallpaper.forget_draft();
                }
                self.output = Some(name);
            }
            Some(Gesture::Arrange(arrangement)) => {
                *self.window.arrangement_mut() = arrangement;
            }
            None => {}
        }
    }

    /// Asks, over the whole window, whether to keep what was tried, while
    /// vaht waits to be told; Escape goes back.
    fn keep_or_go_back(&mut self, ui: &Ui) {
        let Some(seconds) = self.window.seconds_to_keep(Instant::now()) else {
            return;
        };
        // The count shows though nothing else happens.
        ui.ctx().request_repaint_after(Duration::from_millis(250));
        let modal = egui::Modal::new(egui::Id::unique("keep or go back")).show(ui.ctx(), |ui| {
            ui.heading("Keep these output settings?");
            ui.label(format!(
                "The outputs go back to how they were in {seconds} s."
            ));
            ui.add_space(PROMPT_GAP);
            ui.horizontal(|ui| {
                let keep = ui.button("Keep");
                let go_back = ui.button("Go back");
                // The safe answer, for a picture that cannot be seen.
                crate::keyboard::start_at(ui, &go_back, "keep or go back");
                if keep.clicked() {
                    Some(Command::Keep)
                } else if go_back.clicked() {
                    Some(Command::Revert)
                } else {
                    None
                }
            })
            .inner
        });
        let is_escaped = ui.input(|input| input.key_pressed(egui::Key::Escape));
        let answer = modal.inner.or(is_escaped.then_some(Command::Revert));
        if let Some(command) = answer {
            self.window.settled();
            self.send(command);
        }
    }

    /// Returns whether something tried waits to be kept.
    fn is_waiting(&self) -> bool {
        self.window.seconds_to_keep(Instant::now()).is_some()
    }
}

impl<L: Link> eframe::App for OutputsApp<L> {
    fn ui(&mut self, ui: &mut Ui, frame: &mut eframe::Frame) {
        self.show(ui);
        if let Some(scope) = self.wallpaper.wants_to_browse.take() {
            self.browse(&ui.ctx().clone(), frame, scope);
        }
    }
}

#[cfg(test)]
mod tests;
