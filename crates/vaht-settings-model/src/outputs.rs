//! The Outputs window's decisions: arranging outputs and changing output
//! profiles.

mod arrangement;
mod model;

#[cfg(test)]
mod tests;

pub use arrangement::{ArrangedOutput, Arrangement};
pub use model::{CycleStep, NewSettings, OutputsWindow, REVERT_AFTER_SECONDS};
