//! The Global settings window: a bar to search in, the form, and Save and
//! Revert.
//!
//! Its state decides what is shown and what is sent to vaht;
//! [`SettingsWindow`] is the window in GTK, which draws what the state says
//! and passes the person's changes on.

mod notifications;
mod state;
mod window;

pub use window::SettingsWindow;
