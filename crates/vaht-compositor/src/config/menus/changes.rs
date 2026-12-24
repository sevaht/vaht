//! The changes made to `menus.toml` in place ([`FileChanges`]), and what
//! the menus window asks of them.

use std::path::Path;

use vaht_ipc::MenuListing;

use super::document::MenusDocument;
use crate::config::file_changes::{EditedFile, FileChanges};

/// The file with the menus changed in place, if any are.
pub(crate) type MenuChanges = FileChanges<MenusDocument>;

impl MenuChanges {
    /// Returns each menu the file defines, with the changes made.
    pub(crate) fn listings(&self, directory: &Path) -> Result<Vec<MenuListing>, String> {
        self.document(directory)?.listings()
    }

    /// Returns vaht's own menus, as its built-in `menus.toml` writes them.
    pub(crate) fn built_in_listings() -> Result<Vec<MenuListing>, String> {
        MenusDocument::parse(MenusDocument::file().defaults)?.listings()
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;
    use vaht_ipc::{MenuAction, MenuEdit};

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
        let directory =
            tempfile::tempdir().expect("the system's temporary directory takes new directories");
        let changes = MenuChanges::default()
            .with(directory.path(), &add())
            .expect("the test's change suits the file");
        assert!(changes.read(directory.path()).is_ok());
        std::fs::write(directory.path().join("menus.toml"), "# Other.\n")
            .expect("a test's temporary directory takes files");
        let error = changes.read(directory.path()).expect_err("stale");
        assert!(error.contains("changed on disk"), "{error}");
    }

    #[test]
    fn a_menu_vaht_cannot_apply_is_refused() {
        let directory =
            tempfile::tempdir().expect("the system's temporary directory takes new directories");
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
        let directory =
            tempfile::tempdir().expect("the system's temporary directory takes new directories");
        let opens = [
            add()[0].clone(),
            MenuEdit::Opens {
                action: MenuAction::Root,
                menu: Some("games".to_owned()),
            },
        ];
        let changes = MenuChanges::default()
            .with(directory.path(), &opens)
            .expect("the test's change suits the file");
        let menus = changes
            .read(directory.path())
            .expect("the files the test wrote are well-formed");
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
        let menus = back
            .read(directory.path())
            .expect("the files the test wrote are well-formed");
        assert_eq!(menus.opened_by(MenuAction::Root), "root");
    }

    #[test]
    fn a_submenu_of_no_menu_is_refused() {
        let directory =
            tempfile::tempdir().expect("the system's temporary directory takes new directories");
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
        let directory =
            tempfile::tempdir().expect("the system's temporary directory takes new directories");
        let added = MenuChanges::default()
            .with(directory.path(), &add())
            .expect("the test's change suits the file");
        let back = added
            .with(
                directory.path(),
                &[MenuEdit::Remove {
                    menu: "games".to_owned(),
                }],
            )
            .expect("the test's change suits the file");
        assert!(back.without_changes_back(directory.path()).is_empty());
    }

    #[test]
    fn a_built_in_menu_is_changed_by_putting_one_of_its_name() {
        let directory =
            tempfile::tempdir().expect("the system's temporary directory takes new directories");
        let edit = [MenuEdit::Set {
            menu: "window".to_owned(),
            title: None,
            items: vec![json!({ "label": "Close", "command": "close" })],
        }];
        let changes = MenuChanges::default()
            .with(directory.path(), &edit)
            .expect("the test's change suits the file");
        let menus = changes
            .read(directory.path())
            .expect("the files the test wrote are well-formed");
        assert_eq!(menus.get("window").expect("a menu").items.len(), 1);
        assert!(menus.get("root").is_some(), "the others stay");
    }
}
