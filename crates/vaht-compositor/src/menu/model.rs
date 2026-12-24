//! What a menu shows, whoever shows it (01 §6.4).
//!
//! A [`MenuModel`] is a value: a title and items, each with its label, what
//! choosing it does ([`MenuChoice`]) or the submenu it opens, and its mark
//! (a toggle's check). [`MenuBuilder`] makes one from a menu of
//! `menus.toml` and what the window manager knows as the menu opens: toggles
//! read the window's state, and generated lists read the workspaces and
//! windows. The model knows nothing of how it is drawn.

use std::collections::HashMap;

use vaht_ipc::MenuAction;

use super::interface::InterfaceList;
use super::styles::StyleChoices;
use crate::backlight::BrightnessChange;
use crate::config::{
    Action, Command, InferredIcon, MenuDefinition, MenuEntry, MenuGenerator, Menus, Settings,
    WindowManagerAction, WindowToggle,
};
use crate::input_emulation::EmulatingClientId;
use crate::program_finder::GTK_SETTINGS_PROGRAM;
use crate::tray::{TrayItemKey, TrayMenu, TrayMenuEntry};
use crate::window_manager::{AlphaChange, StackLayer, WindowId, WindowManager, WorkspaceTarget};

/// A menu: its title and items.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct MenuModel {
    /// The title shown above the items, if any.
    pub(crate) title: Option<String>,
    /// The items, top to bottom.
    pub(crate) items: Vec<MenuItem>,
}

/// One item of a menu.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum MenuItem {
    /// An item that does something when chosen.
    Choice {
        /// What it says.
        label: String,
        /// What choosing it does.
        choice: MenuChoice,
        /// Its toggle's mark, if it toggles something.
        mark: Option<bool>,
        /// Its icon, if it shows one: a window's, in a list of windows.
        icon: Option<vaht_ui::Icon>,
    },
    /// An item that opens another menu.
    Submenu {
        /// What it says.
        label: String,
        /// The menu it opens.
        menu: MenuModel,
        /// Its icon, if it shows one.
        icon: Option<vaht_ui::Icon>,
        /// For a pipe menu, the command line whose output fills it when it
        /// opens; `menu` waits for it meanwhile.
        pipe: Option<String>,
    },
    /// Text that does nothing.
    Inert {
        /// What it says.
        label: String,
    },
    /// A line between items.
    Separator,
}

impl MenuModel {
    /// Returns the tray item's `menu` as a model: an entry that cannot be
    /// chosen is inert text.
    pub(crate) fn of_tray_menu(menu: &TrayMenu) -> Self {
        Self {
            title: None,
            items: Self::tray_items(menu.item, &menu.entries),
        }
    }

    /// Returns `entries`, of the tray item `item`'s menu, as items.
    fn tray_items(item: TrayItemKey, entries: &[TrayMenuEntry]) -> Vec<MenuItem> {
        entries
            .iter()
            .map(|entry| match entry {
                TrayMenuEntry::Choice {
                    id,
                    label,
                    is_enabled: true,
                    mark,
                } => MenuItem::Choice {
                    label: label.clone(),
                    choice: MenuChoice::TrayMenuEntry { item, id: *id },
                    mark: *mark,
                    icon: None,
                },
                TrayMenuEntry::Choice {
                    label,
                    is_enabled: false,
                    ..
                } => MenuItem::Inert {
                    label: label.clone(),
                },
                TrayMenuEntry::Submenu { label, entries } => MenuItem::Submenu {
                    label: label.clone(),
                    menu: Self {
                        title: None,
                        items: Self::tray_items(item, entries),
                    },
                    icon: None,
                    pipe: None,
                },
                TrayMenuEntry::Separator => MenuItem::Separator,
            })
            .collect()
    }
}

impl MenuItem {
    /// Returns what the item says; nothing for a separator.
    pub(crate) fn label(&self) -> Option<&str> {
        match self {
            Self::Choice { label, .. } | Self::Submenu { label, .. } | Self::Inert { label } => {
                Some(label)
            }
            Self::Separator => None,
        }
    }

    /// Returns whether the item shows a check mark.
    pub(crate) const fn is_checked(&self) -> bool {
        matches!(
            self,
            Self::Choice {
                mark: Some(true),
                ..
            }
        )
    }

    /// Returns whether the item shows an icon.
    pub(crate) const fn has_icon(&self) -> bool {
        matches!(
            self,
            Self::Choice { icon: Some(_), .. } | Self::Submenu { icon: Some(_), .. }
        )
    }

    /// Returns whether the item can be highlighted and chosen.
    pub(crate) const fn is_selectable(&self) -> bool {
        matches!(self, Self::Choice { .. } | Self::Submenu { .. })
    }
}

/// What choosing an item does.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum MenuChoice {
    /// Runs a command on a window (the menu's), or on none.
    Run {
        /// What choosing the item runs.
        command: Command,
        /// The window it acts on.
        window: Option<WindowId>,
    },
    /// Brings a window forward: shows its workspace, restores it, focuses
    /// and raises it.
    Activate(WindowId),
    /// Tells a tray item that an entry of its menu was chosen.
    TrayMenuEntry {
        /// The tray item.
        item: TrayItemKey,
        /// The item's id for the entry.
        id: i32,
    },
    /// Answers an IPC client's pick with item `index` of its list.
    AnswerPick(usize),
    /// Answers whether an X program (its emulating client `client`) may
    /// emulate input.
    AnswerInputEmulation {
        /// The client asked about.
        client: EmulatingClientId,
        /// Whether it may.
        is_allowed: bool,
        /// The program, if the answer is for it from now on, not just
        /// until vaht exits.
        from_now_on: Option<String>,
    },
    /// Kills the program of a window that is not responding.
    Kill(WindowId),
    /// Does nothing but close the menu.
    Dismiss,
}

impl MenuChoice {
    /// Returns whether choosing leaves the menus open, as Fluxbox's style
    /// menus do.
    ///
    /// One style or interface setting can then be tried after another.
    pub(crate) fn keeps_menus_open(&self) -> bool {
        let Self::Run { command, .. } = self else {
            return false;
        };
        matches!(command, Command::Run(Action::SetStyle(_)))
            || matches!(
                command,
                Command::Run(Action::SetSetting(change)) if change.is_of_look()
            )
            || InterfaceList::keeps_menus_open(command)
    }
}

/// Makes menus from `menus.toml` and the window manager's state.
#[derive(Debug, Clone)]
pub(crate) struct MenuBuilder<'state> {
    /// The menus as written.
    menus: &'state Menus,
    /// The windows and workspaces.
    window_manager: &'state WindowManager,
    /// The window the menu is about (the window menu's), if any.
    window: Option<WindowId>,
    /// What the `styles` and `style-options` lists show.
    styles: StyleChoices,
    /// The settings in effect, for the `interface` list.
    settings: &'state Settings,
    /// Each window's icon, for lists of windows that show them.
    window_icons: HashMap<WindowId, vaht_ui::Icon>,
    /// The icons `menus.toml` names, by the name written, those found.
    named_icons: HashMap<String, vaht_ui::Icon>,
    /// The profiles and outputs, for the `profiles` and `outputs` lists.
    outputs: OutputChoices,
    /// Whether [`GTK_SETTINGS_PROGRAM`] is installed, which vaht's menu
    /// then offers.
    has_gtk_settings: bool,
}

/// The output profiles and outputs there are to choose from, and how
/// bright the laptop screen is.
#[derive(Debug, Clone, Default)]
pub(crate) struct OutputChoices {
    /// The names of the profiles that can be applied, in the order written.
    pub(crate) profiles: Vec<String>,
    /// The names of the profiles that cannot be (an output they set up is not
    /// connected), in the order written.
    pub(crate) unavailable: Vec<String>,
    /// The profile applied, if one is.
    pub(crate) profile: Option<String>,
    /// The outputs on, by connector, the primary one first.
    pub(crate) outputs: Vec<String>,
    /// How bright the laptop screen looks, in percent, if it has a
    /// backlight.
    pub(crate) brightness: Option<u8>,
}

impl<'state> MenuBuilder<'state> {
    /// How deep submenus go before vaht stops following them: a menu that
    /// is its own submenu goes no deeper.
    const MAX_DEPTH: usize = 8;

    /// The `alpha` list's items: fluxland's steps, and back to the
    /// settings'.
    const ALPHA_STEPS: [(&str, AlphaChange); 5] = [
        ("Opaque", AlphaChange::both(255)),
        ("90%", AlphaChange::both(230)),
        ("75%", AlphaChange::both(191)),
        ("50%", AlphaChange::both(128)),
        ("Use Defaults", AlphaChange::Reset),
    ];

    /// A builder of menus about `window`.
    pub(crate) fn new(
        menus: &'state Menus,
        settings: &'state Settings,
        window_manager: &'state WindowManager,
        window: Option<WindowId>,
    ) -> Self {
        Self {
            menus,
            settings,
            window_manager,
            window,
            styles: StyleChoices::default(),
            window_icons: HashMap::new(),
            named_icons: HashMap::new(),
            outputs: OutputChoices::default(),
            has_gtk_settings: false,
        }
    }

    /// Returns the builder offering GTK's settings in vaht's menu when
    /// `is_installed`.
    #[must_use]
    pub(crate) const fn with_gtk_settings(mut self, is_installed: bool) -> Self {
        self.has_gtk_settings = is_installed;
        self
    }

    /// Returns the builder listing the profiles and outputs of `choices`.
    #[must_use]
    pub(crate) fn with_outputs(mut self, choices: OutputChoices) -> Self {
        self.outputs = choices;
        self
    }

    /// Returns the builder showing `icons`, by the name `menus.toml`
    /// writes, beside the items naming them.
    pub(crate) fn with_named_icons(mut self, icons: HashMap<String, vaht_ui::Icon>) -> Self {
        self.named_icons = icons;
        self
    }

    /// Returns the builder showing `icons` beside the windows they belong
    /// to in lists of windows (Fluxbox's `clientMenu.usePixmap`).
    #[must_use]
    pub(crate) fn with_window_icons(mut self, icons: HashMap<WindowId, vaht_ui::Icon>) -> Self {
        self.window_icons = icons;
        self
    }

    /// Returns the builder showing `styles` in the `styles` and
    /// `style-options` lists.
    #[must_use]
    pub(crate) fn with_styles(mut self, styles: StyleChoices) -> Self {
        self.styles = styles;
        self
    }

    /// Returns the menu named `name`, if `menus.toml` has one.
    pub(crate) fn build(&self, name: &str) -> Option<MenuModel> {
        self.menus
            .get(name)
            .map(|definition| self.build_definition(definition, 0))
    }

    /// Returns the menu `action` opens: its own, unless `menus.toml` says
    /// another.
    pub(crate) fn build_opened_by(&self, action: MenuAction) -> Option<MenuModel> {
        self.build(self.menus.opened_by(action))
    }

    /// Returns the list `generator` makes, titled `title`.
    pub(crate) fn generated(&self, generator: MenuGenerator, title: Option<String>) -> MenuModel {
        MenuModel {
            title,
            items: self.generate(generator),
        }
    }

    /// Returns what a pipe menu shows while its command runs.
    pub(crate) fn waiting() -> MenuModel {
        MenuModel {
            title: None,
            items: vec![MenuItem::Inert {
                label: "…".to_owned(),
            }],
        }
    }

    /// Returns the icon of the item `entry`.
    ///
    /// It is the one the item names, else, if it names none, the one for the
    /// program it runs.
    fn icon_for(&self, entry: &MenuEntry) -> Option<vaht_ui::Icon> {
        let name = match entry.icon() {
            Some(name) => name.to_owned(),
            None => entry.inferred_icon()?.key(),
        };
        self.named_icons.get(&name).cloned()
    }

    /// Returns `definition`, which a pipe menu's command printed, as a
    /// model.
    pub(crate) fn build_printed(&self, definition: &MenuDefinition) -> MenuModel {
        self.build_definition(definition, 0)
    }

    /// Returns `definition` as a model, its submenus `depth` deep.
    fn build_definition(&self, definition: &MenuDefinition, depth: usize) -> MenuModel {
        let mut items = Vec::new();
        for entry in &definition.items {
            match entry {
                MenuEntry::Command { label, command, .. } => items.push(MenuItem::Choice {
                    label: label.clone(),
                    choice: MenuChoice::Run {
                        command: command.clone(),
                        window: self.window,
                    },
                    mark: None,
                    icon: self.icon_for(entry),
                }),
                MenuEntry::Submenu { label, menu, .. } => {
                    if depth >= Self::MAX_DEPTH {
                        tracing::warn!(menu, "menus nest too deep; not following");
                        continue;
                    }
                    if let Some(submenu) = self.menus.get(menu) {
                        items.push(MenuItem::Submenu {
                            label: label.clone(),
                            menu: self.build_definition(submenu, depth + 1),
                            icon: self.icon_for(entry),
                            pipe: None,
                        });
                    }
                }
                MenuEntry::Pipe { label, command, .. } => items.push(MenuItem::Submenu {
                    label: label.clone(),
                    menu: Self::waiting(),
                    icon: self.icon_for(entry),
                    pipe: Some(command.clone()),
                }),
                MenuEntry::Toggle { label, toggle } => {
                    // A toggle is about a window; without one it is left out.
                    if let Some(item) = self.toggle(*toggle, label.as_deref()) {
                        items.push(item);
                    }
                }
                MenuEntry::Generate {
                    label,
                    generator,
                    is_inline,
                    ..
                } => {
                    let generated = self.generate(*generator);
                    if *is_inline {
                        items.extend(generated);
                    } else {
                        // Titled with its item's label, as a submenu of its own
                        // definition is.
                        let label = label
                            .clone()
                            .unwrap_or_else(|| generator.label().to_owned());
                        items.push(MenuItem::Submenu {
                            menu: MenuModel {
                                title: Some(label.clone()),
                                items: generated,
                            },
                            label,
                            icon: self.icon_for(entry),
                            pipe: None,
                        });
                    }
                }
                // Reading the file replaced these with the menu's items.
                MenuEntry::Builtin { .. } => {}
                MenuEntry::Separator => items.push(MenuItem::Separator),
                MenuEntry::Inert { label } => items.push(MenuItem::Inert {
                    label: label.clone(),
                }),
            }
        }
        MenuModel {
            title: definition.title.clone(),
            items,
        }
    }

    /// Returns the item toggling `toggle` of the menu's window, if the menu is
    /// about a window.
    ///
    /// It is marked as the window is.
    fn toggle(&self, toggle: WindowToggle, label: Option<&str>) -> Option<MenuItem> {
        let window = self.window_manager.window(self.window?)?;
        let state = window.state();
        let is_on = match toggle {
            WindowToggle::Shade => state.is_shaded,
            WindowToggle::Stick => state.is_sticky,
            WindowToggle::PseudoTransparent => window.is_pseudo_transparent(),
            WindowToggle::Blur => window.is_blur_allowed(),
            WindowToggle::Maximize => window.placement().is_fully_maximized(),
            WindowToggle::Minimize => state.is_minimized,
            WindowToggle::Fullscreen => window.placement().is_fullscreen(),
        };
        Some(MenuItem::Choice {
            label: label.unwrap_or(toggle.label()).to_owned(),
            choice: MenuChoice::Run {
                command: toggle.command(),
                window: self.window,
            },
            mark: Some(is_on),
            icon: None,
        })
    }

    /// Returns a submenu titled `title` of `items`.
    pub(super) fn submenu_of(title: &str, items: Vec<MenuItem>) -> MenuItem {
        MenuItem::Submenu {
            label: title.to_owned(),
            menu: MenuModel {
                title: Some(title.to_owned()),
                items,
            },
            icon: None,
            pipe: None,
        }
    }

    /// Returns the item running `action`, labeled `label`.
    fn action_item(label: &str, action: Action) -> MenuItem {
        MenuItem::Choice {
            label: label.to_owned(),
            choice: MenuChoice::Run {
                command: Command::Run(action),
                window: None,
            },
            mark: None,
            icon: None,
        }
    }

    /// Returns a menu item running `action`, which opens a window (one of
    /// vaht's, or a program's), with that window's icon.
    fn window_item(&self, label: &str, action: Action) -> MenuItem {
        let command = Command::Run(action);
        let icon = InferredIcon::of(&command)
            .and_then(|inferred| self.named_icons.get(&inferred.key()).cloned());
        MenuItem::Choice {
            label: label.to_owned(),
            choice: MenuChoice::Run {
                command,
                window: None,
            },
            mark: None,
            icon,
        }
    }

    /// Returns a menu item running `action`, with a check mark when
    /// `is_checked`.
    fn checked_action_item(label: &str, action: Action, is_checked: bool) -> MenuItem {
        let mut item = Self::action_item(label, action);
        if let MenuItem::Choice { mark, .. } = &mut item {
            *mark = Some(is_checked);
        }
        item
    }

    /// Returns the `vaht` list, vaht's own menu.
    ///
    /// It has the windows it opens, the look, the displays, the configuration,
    /// and exit, each group under a line.
    fn vaht_items(&self) -> Vec<MenuItem> {
        let list = |generator: MenuGenerator| {
            Self::submenu_of(generator.label(), self.generate(generator))
        };
        let mut items = vec![
            self.window_item("Output Settings...", Action::OutputSettings),
            self.window_item("Global Settings...", Action::GlobalSettings),
            self.window_item("Bindings...", Action::BindingsSettings),
            self.window_item("Menus...", Action::MenuSettings),
            self.window_item("Window Rules...", Action::RuleSettings),
            self.window_item("Run...", Action::RunDialog),
            self.window_item("vaht Command...", Action::CommandDialog),
        ];
        if self.has_gtk_settings {
            items.push(self.window_item(
                "GTK Settings (nwg-look)...",
                Action::Exec(GTK_SETTINGS_PROGRAM.to_owned()),
            ));
        }
        items.extend([
            MenuItem::Separator,
            list(MenuGenerator::Styles),
            list(MenuGenerator::Interface),
            MenuItem::Separator,
        ]);
        // The profiles are listed once there are some.
        let has_profiles =
            !self.outputs.profiles.is_empty() || !self.outputs.unavailable.is_empty();
        let has_brightness = self.outputs.brightness.is_some();
        if has_profiles {
            items.push(list(MenuGenerator::Profiles));
        }
        if has_brightness {
            items.push(list(MenuGenerator::Brightness));
        }
        if has_profiles || has_brightness {
            items.push(MenuItem::Separator);
        }
        items.extend([
            Self::action_item("Reload Config", Action::Reload),
            Self::action_item("Save Config", Action::SaveSettings),
            MenuItem::Separator,
            Self::action_item("Exit", Action::Exit),
        ]);
        items
    }

    /// Returns the `profiles` list: each output profile that can be applied,
    /// the one applied checked.
    ///
    /// Under a line comes a submenu of those that cannot (an output they set
    /// up is not connected), disabled, for reference.
    fn profile_items(&self) -> Vec<MenuItem> {
        let mut items: Vec<MenuItem> = self
            .outputs
            .profiles
            .iter()
            .map(|name| MenuItem::Choice {
                label: name.clone(),
                choice: MenuChoice::Run {
                    command: Command::Run(Action::ApplyProfile(name.clone())),
                    window: None,
                },
                mark: Some(self.outputs.profile.as_ref() == Some(name)),
                icon: None,
            })
            .collect();
        if !self.outputs.unavailable.is_empty() {
            if !items.is_empty() {
                items.push(MenuItem::Separator);
            }
            let names = self
                .outputs
                .unavailable
                .iter()
                .map(|name| MenuItem::Inert {
                    label: name.clone(),
                })
                .collect();
            items.push(Self::submenu_of("Unavailable", names));
        }
        items
    }

    /// Returns the `brightness` list: 10% to 100%, the step nearest the
    /// brightness now checked; empty without a backlight.
    fn brightness_items(&self) -> Vec<MenuItem> {
        let Some(now) = self.outputs.brightness else {
            return Vec::new();
        };
        let nearest = (u16::from(now) + 5) / 10 * 10;
        (1..=10_u8)
            .map(|tenth| {
                let percent = tenth * 10;
                Self::checked_action_item(
                    &format!("{percent}%"),
                    Action::Brightness(BrightnessChange::Set(percent)),
                    u16::from(percent) == nearest,
                )
            })
            .collect()
    }

    /// Returns the `outputs` list: each output on, the primary one
    /// checked.
    fn output_items(&self) -> Vec<MenuItem> {
        self.outputs
            .outputs
            .iter()
            .enumerate()
            .map(|(index, connector)| MenuItem::Choice {
                label: connector.clone(),
                choice: MenuChoice::Run {
                    command: Command::Run(Action::SetPrimaryOutput(connector.clone())),
                    window: None,
                },
                mark: Some(index == 0),
                icon: None,
            })
            .collect()
    }

    /// Returns the placed windows, in the order they opened, a minimized
    /// one's title in parentheses; choosing one brings it forward.
    fn window_list(&self) -> Vec<MenuItem> {
        let manager = self.window_manager;
        let mut windows: Vec<_> = manager
            .windows_top_down()
            .filter(|window| window.is_placed())
            .collect();
        windows.sort_by_key(|window| window.id());
        windows
            .into_iter()
            .map(|window| {
                let title = if window.state().is_minimized {
                    format!("({})", window.shown_title())
                } else {
                    window.shown_title().into_owned()
                };
                MenuItem::Choice {
                    label: title,
                    choice: MenuChoice::Activate(window.id()),
                    mark: None,
                    icon: self.window_icons.get(&window.id()).cloned(),
                }
            })
            .collect()
    }

    /// Returns an item for each of `names`, the one that is `current`
    /// checked, choosing it running `action` on its name.
    pub(super) fn named_items(
        names: &[String],
        current: Option<&str>,
        action: impl Fn(String) -> Action,
    ) -> Vec<MenuItem> {
        let mut items: Vec<MenuItem> = names
            .iter()
            .map(|name| MenuItem::Choice {
                label: name.clone(),
                choice: MenuChoice::Run {
                    command: Command::Run(action(name.clone())),
                    window: None,
                },
                mark: Some(current == Some(name.as_str())),
                icon: None,
            })
            .collect();
        // The default (vaht's own) comes first, a line between it and the
        // others if there are others.
        if names.first().map(String::as_str) == Some(vaht_ui::Style::DEFAULT_NAME)
            && items.len() > 1
        {
            items.insert(1, MenuItem::Separator);
        }
        items
    }

    /// Returns the items of the list `generator` makes.
    fn generate(&self, generator: MenuGenerator) -> Vec<MenuItem> {
        let manager = self.window_manager;
        match generator {
            MenuGenerator::Workspaces | MenuGenerator::SendToWorkspace => manager
                .workspaces()
                .map(|(workspace, name)| {
                    let target = WorkspaceTarget::Numbered(workspace.number());
                    let (action, window, is_here) = if generator == MenuGenerator::Workspaces {
                        (
                            WindowManagerAction::Workspace(target),
                            None,
                            workspace == manager.current_workspace(),
                        )
                    } else {
                        let is_here = self
                            .window
                            .and_then(|window| manager.window(window))
                            .is_some_and(|window| window.workspace() == workspace);
                        (
                            WindowManagerAction::SendToWorkspace(target),
                            self.window,
                            is_here,
                        )
                    };
                    MenuItem::Choice {
                        label: name.to_owned(),
                        choice: MenuChoice::Run {
                            command: Command::Run(Action::WindowManager(action)),
                            window,
                        },
                        mark: Some(is_here),
                        icon: None,
                    }
                })
                .collect(),
            MenuGenerator::WindowList => self.window_list(),
            MenuGenerator::Styles => self.styles.styles(),
            MenuGenerator::StyleOptions => self.styles.options(),
            MenuGenerator::Interface => InterfaceList::new(self.settings).items(),
            MenuGenerator::Profiles => self.profile_items(),
            MenuGenerator::Outputs => self.output_items(),
            MenuGenerator::Brightness => self.brightness_items(),
            MenuGenerator::Vaht => self.vaht_items(),
            MenuGenerator::Layer => {
                let current = self.window.and_then(|window| manager.layer_of(window));
                StackLayer::ALL
                    .iter()
                    .map(|(layer, _, label)| MenuItem::Choice {
                        label: (*label).to_owned(),
                        choice: MenuChoice::Run {
                            command: Command::Run(Action::WindowManager(
                                WindowManagerAction::SetLayer(*layer),
                            )),
                            window: self.window,
                        },
                        mark: Some(current == Some(*layer)),
                        icon: None,
                    })
                    .collect()
            }
            MenuGenerator::Alpha => Self::ALPHA_STEPS
                .iter()
                .map(|(label, change)| MenuItem::Choice {
                    label: (*label).to_owned(),
                    choice: MenuChoice::Run {
                        command: Command::Run(Action::WindowManager(
                            WindowManagerAction::SetAlpha(*change),
                        )),
                        window: self.window,
                    },
                    mark: None,
                    icon: None,
                })
                .collect(),
        }
    }
}

#[cfg(test)]
mod tests {
    use crate::config::StyleAssignment;
    use smithay::utils::Point;
    use vaht_ipc::Scope;

    use super::*;

    #[test]
    fn a_tray_menu_becomes_choices_inert_text_and_submenus() {
        let item = TrayItemKey(3);
        let choice = |id, is_enabled| TrayMenuEntry::Choice {
            id,
            label: format!("entry {id}"),
            is_enabled,
            mark: (id == 1).then_some(true),
        };
        let menu = TrayMenu {
            item,
            at: Point::from((0, 0)),
            entries: vec![
                choice(1, true),
                choice(2, false),
                TrayMenuEntry::Separator,
                TrayMenuEntry::Submenu {
                    label: "More".to_owned(),
                    entries: vec![choice(4, true)],
                },
            ],
        };
        let entry = |id, mark| MenuItem::Choice {
            label: format!("entry {id}"),
            choice: MenuChoice::TrayMenuEntry { item, id },
            mark,
            icon: None,
        };
        assert_eq!(
            MenuModel::of_tray_menu(&menu).items,
            [
                entry(1, Some(true)),
                MenuItem::Inert {
                    label: "entry 2".to_owned()
                },
                MenuItem::Separator,
                MenuItem::Submenu {
                    label: "More".to_owned(),
                    menu: MenuModel {
                        title: None,
                        items: vec![entry(4, None)],
                    },
                    icon: None,
                    pipe: None,
                },
            ]
        );
    }

    /// Returns what the items of a list of `names` are: a label for a choice,
    /// none for a line.
    fn labels(names: &[&str]) -> Vec<Option<String>> {
        let names: Vec<String> = names.iter().map(|name| (*name).to_owned()).collect();
        MenuBuilder::named_items(&names, None, |name| {
            Action::SetStyle(StyleAssignment::new(Scope::default(), name))
        })
        .into_iter()
        .map(|item| match item {
            MenuItem::Choice { label, .. } => Some(label),
            MenuItem::Separator => None,
            MenuItem::Inert { .. } | MenuItem::Submenu { .. } => Some("?".to_owned()),
        })
        .collect()
    }

    #[test]
    fn the_default_comes_first_with_a_line_under_it_only_when_others_follow() {
        let named = |name: &str| Some(name.to_owned());
        assert_eq!(
            labels(&["default", "a", "b"]),
            [named("default"), None, named("a"), named("b")]
        );
        assert_eq!(
            labels(&["default"]),
            [named("default")],
            "nothing to divide it from"
        );
        assert_eq!(
            labels(&["a", "b"]),
            [named("a"), named("b")],
            "no default listed"
        );
    }
}
