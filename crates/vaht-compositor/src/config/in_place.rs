//! What is changed in place.
//!
//! The configuration's files with these on top is what runs, until they are
//! written or dropped.

use std::path::Path;

use vaht_ipc::{ConfigEdit, ConfigFile};

use super::file_changes::{EditedFile, FileChanges};
use super::{
    BindingChanges, Bindings, ConfigSource, MenuChanges, OutputChanges, RuleChanges, SettingChange,
    SettingOverrides, Settings, Unsaid,
};

/// The changes made and not written, a file's at a time.
#[derive(Debug, Clone, Default)]
pub(crate) struct InPlaceChanges {
    /// To `settings.toml`.
    pub(crate) settings: SettingOverrides,
    /// To `bindings.toml`.
    pub(crate) bindings: BindingChanges,
    /// To `rules.toml`.
    pub(crate) rules: RuleChanges,
    /// To `menus.toml`.
    pub(crate) menus: MenuChanges,
    /// To `outputs.toml`.
    pub(crate) outputs: OutputChanges,
}

impl InPlaceChanges {
    /// Returns whether `file` has changes not written.
    pub(crate) fn has_unsaved(&self, file: ConfigFile) -> bool {
        match file {
            ConfigFile::Settings => self.settings.has_unsaved(),
            ConfigFile::Outputs => !self.outputs.is_empty(),
            ConfigFile::Bindings => !self.bindings.is_empty(),
            ConfigFile::Rules => !self.rules.is_empty(),
            ConfigFile::Menus => !self.menus.is_empty(),
        }
    }

    /// Returns these with `changes` made to the settings after them.
    ///
    /// # Errors
    ///
    /// Returns why `settings.toml` cannot be read.
    pub(crate) fn with_settings(
        &self,
        source: &ConfigSource,
        changes: Vec<SettingChange>,
    ) -> Result<Self, String> {
        let file = source.settings_table().map_err(|error| error.to_string())?;
        let built_in = Settings::built_in_table();
        let settings = changes
            .into_iter()
            .fold(self.settings.clone(), |overrides, change| {
                overrides.with(change, &file)
            })
            .without_changes_back(&file, Unsaid::new(&built_in, source.directory()));
        Ok(Self {
            settings,
            ..self.clone()
        })
    }

    /// Returns these with `edits`, of any keys of `file`, after them.
    ///
    /// # Errors
    ///
    /// Returns why an edit cannot be made, or what vaht cannot apply of the
    /// file it makes.
    pub(crate) fn with_edits(
        &self,
        source: &ConfigSource,
        file: ConfigFile,
        edits: &[ConfigEdit],
    ) -> Result<Self, String> {
        let directory = source.directory();
        let mut changes = self.clone();
        match file {
            ConfigFile::Settings => {
                let edits = edits
                    .iter()
                    .map(SettingChange::of_edit)
                    .collect::<Result<_, _>>()?;
                return self.with_settings(source, edits);
            }
            ConfigFile::Outputs => {
                changes.outputs = self
                    .outputs
                    .with_keys(directory, edits)?
                    .without_changes_back(directory);
            }
            ConfigFile::Bindings => {
                let bindings = self.bindings.with_keys(edits);
                // An edit that cannot be made is said as it is, not as a problem.
                bindings.read(directory)?;
                changes.bindings = bindings.without_changes_back(directory);
            }
            ConfigFile::Rules => {
                changes.rules = self
                    .rules
                    .with_keys(directory, edits)?
                    .without_changes_back(directory);
            }
            ConfigFile::Menus => {
                changes.menus = self
                    .menus
                    .with_keys(directory, edits)?
                    .without_changes_back(directory);
            }
        }
        Ok(changes)
    }

    /// Returns what `file` says with these made, as [`InPlaceChanges::save`]
    /// would write it.
    ///
    /// With no file, `bindings.toml` and `rules.toml` say what vaht's built-in
    /// versions do, as writing a change writes them out; the others say nothing,
    /// as what they leave out is vaht's own.
    ///
    /// # Errors
    ///
    /// Returns why it cannot be read.
    pub(crate) fn table(
        &self,
        source: &ConfigSource,
        file: ConfigFile,
    ) -> Result<toml::Table, String> {
        let directory = source.directory();
        match file {
            ConfigFile::Settings => {
                let mut table = source.settings_said().map_err(|error| error.to_string())?;
                self.settings.apply_changes_to(&mut table)?;
                Ok(table)
            }
            ConfigFile::Outputs => self.outputs.document(directory)?.table(),
            ConfigFile::Bindings => self.bindings.table(directory),
            ConfigFile::Rules => self.rules.document(directory)?.table(),
            ConfigFile::Menus => self.menus.document(directory)?.table(),
        }
    }

    /// Returns what `file` says as it runs: with what the output profile in use
    /// lays over the settings too.
    ///
    /// # Errors
    ///
    /// Returns why it cannot be read.
    pub(crate) fn table_in_effect(
        &self,
        source: &ConfigSource,
        file: ConfigFile,
    ) -> Result<toml::Table, String> {
        if file == ConfigFile::Settings {
            let mut table = source.settings_said().map_err(|error| error.to_string())?;
            self.settings.apply_to(&mut table)?;
            Ok(table)
        } else {
            self.table(source, file)
        }
    }

    /// Returns the text of `file` with these made, as [`InPlaceChanges::save`]
    /// would write it.
    ///
    /// # Errors
    ///
    /// Returns why it cannot be read.
    pub(crate) fn text(&self, source: &ConfigSource, file: ConfigFile) -> Result<String, String> {
        let directory = source.directory();
        match file {
            ConfigFile::Settings => self
                .settings
                .text(source)
                .map_err(|error| error.to_string()),
            ConfigFile::Outputs => self.outputs.text(directory),
            ConfigFile::Bindings => self.bindings.text(directory),
            ConfigFile::Rules => self.rules.text(directory),
            ConfigFile::Menus => self.menus.text(directory),
        }
    }

    /// Follows the files read again from `source`: a change the files now say,
    /// or say otherwise, is no change.
    pub(crate) fn follow_files(&mut self, source: &ConfigSource) {
        if let Ok(file) = source.settings_table() {
            self.settings.follow_file(&file);
        }
        let directory = source.directory();
        self.bindings = std::mem::take(&mut self.bindings).without_changes_back(directory);
        self.rules = std::mem::take(&mut self.rules).without_changes_back(directory);
        self.menus = std::mem::take(&mut self.menus).without_changes_back(directory);
        self.outputs = std::mem::take(&mut self.outputs).without_changes_back(directory);
    }

    /// Drops the changes made to `file`.
    pub(crate) fn revert(&mut self, file: ConfigFile) {
        match file {
            ConfigFile::Settings => self.settings = self.settings.reverted(),
            ConfigFile::Outputs => self.outputs = OutputChanges::default(),
            ConfigFile::Bindings => self.bindings = BindingChanges::default(),
            ConfigFile::Rules => self.rules = RuleChanges::default(),
            ConfigFile::Menus => self.menus = MenuChanges::default(),
        }
    }

    /// Writes the changes made to `file` into it, and forgets them.
    ///
    /// # Errors
    ///
    /// Returns why they cannot be written; they are kept.
    pub(crate) fn save(&mut self, source: &ConfigSource, file: ConfigFile) -> Result<(), String> {
        match file {
            ConfigFile::Settings => {
                return self
                    .settings
                    .save(source)
                    .map_err(|error| error.to_string());
            }
            ConfigFile::Outputs => self.outputs.save(source)?,
            ConfigFile::Bindings => self.bindings.save(source)?,
            ConfigFile::Rules => self.rules.save(source)?,
            ConfigFile::Menus => self.menus.save(source)?,
        }
        self.revert(file);
        Ok(())
    }
}

/// Changes made in place to one file, which vaht reads the file with.
pub(crate) trait ChangedInPlace {
    /// The file.
    const FILE: ConfigFile;
    /// What vaht reads the file as.
    type Read;

    /// Returns whether nothing is changed.
    fn is_empty(&self) -> bool;

    /// Returns what vaht reads the file in `directory` as, with the changes
    /// made.
    ///
    /// # Errors
    ///
    /// Returns why the changes no longer fit the file.
    fn read(&self, directory: &Path) -> Result<Self::Read, String>;
}

impl ChangedInPlace for BindingChanges {
    const FILE: ConfigFile = ConfigFile::Bindings;
    type Read = Bindings;

    fn is_empty(&self) -> bool {
        Self::is_empty(self)
    }

    fn read(&self, directory: &Path) -> Result<Bindings, String> {
        Self::read(self, directory)
    }
}

impl<Document: EditedFile> ChangedInPlace for FileChanges<Document> {
    const FILE: ConfigFile = Document::FILE;
    type Read = Document::Read;

    fn is_empty(&self) -> bool {
        Self::is_empty(self)
    }

    fn read(&self, directory: &Path) -> Result<Document::Read, String> {
        Self::read(self, directory)
    }
}
