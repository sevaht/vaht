//! The Window rules window: what happens to particular windows when they
//! open.
//!
//! vaht says the rules of a running vaht and checks and applies every change
//! to them; [`vaht_settings_model::rules`] decides what each rule's fields
//! hold and what they become. `state` holds the window's state and decides
//! what each thing asked does, [`RulesWindow`] and its `editor` of one rule
//! show it in GTK, and [`link`] passes it on to vaht.

mod editor;
pub mod link;
mod state;
mod window;

pub use window::RulesWindow;
