//! Reading, applying, changing and saving the configuration.

use std::collections::BTreeMap;
use std::time::Instant;

use vaht_ipc::{
    BindingEdit, ConfigChange, ConfigEdit, ConfigFile, DefinitionExtent, MenuEdit, RuleEdit,
    WorkspaceNumber,
};

use super::Compositor;
use crate::backend::Backend;
use crate::computer_alias::ComputerAlias;
use crate::config::{
    Config, ConfigProblem, ConfigSource, Definition, InPlaceChanges, Loaded, ProfileSettings,
    SettingChange, key_comparison,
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
        let ConfigState {
            source, changes, ..
        } = &mut self.config_state;
        changes.follow_files(source);
        let loaded = Config::load_lenient(source.directory(), changes, Some(&self.config));
        for &file in &loaded.dropped_changes {
            tracing::warn!(
                file = file.file_name(),
                "what is changed in place no longer applies; it is dropped"
            );
            changes.revert(file);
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
        let with_them = self
            .config_state
            .changes
            .with_settings(&self.config_state.source, changes)?;
        self.run_if_valid(with_them)
    }

    /// Makes `edits`, of any keys of `file`, in place, all of them or none.
    ///
    /// # Errors
    ///
    /// Returns what is wrong, changing nothing.
    pub(crate) fn edit_config(
        &mut self,
        file: ConfigFile,
        edits: &[ConfigEdit],
    ) -> Result<(), String> {
        let with_them =
            self.config_state
                .changes
                .with_edits(&self.config_state.source, file, edits)?;
        self.run_if_valid(with_them)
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

    /// Makes the files say what `definition` does, in place, all of it or none,
    /// and returns what changed.
    ///
    /// With `extent` whole, each file it names says nothing else; with
    /// `is_dry_run`, nothing changes, and what would is returned.
    ///
    /// # Errors
    ///
    /// Returns what is wrong, changing nothing.
    pub(crate) fn apply_definition(
        &mut self,
        definition: Definition,
        extent: DefinitionExtent,
        is_dry_run: bool,
    ) -> Result<Vec<ConfigChange>, String> {
        let ConfigState {
            source, changes, ..
        } = &self.config_state;
        let files: Vec<ConfigFile> = definition.keys().copied().collect();
        let defined = changes.with_definition(source, definition, extent)?;
        let mut made = Vec::new();
        for file in files {
            made.extend(key_comparison::changes(
                file,
                &changes.table_in_effect(source, file)?,
                &defined.table_in_effect(source, file)?,
            ));
        }
        if is_dry_run {
            self.checked(&defined)?;
        } else {
            self.run_if_valid(defined)?;
        }
        Ok(made)
    }

    /// Returns what is changed in place in `file`, or in every file without
    /// one, and not written.
    ///
    /// # Errors
    ///
    /// Returns why a file cannot be read.
    pub(crate) fn unsaved_changes(
        &self,
        file: Option<ConfigFile>,
    ) -> Result<Vec<ConfigChange>, String> {
        let ConfigState {
            source, changes, ..
        } = &self.config_state;
        let mut unsaved = Vec::new();
        for file in Self::files_of(file).filter(|&file| changes.has_unsaved(file)) {
            unsaved.extend(key_comparison::changes(
                file,
                &InPlaceChanges::default().table(source, file)?,
                &changes.table(source, file)?,
            ));
        }
        Ok(unsaved)
    }

    /// Returns the text of `file`, or of every file without one, with the
    /// changes made in place.
    ///
    /// # Errors
    ///
    /// Returns why a file cannot be read.
    pub(crate) fn config_texts(
        &self,
        file: Option<ConfigFile>,
    ) -> Result<BTreeMap<ConfigFile, String>, String> {
        let ConfigState {
            source, changes, ..
        } = &self.config_state;
        Self::files_of(file)
            .map(|file| Ok((file, changes.text(source, file)?)))
            .collect()
    }

    /// Takes `changes` as those in place and runs them, unless they leave
    /// something out ([`Compositor::checked`]).
    fn run_if_valid(&mut self, changes: InPlaceChanges) -> Result<(), String> {
        let loaded = self.checked(&changes)?;
        self.config_state.changes = changes;
        self.apply_loaded(loaded);
        Ok(())
    }

    /// Returns the configuration with `changes` in place, unless they leave
    /// something out.
    ///
    /// Problems the files already had do not stop changes being made: the
    /// window that fixes them is how they get fixed.
    fn checked(&self, changes: &InPlaceChanges) -> Result<Loaded, String> {
        let directory = self.config_state.source.directory();
        let before =
            Config::load_lenient(directory, &self.config_state.changes, Some(&self.config));
        let after = Config::load_lenient(directory, changes, Some(&self.config));
        if let Some(introduced) = after
            .problems
            .iter()
            .find(|problem| !before.problems.contains(problem))
        {
            return Err(introduced.reason());
        }
        Ok(after)
    }

    /// Puts `file`, or every file without one, back to what it says: the
    /// changes made in place are dropped.
    pub(crate) fn revert_config(&mut self, file: Option<ConfigFile>) {
        for file in Self::files_of(file) {
            self.config_state.changes.revert(file);
        }
        self.load_overridden();
    }

    /// Returns `file`, or every file without one.
    fn files_of(file: Option<ConfigFile>) -> impl Iterator<Item = ConfigFile> {
        ConfigFile::ALL
            .into_iter()
            .filter(move |&each| file.is_none_or(|file| file == each))
    }

    /// Takes the look, wallpapers and interface variants shown of the output
    /// profile in use, if it carries them.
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

    /// Writes what is changed in place into `file`, or into every file without
    /// one.
    ///
    /// # Errors
    ///
    /// Returns what is wrong; the changes not written are kept.
    pub(crate) fn save_changes(&mut self, file: Option<ConfigFile>) -> Result<(), String> {
        let ConfigState {
            source, changes, ..
        } = &mut self.config_state;
        Self::files_of(file).try_for_each(|file| changes.save(source, file))
    }

    /// Makes `config` the configuration in effect, changing what differs.
    pub(crate) fn apply_config(&mut self, mut config: Config) {
        config.outputs.use_on(ComputerAlias::this_computer());
        let shown = self.window_manager.current_workspace().number();
        config.looks.show(WorkspaceNumber::new(shown));
        config.show_on(self.outputs.display_names());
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
        self.config_state.generation += 1;
        self.redraw_key_mode_popup();
        // The windows take the sizes of the styles as they are now.
        self.refresh_output_area();
        self.warm_fonts();
        self.warm_menu_icons();
        self.follow_session_settings(&session_before);
        self.start_taskbar_services();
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
        let mut loaded = Config::load_lenient(source.directory(), &InPlaceChanges::default(), None);
        let computer = ComputerAlias::this_computer();
        tracing::info!(%computer, "what this computer is called");
        loaded.config.outputs.use_on(computer);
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
