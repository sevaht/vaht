//! The Menus window: the menus `menus.toml` defines and vaht's own, with
//! their items, to add, change, reorder and remove.
//!
//! vaht reads, checks, runs and saves the menus (`menus-read`, `menus-edit`);
//! [`vaht_settings_model::menus`] decides what a menu's fields hold and what
//! they become, and this module draws them ([`app`], with the `editor` of
//! the item picked) and passes them on ([`link`]).

pub mod app;
mod editor;
pub mod link;

pub use app::MenusApp;
