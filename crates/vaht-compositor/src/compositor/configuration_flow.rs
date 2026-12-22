//! Reading, applying, changing and saving the configuration.

use std::time::Instant;
use vaht_ipc::{BindingEdit, ConfigFile, MenuEdit, RuleEdit, WorkspaceNumber};

use super::Compositor;
use crate::backend::Backend;
use crate::config::{
    BindingChanges, Config, ConfigProblem, ConfigSource, InPlaceChanges, Loaded, MenuChanges,
    ProfileSettings, RuleChanges, SettingChange, Settings, Unsaid,
};
use crate::config_banner::ConfigBanner;
use crate::config_state::ConfigState;
use crate::log_fields;
use crate::session_environment::LiveSessionSettings;

impl Compositor {
    /// Reads the configuration again and applies all of it that is valid.
    ///
    /// A file that is not stays as it was, and a setting that is not is the
    /// default. What was left out is logged and shown on every output.
    pub(crate) fn reload_configuration(&mut self) {
        self.config_state
            .source
            .watch(&self.loop_handle, &self.ledger);
        if let Ok(file) = self.config_state.source.settings_table() {
            self.config_state.changes.settings.follow_file(&file);
        }
        let directory = self.config_state.source.directory();
        let bindings = std::mem::take(&mut self.config_state.changes.bindings);
        self.config_state.changes.bindings = bindings.without_changes_back(directory);
        let rules = std::mem::take(&mut self.config_state.changes.rules);
        self.config_state.changes.rules = rules.without_changes_back(directory);
        let menus = std::mem::take(&mut self.config_state.changes.menus);
        self.config_state.changes.menus = menus.without_changes_back(directory);
        let loaded =
            Config::load_lenient(directory, &self.config_state.changes, Some(&self.config));
        if loaded.dropped_changes.contains(&ConfigFile::Settings) {
            tracing::warn!("the settings changed in place no longer apply; they are dropped");
            self.config_state.changes.settings = self.config_state.changes.settings.reverted();
        }
        if loaded.dropped_changes.contains(&ConfigFile::Bindings) {
            tracing::warn!("the bindings changed in place no longer apply; they are dropped");
            self.config_state.changes.bindings = BindingChanges::default();
        }
        if loaded.dropped_changes.contains(&ConfigFile::Rules) {
            tracing::warn!("the rules changed in place no longer apply; they are dropped");
            self.config_state.changes.rules = RuleChanges::default();
        }
        if loaded.dropped_changes.contains(&ConfigFile::Menus) {
            tracing::warn!("the menus changed in place no longer apply; they are dropped");
            self.config_state.changes.menus = MenuChanges::default();
        }
        let problems = loaded.problems.len();
        self.apply_loaded(loaded);
        // A reload is when icons installed or changed since show. A setting
        // changed in place changes no icon, so it does not come here.
        self.forget_desktop_entries();
        tracing::info!(
            directory = %self.config_state.source.directory().display(),
            problems,
            "configuration reloaded"
        );
    }

    /// Makes the configuration `loaded` the one in effect, and what it left
    /// out the problems shown.
    pub(crate) fn apply_loaded(&mut self, loaded: Loaded) {
        Self::log_problems(&loaded.problems);
        self.config_state.banner.set_problems(loaded.problems);
        self.apply_config(loaded.config);
    }

    /// Makes `change` to the settings in place, until `save-settings`
    /// writes it, if the configuration stays valid with it.
    pub(crate) fn change_setting(&mut self, change: SettingChange) {
        if let Err(error) = self.change_settings(vec![change]) {
            tracing::warn!(error, "the setting was not changed");
        }
    }

    /// Makes `changes` to the settings in place, all of them or none.
    ///
    /// They are made, and run, only if the whole configuration stays valid with
    /// them.
    ///
    /// # Errors
    ///
    /// Returns what is wrong, changing nothing.
    pub(crate) fn change_settings(&mut self, changes: Vec<SettingChange>) -> Result<(), String> {
        let file = self
            .config_state
            .source
            .settings_table()
            .map_err(|error| error.to_string())?;
        let directory = self.config_state.source.directory();
        let built_in = Settings::built_in_table();
        let settings = changes
            .into_iter()
            .fold(
                self.config_state.changes.settings.clone(),
                |overrides, change| overrides.with(change, &file),
            )
            .without_changes_back(&file, Unsaid::new(&built_in, directory));
        self.run_if_valid(InPlaceChanges {
            settings,
            ..self.config_state.changes.clone()
        })
    }

    /// Makes `edits` to the bindings in place, all of them or none, as
    /// [`Compositor::change_settings`] does.
    ///
    /// # Errors
    ///
    /// Returns what is wrong, changing nothing.
    pub(crate) fn change_bindings(&mut self, edits: Vec<BindingEdit>) -> Result<(), String> {
        let directory = self.config_state.source.directory();
        let bindings = self.config_state.changes.bindings.with(edits);
        // An edit that cannot be made is said as it is, not as a problem.
        bindings.read(directory)?;
        let bindings = bindings.without_changes_back(directory);
        self.run_if_valid(InPlaceChanges {
            bindings,
            ..self.config_state.changes.clone()
        })
    }

    /// Makes `edits` to the window rules in place, all of them or none.
    ///
    /// # Errors
    ///
    /// Returns what is wrong, changing nothing.
    pub(crate) fn change_rules(&mut self, edits: &[RuleEdit]) -> Result<(), String> {
        let directory = self.config_state.source.directory();
        let rules = self
            .config_state
            .changes
            .rules
            .with(directory, edits)?
            .without_changes_back(directory);
        self.run_if_valid(InPlaceChanges {
            rules,
            ..self.config_state.changes.clone()
        })
    }

    /// Makes `edits` to the menus in place, all of them or none.
    ///
    /// # Errors
    ///
    /// Returns what is wrong, changing nothing.
    pub(crate) fn change_menus(&mut self, edits: &[MenuEdit]) -> Result<(), String> {
        let directory = self.config_state.source.directory();
        let menus = self
            .config_state
            .changes
            .menus
            .with(directory, edits)?
            .without_changes_back(directory);
        self.run_if_valid(InPlaceChanges {
            menus,
            ..self.config_state.changes.clone()
        })
    }

    /// Takes `changes` as those in place and runs them, unless they leave
    /// something out.
    ///
    /// Problems the files already had do not stop changes being made: the
    /// window that fixes them is how they get fixed.
    fn run_if_valid(&mut self, changes: InPlaceChanges) -> Result<(), String> {
        let directory = self.config_state.source.directory();
        let before =
            Config::load_lenient(directory, &self.config_state.changes, Some(&self.config));
        let after = Config::load_lenient(directory, &changes, Some(&self.config));
        if let Some(introduced) = after
            .problems
            .iter()
            .find(|problem| !before.problems.contains(problem))
        {
            return Err(introduced.reason());
        }
        self.config_state.changes = changes;
        self.apply_loaded(after);
        Ok(())
    }

    /// Puts the settings back to what `settings.toml` says: the changes
    /// made in place are dropped.
    pub(crate) fn revert_settings(&mut self) {
        self.config_state.changes.settings = self.config_state.changes.settings.reverted();
        self.load_overridden();
    }

    /// Puts the bindings back to what `bindings.toml` says.
    pub(crate) fn revert_bindings(&mut self) {
        self.config_state.changes.bindings = BindingChanges::default();
        self.load_overridden();
    }

    /// Puts the window rules back to what `rules.toml` says.
    pub(crate) fn revert_rules(&mut self) {
        self.config_state.changes.rules = RuleChanges::default();
        self.load_overridden();
    }

    /// Puts the menus back to what `menus.toml` says.
    pub(crate) fn revert_menus(&mut self) {
        self.config_state.changes.menus = MenuChanges::default();
        self.load_overridden();
    }

    /// Takes the look, wallpapers and interface settings of the output profile
    /// in use, if it carries them.
    ///
    /// They take the place of the settings'.
    ///
    /// Leaving such a profile takes them away.
    pub(crate) fn follow_profile_settings(&mut self) {
        let in_use = self.outputs.profile().and_then(|name| {
            let profile = self.config.outputs.profile(name)?;
            let carried = ProfileSettings {
                profile: name,
                look: profile.look(),
                wallpaper: profile.wallpaper(),
                interface: profile.interface(),
            };
            (carried.look.is_some() || carried.wallpaper.is_some() || carried.interface.is_some())
                .then_some(carried)
        });
        if self.config_state.changes.settings.follow_profile(in_use) {
            self.load_overridden();
        }
    }

    /// Reads the configuration again, with the changes in place on top.
    fn load_overridden(&mut self) {
        let loaded = Config::load_lenient(
            self.config_state.source.directory(),
            &self.config_state.changes,
            Some(&self.config),
        );
        self.apply_loaded(loaded);
    }

    /// Writes what is changed in place into its files.
    ///
    /// # Errors
    ///
    /// Returns what is wrong; the changes not written are kept.
    pub(crate) fn save_changes(&mut self) -> Result<(), String> {
        let ConfigState {
            source, changes, ..
        } = &mut self.config_state;
        changes
            .settings
            .save(source)
            .map_err(|error| error.to_string())?;
        changes.bindings.save(source)?;
        changes.bindings = BindingChanges::default();
        changes.rules.save(source)?;
        changes.rules = RuleChanges::default();
        changes.menus.save(source)?;
        changes.menus = MenuChanges::default();
        Ok(())
    }

    /// Makes `config` the configuration in effect, changing what differs.
    pub(crate) fn apply_config(&mut self, mut config: Config) {
        let shown = self.window_manager.current_workspace().number();
        config.looks.show(WorkspaceNumber::new(shown));
        self.config_state.generation += 1;
        let session_before = LiveSessionSettings::of(&self.config.settings);
        if let Some(rotation) = &self.log_rotation {
            rotation.follow(config.settings.logging);
        }
        // Menus are made from the configuration being replaced.
        self.menus.close();
        self.menus.set_search(config.settings.menus.search);
        self.window_manager.apply_settings(&config.settings);
        self.taskbars.apply(&config.settings.taskbar);
        if config.looks != self.config.looks {
            self.window_manager.repaint_frames();
            for taskbar in self.taskbars.iter_mut() {
                taskbar.invalidate();
            }
        }
        let are_outputs_edited = config.outputs != self.config.outputs;
        if are_outputs_edited {
            // Editing the profiles applies none of them (only the person
            // does, by a command), but what a try would go back to is stale.
            self.pending_revert = None;
        }
        self.backdrop.apply(&config.settings.wallpaper);
        if let Backend::Drm(backend) = &mut self.backend {
            backend.set_input_settings(&config.settings.input);
        }
        self.apply_keyboard_settings(config.settings.keyboard);
        self.input.bindings_changed(&config.bindings);
        self.config = config;
        self.redraw_key_mode_popup();
        // The windows take the sizes of the styles as they are now.
        self.refresh_output_area();
        self.warm_fonts();
        self.warm_menu_icons();
        self.follow_session_settings(&session_before);
        self.start_taskbar_services();
        self.follow_color_scheme();
        if are_outputs_edited {
            // The profile in use may have been edited: its style and wallpaper
            // follow, though no layout is made again.
            self.follow_output_changes(&crate::outputs::OutputChanges::default());
        }
    }

    /// Logs each of `problems` as an error.
    ///
    /// vaht goes on with what it can use, so these are all that says what it
    /// could not.
    pub(crate) fn log_problems(problems: &[ConfigProblem]) {
        for problem in problems {
            tracing::error!(%problem, "the configuration has a problem");
        }
    }

    /// Returns the configuration in `source`.
    ///
    /// All of it that is valid, the built-in version of each file that is not;
    /// and the banner naming what was left out.
    pub(crate) fn first_config(source: &ConfigSource) -> (Config, ConfigBanner) {
        let started = Instant::now();
        let loaded = Config::load_lenient(source.directory(), &InPlaceChanges::default(), None);
        tracing::info!(
            elapsed_milliseconds = log_fields::milliseconds(started.elapsed()),
            "the configuration is read"
        );
        Self::log_problems(&loaded.problems);
        let mut banner = ConfigBanner::default();
        banner.set_problems(loaded.problems);
        (loaded.config, banner)
    }
}
