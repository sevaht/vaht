//! What the Menus window shows and decides, without drawing anything.
//!
//! [`MenusModel`] holds the menus vaht said (`menus-read`): the file's, and
//! vaht's own built-in ones. A menu being edited is a [`MenuDraft`]: its name
//! and title and its items, each an [`ItemDraft`] of one [`ItemForm`], which
//! become the edits to send.

mod draft;
mod item;

use vaht_ipc::{MenuAction, MenuChoice, MenuListing, MenuOpening};

pub use draft::{MenuDraft, MenuProblem};
pub use item::{ItemDraft, ItemForm};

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
    /// The actions the file has open it, in place of the menus of their own
    /// names, which a list says.
    pub opened_by: Vec<MenuAction>,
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
    /// The menu each action opens.
    opens: Vec<MenuOpening>,
}

/// What vaht said of the menus.
#[derive(Debug, Clone, Default)]
pub struct MenusSaid {
    /// The menus the file defines.
    pub menus: Vec<MenuListing>,
    /// vaht's own menus.
    pub built_in: Vec<MenuListing>,
    /// The lists an item may generate.
    pub generators: Vec<MenuChoice>,
    /// The window states an item may toggle.
    pub toggles: Vec<MenuChoice>,
    /// The menu each action opens.
    pub opens: Vec<MenuOpening>,
}

impl MenusModel {
    /// Takes the menus vaht said.
    pub fn read(&mut self, said: MenusSaid) {
        self.menus = said.menus;
        self.built_in = said.built_in;
        self.generators = said.generators;
        self.toggles = said.toggles;
        self.opens = said.opens;
    }

    /// Returns the name of the menu `action` opens.
    #[must_use]
    pub fn opened_by(&self, action: MenuAction) -> &str {
        self.opens
            .iter()
            .find(|opening| opening.action == action)
            .map_or(action.name(), |opening| opening.menu.as_str())
    }

    /// Returns whether the file says what `action` opens.
    #[must_use]
    pub fn is_opening_set(&self, action: MenuAction) -> bool {
        self.opens
            .iter()
            .any(|opening| opening.action == action && opening.is_set)
    }

    /// Returns the actions that open the menu `name`.
    #[must_use]
    pub fn actions_opening(&self, name: &str) -> Vec<MenuAction> {
        MenuAction::ALL
            .into_iter()
            .filter(|action| self.opened_by(*action) == name)
            .collect()
    }

    /// Returns every menu there is, the ones vaht's actions open first, then
    /// the file's, then the other built-in ones.
    #[must_use]
    pub fn rows(&self) -> Vec<MenuRow> {
        let mut names: Vec<&str> = Vec::new();
        for action in MenuAction::ALL {
            let name = self.opened_by(action);
            if self.origin(name).is_some() && !names.contains(&name) {
                names.push(name);
            }
        }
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
                    opened_by: self
                        .actions_opening(name)
                        .into_iter()
                        .filter(|action| self.is_opening_set(*action))
                        .collect(),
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

    /// Returns the draft of a menu as it is built in.
    ///
    /// The file's menu of that name can be put back to it.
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
        model.read(MenusSaid {
            menus: vec![listing("games"), listing("window")],
            built_in: vec![listing("root"), listing("window"), listing("workspace")],
            ..MenusSaid::default()
        });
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
    fn a_menu_an_action_is_given_comes_first_and_is_said_to_open() {
        let mut model = model();
        model.opens = MenuAction::ALL
            .map(|action| MenuOpening {
                action,
                menu: if action == MenuAction::Root {
                    "games".to_owned()
                } else {
                    action.name().to_owned()
                },
                is_set: action == MenuAction::Root,
            })
            .to_vec();
        let rows = model.rows();
        assert_eq!(rows[0].name, "games");
        assert_eq!(rows[0].opened_by, [MenuAction::Root]);
        assert_eq!(model.opened_by(MenuAction::Root), "games");
        assert!(model.is_opening_set(MenuAction::Root));
        assert!(!model.is_opening_set(MenuAction::Window));
        assert!(
            model.actions_opening("root").is_empty(),
            "root is no longer opened"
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
