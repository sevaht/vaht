//! Changing what computers are called: this one, and others in the profiles.

use vaht_ipc::{ComputerEdit, ComputerName};

use super::Compositor;
use crate::computer_alias::ComputerAlias;

impl Compositor {
    /// Makes `edit` to what computers are called, and reads the configuration
    /// again, so that what is asked next sees it.
    ///
    /// # Errors
    ///
    /// Returns what is wrong, for a person. Nothing is changed then, unless it
    /// says so.
    pub(crate) fn edit_computer(&mut self, edit: &ComputerEdit) -> Result<(), String> {
        match edit {
            ComputerEdit::Call { name } => Self::call_this_computer(Some(name))?,
            ComputerEdit::CallByHostName {} => Self::call_this_computer(None)?,
            ComputerEdit::Rename { from, to } => return self.rename_computer(from, to),
            ComputerEdit::Remove { name, profiles } => {
                self.check_nothing_is_unsaved()?;
                self.change_profiles(|list| list.remove_computer(name, *profiles))?;
            }
        }
        self.reload_configuration();
        Ok(())
    }

    /// Calls the computer `from` `to` in every profile for it, and here if it is
    /// this one.
    ///
    /// Stopped between the two, this computer uses none of the renamed profiles
    /// until `vaht computer name` is told the new name.
    fn rename_computer(&mut self, from: &ComputerName, to: &ComputerName) -> Result<(), String> {
        self.check_nothing_is_unsaved()?;
        self.change_profiles(|list| list.rename_computer(from, to))?;
        let called = if self.config.outputs.computer().name() == Some(from) {
            Self::call_this_computer(Some(to))
        } else {
            Ok(())
        };
        self.reload_configuration();
        called.map_err(|error| {
            format!(
                "the profiles now say {to}, but this computer could not be called that: {error}; \
                 `vaht computer name` sets it"
            )
        })
    }

    /// Makes `name` this computer's alias, or takes the alias away without one.
    fn call_this_computer(name: Option<&ComputerName>) -> Result<(), String> {
        ComputerAlias::of_user()
            .ok_or_else(|| "there is no state directory to keep an alias in".to_owned())?
            .set(name)
    }
}
