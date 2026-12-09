//! The Wallpaper window: chooses the wallpaper of every output, or of one,
//! and of every workspace, or of one.
//!
//! The wallpapers are `settings.toml`'s `[wallpaper]`; vaht checks each change
//! and runs it at once, as it does for the settings window. [`link`] is the
//! line to vaht, `changes` what an edit of a wallpaper writes, `thumbnails`
//! and `picture` the outputs drawn to scale with their wallpapers, and
//! [`WallpaperApp`] the window.

mod app;
mod changes;
pub mod link;
mod picture;
mod thumbnails;

pub use app::WallpaperApp;
