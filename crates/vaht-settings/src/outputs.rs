//! The Output settings window.
//!
//! It arranges the outputs of a running vaht, chooses their wallpapers, and
//! manages its output profiles and their audio.
//!
//! [`vaht_settings_model::outputs`] decides much of it, and `state` the
//! rest; [`OutputsWindow`] shows it, `picture` being the picture of the
//! outputs (its geometry in `canvas`), `thumbnails` their wallpapers painted
//! small, and [`link`] the line to vaht and the sound server.

mod canvas;
pub mod link;
mod picture;
mod state;
mod thumbnails;
mod window;

pub use window::OutputsWindow;
