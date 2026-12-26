//! Changes made to a configuration file in place.
//!
//! They are kept as the file they make until `save-settings` writes them or a
//! revert drops them.
//!
//! Edits name what they change by names or places that other edits change,
//! so they are kept as the file they make, not replayed: a file changed on
//! disk meanwhile drops them. [`FileChanges`] does this for any file whose
//! document is an [`EditedFile`]; `menus.toml`, `rules.toml` and
//! `outputs.toml` are.

use std::fmt;
use std::marker::PhantomData;
use std::path::Path;

use toml_edit::DocumentMut;
use vaht_ipc::ConfigEdit;

use super::schema_node::SchemaNode;
use super::{Config, ConfigError, ConfigFile, ConfigSource, key_edits, schema};

/// A configuration file's text, parsed to be changed with its comments and
/// layout kept.
pub(crate) trait EditedFile: Sized {
    /// One change to the file.
    type Edit;
    /// What vaht reads the file as.
    type Read: serde::de::DeserializeOwned;
    /// What the file says, to compare: two files saying the same are no
    /// change, however differently written.
    type Said: PartialEq;

    /// The file, as clients name it.
    const FILE: vaht_ipc::ConfigFile;

    /// Returns the file's text in `directory`, as edits start from it.
    ///
    /// # Errors
    ///
    /// Returns why it cannot be read.
    fn text(directory: &Path) -> Result<String, String>;

    /// Wraps `document`.
    fn of(document: DocumentMut) -> Self;

    /// Returns the document, to be written out.
    fn document(&self) -> &DocumentMut;

    /// Returns the document, to be changed.
    fn document_mut(&mut self) -> &mut DocumentMut;

    /// Makes `edit`.
    ///
    /// # Errors
    ///
    /// Returns why it cannot be made.
    fn apply(&mut self, edit: &Self::Edit) -> Result<(), String>;

    /// Returns what the document says.
    ///
    /// # Errors
    ///
    /// Returns why it cannot be read.
    fn says(&self) -> Result<Self::Said, String>;

    /// Makes `edit`, of any key of the file.
    ///
    /// # Errors
    ///
    /// Returns why it cannot be made.
    fn apply_key(&mut self, edit: &ConfigEdit) -> Result<(), String> {
        let schema = SchemaNode::of(schema::schema_of(Self::FILE));
        key_edits::apply(self.document_mut(), schema, edit)
    }

    /// Returns the document's values, without its comments and layout.
    ///
    /// # Errors
    ///
    /// Returns why they cannot be read.
    fn table(&self) -> Result<toml::Table, String> {
        self.document()
            .to_string()
            .parse()
            .map_err(|error: toml::de::Error| error.message().to_owned())
    }

    /// Returns the file's text in `directory`, empty if there is none: for a
    /// file vaht's built-in version of is not the file's to say.
    ///
    /// # Errors
    ///
    /// Returns why it cannot be read.
    fn text_or_empty(directory: &Path) -> Result<String, String> {
        match std::fs::read_to_string(Self::file().path(directory)) {
            Ok(text) => Ok(text),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(String::new()),
            Err(error) => Err(format!("{}: {error}", Self::file().name)),
        }
    }

    /// Returns the file.
    fn file() -> ConfigFile {
        Config::file(Self::FILE)
    }

    /// Parses `text`.
    ///
    /// # Errors
    ///
    /// Returns why `text` is not TOML.
    fn parse(text: &str) -> Result<Self, String> {
        text.parse()
            .map(Self::of)
            .map_err(|error: toml_edit::TomlError| error.message().to_owned())
    }

    /// Returns what vaht reads the document as, if it can apply all of it.
    ///
    /// # Errors
    ///
    /// Returns what vaht cannot apply.
    fn read(&self) -> Result<Self::Read, String> {
        toml::from_str(&self.document().to_string()).map_err(|error| error.message().to_owned())
    }
}

/// The file with changes made in place, if any are.
pub(crate) struct FileChanges<Document> {
    /// The file before and after the changes; none for no changes.
    changed: Option<Changed>,
    /// The kind of document the file is.
    document: PhantomData<fn() -> Document>,
}

/// A file's text and what it was made from.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Changed {
    /// The file when the first change was made.
    base: String,
    /// The file with the changes.
    text: String,
}

impl<Document: EditedFile> FileChanges<Document> {
    /// Returns whether nothing is changed.
    pub(crate) const fn is_empty(&self) -> bool {
        self.changed.is_none()
    }

    /// Returns these changes with `edits` after them, made to the file in
    /// `directory`.
    ///
    /// # Errors
    ///
    /// Returns why an edit cannot be made, or what vaht cannot apply of the
    /// file it makes.
    pub(crate) fn with(&self, directory: &Path, edits: &[Document::Edit]) -> Result<Self, String> {
        self.with_each(directory, edits, Document::apply)
    }

    /// Returns these changes with `edits`, of any keys, after them, as
    /// [`FileChanges::with`] does.
    ///
    /// # Errors
    ///
    /// Returns what [`FileChanges::with`] does.
    pub(crate) fn with_keys(&self, directory: &Path, edits: &[ConfigEdit]) -> Result<Self, String> {
        self.with_each(directory, edits, Document::apply_key)
    }

    /// Returns these changes with each of `edits`, made by `apply`, after them.
    fn with_each<Edit>(
        &self,
        directory: &Path,
        edits: &[Edit],
        apply: impl Fn(&mut Document, &Edit) -> Result<(), String>,
    ) -> Result<Self, String> {
        let base = Document::text(directory)?;
        let mut document = self.document(directory)?;
        for edit in edits {
            apply(&mut document, edit)?;
        }
        document.read()?;
        Ok(Self::of(Some(Changed {
            base,
            text: document.document().to_string(),
        })))
    }

    /// Returns these changes as they are once `change` is made to the file in
    /// `directory` itself: made to it too, so writing them keeps `change`.
    ///
    /// # Errors
    ///
    /// Returns why `change` cannot be made to the file or to the changes.
    pub(crate) fn after_file_change(
        &self,
        directory: &Path,
        change: impl Fn(&mut DocumentMut) -> Result<(), String>,
    ) -> Result<Self, String> {
        if self.is_empty() {
            return Ok(Self::default());
        }
        let changed = |mut document: Document| {
            change(document.document_mut())?;
            Ok::<_, String>(document.document().to_string())
        };
        Ok(Self::of(Some(Changed {
            base: changed(Document::parse(&Document::text(directory)?)?)?,
            text: changed(self.document(directory)?)?,
        })))
    }

    /// Returns what vaht reads the file in `directory` as, with the changes
    /// made.
    ///
    /// # Errors
    ///
    /// Returns why it cannot be read, or that the file changed on disk.
    pub(crate) fn read(&self, directory: &Path) -> Result<Document::Read, String> {
        self.document(directory)?.read()
    }

    /// Returns no changes if these leave the file in `directory` saying what
    /// it says, else these.
    pub(crate) fn without_changes_back(self, directory: &Path) -> Self {
        let Some(changed) = &self.changed else {
            return self;
        };
        let says = |text: &str| Document::parse(text)?.says();
        let file = Document::text(directory).and_then(|text| says(&text));
        match (says(&changed.text), file) {
            (Ok(changed), Ok(file)) if changed == file => Self::default(),
            _ => self,
        }
    }

    /// Writes the file with the changes made, if there are any.
    ///
    /// # Errors
    ///
    /// Returns why it cannot be.
    pub(crate) fn save(&self, source: &ConfigSource) -> Result<(), String> {
        if self.is_empty() {
            return Ok(());
        }
        let document = self.document(source.directory())?;
        let path = Document::file().path(source.directory());
        ConfigSource::write_document(path, document.document())
            .map_err(|error: ConfigError| error.to_string())
    }

    /// Returns the text of the file in `directory` with the changes made.
    ///
    /// # Errors
    ///
    /// Returns what [`FileChanges::document`] does.
    pub(crate) fn text(&self, directory: &Path) -> Result<String, String> {
        Ok(self.document(directory)?.document().to_string())
    }

    /// Returns the file in `directory` with the changes made.
    ///
    /// # Errors
    ///
    /// Returns why it cannot be read, or that it changed on disk since the
    /// first change.
    pub(crate) fn document(&self, directory: &Path) -> Result<Document, String> {
        let file = Document::text(directory)?;
        let text = match &self.changed {
            None => &file,
            Some(changed) if changed.base == file => &changed.text,
            Some(_) => return Err(format!("{} was changed on disk", Document::file().name)),
        };
        Document::parse(text)
    }

    /// Returns the changes `changed` holds.
    const fn of(changed: Option<Changed>) -> Self {
        Self {
            changed,
            document: PhantomData,
        }
    }
}

// Written out, not derived: a derive would ask the same of `Document`, which
// is only a marker here.
impl<Document> fmt::Debug for FileChanges<Document> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_tuple("FileChanges")
            .field(&self.changed)
            .finish()
    }
}

impl<Document> Clone for FileChanges<Document> {
    fn clone(&self) -> Self {
        Self {
            changed: self.changed.clone(),
            document: PhantomData,
        }
    }
}

impl<Document> Default for FileChanges<Document> {
    fn default() -> Self {
        Self {
            changed: None,
            document: PhantomData,
        }
    }
}

impl<Document> PartialEq for FileChanges<Document> {
    fn eq(&self, other: &Self) -> bool {
        self.changed == other.changed
    }
}
