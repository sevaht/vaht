//! A menu being added or changed.

use serde_json::Value;
use vaht_ipc::{MenuEdit, MenuListing};

use super::item::ItemDraft;
use super::{MenusModel, Origin};

/// Why a draft makes no edit.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum MenuProblem {
    /// The menu has no name.
    #[error("give the menu a name")]
    NoName,
    /// Another menu has the name.
    #[error("there is a menu called `{0}` already")]
    Taken(String),
    /// An item is not complete.
    #[error("item {}: {message}", .at + 1)]
    Item {
        /// Where it is.
        at: usize,
        /// What is wrong.
        message: String,
    },
}

/// What the user has typed and chosen for one menu.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct MenuDraft {
    /// The name the menu has; none for a new one.
    pub original: Option<String>,
    /// Where the menu is from, if it is one that there is.
    pub origin: Option<Origin>,
    /// The name it is to have.
    pub name: String,
    /// The title shown above the items; empty for none.
    pub title: String,
    /// The items, top to bottom.
    pub items: Vec<ItemDraft>,
}

impl MenuDraft {
    /// Returns the draft of the menu `menu`, which is from `origin`.
    #[must_use]
    pub fn of(menu: &MenuListing, origin: Origin) -> Self {
        Self {
            original: Some(menu.menu.clone()),
            origin: Some(origin),
            name: menu.menu.clone(),
            title: menu.title.clone().unwrap_or_default(),
            items: menu.items.iter().map(ItemDraft::of).collect(),
        }
    }

    /// Returns a new menu with the items of this one.
    #[must_use]
    pub fn duplicated(&self) -> Self {
        Self {
            original: None,
            origin: None,
            name: String::new(),
            ..self.clone()
        }
    }

    /// Returns whether the menu is one of vaht's own that the file does not
    /// change.
    ///
    /// Its name stays, and applying makes the file's copy.
    #[must_use]
    pub fn is_built_in(&self) -> bool {
        self.origin == Some(Origin::BuiltIn)
    }

    /// Returns the menu as the file writes it: the title, if there is one,
    /// and the items.
    ///
    /// # Errors
    ///
    /// Returns the first item that says no item.
    pub fn written(&self) -> Result<(Option<String>, Vec<Value>), MenuProblem> {
        let items = self
            .items
            .iter()
            .enumerate()
            .map(|(at, item)| {
                item.value()
                    .map_err(|message| MenuProblem::Item { at, message })
            })
            .collect::<Result<_, _>>()?;
        let title = self.title.trim();
        Ok(((!title.is_empty()).then(|| title.to_owned()), items))
    }

    /// Returns the edits that make the menu what the fields say, among the
    /// menus of `model`.
    ///
    /// # Errors
    ///
    /// Returns what is wrong.
    pub fn edits(&self, model: &MenusModel) -> Result<Vec<MenuEdit>, MenuProblem> {
        let name = if self.is_built_in() {
            self.original.clone().unwrap_or_default()
        } else {
            self.name.trim().to_owned()
        };
        if name.is_empty() {
            return Err(MenuProblem::NoName);
        }
        let renames = self
            .original
            .as_ref()
            .is_some_and(|original| *original != name && !self.is_built_in());
        let is_taken = model.origin(&name).is_some();
        if is_taken && (self.original.is_none() || renames) {
            return Err(MenuProblem::Taken(name));
        }
        let (title, items) = self.written()?;
        let mut edits = Vec::new();
        if let (true, Some(from)) = (renames, &self.original) {
            edits.push(MenuEdit::Rename {
                from: from.clone(),
                to: name.clone(),
            });
        }
        edits.push(MenuEdit::Set {
            menu: name,
            title,
            items,
        });
        Ok(edits)
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;
    use crate::menus::ItemForm;
    use crate::menus::MenusSaid;

    fn listing(name: &str) -> MenuListing {
        MenuListing {
            menu: name.to_owned(),
            title: Some("Title".to_owned()),
            items: vec![json!({ "label": "kitty", "command": "exec kitty" })],
        }
    }

    fn model() -> MenusModel {
        let mut model = MenusModel::default();
        model.read(MenusSaid {
            menus: vec![listing("games")],
            built_in: vec![listing("root")],
            ..MenusSaid::default()
        });
        model
    }

    #[test]
    fn a_menu_changed_is_set_as_the_fields_say() {
        let model = model();
        let mut draft = model.draft("games").expect("a menu");
        draft.items.push(ItemDraft::new(ItemForm::Separator));
        assert_eq!(
            draft.edits(&model),
            Ok(vec![MenuEdit::Set {
                menu: "games".to_owned(),
                title: Some("Title".to_owned()),
                items: vec![
                    json!({ "label": "kitty", "command": "exec kitty" }),
                    json!({ "separator": true }),
                ],
            }])
        );
    }

    #[test]
    fn a_menu_renamed_is_renamed_before_it_is_set() {
        let model = model();
        let mut draft = model.draft("games").expect("a menu");
        draft.name = "play".to_owned();
        draft.title.clear();
        let edits = draft.edits(&model).expect("the test's draft is complete");
        assert_eq!(
            edits[0],
            MenuEdit::Rename {
                from: "games".to_owned(),
                to: "play".to_owned()
            }
        );
        assert!(matches!(&edits[1], MenuEdit::Set { menu, title: None, .. } if menu == "play"));
    }

    #[test]
    fn a_built_in_menu_keeps_its_name_and_applying_makes_the_files_copy() {
        let model = model();
        let mut draft = model.draft("root").expect("a menu");
        assert!(draft.is_built_in());
        draft.name = "other".to_owned();
        let edits = draft.edits(&model).expect("the test's draft is complete");
        assert!(matches!(edits.as_slice(), [MenuEdit::Set { menu, .. }] if menu == "root"));
    }

    #[test]
    fn a_new_menu_needs_a_name_nobody_has() {
        let model = model();
        let mut draft = MenuDraft::default();
        assert_eq!(draft.edits(&model), Err(MenuProblem::NoName));
        draft.name = "root".to_owned();
        assert_eq!(
            draft.edits(&model),
            Err(MenuProblem::Taken("root".to_owned()))
        );
        draft.name = "fresh".to_owned();
        assert!(draft.edits(&model).is_ok());
    }

    #[test]
    fn an_item_that_is_not_complete_is_named_by_its_place() {
        let model = model();
        let mut draft = model.draft("games").expect("a menu");
        draft.items.push(ItemDraft::new(ItemForm::Submenu));
        let error = draft.edits(&model).expect_err("incomplete");
        assert_eq!(error.to_string(), "item 2: give the item a label");
    }
}
