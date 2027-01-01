//! The Output settings window's decisions: arranging outputs and changing output
//! profiles.

mod arrangement;
mod edit_value;
pub mod interface_variant_changes;
pub mod look_changes;
mod model;
mod profile_layout;
pub mod scoped;
pub mod style_option_lists;
pub mod style_variant_changes;
pub mod summary;
pub mod taskbar_buttons;
pub mod variants;
pub mod wallpaper_changes;

#[cfg(test)]
mod tests;

pub use arrangement::{ArrangedOutput, Arrangement, OutputArrangement};
pub use model::{
    AutoApply, Carry, ChangeTarget, CycleStep, NewSettings, OutlineNow, OutputsWindow, Outranking,
    Part, REVERT_AFTER_SECONDS, Reverting, Saving, SavingSettings, SettingsNow, Unsaved,
    VariantsNow,
};
pub use profile_layout::ProfileArrangement;
