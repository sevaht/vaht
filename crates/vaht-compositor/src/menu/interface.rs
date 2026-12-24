//! The `interface` list: the interface settings, each a checkbox or a choice.
//!
//! A person sets them once to suit themselves and keeps them whatever the
//! style.
//!
//! Every item is one `set-setting` of one key, its mark read from the
//! settings in effect, so the menu and the settings file never disagree. The
//! keys are [`interface::KEYS`], shared with the Output settings window, from which
//! "Reset All to Defaults" puts each back.

use vaht_ipc::ConfigPath;
use vaht_ipc::interface::{self, InterfaceKey as Key};

use super::model::{MenuBuilder, MenuChoice, MenuItem};
use crate::config::{
    Action, ButtonName, Command, SettingChange, Settings, TaskbarButton, TaskbarEdge, TaskbarRows,
    TaskbarWidget,
};
use crate::window_manager::{TitlebarArrangement, TitlebarButton, TitlebarButtons};

/// The interface list of a menu, made from the settings in effect.
#[derive(Debug, Clone, Copy)]
pub(super) struct InterfaceList<'settings> {
    /// The settings in effect, which the marks say.
    settings: &'settings Settings,
}

impl<'settings> InterfaceList<'settings> {
    /// The titlebar buttons, in the order the list shows them.
    const BUTTONS: [(TitlebarButton, &'static str); 6] = [
        (TitlebarButton::Menu, "Menu"),
        (TitlebarButton::Stick, "Stick"),
        (TitlebarButton::Shade, "Shade"),
        (TitlebarButton::Minimize, "Minimize"),
        (TitlebarButton::Maximize, "Maximize"),
        (TitlebarButton::Close, "Close"),
    ];

    /// The taskbar's widgets, in the order the list shows them.
    const WIDGETS: [(TaskbarWidget, &'static str); 8] = [
        (TaskbarWidget::WorkspacePrevious, "Previous Workspace"),
        (TaskbarWidget::WorkspaceName, "Workspace Name"),
        (TaskbarWidget::WorkspaceNext, "Next Workspace"),
        (TaskbarWidget::WindowPrevious, "Previous Window"),
        (TaskbarWidget::WindowList, "Window List"),
        (TaskbarWidget::WindowNext, "Next Window"),
        (TaskbarWidget::Tray, "Tray"),
        (TaskbarWidget::Clock, "Clock"),
    ];

    /// The clock formats offered, as a label and `strftime`'s way of writing it.
    const CLOCK_FORMATS: [(&'static str, &'static str); 4] = [
        ("24-hour", "%k:%M"),
        ("24-hour with Seconds", "%k:%M:%S"),
        ("12-hour", "%l:%M %p"),
        ("12-hour with Seconds", "%l:%M:%S %p"),
    ];

    /// The opacities offered, as a label and 0 to 255.
    const OPACITIES: [(&'static str, u8); 4] =
        [("Opaque", 255), ("90%", 230), ("75%", 191), ("50%", 128)];

    /// The numbers of rows offered, besides automatic.
    const ROWS: [u32; 3] = [1, 2, 3];

    /// Returns the list of the interface settings in `settings`.
    pub(super) const fn new(settings: &'settings Settings) -> Self {
        Self { settings }
    }

    /// Returns whether choosing `command` keeps the menus open: an interface
    /// is tried, and another next to it.
    pub(super) fn keeps_menus_open(command: &Command) -> bool {
        match command {
            Command::Run(Action::SetSetting(change) | Action::UnsetSetting(change)) => {
                interface::KEYS.iter().any(|key| change.is_of(key))
            }
            Command::Sequence(commands) => {
                !commands.is_empty() && commands.iter().all(Self::keeps_menus_open)
            }
            Command::Run(_)
            | Command::Repeat { .. }
            | Command::Toggle(_)
            | Command::If { .. }
            | Command::ForEach { .. }
            | Command::Delay(_) => false,
        }
    }

    /// Returns the list's items.
    pub(super) fn items(self) -> Vec<MenuItem> {
        let settings = self.settings;
        let frame = &settings.windows.frame;
        vec![
            self.titlebar_buttons(),
            Self::checkbox("Resize Handle", interface::HANDLE, frame.handle),
            Self::checkbox(
                "Window Icon in Titlebar",
                interface::TITLEBAR_ICON,
                frame.icon,
            ),
            Self::submenu(
                "Opacity",
                vec![
                    Self::opacities(
                        "Focused",
                        interface::FOCUSED_ALPHA,
                        settings.windows.focused_alpha(),
                    ),
                    Self::opacities(
                        "Unfocused",
                        interface::UNFOCUSED_ALPHA,
                        settings.windows.unfocused_alpha(),
                    ),
                ],
            ),
            self.taskbar(),
            Self::submenu(
                "Menus",
                vec![
                    Self::checkbox("Icons", interface::MENU_ICONS, settings.menus.icons),
                    Self::checkbox(
                        "Window Icons",
                        interface::WINDOW_ICONS,
                        settings.menus.window_icons,
                    ),
                    Self::checkbox(
                        "Program Icons",
                        interface::INFERRED_ICONS,
                        settings.menus.infer_icons,
                    ),
                ],
            ),
            Self::checkbox(
                "Snap Layout Picker",
                interface::LAYOUT_PICKER,
                settings.windows.snapping.layout_picker,
            ),
            Self::checkbox("Blur", interface::BLUR, settings.blur.enabled),
            MenuItem::Separator,
            Self::reset(),
        ]
    }

    /// Returns the submenu of the titlebar's arrangements, and of each button.
    fn titlebar_buttons(self) -> MenuItem {
        let buttons = &self.settings.windows.frame.titlebar_buttons;
        let mut items: Vec<MenuItem> = TitlebarArrangement::ALL
            .iter()
            .map(|&arrangement| {
                Self::choice(
                    arrangement.label(),
                    interface::TITLEBAR_BUTTONS,
                    &Self::buttons_value(&buttons.arranged(arrangement)),
                    buttons.arrangement() == Some(arrangement),
                )
            })
            .collect();
        items.push(MenuItem::Separator);
        items.extend(Self::BUTTONS.iter().map(|&(button, label)| {
            let is_shown = buttons.shows(button);
            let changed = if is_shown {
                buttons.without(button)
            } else {
                buttons.with(button)
            };
            Self::choice(
                label,
                interface::TITLEBAR_BUTTONS,
                &Self::buttons_value(&changed),
                is_shown,
            )
        }));
        Self::submenu("Titlebar Buttons", items)
    }

    /// Returns `buttons` as a setting's value.
    fn buttons_value(buttons: &TitlebarButtons) -> toml::Value {
        toml::Value::try_from(buttons).expect("buttons are TOML (tested)")
    }

    /// Returns the submenu `title` of the opacities, the one that is
    /// `current` checked.
    fn opacities(title: &str, key: Key, current: u8) -> MenuItem {
        Self::submenu(
            title,
            Self::OPACITIES
                .iter()
                .map(|&(label, alpha)| {
                    Self::choice(
                        label,
                        key,
                        &toml::Value::from(i64::from(alpha)),
                        alpha == current,
                    )
                })
                .collect(),
        )
    }

    /// Returns the taskbar's submenu: where it is, how tall, whether it
    /// hides, and what it shows.
    fn taskbar(self) -> MenuItem {
        let taskbar = &self.settings.taskbar;
        let edges = [
            ("Bottom", "bottom", TaskbarEdge::Bottom),
            ("Top", "top", TaskbarEdge::Top),
        ];
        let mut rows = vec![Self::choice(
            "Automatic",
            interface::TASKBAR_ROWS,
            &toml::Value::from("auto"),
            taskbar.rows == TaskbarRows::Auto,
        )];
        rows.extend(Self::ROWS.iter().map(|&count| {
            Self::choice(
                &count.to_string(),
                interface::TASKBAR_ROWS,
                &toml::Value::from(i64::from(count)),
                TaskbarRows::fixed(count) == Some(taskbar.rows),
            )
        }));
        let clock = taskbar.clock.format.to_string();
        let mut items = vec![
            Self::submenu(
                "Position",
                edges
                    .iter()
                    .map(|&(label, name, edge)| {
                        Self::choice(
                            label,
                            interface::TASKBAR_EDGE,
                            &toml::Value::from(name),
                            taskbar.edge == edge,
                        )
                    })
                    .collect(),
            ),
            Self::submenu("Rows", rows),
            Self::checkbox("Auto-hide", interface::TASKBAR_AUTO_HIDE, taskbar.auto_hide),
            Self::submenu(
                "Clock Format",
                Self::CLOCK_FORMATS
                    .iter()
                    .map(|&(label, format)| {
                        Self::choice(
                            label,
                            interface::CLOCK_FORMAT,
                            &toml::Value::from(format),
                            clock == format,
                        )
                    })
                    .collect(),
            ),
            MenuItem::Separator,
        ];
        // Every button is listed by its button name, so one called "clock"
        // is not taken for the clock; vaht's own comes first.
        let button = |name: &str| {
            let widget = TaskbarWidget::Button(ButtonName::named(name)?);
            Some((widget, format!("Button ({name})")))
        };
        let root_menu = taskbar
            .buttons
            .contains_key(TaskbarButton::ROOT_MENU)
            .then(|| button(TaskbarButton::ROOT_MENU))
            .flatten();
        let own = taskbar
            .buttons
            .keys()
            .filter(|name| *name != TaskbarButton::ROOT_MENU)
            .filter_map(|name| button(name));
        let widgets = root_menu
            .into_iter()
            .chain(
                Self::WIDGETS
                    .iter()
                    .map(|(widget, label)| (widget.clone(), (*label).to_owned())),
            )
            .chain(own);
        items.extend(widgets.map(|(widget, label)| {
            let is_shown = taskbar.widgets.contains(&widget);
            let changed = if is_shown {
                widget.removed_from(&taskbar.widgets)
            } else {
                widget.added_to(&taskbar.widgets)
            };
            Self::choice(
                &label,
                interface::TASKBAR_WIDGETS,
                &toml::Value::try_from(&changed).expect("widgets are TOML (tested)"),
                is_shown,
            )
        }));
        Self::submenu("Taskbar", items)
    }

    /// Returns the item that puts every interface setting back to its default.
    fn reset() -> MenuItem {
        let unsets = interface::KEYS
            .iter()
            .map(|key| {
                Command::Run(Action::UnsetSetting(SettingChange::unset(
                    ConfigPath::of_static(key),
                )))
            })
            .collect();
        MenuItem::Choice {
            label: "Reset All to Defaults".to_owned(),
            choice: MenuChoice::Run {
                command: Command::Sequence(unsets),
                window: None,
            },
            mark: None,
            icon: None,
        }
    }

    /// Returns a checkbox that sets `key` to the other of true and false.
    fn checkbox(label: &str, key: Key, is_on: bool) -> MenuItem {
        Self::choice(label, key, &toml::Value::Boolean(!is_on), is_on)
    }

    /// Returns an item that sets `key` to `value`, marked when `is_marked`.
    fn choice(label: &str, key: Key, value: &toml::Value, is_marked: bool) -> MenuItem {
        MenuItem::Choice {
            label: label.to_owned(),
            choice: MenuChoice::Run {
                command: Command::Run(Action::SetSetting(SettingChange::new(key, value))),
                window: None,
            },
            mark: Some(is_marked),
            icon: None,
        }
    }

    /// Returns a submenu titled `title` of `items`.
    fn submenu(title: &str, items: Vec<MenuItem>) -> MenuItem {
        MenuBuilder::submenu_of(title, items)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Returns what `item` asks for when chosen, as `set-setting` takes it.
    fn asks_for(item: &MenuItem) -> String {
        let MenuItem::Choice {
            choice:
                MenuChoice::Run {
                    command: Command::Run(Action::SetSetting(change)),
                    ..
                },
            ..
        } = item
        else {
            panic!("an item that sets a setting: {item:?}");
        };
        change.to_string()
    }

    /// Returns the item titled `label` in `items`.
    fn find<'items>(items: &'items [MenuItem], label: &str) -> &'items MenuItem {
        items
            .iter()
            .find(|item| match item {
                MenuItem::Choice { label: found, .. } | MenuItem::Submenu { label: found, .. } => {
                    found == label
                }
                MenuItem::Inert { .. } | MenuItem::Separator => false,
            })
            .unwrap_or_else(|| panic!("no item {label}"))
    }

    /// Returns the items of the submenu titled `label` in `items`.
    fn submenu<'items>(items: &'items [MenuItem], label: &str) -> &'items [MenuItem] {
        let MenuItem::Submenu { menu, .. } = find(items, label) else {
            panic!("{label} is a submenu");
        };
        &menu.items
    }

    /// Returns the mark of the item titled `label` in `items`.
    fn mark(items: &[MenuItem], label: &str) -> Option<bool> {
        let MenuItem::Choice { mark, .. } = find(items, label) else {
            panic!("{label} is a choice");
        };
        *mark
    }

    #[test]
    fn the_list_has_the_interface_settings_in_order() {
        let settings = Settings::default();
        let items = InterfaceList::new(&settings).items();
        let labels: Vec<&str> = items
            .iter()
            .map(|item| match item {
                MenuItem::Choice { label, .. } | MenuItem::Submenu { label, .. } => label.as_str(),
                MenuItem::Inert { .. } | MenuItem::Separator => "----",
            })
            .collect();
        assert_eq!(
            labels,
            [
                "Titlebar Buttons",
                "Resize Handle",
                "Window Icon in Titlebar",
                "Opacity",
                "Taskbar",
                "Menus",
                "Snap Layout Picker",
                "Blur",
                "----",
                "Reset All to Defaults",
            ]
        );
    }

    #[test]
    fn a_checkbox_asks_for_the_other_state_of_its_own_setting() {
        let settings = Settings::default();
        let items = InterfaceList::new(&settings).items();
        assert_eq!(mark(&items, "Resize Handle"), Some(false));
        assert_eq!(
            asks_for(find(&items, "Resize Handle")),
            "windows.frame.handle true"
        );
        assert_eq!(mark(&items, "Window Icon in Titlebar"), Some(true));
        assert_eq!(
            asks_for(find(&items, "Window Icon in Titlebar")),
            "windows.frame.icon false"
        );
    }

    #[test]
    fn vahts_own_button_is_listed_first_by_its_button_name() {
        let settings = Settings::default();
        let items = InterfaceList::new(&settings).items();
        let widgets: Vec<&str> = submenu(&items, "Taskbar")
            .iter()
            .filter_map(|item| match item {
                MenuItem::Choice { label, .. } => Some(label.as_str()),
                MenuItem::Submenu { .. } | MenuItem::Inert { .. } | MenuItem::Separator => None,
            })
            .collect();
        let first = widgets
            .iter()
            .position(|&label| label == "Button (root-menu)")
            .expect("the menu lists the item");
        assert_eq!(widgets[first + 1], "Previous Workspace");
        assert!(!widgets.contains(&"vaht"), "{widgets:?}");
    }

    #[test]
    fn a_button_of_the_users_is_listed_by_its_name_not_its_label() {
        let settings: Settings = toml::from_str(
            "[taskbar.buttons.clock]\nlabel = \"Time\"\nclicks = { Left = \"exit\" }\n",
        )
        .expect("the test's TOML is well-formed");
        let items = InterfaceList::new(&settings).items();
        let taskbar = submenu(&items, "Taskbar");
        assert_eq!(mark(taskbar, "Button (clock)"), Some(false));
        assert_eq!(mark(taskbar, "Clock"), Some(true));
    }

    #[test]
    fn the_titlebar_buttons_offer_the_arrangements_and_each_button() {
        let settings = Settings::default();
        let items = InterfaceList::new(&settings).items();
        let buttons = submenu(&items, "Titlebar Buttons");
        assert_eq!(mark(buttons, "Buttons on the Right"), Some(true));
        assert_eq!(mark(buttons, "Buttons on the Left"), Some(false));
        assert_eq!(
            asks_for(find(buttons, "Buttons on the Left")),
            "windows.frame.titlebar_buttons { left = [\"close\", \"minimize\", \"maximize\"], \
             right = [] }",
            "the buttons shown, in that arrangement's order"
        );
        assert_eq!(mark(buttons, "Close"), Some(true));
        assert_eq!(mark(buttons, "Shade"), Some(false));
        assert_eq!(
            asks_for(find(buttons, "Shade")),
            "windows.frame.titlebar_buttons { left = [], right = [\"shade\", \"minimize\", \
             \"maximize\", \"close\"] }"
        );
        assert_eq!(
            asks_for(find(buttons, "Close")),
            "windows.frame.titlebar_buttons { left = [], right = [\"minimize\", \"maximize\"] }"
        );
    }

    #[test]
    fn the_opacity_in_effect_is_checked() {
        let settings = Settings {
            windows: toml::from_str("focused_alpha = 191").expect("the test's TOML is well-formed"),
            ..Settings::default()
        };
        let items = InterfaceList::new(&settings).items();
        let focused = submenu(submenu(&items, "Opacity"), "Focused");
        assert_eq!(mark(focused, "75%"), Some(true));
        assert_eq!(mark(focused, "Opaque"), Some(false));
        assert_eq!(asks_for(find(focused, "50%")), "windows.focused_alpha 128");
    }

    #[test]
    fn the_taskbars_widgets_are_checkboxes_that_keep_their_order() {
        let settings = Settings::default();
        let items = InterfaceList::new(&settings).items();
        let taskbar = submenu(&items, "Taskbar");
        assert_eq!(mark(taskbar, "Clock"), Some(true));
        assert_eq!(mark(taskbar, "Next Window"), Some(false));
        assert_eq!(
            asks_for(find(taskbar, "Next Window")),
            "taskbar.widgets [\"workspace-previous\", \"workspace-name\", \"workspace-next\", \
             \"window-list\", \"window-next\", \"tray\", \"clock\"]"
        );
        assert_eq!(
            asks_for(find(submenu(taskbar, "Position"), "Top")),
            "taskbar.edge \"top\""
        );
        let formats = submenu(taskbar, "Clock Format");
        assert_eq!(mark(formats, "24-hour"), Some(true));
        assert_eq!(mark(formats, "12-hour"), Some(false));
        assert_eq!(
            asks_for(find(formats, "12-hour")),
            "taskbar.clock.format \"%l:%M %p\""
        );
        assert_eq!(mark(submenu(taskbar, "Rows"), "Automatic"), Some(true));
        assert_eq!(
            asks_for(find(submenu(taskbar, "Rows"), "2")),
            "taskbar.rows 2"
        );
    }

    #[test]
    fn resetting_unsets_every_interface_setting_and_each_keeps_the_menus_open() {
        let settings = Settings::default();
        let items = InterfaceList::new(&settings).items();
        let MenuItem::Choice { choice, .. } = find(&items, "Reset All to Defaults") else {
            panic!("a choice");
        };
        let MenuChoice::Run {
            command: Command::Sequence(unsets),
            ..
        } = choice
        else {
            panic!("a sequence");
        };
        assert_eq!(unsets.len(), interface::KEYS.len());
        assert!(choice.keeps_menus_open(), "the reset too");
        for item in &items {
            if let MenuItem::Choice { choice, .. } = item {
                assert!(choice.keeps_menus_open());
            }
        }
    }

    #[test]
    fn every_key_the_list_changes_is_a_setting_vaht_has() {
        let value = crate::config::schema::settings_value(&Settings::default());
        for key in interface::KEYS {
            let mut node = &value;
            for part in key {
                node = node
                    .get(part)
                    .unwrap_or_else(|| panic!("{key:?} is no setting (stopped at {part})"));
            }
        }
    }
}
