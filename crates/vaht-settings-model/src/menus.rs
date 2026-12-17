//! What the Menus window shows and decides, without drawing anything.
//!
//! [`MenusModel`] holds the menus vaht said (`menus-read`): the file's, and
//! vaht's own built-in ones. A menu being edited is a [`MenuDraft`]: its name
//! and title and its items, each an [`ItemDraft`] of one [`ItemForm`], which
//! become the edits to send.

mod draft;
mod item;

use vaht_ipc::{MenuChoice, MenuListing};

pub use draft::{MenuDraft, MenuProblem};
pub use item::{ItemDraft, ItemForm};

/// The menus vaht's actions open, which come first in a list.
const OPENED_BY_ACTIONS: [&str; 3] = ["root", "window", "workspace"];

/// Where a menu is from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Origin {
    /// The file's, and no built-in menu has its name.
    Own,
    /// The file's, in place of the built-in menu of its name.
    Changed,
    /// vaht's own, which the file leaves as it is.
    BuiltIn,
}

impl Origin {
    /// Returns what a list says of a menu from here.
    #[must_use]
    pub const fn note(self) -> &'static str {
        match self {
            Self::Own => "",
            Self::Changed => "changed",
            Self::BuiltIn => "built in",
        }
    }
}

/// One line of the list of menus.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MenuRow {
    /// The menu's name.
    pub name: String,
    /// Where it is from.
    pub origin: Origin,
}

/// The menus as vaht says they are.
#[derive(Debug, Clone, Default)]
pub struct MenusModel {
    /// The menus the file defines, in its order.
    menus: Vec<MenuListing>,
    /// vaht's own menus.
    built_in: Vec<MenuListing>,
    /// The lists an item may generate.
    generators: Vec<MenuChoice>,
    /// The window states an item may toggle.
    toggles: Vec<MenuChoice>,
}

impl MenusModel {
    /// Takes the menus vaht said.
    pub fn read(
        &mut self,
        menus: Vec<MenuListing>,
        built_in: Vec<MenuListing>,
        generators: Vec<MenuChoice>,
        toggles: Vec<MenuChoice>,
    ) {
        self.menus = menus;
        self.built_in = built_in;
        self.generators = generators;
        self.toggles = toggles;
    }

    /// Returns every menu there is, the ones vaht's actions open first, then
    /// the file's, then the other built-in ones.
    #[must_use]
    pub fn rows(&self) -> Vec<MenuRow> {
        let mut names: Vec<&str> = OPENED_BY_ACTIONS
            .into_iter()
            .filter(|name| self.origin(name).is_some())
            .collect();
        let others = self
            .menus
            .iter()
            .chain(&self.built_in)
            .map(|menu| menu.menu.as_str());
        for name in others {
            if !names.contains(&name) {
                names.push(name);
            }
        }
        names
            .into_iter()
            .filter_map(|name| {
                Some(MenuRow {
                    name: name.to_owned(),
                    origin: self.origin(name)?,
                })
            })
            .collect()
    }

    /// Returns where the menu `name` is from, if there is one.
    #[must_use]
    pub fn origin(&self, name: &str) -> Option<Origin> {
        let is_built_in = self.built_in.iter().any(|menu| menu.menu == name);
        if self.menus.iter().any(|menu| menu.menu == name) {
            Some(if is_built_in {
                Origin::Changed
            } else {
                Origin::Own
            })
        } else {
            is_built_in.then_some(Origin::BuiltIn)
        }
    }

    /// Returns the menu `name` as it is in use: the file's, else the
    /// built-in one.
    #[must_use]
    pub fn menu(&self, name: &str) -> Option<&MenuListing> {
        self.menus
            .iter()
            .chain(&self.built_in)
            .find(|menu| menu.menu == name)
    }

    /// Returns the menu `name` as vaht has it built in.
    #[must_use]
    pub fn built_in_menu(&self, name: &str) -> Option<&MenuListing> {
        self.built_in.iter().find(|menu| menu.menu == name)
    }

    /// Returns the names of the built-in menus.
    pub fn built_in_names(&self) -> impl Iterator<Item = &str> {
        self.built_in.iter().map(|menu| menu.menu.as_str())
    }

    /// Returns the names of every menu, for an item that opens one.
    #[must_use]
    pub fn names(&self) -> Vec<&str> {
        self.rows()
            .iter()
            .filter_map(|row| self.menu(&row.name).map(|menu| menu.menu.as_str()))
            .collect()
    }

    /// Returns the lists an item may generate.
    #[must_use]
    pub fn generators(&self) -> &[MenuChoice] {
        &self.generators
    }

    /// Returns the window states an item may toggle.
    #[must_use]
    pub fn toggles(&self) -> &[MenuChoice] {
        &self.toggles
    }

    /// Returns the draft of the menu `name`, to change it.
    #[must_use]
    pub fn draft(&self, name: &str) -> Option<MenuDraft> {
        let origin = self.origin(name)?;
        self.menu(name).map(|menu| MenuDraft::of(menu, origin))
    }

    /// Returns the draft of a menu as it is built in, for the file's menu of
    /// that name to be put back to.
    #[must_use]
    pub fn built_in_draft(&self, name: &str) -> Option<MenuDraft> {
        self.built_in_menu(name)
            .map(|menu| MenuDraft::of(menu, Origin::BuiltIn))
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn listing(name: &str) -> MenuListing {
        MenuListing {
            menu: name.to_owned(),
            title: None,
            items: vec![json!({ "separator": true })],
        }
    }

    fn model() -> MenusModel {
        let mut model = MenusModel::default();
        model.read(
            vec![listing("games"), listing("window")],
            vec![listing("root"), listing("window"), listing("workspace")],
            Vec::new(),
            Vec::new(),
        );
        model
    }

    #[test]
    fn the_menus_the_actions_open_come_first() {
        let rows: Vec<(String, Origin)> = model()
            .rows()
            .into_iter()
            .map(|row| (row.name, row.origin))
            .collect();
        assert_eq!(
            rows,
            [
                ("root".to_owned(), Origin::BuiltIn),
                ("window".to_owned(), Origin::Changed),
                ("workspace".to_owned(), Origin::BuiltIn),
                ("games".to_owned(), Origin::Own),
            ]
        );
    }

    #[test]
    fn the_menu_in_use_is_the_files_else_the_built_in_one() {
        let mut model = model();
        model.menus[1].title = Some("Mine".to_owned());
        assert_eq!(
            model.menu("window").and_then(|menu| menu.title.as_deref()),
            Some("Mine")
        );
        assert_eq!(
            model
                .built_in_menu("window")
                .and_then(|menu| menu.title.as_deref()),
            None
        );
        assert!(model.menu("nope").is_none());
    }
}
