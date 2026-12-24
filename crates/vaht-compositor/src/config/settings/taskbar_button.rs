//! `settings.toml`'s `[taskbar.buttons.<name>]`, the user's own taskbar
//! buttons.
//!
//! They are Fluxbox's `button.<name>` tool: each has a label, an icon or both,
//! and a command for each mouse button.

use std::collections::BTreeMap;
use std::sync::Arc;

use schemars::JsonSchema;
use serde::de::{self, Deserializer};

use crate::config::{Action, Command, MouseButton};

/// What a widget naming a button begins with: `button:menu` is the button
/// `[taskbar.buttons.menu]` describes.
const WIDGET_PREFIX: &str = "button:";

/// The name a button is known by, in `widgets` and `[taskbar.buttons]`.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(crate) struct ButtonName(Arc<str>);

impl ButtonName {
    /// Returns the button called `name`; none if `name` is empty.
    pub(crate) fn named(name: &str) -> Option<Self> {
        (!name.is_empty()).then(|| Self(name.into()))
    }

    /// Returns the button a widget written `widget` names; none if it names
    /// none.
    pub(crate) fn in_widget(widget: &str) -> Option<Self> {
        widget.strip_prefix(WIDGET_PREFIX).and_then(Self::named)
    }

    /// Returns the name as `[taskbar.buttons]` writes it.
    pub(crate) fn as_str(&self) -> &str {
        &self.0
    }

    /// Returns how `widgets` writes the button.
    pub(crate) fn as_widget(&self) -> String {
        format!("{WIDGET_PREFIX}{}", self.0)
    }

    /// Returns the schema of a widget naming a button.
    pub(crate) fn widget_schema() -> serde_json::Value {
        serde_json::json!({
            "type": "string",
            "pattern": format!("^{WIDGET_PREFIX}.+$"),
            "title": "A button of your own",
            "description": "`button:<name>`: the button `[taskbar.buttons.<name>]` describes.",
            "default": format!("{WIDGET_PREFIX}menu"),
        })
    }
}

/// One button of the user's own.
#[derive(
    Debug, Clone, PartialEq, Eq, Default, serde::Deserialize, serde::Serialize, JsonSchema,
)]
#[serde(default, deny_unknown_fields)]
pub(crate) struct TaskbarButton {
    /// What it says. A button needs this, an icon, or both.
    pub(crate) label: Option<String>,
    /// Its icon, before the label: a name from the icon theme, or a picture
    /// file's path.
    pub(crate) icon: Option<String>,
    /// What each mouse button, or turn of the wheel, runs on it.
    pub(crate) clicks: BTreeMap<MouseButton, ClickCommand>,
}

impl TaskbarButton {
    /// The name of vaht's own button, the one that opens the root menu.
    pub(crate) const ROOT_MENU: &'static str = "root-menu";

    /// Returns vaht's own button for the root menu: the text `vaht`, and a
    /// left click that opens the menu.
    pub(crate) fn root_menu() -> Self {
        toml::from_str("label = \"vaht\"\n[clicks]\nLeft = \"root-menu\"\n")
            .expect("the root menu button is valid")
    }

    /// Reads the buttons a file describes, and adds vaht's own `root-menu`
    /// unless the file describes one of that name.
    pub(crate) fn deserialize_with_root_menu<'de, D: Deserializer<'de>>(
        deserializer: D,
    ) -> Result<BTreeMap<String, Self>, D::Error> {
        let mut buttons =
            <BTreeMap<String, Self> as serde::Deserialize>::deserialize(deserializer)?;
        buttons
            .entry(Self::ROOT_MENU.to_owned())
            .or_insert_with(Self::root_menu);
        Ok(buttons)
    }

    /// Returns whether there is anything to see: a label or an icon.
    pub(crate) fn has_face(&self) -> bool {
        self.label.as_ref().is_some_and(|label| !label.is_empty()) || self.icon.is_some()
    }

    /// Returns every command its clicks run.
    pub(crate) fn commands(&self) -> impl Iterator<Item = &Command> {
        self.clicks.values().map(ClickCommand::command)
    }
}

/// A command as a click writes it, an action or a list of them, and what it
/// means.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ClickCommand {
    /// How the file writes it, to be written back the same.
    written: Written,
    /// What runs.
    command: Command,
}

/// How a click's command is written.
#[derive(Debug, Clone, PartialEq, Eq, serde::Deserialize, serde::Serialize)]
#[serde(untagged)]
enum Written {
    /// One action.
    Action(String),
    /// Several, in order.
    List(Vec<Written>),
}

impl Written {
    /// Returns the command written, or what is wrong with it.
    fn command(&self) -> Result<Command, String> {
        match self {
            Self::Action(text) => Action::parse(text).map(Command::Run),
            Self::List(parts) if parts.is_empty() => {
                Err("an empty array of commands does nothing".to_owned())
            }
            Self::List(parts) => parts
                .iter()
                .map(Self::command)
                .collect::<Result<_, _>>()
                .map(Command::Sequence),
        }
    }
}

impl ClickCommand {
    /// Returns what runs.
    pub(crate) fn command(&self) -> &Command {
        &self.command
    }
}

impl<'de> serde::Deserialize<'de> for ClickCommand {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let written = Written::deserialize(deserializer)?;
        let command = written.command().map_err(de::Error::custom)?;
        Ok(Self { written, command })
    }
}

impl serde::Serialize for ClickCommand {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        self.written.serialize(serializer)
    }
}

impl JsonSchema for ClickCommand {
    fn schema_name() -> std::borrow::Cow<'static, str> {
        "ClickCommand".into()
    }

    fn json_schema(_generator: &mut schemars::SchemaGenerator) -> schemars::Schema {
        schemars::json_schema!({
            "oneOf": [
                { "type": "string", "title": "An action" },
                { "type": "array", "title": "Actions in turn", "items": { "type": "string" } },
            ],
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::{Settings, TaskbarWidget};

    /// Reads `toml` as `settings.toml`.
    fn settings(toml: &str) -> Result<Settings, String> {
        Settings::from_table(toml::from_str(toml).expect("the test's TOML is well-formed"))
    }

    #[test]
    fn a_button_is_read_and_written_back_as_it_was_written() {
        let read = settings(
            "[taskbar]\nwidgets = [\"button:menu\"]\n[taskbar.buttons.menu]\nlabel = \"Menu\"\n\
             [taskbar.buttons.menu.clicks]\nleft = \"root-menu\"\nRight = [\"raise\", \"lower\"]\n",
        )
        .expect("the test's settings are well-formed");
        let written =
            toml::Value::try_from(&read.taskbar).expect("settings always convert to TOML");
        assert_eq!(written["widgets"][0].as_str(), Some("button:menu"));
        assert_eq!(
            written["buttons"]["menu"]["clicks"]["Left"].as_str(),
            Some("root-menu")
        );
        assert_eq!(
            written["buttons"]["menu"]["clicks"]["Right"]
                .as_array()
                .map(Vec::len),
            Some(2)
        );
    }

    #[test]
    fn vahts_root_menu_button_is_there_unless_the_file_describes_one() {
        let has_root_menu = |read: &Settings| read.taskbar.buttons.get("root-menu").cloned();
        let none = settings("").expect("the test's input is well-formed");
        assert_eq!(has_root_menu(&none), Some(TaskbarButton::root_menu()));
        assert_eq!(
            none.taskbar.buttons["root-menu"].label.as_deref(),
            Some("vaht")
        );
        let beside =
            settings("[taskbar.buttons.games]\nlabel = \"G\"\nclicks = { Left = \"raise\" }\n")
                .expect("the test's input is well-formed");
        assert_eq!(has_root_menu(&beside), Some(TaskbarButton::root_menu()));
        assert_eq!(beside.taskbar.buttons.len(), 2);
        let own = settings(
            "[taskbar.buttons.root-menu]\nicon = \"start-here\"\n\
             clicks = { Left = \"root-menu\" }\n",
        )
        .expect("the test's input is well-formed");
        let own = has_root_menu(&own).expect("the test's settings name the menu");
        assert_eq!(own.label, None, "the file's replaces vaht's whole");
        assert_eq!(own.icon.as_deref(), Some("start-here"));
    }

    #[test]
    fn a_click_that_is_no_command_or_no_mouse_button_is_refused() {
        let command = settings("[taskbar.buttons.menu.clicks]\nLeft = \"frobnicate\"\n");
        assert!(command.is_err(), "{command:?}");
        let mouse = settings("[taskbar.buttons.menu.clicks]\nNose = \"raise\"\n")
            .expect_err("no such button");
        assert!(mouse.contains("is no mouse button"), "{mouse}");
        assert!(
            settings("[taskbar]\nwidgets = [\"button:\"]\n").is_err(),
            "no name"
        );
    }

    #[test]
    fn a_button_turned_on_again_goes_first_where_a_menu_button_is() {
        let menu = TaskbarWidget::Button(ButtonName::named("menu").expect("a name"));
        let widgets = [TaskbarWidget::WorkspaceName, TaskbarWidget::Clock];
        let added = menu.added_to(&widgets);
        assert_eq!(added.first(), Some(&menu));
        assert_eq!(menu.removed_from(&added), widgets);
    }
}
