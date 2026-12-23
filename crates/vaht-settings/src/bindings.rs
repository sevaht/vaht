//! The vaht Bindings window: what each key and mouse button does, to
//! search, change, add and remove.
//!
//! vaht reads, checks, runs and saves the bindings (`bindings-read`,
//! `bindings-edit`); the window shows what [`vaht_settings_model::bindings`]
//! decides. [`link`] is the line to vaht, `state` what the window holds and
//! decides, `window` the window, `editor` the fields of the binding being
//! changed and `templates` the window that adds a key mode from a template.

mod editor;
pub mod link;
mod state;
mod templates;
mod window;

pub use window::BindingsWindow;
