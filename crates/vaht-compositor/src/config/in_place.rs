//! What is changed in place.
//!
//! The configuration's files with these on top is what runs, until they are
//! written or dropped.

use std::path::Path;

use super::file_changes::{EditedFile, FileChanges};
use super::{BindingChanges, Bindings, MenuChanges, RuleChanges, SettingOverrides};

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
}

/// Changes made in place to one file, which vaht reads the file with.
pub(crate) trait ChangedInPlace {
    /// The file.
    const FILE: vaht_ipc::ConfigFile;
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
    const FILE: vaht_ipc::ConfigFile = vaht_ipc::ConfigFile::Bindings;
    type Read = Bindings;

    fn is_empty(&self) -> bool {
        Self::is_empty(self)
    }

    fn read(&self, directory: &Path) -> Result<Bindings, String> {
        Self::read(self, directory)
    }
}

impl<Document: EditedFile> ChangedInPlace for FileChanges<Document> {
    const FILE: vaht_ipc::ConfigFile = Document::FILE;
    type Read = Document::Read;

    fn is_empty(&self) -> bool {
        Self::is_empty(self)
    }

    fn read(&self, directory: &Path) -> Result<Document::Read, String> {
        Self::read(self, directory)
    }
}
