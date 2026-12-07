//! The `preferences` list: the settings a person sets once to suit
//! themselves and keeps whatever the style, each a checkbox or a choice.
//!
//! Every item is one `set-setting` of one key, its mark read from the
//! settings in effect, so the menu and the settings file never disagree. The
//! keys are in [`Preferences::KEYS`], one place, from which "Reset All to
//! Defaults" puts each back.

use super::model::{MenuBuilder, MenuChoice, MenuItem};
use crate::config::{
    Action, Command, SettingChange, Settings, TaskbarEdge, TaskbarRows, TaskbarWidget,
};
use crate::window_manager::{TitlebarArrangement, TitlebarButton, TitlebarButtons};

/// The preferences list of a menu, made from the settings in effect.
#[derive(Debug, Clone, Copy)]
pub(super) struct Preferences<'settings> {
    /// The settings in effect, which the marks say.
    settings: &'settings Settings,
}

/// A setting's key, its parts.
type Key = &'static [&'static str];

impl<'settings> Preferences<'settings> {
    /// The titlebar's buttons.
    const BUTTONS_KEY: Key = &["windows", "frame", "titlebar_buttons"];
    /// Whether frames have a handle.
    const HANDLE_KEY: Key = &["windows", "frame", "handle"];
    /// Whether the titlebar shows the window's icon.
    const TITLEBAR_ICON_KEY: Key = &["windows", "frame", "icon"];
    /// How opaque a focused window is.
    const FOCUSED_ALPHA_KEY: Key = &["windows", "focused_alpha"];
    /// How opaque an unfocused window is.
    const UNFOCUSED_ALPHA_KEY: Key = &["windows", "unfocused_alpha"];
    /// The edge the taskbar is on.
    const EDGE_KEY: Key = &["taskbar", "edge"];
    /// How many rows the taskbar is.
    const ROWS_KEY: Key = &["taskbar", "rows"];
    /// Whether the taskbar hides until the pointer touches its edge.
    const AUTO_HIDE_KEY: Key = &["taskbar", "auto_hide"];
    /// What the taskbar shows.
    const WIDGETS_KEY: Key = &["taskbar", "widgets"];
    /// How the taskbar's clock writes the time.
    const CLOCK_FORMAT_KEY: Key = &["taskbar", "clock", "format"];
    /// Whether menus show icons.
    const MENU_ICONS_KEY: Key = &["menus", "icons"];
    /// Whether lists of windows show each window's icon.
    const WINDOW_ICONS_KEY: Key = &["menus", "window_icons"];
    /// Whether items that run a program show the program's icon.
    const INFERRED_ICONS_KEY: Key = &["menus", "infer_icons"];
    /// Whether dragging to the top edge shows the picker of layouts.
    const PICKER_KEY: Key = &["windows", "snapping", "layout_picker"];
    /// Whether programs that ask have what is behind them blurred.
    const BLUR_KEY: Key = &["blur", "enabled"];

    /// Every setting the list changes: what "Reset All to Defaults" puts back.
    const KEYS: [Key; 15] = [
        Self::BUTTONS_KEY,
        Self::HANDLE_KEY,
        Self::TITLEBAR_ICON_KEY,
        Self::FOCUSED_ALPHA_KEY,
        Self::UNFOCUSED_ALPHA_KEY,
        Self::EDGE_KEY,
        Self::ROWS_KEY,
        Self::AUTO_HIDE_KEY,
        Self::WIDGETS_KEY,
        Self::CLOCK_FORMAT_KEY,
        Self::MENU_ICONS_KEY,
        Self::WINDOW_ICONS_KEY,
        Self::INFERRED_ICONS_KEY,
        Self::PICKER_KEY,
        Self::BLUR_KEY,
    ];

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

    /// Returns the list of the preferences in `settings`.
    pub(super) const fn new(settings: &'settings Settings) -> Self {
        Self { settings }
    }

    /// Returns whether choosing `command` keeps the menus open: a preference
    /// is tried, and another next to it.
    pub(super) fn keeps_menus_open(command: &Command) -> bool {
        match command {
            Command::Run(Action::SetSetting(change) | Action::UnsetSetting(change)) => {
                Self::KEYS.iter().any(|key| change.is_of(key))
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
            Self::checkbox("Resize Handle", Self::HANDLE_KEY, frame.handle),
            Self::checkbox(
                "Window Icon in Titlebar",
                Self::TITLEBAR_ICON_KEY,
                frame.icon,
            ),
            Self::submenu(
                "Opacity",
                vec![
                    Self::opacities(
                        "Focused",
                        Self::FOCUSED_ALPHA_KEY,
                        settings.windows.focused_alpha(),
                    ),
                    Self::opacities(
                        "Unfocused",
                        Self::UNFOCUSED_ALPHA_KEY,
                        settings.windows.unfocused_alpha(),
                    ),
                ],
            ),
            self.taskbar(),
            Self::submenu(
                "Menus",
                vec![
                    Self::checkbox("Icons", Self::MENU_ICONS_KEY, settings.menus.icons),
                    Self::checkbox(
                        "Window Icons",
                        Self::WINDOW_ICONS_KEY,
                        settings.menus.window_icons,
                    ),
                    Self::checkbox(
                        "Program Icons",
                        Self::INFERRED_ICONS_KEY,
                        settings.menus.infer_icons,
                    ),
                ],
            ),
            Self::checkbox(
                "Snap Layout Picker",
                Self::PICKER_KEY,
                settings.windows.snapping.layout_picker,
            ),
            Self::checkbox("Blur", Self::BLUR_KEY, settings.blur.enabled),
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
                    Self::BUTTONS_KEY,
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
                Self::BUTTONS_KEY,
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
            Self::ROWS_KEY,
            &toml::Value::from("auto"),
            taskbar.rows == TaskbarRows::Auto,
        )];
        rows.extend(Self::ROWS.iter().map(|&count| {
            Self::choice(
                &count.to_string(),
                Self::ROWS_KEY,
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
                            Self::EDGE_KEY,
                            &toml::Value::from(name),
                            taskbar.edge == edge,
                        )
                    })
                    .collect(),
            ),
            Self::submenu("Rows", rows),
            Self::checkbox("Auto-hide", Self::AUTO_HIDE_KEY, taskbar.auto_hide),
            Self::submenu(
                "Clock Format",
                Self::CLOCK_FORMATS
                    .iter()
                    .map(|&(label, format)| {
                        Self::choice(
                            label,
                            Self::CLOCK_FORMAT_KEY,
                            &toml::Value::from(format),
                            clock == format,
                        )
                    })
                    .collect(),
            ),
            MenuItem::Separator,
        ];
        items.extend(Self::WIDGETS.iter().map(|&(widget, label)| {
            let is_shown = taskbar.widgets.contains(&widget);
            let changed = if is_shown {
                widget.removed_from(&taskbar.widgets)
            } else {
                widget.added_to(&taskbar.widgets)
            };
            Self::choice(
                label,
                Self::WIDGETS_KEY,
                &toml::Value::try_from(&changed).expect("widgets are TOML (tested)"),
                is_shown,
            )
        }));
        Self::submenu("Taskbar", items)
    }

    /// Returns the item that puts every preference back to its default.
    fn reset() -> MenuItem {
        let unsets = Self::KEYS
            .iter()
            .map(|key| {
                Command::Run(Action::UnsetSetting(SettingChange::unset(
                    key.iter().map(|&part| part.to_owned()).collect(),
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
    fn the_list_has_the_preferences_in_order() {
        let settings = Settings::default();
        let items = Preferences::new(&settings).items();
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
        let items = Preferences::new(&settings).items();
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
    fn the_titlebar_buttons_offer_the_arrangements_and_each_button() {
        let settings = Settings::default();
        let items = Preferences::new(&settings).items();
        let buttons = submenu(&items, "Titlebar Buttons");
        assert_eq!(mark(buttons, "Buttons on the Right"), Some(true));
        assert_eq!(mark(buttons, "Buttons on the Left"), Some(false));
        assert_eq!(
            asks_for(find(buttons, "Buttons on the Left")),
            "windows.frame.titlebar_buttons { left = [\"close\", \"minimize\", \"maximize\"], right = [] }",
            "the buttons shown, in that arrangement's order"
        );
        assert_eq!(mark(buttons, "Close"), Some(true));
        assert_eq!(mark(buttons, "Shade"), Some(false));
        assert_eq!(
            asks_for(find(buttons, "Shade")),
            "windows.frame.titlebar_buttons { left = [], right = [\"shade\", \"minimize\", \"maximize\", \"close\"] }"
        );
        assert_eq!(
            asks_for(find(buttons, "Close")),
            "windows.frame.titlebar_buttons { left = [], right = [\"minimize\", \"maximize\"] }"
        );
    }

    #[test]
    fn the_opacity_in_effect_is_checked() {
        let settings = Settings {
            windows: toml::from_str("focused_alpha = 191").expect("valid"),
            ..Settings::default()
        };
        let items = Preferences::new(&settings).items();
        let focused = submenu(submenu(&items, "Opacity"), "Focused");
        assert_eq!(mark(focused, "75%"), Some(true));
        assert_eq!(mark(focused, "Opaque"), Some(false));
        assert_eq!(asks_for(find(focused, "50%")), "windows.focused_alpha 128");
    }

    #[test]
    fn the_taskbars_widgets_are_checkboxes_that_keep_their_order() {
        let settings = Settings::default();
        let items = Preferences::new(&settings).items();
        let taskbar = submenu(&items, "Taskbar");
        assert_eq!(mark(taskbar, "Clock"), Some(true));
        assert_eq!(mark(taskbar, "Next Window"), Some(false));
        assert_eq!(
            asks_for(find(taskbar, "Next Window")),
            "taskbar.widgets [\"workspace-previous\", \"workspace-name\", \"workspace-next\", \"window-list\", \"window-next\", \"tray\", \"clock\"]"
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
    fn resetting_unsets_every_preference_and_every_preference_keeps_the_menus_open() {
        let settings = Settings::default();
        let items = Preferences::new(&settings).items();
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
        assert_eq!(unsets.len(), Preferences::KEYS.len());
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
        for key in Preferences::KEYS {
            let mut node = &value;
            for part in key {
                node = node
                    .get(part)
                    .unwrap_or_else(|| panic!("{key:?} is no setting (stopped at {part})"));
            }
        }
    }
}
