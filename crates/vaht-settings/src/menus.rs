//! The Menus window: the menus `menus.toml` defines and vaht's own, with
//! their items, to add, change, reorder and remove.
//!
//! vaht reads, checks, runs and saves the menus (`menus-read`, `menus-edit`);
//! [`vaht_settings_model::menus`] decides what a menu's fields hold and what
//! they become. Here `state` holds what the window decides, and the GTK
//! window shows it: the menu opened (`editor`), the item picked (`item`) and
//! the import of a Fluxbox menu file (`import`), which [`link`] passes on to
//! vaht.

mod editor;
mod import;
mod item;
pub mod link;
mod state;
mod window;

pub use window::MenusWindow;
