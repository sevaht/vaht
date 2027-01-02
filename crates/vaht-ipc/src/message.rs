//! The requests a client sends and the replies vaht sends back.
//!
//! Each is a JSON object naming its kind in one field (`"request"` or
//! `"reply"`), with the kind's own fields beside it:
//!
//! ```json
//! {"request":"run","command":"workspace 2"}
//! {"reply":"ran","windows":[7]}
//! ```
//!
//! A client that subscribes is then sent an [`Event`] (`"event"`) with the
//! whole of each list it subscribed to, at once and whenever it changes.

use std::collections::BTreeMap;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::descriptions::{
    InputDeviceDescription, OutputDescription, PickedWindow, SessionStatus, TrayItemDescription,
    WindowDescription, WorkspaceDescription,
};
use crate::menus::{MenuChoice, MenuEdit, MenuListing, MenuOpening};
use crate::pointer::{PointerButton, PointerPlace};
use crate::rules::RuleEdit;
use crate::targets::{Target, WaitUntil, WindowMatch};
use crate::{
    BindingEdit, BindingList, ComputerEdit, ConfigPath, Interface, KeyModePopup, Look,
    OutputChange, ProfileDescription, ProfileEdit, ThisComputer, WallpaperChoice, Wallpapers,
};

/// What a client asks of vaht.
///
/// Requests without fields are written `Version {}` rather than as unit
/// variants, so a field they do not take is refused like any other: serde
/// ignores unknown fields beside a unit variant's tag.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "request", rename_all = "kebab-case", deny_unknown_fields)]
pub enum Request {
    /// vaht's version.
    Version {},
    /// What vaht knows about itself and the machine, for `vaht doctor`.
    Diagnostics {},
    /// Runs a command, answering [`Reply::Ran`] or why it did nothing.
    ///
    /// Of several commands each is run, whatever came of those before; the
    /// answer tells of the first that did nothing.
    Run {
        /// The command, in any form a binding takes: an action
        /// (`"workspace 2"`), an array of commands, or a table such as
        /// `{"exec":"kitty"}` or `{"for_each":{"app_id":"kitty"},"do":"close"}`.
        command: serde_json::Value,
        /// The windows it runs on: the focused one when absent.
        #[serde(default, skip_serializing_if = "Target::is_focused")]
        on: Target,
    },
    /// The words that could finish the last word of `line`, a command being
    /// typed.
    ///
    /// They are the action's name, or its first argument.
    Complete {
        /// The command as typed so far, up to where it is completed.
        line: String,
    },
    /// The windows, topmost first.
    Windows {
        /// Only those matching; every window when absent.
        #[serde(default, rename = "match", skip_serializing_if = "Option::is_none")]
        matching: Option<WindowMatch>,
    },
    /// Waits until a window matches, and answers with those that do, or until
    /// none does ([`Reply::Windows`] either way).
    ///
    /// It is answered at once if that is so already. The reply waits as
    /// [`Request::Pick`]'s does; a client that has waited long enough closes
    /// its connection.
    WaitWindow {
        /// The windows meant.
        #[serde(rename = "match")]
        matching: WindowMatch,
        /// What of them is waited for.
        #[serde(default)]
        until: WaitUntil,
    },
    /// Where the pointer is, and what window is under it.
    Pointer {},
    /// Moves the pointer, as a mouse would, and answers `Done` once it is
    /// there.
    ///
    /// The reply waits as [`Request::Pick`]'s does. If its client goes, the
    /// pointer stops where it is.
    MovePointer {
        /// Where to. A place on no output is the nearest one that is.
        to: PointerPlace,
        /// How long it takes, slower as it starts and arrives; at once when
        /// absent.
        #[serde(default)]
        over_milliseconds: u64,
        /// The button held from the start until it is there: a drag.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        holding: Option<PointerButton>,
    },
    /// Presses a button of the pointer, which stays pressed until
    /// [`Request::ReleasePointer`], even if its client goes.
    PressPointer {
        /// The button.
        button: PointerButton,
    },
    /// Releases a button a client pressed.
    ReleasePointer {
        /// The button.
        button: PointerButton,
    },
    /// Turns the wheel where the pointer is.
    ScrollPointer {
        /// How many notches: down, or up if negative.
        notches: i32,
    },
    /// The workspaces, in order.
    Workspaces {},
    /// The outputs, on and off, in the order vaht found them.
    Outputs {},
    /// The output profiles, in the order `outputs.toml` writes them.
    Profiles {},
    /// Applies the profile `name`, answering `Done` or why it cannot be.
    ApplyProfile {
        /// The profile's name.
        name: String,
        /// How long until the outputs go back as they were, unless
        /// [`Request::KeepOutputs`] comes first; never without it.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        revert_after_seconds: Option<u32>,
    },
    /// Sets the outputs up as `outputs` say, and answers `Done` or why it
    /// cannot.
    ///
    /// Outputs not listed, and what is not said of those that are, stay as
    /// they are.
    ArrangeOutputs {
        /// What changes of each.
        outputs: Vec<OutputChange>,
        /// As [`Request::ApplyProfile`]'s.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        revert_after_seconds: Option<u32>,
    },
    /// Keeps the outputs as they are: no going back.
    KeepOutputs {},
    /// Goes back now to the outputs as they were before what is waiting to be
    /// kept.
    RevertOutputs {},
    /// Changes the profiles in `outputs.toml`, keeping its comments.
    EditProfiles {
        /// The change.
        edit: ProfileEdit,
    },
    /// Changes what computers are called: this one, or others in the profiles.
    EditComputer {
        /// The change.
        edit: ComputerEdit,
    },
    /// How bright the backlit screen looks, if the machine has a backlight.
    /// `brightness set <percent>`, run, changes it.
    Brightness {},
    /// The key mode, the keyboard's layout and locks, and whether the session is
    /// locked.
    Status {},
    /// The tray's items, from the left.
    Tray {},
    /// The input devices, in the order they were plugged in.
    InputDevices {},
    /// How many jobs vaht has running on threads of its own: icons being
    /// found and wallpapers being painted.
    BackgroundWork {},
    /// Small copies of the wallpapers vaht has painted.
    ///
    /// A window that pictures the outputs need not read the images itself.
    WallpaperPreviews {},
    /// A window's frame painted in a style, without a window: an image, clear
    /// where the content goes.
    ///
    /// A window that pictures the outputs shows their styles with it.
    FramePreview(FramePreviewRequest),
    /// Sends the lists `events` names now, and again whenever they change,
    /// as [`Event`]s on this connection.
    Subscribe {
        /// The lists.
        events: Vec<EventKind>,
    },
    /// Stalls vaht's next frame for `milliseconds`, as a driver lock
    /// would, to see whether input and clients keep up. Answered `Done`, or
    /// an error unless vaht started with `VAHT_DEBUG_HOOKS=1`.
    StallRender {
        /// How long the frame stalls.
        milliseconds: u32,
    },
    /// Which events vaht records, as tracing filter directives.
    ///
    /// It changes to `directives` if given, back to the filter vaht started
    /// with if `reset`, else just tells. It is answered with the filter in
    /// effect.
    LogFilter {
        /// The new filter, such as `info,vaht_compositor::input=trace`.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        directives: Option<String>,
        /// Whether to go back to the filter vaht started with.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        reset: bool,
    },
    /// Which configuration files can be read, and whether each has changes
    /// not written yet, with the styles available.
    ConfigFiles {},
    /// Asks for the styles and the choices of their options there are files of;
    /// answered with [`Reply::StyleFiles`].
    StyleFiles {},
    /// Asks what a style's file says, or an option's choice's; answered with
    /// [`Reply::StyleFile`].
    StyleFileRead {
        /// Which.
        name: crate::StyleFileName,
    },
    /// Writes, changes or removes a style's file, or an option's choice's, at
    /// once; answered with [`Reply::Done`].
    ///
    /// One vaht cannot draw with is refused, and nothing is written then; so is
    /// removing one in use that leaves none of its name.
    StyleFileEdit {
        /// Which.
        name: crate::StyleFileName,
        /// The change.
        edit: crate::StyleFileEdit,
    },
    /// Renames or removes a style variant, at once; answered with
    /// [`Reply::Done`].
    ///
    /// It is refused while changes of the settings or the output profiles are
    /// not saved, and for removing one in use unless what uses it is to use its
    /// parent. One is made or changed as any
    /// setting is, at `style_variants`.
    EditStyleVariant {
        /// The change.
        edit: crate::StyleVariantEdit,
    },
    /// Renames or removes an interface variant, as
    /// [`Request::EditStyleVariant`] does a style variant; answered with
    /// [`Reply::Done`].
    ///
    /// One is made or changed as any setting is, at `interface_variants`.
    EditInterfaceVariant {
        /// The change.
        edit: crate::InterfaceVariantEdit,
    },
    /// The options `style` declares, each with the choice in effect when
    /// `style_options` are chosen.
    ///
    /// A style need not be in use.
    StyleOptions {
        /// The style: `styles/<name>.toml`; the one in use without it.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        style: Option<String>,
        /// The choices made of its options, over those in use for the style in
        /// use.
        #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
        style_options: BTreeMap<String, String>,
    },
    /// A style with every option applied: how each element looks, and the
    /// colors vaht's windows take from it.
    Style {
        /// The style: `styles/<name>.toml`; the one in use when absent.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        style: Option<String>,
        /// Choices of its options, over those in use for the style in use.
        #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
        style_options: BTreeMap<String, String>,
        /// The output, by connector, whose style in use is meant; every
        /// output's when absent. Not with `style`.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        output: Option<String>,
    },
    /// The GTK theme a window of vaht's is to be drawn in where the asking
    /// program's window is.
    ///
    /// Where one would open, while it has none.
    DialogTheme {},
    /// What `file` holds, described as JSON Schema (draft 2020-12).
    ///
    /// It has every key with its type, documentation, default and range, and
    /// vaht's own `x-vaht-*` hints.
    ConfigSchema {
        /// Which file to act on.
        file: ConfigFile,
    },
    /// What `file` says now.
    ///
    /// Its effective value (the file with the changes made in place on top),
    /// what vaht defaults to, and which keys are changed.
    ConfigRead {
        /// Which file to act on.
        file: ConfigFile,
        /// The one key to read; every key without it.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        path: Option<ConfigPath>,
    },
    /// Makes `edits` to `file` in place, all of them or none.
    ///
    /// vaht checks the whole configuration with them made, runs it at once if
    /// it is valid, and answers `Done`, or an error saying what is wrong and
    /// changing nothing. The changes stay in place, not in the file, until
    /// [`Request::ConfigSave`].
    ConfigEdit {
        /// Which file to act on.
        file: ConfigFile,
        /// What to change, in order.
        edits: Vec<ConfigEdit>,
    },
    /// What `bindings.toml` says now, with the changes made in place.
    BindingsRead {},
    /// Makes `edits` to `bindings.toml` in place, all of them or none, as
    /// [`Request::ConfigEdit`] does for the settings.
    BindingsEdit {
        /// What to change, in order.
        edits: Vec<BindingEdit>,
    },
    /// What `rules.toml` says now, with the changes made in place.
    RulesRead {},
    /// Makes `edits` to `rules.toml` in place, all of them or none, as
    /// [`Request::ConfigEdit`] does for the settings.
    RulesEdit {
        /// What to change, in order.
        edits: Vec<RuleEdit>,
    },
    /// What `menus.toml` says now, with the changes made in place.
    MenusRead {},
    /// Makes `edits` to `menus.toml` in place, all of them or none, as
    /// [`Request::ConfigEdit`] does for the settings.
    MenusEdit {
        /// What to change, in order.
        edits: Vec<MenuEdit>,
    },
    /// Takes the application a window rule was last asked for, by the
    /// `add-window-rule` action: each asking is answered once.
    TakeRuleSubject {},
    /// Takes the next key chord pressed, whatever it is bound to, and answers
    /// with its name ([`Reply::Chord`]).
    ///
    /// The reply waits for the press, as [`Request::Pick`]'s does for the
    /// user. A program that may not run commands may not record.
    RecordChord {},
    /// Takes the next click on a window, which goes no further, and answers
    /// with the window ([`Reply::PickedWindow`]).
    ///
    /// The reply waits for the click, as [`Request::Pick`]'s does for the
    /// user. Escape, a click on no window, the session locking or the asker
    /// going away ends it with none. A program that may not run commands may
    /// not pick.
    PickWindow {},
    /// The text of `file` with the changes made in place, as saving writes it.
    ConfigExport {
        /// Which file to act on; every file without it.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        file: Option<ConfigFile>,
    },
    /// Makes the configuration say what `definition` does, in place, all of it
    /// or none, as [`Request::ConfigEdit`] does; answers what changed.
    ///
    /// Only the files and keys it names change, so making it again changes
    /// nothing. A list, such as the window rules, is one value: it is put in
    /// the place of the one there.
    ConfigApply {
        /// What each file is to say, in the file's own shape. A key that is
        /// `null` goes back to its default.
        definition: BTreeMap<ConfigFile, serde_json::Map<String, serde_json::Value>>,
        /// Whether each file named is to say anything else.
        #[serde(default)]
        extent: DefinitionExtent,
        /// Whether to answer what would change, and change nothing.
        #[serde(default)]
        is_dry_run: bool,
    },
    /// What is changed in place in `file` and not written.
    ConfigDiff {
        /// Which file to act on; every file without it.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        file: Option<ConfigFile>,
    },
    /// Writes the changes made in place to `file` into it, keeping its
    /// comments and layout, and answers `Done`.
    ConfigSave {
        /// Which file to act on; every file without it.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        file: Option<ConfigFile>,
    },
    /// Puts `file` back to what it says: the changes made in place are
    /// dropped, and what it says runs.
    ConfigRevert {
        /// Which file to act on; every file without it.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        file: Option<ConfigFile>,
    },
    /// Shows `items` as a vaht menu at the pointer, titled `title`, and answers
    /// with the one the user chooses.
    ///
    /// The answer is none if they close the menu: a dmenu-style picker (the
    /// screen-share portal's chooser). The reply waits for the user; requests
    /// sent meanwhile on the connection are answered after it, in order.
    Pick {
        /// The menu's title, if any.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        title: Option<String>,
        /// The items, top to bottom.
        items: Vec<String>,
    },
}

/// A list a client may subscribe to.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, JsonSchema,
)]
#[serde(rename_all = "kebab-case")]
pub enum EventKind {
    /// The windows, as [`Request::Windows`] answers.
    Windows,
    /// What changed of the windows: every one is new at first.
    ///
    /// It says less than the whole list does each time, but not how the
    /// windows are stacked.
    WindowChanges,
    /// The workspaces, as [`Request::Workspaces`] answers.
    Workspaces,
    /// The outputs, as [`Request::Outputs`] answers.
    Outputs,
    /// The configuration: sent whenever vaht runs a new one (the files
    /// changed, a change made in place, saved or reverted).
    Config,
    /// The backlit screen's brightness, as [`Request::Brightness`] answers.
    Brightness,
    /// The session's status, as [`Request::Status`] answers.
    Status,
    /// The tray's items, as [`Request::Tray`] answers.
    Tray,
    /// The input devices, as [`Request::InputDevices`] answers.
    InputDevices,
    /// The GTK theme of a window of the subscriber's, as
    /// [`Request::DialogTheme`] answers: its own copy of it.
    DialogTheme,
    /// The jobs vaht has running on threads of its own, as
    /// [`Request::BackgroundWork`] answers.
    ///
    /// None left means what it was asked for is found and painted.
    BackgroundWork,
}

/// A list a client subscribed to, sent at once and whenever it changes.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "event", rename_all = "kebab-case", deny_unknown_fields)]
pub enum Event {
    /// The windows, topmost first.
    Windows {
        /// Each window.
        windows: Vec<WindowDescription>,
    },
    /// What changed of the windows since the last of these events.
    WindowChanges {
        /// Those that opened, as they are now; in the first event, every one.
        opened: Vec<WindowDescription>,
        /// Those that are no longer as they were, as they are now.
        changed: Vec<WindowDescription>,
        /// The ids of those that closed.
        closed: Vec<u64>,
    },
    /// The workspaces, in order.
    Workspaces {
        /// Each workspace.
        workspaces: Vec<WorkspaceDescription>,
    },
    /// The outputs, in the order vaht found them.
    Outputs {
        /// Each output.
        outputs: Vec<OutputDescription>,
        /// The output profile applied, if one is.
        profile: Option<String>,
    },
    /// The configuration vaht runs changed: read what it says again.
    Config {
        /// Counts the configurations vaht has run, so each is news even if
        /// its files' states are as before.
        generation: u64,
        /// Each file and whether it has changes not written.
        files: Vec<ConfigFileStatus>,
        /// What could not be used of the files and was left out, a sentence
        /// each.
        problems: Vec<String>,
    },
    /// The backlit screen's brightness.
    Brightness {
        /// How bright it looks, in percent; none without a backlight.
        percent: Option<u8>,
    },
    /// The session's status.
    Status {
        /// The status.
        status: SessionStatus,
    },
    /// The tray's items, from the left.
    Tray {
        /// Each item.
        items: Vec<TrayItemDescription>,
    },
    /// The input devices.
    InputDevices {
        /// Each device.
        devices: Vec<InputDeviceDescription>,
    },
    /// The GTK theme to draw a window in ([`EventKind::DialogTheme`]).
    DialogTheme {
        /// The theme.
        theme: crate::DialogTheme,
    },
    /// The jobs vaht has running on threads of its own.
    BackgroundWork {
        /// How many there are.
        pending: usize,
    },
}

impl Event {
    /// Returns the reply asking for this list now would get.
    ///
    /// Of the changes of the windows it is those that opened.
    #[must_use]
    pub fn into_reply(self) -> Reply {
        match self {
            Self::Windows { windows }
            | Self::WindowChanges {
                opened: windows, ..
            } => Reply::Windows { windows },
            Self::Workspaces { workspaces } => Reply::Workspaces { workspaces },
            Self::Outputs { outputs, profile } => Reply::Outputs { outputs, profile },
            Self::Brightness { percent } => Reply::Brightness { percent },
            Self::Status { status } => Reply::Status { status },
            Self::Tray { items } => Reply::Tray { items },
            Self::InputDevices { devices } => Reply::InputDevices { devices },
            Self::DialogTheme { theme } => Reply::DialogTheme { theme },
            Self::BackgroundWork { pending } => Reply::BackgroundWork { pending },
            Self::Config {
                files, problems, ..
            } => Reply::ConfigFiles {
                files,
                directory: String::new(),
                styles: Vec::new(),
                style_variants: Vec::new(),
                style_options: Vec::new(),
                problems,
            },
        }
    }

    /// Returns the list this is.
    #[must_use]
    pub const fn kind(&self) -> EventKind {
        match self {
            Self::Windows { .. } => EventKind::Windows,
            Self::WindowChanges { .. } => EventKind::WindowChanges,
            Self::Workspaces { .. } => EventKind::Workspaces,
            Self::Outputs { .. } => EventKind::Outputs,
            Self::Config { .. } => EventKind::Config,
            Self::Brightness { .. } => EventKind::Brightness,
            Self::Status { .. } => EventKind::Status,
            Self::Tray { .. } => EventKind::Tray,
            Self::InputDevices { .. } => EventKind::InputDevices,
            Self::DialogTheme { .. } => EventKind::DialogTheme,
            Self::BackgroundWork { .. } => EventKind::BackgroundWork,
        }
    }
}

/// One change to a configuration file.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "edit", rename_all = "kebab-case", deny_unknown_fields)]
pub enum ConfigEdit {
    /// Sets the setting at `path` to `value`.
    Set {
        /// Where the setting is.
        path: ConfigPath,
        /// Its new value, in the shape [`Request::ConfigRead`] gives it.
        value: serde_json::Value,
    },
    /// Puts the setting at `path` back to its default: it is left out of the
    /// file. What only the file says, such as a binding, is gone.
    Unset {
        /// Where the setting is.
        path: ConfigPath,
    },
}

impl ConfigEdit {
    /// Returns where the setting it changes is.
    #[must_use]
    pub const fn path(&self) -> &ConfigPath {
        match self {
            Self::Set { path, .. } | Self::Unset { path } => path,
        }
    }

    /// Returns it of the same setting in the table `table`, which is not
    /// empty.
    #[must_use]
    pub fn within(self, table: &str) -> Self {
        let inside = |path: ConfigPath| {
            let parts = std::iter::once(table.to_owned())
                .chain(path.parts().iter().cloned())
                .collect();
            ConfigPath::from_parts(parts).unwrap_or(path)
        };
        match self {
            Self::Set { path, value } => Self::Set {
                path: inside(path),
                value,
            },
            Self::Unset { path } => Self::Unset { path: inside(path) },
        }
    }
}

/// How much of each file it names a definition says.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub enum DefinitionExtent {
    /// The keys it names; the file's others stay as they are.
    #[default]
    Part,
    /// The whole file: what it leaves out goes back to its default.
    Whole,
}

/// A key of a configuration file that says something else than it did.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ConfigChange {
    /// The file.
    pub file: ConfigFile,
    /// The key.
    pub path: ConfigPath,
    /// What it said; none if the file did not have it.
    pub before: Option<serde_json::Value>,
    /// What it says now; none if the file no longer has it.
    pub after: Option<serde_json::Value>,
}

/// One of the files vaht reads its configuration from.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize, JsonSchema,
)]
#[serde(rename_all = "kebab-case")]
pub enum ConfigFile {
    /// `settings.toml`: the settings.
    Settings,
    /// `outputs.toml`: outputs and output profiles.
    Outputs,
    /// `bindings.toml`: keys and mouse buttons.
    Bindings,
    /// `rules.toml`: what happens to particular windows.
    Rules,
    /// `menus.toml`: the menus.
    Menus,
}

impl ConfigFile {
    /// Every file.
    pub const ALL: [Self; 5] = [
        Self::Settings,
        Self::Outputs,
        Self::Bindings,
        Self::Rules,
        Self::Menus,
    ];

    /// Returns the file's name in the configuration directory.
    #[must_use]
    pub const fn file_name(self) -> &'static str {
        match self {
            Self::Settings => "settings.toml",
            Self::Outputs => "outputs.toml",
            Self::Bindings => "bindings.toml",
            Self::Rules => "rules.toml",
            Self::Menus => "menus.toml",
        }
    }
}

/// Whether a configuration file has changes not written to it yet.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize, JsonSchema,
)]
#[serde(rename_all = "kebab-case")]
pub enum ConfigState {
    /// Vaht runs what the file says.
    Clean,
    /// Vaht runs changes made in place, which saving writes into the file.
    Changed,
}

/// A configuration file vaht can describe and read.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ConfigFileStatus {
    /// Which file.
    pub file: ConfigFile,
    /// Whether it has changes not written.
    pub state: ConfigState,
}

/// What an option of a style lets people choose (02 §10.5).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub enum StyleOptionKind {
    /// One of the choices listed.
    #[default]
    Listed,
    /// A font family: any there is, by its name.
    Font,
}

impl StyleOptionKind {
    /// Returns whether an option of this kind that lists `choices` can be set
    /// to `choice`.
    #[must_use]
    pub fn takes(self, choice: &str, choices: &[String]) -> bool {
        match self {
            Self::Listed => choices.iter().any(|listed| listed == choice),
            // Which fonts there are is fontconfig's to know, and it has a
            // stand-in for one that is not there. A `$` would name a variable
            // of the style.
            Self::Font => !choice.trim().is_empty() && !choice.contains('$'),
        }
    }

    /// Returns whether this is the usual kind, which is not written out.
    #[expect(
        clippy::trivially_copy_pass_by_ref,
        reason = "serde calls it with a reference"
    )]
    const fn is_listed(&self) -> bool {
        matches!(self, Self::Listed)
    }
}

/// An option the style in use declares (02 §10.5), with the choice in effect.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct StyleOptionChoice {
    /// Its name, as `style_options` names it.
    pub name: String,
    /// What it lets people choose.
    #[serde(default, skip_serializing_if = "StyleOptionKind::is_listed")]
    pub kind: StyleOptionKind,
    /// What to call it for people, if the style says.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
    /// What to call it as a checkbox, if it has two choices.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub checkbox: Option<String>,
    /// The group of options it is listed with.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub group: Option<String>,
    /// The choice made when none is.
    pub default: String,
    /// The choice in effect.
    pub chosen: String,
    /// The choices listed: the style's own and the shared ones, the default
    /// first, the rest sorted.
    ///
    /// Of a font, only the default.
    pub choices: Vec<String>,
    /// The group a choice says it is in, by choice.
    ///
    /// A list of many choices may show them under these headings.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub groups: BTreeMap<String, String>,
}

/// A small copy of a painted wallpaper, in a file.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct WallpaperPreview {
    /// The wallpaper painted.
    pub wallpaper: WallpaperChoice,
    /// The size of the output it was painted for, in its pixels.
    pub output_pixels: [u32; 2],
    /// The size of the copy.
    pub preview_pixels: [u32; 2],
    /// The file holding it: premultiplied RGBA, 8 bits a channel, row by
    /// row. It lasts until previews are asked for again.
    pub path: String,
}

/// The frame to paint, for [`Request::FramePreview`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct FramePreviewRequest {
    /// The style: `styles/<name>.toml`; the one in use when absent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub style: Option<String>,
    /// Choices of its options, over those in use for the style in use.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub style_options: BTreeMap<String, String>,
    /// The output, by connector, whose titlebar buttons, icon and handle the
    /// frame has, each where there is room (the icon a stand-in for a window's), and whose style in use is meant without
    /// a `style`.
    ///
    /// Every output's are used for one that is not connected, or when absent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub output: Option<String>,
    /// The title on its titlebar.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub title: String,
    /// How wide and tall it is, its borders included, in logical pixels.
    pub size: [u32; 2],
    /// How many pixels of the image make a logical one.
    #[serde(default = "FramePreviewRequest::default_scale")]
    pub scale: f64,
    /// Whether it looks focused.
    #[serde(default = "FramePreviewRequest::default_is_focused")]
    pub is_focused: bool,
}

impl FramePreviewRequest {
    /// Returns whether a frame `frame_height` tall leaves what it is drawn
    /// around recognizable: its content has half the height at least.
    ///
    /// vaht leaves the handle out of a frame that would not with it.
    #[must_use]
    pub fn leaves_room(frame_height: u32, content_height: i32) -> bool {
        i64::from(content_height) * 2 >= i64::from(frame_height)
    }

    /// The scale of one that says none.
    const fn default_scale() -> f64 {
        1.0
    }

    /// Whether one that does not say looks focused.
    const fn default_is_focused() -> bool {
        true
    }
}

/// What vaht answers a request with.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "reply", rename_all = "kebab-case", deny_unknown_fields)]
pub enum Reply {
    /// vaht's version, for [`Request::Version`].
    Version {
        /// The version, as `vaht --version` prints it.
        version: String,
    },
    /// What vaht knows about itself and the machine, for
    /// [`Request::Diagnostics`].
    Diagnostics {
        /// vaht's package version, without the commit `vaht --version` adds.
        version: String,
        /// Where it shows frames: `drm`, `winit` or `headless`.
        backend: String,
        /// Whether a laptop's lid is closed.
        is_lid_closed: bool,
        /// The backlight whose brightness it sets, if the machine has one.
        backlight: Option<String>,
        /// The X11 display Xwayland serves, such as `:0`, if it runs.
        xwayland_display: Option<String>,
        /// How much is being found or painted on threads, or waits to be
        /// (icons, wallpaper).
        ///
        /// What the screen shows is not yet what it will once this is zero.
        #[serde(default)]
        background_work: u32,
    },
    /// The jobs vaht has running on threads of its own, for
    /// [`Request::BackgroundWork`].
    BackgroundWork {
        /// How many there are.
        pending: usize,
    },
    /// The backlit screen's brightness, for [`Request::Brightness`].
    Brightness {
        /// How bright it looks, in percent; none without a backlight.
        percent: Option<u8>,
    },
    /// The session's status, for [`Request::Status`].
    Status {
        /// The status.
        status: SessionStatus,
    },
    /// The tray's items, for [`Request::Tray`].
    Tray {
        /// Each item, from the left; none while the tray is off.
        items: Vec<TrayItemDescription>,
    },
    /// The input devices, for [`Request::InputDevices`].
    InputDevices {
        /// Each device; none in a window or headless, where the host has them.
        devices: Vec<InputDeviceDescription>,
    },
    /// The wallpapers painted, for [`Request::WallpaperPreviews`].
    WallpaperPreviews {
        /// Each wallpaper at each size it was painted for.
        previews: Vec<WallpaperPreview>,
    },
    /// The frame painted, for [`Request::FramePreview`].
    FramePreview {
        /// The PNG file holding it. vaht writes over it once it has painted
        /// several dozen more, so read it at once.
        path: String,
        /// Where the content goes in it, in logical pixels from its top left.
        content: crate::AreaDescription,
        /// The smallest it can be, in logical pixels across and down, with
        /// nothing left out: its whole title, icon, buttons and handle.
        complete_size: [u32; 2],
    },
    /// The request was carried out.
    Done {},
    /// The windows, for [`Request::Windows`].
    Windows {
        /// Each window, topmost first.
        windows: Vec<WindowDescription>,
    },
    /// The workspaces, for [`Request::Workspaces`].
    Workspaces {
        /// Each workspace, in order.
        workspaces: Vec<WorkspaceDescription>,
    },
    /// The outputs, for [`Request::Outputs`].
    Outputs {
        /// Each output, in the order vaht found them.
        outputs: Vec<OutputDescription>,
        /// The output profile applied, if one is.
        profile: Option<String>,
    },
    /// The output profiles, for [`Request::Profiles`].
    Profiles {
        /// Each profile, in the order written.
        profiles: Vec<ProfileDescription>,
        /// What this computer is called, which a profile may be only for.
        #[serde(default)]
        computer: ThisComputer,
        /// How the outputs look now, which a profile can be given.
        #[serde(default)]
        current_look: Look,
        /// The wallpapers now, which a profile can be given.
        #[serde(default)]
        current_wallpaper: Box<Wallpapers>,
        /// The wallpapers the settings say, without those of the profile in
        /// use: what an output profile without its own shows.
        #[serde(default)]
        general_wallpaper: Box<Wallpapers>,
        /// The look the settings say, without that of the profile in use:
        /// what an output profile without its own has.
        #[serde(default)]
        general_look: Box<Look>,
        /// Which interface variant shows where now, which a profile can be given.
        #[serde(default)]
        current_interface: Box<Interface>,
        /// Which the settings say, without the profile in use: what an output
        /// profile without its own has.
        #[serde(default)]
        general_interface: Box<Interface>,
    },
    /// The words that could finish a command, for [`Request::Complete`].
    Completions {
        /// Each whole word, sorted, those starting with the word typed.
        names: Vec<String>,
    },
    /// The log filter in effect, for [`Request::LogFilter`].
    LogFilter {
        /// The filter now in effect, in `RUST_LOG` form.
        directives: String,
    },
    /// The files looks are made of, for [`Request::StyleFiles`].
    StyleFiles {
        /// Each: the styles, the default first, then each option's choices.
        files: Vec<crate::StyleFileDescription>,
    },
    /// What a file says, for [`Request::StyleFileRead`].
    StyleFile {
        /// Which.
        name: crate::StyleFileName,
        /// Its text, in TOML.
        text: String,
    },
    /// The options of a style, for [`Request::StyleOptions`].
    StyleOptions {
        /// Each option, in the order the style gives.
        style_options: Vec<StyleOptionChoice>,
    },
    /// The GTK theme to draw a window in, for [`Request::DialogTheme`].
    DialogTheme {
        /// The theme.
        theme: crate::DialogTheme,
    },
    /// A style resolved, for [`Request::Style`].
    Style {
        /// The style's name.
        style: String,
        /// How each element looks, keyed as a style file writes it.
        ///
        /// What it is when focused, and under the name of each other state what
        /// differs then.
        elements: serde_json::Value,
    },
    /// The files that can be read and the styles, for
    /// [`Request::ConfigFiles`].
    ConfigFiles {
        /// Each file.
        files: Vec<ConfigFileStatus>,
        /// The configuration directory, where a relative path is from.
        #[serde(default)]
        directory: String,
        /// The styles that can be chosen: those in the configuration
        /// directory's `styles/` and the system's, and the built-in one.
        styles: Vec<String>,
        /// The style variants that can be chosen, by style, then by name.
        #[serde(default)]
        style_variants: Vec<crate::StyleVariantName>,
        /// The options the style in use declares, each with the choice in
        /// effect; empty for a style with none.
        #[serde(default)]
        style_options: Vec<StyleOptionChoice>,
        /// What vaht could not use of the configuration files and left out.
        ///
        /// Each is a sentence; it is empty when all of it is in effect.
        problems: Vec<String>,
    },
    /// A file's schema, for [`Request::ConfigSchema`].
    ConfigSchema {
        /// JSON Schema (draft 2020-12) of the file.
        schema: serde_json::Value,
    },
    /// What a file says now, for [`Request::ConfigRead`].
    ConfigRead {
        /// The key read; none for the whole file.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        path: Option<ConfigPath>,
        /// The effective value, in the file's own shape: every key of
        /// `settings.toml`, and those the file says of another. A key with no
        /// value is `null`.
        value: serde_json::Value,
        /// What vaht defaults to, in the same shape.
        defaults: serde_json::Value,
        /// The keys changed in place and not written, each written as its
        /// parts from the top of the file (`["focus", "model"]`).
        changed: Vec<ConfigPath>,
    },
    /// The files' text, for [`Request::ConfigExport`].
    ConfigExport {
        /// Each file asked for, in TOML.
        files: BTreeMap<ConfigFile, String>,
    },
    /// What changed, or would, for [`Request::ConfigApply`] and
    /// [`Request::ConfigDiff`].
    ConfigChanges {
        /// Each key that says something else; none if nothing does.
        changes: Vec<ConfigChange>,
    },
    /// The bindings, for [`Request::BindingsRead`].
    Bindings {
        /// Each table: `[keys]`, then the key modes by name, then every mouse
        /// context.
        tables: Vec<BindingList>,
        /// What each key mode's popup says, for the modes the file says
        /// anything of.
        #[serde(default)]
        popups: BTreeMap<String, KeyModePopup>,
        /// Whether there is a `bindings.toml`; without one the bindings are
        /// vaht's built-in ones.
        has_file: bool,
        /// Whether there are changes not written.
        state: ConfigState,
    },
    /// The window rules, for [`Request::RulesRead`].
    Rules {
        /// Each rule as the file writes it, in order.
        rules: Vec<serde_json::Value>,
        /// Whether there is a `rules.toml`.
        has_file: bool,
        /// Whether there are changes not written.
        state: ConfigState,
    },
    /// The menus, for [`Request::MenusRead`].
    Menus {
        /// The menus the file defines, each as the file writes it.
        menus: Vec<MenuListing>,
        /// vaht's own menus, as its built-in `menus.toml` writes them.
        ///
        /// The ones the file does not define are the ones in use.
        built_in: Vec<MenuListing>,
        /// The lists an item may generate (`generate = "<name>"`).
        generators: Vec<MenuChoice>,
        /// The window states an item may toggle (`toggle = "<name>"`).
        toggles: Vec<MenuChoice>,
        /// The menu each menu action opens.
        opens: Vec<MenuOpening>,
        /// Whether there is a `menus.toml`.
        has_file: bool,
        /// Whether there are changes not written.
        state: ConfigState,
    },
    /// The answer to [`Request::TakeRuleSubject`].
    RuleSubject {
        /// The application id; none if no rule was asked for since.
        app_id: Option<String>,
    },
    /// The window clicked, for [`Request::PickWindow`]: none if the pick
    /// ended without one.
    PickedWindow {
        /// The window.
        window: Option<PickedWindow>,
    },
    /// The chord recorded, for [`Request::RecordChord`]: none if Escape was
    /// pressed, or the keyboard's focus moved on.
    Chord {
        /// The chord, such as `Super+t`.
        name: Option<String>,
    },
    /// The item chosen, for [`Request::Pick`]: none if the menu was closed
    /// without a choice.
    Picked {
        /// The item, as sent.
        choice: Option<String>,
    },
    /// The command was run, for [`Request::Run`].
    Ran {
        /// The windows it was run on; none for one that needs no window when
        /// none is focused.
        windows: Vec<u64>,
    },
    /// Where the pointer is, for [`Request::Pointer`].
    Pointer {
        /// How far right, in the layout of the outputs, in logical pixels.
        x: i32,
        /// How far down.
        y: i32,
        /// The connector of the output it is on.
        output: Option<String>,
        /// The id of the window under it, its frame included; none over
        /// anything else, or while the session is locked.
        window: Option<u64>,
    },
    /// The request could not be carried out, or was not understood.
    Error {
        /// What kind of failure it is, for a program to tell apart.
        code: ErrorCode,
        /// Why, for a person to read.
        message: String,
    },
}

impl Reply {
    /// Returns the reply to a request that was tried and failed, for the
    /// reason `message`.
    #[must_use]
    pub fn failed(message: impl Into<String>) -> Self {
        Self::Error {
            code: ErrorCode::Failed,
            message: message.into(),
        }
    }
}

/// What kind of failure a [`Reply::Error`] tells of.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub enum ErrorCode {
    /// There is no window the request means.
    NoWindow,
    /// It is not a request, or not a command, vaht knows.
    NotUnderstood,
    /// The asking program may not ask this (`[ipc] allow_commands`).
    Refused,
    /// It was tried and could not be done, or there was nothing to do it to.
    Failed,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn messages_read_as_the_protocol_writes_them() {
        let request: Request = serde_json::from_str(r#"{"request":"run","command":"workspace 2"}"#)
            .expect("the test's JSON has the type's shape");
        assert_eq!(
            request,
            Request::Run {
                command: "workspace 2".into(),
                on: Target::Focused,
            }
        );
        let reply =
            serde_json::to_string(&Reply::Done {}).expect("plain data always converts to JSON");
        assert_eq!(reply, r#"{"reply":"done"}"#);
    }

    #[test]
    fn unknown_requests_and_fields_are_refused() {
        assert!(serde_json::from_str::<Request>(r#"{"request":"dance"}"#).is_err());
        assert!(serde_json::from_str::<Request>(r#"{"request":"version","extra":1}"#).is_err());
    }
}
