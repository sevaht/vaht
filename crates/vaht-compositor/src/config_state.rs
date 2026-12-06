//! What the running configuration is made of besides the settings
//! themselves: where it is read from, what was changed in place, the notice
//! that it has problems, and how many were run.

use crate::config::{ConfigSource, SettingOverrides};
use crate::config_banner::ConfigBanner;

/// The parts of configuration that surround the settings in effect.
#[derive(Debug)]
pub(crate) struct ConfigState {
    /// Where the configuration comes from, and when it is read again.
    pub(crate) source: ConfigSource,
    /// Settings changed in place, not yet saved.
    pub(crate) overrides: SettingOverrides,
    /// The red notice that the configuration has problems.
    pub(crate) banner: ConfigBanner,
    /// How many configurations vaht has run, for those following them.
    pub(crate) generation: u64,
}

impl ConfigState {
    /// Returns the state of a first configuration read from `source`, with
    /// `banner` showing its problems, if any.
    pub(crate) fn new(source: ConfigSource, banner: ConfigBanner) -> Self {
        Self {
            source,
            overrides: SettingOverrides::default(),
            banner,
            generation: 0,
        }
    }
}
