//! The vaht Bindings window: what each key and mouse button does, to
//! search, change, add and remove.
//!
//! vaht reads, checks, runs and saves the bindings (`bindings-read`,
//! `bindings-edit`); the window draws what [`vaht_settings_model::bindings`]
//! decides. [`link`] is the line to vaht, [`app`] the window and `editor`
//! the fields of the binding being changed.

pub mod app;
mod editor;
pub mod link;
mod template_window;

pub use app::BindingsApp;
