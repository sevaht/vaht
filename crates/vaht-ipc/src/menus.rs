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
    /// Adds a menu, or puts a menu in place of the file's own of that name:
    /// of a built-in menu, it is how one is changed.
    Set {
        /// The menu's name.
        menu: String,
        /// The title shown above the items; none shows no title.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        title: Option<String>,
        /// The items, top to bottom, each as the file writes it.
        items: Vec<serde_json::Value>,
    },
    /// Removes the file's menu of this name; a built-in menu of the name, if
    /// there is one, is then the menu.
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
    /// Takes away every menu of the file, leaving vaht's built-in ones.
    RestoreBuiltIn {},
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
