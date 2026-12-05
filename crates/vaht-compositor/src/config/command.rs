//! Commands: what a binding, and later a menu item or an IPC request, does
//! (02 §4, 01 §8).
//!
//! A command is written as an action string (`"exec kitty"`), an action
//! table (`{ exec = "kitty" }`), an array meaning a sequence, or a table for
//! a structured form (`{ repeat = "..." }`). Both action forms go through
//! one parser, [`Action::parse`]: a table is turned into the same name and
//! arguments a string has, so the two cannot disagree.

use std::fmt;
use std::num::{NonZeroU32, NonZeroUsize};

use serde::de::{self, Deserializer, MapAccess, SeqAccess, Visitor};
use smithay::utils::{Logical, Point, Rectangle, Size};

mod forms;

pub(crate) use self::forms::{Condition, Delay, Toggle};
use super::bindings::KeyChord;
use super::matcher::WindowMatcher;
use super::overrides::SettingChange;
use crate::backlight::BrightnessChange;
use crate::screenshot::ScreenshotTarget;
use crate::tray::TrayAction;
use crate::window_manager::{
    AlphaChange, ArrangeStyle, Axes, Direction, HorizontalEdge, OutputTarget, ResizeEdges,
    StackLayer, TileCell, VerticalEdge, WorkspaceTarget,
};

/// The windows `next-window` and `previous-window` go through, and in what
/// order: `{ action = "next-window", windows = <matcher>, order = "opening" }`.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub(crate) struct WindowCycle {
    /// Which windows.
    pub(crate) windows: WindowMatcher,
    /// In what order.
    pub(crate) order: CycleOrder,
}

/// The order a window cycle goes in.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) enum CycleOrder {
    /// The order windows last had focus in, most recent first; a cycle
    /// keeps its order until the keys held for it are let go.
    #[default]
    Focus,
    /// The order windows opened in, as the taskbar lists them (Fluxbox's
    /// `{static}`).
    Opening,
}

impl CycleOrder {
    /// Reads `focus` or `opening`.
    fn parse(text: &str) -> Result<Self, String> {
        match text {
            "focus" => Ok(Self::Focus),
            "opening" => Ok(Self::Opening),
            other => Err(format!("`order` is focus or opening, not `{other}`")),
        }
    }
}

/// What to do: an action, or several, or one repeated while a key is held.
///
/// Commands are immutable values; anything that changes while vaht runs (a
/// repeat in progress) is kept by the compositor, so a reload starts it
/// afresh (01 §8).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Command {
    /// One action.
    Run(Action),
    /// Several commands, in order (Fluxbox's `MacroCmd`).
    Sequence(Vec<Command>),
    /// A command run on a key press and again while the key is held
    /// (Fluxbox's `Repeat`); anywhere else it runs once.
    Repeat {
        /// What is repeated.
        command: Box<Command>,
        /// Repeats per second; the keyboard's own rate when absent.
        rate: Option<NonZeroU32>,
    },
    /// Commands run in turn, one each time (Fluxbox's `ToggleCmd`).
    Toggle(Toggle),
    /// One command or another, as a condition holds of the window
    /// (Fluxbox's `If` and `Cond`).
    If {
        /// What is asked of the window.
        condition: Condition,
        /// What runs if it holds.
        then: Box<Command>,
        /// What runs if not, if anything.
        otherwise: Option<Box<Command>>,
    },
    /// A command run on each window matching (Fluxbox's `ForEach`).
    ForEach {
        /// Which windows.
        windows: WindowMatcher,
        /// What runs on each.
        command: Box<Command>,
    },
    /// A command run a while later (Fluxbox's `Delay`).
    Delay(Delay),
}

impl Command {
    /// Returns every action this command can run, its parts' included.
    pub(crate) fn actions(&self) -> Vec<&Action> {
        match self {
            Self::Run(action) => vec![action],
            Self::Sequence(commands) => commands.iter().flat_map(Self::actions).collect(),
            Self::Toggle(toggle) => toggle.commands.iter().flat_map(Self::actions).collect(),
            Self::If {
                then, otherwise, ..
            } => then
                .actions()
                .into_iter()
                .chain(otherwise.iter().flat_map(|command| command.actions()))
                .collect(),
            Self::Repeat { command, .. }
            | Self::ForEach { command, .. }
            | Self::Delay(Delay { command, .. }) => command.actions(),
        }
    }

    /// Returns the names of the menus `custom-menu` opens in this command,
    /// its parts included.
    pub(crate) fn custom_menus(&self) -> Vec<&str> {
        self.actions()
            .into_iter()
            .filter_map(|action| {
                if let Action::OpenMenu(MenuRequest::Custom(name)) = action {
                    Some(name.as_str())
                } else {
                    None
                }
            })
            .collect()
    }

    /// Returns the key modes `key-mode` switches to in this command, its
    /// parts included.
    pub(crate) fn key_modes(&self) -> Vec<&str> {
        self.actions()
            .into_iter()
            .filter_map(|action| {
                if let Action::KeyMode(mode) = action {
                    Some(mode.name.as_str())
                } else {
                    None
                }
            })
            .collect()
    }

    /// Returns whether this command repeats while its key is held.
    pub(crate) const fn repeats(&self) -> bool {
        matches!(self, Self::Repeat { .. })
    }

    /// Builds a command from a table's `entries`: a structured form, or an
    /// action written as `{ name = arguments }`.
    fn from_table(entries: Vec<(String, toml::Value)>) -> Result<Self, String> {
        if let Some((_, repeated)) = entries.iter().find(|(key, _)| key == "repeat") {
            let mut rate = None;
            for (key, value) in &entries {
                match key.as_str() {
                    "repeat" => {}
                    "rate" => rate = Some(Self::repeat_rate(value)?),
                    other => return Err(format!("a repeat has no `{other}`; it takes `rate`")),
                }
            }
            let command: Self = repeated
                .clone()
                .try_into()
                .map_err(|error: toml::de::Error| error.message().to_owned())?;
            if command.repeats() {
                return Err("a repeat inside a repeat".to_owned());
            }
            return Ok(Self::Repeat {
                command: Box::new(command),
                rate,
            });
        }
        if entries.iter().any(|(key, _)| key == "action") {
            return Self::from_action_table(entries);
        }
        let has = |name: &str| entries.iter().any(|(key, _)| key == name);
        if has("toggle") || has("if") || has("for_each") || has("delay_milliseconds") {
            return Self::from_form_table(&entries);
        }
        let mut entries = entries.into_iter();
        let (Some((name, value)), None) = (entries.next(), entries.next()) else {
            return Err(
                "an action table holds exactly one action, such as { exec = \"kitty\" }".to_owned(),
            );
        };
        let arguments = Action::arguments_from_value(&name, &value)?;
        Action::from_parts(&name, &arguments).map(Self::Run)
    }

    /// Builds a structured form: `{ toggle = [..] }`, `{ if = condition,
    /// then = cmd, else = cmd }`, `{ for_each = matcher, do = cmd }` or
    /// `{ delay_milliseconds = n, do = cmd }`.
    fn from_form_table(entries: &[(String, toml::Value)]) -> Result<Self, String> {
        let command = |value: &toml::Value| -> Result<Self, String> {
            value
                .clone()
                .try_into()
                .map_err(|error: toml::de::Error| error.message().to_owned())
        };
        let get = |name: &str| {
            entries
                .iter()
                .find(|(key, _)| key == name)
                .map(|(_, value)| value)
        };
        let only = |allowed: &[&str]| -> Result<(), String> {
            match entries
                .iter()
                .find(|(key, _)| !allowed.contains(&key.as_str()))
            {
                Some((key, _)) => {
                    let others: Vec<String> = allowed[1..]
                        .iter()
                        .map(|other| format!("`{other}`"))
                        .collect();
                    let takes = if others.is_empty() {
                        "nothing else".to_owned()
                    } else {
                        others.join(" and ")
                    };
                    Err(format!(
                        "`{key}` does not go with `{}`, which takes {takes}",
                        allowed[0]
                    ))
                }
                None => Ok(()),
            }
        };
        let body = |form: &str| -> Result<Self, String> {
            get("do")
                .ok_or_else(|| format!("`{form}` needs `do`, the command to run"))
                .and_then(command)
        };
        if let Some(commands) = get("toggle") {
            only(&["toggle"])?;
            let commands = commands
                .as_array()
                .ok_or("`toggle` takes an array of commands")?
                .iter()
                .map(command)
                .collect::<Result<Vec<_>, _>>()?;
            return Toggle::new(commands)
                .map(Self::Toggle)
                .ok_or_else(|| "`toggle` needs a command".to_owned());
        }
        if let Some(condition) = get("if") {
            only(&["if", "then", "else"])?;
            let then = get("then").ok_or("`if` needs `then`")?;
            return Ok(Self::If {
                condition: Condition::from_value(condition)?,
                then: Box::new(command(then)?),
                otherwise: get("else").map(command).transpose()?.map(Box::new),
            });
        }
        if let Some(windows) = get("for_each") {
            only(&["for_each", "do"])?;
            return Ok(Self::ForEach {
                windows: windows
                    .clone()
                    .try_into()
                    .map_err(|error: toml::de::Error| format!("for_each: {}", error.message()))?,
                command: Box::new(body("for_each")?),
            });
        }
        let delay = get("delay_milliseconds").ok_or("not a command form")?;
        only(&["delay_milliseconds", "do"])?;
        let millis = delay
            .as_integer()
            .and_then(|millis| u64::try_from(millis).ok())
            .ok_or("`delay_milliseconds` is a whole number of milliseconds")?;
        Ok(Self::Delay(Delay::new(
            std::time::Duration::from_millis(millis),
            body("delay_milliseconds")?,
        )))
    }

    /// Builds the command of `{ action = "...", windows = matcher }`: an
    /// action, with the windows it is about.
    fn from_action_table(entries: Vec<(String, toml::Value)>) -> Result<Self, String> {
        let mut action = None;
        let mut windows = None;
        let mut order = None;
        for (key, value) in entries {
            match key.as_str() {
                "action" => {
                    let text = value
                        .as_str()
                        .ok_or("`action` is an action string, such as \"next-window\"")?;
                    action = Some(Action::parse(text)?);
                }
                "windows" => {
                    windows = Some(
                        value
                            .try_into::<WindowMatcher>()
                            .map_err(|error| format!("windows: {}", error.message()))?,
                    );
                }
                "order" => {
                    let text = value.as_str().ok_or("`order` is focus or opening")?;
                    order = Some(CycleOrder::parse(text)?);
                }
                other => {
                    return Err(format!(
                        "a table with `action` takes only `windows` and `order` beside it, \
                         not `{other}`"
                    ));
                }
            }
        }
        let action = action.ok_or("`action` is missing")?;
        action.with_cycle(windows, order).map(Self::Run)
    }

    /// Reads a repeat's `rate`: a whole number of repeats per second.
    fn repeat_rate(value: &toml::Value) -> Result<NonZeroU32, String> {
        value
            .as_integer()
            .and_then(|rate| u32::try_from(rate).ok())
            .and_then(NonZeroU32::new)
            .ok_or_else(|| "a repeat's `rate` is a whole number of repeats per second".to_owned())
    }
}

impl<'de> serde::Deserialize<'de> for Command {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        deserializer.deserialize_any(CommandVisitor)
    }
}

/// Reads a command in any of its forms.
struct CommandVisitor;

impl<'de> Visitor<'de> for CommandVisitor {
    type Value = Command;

    fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("a command: an action string, an array of commands, or a table")
    }

    fn visit_str<E: de::Error>(self, text: &str) -> Result<Command, E> {
        Action::parse(text).map(Command::Run).map_err(E::custom)
    }

    fn visit_seq<A: SeqAccess<'de>>(self, mut sequence: A) -> Result<Command, A::Error> {
        let mut commands = Vec::new();
        while let Some(command) = sequence.next_element()? {
            commands.push(command);
        }
        if commands.is_empty() {
            return Err(de::Error::custom("an empty array of commands does nothing"));
        }
        Ok(Command::Sequence(commands))
    }

    fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Command, A::Error> {
        let mut entries: Vec<(String, toml::Value)> = Vec::new();
        while let Some(entry) = map.next_entry()? {
            entries.push(entry);
        }
        Command::from_table(entries).map_err(de::Error::custom)
    }
}

/// One thing vaht can do. The table form's key and the string form's first
/// word are the action's name (02 §4).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Action {
    /// Window management, which the window manager carries out.
    WindowManager(WindowManagerAction),
    /// Runs a command line with `sh -c` (`exec <command line>`).
    Exec(String),
    /// Brings the topmost window of an application forward, as the taskbar
    /// does (restored, its workspace shown, raised, focused), if it has one;
    /// otherwise runs the command line (`focus-or-exec <app id> <command
    /// line>`).
    FocusOrExec {
        /// The application id of the window to look for, compared without
        /// regard to case.
        app_id: String,
        /// What to run when there is none.
        command_line: String,
    },
    /// Moves the window with the pointer while the button that started it
    /// is held; only a mouse binding can start it.
    StartMoving,
    /// Resizes the window with the pointer while the button that started
    /// it is held; only a mouse binding can start it.
    StartResizing(ResizeFrom),
    /// Reads the configuration again.
    Reload,
    /// Gives the windows open the traits the rules say now: frame, layer,
    /// stickiness, opacity and the like. Where a window goes, and how large
    /// it is, are only for a window opening (`reapply-rules`).
    ReapplyRules,
    /// Shows the run dialog: a command line to type and run.
    RunDialog,
    /// Shows the command dialog: a vaht command to type and run.
    CommandDialog,
    /// Shows the settings window: the configuration, to edit.
    Settings,
    /// Shows the title dialog for the window: its title, to change.
    SetTitleDialog,
    /// Uses a style in place of the settings' (`set-style <name>`), until
    /// `save-settings` writes it to `settings.toml`.
    SetStyle(String),
    /// Uses a layout in place of the settings' (`set-layout <name>`), until
    /// `save-settings` writes it to `settings.toml`.
    SetLayout(String),
    /// Changes a setting of `settings.toml` in place (`set-setting <key>
    /// <value>`, the value in TOML or a bare word), until `save-settings`
    /// writes it.
    SetSetting(SettingChange),
    /// Puts a setting of `settings.toml` back to its default, in place
    /// (`unset-setting <key>`), until `save-settings` takes it out of the
    /// file.
    UnsetSetting(SettingChange),
    /// Writes the settings changed in place into the files.
    SaveSettings,
    /// Applies the output profile with this name (`outputs.toml`).
    ApplyProfile(String),
    /// Writes the outputs as they are now as the output profile with this
    /// name (`save-profile <name>`): in place of the one of that name in
    /// `outputs.toml`, or after the others.
    SaveProfile(String),
    /// Asks for a name, in a dialog, and saves the outputs as they are now
    /// as the output profile of that name.
    SaveProfileDialog,
    /// Puts every screen to sleep now, as `wlopm --off` does; any input
    /// wakes them.
    ScreensOff,
    /// Makes the laptop screen brighter, dimmer or a percent bright
    /// (`brightness up 10`, `brightness down`, `brightness set 50`).
    Brightness(BrightnessChange),
    /// Saves what every output, the output the pointer is on, or the
    /// focused window (with its frame or without) shows as a PNG file, in
    /// the directory given or `Screenshots` in the pictures directory.
    Screenshot {
        /// What to shoot.
        target: ScreenshotTarget,
        /// The directory to save in, if not the usual one.
        directory: Option<String>,
    },
    /// Applies the next output profile whose outputs are connected.
    CycleProfile,
    /// Makes the next output primary.
    CyclePrimaryOutput,
    /// Makes the output on this connector primary.
    SetPrimaryOutput(String),
    /// Stops vaht.
    Exit,
    /// Sets an environment variable for programs vaht starts from now on.
    SetEnvironment {
        /// The variable.
        name: String,
        /// Its value.
        value: String,
    },
    /// Opens a menu at the pointer, closing any open.
    OpenMenu(MenuRequest),
    /// Closes every menu.
    HideMenus,
    /// Something done with the taskbar.
    Taskbar(TaskbarAction),
    /// Makes the keys bound in `[key_modes.<name>]` the only ones bound,
    /// until the mode's end key goes back to `[keys]` (`key-mode <name>
    /// [<end chord>]`, Escape unless given; `key-mode default` goes back).
    KeyMode(KeyModeSwitch),
}

/// An action on the taskbar.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum TaskbarAction {
    /// Turns the taskbar off, or on again (`toggle-taskbar`).
    Toggle,
    /// Activates or minimizes the window of the window list entry with
    /// this number, from 1 at the left, as clicking it does
    /// (`activate-window-list-entry <n>`).
    ActivateEntry(NonZeroUsize),
    /// Asks the tray item with this number, from 1 at the left, for its
    /// main action (`activate-tray-item <n>`) or its menu
    /// (`tray-item-menu <n>`).
    TrayItem {
        /// The item's number.
        number: NonZeroUsize,
        /// What it is asked.
        request: TrayRequest,
    },
    /// Shows the taskbar on another output (`taskbar-to-output
    /// next|previous|<head>|<connector>`), until `save-settings` writes it
    /// as `taskbar.output`.
    ToOutput(TaskbarOutput),
}

impl TaskbarAction {
    /// Builds the taskbar action `name` with `arguments`, if `name` is one.
    fn from_parts(name: &str, arguments: &str) -> Option<Result<Self, String>> {
        let number = || {
            arguments.parse().map_err(|_not_a_number| {
                format!("`{name}` takes a number from 1, not `{arguments}`")
            })
        };
        let tray_item = |request| number().map(|number| Self::TrayItem { number, request });
        Some(match name {
            "toggle-taskbar" => no_arguments(name, arguments).map(|()| Self::Toggle),
            "activate-window-list-entry" => number().map(Self::ActivateEntry),
            "activate-tray-item" => tray_item(TrayRequest::Activate),
            "tray-item-menu" => tray_item(TrayRequest::Menu),
            "taskbar-to-output" => TaskbarOutput::parse(arguments).map(Self::ToOutput),
            _ => return None,
        })
    }
}

impl fmt::Display for TaskbarAction {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Toggle => formatter.write_str("toggle-taskbar"),
            Self::ActivateEntry(number) => write!(formatter, "activate-window-list-entry {number}"),
            Self::TrayItem {
                number,
                request: TrayRequest::Activate,
            } => write!(formatter, "activate-tray-item {number}"),
            Self::TrayItem {
                number,
                request: TrayRequest::Menu,
            } => write!(formatter, "tray-item-menu {number}"),
            Self::ToOutput(output) => write!(formatter, "taskbar-to-output {output}"),
        }
    }
}

/// What a tray item is asked by an action.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum TrayRequest {
    /// Its main action, as a left click asks (`activate-tray-item`).
    Activate,
    /// Its menu, as a right click asks (`tray-item-menu`).
    Menu,
}

impl TrayRequest {
    /// Returns what the item is asked.
    pub(crate) const fn action(self) -> TrayAction {
        match self {
            Self::Activate => TrayAction::Activate,
            Self::Menu => TrayAction::ContextMenu,
        }
    }
}

/// Which output `taskbar-to-output` shows the taskbar on.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum TaskbarOutput {
    /// A head, from the taskbar's output as `send-to-output` counts them.
    Head(OutputTarget),
    /// The output on this connector.
    Connector(String),
}

impl TaskbarOutput {
    /// Reads `next`, `previous`, a head from 1 or a connector.
    fn parse(arguments: &str) -> Result<Self, String> {
        match arguments {
            "" => Err(
                "`taskbar-to-output` takes next, previous, a head from 1 or a connector".to_owned(),
            ),
            "next" => Ok(Self::Head(OutputTarget::Next)),
            "previous" => Ok(Self::Head(OutputTarget::Previous)),
            connector if connector.contains(char::is_whitespace) => {
                Err(format!("`{connector}` is not an output's connector"))
            }
            other => Ok(other.parse::<NonZeroUsize>().map_or_else(
                |_connector| Self::Connector(other.to_owned()),
                |head| Self::Head(OutputTarget::Head(head)),
            )),
        }
    }
}

impl fmt::Display for TaskbarOutput {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Head(OutputTarget::Next) => formatter.write_str("next"),
            Self::Head(OutputTarget::Previous) => formatter.write_str("previous"),
            Self::Head(OutputTarget::Head(head)) => head.fmt(formatter),
            Self::Connector(connector) => formatter.write_str(connector),
        }
    }
}

/// A switch to a key mode.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct KeyModeSwitch {
    /// The mode's name; [`Self::DEFAULT`] is `[keys]`.
    pub(crate) name: String,
    /// The key that goes back to `[keys]`, unless the mode binds it.
    pub(crate) end: KeyChord,
}

impl KeyModeSwitch {
    /// The name of the mode `[keys]` binds.
    pub(crate) const DEFAULT: &str = "default";

    /// Reads `<name> [<end chord>]`.
    fn parse(arguments: &str) -> Result<Self, String> {
        let mut words = arguments.split_whitespace();
        let (Some(name), end, None) = (words.next(), words.next(), words.next()) else {
            return Err(
                "`key-mode` takes a mode's name, then optionally the key that ends it".to_owned(),
            );
        };
        let end = end.map_or(Ok(KeyChord::escape()), KeyChord::parse)?;
        Ok(Self {
            name: name.to_owned(),
            end,
        })
    }

    /// Returns whether this goes back to `[keys]`.
    pub(crate) fn is_default(&self) -> bool {
        self.name == Self::DEFAULT
    }
}

impl fmt::Display for KeyModeSwitch {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.name)?;
        if self.end != KeyChord::escape() {
            write!(formatter, " {}", self.end)?;
        }
        Ok(())
    }
}

/// Which menu an action opens.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum MenuRequest {
    /// `[menu.root]` (`root-menu`).
    Root,
    /// `[menu.window]`, about the window (`window-menu`).
    Window,
    /// `[menu.workspace]` (`workspace-menu`).
    Workspace,
    /// Every window (`window-list-menu`).
    WindowList,
    /// `[menu.<name>]` (`custom-menu <name>`).
    Custom(String),
}

/// An action on windows, workspaces or focus: everything the window
/// manager decides alone ([`crate::window_manager::WindowManager::run`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum WindowManagerAction {
    /// Asks the window to close.
    Close,
    /// Ends the window's program.
    Kill,
    /// Moves the window above all others.
    Raise,
    /// Moves the window below all others.
    Lower,
    /// Gives the window keyboard focus.
    Focus,
    /// Toggles maximizing the window along the axes (`maximize`, or
    /// `maximize horizontal|vertical`).
    Maximize(Axes),
    /// Minimizes the window.
    Minimize,
    /// Toggles the window covering the whole output.
    Fullscreen,
    /// Toggles rolling the window up into its titlebar.
    Shade,
    /// Toggles showing the window on every workspace.
    Stick,
    /// Toggles the window showing only the wallpaper through its
    /// transparent parts, not the windows behind it.
    PseudoTransparent,
    /// Places the window on a cell of the usable area, given in thousandths
    /// of its width and height (`tile <x> <y> <width> <height>`; the left
    /// half is `tile 0 0 500 1000`).
    Tile(TileCell),
    /// Takes one step of the snap ladder (`snap-step left|right|up|down`).
    SnapStep(Direction),
    /// Moves the window by a distance (`move <dx> <dy>`).
    Move(Point<i32, Logical>),
    /// Moves the window's frame to a position (`move-to <x> <y>`).
    MoveTo(Point<i32, Logical>),
    /// Grows the window's content by a width and height, which may be
    /// negative (`resize <dw> <dh>`).
    Resize(Point<i32, Logical>),
    /// Sizes the window's content (`resize-to <width> <height>`).
    ResizeTo(Size<i32, Logical>),
    /// Shows a workspace (`workspace <n|next|previous|last>`).
    Workspace(WorkspaceTarget),
    /// Puts the window on a workspace (`send-to-workspace <target>`).
    SendToWorkspace(WorkspaceTarget),
    /// Puts the window on a workspace and shows that workspace
    /// (`take-to-workspace <target>`).
    TakeToWorkspace(WorkspaceTarget),
    /// Adds a workspace at the end.
    AddWorkspace,
    /// Removes the last workspace; its windows move to the one before.
    RemoveLastWorkspace,
    /// Focuses and raises the next window, among those matching, in the
    /// cycle's order.
    NextWindow(WindowCycle),
    /// Focuses and raises the previous window among those matching.
    PreviousWindow(WindowCycle),
    /// Minimizes every window on the workspace, or restores them if they
    /// all are.
    ShowDesktop,
    /// Gives the window a title of vaht's (`set-title <title>`), or its
    /// program's again (`set-title`).
    SetTitle(Option<String>),
    /// Moves the window to a stacking layer (`set-layer <layer>`:
    /// above-dock, dock, top, normal, bottom or desktop).
    SetLayer(StackLayer),
    /// Changes the window's opacity (`set-alpha [<both> | <focused>
    /// <unfocused>]`, each 0 to 255 or a change like `+10`; nothing goes
    /// back to the settings').
    SetAlpha(AlphaChange),
    /// Focuses and raises the nearest window shown in a direction from the
    /// focused one (`focus-direction left|right|up|down`).
    FocusDirection(Direction),
    /// Marks the window with a key, any word (`mark-window <key>`); a key
    /// marks one window at a time.
    MarkWindow(String),
    /// Brings forward the window a key marks (`go-to-marked-window <key>`).
    GoToMarkedWindow(String),
    /// Shows the window without its frame, or with it again.
    ToggleFrame,
    /// Tiles the windows shown on the window's output (`arrange
    /// grid|columns|rows`).
    Arrange(ArrangeStyle),
    /// Names the workspace shown (`rename-workspace <name>`), until the
    /// settings are read again.
    RenameWorkspace(String),
    /// Moves the window to another output (`send-to-output
    /// next|previous|<head>`, heads numbered from 1 left to right).
    SendToOutput(OutputTarget),
}

impl Action {
    /// Parses the string form: the action's name, then its arguments.
    pub(crate) fn parse(text: &str) -> Result<Self, String> {
        let text = text.trim();
        let (name, arguments) = text
            .split_once(char::is_whitespace)
            .map_or((text, ""), |(name, arguments)| (name, arguments.trim()));
        Self::from_parts(name, arguments)
    }

    /// Builds the action `name` with `arguments`, as written after it.
    fn from_parts(name: &str, arguments: &str) -> Result<Self, String> {
        let without_arguments = |action: Self| no_arguments(name, arguments).map(|()| action);
        match name {
            "exec" if arguments.is_empty() => Err("`exec` needs a command line".to_owned()),
            "exec" => Ok(Self::Exec(arguments.to_owned())),
            "focus-or-exec" => {
                let (app_id, command_line) = arguments
                    .split_once(char::is_whitespace)
                    .map(|(app_id, command_line)| (app_id, command_line.trim()))
                    .filter(|(_, command_line)| !command_line.is_empty())
                    .ok_or_else(|| {
                        "`focus-or-exec` needs an application id, then a command line".to_owned()
                    })?;
                Ok(Self::FocusOrExec {
                    app_id: app_id.to_owned(),
                    command_line: command_line.to_owned(),
                })
            }
            "start-moving" => without_arguments(Self::StartMoving),
            "start-resizing" => ResizeFrom::parse(arguments).map(Self::StartResizing),
            "reload" => without_arguments(Self::Reload),
            "run-dialog" => without_arguments(Self::RunDialog),
            "command-dialog" => without_arguments(Self::CommandDialog),
            "settings" => without_arguments(Self::Settings),
            "set-title-dialog" => without_arguments(Self::SetTitleDialog),
            "set-style" if arguments.is_empty() => {
                Err("`set-style` needs a style's name".to_owned())
            }
            "set-style" => Ok(Self::SetStyle(arguments.to_owned())),
            "set-layout" if arguments.is_empty() => {
                Err("`set-layout` needs a layout's name".to_owned())
            }
            "set-layout" => Ok(Self::SetLayout(arguments.to_owned())),
            "save-settings" => without_arguments(Self::SaveSettings),
            "unset-setting" => SettingChange::parse_unset(arguments).map(Self::UnsetSetting),
            "reapply-rules" => without_arguments(Self::ReapplyRules),
            "set-setting" => SettingChange::parse(arguments).map(Self::SetSetting),
            "apply-profile" if arguments.is_empty() => {
                Err("`apply-profile` needs a profile's name".to_owned())
            }
            "apply-profile" => Ok(Self::ApplyProfile(arguments.to_owned())),
            "save-profile" if arguments.is_empty() => {
                Err("`save-profile` needs the name of the profile".to_owned())
            }
            "save-profile" => Ok(Self::SaveProfile(arguments.to_owned())),
            "save-profile-dialog" => without_arguments(Self::SaveProfileDialog),
            "brightness" => BrightnessChange::parse(arguments).map(Self::Brightness),
            "screens-off" => without_arguments(Self::ScreensOff),
            "screenshot" => ScreenshotTarget::parse(arguments)
                .map(|(target, directory)| Self::Screenshot { target, directory }),
            "cycle-profile" => without_arguments(Self::CycleProfile),
            "cycle-primary-output" => without_arguments(Self::CyclePrimaryOutput),
            "set-primary-output" if arguments.is_empty() => {
                Err("`set-primary-output` needs an output's connector, such as HDMI-A-1".to_owned())
            }
            "set-primary-output" => Ok(Self::SetPrimaryOutput(arguments.to_owned())),
            "root-menu" => without_arguments(Self::OpenMenu(MenuRequest::Root)),
            "window-menu" => without_arguments(Self::OpenMenu(MenuRequest::Window)),
            "workspace-menu" => without_arguments(Self::OpenMenu(MenuRequest::Workspace)),
            "window-list-menu" => without_arguments(Self::OpenMenu(MenuRequest::WindowList)),
            "custom-menu" if arguments.is_empty() => {
                Err("`custom-menu` needs the menu's name, as [menu.<name>] has it".to_owned())
            }
            "custom-menu" => Ok(Self::OpenMenu(MenuRequest::Custom(arguments.to_owned()))),
            "hide-menus" => without_arguments(Self::HideMenus),
            "key-mode" => KeyModeSwitch::parse(arguments).map(Self::KeyMode),
            "exit" => without_arguments(Self::Exit),
            "set-environment" => {
                let (variable, value) = arguments
                    .split_once(char::is_whitespace)
                    .map_or((arguments, ""), |(variable, value)| {
                        (variable, value.trim())
                    });
                if variable.is_empty() || variable.contains('=') {
                    return Err(
                        "`set-environment` needs a variable name, then its value".to_owned()
                    );
                }
                Ok(Self::SetEnvironment {
                    name: variable.to_owned(),
                    value: value.to_owned(),
                })
            }
            _ => match TaskbarAction::from_parts(name, arguments) {
                Some(taskbar) => taskbar.map(Self::Taskbar),
                None => WindowManagerAction::from_parts(name, arguments).map(Self::WindowManager),
            },
        }
    }

    /// Returns the action going through the windows `windows` matches in
    /// `order`, for the actions that cycle through windows.
    fn with_cycle(
        self,
        windows: Option<WindowMatcher>,
        order: Option<CycleOrder>,
    ) -> Result<Self, String> {
        use WindowManagerAction::{NextWindow, PreviousWindow};
        if windows.is_none() && order.is_none() {
            return Ok(self);
        }
        let cycle = |given: WindowCycle| WindowCycle {
            windows: windows.unwrap_or(given.windows),
            order: order.unwrap_or(given.order),
        };
        if let Self::WindowManager(NextWindow(given)) = self {
            return Ok(Self::WindowManager(NextWindow(cycle(given))));
        }
        if let Self::WindowManager(PreviousWindow(given)) = self {
            return Ok(Self::WindowManager(PreviousWindow(cycle(given))));
        }
        Err(format!("`{}` takes no `windows` or `order`", self.name()))
    }

    /// Returns the action's name, the first word of its string form.
    fn name(&self) -> String {
        let written = self.to_string();
        written
            .split_whitespace()
            .next()
            .unwrap_or_default()
            .to_owned()
    }

    /// Returns the arguments an action table's `value` gives action `name`, as
    /// the string form would write them.
    fn arguments_from_value(name: &str, value: &toml::Value) -> Result<String, String> {
        match value {
            toml::Value::String(text) => Ok(text.clone()),
            toml::Value::Integer(number) => Ok(number.to_string()),
            toml::Value::Table(table) if table.is_empty() => Ok(String::new()),
            toml::Value::Table(table) if name == "set-setting" => {
                let (Some(toml::Value::String(key)), Some(value), 2) =
                    (table.get("key"), table.get("value"), table.len())
                else {
                    return Err(
                        "set-setting takes { key = \"focus.model\", value = \"sloppy\" }"
                            .to_owned(),
                    );
                };
                Ok(format!("{key} {value}"))
            }
            toml::Value::Table(table) if name == "set-environment" => {
                let field = |key: &str| {
                    table.get(key).and_then(toml::Value::as_str).ok_or_else(|| {
                        "set-environment takes { name = \"NAME\", value = \"value\" }".to_owned()
                    })
                };
                if table.len() != 2 {
                    return Err("set-environment takes only `name` and `value`".to_owned());
                }
                Ok(format!("{} {}", field("name")?, field("value")?))
            }
            toml::Value::Table(_)
            | toml::Value::Float(_)
            | toml::Value::Boolean(_)
            | toml::Value::Datetime(_)
            | toml::Value::Array(_) => Err(format!(
                "the arguments of `{name}` are a string, a number, or {{}} for none"
            )),
        }
    }
}

/// The names of every action, as a command or a binding writes them,
/// sorted: what `vaht run` completes. A test keeps it in step with the
/// parser.
pub const ACTION_NAMES: [&str; 73] = [
    "activate-tray-item",
    "activate-window-list-entry",
    "add-workspace",
    "apply-profile",
    "arrange",
    "brightness",
    "close",
    "command-dialog",
    "custom-menu",
    "cycle-primary-output",
    "cycle-profile",
    "exec",
    "exit",
    "focus",
    "focus-direction",
    "focus-or-exec",
    "fullscreen",
    "go-to-marked-window",
    "hide-menus",
    "key-mode",
    "kill",
    "lower",
    "mark-window",
    "maximize",
    "minimize",
    "move",
    "move-to",
    "next-window",
    "previous-window",
    "pseudo-transparent",
    "raise",
    "reapply-rules",
    "reload",
    "remove-last-workspace",
    "rename-workspace",
    "resize",
    "resize-to",
    "root-menu",
    "run-dialog",
    "save-profile",
    "save-profile-dialog",
    "save-settings",
    "screens-off",
    "screenshot",
    "send-to-output",
    "send-to-workspace",
    "set-alpha",
    "set-environment",
    "set-layer",
    "set-layout",
    "set-primary-output",
    "set-setting",
    "set-style",
    "set-title",
    "set-title-dialog",
    "settings",
    "shade",
    "show-desktop",
    "snap-step",
    "start-moving",
    "start-resizing",
    "stick",
    "take-to-workspace",
    "taskbar-to-output",
    "tile",
    "toggle-frame",
    "toggle-taskbar",
    "tray-item-menu",
    "unset-setting",
    "window-list-menu",
    "window-menu",
    "workspace",
    "workspace-menu",
];

/// The string form, which is what vaht writes (02 §4).
impl fmt::Display for Action {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::WindowManager(action) => action.fmt(formatter),
            Self::Exec(command_line) => write!(formatter, "exec {command_line}"),
            Self::FocusOrExec {
                app_id,
                command_line,
            } => write!(formatter, "focus-or-exec {app_id} {command_line}"),
            Self::StartMoving => formatter.write_str("start-moving"),
            Self::StartResizing(from) => write!(formatter, "start-resizing {from}"),
            Self::Reload => formatter.write_str("reload"),
            Self::RunDialog => formatter.write_str("run-dialog"),
            Self::CommandDialog => formatter.write_str("command-dialog"),
            Self::Settings => formatter.write_str("settings"),
            Self::SetTitleDialog => formatter.write_str("set-title-dialog"),
            Self::SetStyle(name) => write!(formatter, "set-style {name}"),
            Self::SetLayout(name) => write!(formatter, "set-layout {name}"),
            Self::SaveSettings => formatter.write_str("save-settings"),
            Self::UnsetSetting(change) => write!(formatter, "unset-setting {change}"),
            Self::ReapplyRules => formatter.write_str("reapply-rules"),
            Self::SetSetting(change) => write!(formatter, "set-setting {change}"),
            Self::ApplyProfile(name) => write!(formatter, "apply-profile {name}"),
            Self::SaveProfile(name) => write!(formatter, "save-profile {name}"),
            Self::SaveProfileDialog => formatter.write_str("save-profile-dialog"),
            Self::Brightness(change) => change.fmt(formatter),
            Self::ScreensOff => formatter.write_str("screens-off"),
            Self::Screenshot { target, directory } => match directory {
                Some(directory) => write!(formatter, "screenshot {target} {directory}"),
                None => write!(formatter, "screenshot {target}"),
            },
            Self::CycleProfile => formatter.write_str("cycle-profile"),
            Self::CyclePrimaryOutput => formatter.write_str("cycle-primary-output"),
            Self::SetPrimaryOutput(connector) => {
                write!(formatter, "set-primary-output {connector}")
            }
            Self::Exit => formatter.write_str("exit"),
            Self::SetEnvironment { name, value } => {
                write!(formatter, "set-environment {name} {value}")
            }
            Self::OpenMenu(MenuRequest::Root) => formatter.write_str("root-menu"),
            Self::OpenMenu(MenuRequest::Window) => formatter.write_str("window-menu"),
            Self::OpenMenu(MenuRequest::Workspace) => formatter.write_str("workspace-menu"),
            Self::OpenMenu(MenuRequest::WindowList) => formatter.write_str("window-list-menu"),
            Self::OpenMenu(MenuRequest::Custom(name)) => write!(formatter, "custom-menu {name}"),
            Self::HideMenus => formatter.write_str("hide-menus"),
            Self::Taskbar(action) => action.fmt(formatter),
            Self::KeyMode(mode) => write!(formatter, "key-mode {mode}"),
        }
    }
}

impl WindowManagerAction {
    /// Builds the window-management action `name` with `arguments`, as
    /// written after it.
    fn from_parts(name: &str, arguments: &str) -> Result<Self, String> {
        let without_arguments = |action: Self| no_arguments(name, arguments).map(|()| action);
        match name {
            "close" => without_arguments(Self::Close),
            "kill" => without_arguments(Self::Kill),
            "raise" => without_arguments(Self::Raise),
            "lower" => without_arguments(Self::Lower),
            "focus" => without_arguments(Self::Focus),
            "maximize" if arguments.is_empty() => Ok(Self::Maximize(Axes::Both)),
            "maximize" => match arguments.parse() {
                Ok(axes @ (Axes::Horizontal | Axes::Vertical)) => Ok(Self::Maximize(axes)),
                Ok(Axes::Both) | Err(_) => Err(format!(
                    "`maximize` takes nothing, horizontal or vertical, not `{arguments}`"
                )),
            },
            "minimize" => without_arguments(Self::Minimize),
            "fullscreen" => without_arguments(Self::Fullscreen),
            "shade" => without_arguments(Self::Shade),
            "stick" => without_arguments(Self::Stick),
            "pseudo-transparent" => without_arguments(Self::PseudoTransparent),
            "snap-step" => arguments.parse().map(Self::SnapStep).map_err(|_unknown| {
                format!("`snap-step` takes left, right, up or down, not `{arguments}`")
            }),
            "tile" => Self::cell(arguments).map(Self::Tile),
            "set-alpha" => AlphaChange::parse(arguments).map(Self::SetAlpha),
            "set-layer" => arguments.parse().map(Self::SetLayer),
            "set-title" => Ok(Self::SetTitle(
                (!arguments.is_empty()).then(|| arguments.to_owned()),
            )),
            "move" => Self::pair(name, arguments).map(|(x, y)| Self::Move((x, y).into())),
            "move-to" => Self::pair(name, arguments).map(|(x, y)| Self::MoveTo((x, y).into())),
            "resize" => Self::pair(name, arguments).map(|(x, y)| Self::Resize((x, y).into())),
            "resize-to" => match Self::pair(name, arguments)? {
                (width, height) if width > 0 && height > 0 => {
                    Ok(Self::ResizeTo((width, height).into()))
                }
                _ => Err("`resize-to` takes a width and height above 0".to_owned()),
            },
            "workspace" => arguments.parse().map(Self::Workspace),
            "send-to-workspace" => arguments.parse().map(Self::SendToWorkspace),
            "take-to-workspace" => arguments.parse().map(Self::TakeToWorkspace),
            "add-workspace" => without_arguments(Self::AddWorkspace),
            "remove-last-workspace" => without_arguments(Self::RemoveLastWorkspace),
            "next-window" => without_arguments(Self::NextWindow(WindowCycle::default())),
            "previous-window" => without_arguments(Self::PreviousWindow(WindowCycle::default())),
            "show-desktop" => without_arguments(Self::ShowDesktop),
            "focus-direction" => arguments
                .parse()
                .map(Self::FocusDirection)
                .map_err(|_unknown| {
                    format!("`focus-direction` takes left, right, up or down, not `{arguments}`")
                }),
            "mark-window" | "go-to-marked-window" if arguments.is_empty() => {
                Err(format!("`{name}` needs a key, such as `mark-window a`"))
            }
            "mark-window" => Ok(Self::MarkWindow(arguments.to_owned())),
            "toggle-frame" => without_arguments(Self::ToggleFrame),
            "arrange" if arguments.is_empty() => Ok(Self::Arrange(ArrangeStyle::Grid)),
            "arrange" => arguments.parse().map(Self::Arrange).map_err(|_unknown| {
                format!("`arrange` takes grid, columns or rows, not `{arguments}`")
            }),
            "rename-workspace" if arguments.is_empty() => {
                Err("`rename-workspace` needs the workspace's new name".to_owned())
            }
            "rename-workspace" => Ok(Self::RenameWorkspace(arguments.to_owned())),
            "send-to-output" => match arguments {
                "next" => Ok(Self::SendToOutput(OutputTarget::Next)),
                "previous" => Ok(Self::SendToOutput(OutputTarget::Previous)),
                head => head
                    .parse::<NonZeroUsize>()
                    .map(|head| Self::SendToOutput(OutputTarget::Head(head)))
                    .map_err(|_not_a_head| {
                        format!(
                            "`send-to-output` takes next, previous or a head from 1, \
                             not `{arguments}`"
                        )
                    }),
            },
            "go-to-marked-window" => Ok(Self::GoToMarkedWindow(arguments.to_owned())),
            "restart" | "reload-style" => Err(format!(
                "`{name}`: `reload` reads every file again, the style too; a Wayland compositor \
                 cannot restart without closing every window"
            )),
            _ => Err(format!("unknown action `{name}`")),
        }
    }

    /// Parses two whole numbers, as `move`, `move-to`, `resize` and
    /// `resize-to` take.
    fn pair(name: &str, arguments: &str) -> Result<(i32, i32), String> {
        let numbers: Vec<i32> = arguments
            .split_whitespace()
            .map(str::parse)
            .collect::<Result<_, _>>()
            .map_err(|_not_a_number| format!("`{name}` takes two whole numbers"))?;
        match numbers.as_slice() {
            [first, second] => Ok((*first, *second)),
            _ => Err(format!("`{name}` takes two whole numbers")),
        }
    }

    /// Parses `tile`'s cell: four thousandths of the usable area.
    fn cell(arguments: &str) -> Result<TileCell, String> {
        let numbers: Option<Vec<u16>> = arguments
            .split_whitespace()
            .map(|number| number.parse().ok())
            .collect();
        match numbers.as_deref() {
            Some(&[x, y, width, height]) => TileCell::new(x, y, width, height),
            Some(_) | None => None,
        }
        .ok_or_else(|| {
            "`tile` takes x, y, width and height in thousandths of the usable area, \
             within 0 to 1000, such as `tile 0 0 500 1000`"
                .to_owned()
        })
    }
}

/// The string form, which is what vaht writes (02 §4).
impl fmt::Display for WindowManagerAction {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Close => formatter.write_str("close"),
            Self::Kill => formatter.write_str("kill"),
            Self::Raise => formatter.write_str("raise"),
            Self::Lower => formatter.write_str("lower"),
            Self::Focus => formatter.write_str("focus"),
            Self::Maximize(Axes::Both) => formatter.write_str("maximize"),
            Self::Maximize(axes) => write!(formatter, "maximize {axes}"),
            Self::Minimize => formatter.write_str("minimize"),
            Self::Fullscreen => formatter.write_str("fullscreen"),
            Self::Shade => formatter.write_str("shade"),
            Self::Stick => formatter.write_str("stick"),
            Self::PseudoTransparent => formatter.write_str("pseudo-transparent"),
            Self::Tile(cell) => write!(formatter, "tile {cell}"),
            Self::SnapStep(direction) => write!(formatter, "snap-step {direction}"),
            Self::Move(distance) => write!(formatter, "move {} {}", distance.x, distance.y),
            Self::MoveTo(position) => write!(formatter, "move-to {} {}", position.x, position.y),
            Self::Resize(growth) => write!(formatter, "resize {} {}", growth.x, growth.y),
            Self::ResizeTo(size) => write!(formatter, "resize-to {} {}", size.w, size.h),
            Self::Workspace(target) => write!(formatter, "workspace {target}"),
            Self::SendToWorkspace(target) => write!(formatter, "send-to-workspace {target}"),
            Self::TakeToWorkspace(target) => write!(formatter, "take-to-workspace {target}"),
            Self::AddWorkspace => formatter.write_str("add-workspace"),
            Self::RemoveLastWorkspace => formatter.write_str("remove-last-workspace"),
            // The string form has no matcher; vaht writes a table for one.
            Self::NextWindow(_) => formatter.write_str("next-window"),
            Self::PreviousWindow(_) => formatter.write_str("previous-window"),
            Self::ShowDesktop => formatter.write_str("show-desktop"),
            Self::SetAlpha(change) => write!(formatter, "{change}"),
            Self::SetLayer(layer) => write!(formatter, "set-layer {layer}"),
            Self::SetTitle(None) => formatter.write_str("set-title"),
            Self::SetTitle(Some(title)) => write!(formatter, "set-title {title}"),
            Self::FocusDirection(direction) => write!(formatter, "focus-direction {direction}"),
            Self::MarkWindow(key) => write!(formatter, "mark-window {key}"),
            Self::GoToMarkedWindow(key) => write!(formatter, "go-to-marked-window {key}"),
            Self::ToggleFrame => formatter.write_str("toggle-frame"),
            Self::Arrange(style) => write!(formatter, "arrange {style}"),
            Self::RenameWorkspace(name) => write!(formatter, "rename-workspace {name}"),
            Self::SendToOutput(OutputTarget::Next) => formatter.write_str("send-to-output next"),
            Self::SendToOutput(OutputTarget::Previous) => {
                formatter.write_str("send-to-output previous")
            }
            Self::SendToOutput(OutputTarget::Head(head)) => {
                write!(formatter, "send-to-output {head}")
            }
        }
    }
}

/// Returns an error unless `arguments`, written after action `name`, are
/// empty.
fn no_arguments(name: &str, arguments: &str) -> Result<(), String> {
    if arguments.is_empty() {
        Ok(())
    } else {
        Err(format!("`{name}` takes no arguments"))
    }
}

/// Which edges a resize started by `start-resizing` drags.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ResizeFrom {
    /// The corner nearest the pointer (the default).
    NearestCorner,
    /// The given edges.
    Edges(ResizeEdges),
}

impl ResizeFrom {
    /// The argument names and the edges they mean.
    const EDGES: [(&str, HorizontalEdge, VerticalEdge); 8] = [
        ("top-left", HorizontalEdge::Left, VerticalEdge::Top),
        ("top", HorizontalEdge::None, VerticalEdge::Top),
        ("top-right", HorizontalEdge::Right, VerticalEdge::Top),
        ("left", HorizontalEdge::Left, VerticalEdge::None),
        ("right", HorizontalEdge::Right, VerticalEdge::None),
        ("bottom-left", HorizontalEdge::Left, VerticalEdge::Bottom),
        ("bottom", HorizontalEdge::None, VerticalEdge::Bottom),
        ("bottom-right", HorizontalEdge::Right, VerticalEdge::Bottom),
    ];

    /// Returns the edges a resize of a window whose frame covers `outer`
    /// drags, with the pointer at `pointer`.
    pub(crate) fn edges(
        self,
        outer: Rectangle<i32, Logical>,
        pointer: Point<f64, Logical>,
    ) -> ResizeEdges {
        match self {
            Self::NearestCorner => ResizeEdges::nearest_corner(outer, pointer),
            Self::Edges(edges) => edges,
        }
    }

    /// Parses `start-resizing`'s argument; none means the nearest corner.
    fn parse(argument: &str) -> Result<Self, String> {
        if argument.is_empty() || argument == "nearest-corner" {
            return Ok(Self::NearestCorner);
        }
        Self::EDGES
            .iter()
            .find(|(name, ..)| *name == argument)
            .map(|&(_, horizontal, vertical)| {
                Self::Edges(ResizeEdges {
                    horizontal,
                    vertical,
                })
            })
            .ok_or_else(|| {
                format!(
                    "`start-resizing` takes nearest-corner, top-left, top, top-right, left, \
                     right, bottom-left, bottom or bottom-right, not `{argument}`"
                )
            })
    }
}

impl fmt::Display for ResizeFrom {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let name = match self {
            Self::NearestCorner => "nearest-corner",
            Self::Edges(edges) => Self::EDGES
                .iter()
                .find(|&&(_, horizontal, vertical)| {
                    edges.horizontal == horizontal && edges.vertical == vertical
                })
                .map_or("nearest-corner", |(name, ..)| *name),
        };
        formatter.write_str(name)
    }
}

#[cfg(test)]
mod tests {
    use rstest::rstest;

    use super::*;

    /// Reads `toml` as a command value, or why not.
    fn form(toml: &str) -> Result<Command, String> {
        #[derive(serde::Deserialize)]
        struct Holder {
            /// The command.
            command: Command,
        }
        toml::from_str::<Holder>(&format!("command = {toml}"))
            .map(|holder| holder.command)
            .map_err(|error| error.message().to_owned())
    }

    #[test]
    fn the_command_forms_are_read() {
        assert!(matches!(
            form("{ toggle = [\"raise\", \"lower\"] }"),
            Ok(Command::Toggle(_))
        ));
        assert!(matches!(
            form(
                "{ if = { any = [{ app_id = \"kitty\" }, { not = { title = \"x\" } }] }, then = \"close\" }"
            ),
            Ok(Command::If {
                otherwise: None,
                ..
            })
        ));
        assert!(matches!(
            form("{ for_each = { app_id = \"kitty\" }, do = \"minimize\" }"),
            Ok(Command::ForEach { .. })
        ));
        assert!(matches!(
            form("{ delay_milliseconds = 50, do = \"raise\" }"),
            Ok(Command::Delay(_))
        ));
    }

    #[test]
    fn a_form_missing_or_mixing_parts_is_refused() {
        assert!(form("{ toggle = [] }").is_err(), "nothing to toggle");
        assert!(form("{ if = { app_id = \"a\" } }").is_err(), "no then");
        assert!(form("{ for_each = { app_id = \"a\" } }").is_err(), "no do");
        let mixed = form("{ delay_milliseconds = 5, do = \"raise\", then = \"lower\" }")
            .expect_err("then is not a delay's");
        assert!(
            mixed.contains("`then` does not go with `delay_milliseconds`"),
            "{mixed}"
        );
    }

    #[test]
    fn a_toggle_takes_turns_across_its_copies() {
        let Ok(Command::Toggle(toggle)) = form("{ toggle = [\"raise\", \"lower\"] }") else {
            panic!("a toggle");
        };
        let copy = toggle.clone();
        assert_eq!(
            toggle.next(),
            &Command::Run(Action::parse("raise").expect("valid"))
        );
        assert_eq!(
            copy.next(),
            &Command::Run(Action::parse("lower").expect("valid"))
        );
    }

    /// Parses `text` as the value of a TOML key.
    fn command(text: &str) -> Result<Command, String> {
        #[derive(serde::Deserialize)]
        struct Holder {
            /// The command.
            command: Command,
        }
        toml::from_str::<Holder>(&format!("command = {text}"))
            .map(|holder| holder.command)
            .map_err(|error| error.message().to_owned())
    }

    /// One of each action, with arguments where it takes them.
    fn every_action() -> Vec<Action> {
        let managed = [
            WindowManagerAction::Close,
            WindowManagerAction::Kill,
            WindowManagerAction::Raise,
            WindowManagerAction::Lower,
            WindowManagerAction::Focus,
            WindowManagerAction::Maximize(Axes::Both),
            WindowManagerAction::Maximize(Axes::Vertical),
            WindowManagerAction::Minimize,
            WindowManagerAction::Fullscreen,
            WindowManagerAction::Shade,
            WindowManagerAction::Stick,
            WindowManagerAction::PseudoTransparent,
            WindowManagerAction::SnapStep(Direction::Left),
            WindowManagerAction::Tile(TileCell::new(500, 0, 500, 500).expect("a valid cell")),
            WindowManagerAction::Move((-10, 20).into()),
            WindowManagerAction::MoveTo((0, 0).into()),
            WindowManagerAction::Resize((-30, 5).into()),
            WindowManagerAction::ResizeTo((800, 600).into()),
            WindowManagerAction::Workspace(WorkspaceTarget::Last),
            WindowManagerAction::SendToWorkspace(WorkspaceTarget::Numbered(
                NonZeroUsize::new(3).expect("not zero"),
            )),
            WindowManagerAction::TakeToWorkspace(WorkspaceTarget::Next),
            WindowManagerAction::AddWorkspace,
            WindowManagerAction::RemoveLastWorkspace,
            WindowManagerAction::NextWindow(WindowCycle::default()),
            WindowManagerAction::PreviousWindow(WindowCycle::default()),
            WindowManagerAction::ShowDesktop,
        ];
        let mut actions = vec![
            Action::Exec("kitty --single-instance".to_owned()),
            Action::FocusOrExec {
                app_id: "Spotify".to_owned(),
                command_line: "spotify-launcher --flag".to_owned(),
            },
            Action::SaveProfile("my desk".to_owned()),
            Action::SaveProfileDialog,
            Action::Screenshot {
                target: ScreenshotTarget::All,
                directory: None,
            },
            Action::Screenshot {
                target: ScreenshotTarget::Output,
                directory: None,
            },
            Action::Screenshot {
                target: ScreenshotTarget::FramedWindow,
                directory: None,
            },
            Action::Screenshot {
                target: ScreenshotTarget::Window,
                directory: Some("/tmp/my shots".to_owned()),
            },
            Action::ScreensOff,
            Action::Brightness(BrightnessChange::Up(5)),
            Action::Brightness(BrightnessChange::Down(10)),
            Action::Brightness(BrightnessChange::Set(50)),
            Action::StartMoving,
            Action::StartResizing(ResizeFrom::NearestCorner),
            Action::Reload,
            Action::ReapplyRules,
            Action::Exit,
            Action::SetEnvironment {
                name: "GDK_SCALE".to_owned(),
                value: "2".to_owned(),
            },
            Action::Taskbar(TaskbarAction::Toggle),
            Action::Taskbar(TaskbarAction::ActivateEntry(NonZeroUsize::MIN)),
            Action::Taskbar(TaskbarAction::TrayItem {
                number: NonZeroUsize::MIN,
                request: TrayRequest::Activate,
            }),
            Action::Taskbar(TaskbarAction::TrayItem {
                number: NonZeroUsize::MIN,
                request: TrayRequest::Menu,
            }),
            Action::Taskbar(TaskbarAction::ToOutput(TaskbarOutput::Head(
                OutputTarget::Next,
            ))),
            Action::Taskbar(TaskbarAction::ToOutput(TaskbarOutput::Head(
                OutputTarget::Head(NonZeroUsize::MIN),
            ))),
            Action::Taskbar(TaskbarAction::ToOutput(TaskbarOutput::Connector(
                "HDMI-A-1".to_owned(),
            ))),
            Action::SetSetting(SettingChange::parse("focus.model sloppy").expect("valid")),
            Action::KeyMode(match Action::parse("key-mode moving Super+m") {
                Ok(Action::KeyMode(switch)) => switch,
                other => panic!("a key mode switch: {other:?}"),
            }),
        ];
        actions.extend(managed.into_iter().map(Action::WindowManager));
        actions.extend(ResizeFrom::EDGES.iter().map(|&(_, horizontal, vertical)| {
            Action::StartResizing(ResizeFrom::Edges(ResizeEdges {
                horizontal,
                vertical,
            }))
        }));
        actions
    }

    #[test]
    fn every_action_reads_back_what_it_writes() {
        for action in every_action() {
            assert_eq!(Action::parse(&action.to_string()), Ok(action.clone()));
        }
    }

    #[rstest]
    #[case::without_arguments("\"close\"", "{ close = {} }")]
    #[case::with_a_string("\"exec kitty\"", "{ exec = \"kitty\" }")]
    #[case::with_a_word(
        "\"start-resizing bottom-left\"",
        "{ start-resizing = \"bottom-left\" }"
    )]
    #[case::with_a_table(
        "\"set-environment GDK_SCALE 2\"",
        "{ set-environment = { name = \"GDK_SCALE\", value = \"2\" } }"
    )]
    #[case::set_setting(
        "\"set-setting taskbar.auto_hide true\"",
        "{ set-setting = { key = \"taskbar.auto_hide\", value = true } }"
    )]
    fn the_string_and_table_forms_agree(#[case] string: &str, #[case] table: &str) {
        assert!(command(string).is_ok(), "{string}");
        assert_eq!(command(string), command(table));
    }

    #[test]
    fn an_action_table_carries_its_windows() {
        let parsed = command("{ action = \"next-window\", windows = { workspace = \"current\" } }")
            .expect("valid");
        let Command::Run(Action::WindowManager(WindowManagerAction::NextWindow(cycle))) = parsed
        else {
            panic!("next-window with a matcher");
        };
        assert_ne!(cycle.windows, WindowMatcher::default());
        assert_eq!(cycle.order, CycleOrder::Focus);
        let parsed =
            command("{ action = \"previous-window\", order = \"opening\" }").expect("valid");
        let Command::Run(Action::WindowManager(WindowManagerAction::PreviousWindow(cycle))) =
            parsed
        else {
            panic!("previous-window in opening order");
        };
        assert_eq!(cycle.order, CycleOrder::Opening);
    }

    #[test]
    fn an_array_is_a_sequence_and_repeat_wraps_a_command() {
        assert_eq!(
            command("[\"raise\", \"focus\"]"),
            Ok(Command::Sequence(vec![
                Command::Run(Action::WindowManager(WindowManagerAction::Raise)),
                Command::Run(Action::WindowManager(WindowManagerAction::Focus)),
            ]))
        );
        assert_eq!(
            command("{ repeat = \"exec amixer sset Master 2%+\", rate = 20 }"),
            Ok(Command::Repeat {
                command: Box::new(Command::Run(Action::Exec(
                    "amixer sset Master 2%+".to_owned()
                ))),
                rate: NonZeroU32::new(20),
            })
        );
    }

    #[rstest]
    #[case::unknown_action("\"explode\"", "unknown action `explode`")]
    #[case::restart("\"restart\"", "`reload` reads every file again")]
    #[case::maximize_both_by_name("\"maximize both\"", "nothing, horizontal or vertical")]
    #[case::one_number("\"move 10\"", "two whole numbers")]
    #[case::cell_outside("\"tile 600 0 500 1000\"", "within 0 to 1000")]
    #[case::empty_size("\"resize-to 0 300\"", "above 0")]
    #[case::workspace_zero("\"workspace 0\"", "a workspace is a number")]
    #[case::windows_on_close(
        "{ action = \"close\", windows = {} }",
        "takes no `windows` or `order`"
    )]
    #[case::bad_matcher(
        "{ action = \"next-window\", windows = { colour = 1 } }",
        "unknown field"
    )]
    #[case::toggle_of_nothing("{ toggle = [] }", "needs a command")]
    #[case::unwanted_arguments("\"close now\"", "takes no arguments")]
    #[case::missing_command_line("\"exec\"", "needs a command line")]
    #[case::missing_profile_name("\"save-profile\"", "needs the name")]
    #[case::missing_focus_or_exec_command("\"focus-or-exec spotify\"", "needs an application id")]
    #[case::empty_sequence("[]", "does nothing")]
    #[case::two_actions_in_a_table("{ close = {}, raise = {} }", "exactly one action")]
    #[case::zero_rate("{ repeat = \"raise\", rate = 0 }", "whole number")]
    #[case::unknown_corner("\"start-resizing middle\"", "not `middle`")]
    fn mistakes_are_explained(#[case] text: &str, #[case] expected: &str) {
        let error = command(text).expect_err(text);
        assert!(error.contains(expected), "{error}");
    }

    #[test]
    fn every_action_name_listed_is_known_and_the_list_is_sorted_and_whole() {
        let mut sorted = ACTION_NAMES;
        sorted.sort_unstable();
        assert_eq!(sorted, ACTION_NAMES, "sorted, for completion");
        for name in ACTION_NAMES {
            let error = Action::parse(name).err().unwrap_or_default();
            assert!(!error.starts_with("unknown action"), "{name}: {error}");
        }
        for action in every_action() {
            let written = action.to_string();
            let name = written.split_whitespace().next().expect("a name");
            assert!(ACTION_NAMES.contains(&name), "{name} is not listed");
        }
    }
}
