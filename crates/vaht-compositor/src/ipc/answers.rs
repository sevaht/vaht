//! What the compositor answers each IPC request with.

use vaht_ipc::{
    ConfigEdit, ConfigFile, ConfigFileStatus, ConfigState, Event, EventKind, ModeDescription,
    OutputDescription, OutputTransform, Reply, Request, Scoped, StyleOptionChoice,
    WindowDescription, WorkspaceDescription, WorkspaceNumber,
};

use std::collections::BTreeMap;
use std::time::Duration;

use smithay::output::Mode;

use super::{Answer, IpcClient, IpcResponder, IpcServer};
use vaht_ui::Style;

use crate::Compositor;
use crate::WindowId;
use crate::backend::Backend;
use crate::config::options::OptionLibrary;
use crate::config::{
    Action, Command, Config, KnownNames, Looks, MenuChanges, MenuGenerator, SettingChange,
    Settings, SmithayTransform, StyleFile, WindowToggle, complete, schema,
};
use crate::execution::ExecutionContext;
use crate::log_filter::FilterChange;
use crate::outputs::Outputs;
use crate::xwayland::XwaylandServer;

impl IpcResponder for Compositor {
    fn answer(&mut self, request: Request, client: IpcClient) -> Answer {
        if let Request::Pick { title, items } = request {
            return self.start_pick(client.number, title, items);
        }
        if request == (Request::RecordChord {}) {
            // It takes a key from whoever has the keyboard.
            return match self.refuse_commands_from(client.peer) {
                Some(refused) => Answer::Now(refused),
                None => self.start_chord_recording(client.number),
            };
        }
        if request == (Request::PickWindow {}) {
            // It takes a click from whoever is under the pointer.
            return match self.refuse_commands_from(client.peer) {
                Some(refused) => Answer::Now(refused),
                None => self.start_window_picking(client.number),
            };
        }
        Answer::Now(self.answer_now(request, client.peer))
    }
}

impl Compositor {
    /// Returns the refusal of a command from the process `peer`, if it is to be
    /// refused.
    ///
    /// It is when `[ipc] allow_commands` is off and `peer` is not one of vaht's
    /// own dialogs (the Global settings window among them).
    fn refuse_commands_from(&self, peer: Option<nix::unistd::Pid>) -> Option<Reply> {
        let is_own_dialog = peer.is_some_and(|pid| self.launcher.is_dialog(pid));
        (!self.config.settings.ipc.allow_commands && !is_own_dialog).then(|| Reply::Error {
            message: "commands from other programs are turned off ([ipc] allow_commands)"
                .to_owned(),
        })
    }

    /// Makes `change` for the process `peer`, if it may run commands, and
    /// returns what to answer.
    fn change_outputs_for(
        &mut self,
        peer: Option<nix::unistd::Pid>,
        change: impl FnOnce(&mut Self) -> Result<(), String>,
    ) -> Reply {
        if let Some(refused) = self.refuse_commands_from(peer) {
            return refused;
        }
        match change(self) {
            Ok(()) => Reply::Done {},
            Err(message) => Reply::Error { message },
        }
    }

    /// Runs `command` on the window `window`, or the focused one, for the
    /// process `peer`.
    fn run_for(
        &mut self,
        peer: Option<nix::unistd::Pid>,
        command: &str,
        window: Option<u64>,
    ) -> Reply {
        if let Some(refused) = self.refuse_commands_from(peer) {
            return refused;
        }
        let action = match Action::parse(command) {
            Ok(action) => action,
            Err(message) => return Reply::Error { message },
        };
        let window = match window.map(WindowId::new) {
            Some(id) if self.window_manager.window(id).is_none() => {
                return Reply::Error {
                    message: format!("there is no window {}", id.get()),
                };
            }
            Some(id) => Some(id),
            None => self.window_manager.focused(),
        };
        tracing::debug!(command, "running a command for an IPC client");
        self.execute(
            &Command::Run(action),
            &mut ExecutionContext::for_window(window),
        );
        Reply::Done {}
    }

    /// Makes `change` to the outputs for the process `peer`, to be gone back
    /// from after `revert_after_seconds` unless kept.
    fn try_outputs_for(
        &mut self,
        peer: Option<nix::unistd::Pid>,
        revert_after_seconds: Option<u32>,
        change: impl FnOnce(&mut Self) -> Result<(), String>,
    ) -> Reply {
        self.change_outputs_for(peer, |compositor| {
            compositor.try_outputs(revert_after_seconds, change)
        })
    }

    /// Makes `change` to the configuration for the process `peer`, if it may
    /// run commands, and returns the reply.
    fn change_config_for(
        &mut self,
        peer: Option<nix::unistd::Pid>,
        change: impl FnOnce(&mut Self) -> Result<(), String>,
    ) -> Reply {
        if let Some(refused) = self.refuse_commands_from(peer) {
            return refused;
        }
        change(self).map_or_else(|message| Reply::Error { message }, |()| Reply::Done {})
    }

    /// Makes `edits` to `file` in place, all or none.
    fn edit_config(&mut self, file: ConfigFile, edits: &[ConfigEdit]) -> Result<(), String> {
        match file {
            ConfigFile::Settings => {
                let changes = edits
                    .iter()
                    .map(SettingChange::of_edit)
                    .collect::<Result<Vec<_>, _>>()?;
                self.change_settings(changes)
            }
            ConfigFile::Bindings => Err("bindings.toml is edited with bindings-edit".to_owned()),
            ConfigFile::Rules => Err("rules.toml is edited with rules-edit".to_owned()),
            ConfigFile::Menus => Err("menus.toml is edited with menus-edit".to_owned()),
            ConfigFile::Outputs => Err(format!(
                "{} cannot be edited through IPC yet",
                file.file_name()
            )),
        }
    }

    /// Puts `file` back to what it says.
    fn revert_config(&mut self, file: ConfigFile) -> Result<(), String> {
        match file {
            ConfigFile::Settings => {
                self.revert_settings();
                Ok(())
            }
            ConfigFile::Bindings => {
                self.revert_bindings();
                Ok(())
            }
            ConfigFile::Rules => {
                self.revert_rules();
                Ok(())
            }
            ConfigFile::Menus => {
                self.revert_menus();
                Ok(())
            }
            ConfigFile::Outputs => Err(format!(
                "{} cannot be edited through IPC yet",
                file.file_name()
            )),
        }
    }

    /// Returns each file that can be read, with whether it has changes not
    /// written.
    fn config_file_infos(&self) -> Vec<ConfigFileStatus> {
        let changes = &self.config_state.changes;
        [
            (ConfigFile::Settings, changes.settings.has_unsaved()),
            (ConfigFile::Bindings, !changes.bindings.is_empty()),
            (ConfigFile::Rules, !changes.rules.is_empty()),
            (ConfigFile::Menus, !changes.menus.is_empty()),
        ]
        .into_iter()
        .map(|(file, is_changed)| ConfigFileStatus {
            file,
            state: if is_changed {
                ConfigState::Changed
            } else {
                ConfigState::Clean
            },
        })
        .collect()
    }

    /// Returns what could not be used of the configuration files, a sentence
    /// each.
    fn config_problem_texts(&self) -> Vec<String> {
        self.config_state
            .banner
            .problems()
            .iter()
            .map(ToString::to_string)
            .collect()
    }

    /// Answers a request to stall the next frame, if the debug hooks allow.
    fn stall_render(&mut self, milliseconds: u32) -> Reply {
        let stall = Duration::from_millis(u64::from(milliseconds));
        match self.debug_hooks.ask_for_stall(stall) {
            Ok(()) => {
                if self.backend.draws_on_its_own()
                    && let Some(stall) = self.debug_hooks.take_stall()
                {
                    self.backend.stall_render(stall);
                }
                self.schedule_render();
                Reply::Done {}
            }
            Err(message) => Reply::Error { message },
        }
    }

    /// Returns what `file` says now.
    fn read_config(&self, file: ConfigFile) -> Reply {
        match file {
            ConfigFile::Settings => Reply::ConfigRead {
                value: schema::settings_value(&self.config.settings),
                defaults: schema::settings_value(&Settings::default()),
                changed: self.config_state.changes.settings.keys(),
            },
            ConfigFile::Outputs | ConfigFile::Bindings | ConfigFile::Rules | ConfigFile::Menus => {
                Self::undescribed(file)
            }
        }
    }

    /// Returns what `bindings.toml` says now.
    fn read_bindings(&self) -> Reply {
        let directory = self.config_state.source.directory();
        let changes = &self.config_state.changes.bindings;
        let [bindings_file, ..] = Config::FILES;
        match changes
            .tables(directory)
            .and_then(|tables| Ok((tables, changes.popups(directory)?)))
        {
            Ok((tables, popups)) => Reply::Bindings {
                tables,
                popups,
                has_file: bindings_file.path(directory).exists(),
                state: if changes.is_empty() {
                    ConfigState::Clean
                } else {
                    ConfigState::Changed
                },
            },
            Err(message) => Reply::Error { message },
        }
    }

    /// Returns what `rules.toml` says now.
    fn read_rules(&self) -> Reply {
        let directory = self.config_state.source.directory();
        let changes = &self.config_state.changes.rules;
        let [_, _, rules_file, ..] = Config::FILES;
        let rules = changes.values(directory).and_then(|rules| {
            rules
                .iter()
                .map(|rule| serde_json::to_value(rule).map_err(|error| error.to_string()))
                .collect::<Result<Vec<_>, _>>()
        });
        match rules {
            Ok(rules) => Reply::Rules {
                rules,
                has_file: rules_file.path(directory).exists(),
                state: if changes.is_empty() {
                    ConfigState::Clean
                } else {
                    ConfigState::Changed
                },
            },
            Err(message) => Reply::Error { message },
        }
    }

    /// Returns what `menus.toml` says now.
    fn read_menus(&self) -> Reply {
        let directory = self.config_state.source.directory();
        let changes = &self.config_state.changes.menus;
        let [_, _, _, menus_file, _] = Config::FILES;
        let listings = changes.listings(directory).and_then(|menus| {
            Ok((
                menus,
                MenuChanges::built_in_listings()?,
                changes.read(directory)?.openings(),
            ))
        });
        match listings {
            Ok((menus, built_in, opens)) => Reply::Menus {
                menus,
                built_in,
                opens,
                generators: MenuGenerator::choices(),
                toggles: WindowToggle::choices(),
                has_file: menus_file.path(directory).exists(),
                state: if changes.is_empty() {
                    ConfigState::Clean
                } else {
                    ConfigState::Changed
                },
            },
            Err(message) => Reply::Error { message },
        }
    }

    /// Returns the error for a file that cannot be described yet.
    fn undescribed(file: ConfigFile) -> Reply {
        Reply::Error {
            message: format!("{} cannot be read through IPC yet", file.file_name()),
        }
    }

    /// Returns the files and the styles there are.
    fn config_files(&self) -> Reply {
        let directory = self.config_state.source.directory();
        Reply::ConfigFiles {
            files: self.config_file_infos(),
            directory: directory.display().to_string(),
            styles: StyleFile::available(directory),
            style_options: self.style_option_choices(self.config.style()),
            problems: self.config_problem_texts(),
        }
    }

    /// Returns the options the style `name` declares with `choices` made, or
    /// why it cannot be read.
    fn style_options_of(&self, name: &str, choices: &BTreeMap<String, String>) -> Reply {
        match StyleFile::load(self.config_state.source.directory(), name, choices) {
            Ok(style) => Reply::StyleOptions {
                style_options: self.style_option_choices(&style),
            },
            Err(error) => Reply::Error {
                message: format!("the style {name} cannot be read: {error}"),
            },
        }
    }

    /// Returns the style `name`, or else the one `output` shows, with
    /// `choices` made over those in use.
    ///
    /// Every output's is used without an `output`.
    ///
    /// Or why it cannot be had.
    fn style_resolved(
        &self,
        name: Option<String>,
        choices: BTreeMap<String, String>,
        output: Option<&str>,
    ) -> Reply {
        let error = |message| Reply::Error { message };
        if name.is_some() && output.is_some() {
            return error("name a style or an output, not both".to_owned());
        }
        if let Some(connector) = output
            && !output_infos(&self.outputs, &self.backend)
                .iter()
                .any(|known| known.connector == connector)
        {
            return error(format!("there is no output {connector}"));
        }
        let look = self.config.settings.whole_look();
        let (name, chosen) = if let Some(name) = name {
            (name, choices)
        } else {
            let in_use = match output {
                Some(connector) => {
                    let workspace =
                        WorkspaceNumber::new(self.window_manager.current_workspace().number());
                    look.shown_on(connector, Some(workspace)).choice
                }
                None => look.common(),
            };
            let mut chosen = in_use.style_options.clone();
            chosen.extend(choices);
            (Looks::style_name(&in_use).to_owned(), chosen)
        };
        match StyleFile::load(self.config_state.source.directory(), &name, &chosen) {
            Ok(style) => match style.option_problems() {
                [] => Reply::Style {
                    colors: style.dialog_palette(),
                    elements: style.element_values(),
                    style: name,
                },
                problems => error(problems.join("; ")),
            },
            Err(problem) => error(format!("the style {name} cannot be read: {problem}")),
        }
    }

    /// Returns the options `style` declares, as clients are told of them.
    fn style_option_choices(&self, style: &Style) -> Vec<StyleOptionChoice> {
        OptionLibrary::new(self.config_state.source.directory())
            .listed(style)
            .into_iter()
            .map(|option| StyleOptionChoice {
                name: option.name,
                label: option.label,
                checkbox: option.checkbox,
                group: option.group,
                default: option.default,
                chosen: option.chosen,
                choices: option.choices,
                groups: option.groups,
            })
            .collect()
    }

    /// Returns what vaht knows about itself and the machine.
    fn diagnostics(&self) -> Reply {
        Reply::Diagnostics {
            version: env!("CARGO_PKG_VERSION").to_owned(),
            backend: self.backend.name().to_owned(),
            is_lid_closed: self.outputs.is_lid_closed(),
            backlight: self.brightness.backlight_name().map(str::to_owned),
            xwayland_display: self
                .xwayland
                .as_ref()
                .and_then(XwaylandServer::display_number)
                .map(|number| format!(":{number}")),
            background_work: u32::try_from(self.background_work()).unwrap_or(u32::MAX),
        }
    }

    /// Carries out `request`, from the process `peer` (none if unknown),
    /// and returns the reply.
    fn answer_now(&mut self, request: Request, peer: Option<nix::unistd::Pid>) -> Reply {
        match request {
            Request::Version {} => Reply::Version {
                version: env!("CARGO_PKG_VERSION").to_owned(),
            },
            Request::Diagnostics {} => self.diagnostics(),
            Request::Brightness {} => self.list_reply(EventKind::Brightness, peer),
            Request::BackgroundWork {} => self.list_reply(EventKind::BackgroundWork, peer),
            Request::DialogAppearance {} => self.list_reply(EventKind::DialogAppearance, peer),
            Request::WallpaperPreviews {} => self.wallpaper_previews(),
            Request::Profiles {} => Reply::Profiles {
                profiles: self.profile_descriptions(),
                current_look: self.config.settings.whole_look(),
                current_wallpaper: Box::new(self.config.settings.wallpaper.clone()),
                general_wallpaper: Box::new(self.general_wallpaper()),
                general_look: Box::new(self.general_look()),
                current_interface: Box::new(self.current_interface()),
                general_interface: Box::new(self.general_interface()),
            },
            Request::ApplyProfile {
                name,
                revert_after_seconds,
            } => self.try_outputs_for(peer, revert_after_seconds, |compositor| {
                compositor.apply_profile(&name)
            }),
            Request::ArrangeOutputs {
                outputs,
                revert_after_seconds,
            } => self.try_outputs_for(peer, revert_after_seconds, |compositor| {
                compositor.arrange_outputs(&outputs)
            }),
            Request::KeepOutputs {} => self.change_outputs_for(peer, |compositor| {
                compositor.keep_outputs();
                Ok(())
            }),
            Request::RevertOutputs {} => self.change_outputs_for(peer, |compositor| {
                compositor.revert_outputs();
                Ok(())
            }),
            Request::EditProfiles { edit } => {
                self.change_outputs_for(peer, |compositor| compositor.edit_profiles(edit))
            }
            Request::Run { command, window } => self.run_for(peer, &command, window),
            Request::Complete { line } => Reply::Completions {
                names: complete(&line, &self.known_names()),
            },
            Request::Windows {} => self.list_reply(EventKind::Windows, peer),
            Request::Workspaces {} => self.list_reply(EventKind::Workspaces, peer),
            Request::Outputs {} => self.list_reply(EventKind::Outputs, peer),
            Request::LogFilter { directives, reset } => {
                FilterChange::asked(directives.as_deref(), reset).map_or_else(
                    |message| Reply::Error { message },
                    |change| self.change_log_filter(change),
                )
            }
            Request::StallRender { milliseconds } => self.stall_render(milliseconds),
            Request::ConfigFiles {} => self.config_files(),
            Request::StyleOptions {
                style,
                style_options,
            } => self.style_options_of(&style, &style_options),
            Request::Style {
                style,
                style_options,
                output,
            } => self.style_resolved(style, style_options, output.as_deref()),
            Request::ConfigSchema { file } => match schema::schema_of(file) {
                Some(schema) => Reply::ConfigSchema { schema },
                None => Self::undescribed(file),
            },
            Request::ConfigRead { file } => self.read_config(file),
            Request::BindingsRead {} => self.read_bindings(),
            Request::RulesRead {} => self.read_rules(),
            Request::MenusRead {} => self.read_menus(),
            Request::MenusEdit { edits } => {
                self.change_config_for(peer, |compositor| compositor.change_menus(&edits))
            }
            Request::TakeRuleSubject {} => Reply::RuleSubject {
                app_id: self.rule_subject.take(),
            },
            Request::RulesEdit { edits } => {
                self.change_config_for(peer, |compositor| compositor.change_rules(&edits))
            }
            Request::ConfigEdit { file, edits } => {
                self.change_config_for(peer, |compositor| compositor.edit_config(file, &edits))
            }
            Request::BindingsEdit { edits } => {
                self.change_config_for(peer, |compositor| compositor.change_bindings(edits))
            }
            Request::ConfigSave {} => self.change_config_for(peer, Self::save_changes),
            Request::ConfigRevert { file } => {
                self.change_config_for(peer, |compositor| compositor.revert_config(file))
            }
            // A connection subscribes itself; a pick and a chord come later.
            Request::Subscribe { .. }
            | Request::Pick { .. }
            | Request::RecordChord {}
            | Request::PickWindow {} => Reply::Error {
                message: "answered by the connection, or later".to_owned(),
            },
        }
    }
}

impl Compositor {
    /// Returns the list `kind` as it is now, for clients subscribed to it.
    ///
    /// `peer` is the process that is to have it, which the colors of a
    /// window depend on.
    pub(crate) fn ipc_event(&self, kind: EventKind, peer: Option<nix::unistd::Pid>) -> Event {
        match kind {
            EventKind::DialogAppearance => Event::DialogAppearance {
                appearance: self.dialog_appearance(peer),
            },
            EventKind::Windows => Event::Windows {
                windows: self.window_infos(),
            },
            EventKind::Workspaces => Event::Workspaces {
                workspaces: self.workspace_infos(),
            },
            EventKind::Outputs => Event::Outputs {
                outputs: output_infos(&self.outputs, &self.backend),
                profile: self.outputs.profile().map(str::to_owned),
            },
            EventKind::BackgroundWork => Event::BackgroundWork {
                pending: self.background_work(),
            },
            EventKind::Brightness => Event::Brightness {
                percent: self.brightness.percent(),
            },
            EventKind::Config => Event::Config {
                generation: self.config_state.generation,
                files: self.config_file_infos(),
                problems: self.config_problem_texts(),
            },
        }
    }

    /// Returns the reply asking for the list `kind` gets now; `peer` as
    /// [`Compositor::ipc_event`] takes it.
    fn list_reply(&self, kind: EventKind, peer: Option<nix::unistd::Pid>) -> Reply {
        self.ipc_event(kind, peer).into_reply()
    }

    /// Sends each list some client subscribed to, to those whose copy is
    /// out of date.
    pub(crate) fn publish_ipc_events(&mut self) {
        let Some(kinds) = self.ipc.as_ref().map(IpcServer::subscribed) else {
            return;
        };
        for kind in kinds {
            if kind == EventKind::DialogAppearance {
                self.publish_dialog_appearances();
                continue;
            }
            let event = self.ipc_event(kind, None);
            if let Some(server) = &mut self.ipc {
                server.publish(&event);
            }
        }
    }

    /// Describes each window for IPC, topmost first.
    fn window_infos(&self) -> Vec<WindowDescription> {
        let focused = self.window_manager.focused();
        self.window_manager
            .windows_top_down()
            .map(|window| {
                let state = window.state();
                WindowDescription {
                    id: window.id().get(),
                    title: window.title().to_owned(),
                    app_id: window.app_id().to_owned(),
                    tag: Some(window.tag().to_owned()).filter(|tag| !tag.is_empty()),
                    description: Some(window.tag_description().to_owned())
                        .filter(|description| !description.is_empty()),
                    workspace: (!state.is_sticky).then(|| window.workspace().number().get()),
                    is_focused: focused == Some(window.id()),
                    is_minimized: state.is_minimized,
                    is_shaded: state.is_shaded,
                    is_unresponsive: window.is_unresponsive(),
                    wants_attention: state.attention.is_some(),
                    parent: window.parent().map(WindowId::get),
                }
            })
            .collect()
    }

    /// Makes `change` to the log filter, and returns the filter now in
    /// effect.
    fn change_log_filter(&self, change: FilterChange<'_>) -> Reply {
        let Some(filter) = &self.log_filter else {
            return Reply::Error {
                message: "this vaht has no log filter to change".to_owned(),
            };
        };
        match filter.change(change) {
            Ok(now) => {
                if change != FilterChange::Keep {
                    tracing::info!(directives = now, "log filter changed");
                }
                Reply::LogFilter { directives: now }
            }
            Err(message) => Reply::Error { message },
        }
    }

    /// Returns the names vaht knows now, which a command's arguments are
    /// completed from.
    fn known_names(&self) -> KnownNames {
        let config = &self.config;
        KnownNames {
            styles: StyleFile::available(self.config_state.source.directory()),
            profiles: config
                .outputs
                .profiles()
                .iter()
                .map(|profile| profile.name().to_owned())
                .collect(),
            connectors: output_infos(&self.outputs, &self.backend)
                .into_iter()
                .map(|output| output.connector)
                .collect(),
            menus: config.menus.names().map(str::to_owned).collect(),
            key_modes: config
                .bindings
                .key_mode_names()
                .map(str::to_owned)
                .collect(),
            settings: setting_keys(&schema::settings_value(&Settings::default())),
            workspace_count: self.window_manager.workspaces().count(),
        }
    }

    /// Describes each workspace for IPC, in order.
    fn workspace_infos(&self) -> Vec<WorkspaceDescription> {
        let current = self.window_manager.current_workspace();
        self.window_manager
            .workspaces()
            .map(|(workspace, name)| WorkspaceDescription {
                number: workspace.number().get(),
                name: name.to_owned(),
                is_current: workspace == current,
            })
            .collect()
    }
}

/// Describes `mode` for IPC.
fn mode_info(mode: Mode) -> ModeDescription {
    ModeDescription {
        width: mode.size.w,
        height: mode.size.h,
        refresh_millihertz: mode.refresh,
    }
}

/// Returns the dotted key of every setting in `value`, the settings as
/// JSON: `focus.model`.
fn setting_keys(value: &serde_json::Value) -> Vec<String> {
    let serde_json::Value::Object(table) = value else {
        return Vec::new();
    };
    table
        .iter()
        .flat_map(|(key, inner)| {
            let below = setting_keys(inner);
            if below.is_empty() {
                vec![key.clone()]
            } else {
                below
                    .into_iter()
                    .map(|rest| format!("{key}.{rest}"))
                    .collect()
            }
        })
        .collect()
}

/// Describes each of `outputs`, on or off, for IPC.
fn output_infos(outputs: &Outputs, backend: &Backend) -> Vec<OutputDescription> {
    outputs
        .connected()
        .map(|output| {
            let identity = Outputs::identity(output);
            let is_enabled = outputs.iter().any(|on| on == output);
            let location = output.current_location();
            OutputDescription {
                connector: identity.connector,
                make: identity.make,
                model: identity.model,
                serial: identity.serial,
                is_enabled,
                is_primary: output == outputs.primary(),
                mode: output.current_mode().filter(|_| is_enabled).map(mode_info),
                position: [location.x, location.y],
                modes: output.modes().into_iter().map(mode_info).collect(),
                preferred_mode: output.preferred_mode().map(mode_info),
                transform: OutputTransform::from_smithay(output.current_transform()),
                scale: output.current_scale().fractional_scale(),
                is_scanned_out: is_enabled && backend.is_scanned_out(output),
            }
        })
        .collect()
}
