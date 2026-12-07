//! The Displays window's decisions: arranging monitors and changing output
//! profiles.

mod arrangement;
mod model;

#[cfg(test)]
mod tests;

pub use arrangement::{Arrangement, Monitor};
pub use model::{CycleStep, Displays, REVERT_AFTER_SECONDS};
