//! What the Output settings window holds and decides, whatever draws it.
//!
//! [`Outputs`] takes what vaht says, keeps which output, tab, workspace and
//! profile are shown, and turns what the person does into what vaht is told.
//! The window draws what it says and passes the person's doings on, so this
//! is where the window's behavior is tested.

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::num::NonZeroUsize;
use std::path::{Path, PathBuf};
use std::time::Instant;

use serde_json::Value;
use vaht_audio::Sink;
use vaht_ipc::{
    Background, Color, ComputerName, ConfigEdit, InterfaceVariantName, InterfaceVariants,
    OutputKey, ProfileDescription, ProfileEdit, Scoped as _, StyleVariantName, WallpaperChoice,
    WorkspaceDescription, WorkspaceNumber,
};
use vaht_settings_model::Form;
use vaht_settings_model::outputs::style_option_lists::StyleOptionLists;
use vaht_settings_model::outputs::{
    ArrangedOutput, Arrangement, CycleStep, NewSettings, OutputsWindow, Saving, Unsaved,
};

use self::frames::Frames;
use super::link::{Command, Link, Preview, Update, VahtLink};

mod buttons;
mod columns;
mod computers;
mod frames;
mod interface;
mod profile;
mod style;
mod variants;
mod wallpaper;

use self::computers::ComputersListed;
pub(crate) use self::computers::computer_title;
pub(crate) use buttons::{ButtonAsked, ButtonEditing, ButtonRow, MenuOpener};
pub(crate) use columns::Target;
pub(crate) use frames::FramePicture;
pub(crate) use frames::FramePlace;
pub(crate) use interface::{InterfaceRow, ShownInterface};
pub(crate) use profile::PatternFinds;
pub(crate) use style::{DIALOG_THEME_TITLE, StyleOptions};
use variants::ChosenVariant;
pub(crate) use variants::{Asked, TabVariant, VariantChoice, VariantNaming};
use wallpaper::ChosenWallpaper;
pub(crate) use wallpaper::WallpaperSource;

/// What the tabs under the picture show.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) enum Tab {
    /// The layout: how the output selected is set up, as the picture
    /// arranges them all.
    #[default]
    Layout,
    /// The wallpapers.
    Wallpaper,
    /// The style.
    Style,
    /// The interface variants.
    Interface,
    /// What the profile says besides its layout.
    Profile,
}

impl Tab {
    /// Every tab, in the order shown.
    pub(crate) const ALL: [Self; 5] = [
        Self::Layout,
        Self::Wallpaper,
        Self::Style,
        Self::Interface,
        Self::Profile,
    ];

    /// Returns what the tab says.
    pub(crate) const fn title(self) -> &'static str {
        match self {
            Self::Layout => "Layout",
            Self::Wallpaper => "Wallpaper",
            Self::Style => "Style",
            Self::Interface => "Interface",
            Self::Profile => "Profile",
        }
    }

    /// Returns where the tab is among them all.
    pub(crate) fn index(self) -> usize {
        Self::ALL.iter().position(|tab| *tab == self).unwrap_or(0)
    }

    /// Returns the tab `steps` after this one, going round; a step back is
    /// one less than them all.
    pub(crate) fn after(self, steps: usize) -> Self {
        Self::ALL[(self.index() + steps) % Self::ALL.len()]
    }
}

/// A name being typed, for a profile or for a variant.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Naming {
    /// For a new profile: of the outputs shown with their settings, or with
    /// default ones.
    New(String, NewSettings),
    /// For the selected one.
    Rename(String),
    /// For the computer of this name, in every profile.
    Computer(ComputerName, String),
    /// For a style variant.
    StyleVariant(VariantNaming<StyleVariantName>, String),
    /// For an interface variant.
    InterfaceVariant(VariantNaming<InterfaceVariantName>, String),
}

impl Naming {
    /// Returns what is typed.
    pub(crate) fn name(&self) -> &str {
        match self {
            Self::New(name, _)
            | Self::Rename(name)
            | Self::Computer(_, name)
            | Self::StyleVariant(_, name)
            | Self::InterfaceVariant(_, name) => name,
        }
    }

    /// Returns what is typed, to change.
    const fn name_mut(&mut self) -> &mut String {
        match self {
            Self::New(name, _)
            | Self::Rename(name)
            | Self::Computer(_, name)
            | Self::StyleVariant(_, name)
            | Self::InterfaceVariant(_, name) => name,
        }
    }
}

/// The profiles to choose from, by name.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ProfileChoices {
    /// Those used on this computer; none for the outputs as they are.
    pub(crate) here: Vec<Option<String>>,
    /// Those for other computers.
    pub(crate) elsewhere: Vec<String>,
}

/// Where closing the window is.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub(crate) enum Closing {
    /// It is not being closed.
    #[default]
    Not,
    /// It was asked to close with changes not saved.
    ///
    /// The prompt asks what to do with them, saying why vaht refused the last
    /// save, if it did.
    Asking {
        /// Why vaht refused to save them.
        refused: Option<String>,
    },
    /// They are being saved: it closes once they are.
    Saving,
    /// It is closing: the close it asked for itself is let through.
    Leaving,
}

/// What the prompt before closing was answered.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ClosingAnswer {
    /// Save the changes, then close.
    Save,
    /// Close, the changes left in effect and not saved.
    LeaveUnsaved,
    /// Stay open.
    Stay,
}

/// How an output's face is painted in the picture.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Face {
    /// Its output, by connector.
    pub(crate) connector: String,
    /// The wallpaper it shows.
    pub(crate) choice: WallpaperChoice,
    /// The size of the output, in its pixels, which the wallpaper is painted
    /// for.
    pub(crate) pixels: [u32; 2],
    /// The color it shows until the wallpaper is painted.
    pub(crate) stand_in: Color,
    /// Whether it is not connected: one a profile uses, drawn dashed.
    pub(crate) is_missing: bool,
    /// Whether it has a line around it, as the selected one.
    pub(crate) is_outlined: bool,
    /// Whether it shows a choice of its own of what the tab chooses, not the
    /// Default's: marked in a corner.
    pub(crate) has_own: bool,
}

/// The wallpapers vaht painted, for the picture, and whether those painted
/// before are out of date.
#[derive(Debug, Default)]
pub(crate) struct ThumbnailNews {
    /// Whether every wallpaper painted is to be painted again: the
    /// settings were reverted, and a file may be read anew.
    pub(crate) is_stale: bool,
    /// What vaht painted.
    pub(crate) previews: Vec<Preview>,
}

/// What the Output settings window holds and decides.
#[derive(Debug)]
pub(crate) struct Outputs<L: Link> {
    /// The line to vaht.
    link: L,
    /// What is shown and what is changed.
    model: OutputsWindow,
    /// Whether vaht has said how things are.
    is_read: bool,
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
    /// The style variant chosen to edit, if one is.
    chosen_style_variant: Option<ChosenVariant<StyleVariantName>>,
    /// The interface variant chosen to edit, if one is.
    chosen_interface_variant: Option<ChosenVariant<InterfaceVariantName>>,
    /// The wallpaper chosen to edit, if one is.
    chosen_wallpaper: Option<ChosenWallpaper>,
    /// The workspaces, whose wallpapers can be chosen.
    workspaces: Vec<WorkspaceDescription>,
    /// Where vaht's configuration is, which a relative image path is from.
    directory: PathBuf,
    /// The workspace the scoped tabs are for; none for every one.
    scoped_workspace: Option<WorkspaceNumber>,
    /// What an output's own choices on the scoped tabs are made for.
    output_key: OutputKey,
    /// What the picture is to be told of the wallpapers painted.
    thumbnails: ThumbnailNews,
    /// The window frames the outputs are drawn in.
    frames: Frames,
    /// The name being typed, if one is.
    naming: Option<Naming>,
    /// The list of computers, while it is open.
    computers: Option<ComputersListed>,
    /// Where closing the window with changes not saved is.
    closing: Closing,
    /// An interface variant as vaht describes one, which the Interface tab
    /// draws its controls from; none until vaht has said.
    interface_form: Option<Form>,
    /// The settings' schema, as vaht said it.
    schema: Option<Value>,
    /// The taskbar buttons of the user's own, as the settings say them.
    buttons: BTreeMap<String, Value>,
    /// The buttons vaht describes itself, as it does.
    built_in_buttons: BTreeMap<String, Value>,
    /// The names of the menus there are.
    menu_names: Vec<String>,
    /// The taskbar button being added or changed.
    button: Option<ButtonEditing>,
    /// How many button editings there have been, to number the next.
    button_editings: u64,
    /// What went wrong last, if anything did.
    problem: Option<String>,
}

impl Outputs<VahtLink> {
    /// Returns the next thing vaht sends, waiting until `deadline` for one.
    pub(crate) fn wait(&self, deadline: Instant) -> Option<Update> {
        self.link.wait(deadline)
    }
}

impl<L: Link> Outputs<L> {
    /// Returns a window's state on `link`, which has not told it anything yet.
    pub(crate) fn new(link: L) -> Self {
        Self {
            link,
            model: OutputsWindow::default(),
            is_read: false,
            output: None,
            tab: Tab::default(),
            sinks: Vec::new(),
            styles: Vec::new(),
            style_options: StyleOptionLists::default(),
            chosen_style_variant: None,
            chosen_interface_variant: None,
            chosen_wallpaper: None,
            workspaces: Vec::new(),
            directory: PathBuf::new(),
            scoped_workspace: None,
            output_key: OutputKey::default(),
            thumbnails: ThumbnailNews::default(),
            frames: Frames::default(),
            naming: None,
            computers: None,
            closing: Closing::Not,
            interface_form: None,
            schema: None,
            buttons: BTreeMap::new(),
            built_in_buttons: BTreeMap::new(),
            menu_names: Vec::new(),
            button: None,
            button_editings: 0,
            problem: None,
        }
    }

    /// Returns what is shown and changed.
    pub(crate) const fn model(&self) -> &OutputsWindow {
        &self.model
    }

    /// Returns whether vaht has said how things are.
    pub(crate) const fn is_read(&self) -> bool {
        self.is_read
    }

    /// Returns the output selected, by connector.
    pub(crate) fn output(&self) -> Option<&str> {
        self.output.as_deref()
    }

    /// Returns the output selected, as arranged.
    pub(crate) fn selected_output(&self) -> Option<&ArrangedOutput> {
        self.model.arrangement().output(self.output.as_deref()?)
    }

    /// Returns the tab shown.
    pub(crate) const fn tab(&self) -> Tab {
        self.tab
    }

    /// Returns the sinks there are.
    pub(crate) fn sinks(&self) -> &[Sink] {
        &self.sinks
    }

    /// Returns where a relative image path is from.
    pub(crate) fn directory(&self) -> &Path {
        &self.directory
    }

    /// Returns the name being typed, if one is.
    pub(crate) const fn naming(&self) -> Option<&Naming> {
        self.naming.as_ref()
    }

    /// Returns where closing the window is.
    pub(crate) const fn closing(&self) -> &Closing {
        &self.closing
    }

    /// Returns what went wrong last, if anything did.
    pub(crate) fn problem(&self) -> Option<&str> {
        self.problem.as_deref()
    }

    /// Returns what the picture is to be told of the wallpapers painted,
    /// which it is told once.
    pub(crate) fn take_thumbnail_news(&mut self) -> ThumbnailNews {
        std::mem::take(&mut self.thumbnails)
    }

    /// Takes what vaht has sent.
    pub(crate) fn take_updates(&mut self) {
        while let Some(update) = self.link.receive() {
            self.take(update);
        }
    }

    /// Takes one thing vaht has sent.
    pub(crate) fn take(&mut self, update: Update) {
        match update {
            Update::Previews(previews) => self.thumbnails.previews.extend(previews),
            Update::Schema(schema) => {
                self.schema = Some(schema);
                self.build_form();
            }
            Update::Reading(reading) => {
                let reading = *reading;
                self.is_read = true;
                self.styles = reading.styles;
                self.workspaces = reading.workspaces;
                self.directory = reading.directory;
                self.built_in_buttons = reading.built_in_buttons;
                self.read_buttons(reading.buttons, reading.menus);
                self.model.read_settings(reading.settings);
                self.read_style_options_again();
                self.paint_frames_again();
                self.model.read_outputs(&reading.outputs);
                self.model.read_computer(reading.computer);
                self.model.read_profiles(reading.profiles);
                match reading.sinks {
                    Ok(sinks) => self.sinks = sinks,
                    // Not in place of why vaht refused what was just asked.
                    Err(why) => {
                        self.problem.get_or_insert(why);
                    }
                }
                self.leave_if_saved();
            }
            Update::SettingsAnswered => self.model.settings_answered(),
            Update::Tried => self.model.tried(Instant::now()),
            Update::StyleOptions(style, options) => self.style_options.read(style, options),
            Update::Frame(asked, picture) => self.frames.painted(&asked, picture),
            Update::Completions { line, names } => {
                if let Some(button) = &mut self.button {
                    button.completion.answered(line, names);
                }
            }
            Update::Refused(why) | Update::Disconnected(why) => {
                if self.closing == Closing::Saving {
                    self.closing = Closing::Asking {
                        refused: Some(why.clone()),
                    };
                }
                match &mut self.button {
                    Some(button) if button.is_sent => button.refused(why),
                    _ => self.problem = Some(why),
                }
            }
        }
        self.follow_selection();
    }

    /// Builds the form of an interface variant from the schema, offering as
    /// widgets only the taskbar buttons there are.
    fn build_form(&mut self) {
        let Some(schema) = &self.schema else {
            return;
        };
        let mut schema = schema.clone();
        let names: Vec<&str> = self.buttons.keys().map(String::as_str).collect();
        vaht_settings_model::outputs::taskbar_buttons::offer_buttons(&mut schema, &names);
        match Form::of_item(&schema, InterfaceVariants::KEY) {
            Ok(form) => self.interface_form = Some(form),
            Err(error) => {
                self.problem = Some(format!("the interface settings cannot be shown: {error}"));
            }
        }
    }

    /// Keeps an output selected: the one selected while it is shown, else the
    /// primary one.
    fn follow_selection(&mut self) {
        let arrangement = self.model.arrangement();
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

    /// Has vaht make `edits` to the settings, and shows them made meanwhile.
    fn send_settings(&mut self, edits: Vec<ConfigEdit>) {
        self.model.settings_sent(edits.clone());
        self.send(Command::EditSettings(edits));
    }

    /// Sends the edit `edit`, if there is one.
    fn edit(&mut self, edit: Option<ProfileEdit>) {
        if let Some(edit) = edit {
            self.send(Command::Edit(Box::new(edit)));
        }
    }

    /// Shows `tab`.
    pub(crate) const fn show_tab(&mut self, tab: Tab) {
        self.tab = tab;
    }

    /// Selects the output on `connector`, and edits the variants and the wallpaper
    /// it shows.
    pub(crate) fn select_output(&mut self, connector: &str) {
        self.output = Some(connector.to_owned());
        self.chosen_style_variant = None;
        self.chosen_interface_variant = None;
        self.chosen_wallpaper = None;
    }

    /// Changes how the outputs are arranged through `edit`.
    pub(crate) fn arrange(&mut self, edit: impl FnOnce(&mut Arrangement)) {
        edit(self.model.arrangement_mut());
    }

    /// Returns the workspace whose wallpapers the picture shows.
    ///
    /// On the tabs with a list of outputs the one it is for (none: as on a
    /// workspace without its own), else the one in view.
    fn pictured_workspace(&self) -> Option<WorkspaceNumber> {
        if matches!(self.tab, Tab::Style | Tab::Wallpaper | Tab::Interface) {
            return self.scoped_workspace;
        }
        self.workspaces
            .iter()
            .find(|workspace| workspace.is_current)
            .and_then(|workspace| NonZeroUsize::new(workspace.number))
            .map(WorkspaceNumber::new)
    }

    /// Returns how each output's face is painted, in the order arranged.
    ///
    /// Its wallpaper on the workspace pictured, whether it is connected, and
    /// whether it has a choice of its own of what the tab shown chooses.
    pub(crate) fn faces(&self) -> Vec<Face> {
        let workspace = self.pictured_workspace();
        let shown = self.model.shown_wallpapers();
        let look = self.model.shown_look();
        let interface = self.model.shown_interface();
        let displays = self.model.displays();
        let has_own = |name: &str| match self.tab {
            Tab::Style => look.is_own_on(name, workspace, &displays),
            Tab::Wallpaper => shown.is_own_on(name, workspace, &displays),
            Tab::Interface => interface.is_own_on(name, workspace, &displays),
            Tab::Layout | Tab::Profile => false,
        };
        self.model
            .arrangement()
            .outputs()
            .iter()
            .map(|output| {
                let connector = output.connector();
                let choice = shown.shown_on(connector, workspace, &displays).choice;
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
                Face {
                    connector: connector.to_owned(),
                    stand_in: stand_in(choice.background),
                    pixels: [pixels(width), pixels(height)],
                    choice,
                    is_missing: self.model.is_missing(connector),
                    is_outlined: self.is_outlined(connector),
                    has_own: has_own(connector),
                }
            })
            .collect()
    }

    /// Returns what the list of profiles calls the profile `name`, or the
    /// outputs as they are for none.
    pub(crate) fn profile_title(&self, name: Option<&str>) -> String {
        let Some(profile) = name.and_then(|name| {
            self.model
                .profiles()
                .iter()
                .find(|profile| profile.name == name)
        }) else {
            return CURRENT_OUTPUTS.to_owned();
        };
        let mut title = profile.name.clone();
        if let Some(computers) = &profile.fields.computers
            && !self.model.is_used_here(profile)
        {
            let _ = write!(title, " ({computers})");
        }
        if profile.is_applied {
            title.push_str(" (in use)");
        } else if !self.model.is_used_here(profile) {
            // What it needs is connected there.
        } else if !profile.missing.is_empty() {
            title = format!("{title} (needs {})", profile.missing.join(", "));
        }
        if !profile.fields.is_cycled {
            title.push_str(" (not cycled)");
        }
        title
    }

    /// Returns the profiles to choose from, by name; none for the outputs as
    /// they are, which are offered while no profile is in use.
    ///
    /// Those used on this computer come first, apart from those for others.
    pub(crate) fn profile_choices(&self) -> ProfileChoices {
        let profiles = self.model.profiles();
        let is_one_in_use = profiles.iter().any(|profile| profile.is_applied);
        let (here, elsewhere): (Vec<_>, Vec<_>) = profiles
            .iter()
            .partition(|profile| self.model.is_used_here(profile));
        let name = |profile: &ProfileDescription| profile.name.clone();
        ProfileChoices {
            here: (!is_one_in_use)
                .then_some(None)
                .into_iter()
                .chain(here.into_iter().map(name).map(Some))
                .collect(),
            elsewhere: elsewhere.into_iter().map(name).collect(),
        }
    }

    /// Returns the name of the profile shown, if one is.
    pub(crate) fn selected_name(&self) -> Option<&str> {
        self.model
            .selected_profile()
            .map(|profile| profile.name.as_str())
    }

    /// Shows the profile `name`, or the outputs as they are for none; it
    /// applies nothing.
    pub(crate) fn choose_profile(&mut self, name: Option<&str>) {
        if name == self.selected_name() {
            return;
        }
        self.naming = None;
        match name {
            Some(name) => self.model.select(name),
            None => self.model.select_live(),
        }
    }

    /// Applies the selected profile, if it can be.
    pub(crate) fn apply_selected(&mut self) {
        if let Some(name) = self.model.applicable() {
            let name = name.to_owned();
            self.send(Command::Apply(name));
        }
    }

    /// Starts typing the name of a new profile, of `settings`.
    pub(crate) fn start_new(&mut self, settings: NewSettings) {
        self.naming = Some(Naming::New(String::new(), settings));
    }

    /// Starts typing a new name for the selected profile.
    pub(crate) fn start_rename(&mut self) {
        self.naming = self
            .selected_name()
            .map(|name| Naming::Rename(name.to_owned()));
    }

    /// Takes `typed` as the name being typed.
    pub(crate) fn type_name(&mut self, typed: &str) {
        if let Some(naming) = &mut self.naming {
            typed.clone_into(naming.name_mut());
        }
    }

    /// Returns whether the name typed can be given: no other profile, or
    /// variant, has it, and a new profile has the outputs as they are.
    pub(crate) fn can_name(&self) -> bool {
        match &self.naming {
            None => false,
            Some(Naming::New(name, _)) => self.model.is_free_name(name) && !self.is_pending(),
            Some(Naming::Rename(name)) => self.model.is_free_name(name),
            Some(Naming::Computer(from, name)) => self.new_computer_name(from, name).is_some(),
            Some(Naming::StyleVariant(naming, name)) => self.can_name_variant(naming, name),
            Some(Naming::InterfaceVariant(naming, name)) => self.can_name_variant(naming, name),
        }
    }

    /// Gives the name typed, if it can be.
    pub(crate) fn finish_naming(&mut self) {
        if !self.can_name() {
            return;
        }
        let edit = match self.naming.take() {
            Some(Naming::New(name, settings)) => self.model.save_new(&name, settings),
            Some(Naming::Rename(name)) => self.model.rename(&name),
            Some(Naming::Computer(from, name)) => {
                self.rename_computer(from, &name);
                None
            }
            Some(Naming::StyleVariant(naming, name)) => {
                self.name_variant(naming, &name);
                None
            }
            Some(Naming::InterfaceVariant(naming, name)) => {
                self.name_variant(naming, &name);
                None
            }
            None => None,
        };
        self.edit(edit);
    }

    /// Puts away the name being typed.
    pub(crate) fn cancel_naming(&mut self) {
        self.naming = None;
    }

    /// Deletes the selected profile.
    pub(crate) fn delete_selected(&mut self) {
        self.naming = None;
        let edit = self.model.delete();
        self.edit(edit);
    }

    /// Moves the selected profile a `step` in the cycle, if it can be.
    pub(crate) fn move_selected(&mut self, step: CycleStep) {
        let edit = self.model.move_selected(step);
        self.edit(edit);
    }

    /// Returns whether the selected profile can move a `step` in the cycle.
    pub(crate) fn can_move(&self, step: CycleStep) -> bool {
        self.model.move_selected(step).is_some()
    }

    /// Returns whether the outputs are arranged otherwise than they are, and
    /// wait to be applied before anything is saved.
    pub(crate) fn is_to_apply(&self) -> bool {
        self.model.edits_live() && self.model.is_arranged()
    }

    /// Returns whether something waits: an arrangement to apply, or one
    /// tried to keep.
    pub(crate) fn is_pending(&self) -> bool {
        self.is_to_apply() || self.seconds_to_keep(Instant::now()).is_some()
    }

    /// Tries the outputs as arranged, to keep or go back from.
    pub(crate) fn apply_layout(&mut self) {
        if self.is_to_apply() {
            let arrangement = self.model.arrangement().request();
            self.send(Command::Arrange(arrangement));
        }
    }

    /// Drops every change not saved.
    ///
    /// That is vaht's of the settings, and the outputs set up otherwise than
    /// the profile in use says, by applying it again.
    pub(crate) fn revert(&mut self) {
        let reverting = self.model.revert();
        if reverting.settings {
            self.thumbnails.is_stale = true;
            self.send(Command::RevertSettings);
        }
        if let Some(profile) = reverting.profile {
            self.send(Command::Apply(profile));
        }
    }

    /// Returns whether Save can save: something is changed and no layout
    /// waits to be applied.
    pub(crate) fn can_save(&self) -> bool {
        self.model.save().has_changes && !self.is_to_apply()
    }

    /// Saves what is changed: the selected profile, if it is, and the
    /// defaults into `settings.toml`, if they are.
    pub(crate) fn save(&mut self) {
        if !self.can_save() {
            return;
        }
        let saving = self.model.save();
        // First what a profile may name: a style variant.
        if saving.settings.has_any() {
            self.send(Command::SaveSettings);
        }
        if saving.profile {
            self.edit(saving.edit);
        }
    }

    /// Returns what the Save button says it writes: the selected profile, the
    /// defaults and the variants, those of them that are changed.
    pub(crate) fn save_label(&self) -> String {
        let saving = self.model.save();
        let settings: Vec<&str> = [
            (saving.settings.defaults, "defaults"),
            (saving.settings.style_variants, "style variants"),
            (saving.settings.interface_variants, "interface variants"),
        ]
        .into_iter()
        .filter_map(|(is_changed, what)| is_changed.then_some(what))
        .collect();
        let profile = self
            .model
            .selected_profile()
            .filter(|_| saving.profile || settings.is_empty())
            .map(|profile| format!("to \"{}\"", profile.name));
        let written: Vec<&str> = profile.as_deref().into_iter().chain(settings).collect();
        match written.as_slice() {
            [] => "Save defaults".to_owned(),
            [all @ .., last] if !all.is_empty() => {
                format!("Save {} and {last}", all.join(", "))
            }
            [only, ..] => format!("Save {only}"),
        }
    }

    /// Returns what Save does, to say when it is pointed at.
    pub(crate) fn save_hint(&self) -> String {
        let saving = self.model.save();
        if !saving.has_changes {
            return "Nothing is changed".to_owned();
        }
        if self.is_to_apply() {
            return "Apply the layout first".to_owned();
        }
        Self::save_says(&saving, self.model.edits_live())
    }

    /// Returns what saving `saving` does, the profile's changes being made
    /// to the outputs in use if `edits_live`.
    fn save_says(saving: &Saving, edits_live: bool) -> String {
        let profile = if !saving.profile {
            None
        } else if edits_live {
            Some("Saves the outputs as they are into the profile, with its settings")
        } else {
            Some("Saves the profile as shown; the outputs stay as they are")
        };
        let settings = saving.settings.has_any().then_some(
            "Writes what is changed of the defaults and the variants, which shows already, \
             into settings.toml",
        );
        let said: Vec<&str> = profile.into_iter().chain(settings).collect();
        if said.is_empty() {
            "Saves what is changed".to_owned()
        } else {
            said.join(". ")
        }
    }

    /// Returns what is not saved, as the window lists it: `layout,
    /// wallpaper`; empty if everything is.
    pub(crate) fn unsaved_list(&self) -> String {
        self.model
            .unsaved()
            .iter()
            .map(|unsaved| match unsaved {
                Unsaved::Layout => "layout",
                Unsaved::Profile => "profile settings",
                Unsaved::Style => "style",
                Unsaved::StyleVariants => "style variants",
                Unsaved::Wallpaper => "wallpaper",
                Unsaved::Interface => "interface",
                Unsaved::InterfaceVariants => "interface variants",
                Unsaved::Outline => "outline",
            })
            .collect::<Vec<_>>()
            .join(", ")
    }

    /// Returns how many seconds are left to keep what was tried, while it
    /// waits to be kept.
    pub(crate) fn seconds_to_keep(&self, now: Instant) -> Option<u64> {
        self.model.seconds_to_keep(now)
    }

    /// Keeps what was tried, or goes back from it.
    pub(crate) fn answer_keep(&mut self, is_kept: bool) {
        self.model.settled();
        self.send(if is_kept {
            Command::Keep
        } else {
            Command::Revert
        });
    }

    /// The window is asked to close: returns whether it may close now.
    ///
    /// With changes not saved it asks what to do with them first, and stays
    /// open until they are saved or it is told to leave them.
    pub(crate) fn ask_to_close(&mut self) -> bool {
        match self.closing {
            Closing::Leaving => true,
            Closing::Not if self.model.unsaved().is_empty() => true,
            Closing::Not => {
                self.closing = Closing::Asking { refused: None };
                false
            }
            Closing::Asking { .. } | Closing::Saving => false,
        }
    }

    /// Does what the prompt before closing was answered.
    pub(crate) fn answer_closing(&mut self, answer: ClosingAnswer) {
        match answer {
            ClosingAnswer::Save if self.can_save() => {
                self.save();
                self.closing = Closing::Saving;
                self.leave_if_saved();
            }
            ClosingAnswer::Save => {}
            ClosingAnswer::LeaveUnsaved => self.closing = Closing::Leaving,
            ClosingAnswer::Stay => self.closing = Closing::Not,
        }
    }

    /// Leaves once what was being saved before closing is.
    fn leave_if_saved(&mut self) {
        if self.closing == Closing::Saving && self.model.unsaved().is_empty() {
            self.closing = Closing::Leaving;
        }
    }

    /// Returns whether some change not saved is held only by the window,
    /// which closing drops.
    ///
    /// It is a profile not in use's, or a layout not applied.
    pub(crate) fn holds_changes(&self) -> bool {
        self.is_to_apply() || (!self.model.edits_live() && self.model.save().profile)
    }
}

/// What the list calls the outputs as they are, when no profile is in use.
pub(crate) const CURRENT_OUTPUTS: &str = "Current outputs";

/// Returns the color a wallpaper shows before its picture is ready: the
/// background, or the middle of a gradient's ends.
pub(crate) fn stand_in(background: Background) -> Color {
    match background {
        Background::Solid(solid) => solid,
        Background::Gradient { from, to, .. } => Color::rgb(
            from.red.midpoint(to.red),
            from.green.midpoint(to.green),
            from.blue.midpoint(to.blue),
        ),
    }
}

#[cfg(test)]
mod tests;
