//! The things vaht can do: what a command or a binding names, and how each
//! is written and read back.

use std::fmt;

use crate::config::ProgramRole;

use super::{
    AlphaChange, ArrangeStyle, Axes, BrightnessChange, CycleOrder, Direction, HorizontalEdge,
    KeyChord, Logical, MouseButton, NonZeroUsize, OutputTarget, Point, Rectangle, ResizeEdges,
    ScreenshotTarget, SettingChange, Size, StackLayer, StyleAssignment, TileCell, TrayAction,
    VerticalEdge, WindowCycle, WindowMatcher, WorkspaceTarget,
};

/// One thing vaht can do. The table form's key and the string form's first
/// word are the action's name (02 §4).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Action {
    /// Window management, which the window manager carries out.
    WindowManager(WindowManagerAction),
    /// Runs a command line with `sh -c` (`exec <command line>`).
    Exec(String),
    /// Starts the person's terminal, web browser or screen locker.
    ///
    /// It is written `terminal`, `browser` or `lock`, and starts the program
    /// `[programs]` names, or the one vaht finds installed.
    StartProgram(ProgramRole),
    /// Brings the topmost window of an application forward, if it has one;
    /// otherwise runs the command line.
    ///
    /// It is written `focus-or-exec <app id> <command line>`. Bringing forward
    /// is as the taskbar does it (restored, its workspace shown, raised,
    /// focused).
    FocusOrExec {
        /// The application id of the window to look for, compared without
        /// regard to case.
        app_id: String,
        /// What to run when there is none.
        command_line: String,
    },
    /// Moves the window with the pointer while the button that started it is
    /// held.
    ///
    /// Only a mouse binding can start it.
    StartMoving,
    /// Resizes the window with the pointer while the button that started it is
    /// held.
    ///
    /// Only a mouse binding can start it.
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
    /// Shows the Global settings window: the settings that have one value
    /// everywhere, to edit.
    GlobalSettings,
    /// Shows the Output settings window.
    ///
    /// It arranges and changes what can differ by output, workspace and
    /// profile, and the output profiles.
    OutputSettings,
    /// Shows the Bindings window: what the keys and mouse buttons do, to
    /// change.
    BindingsSettings,
    /// Shows the Menus window: the menus and their items, to change.
    MenuSettings,
    /// Shows the Window rules window.
    RuleSettings,
    /// Shows the Window rules window with a new rule for the window acted
    /// on.
    AddWindowRule,
    /// Shows the title dialog for the window: its title, to change.
    SetTitleDialog,
    /// Uses a style in place of the settings', everywhere or for some outputs
    /// and workspaces.
    ///
    /// It is written `set-style <name>`, or
    /// `set-style --output <connector> --workspace <number> <name>` with each
    /// flag once per one named. It lasts until `save-settings` writes it to
    /// `settings.toml`.
    SetStyle(StyleAssignment),
    /// Changes a setting of `settings.toml` in place, until `save-settings`
    /// writes it.
    ///
    /// It is `set-setting <key> <value>`, the value in TOML or a bare word.
    SetSetting(SettingChange),
    /// Puts a setting of `settings.toml` back to its default, in place, until
    /// `save-settings`.
    ///
    /// It is `unset-setting <key>`; saving takes it out of the file.
    UnsetSetting(SettingChange),
    /// Writes what is changed in place, settings and bindings, into the files.
    SaveSettings,
    /// Applies the output profile with this name (`outputs.toml`).
    ApplyProfile(String),
    /// Writes the outputs as they are now as the output profile with this name
    /// (`save-profile <name>`).
    ///
    /// It goes in place of the one of that name in `outputs.toml`, or after
    /// the others.
    SaveProfile(String),
    /// Puts every screen to sleep now, as `wlopm --off` does; any input
    /// wakes them.
    ScreensOff,
    /// Makes the laptop screen brighter, dimmer or a percent bright
    /// (`brightness up 10`, `brightness down`, `brightness set 50`).
    Brightness(BrightnessChange),
    /// Saves what every output, the output the pointer is on, or the focused
    /// window shows as a PNG file.
    ///
    /// The window is with its frame or without. The file goes in the directory
    /// given or `Screenshots` in the pictures directory.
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
        /// What it is set to, for the programs started from then on.
        value: String,
    },
    /// Opens a menu at the pointer, closing any open.
    OpenMenu(MenuRequest),
    /// Closes every menu.
    HideMenus,
    /// Something done with the taskbar.
    Taskbar(TaskbarAction),
    /// Makes the keys bound in `[key_modes.<name>]` the only ones bound, until
    /// the mode's end key goes back to `[keys]`.
    ///
    /// It is written `key-mode <name> [<end chord>]`, Escape unless given;
    /// `key-mode default` goes back.
    KeyMode(KeyModeSwitch),
}

/// An action on the taskbar.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum TaskbarAction {
    /// Turns the taskbar off, or on again (`toggle-taskbar`).
    Toggle,
    /// Activates or minimizes the window of the window list entry with this
    /// number, as clicking it does.
    ///
    /// It is `activate-window-list-entry <n>`, counting from 1 at the left.
    ActivateEntry(NonZeroUsize),
    /// Asks the tray item with this number, from 1 at the left, for its main
    /// action or its menu.
    ///
    /// They are `activate-tray-item <n>` and `tray-item-menu <n>`.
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
    /// Clicks a taskbar button of the user's own as the pointer would.
    ///
    /// It is `click-button <name> [<mouse button>]`, the left one unless
    /// given.
    ///
    /// A menu it opens starts at the button, which is drawn pressed while it is
    /// up. A button no taskbar shows is clicked all the same, its menu opening
    /// at the pointer.
    ClickButton {
        /// The button's name, as `[taskbar.buttons.<name>]` has it.
        name: String,
        /// What clicks it.
        mouse: MouseButton,
    },
}

impl TaskbarAction {
    /// Builds the taskbar action `name` with `arguments`, if `name` is one.
    pub(super) fn from_parts(name: &str, arguments: &str) -> Option<Result<Self, String>> {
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
            "click-button" => Self::parse_click_button(arguments),
            _ => return None,
        })
    }
}

impl TaskbarAction {
    /// Parses what follows `click-button`: a button's name, then optionally
    /// the mouse button that clicks it.
    fn parse_click_button(arguments: &str) -> Result<Self, String> {
        let mut words = arguments.split_whitespace();
        let Some(name) = words.next() else {
            return Err(
                "`click-button` needs the name of a button, as [taskbar.buttons.<name>] has it"
                    .to_owned(),
            );
        };
        let mouse = match words.next() {
            None => MouseButton::Left,
            Some(word) => MouseButton::named(word)
                .ok_or_else(|| format!("`{word}` is no mouse button for `click-button`"))?,
        };
        if words.next().is_some() {
            return Err("`click-button` takes a button's name and a mouse button".to_owned());
        }
        Ok(Self::ClickButton {
            name: name.to_owned(),
            mouse,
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
            Self::ClickButton {
                name,
                mouse: MouseButton::Left,
            } => write!(formatter, "click-button {name}"),
            Self::ClickButton { name, mouse } => write!(formatter, "click-button {name} {mouse}"),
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
    Target(OutputTarget),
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
            "next" => Ok(Self::Target(OutputTarget::Next)),
            "previous" => Ok(Self::Target(OutputTarget::Previous)),
            connector if connector.contains(char::is_whitespace) => {
                Err(format!("`{connector}` is not an output's connector"))
            }
            other => Ok(other.parse::<NonZeroUsize>().map_or_else(
                |_connector| Self::Connector(other.to_owned()),
                |head| Self::Target(OutputTarget::Number(head)),
            )),
        }
    }
}

impl fmt::Display for TaskbarOutput {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Target(OutputTarget::Next) => formatter.write_str("next"),
            Self::Target(OutputTarget::Previous) => formatter.write_str("previous"),
            Self::Target(OutputTarget::Number(head)) => head.fmt(formatter),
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
    pub(crate) fn parse(arguments: &str) -> Result<Self, String> {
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

    /// Returns the switch to the mode `name`, ended by Escape.
    pub(crate) fn named(name: &str) -> Self {
        Self {
            name: name.to_owned(),
            end: KeyChord::escape(),
        }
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
    /// Brings forward the window that last asked for attention.
    FocusAttention,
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
    /// Toggles whether the window's program may have what is behind it
    /// blurred, where it asks.
    Blur,
    /// Places the window on a cell of the usable area (`tile <x> <y> <width> <height>`).
    ///
    /// The cell is given in thousandths of the area's width and height; the
    /// left half is `tile 0 0 500 1000`.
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
    /// Changes the window's opacity: `set-alpha [<both> | <focused>
    /// <unfocused>]`.
    ///
    /// Each is 0 to 255 or a change like `+10`; nothing goes back to the
    /// settings'.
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
    pub(super) fn from_parts(name: &str, arguments: &str) -> Result<Self, String> {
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
            "terminal" => without_arguments(Self::StartProgram(ProgramRole::Terminal)),
            "browser" => without_arguments(Self::StartProgram(ProgramRole::Browser)),
            "lock" => without_arguments(Self::StartProgram(ProgramRole::ScreenLocker)),
            "start-moving" => without_arguments(Self::StartMoving),
            "start-resizing" => ResizeFrom::parse(arguments).map(Self::StartResizing),
            "reload" => without_arguments(Self::Reload),
            "run-dialog" => without_arguments(Self::RunDialog),
            "command-dialog" => without_arguments(Self::CommandDialog),
            "global-settings" => without_arguments(Self::GlobalSettings),
            "output-settings" => without_arguments(Self::OutputSettings),
            "bindings-settings" => without_arguments(Self::BindingsSettings),
            "menu-settings" => without_arguments(Self::MenuSettings),
            "rule-settings" => without_arguments(Self::RuleSettings),
            "add-window-rule" => without_arguments(Self::AddWindowRule),
            "set-title-dialog" => without_arguments(Self::SetTitleDialog),
            "set-style" => StyleAssignment::parse(arguments).map(Self::SetStyle),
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
    pub(super) fn with_cycle(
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
    pub(super) fn arguments_from_value(name: &str, value: &toml::Value) -> Result<String, String> {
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
pub const ACTION_NAMES: [&str; 82] = [
    "activate-tray-item",
    "activate-window-list-entry",
    "add-window-rule",
    "add-workspace",
    "apply-profile",
    "arrange",
    "bindings-settings",
    "blur",
    "brightness",
    "browser",
    "click-button",
    "close",
    "command-dialog",
    "custom-menu",
    "cycle-primary-output",
    "cycle-profile",
    "exec",
    "exit",
    "focus",
    "focus-attention",
    "focus-direction",
    "focus-or-exec",
    "fullscreen",
    "global-settings",
    "go-to-marked-window",
    "hide-menus",
    "key-mode",
    "kill",
    "lock",
    "lower",
    "mark-window",
    "maximize",
    "menu-settings",
    "minimize",
    "move",
    "move-to",
    "next-window",
    "output-settings",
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
    "rule-settings",
    "run-dialog",
    "save-profile",
    "save-settings",
    "screens-off",
    "screenshot",
    "send-to-output",
    "send-to-workspace",
    "set-alpha",
    "set-environment",
    "set-layer",
    "set-primary-output",
    "set-setting",
    "set-style",
    "set-title",
    "set-title-dialog",
    "shade",
    "show-desktop",
    "snap-step",
    "start-moving",
    "start-resizing",
    "stick",
    "take-to-workspace",
    "taskbar-to-output",
    "terminal",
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
impl Action {
    /// Returns what the action does, in a few words for a person: "Move
    /// window", "Screenshot", the program an `exec` starts.
    #[expect(
        clippy::wildcard_enum_match_arm,
        reason = "an action with no phrase of its own is named by its written form"
    )]
    pub(crate) fn phrase(&self) -> String {
        let capitalized = |text: &str| {
            let mut letters = text.chars();
            letters.next().map_or_else(String::new, |first| {
                first.to_uppercase().chain(letters).collect()
            })
        };
        match self {
            Self::WindowManager(WindowManagerAction::Move(_) | WindowManagerAction::MoveTo(_)) => {
                "Move window".to_owned()
            }
            Self::WindowManager(
                WindowManagerAction::Resize(_) | WindowManagerAction::ResizeTo(_),
            ) => "Resize window".to_owned(),
            Self::Exec(command_line) => command_line
                .split_whitespace()
                .next()
                .and_then(|program| program.rsplit('/').next())
                .map_or_else(String::new, capitalized),
            Self::KeyMode(switch) if switch.is_default() => "Done".to_owned(),
            Self::KeyMode(switch) => format!("Key mode {}", switch.name),
            other => {
                let written = other.to_string();
                let name = written.split_whitespace().next().unwrap_or_default();
                capitalized(&name.replace('-', " "))
            }
        }
    }
}

impl fmt::Display for Action {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::WindowManager(action) => action.fmt(formatter),
            Self::Exec(command_line) => write!(formatter, "exec {command_line}"),
            Self::FocusOrExec {
                app_id,
                command_line,
            } => write!(formatter, "focus-or-exec {app_id} {command_line}"),
            Self::StartProgram(role) => formatter.write_str(role.action_name()),
            Self::StartMoving => formatter.write_str("start-moving"),
            Self::StartResizing(from) => write!(formatter, "start-resizing {from}"),
            Self::Reload => formatter.write_str("reload"),
            Self::RunDialog => formatter.write_str("run-dialog"),
            Self::CommandDialog => formatter.write_str("command-dialog"),
            Self::GlobalSettings => formatter.write_str("global-settings"),
            Self::OutputSettings => formatter.write_str("output-settings"),
            Self::BindingsSettings => formatter.write_str("bindings-settings"),
            Self::MenuSettings => formatter.write_str("menu-settings"),
            Self::RuleSettings => formatter.write_str("rule-settings"),
            Self::AddWindowRule => formatter.write_str("add-window-rule"),
            Self::SetTitleDialog => formatter.write_str("set-title-dialog"),
            Self::SetStyle(assignment) => write!(formatter, "set-style {assignment}"),
            Self::SaveSettings => formatter.write_str("save-settings"),
            Self::UnsetSetting(change) => write!(formatter, "unset-setting {change}"),
            Self::ReapplyRules => formatter.write_str("reapply-rules"),
            Self::SetSetting(change) => write!(formatter, "set-setting {change}"),
            Self::ApplyProfile(name) => write!(formatter, "apply-profile {name}"),
            Self::SaveProfile(name) => write!(formatter, "save-profile {name}"),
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
    /// Returns whether the action puts the window somewhere the person asked
    /// for.
    ///
    /// It is a move, resize or other placement, which ends the home a window
    /// has when its output left.
    pub(crate) const fn places_window(&self) -> bool {
        matches!(
            self,
            Self::Maximize(_)
                | Self::Fullscreen
                | Self::SnapStep(_)
                | Self::Tile(_)
                | Self::Move(_)
                | Self::MoveTo(_)
                | Self::Resize(_)
                | Self::ResizeTo(_)
                | Self::SendToOutput(_)
        )
    }

    /// Builds the window-management action `name` with `arguments`, as
    /// written after it.
    pub(super) fn from_parts(name: &str, arguments: &str) -> Result<Self, String> {
        let without_arguments = |action: Self| no_arguments(name, arguments).map(|()| action);
        match name {
            "close" => without_arguments(Self::Close),
            "kill" => without_arguments(Self::Kill),
            "focus-attention" => without_arguments(Self::FocusAttention),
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
            "blur" => without_arguments(Self::Blur),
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
                    .map(|head| Self::SendToOutput(OutputTarget::Number(head)))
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
            Self::FocusAttention => formatter.write_str("focus-attention"),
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
            Self::Blur => formatter.write_str("blur"),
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
            Self::SendToOutput(OutputTarget::Number(head)) => {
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
    /// The argument that means the corner nearest the pointer, as no
    /// argument does.
    pub(super) const NEAREST_CORNER: &str = "nearest-corner";

    /// The argument names and the edges they mean.
    pub(super) const EDGES: [(&str, HorizontalEdge, VerticalEdge); 8] = [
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
        if argument.is_empty() || argument == Self::NEAREST_CORNER {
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
            Self::NearestCorner => Self::NEAREST_CORNER,
            Self::Edges(edges) => Self::EDGES
                .iter()
                .find(|&&(_, horizontal, vertical)| {
                    edges.horizontal == horizontal && edges.vertical == vertical
                })
                .map_or(Self::NEAREST_CORNER, |(name, ..)| *name),
        };
        formatter.write_str(name)
    }
}
