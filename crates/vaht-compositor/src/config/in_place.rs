//! What is changed in place: the configuration's files with these on top is
//! what runs, until they are written or dropped.

use super::{BindingChanges, MenuChanges, RuleChanges, SettingOverrides};

/// The changes made and not written, a file's at a time.
#[derive(Debug, Clone, Default)]
pub(crate) struct InPlaceChanges {
    /// To `settings.toml`.
    pub(crate) settings: SettingOverrides,
    /// To `bindings.toml`.
    pub(crate) bindings: BindingChanges,
    /// To `rules.toml`.
    pub(crate) rules: RuleChanges,
    /// To `menus.toml`.
    pub(crate) menus: MenuChanges,
}
