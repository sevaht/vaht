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

mod action;
mod action_list;
mod completion;
mod forms;
mod style_assignment;

pub(crate) use self::action::{
    Action, KeyModeSwitch, MenuRequest, ResizeFrom, TaskbarAction, WindowManagerAction,
};
pub use self::action_list::{ACTIONS, ActionDescription};

pub(crate) use self::completion::{KnownNames, complete};
pub(crate) use self::forms::{Condition, Delay, Toggle};
pub(crate) use self::style_assignment::StyleAssignment;
use super::SettingChange;
use super::bindings::{KeyChord, MouseButton};
use super::matcher::WindowMatcher;
use crate::backlight::BrightnessChange;
use crate::screenshot::ScreenshotTarget;
use crate::tray::TrayAction;
use crate::window_manager::{
    AlphaChange, ArrangeStyle, Axes, Direction, HorizontalEdge, OutputTarget, ResizeEdges,
    StackLayer, StateChange, TileCell, VerticalEdge, WorkspaceTarget,
};

/// The windows `next-window` and `previous-window` go through, and in what
/// order.
///
/// An example is `{ action = "next-window", windows = <matcher>, order =
/// "opening" }`.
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
    /// The order windows last had focus in, most recent first.
    ///
    /// A cycle keeps its order until the keys held for it are let go.
    #[default]
    Focus,
    /// The order windows opened in, as the taskbar lists them (Fluxbox's
    /// `{static}`).
    Opening,
}

impl CycleOrder {
    /// The orders' names.
    const NAMES: [&str; 2] = ["focus", "opening"];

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
    /// A command run on a key press and again while the key is held (Fluxbox's
    /// `Repeat`).
    ///
    /// Anywhere else it runs once.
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
            Self::Toggle(toggle) => toggle.commands().iter().flat_map(Self::actions).collect(),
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

    /// Returns what the command does, in a few words.
    ///
    /// Its first action's phrase, leaving out the switch back to `[keys]` a
    /// one-shot key mode ends with.
    pub(crate) fn phrase(&self) -> String {
        let actions = self.actions();
        actions
            .iter()
            .find(|action| !matches!(action, Action::KeyMode(switch) if switch.is_default()))
            .or(actions.first())
            .map_or_else(String::new, |action| action.phrase())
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

    /// Returns the names of the buttons `click-button` clicks in this
    /// command, its parts included.
    pub(crate) fn click_buttons(&self) -> Vec<&str> {
        self.actions()
            .into_iter()
            .filter_map(|action| {
                if let Action::Taskbar(TaskbarAction::ClickButton { name, .. }) = action {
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

    /// Reads a command from `json`, in the forms a binding has.
    ///
    /// Returns what is wrong with it if it is none.
    pub(crate) fn from_json(json: &serde_json::Value) -> Result<Self, String> {
        // As TOML, which the forms are read from: the two cannot disagree.
        toml::Value::try_from(json)
            .map_err(|error| format!("not a command: {error}"))?
            .try_into()
            .map_err(|error: toml::de::Error| error.message().to_owned())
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

    /// Builds a structured form.
    ///
    /// The forms are `{ toggle = [..] }`, `{ if = condition, then = cmd, else
    /// = cmd }`, `{ for_each = matcher, do = cmd }` and `{ delay_milliseconds
    /// = n, do = cmd }`.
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

impl schemars::JsonSchema for Command {
    fn schema_name() -> std::borrow::Cow<'static, str> {
        "Command".into()
    }

    fn json_schema(generator: &mut schemars::SchemaGenerator) -> schemars::Schema {
        let command = generator.subschema_for::<Self>();
        let windows = generator.subschema_for::<WindowMatcher>();
        let commands = schemars::json_schema!({
            "type": "array", "items": command, "minItems": 1,
        });
        let form = |title: &str, properties: serde_json::Value, required: &[&str]| {
            schemars::json_schema!({
                "type": "object",
                "title": title,
                "properties": properties,
                "required": required,
                "additionalProperties": false,
            })
        };
        // `anyOf`: the last form, an action under its name, cannot leave the
        // other forms' keys out.
        schemars::json_schema!({
            "description": "What a binding or a menu's item does.",
            "anyOf": [
                {
                    "type": "string", "title": "An action",
                    "description": "An action and its arguments, such as `workspace 2`.",
                },
                {
                    "type": "array", "title": "Commands in turn",
                    "items": command, "minItems": 1,
                },
                form("An action about particular windows", serde_json::json!({
                    "action": { "type": "string" },
                    "windows": windows,
                    "order": { "type": "string", "enum": CycleOrder::NAMES },
                }), &["action"]),
                form("A command repeated while its key is held", serde_json::json!({
                    "repeat": command,
                    "rate": {
                        "type": "integer", "minimum": 1,
                        "description": "Repeats per second; the keyboard's own rate without it.",
                    },
                }), &["repeat"]),
                form("One of several commands each time", serde_json::json!({
                    "toggle": commands,
                }), &["toggle"]),
                form("A command if the window is one", serde_json::json!({
                    "if": generator.subschema_for::<Condition>(),
                    "then": command,
                    "else": command,
                }), &["if", "then"]),
                form("A command for each window", serde_json::json!({
                    "for_each": windows, "do": command,
                }), &["for_each", "do"]),
                form("A command a while later", serde_json::json!({
                    "delay_milliseconds": { "type": "integer", "minimum": 0 },
                    "do": command,
                }), &["delay_milliseconds", "do"]),
                {
                    "type": "object", "title": "An action under its name",
                    "description": "Such as `{ exec = \"kitty\" }`.",
                    "minProperties": 1, "maxProperties": 1,
                },
            ],
        })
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

#[cfg(test)]
mod tests {
    use rstest::rstest;

    use super::*;
    use crate::config::ProgramRole;
    use crate::config::command::action::TrayRequest;

    /// Reads `toml` as a command value, or why not.
    fn form(toml: &str) -> Result<Command, String> {
        #[derive(serde::Deserialize)]
        struct Holder {
            /// The command read from the table, for the test to inspect.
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
                "{ if = { any = [{ app_id = \"kitty\" }, { not = { title = \"x\" } }] }, then = \
                 \"close\" }"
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
            &Command::Run(Action::parse("raise").expect("the test's input is well-formed"))
        );
        assert_eq!(
            copy.next(),
            &Command::Run(Action::parse("lower").expect("the test's input is well-formed"))
        );
    }

    /// Parses `text` as the value of a TOML key.
    fn command(text: &str) -> Result<Command, String> {
        #[derive(serde::Deserialize)]
        struct Holder {
            /// The command read from the table, for the test to inspect.
            command: Command,
        }
        toml::from_str::<Holder>(&format!("command = {text}"))
            .map(|holder| holder.command)
            .map_err(|error| error.message().to_owned())
    }

    /// Every change of the window states that are on or off.
    fn window_state_changes() -> Vec<WindowManagerAction> {
        [StateChange::Toggle, StateChange::On, StateChange::Off]
            .into_iter()
            .flat_map(|change| {
                [
                    WindowManagerAction::Shade(change),
                    WindowManagerAction::Stick(change),
                    WindowManagerAction::PseudoTransparent(change),
                    WindowManagerAction::Blur(change),
                    WindowManagerAction::Fullscreen(change),
                    WindowManagerAction::Maximize(Axes::Both, change),
                    WindowManagerAction::Maximize(Axes::Vertical, change),
                ]
            })
            .collect()
    }

    /// One of each action, with arguments where it takes them.
    #[expect(clippy::too_many_lines, reason = "one list of every action")]
    fn every_action() -> Vec<Action> {
        let managed = [
            WindowManagerAction::Close,
            WindowManagerAction::Kill,
            WindowManagerAction::Raise,
            WindowManagerAction::Lower,
            WindowManagerAction::Focus,
            WindowManagerAction::Activate,
            WindowManagerAction::Minimize,
            WindowManagerAction::Restore,
            WindowManagerAction::SendToOutput(OutputTarget::Connector("DP-1".to_owned())),
            WindowManagerAction::Workspace(WorkspaceTarget::Named("my mail".to_owned())),
            WindowManagerAction::SnapStep(Direction::Left),
            WindowManagerAction::Tile(
                TileCell::new(500, 0, 500, 500).expect("the test's cell is within the grid"),
            ),
            WindowManagerAction::Move((-10, 20).into()),
            WindowManagerAction::MoveTo((0, 0).into()),
            WindowManagerAction::Resize((-30, 5).into()),
            WindowManagerAction::ResizeTo((800, 600).into()),
            WindowManagerAction::Workspace(WorkspaceTarget::Last),
            WindowManagerAction::SendToWorkspace(WorkspaceTarget::Numbered(
                NonZeroUsize::new(3).expect("the number is not zero"),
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
            Action::OutputSettings,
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
            Action::Taskbar(TaskbarAction::ToOutput(OutputTarget::Next)),
            Action::Taskbar(TaskbarAction::ToOutput(OutputTarget::Number(
                NonZeroUsize::MIN,
            ))),
            Action::Taskbar(TaskbarAction::ToOutput(OutputTarget::Connector(
                "HDMI-A-1".to_owned(),
            ))),
            Action::parse("click-button root-menu").expect("the test's input is well-formed"),
            Action::parse("click-button root-menu Right").expect("the test's input is well-formed"),
            Action::SetSetting(
                SettingChange::parse("focus.model sloppy")
                    .expect("the test's input is well-formed"),
            ),
            Action::KeyMode(match Action::parse("key-mode moving Super+m") {
                Ok(Action::KeyMode(switch)) => switch,
                other => panic!("a key mode switch: {other:?}"),
            }),
        ];
        actions.extend(managed.into_iter().map(Action::WindowManager));
        actions.extend(
            window_state_changes()
                .into_iter()
                .map(Action::WindowManager),
        );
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
        let programs = ProgramRole::ALL.map(Action::StartProgram);
        for action in every_action().into_iter().chain(programs) {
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
        "\"set-setting taskbar.reserve_space true\"",
        "{ set-setting = { key = \"taskbar.reserve_space\", value = true } }"
    )]
    fn the_string_and_table_forms_agree(#[case] string: &str, #[case] table: &str) {
        assert!(command(string).is_ok(), "{string}");
        assert_eq!(command(string), command(table));
    }

    #[test]
    fn an_action_table_carries_its_windows() {
        let parsed = command("{ action = \"next-window\", windows = { workspace = \"current\" } }")
            .expect("the test's input is well-formed");
        let Command::Run(Action::WindowManager(WindowManagerAction::NextWindow(cycle))) = parsed
        else {
            panic!("next-window with a matcher");
        };
        assert_ne!(cycle.windows, WindowMatcher::default());
        assert_eq!(cycle.order, CycleOrder::Focus);
        let parsed = command("{ action = \"previous-window\", order = \"opening\" }")
            .expect("the test's input is well-formed");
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
    #[case::maximize_both_by_name("\"maximize both\"", "horizontal or vertical, then on or off")]
    #[case::shade_sideways("\"shade left\"", "nothing, on or off, not `left`")]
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
    fn every_action_listed_is_known_and_the_list_is_whole() {
        for described in ACTIONS {
            let error = Action::parse(described.name).err().unwrap_or_default();
            assert!(
                !error.starts_with("unknown action"),
                "{}: {error}",
                described.name
            );
        }
        for action in every_action() {
            let name = action.name();
            assert!(
                ACTIONS.iter().any(|described| described.name == name),
                "{name} is not listed"
            );
        }
    }
}
