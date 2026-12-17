//! The changes made to `menus.toml` in place, until `save-settings` writes
//! them or a revert drops them.

use std::path::Path;

use vaht_ipc::{MenuEdit, MenuListing};

use super::Menus;
use super::document::MenusDocument;
use crate::config::{Config, ConfigError, ConfigSource};

/// The file with the menus changed in place, if any are.
///
/// Edits name menus by their names, but a rename changes what other menus
/// say, so the changes are kept as the file they make, not replayed: a file
/// changed meanwhile drops them.
#[derive(Debug, Clone, Default, PartialEq)]
pub(crate) struct MenuChanges(Option<Changed>);

/// A file's text and what it was made from.
#[derive(Debug, Clone, PartialEq)]
struct Changed {
    /// The file when the first change was made.
    base: String,
    /// The file with the changes.
    text: String,
}

impl MenuChanges {
    /// Returns whether nothing is changed.
    pub(crate) const fn is_empty(&self) -> bool {
        self.0.is_none()
    }

    /// Returns these changes with `edits` after them, made to the file in
    /// `directory`.
    ///
    /// # Errors
    ///
    /// Returns why an edit cannot be made, or what is wrong with the menus
    /// it makes.
    pub(crate) fn with(&self, directory: &Path, edits: &[MenuEdit]) -> Result<Self, String> {
        let base = Self::file_text(directory)?;
        let mut document = self.document(directory)?;
        for edit in edits {
            document.apply(edit)?;
        }
        document.menus()?;
        Ok(Self(Some(Changed {
            base,
            text: document.document().to_string(),
        })))
    }

    /// Returns the menus with the changes made to the file in `directory`.
    pub(crate) fn read(&self, directory: &Path) -> Result<Menus, String> {
        self.document(directory)?.menus()
    }

    /// Returns each menu the file defines, with the changes made.
    pub(crate) fn listings(&self, directory: &Path) -> Result<Vec<MenuListing>, String> {
        self.document(directory)?.listings()
    }

    /// Returns vaht's own menus, as its built-in `menus.toml` writes them.
    pub(crate) fn built_in_listings() -> Result<Vec<MenuListing>, String> {
        let [_, _, _, file, _] = Config::FILES;
        MenusDocument::parse(file.defaults)?.listings()
    }

    /// Returns no changes if these leave the file in `directory` saying what
    /// it says, else these.
    pub(crate) fn without_changes_back(self, directory: &Path) -> Self {
        let Some(changed) = &self.0 else {
            return self;
        };
        let says = |text: &str| {
            let document = MenusDocument::parse(text)?;
            Ok::<_, String>((document.listings()?, document.menus()?.openings()))
        };
        let file = Self::file_text(directory).and_then(|text| says(&text));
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
        let [_, _, _, file, _] = Config::FILES;
        let document = self.document(source.directory())?;
        ConfigSource::write_document(file.path(source.directory()), document.document())
            .map_err(|error: ConfigError| error.to_string())
    }

    /// Returns the file in `directory`, empty if there is none: the menus
    /// vaht has built in are not the file's to say.
    fn file_text(directory: &Path) -> Result<String, String> {
        let [_, _, _, file, _] = Config::FILES;
        match std::fs::read_to_string(file.path(directory)) {
            Ok(text) => Ok(text),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(String::new()),
            Err(error) => Err(format!("menus.toml: {error}")),
        }
    }

    /// Returns the file in `directory` with the changes made.
    fn document(&self, directory: &Path) -> Result<MenusDocument, String> {
        let file = Self::file_text(directory)?;
        let text = match &self.0 {
            None => &file,
            Some(changed) if changed.base == file => &changed.text,
            Some(_) => return Err("menus.toml was changed on disk".to_owned()),
        };
        MenusDocument::parse(text)
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;
    use vaht_ipc::MenuAction;

    use super::*;

    fn add() -> [MenuEdit; 1] {
        [MenuEdit::Set {
            menu: "games".to_owned(),
            title: Some("Games".to_owned()),
            items: vec![json!({ "label": "steam", "command": "exec steam" })],
        }]
    }

    #[test]
    fn a_file_changed_meanwhile_drops_the_changes() {
        let directory = tempfile::tempdir().expect("a temporary directory");
        let changes = MenuChanges::default()
            .with(directory.path(), &add())
            .expect("made");
        assert!(changes.read(directory.path()).is_ok());
        std::fs::write(directory.path().join("menus.toml"), "# Other.\n").expect("written");
        let error = changes.read(directory.path()).expect_err("stale");
        assert!(error.contains("changed on disk"), "{error}");
    }

    #[test]
    fn a_menu_vaht_cannot_apply_is_refused() {
        let directory = tempfile::tempdir().expect("a temporary directory");
        let edit = [MenuEdit::Set {
            menu: "games".to_owned(),
            title: None,
            items: vec![json!({ "label": "x", "nope": true })],
        }];
        let error = MenuChanges::default()
            .with(directory.path(), &edit)
            .expect_err("refused");
        assert!(error.contains("nope"), "{error}");
    }

    #[test]
    fn a_menu_an_action_opens_cannot_be_removed_but_goes_back_to_its_own() {
        let directory = tempfile::tempdir().expect("a temporary directory");
        let opens = [
            add()[0].clone(),
            MenuEdit::Opens {
                action: MenuAction::Root,
                menu: Some("games".to_owned()),
            },
        ];
        let changes = MenuChanges::default()
            .with(directory.path(), &opens)
            .expect("made");
        let menus = changes.read(directory.path()).expect("read");
        assert_eq!(menus.opened_by(MenuAction::Root), "games");
        let remove = [MenuEdit::Remove {
            menu: "games".to_owned(),
        }];
        let error = changes
            .with(directory.path(), &remove)
            .expect_err("still opened");
        assert!(error.contains("root-menu opens `games`"), "{error}");
        let back = changes
            .with(
                directory.path(),
                &[MenuEdit::Opens {
                    action: MenuAction::Root,
                    menu: None,
                }],
            )
            .and_then(|changes| changes.with(directory.path(), &remove))
            .expect("opens its own again, and then can go");
        let menus = back.read(directory.path()).expect("read");
        assert_eq!(menus.opened_by(MenuAction::Root), "root");
    }

    #[test]
    fn a_submenu_of_no_menu_is_refused() {
        let directory = tempfile::tempdir().expect("a temporary directory");
        let edit = [MenuEdit::Set {
            menu: "games".to_owned(),
            title: None,
            items: vec![json!({ "label": "x", "submenu": "nowhere" })],
        }];
        let error = MenuChanges::default()
            .with(directory.path(), &edit)
            .expect_err("refused");
        assert!(error.contains("nowhere"), "{error}");
    }

    #[test]
    fn changing_back_leaves_nothing_changed() {
        let directory = tempfile::tempdir().expect("a temporary directory");
        let added = MenuChanges::default()
            .with(directory.path(), &add())
            .expect("made");
        let back = added
            .with(
                directory.path(),
                &[MenuEdit::Remove {
                    menu: "games".to_owned(),
                }],
            )
            .expect("made");
        assert!(back.without_changes_back(directory.path()).is_empty());
    }

    #[test]
    fn a_built_in_menu_is_changed_by_putting_one_of_its_name() {
        let directory = tempfile::tempdir().expect("a temporary directory");
        let edit = [MenuEdit::Set {
            menu: "window".to_owned(),
            title: None,
            items: vec![json!({ "label": "Close", "command": "close" })],
        }];
        let changes = MenuChanges::default()
            .with(directory.path(), &edit)
            .expect("made");
        let menus = changes.read(directory.path()).expect("read");
        assert_eq!(menus.get("window").expect("a menu").items.len(), 1);
        assert!(menus.get("root").is_some(), "the others stay");
    }
}
