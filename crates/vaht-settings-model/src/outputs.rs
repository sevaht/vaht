//! The Outputs window's decisions: arranging monitors and changing output
//! profiles.

mod arrangement;
mod model;

#[cfg(test)]
mod tests;

pub use arrangement::{Arrangement, Monitor};
pub use model::{CycleStep, NewSettings, OutputsWindow, REVERT_AFTER_SECONDS};
