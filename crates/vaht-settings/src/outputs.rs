//! The Output settings window.
//!
//! It arranges the outputs of a running vaht, chooses their wallpapers, and
//! manages its output profiles and their audio.
//!
//! [`vaht_settings_model::outputs`] decides; [`OutputsApp`] draws it,
//! `canvas` being the picture of the outputs, `thumbnails` their wallpapers
//! painted small, and [`link`] the line to vaht and the sound server.

mod app;
mod canvas;
pub mod link;
mod thumbnails;

pub use app::OutputsApp;
