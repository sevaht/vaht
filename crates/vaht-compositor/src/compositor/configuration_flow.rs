//! Reading, applying, changing and saving the configuration.

use std::time::Instant;
use vaht_ipc::WorkspaceNumber;

use super::Compositor;
use crate::backend::Backend;
use crate::config::{
    Config, ConfigProblem, ConfigSource, Loaded, ProfileSettings, SettingChange, SettingOverrides,
    Settings, Unsaid,
};
use crate::config_banner::ConfigBanner;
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
            self.config_state.overrides.follow_file(&file);
        }
        let loaded = Config::load_lenient(
            self.config_state.source.directory(),
            &self.config_state.overrides,
            Some(&self.config),
        );
        if loaded.dropped_overrides {
            tracing::warn!("the settings changed in place no longer apply; they are dropped");
            self.config_state.overrides = self.config_state.overrides.reverted();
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

    /// Makes `changes` to the settings in place, all of them or none: they
    /// are made, and run, only if the whole configuration stays valid with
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
        let overrides = changes
            .into_iter()
            .fold(self.config_state.overrides.clone(), |overrides, change| {
                overrides.with(change, &file)
            })
            .without_changes_back(&file, Unsaid::new(&built_in, directory));
        // Refused only if the change itself leaves something out: problems the
        // files already had do not stop settings being changed (the window
        // that fixes them is how they get fixed).
        let before =
            Config::load_lenient(directory, &self.config_state.overrides, Some(&self.config));
        let after = Config::load_lenient(directory, &overrides, Some(&self.config));
        if let Some(introduced) = after
            .problems
            .iter()
            .find(|problem| !before.problems.contains(problem))
        {
            return Err(introduced.reason());
        }
        self.config_state.overrides = overrides;
        self.apply_loaded(after);
        Ok(())
    }

    /// Puts the settings back to what `settings.toml` says: the changes
    /// made in place are dropped.
    pub(crate) fn revert_settings(&mut self) {
        self.config_state.overrides = self.config_state.overrides.reverted();
        self.load_overridden();
    }

    /// Takes the look, wallpapers and interface settings of the output
    /// profile in use, if it carries them, in place of the settings'; leaving
    /// such a profile takes them away.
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
        if self.config_state.overrides.follow_profile(in_use) {
            self.load_overridden();
        }
    }

    /// Reads the configuration again, with the changes in place on top.
    fn load_overridden(&mut self) {
        let loaded = Config::load_lenient(
            self.config_state.source.directory(),
            &self.config_state.overrides,
            Some(&self.config),
        );
        self.apply_loaded(loaded);
    }

    /// Writes the settings changed in place into their file.
    ///
    /// # Errors
    ///
    /// Returns what is wrong; the changes are kept.
    pub(crate) fn save_settings(&mut self) -> Result<(), String> {
        self.config_state
            .overrides
            .save(&self.config_state.source)
            .map_err(|error| error.to_string())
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
        let output_changes = (config.outputs != self.config.outputs).then(|| {
            // The configuration applies afresh: nothing is left to go back to.
            self.pending_revert = None;
            self.outputs.configure(&config.outputs, &mut self.backend)
        });
        self.backdrop.apply(&config.settings.wallpaper);
        if let Backend::Drm(backend) = &mut self.backend {
            backend.set_input_settings(&config.settings.input);
        }
        self.apply_keyboard_settings(config.settings.keyboard);
        self.input.bindings_changed(&config.bindings);
        self.config = config;
        // The windows take the sizes of the styles as they are now.
        self.refresh_output_area();
        self.warm_fonts();
        self.warm_menu_icons();
        self.follow_session_settings(&session_before);
        self.start_taskbar_services();
        self.follow_color_scheme();
        if let Some(changes) = output_changes {
            self.follow_output_changes(&changes);
        }
    }

    /// Logs each of `problems` as an error: vaht goes on with what it can
    /// use, so these are all that says what it could not.
    pub(crate) fn log_problems(problems: &[ConfigProblem]) {
        for problem in problems {
            tracing::error!(%problem, "the configuration has a problem");
        }
    }

    /// Returns the configuration in `source`: all of it that is valid, the
    /// built-in version of each file that is not; and the banner naming what
    /// was left out.
    pub(crate) fn first_config(source: &ConfigSource) -> (Config, ConfigBanner) {
        let started = Instant::now();
        let loaded = Config::load_lenient(source.directory(), &SettingOverrides::default(), None);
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
