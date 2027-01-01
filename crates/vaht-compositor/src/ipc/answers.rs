//! What the compositor answers each IPC request with.

use std::collections::BTreeMap;
use std::time::Duration;

use vaht_ipc::{
    ConfigChange, ConfigFile, ConfigFileStatus, ConfigPath, ConfigState, ErrorCode, Event,
    EventKind, Reply, Request, ResolvedStyleVariant, Scope, StyleOptionChoice, WorkspaceNumber,
};
use vaht_ui::Style;

use super::descriptions::output_infos;
use super::pointer_script::PointerMove;
use super::window_query::WindowQuery;
use super::{Answer, IpcClient, IpcResponder, IpcServer, not_understood};
use crate::Compositor;
use crate::config::options::OptionLibrary;
use crate::config::schema_node::SchemaNode;
use crate::config::{
    Config, InPlaceChanges, KnownNames, MenuChanges, MenuGenerator, Settings, StyleFile,
    StyleFiles, WindowToggle, complete, key_comparison, schema,
};
use crate::config_state::ConfigState as ConfigurationState;
use crate::log_filter::FilterChange;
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
        if let Request::WaitWindow { matching, until } = request {
            return self.wait_for_window(client.number, matching, until);
        }
        if let Request::MovePointer {
            to,
            over_milliseconds,
            holding,
        } = request
        {
            let asked = PointerMove {
                to,
                over: Duration::from_millis(over_milliseconds),
                holding,
            };
            return self.move_pointer_for(client, &asked);
        }
        Answer::Now(self.answer_now(request, client))
    }
}

impl Compositor {
    /// Returns the refusal of a command from the process `peer`, if it is to be
    /// refused.
    ///
    /// It is when `[ipc] allow_commands` is off and `peer` is not one of vaht's
    /// own dialogs (the Global settings window among them).
    pub(super) fn refuse_commands_from(&self, peer: Option<nix::unistd::Pid>) -> Option<Reply> {
        let is_own_dialog = peer.is_some_and(|pid| self.launcher.is_dialog(pid));
        (!self.config.settings.ipc.allow_commands && !is_own_dialog).then(|| Reply::Error {
            code: ErrorCode::Refused,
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
            Err(message) => Reply::failed(message),
        }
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
        change(self).map_or_else(Reply::failed, |()| Reply::Done {})
    }

    /// Returns each file that can be read, with whether it has changes not
    /// written.
    fn config_file_infos(&self) -> Vec<ConfigFileStatus> {
        ConfigFile::ALL
            .into_iter()
            .map(|file| ConfigFileStatus {
                file,
                state: self.config_file_state(file),
            })
            .collect()
    }

    /// Returns whether `file` has changes not written.
    fn config_file_state(&self, file: ConfigFile) -> ConfigState {
        if self.config_state.changes.has_unsaved(file) {
            ConfigState::Changed
        } else {
            ConfigState::Clean
        }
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
            Err(message) => Reply::failed(message),
        }
    }

    /// Returns what `file` says now, all of it or at the key `path`.
    fn read_config(&self, file: ConfigFile, path: Option<ConfigPath>) -> Reply {
        match self.config_reading(file, path) {
            Ok(reply) => reply,
            Err(message) => Reply::failed(message),
        }
    }

    /// Returns the answer to reading `file` at `path`, or why it cannot be read.
    fn config_reading(&self, file: ConfigFile, path: Option<ConfigPath>) -> Result<Reply, String> {
        let ConfigurationState {
            source, changes, ..
        } = &self.config_state;
        let (value, defaults, changed) = match file {
            ConfigFile::Settings => (
                schema::settings_value(&self.config.settings),
                schema::settings_value(&Settings::default()),
                changes.settings.keys(),
            ),
            ConfigFile::Outputs | ConfigFile::Bindings | ConfigFile::Rules | ConfigFile::Menus => {
                let now = changes.table(source, file)?;
                let saved = InPlaceChanges::default().table(source, file)?;
                let built_in = Config::file(file).built_in_table();
                let changed = key_comparison::changes(file, &saved, &now)
                    .into_iter()
                    .map(|change| change.path)
                    .collect();
                let json = |table| schema::json_from_toml(&toml::Value::Table(table));
                (json(now), json(built_in), changed)
            }
        };
        let at = |value: serde_json::Value| match &path {
            Some(path) => path
                .parts()
                .iter()
                .try_fold(&value, |value, part| value.get(part))
                .cloned(),
            None => Some(value),
        };
        let value = at(value);
        // A key the file does not say is one it could, or none at all.
        if let (None, Some(path)) = (&value, &path)
            && SchemaNode::of(schema::schema_of(file))
                .at(path.parts())
                .is_none()
        {
            return Err(format!("{} has no key `{path}`", file.file_name()));
        }
        Ok(Reply::ConfigRead {
            value: value.unwrap_or_default(),
            defaults: at(defaults).unwrap_or_default(),
            changed: changed
                .into_iter()
                .filter(|key| {
                    path.as_ref()
                        .is_none_or(|path| key.is_within(path) || path.is_within(key))
                })
                .collect(),
            path,
        })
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
                state: self.config_file_state(ConfigFile::Bindings),
            },
            Err(message) => Reply::failed(message),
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
                state: self.config_file_state(ConfigFile::Rules),
            },
            Err(message) => Reply::failed(message),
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
                state: self.config_file_state(ConfigFile::Menus),
            },
            Err(message) => Reply::failed(message),
        }
    }

    /// Returns the files and the styles there are.
    fn config_files(&self) -> Reply {
        let directory = self.config_state.source.directory();
        Reply::ConfigFiles {
            files: self.config_file_infos(),
            directory: directory.display().to_string(),
            styles: StyleFile::available(directory),
            style_variants: self
                .config
                .settings
                .style_variants
                .iter()
                .map(|(name, _)| name)
                .collect(),
            style_options: self.style_option_choices(self.config.style()),
            problems: self.config_problem_texts(),
        }
    }

    /// Returns the options the style `name` declares with `choices` made, or
    /// why it cannot be read.
    ///
    /// Without a `name` it is the style in use, with `choices` over those in
    /// use.
    fn style_options_of(&self, name: Option<String>, choices: BTreeMap<String, String>) -> Reply {
        let (name, choices) = if let Some(name) = name {
            (name, choices)
        } else {
            let look = self.config.settings.look_with_variants();
            Self::with_choices(&look.resolved(&Scope::default()), choices)
        };
        match StyleFile::load(self.config_state.source.directory(), &name, &choices) {
            Ok(style) => Reply::StyleOptions {
                style_options: self.style_option_choices(&style),
            },
            Err(error) => Reply::failed(format!("the style {name} cannot be read: {error}")),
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
        if name.is_some() && output.is_some() {
            return Reply::failed("name a style or an output, not both".to_owned());
        }
        match self.style_asked_for(name, choices, output) {
            Ok((style, resolved)) => Reply::Style {
                elements: resolved.element_values(),
                style,
            },
            Err(message) => Reply::failed(message),
        }
    }

    /// Returns whether an output is connected as `connector`.
    pub(super) fn has_output(&self, connector: &str) -> bool {
        output_infos(&self.outputs, &self.backend)
            .iter()
            .any(|known| known.connector == connector)
    }

    /// Returns the style `name` with `choices` made of its options, and its
    /// name; without a name, the style in use on `output`, or on every output,
    /// with `choices` made over those in use.
    ///
    /// Or why it cannot be had.
    pub(super) fn style_asked_for(
        &self,
        name: Option<String>,
        choices: BTreeMap<String, String>,
        output: Option<&str>,
    ) -> Result<(String, Style), String> {
        if let Some(connector) = output
            && !self.has_output(connector)
        {
            return Err(format!("there is no output {connector}"));
        }
        let look = self.config.settings.look_with_variants();
        let (name, chosen) = if let Some(name) = name {
            (name, choices)
        } else {
            let in_use = match output {
                Some(connector) => {
                    let workspace =
                        WorkspaceNumber::new(self.window_manager.current_workspace().number());
                    look.shown_on(connector, Some(workspace)).choice
                }
                None => look.resolved(&Scope::default()),
            };
            Self::with_choices(&in_use, choices)
        };
        match StyleFile::load(self.config_state.source.directory(), &name, &chosen) {
            Ok(style) => match style.option_problems() {
                [] => Ok((name, style)),
                problems => Err(problems.join("; ")),
            },
            Err(problem) => Err(format!("the style {name} cannot be read: {problem}")),
        }
    }

    /// Returns the style of the variant `in_use` and its options' choices, `choices`
    /// made over them.
    fn with_choices(
        in_use: &ResolvedStyleVariant,
        choices: BTreeMap<String, String>,
    ) -> (String, BTreeMap<String, String>) {
        let mut chosen = in_use.style_options.clone();
        chosen.extend(choices);
        (in_use.name.style.clone(), chosen)
    }

    /// Returns the options `style` declares, as clients are told of them.
    fn style_option_choices(&self, style: &Style) -> Vec<StyleOptionChoice> {
        OptionLibrary::new(self.config_state.source.directory())
            .listed(style)
            .into_iter()
            .map(|option| StyleOptionChoice {
                name: option.name,
                kind: option.kind,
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

    /// Returns the reply telling of `changes`, or why there are none to tell.
    fn config_changes(changes: Result<Vec<ConfigChange>, String>) -> Reply {
        match changes {
            Ok(changes) => Reply::ConfigChanges { changes },
            Err(message) => Reply::failed(message),
        }
    }

    /// Carries out `request`, from `client`, and returns the reply.
    #[expect(clippy::too_many_lines, reason = "one arm for each request")]
    fn answer_now(&mut self, request: Request, client: IpcClient) -> Reply {
        let peer = client.peer;
        match request {
            Request::Version {} => Reply::Version {
                version: env!("CARGO_PKG_VERSION").to_owned(),
            },
            Request::Diagnostics {} => self.diagnostics(),
            Request::Brightness {} => self.list_reply(EventKind::Brightness, peer),
            Request::Status {} => self.list_reply(EventKind::Status, peer),
            Request::Tray {} => self.list_reply(EventKind::Tray, peer),
            Request::InputDevices {} => self.list_reply(EventKind::InputDevices, peer),
            Request::BackgroundWork {} => self.list_reply(EventKind::BackgroundWork, peer),
            Request::DialogTheme {} => self.list_reply(EventKind::DialogTheme, peer),
            Request::WallpaperPreviews {} => self.wallpaper_previews(),
            Request::FramePreview(asked) => self.frame_preview(asked),
            Request::Profiles {} => Reply::Profiles {
                profiles: self.profile_descriptions(),
                computer: self.config.outputs.computer().clone(),
                current_look: self.config.settings.whole_look(),
                current_wallpaper: Box::new(self.config.settings.wallpaper.clone()),
                general_wallpaper: Box::new(self.general_wallpaper()),
                general_look: Box::new(self.general_look()),
                current_interface: Box::new(self.config.settings.interface.clone()),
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
            Request::EditComputer { edit } => {
                self.change_outputs_for(peer, |compositor| compositor.edit_computer(&edit))
            }
            Request::Run { command, on } => self.run_for(peer, &command, on),
            Request::Complete { line } => Reply::Completions {
                names: complete(&line, &self.known_names()),
            },
            Request::Windows { matching: None } => self.list_reply(EventKind::Windows, peer),
            Request::Windows {
                matching: Some(written),
            } => match WindowQuery::parse(written) {
                Ok(query) => Reply::Windows {
                    windows: self.windows_matching(&query),
                },
                Err(message) => not_understood(message),
            },
            Request::Pointer {} => self.describe_pointer(),
            Request::PressPointer { button } => self.press_pointer_for(client, button),
            Request::ReleasePointer { button } => self.release_pointer_for(client, button),
            Request::ScrollPointer { notches } => self.scroll_pointer_for(client, notches),
            Request::Workspaces {} => self.list_reply(EventKind::Workspaces, peer),
            Request::Outputs {} => self.list_reply(EventKind::Outputs, peer),
            Request::LogFilter { directives, reset } => {
                match FilterChange::asked(directives.as_deref(), reset) {
                    Err(message) => Reply::failed(message),
                    Ok(change) => self
                        .refuse_commands_from(peer)
                        .filter(|_| change != FilterChange::Keep)
                        .unwrap_or_else(|| self.change_log_filter(change)),
                }
            }
            Request::StallRender { milliseconds } => self.stall_render(milliseconds),
            Request::ConfigFiles {} => self.config_files(),
            Request::StyleFiles {} => Reply::StyleFiles {
                files: self.style_files(),
            },
            Request::StyleFileRead { name } => {
                match StyleFiles::new(self.config_state.source.directory()).text(&name) {
                    Ok(text) => Reply::StyleFile { name, text },
                    Err(message) => Reply::failed(message),
                }
            }
            Request::StyleFileEdit { name, edit } => {
                self.change_config_for(peer, |compositor| compositor.edit_style_file(&name, &edit))
            }
            Request::EditStyleVariant { edit } => {
                self.change_config_for(peer, |compositor| compositor.edit_style_variant(&edit))
            }
            Request::EditInterfaceVariant { edit } => {
                self.change_config_for(peer, |compositor| compositor.edit_interface_variant(&edit))
            }
            Request::StyleOptions {
                style,
                style_options,
            } => self.style_options_of(style, style_options),
            Request::Style {
                style,
                style_options,
                output,
            } => self.style_resolved(style, style_options, output.as_deref()),
            Request::ConfigSchema { file } => Reply::ConfigSchema {
                schema: schema::schema_of(file).clone(),
            },
            Request::ConfigRead { file, path } => self.read_config(file, path),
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
            Request::ConfigExport { file } => match self.config_texts(file) {
                Ok(files) => Reply::ConfigExport { files },
                Err(message) => Reply::failed(message),
            },
            Request::ConfigDiff { file } => Self::config_changes(self.unsaved_changes(file)),
            Request::ConfigApply {
                definition,
                extent,
                is_dry_run,
            } => match self.refuse_commands_from(peer).filter(|_| !is_dry_run) {
                Some(refused) => refused,
                None => Self::config_changes(self.apply_definition(definition, extent, is_dry_run)),
            },
            Request::ConfigSave { file } => {
                self.change_config_for(peer, |compositor| compositor.save_changes(file))
            }
            Request::ConfigRevert { file } => self.change_config_for(peer, |compositor| {
                compositor.revert_config(file);
                Ok(())
            }),
            // A connection subscribes itself; the others come later.
            Request::Subscribe { .. }
            | Request::WaitWindow { .. }
            | Request::MovePointer { .. }
            | Request::Pick { .. }
            | Request::RecordChord {}
            | Request::PickWindow {} => {
                Reply::failed("answered by the connection, or later".to_owned())
            }
        }
    }
}

impl Compositor {
    /// Returns the list `kind` as it is now, for clients subscribed to it.
    ///
    /// `peer` is the process that is to have it, which the theme of a window
    /// depends on.
    pub(crate) fn ipc_event(&mut self, kind: EventKind, peer: Option<nix::unistd::Pid>) -> Event {
        match kind {
            EventKind::DialogTheme => Event::DialogTheme {
                theme: self.dialog_theme(peer),
            },
            EventKind::Windows => Event::Windows {
                windows: self.window_infos(),
            },
            EventKind::WindowChanges => Event::WindowChanges {
                opened: self.window_infos(),
                changed: Vec::new(),
                closed: Vec::new(),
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
            EventKind::Status => Event::Status {
                status: self.session_status(),
            },
            EventKind::Tray => Event::Tray {
                items: self.tray_item_infos(),
            },
            EventKind::InputDevices => Event::InputDevices {
                devices: self.backend.input_devices(),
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
    fn list_reply(&mut self, kind: EventKind, peer: Option<nix::unistd::Pid>) -> Reply {
        self.ipc_event(kind, peer).into_reply()
    }

    /// Sends each list some client subscribed to, to those whose copy is
    /// out of date.
    pub(crate) fn publish_ipc_events(&mut self) {
        let Some(kinds) = self.ipc.as_ref().map(IpcServer::subscribed) else {
            return;
        };
        for kind in kinds {
            if kind == EventKind::DialogTheme {
                self.publish_dialog_themes();
                continue;
            }
            if kind == EventKind::WindowChanges {
                let windows = self.window_infos();
                if let Some(server) = &mut self.ipc {
                    server.publish_window_changes(windows);
                }
                continue;
            }
            let event = self.ipc_event(kind, None);
            if let Some(server) = &mut self.ipc {
                server.publish(event);
            }
        }
    }

    /// Makes `change` to the log filter, and returns the filter now in
    /// effect.
    fn change_log_filter(&self, change: FilterChange<'_>) -> Reply {
        let Some(filter) = &self.log_filter else {
            return Reply::failed("this vaht has no log filter to change".to_owned());
        };
        match filter.change(change) {
            Ok(now) => {
                if change != FilterChange::Keep {
                    tracing::info!(directives = now, "log filter changed");
                }
                Reply::LogFilter { directives: now }
            }
            Err(message) => Reply::failed(message),
        }
    }

    /// Returns the names vaht knows now, which a command's arguments are
    /// completed from.
    fn known_names(&self) -> KnownNames {
        let config = &self.config;
        KnownNames {
            styles: StyleFile::available(self.config_state.source.directory()),
            style_variants: config
                .settings
                .style_variants
                .iter()
                .map(|(name, _)| name)
                .collect(),
            profiles: config
                .outputs
                .profiles_here()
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
            workspaces: self
                .window_manager
                .workspaces()
                .map(|(_, name)| name.to_owned())
                .collect(),
        }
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
