//! The Displays window: arranges the monitors of a running vaht and manages
//! its output profiles and their audio.
//!
//! [`vaht_settings_model::displays`] decides; [`DisplaysApp`] draws it,
//! [`canvas`] being the picture of the monitors and [`link`] the line to vaht
//! and the sound server.

mod app;
mod canvas;
pub mod link;

pub use app::DisplaysApp;
