//! The `interface` list: the interface variants, and the settings of the one in
//! effect where the menu is, each a checkbox or a choice.
//!
//! A person sets them once to suit themselves and keeps them whatever the
//! style.
//!
//! Every setting's item is a change of its key in the variant, its mark read
//! from the settings in effect, so the menu and the settings file never
//! disagree. The keys are [`interface::KEYS`], shared with the Output settings
//! window. The built-in variant cannot be changed: a choice makes one named
//! `custom` and shows it in its place.

use vaht_ipc::interface::{self, InterfaceKey as Key};
use vaht_ipc::{
    Interface, InterfaceVariantName, InterfaceVariants, InterfaceWithVariants, Scope, Scoped as _,
    VariantFamily as _, WorkspaceNumber,
};

use super::model::{MenuBuilder, MenuChoice, MenuItem};
use super::scopes::{MenuPlace, OfferedScope};
use crate::config::{
    Action, ButtonName, Command, FrameShown, MenuSettings, SettingChange, Settings, TaskbarButton,
    TaskbarEdge, TaskbarRows, TaskbarSettings, TaskbarWidget,
};
use crate::window_manager::{TitlebarArrangement, TitlebarButton, TitlebarButtons};

/// What the `interface` list of a menu shows.
#[derive(Debug, Clone, Default)]
pub(crate) struct InterfaceLists {
    /// The variants every output can show, narrower scopes' within it.
    choices: VariantChoices,
    /// The variant in effect where the menu is, whose settings are listed.
    in_effect: VariantInEffect,
}

/// Which interface variant one scope can show.
#[derive(Debug, Clone, Default)]
struct VariantChoices {
    /// The variants there are, the built-in one first.
    variants: Vec<InterfaceVariantName>,
    /// The variant assigned to the scope itself; none where it shows the next
    /// wider scope's.
    assigned: Option<InterfaceVariantName>,
    /// What to call showing what the next wider scope does; none for every
    /// output, which has none wider.
    wider_title: Option<&'static str>,
    /// The scope.
    scope: Scope,
    /// The choices of narrower scopes, each with what its submenu is called.
    narrower: Vec<(String, Self)>,
}

/// The interface variant in effect where a menu is.
#[derive(Debug, Clone)]
struct VariantInEffect {
    /// The output and workspace; none in no place, where the built-in one is in
    /// effect.
    place: Option<(String, WorkspaceNumber)>,
    /// The variant.
    variant: InterfaceVariantName,
    /// The variant a choice makes, and the scope it is then shown by, in place
    /// of the built-in one.
    made_instead: Option<(InterfaceVariantName, Scope)>,
    /// What the variant's parent is called; none for the built-in one's.
    parent_title: Option<String>,
}

impl Default for VariantInEffect {
    /// In no place, with no variant but the built-in one.
    fn default() -> Self {
        Self {
            place: None,
            variant: InterfaceVariantName::default(),
            made_instead: Some((
                InterfaceVariantName::named(InterfaceLists::MADE_NAME),
                Scope::default(),
            )),
            parent_title: None,
        }
    }
}

impl InterfaceLists {
    /// What a variant is called that a menu makes, menus having nowhere to type
    /// a name.
    const MADE_NAME: &'static str = "custom";

    /// Returns what a menu at `place` shows of `interface`.
    pub(crate) fn new(interface: &InterfaceWithVariants, place: &MenuPlace) -> Self {
        let shown = interface.interface.shown_on(
            &place.connector,
            Some(place.workspace),
            &interface.displays,
        );
        let variant = shown.choice.variant.unwrap_or_default();
        let made_instead = variant.is_built_in().then(|| {
            let name = interface.variants.unused_name(Self::MADE_NAME);
            (name, shown.scope)
        });
        let parent_title = interface
            .variants
            .parent_of(&variant)
            .filter(|parent| !parent.is_built_in())
            .map(|parent| parent.title().to_owned());
        Self {
            choices: VariantChoices::new(
                interface,
                place.offered(&interface.interface, &interface.displays),
            ),
            in_effect: VariantInEffect {
                place: Some((place.connector.clone(), place.workspace)),
                variant,
                made_instead,
                parent_title,
            },
        }
    }
}

impl VariantChoices {
    /// Returns what `offered`, and each narrower scope in it, can show of
    /// `interface`.
    fn new(interface: &InterfaceWithVariants, offered: OfferedScope) -> Self {
        Self {
            variants: interface.variants.names().collect(),
            assigned: interface.assigned_to(&offered.scope),
            wider_title: interface
                .interface
                .wider_title(&offered.scope, &interface.displays),
            scope: offered.scope,
            narrower: offered
                .narrower
                .into_iter()
                .map(|(label, narrower)| (label, Self::new(interface, narrower)))
                .collect(),
        }
    }

    /// Returns the items: one for showing what a wider scope does, a submenu for
    /// each narrower scope, then one for each variant, the one assigned checked.
    fn items(&self) -> Vec<MenuItem> {
        let mut items = Vec::new();
        if let Some(title) = self.wider_title {
            items.push(self.item(title, None));
            items.push(MenuItem::Separator);
        }
        items.extend(
            self.narrower
                .iter()
                .map(|(label, narrower)| MenuBuilder::submenu_of(label, narrower.items())),
        );
        if !self.narrower.is_empty() {
            items.push(MenuItem::Separator);
        }
        items.extend(
            self.variants
                .iter()
                .map(|variant| self.item(variant.title(), Some(variant))),
        );
        items
    }

    /// Returns the item `label` that has the scope show `variant`, or what the
    /// next wider scope does.
    fn item(&self, label: &str, variant: Option<&InterfaceVariantName>) -> MenuItem {
        MenuItem::Choice {
            label: label.to_owned(),
            choice: MenuChoice::Run {
                command: assigning(&self.scope, variant),
                window: None,
            },
            mark: Some(self.assigned.as_ref() == variant),
            icon: None,
        }
    }
}

/// Returns the command that has `scope` show `variant`, or without one what the
/// next wider scope does.
fn assigning(scope: &Scope, variant: Option<&InterfaceVariantName>) -> Command {
    let change = SettingChange::of_edit(&Interface::assigning(scope, variant))
        .expect("a variant's name is a setting's value");
    Command::Run(match change.value() {
        Some(_) => Action::SetSetting(change),
        None => Action::UnsetSetting(change),
    })
}

/// The interface list of a menu, made from the settings in effect.
#[derive(Debug, Clone)]
pub(super) struct InterfaceList<'settings> {
    /// What the list shows.
    lists: &'settings InterfaceLists,
    /// What frames show, and windows look like, where the menu is.
    frame: FrameShown,
    /// The taskbar there.
    taskbar: TaskbarSettings,
    /// The menus there.
    menus: MenuSettings,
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

    /// Returns the list `lists` are of, with what `settings` have in effect
    /// there.
    pub(super) fn new(settings: &Settings, lists: &'settings InterfaceLists) -> Self {
        let (connector, workspace) = match &lists.in_effect.place {
            Some((connector, workspace)) => (connector.as_str(), Some(*workspace)),
            None => ("", None),
        };
        Self {
            lists,
            frame: settings.frame_on(connector, workspace),
            taskbar: settings.taskbar_on(connector, workspace).into_owned(),
            menus: settings.menus_on(connector, workspace),
        }
    }

    /// Returns whether choosing `command` keeps the menus open: an interface
    /// is tried, and another next to it.
    pub(super) fn keeps_menus_open(command: &Command) -> bool {
        match command {
            Command::Run(Action::SetSetting(change) | Action::UnsetSetting(change)) => {
                change.is_of_interface() || change.is_of_interface_variant()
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
    pub(super) fn items(&self) -> Vec<MenuItem> {
        let frame = &self.frame.frame;
        let mut items = vec![
            Self::submenu("Variant", self.lists.choices.items()),
            MenuItem::Separator,
            self.titlebar_buttons(),
            self.checkbox("Resize Handle", interface::HANDLE, frame.handle),
            self.checkbox(
                "Window Icon in Titlebar",
                interface::TITLEBAR_ICON,
                frame.icon,
            ),
            Self::submenu(
                "Opacity",
                vec![
                    self.opacities(
                        "Focused",
                        interface::FOCUSED_ALPHA,
                        self.frame.alpha.focused,
                    ),
                    self.opacities(
                        "Unfocused",
                        interface::UNFOCUSED_ALPHA,
                        self.frame.alpha.unfocused,
                    ),
                ],
            ),
            self.taskbar(),
            Self::submenu(
                "Menus",
                vec![
                    self.checkbox("Icons", interface::MENU_ICONS, self.menus.icons),
                    self.checkbox(
                        "Window Icons",
                        interface::WINDOW_ICONS,
                        self.menus.window_icons,
                    ),
                    self.checkbox(
                        "Program Icons",
                        interface::INFERRED_ICONS,
                        self.menus.infer_icons,
                    ),
                ],
            ),
            self.checkbox(
                "Snap Layout Picker",
                interface::LAYOUT_PICKER,
                self.frame.layout_picker,
            ),
            self.checkbox("Blur", interface::BLUR, self.frame.blurs),
        ];
        if let Some(reset) = self.reset() {
            items.extend([MenuItem::Separator, reset]);
        }
        items
    }

    /// Returns the submenu of the titlebar's arrangements, and of each button.
    fn titlebar_buttons(&self) -> MenuItem {
        let buttons = &self.frame.frame.titlebar_buttons;
        let mut items: Vec<MenuItem> = TitlebarArrangement::ALL
            .iter()
            .map(|&arrangement| {
                self.choice(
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
            self.choice(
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
    fn opacities(&self, title: &str, key: Key, current: u8) -> MenuItem {
        Self::submenu(
            title,
            Self::OPACITIES
                .iter()
                .map(|&(label, alpha)| {
                    self.choice(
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
    fn taskbar(&self) -> MenuItem {
        let taskbar = &self.taskbar;
        let edges = [
            ("Bottom", "bottom", TaskbarEdge::Bottom),
            ("Top", "top", TaskbarEdge::Top),
        ];
        let mut rows = vec![self.choice(
            "Automatic",
            interface::TASKBAR_ROWS,
            &toml::Value::from("auto"),
            taskbar.rows == TaskbarRows::Auto,
        )];
        rows.extend(Self::ROWS.iter().map(|&count| {
            self.choice(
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
                        self.choice(
                            label,
                            interface::TASKBAR_EDGE,
                            &toml::Value::from(name),
                            taskbar.edge == edge,
                        )
                    })
                    .collect(),
            ),
            Self::submenu("Rows", rows),
            self.checkbox("Auto-hide", interface::TASKBAR_AUTO_HIDE, taskbar.auto_hide),
            Self::submenu(
                "Clock Format",
                Self::CLOCK_FORMATS
                    .iter()
                    .map(|&(label, format)| {
                        self.choice(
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
            self.choice(
                &label,
                interface::TASKBAR_WIDGETS,
                &toml::Value::try_from(&changed).expect("widgets are TOML (tested)"),
                is_shown,
            )
        }));
        Self::submenu("Taskbar", items)
    }

    /// Returns the item that leaves every setting as the variant's parent has
    /// it; none for the built-in variant, which cannot be changed.
    fn reset(&self) -> Option<MenuItem> {
        let in_effect = &self.lists.in_effect;
        let unsets = interface::KEYS
            .iter()
            .map(|key| {
                let path = InterfaceVariants::key_of(&in_effect.variant, key)?;
                Some(Command::Run(Action::UnsetSetting(SettingChange::unset(
                    path,
                ))))
            })
            .collect::<Option<Vec<_>>>()?;
        Some(MenuItem::Choice {
            label: in_effect.parent_title.as_ref().map_or_else(
                || "Reset All to Defaults".to_owned(),
                |parent| format!("Reset All to Those of {parent}"),
            ),
            choice: MenuChoice::Run {
                command: Command::Sequence(unsets),
                window: None,
            },
            mark: None,
            icon: None,
        })
    }

    /// Returns a checkbox that sets `key` to the other of true and false.
    fn checkbox(&self, label: &str, key: Key, is_on: bool) -> MenuItem {
        self.choice(label, key, &toml::Value::Boolean(!is_on), is_on)
    }

    /// Returns an item that sets `key` to `value`, marked when `is_marked`.
    ///
    /// With the built-in variant in effect, another is made that says so and
    /// shown in its place.
    fn choice(&self, label: &str, key: Key, value: &toml::Value, is_marked: bool) -> MenuItem {
        let in_effect = &self.lists.in_effect;
        let saying = |variant: &InterfaceVariantName| {
            let path = InterfaceVariants::key_of(variant, key)
                .expect("the variant is not built in, and the key has parts");
            Command::Run(Action::SetSetting(SettingChange::set(path, value)))
        };
        let command = match &in_effect.made_instead {
            None => saying(&in_effect.variant),
            Some((made, scope)) => {
                Command::Sequence(vec![saying(made), assigning(scope, Some(made))])
            }
        };
        MenuItem::Choice {
            label: label.to_owned(),
            choice: MenuChoice::Run {
                command,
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

    /// Returns the variant a setting is changed in in the tests.
    fn mine() -> InterfaceVariantName {
        InterfaceVariantName::named("mine")
    }

    /// Returns where the tests' menu is, outputs and workspaces being alone.
    fn place() -> MenuPlace {
        MenuPlace {
            connector: "DP-1".to_owned(),
            workspace: "1".parse().expect("the test's number is one"),
            has_other_outputs: false,
            has_other_workspaces: false,
        }
    }

    /// Returns `settings` with the variant `mine`, which says `said`, in
    /// effect everywhere.
    fn with_mine(said: &str) -> Settings {
        toml::from_str(&format!(
            "interface = {{ variant = \"mine\" }}\ninterface_variants.mine = {{ {said} }}\n"
        ))
        .expect("the test's TOML is well-formed")
    }

    /// Returns the list's items with `settings`.
    fn items_of(settings: &Settings) -> Vec<MenuItem> {
        let lists = InterfaceLists::new(&settings.interface_with_variants(), &place());
        InterfaceList::new(settings, &lists).items()
    }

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
        let prefix = format!("{}.{}.", InterfaceVariants::KEY, mine());
        let asked = change.to_string();
        asked
            .strip_prefix(&prefix)
            .unwrap_or_else(|| panic!("a setting of the variant: {asked}"))
            .to_owned()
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
        let settings = with_mine("");
        let items = items_of(&settings);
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
                "Variant",
                "----",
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
        let settings = with_mine("");
        let items = items_of(&settings);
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
        let settings = with_mine("");
        let items = items_of(&settings);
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
            "interface = { variant = \"mine\" }\ninterface_variants.mine = {}\n\
             [taskbar.buttons.clock]\nlabel = \"Time\"\nclicks = { Left = \"exit\" }\n",
        )
        .expect("the test's TOML is well-formed");
        let items = items_of(&settings);
        let taskbar = submenu(&items, "Taskbar");
        assert_eq!(mark(taskbar, "Button (clock)"), Some(false));
        assert_eq!(mark(taskbar, "Clock"), Some(true));
    }

    #[test]
    fn the_titlebar_buttons_offer_the_arrangements_and_each_button() {
        let settings = with_mine("");
        let items = items_of(&settings);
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
        let settings = with_mine("windows = { focused_alpha = 191 }");
        let items = items_of(&settings);
        let focused = submenu(submenu(&items, "Opacity"), "Focused");
        assert_eq!(mark(focused, "75%"), Some(true));
        assert_eq!(mark(focused, "Opaque"), Some(false));
        assert_eq!(asks_for(find(focused, "50%")), "windows.focused_alpha 128");
    }

    #[test]
    fn the_taskbars_widgets_are_checkboxes_that_keep_their_order() {
        let settings = with_mine("");
        let items = items_of(&settings);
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
        let settings = with_mine("");
        let items = items_of(&settings);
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
    fn a_choice_with_the_built_in_variant_makes_another_and_shows_it() {
        let items = items_of(&Settings::default());
        let MenuItem::Choice {
            choice:
                MenuChoice::Run {
                    command: Command::Sequence(commands),
                    ..
                },
            ..
        } = find(&items, "Resize Handle")
        else {
            panic!("a sequence");
        };
        let asked: Vec<String> = commands
            .iter()
            .map(|command| {
                let Command::Run(Action::SetSetting(change)) = command else {
                    panic!("it sets a setting: {command:?}");
                };
                change.to_string()
            })
            .collect();
        assert_eq!(
            asked,
            [
                "interface_variants.custom.windows.frame.handle true",
                "interface.variant \"custom\"",
            ]
        );
        assert!(
            !items.iter().any(
                |item| matches!(item, MenuItem::Choice { label, .. } if label.starts_with("Reset"))
            ),
            "the built-in one has nothing to reset"
        );
    }

    #[test]
    fn each_scope_lists_the_variants_with_its_own_checked() {
        let settings: Settings = toml::from_str(
            "[interface_variants.mine]\n[interface.outputs.DP-1]\nvariant = \"mine\"\n",
        )
        .expect("the test's TOML is well-formed");
        let items = items_of(&settings);
        let every = submenu(&items, "Variant");
        assert_eq!(mark(every, "Built-in"), Some(true));
        assert_eq!(mark(every, "mine"), Some(false));
        let own = submenu(every, "Only this output (DP-1)");
        assert_eq!(mark(own, "Same as Default"), Some(false));
        assert_eq!(mark(own, "mine"), Some(true));
    }
}
