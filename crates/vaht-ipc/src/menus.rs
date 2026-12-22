//! `menus.toml` as the protocol changes it ([`MenuEdit`]) and reads it
//! ([`MenuListing`]).
//!
//! An item is passed as the file writes it, a table such as
//! `{"label": "kitty", "command": "exec kitty"}`; what it means is vaht's to
//! check. Menus are named, as `[menu.<name>]` names them.

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// One change to `menus.toml`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "edit", rename_all = "kebab-case", deny_unknown_fields)]
pub enum MenuEdit {
    /// Adds a menu, or puts a menu in place of the file's own of that name.
    ///
    /// Of a built-in menu, it is how one is changed.
    Set {
        /// The menu's name.
        menu: String,
        /// The title shown above the items; none shows no title.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        title: Option<String>,
        /// The items, top to bottom, each as the file writes it.
        items: Vec<serde_json::Value>,
    },
    /// Removes the file's menu of this name.
    ///
    /// A built-in menu of the name, if there is one, is then the menu.
    Remove {
        /// The menu's name.
        menu: String,
    },
    /// Gives a menu of the file another name, in every item that opens it.
    Rename {
        /// The name it has.
        from: String,
        /// The name it is to have.
        to: String,
    },
    /// Makes an action open the menu `menu` (`[opens]` in the file).
    ///
    /// With no menu, the action opens the menu of its own name again.
    Opens {
        /// The action.
        action: MenuAction,
        /// The menu it is to open; none for its own.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        menu: Option<String>,
    },
    /// Takes away every menu of the file, leaving vaht's built-in ones.
    RestoreBuiltIn {},
}

/// An action that opens a menu, which `[opens]` may give another menu to
/// open.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub enum MenuAction {
    /// `root-menu`.
    Root,
    /// `window-menu`.
    Window,
    /// `workspace-menu`.
    Workspace,
}

impl MenuAction {
    /// Every action.
    pub const ALL: [Self; 3] = [Self::Root, Self::Window, Self::Workspace];

    /// Returns the name the file and the menu of that name use: `root`.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Root => "root",
            Self::Window => "window",
            Self::Workspace => "workspace",
        }
    }

    /// Returns the action as commands name it: `root-menu`.
    #[must_use]
    pub fn command(self) -> String {
        format!("{}-menu", self.name())
    }
}

/// The menu an action opens.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct MenuOpening {
    /// The action.
    pub action: MenuAction,
    /// The menu it opens.
    pub menu: String,
    /// Whether the file says so, rather than it being the menu of the
    /// action's own name.
    pub is_set: bool,
}

/// One menu as the file writes it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct MenuListing {
    /// The menu's name.
    pub menu: String,
    /// The title shown above the items, if it has one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    /// The items, each as the file writes it.
    pub items: Vec<serde_json::Value>,
}

/// A name the file writes in an item, with what the item says without a
/// label of its own.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct MenuChoice {
    /// What the file writes: `window-list`, `shade`.
    pub name: String,
    /// What the item says by default.
    pub label: String,
}

/// What importing a Fluxbox menu file would add, as `vaht import fluxbox-menu
/// --preview` prints it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct MenuImportPreview {
    /// The file read, which may be the default one.
    pub file: String,
    /// The name of the menu the file's top menu becomes.
    pub top: String,
    /// Every menu it makes, the top menu first.
    pub menus: Vec<MenuListing>,
    /// What was not converted, a line each: where, and why.
    pub notes: Vec<String>,
}
