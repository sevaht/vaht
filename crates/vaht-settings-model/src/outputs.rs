//! The Outputs window's decisions: arranging outputs and changing output
//! profiles.

mod arrangement;
mod model;
mod profile_layout;
pub mod scoped;
pub mod summary;
pub mod wallpaper_changes;

#[cfg(test)]
mod tests;

pub use arrangement::{ArrangedOutput, Arrangement};
pub use model::{
    AutoApply, CycleStep, NewSettings, OutputsWindow, Outranking, OwnWallpaper,
    REVERT_AFTER_SECONDS, Saving, Unsaved, WallpaperTarget,
};
pub use profile_layout::ProfileArrangement;
