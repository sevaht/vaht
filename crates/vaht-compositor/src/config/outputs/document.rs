//! `outputs.toml` as a document to change, keeping its comments and layout.

use std::path::Path;

use toml_edit::DocumentMut;
use vaht_ipc::ConfigEdit;

use super::OutputSettings;
use crate::config::file_changes::{EditedFile, FileChanges};

/// The file with what is changed in place, if anything is.
pub(crate) type OutputChanges = FileChanges<OutputsDocument>;

/// An outputs file's text, parsed to be changed.
#[derive(Debug, Clone)]
pub(crate) struct OutputsDocument(DocumentMut);

impl EditedFile for OutputsDocument {
    const FILE: vaht_ipc::ConfigFile = vaht_ipc::ConfigFile::Outputs;
    /// It is changed by its keys; profiles are changed in the file itself
    /// ([`FileChanges::after_file_change`]).
    type Edit = ConfigEdit;
    type Read = OutputSettings;
    type Said = toml::Table;

    /// Returns the file in `directory`, empty if there is none: vaht's own
    /// says nothing.
    fn text(directory: &Path) -> Result<String, String> {
        Self::text_or_empty(directory)
    }

    fn of(document: DocumentMut) -> Self {
        Self(document)
    }

    fn document(&self) -> &DocumentMut {
        &self.0
    }

    fn document_mut(&mut self) -> &mut DocumentMut {
        &mut self.0
    }

    fn apply(&mut self, edit: &ConfigEdit) -> Result<(), String> {
        self.apply_key(edit)
    }

    fn says(&self) -> Result<toml::Table, String> {
        self.table()
    }
}
