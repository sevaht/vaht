//! vaht's own windows, in GTK: clients of a running vaht that edit its
//! configuration.
//!
//! The windows hold no configuration logic. vaht describes its settings
//! (`vaht config schema`), says what they are now, checks every change and
//! runs it at once; this crate draws what [`vaht_settings_model`] decides and
//! passes the person's changes on. [`link`] is the Global settings window's
//! line to vaht and [`settings`] that window; [`outputs`] is the window for
//! outputs, their wallpapers and their profiles, [`bindings`] the one for
//! keys and mouse buttons, [`menus`] the one for menus, [`rules`] the one for
//! window rules, and [`dialog`] the run, command and title dialogs.

mod appearance;
pub mod bindings;
mod color_preference;
mod connection;
pub mod dialog;
mod dunst;
mod editing;
pub mod entry;
mod files;
mod font_picker;
mod gtk_themes;
pub mod link;
mod mako;
pub mod menus;
mod notification_appearance;
mod ordered_list;
pub mod outputs;
pub mod rules;
mod setting_control;
pub mod settings;
mod toolkit;
mod widgets;
