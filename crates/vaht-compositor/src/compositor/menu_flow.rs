//! Opening menus (root, window, tray, pipe and style-option menus) and carrying
//! out what is chosen.

use std::collections::{BTreeMap, HashMap};

use smithay::output::Output;
use smithay::utils::{Logical, Point};
use vaht_ipc::{MenuAction, Scope, Scoped as _, WorkspaceNumber};
use vaht_ui::style::MenuMetrics;

use super::Compositor;
use crate::config::{InferredIcon, MenuEntry, MenuGenerator, MenuRequest, Menus};
use crate::event_loop_handles::EventLoopHandles;
use crate::execution::ExecutionContext;
use crate::menu::{
    MenuBuilder, MenuChoice, MenuItem, MenuModel, MenuOutput, MenuSnapshot, NarrowerStyles,
    OutputChoices, PipeRead, StyleLister, StyleLists, parse_printed,
};
use crate::not_done::NotDone;
use crate::taskbar::UserButton;
use crate::tray::TrayMenu;
use crate::typesetting::Typesetting;
use crate::window_manager::Ending;
use crate::window_manager::WindowId;

impl Compositor {
    /// Carries out what a click or key on the menus `chosen` asks, which were
    /// open as `snapshot` says.
    ///
    /// The menus that stayed open (the choice keeps them so, or the click was
    /// a middle or Shift one) are opened again from the configuration as it is
    /// after.
    pub(crate) fn finish_menu_choice(
        &mut self,
        chosen: Option<MenuChoice>,
        snapshot: Option<MenuSnapshot>,
    ) {
        let stayed_open = self.menus.is_open();
        self.start_pipe_menu();
        self.schedule_render();
        let Some(choice) = chosen else {
            return;
        };
        self.choose_from_menu(choice);
        if stayed_open && let Some(snapshot) = snapshot {
            self.reopen_menus(&snapshot);
        }
    }

    /// Opens the menus again as `snapshot` found them, built from the configuration as it is now.
    ///
    /// What a choice changed (the style, the checked item) shows, and the
    /// pointer's place in the menus stays.
    pub(crate) fn reopen_menus(&mut self, snapshot: &MenuSnapshot) {
        self.menus.close();
        if self.open_menu_at(&snapshot.request, snapshot.window, snapshot.at) {
            // The outputs as they are now, which the choice may have changed.
            let mut levels = snapshot.levels.clone();
            let mut connector_to_first = BTreeMap::new();
            for level in &mut levels {
                let corner = level.output.usable.loc.to_f64();
                level.output = self.menu_output_at(corner);
                if let Some(first) = self.menu_model(&snapshot.request, snapshot.window, corner) {
                    connector_to_first.insert(level.output.connector.clone(), first);
                }
            }
            self.menus.restore(
                &levels,
                &connector_to_first,
                Typesetting::new(&self.config.looks, &mut self.typesetter),
            );
        }
        self.schedule_render();
    }

    /// Opens the menu `request` names, its corner at the pointer, about `window`.
    ///
    /// `window` is the window menu's; the focused window when none. Asked
    /// again while it is open, as fluxland does, it closes.
    ///
    /// # Errors
    ///
    /// Returns an error if there is no such menu, or no window for it.
    pub(crate) fn open_menu(
        &mut self,
        request: &MenuRequest,
        window: Option<WindowId>,
    ) -> Result<(), NotDone> {
        if self.menus.is_opened_by(request) {
            self.menus.close();
            self.schedule_render();
            return Ok(());
        }
        // From a button of the user's own, the menu starts at the button.
        let at = self.clicked_button.as_ref().map_or_else(
            || self.pointer_location().to_i32_round(),
            UserButton::menu_corner,
        );
        let is_open = self.open_menu_at(request, window, at);
        self.schedule_render();
        is_open.then_some(()).ok_or(NotDone::NoMenu)
    }

    /// Draws the button whose click opened the open menu pressed, until no
    /// menu is open.
    ///
    /// Menus close in many places, so this follows them all in one.
    pub(crate) fn follow_menu_button(&mut self) {
        if !self.menus.is_open() {
            self.menu_button = None;
        }
        let button = self.menu_button.as_ref();
        let mut changed = false;
        for taskbar in self.taskbars.iter_mut() {
            changed |= taskbar.hold_button(button);
        }
        if changed {
            self.schedule_render();
        }
    }

    /// Opens the menu `request` names with its corner at `at`; returns
    /// whether there was such a menu to open.
    pub(crate) fn open_menu_at(
        &mut self,
        request: &MenuRequest,
        window: Option<WindowId>,
        at: Point<i32, Logical>,
    ) -> bool {
        let window = window.or_else(|| self.window_manager.focused());
        let Some(model) = self.menu_model(request, window, at.to_f64()) else {
            tracing::warn!(?request, "no such menu, or no window for it");
            return false;
        };
        // Off the taskbar, as fluxland keeps menus in the usable area of
        // the output the pointer is on.
        let mut output = self.menu_output_at(at.to_f64());
        if let Some(button) = &self.clicked_button {
            output.usable = button.room_for_menu(output.usable);
        }
        self.menus.open(
            model,
            at,
            output,
            Typesetting::new(&self.config.looks, &mut self.typesetter),
        );
        self.menus.mark_opened_by(request.clone(), window);
        self.menu_button.clone_from(&self.clicked_button);
        true
    }

    /// Returns the menu `request` names about `window`, as built for the
    /// output at `at`, if there is such a menu.
    fn menu_model(
        &mut self,
        request: &MenuRequest,
        window: Option<WindowId>,
        at: Point<f64, Logical>,
    ) -> Option<MenuModel> {
        self.with_menu_builder((window, at), (&[], &[]), |builder| match request {
            MenuRequest::Root => builder.build_opened_by(MenuAction::Root),
            MenuRequest::Window => window.and_then(|_| builder.build_opened_by(MenuAction::Window)),
            MenuRequest::Workspace => builder.build_opened_by(MenuAction::Workspace),
            MenuRequest::WindowList => Some(builder.generated(MenuGenerator::WindowList, None)),
            MenuRequest::Custom(name) => builder.build(name),
        })
    }

    /// Returns the output at `point` as menus know it, the primary one if
    /// none is there.
    fn menu_output_at(&self, point: Point<f64, Logical>) -> MenuOutput {
        let output = self
            .outputs
            .at(point)
            .unwrap_or_else(|| self.outputs.primary());
        MenuOutput {
            connector: output.name(),
            usable: self.output_areas().at(point.to_i32_round()).usable,
        }
    }

    /// Moves the menu held by its title to where the pointer is, at `point`.
    ///
    /// Carried to another output, it is made anew for it: its look, and what
    /// it lists about it.
    pub(crate) fn drag_menu_to(&mut self, point: Point<f64, Logical>) {
        let output = self.menu_output_at(point);
        let usable = output.usable;
        let is_carried = self
            .menus
            .held_output()
            .is_some_and(|held| held.connector != output.connector);
        if is_carried {
            let first = self
                .menus
                .snapshot()
                .and_then(|snapshot| self.menu_model(&snapshot.request, snapshot.window, point));
            self.menus.carry(
                output,
                first,
                Typesetting::new(&self.config.looks, &mut self.typesetter),
            );
        }
        if self.menus.drag_to(point, usable) || is_carried {
            self.schedule_render();
        }
    }

    /// Returns what the style lists of a menu at `at` show.
    ///
    /// The `styles` list is every output's, with the lists of the output there
    /// and of the workspace shown within it; the options alone are of the look
    /// in effect there.
    fn style_lists_at(&self, at: Point<f64, Logical>) -> StyleLists {
        let connector = self
            .outputs
            .at(at)
            .unwrap_or_else(|| self.outputs.primary())
            .name();
        let workspace = WorkspaceNumber::new(self.window_manager.current_workspace().number());
        let look = self.config.settings.look_with_variants();
        let is_output_offered =
            look.look.outputs.contains_key(&connector) || self.outputs.others().next().is_some();
        let is_workspace_offered = look.look.workspaces_with_own().contains(&workspace)
            || self.window_manager.workspaces().count() > 1;
        let mut lister = StyleLister::new(self.config_state.source.directory(), &self.config);
        let mut list = |scope: Scope| lister.choices(&look, scope);
        let on_output = Scope::output(&connector);
        let on_workspace = Scope {
            output: None,
            workspace: Some(workspace),
        };
        let on_both = Scope {
            workspace: Some(workspace),
            ..on_output.clone()
        };
        let in_effect = list(look.look.shown_on(&connector, Some(workspace)).scope);
        let mut styles = list(Scope::default());
        let workspace_label = format!("Only this workspace ({workspace})");
        if is_output_offered {
            let mut output_styles = list(on_output);
            if is_workspace_offered {
                output_styles.narrower.push(NarrowerStyles {
                    label: workspace_label.clone(),
                    choices: list(on_both),
                });
            }
            styles.narrower.push(NarrowerStyles {
                label: format!("Only this output ({connector})"),
                choices: output_styles,
            });
        }
        if is_workspace_offered {
            styles.narrower.push(NarrowerStyles {
                label: workspace_label,
                choices: list(on_workspace),
            });
        }
        StyleLists { styles, in_effect }
    }

    /// Runs `build` with a builder of menus about `window`, shown at `at`.
    ///
    /// The menus are as the configuration and vaht's state make them, with the
    /// icons `menus.toml` and `extra_icons` name found.
    pub(crate) fn with_menu_builder<T>(
        &mut self,
        (window, at): (Option<WindowId>, Point<f64, Logical>),
        extra_icons: (&[&str], &[InferredIcon]),
        build: impl FnOnce(&MenuBuilder<'_>) -> T,
    ) -> T {
        let icons = self.window_icons_for_menus(at);
        let named_icons = self.named_icons_for_menus(extra_icons, at);
        let styles = self.style_lists_at(at);
        let builder = MenuBuilder::new(
            &self.config.menus,
            &self.config.settings,
            &self.window_manager,
            window,
        )
        .with_named_icons(named_icons)
        .with_styles(styles)
        .with_window_icons(icons)
        .with_outputs({
            let (profiles, unavailable) = self.outputs.profile_availability(&self.config.outputs);
            OutputChoices {
                profiles,
                unavailable,
                profile: self.outputs.profile().map(str::to_owned),
                outputs: self.outputs.iter().map(Output::name).collect(),
                brightness: self.brightness.percent(),
            }
        });
        build(&builder)
    }

    /// Runs the command of the pipe menu just opened, if one did, reading
    /// its output as it comes.
    pub(crate) fn start_pipe_menu(&mut self) {
        let Some((number, command)) = self.menus.take_pipe_command() else {
            return;
        };
        tracing::debug!(command, "pipe menu opened");
        let started = self
            .launcher
            .run_reading(&command)
            .map_err(|error| error.to_string())
            .and_then(|reader| {
                PipeRead::start(
                    number,
                    reader,
                    EventLoopHandles::new(&self.loop_handle, &self.ledger),
                )
                .map_err(|error| error.to_string())
            });
        match started {
            Ok(read) => self.menus.read_pipe(read),
            Err(error) => {
                tracing::warn!(error, command, "a pipe menu's command could not start");
                self.fill_pipe_menu(number, Err(error));
            }
        }
    }

    /// Fills pipe menu `number` with what its command printed, now that it
    /// ended.
    pub(crate) fn finish_pipe_menu(&mut self, number: u64) {
        if let Some(output) = self.menus.take_pipe_output(number) {
            self.fill_pipe_menu(number, output);
        }
    }

    /// Fills pipe menu `number` with the menu `output` holds, or says why
    /// there is none.
    pub(crate) fn fill_pipe_menu(&mut self, number: u64, output: Result<Vec<u8>, String>) {
        let printed = output.and_then(|output| parse_printed(&output));
        let model = match printed {
            Ok(definition) => {
                let icons: Vec<String> = definition
                    .items
                    .iter()
                    .filter_map(MenuEntry::icon)
                    .map(str::to_owned)
                    .collect();
                let icons: Vec<&str> = icons.iter().map(String::as_str).collect();
                let inferred: Vec<InferredIcon> = definition
                    .items
                    .iter()
                    .filter_map(MenuEntry::inferred_icon)
                    .collect();
                let window = self.menus.opened_for();
                let corner = self
                    .menus
                    .last_output()
                    .map_or_else(Point::default, |output| output.usable.loc);
                let subject = (window, corner.to_f64());
                self.with_menu_builder(subject, (&icons, &inferred), |builder| {
                    builder.build_printed(&definition)
                })
            }
            Err(error) => {
                tracing::warn!(error, "a pipe menu's command printed no menu");
                MenuModel {
                    title: None,
                    items: vec![MenuItem::Inert {
                        label: "(no menu)".to_owned(),
                    }],
                }
            }
        };
        if self.menus.fill_pipe(
            number,
            model,
            Typesetting::new(&self.config.looks, &mut self.typesetter),
        ) {
            tracing::debug!(number, "pipe menu filled");
            self.schedule_render();
        }
    }

    /// Returns the sizes of menus on the output at `point`.
    fn menu_metrics_at(&self, point: Point<f64, Logical>) -> MenuMetrics {
        self.config.looks.style(self.look_at(point)).metrics().menu
    }

    /// Returns each placed window's icon at the size a menu item shows it.
    ///
    /// It is none if the settings want no icons in menus.
    pub(crate) fn window_icons_for_menus(
        &mut self,
        at: Point<f64, Logical>,
    ) -> HashMap<WindowId, vaht_ui::Icon> {
        let menus = self.menus_at(at);
        if !menus.icons || !menus.window_icons {
            return HashMap::new();
        }
        let size = vaht_ui::WidgetIcon::side(self.menu_metrics_at(at).item_height);
        self.window_manager
            .windows_top_down()
            .filter_map(|window| Some((window.id(), window.icon_in(&mut self.icons, size)?)))
            .collect()
    }

    /// Returns the icons `menus.toml` names, by the name written, those found,
    /// sized for menu items.
    ///
    /// If the settings want them, it also returns the icons of the programs
    /// its items run, by [`InferredIcon::key`].
    pub(crate) fn named_icons_for_menus(
        &mut self,
        (extra, extra_inferred): (&[&str], &[InferredIcon]),
        at: Point<f64, Logical>,
    ) -> HashMap<String, vaht_ui::Icon> {
        let menus = self.menus_at(at);
        if !menus.icons {
            return HashMap::new();
        }
        let size = vaht_ui::WidgetIcon::side(self.menu_metrics_at(at).item_height);
        let directory = self.config_state.source.directory();
        let mut found: HashMap<String, vaht_ui::Icon> = self
            .config
            .menus
            .icons()
            .into_iter()
            .chain(extra.iter().copied())
            .filter_map(|icon| {
                let lookup = Menus::icon_lookup(icon, directory)?;
                Some((icon.to_owned(), self.icons.named(&lookup, size)?))
            })
            .collect();
        if menus.infer_icons {
            let inferred = self.config.menus.inferred_icons();
            let own = InferredIcon::of_vaht_menu();
            for inferred in inferred.iter().chain(extra_inferred).chain(&own) {
                let icon = inferred.names().iter().find_map(|name| {
                    self.icons
                        .app_icon(name, size)
                        .or_else(|| self.icons.named(name, size))
                });
                if let Some(icon) = icon {
                    found.insert(inferred.key(), icon);
                }
            }
        }
        found
    }

    /// Opens the submenu of the item highlighted in the last menu: the
    /// pointer has rested on it.
    pub(crate) fn open_highlighted_submenu(&mut self) {
        self.menus
            .open_highlighted_submenu(Typesetting::new(&self.config.looks, &mut self.typesetter));
        self.start_pipe_menu();
        self.schedule_render();
    }

    /// Shows `menu`, a tray item's, where the click that opened it was,
    /// kept clear of the taskbar.
    pub(crate) fn show_tray_menu(&mut self, menu: &TrayMenu) {
        if menu.entries.is_empty() {
            tracing::debug!("a tray item's menu is empty");
            return;
        }
        let model = MenuModel::of_tray_menu(menu);
        let output = self.menu_output_at(menu.at.to_f64());
        self.menus.open(
            model,
            menu.at,
            output,
            Typesetting::new(&self.config.looks, &mut self.typesetter),
        );
        self.schedule_render();
    }

    /// Does what the menu item chosen does.
    pub(crate) fn choose_from_menu(&mut self, choice: MenuChoice) {
        tracing::debug!(?choice, "menu item chosen");
        match choice {
            MenuChoice::Run { command, window } => {
                self.execute(&command, &mut ExecutionContext::for_window(window));
            }
            MenuChoice::Activate(window) => self.window_manager.activate(window),
            MenuChoice::Kill(window) => self.end_window(window, Ending::Kill),
            MenuChoice::Dismiss => {}
            MenuChoice::TrayMenuEntry { item, id } => {
                self.taskbars.choose_tray_menu_entry(item, id);
            }
            MenuChoice::AnswerPick(index) => self.answer_pick(Some(index)),
            MenuChoice::AnswerInputEmulation {
                client,
                is_allowed,
                from_now_on,
            } => {
                if let Some(emulation) = &mut self.input_emulation {
                    let emulated = emulation.answer(client, is_allowed);
                    self.carry_out_emulated(emulated);
                }
                if let Some(program) = from_now_on {
                    self.remember_emulation_answer(&program, is_allowed);
                }
            }
        }
        self.schedule_render();
    }

    /// Opens `model` as a menu with its corner at the pointer, for a question
    /// to the user.
    ///
    /// It is kept on the usable part of the output there.
    pub(crate) fn open_menu_at_pointer(&mut self, model: MenuModel) {
        let at = self.pointer_location().to_i32_round();
        let output = self.menu_output_at(at.to_f64());
        self.menus.open(
            model,
            at,
            output,
            Typesetting::new(&self.config.looks, &mut self.typesetter),
        );
        self.schedule_render();
    }
}
