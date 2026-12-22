//! Whether a laptop's lid is closed at start.
//!
//! libinput reports only the flips after it, and ACPI's button files say where
//! the lid is now.

use std::path::Path;

/// Where the kernel's ACPI lid buttons are, one directory each.
const ACPI_LID_DIRECTORY: &str = "/proc/acpi/button/lid";

/// A laptop's lid.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Lid {
    /// The screen can be seen.
    Open,
    /// The lid covers the screen.
    Closed,
}

impl Lid {
    /// Returns the lid's state as the ACPI button file text `text` gives
    /// it (`state:      closed`), if it says.
    fn from_acpi_text(text: &str) -> Option<Self> {
        let (_, state) = text.split_once(':')?;
        match state.trim() {
            "open" => Some(Self::Open),
            "closed" => Some(Self::Closed),
            _ => None,
        }
    }

    /// Returns the state of the lid the kernel reports under `directory`, if
    /// there is one.
    ///
    /// It is from the first button file that says.
    fn read_under(directory: &Path) -> Option<Self> {
        let mut buttons: Vec<_> = std::fs::read_dir(directory)
            .ok()?
            .filter_map(Result::ok)
            .map(|entry| entry.path())
            .collect();
        buttons.sort();
        buttons.iter().find_map(|button| {
            let text = std::fs::read_to_string(button.join("state")).ok()?;
            Self::from_acpi_text(&text)
        })
    }

    /// Returns the state of this machine's lid, if it has one the kernel
    /// reports.
    pub(crate) fn read() -> Option<Self> {
        Self::read_under(Path::new(ACPI_LID_DIRECTORY))
    }

    /// Returns whether the lid covers the screen.
    pub(crate) const fn is_closed(self) -> bool {
        matches!(self, Self::Closed)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_kernels_button_text_is_read() {
        assert_eq!(
            Lid::from_acpi_text("state:      closed\n"),
            Some(Lid::Closed)
        );
        assert_eq!(Lid::from_acpi_text("state:      open\n"), Some(Lid::Open));
        assert_eq!(Lid::from_acpi_text("state: unknown"), None);
        assert_eq!(Lid::from_acpi_text("no colon"), None);
    }

    #[test]
    fn a_machine_without_a_lid_has_none() {
        let empty = std::env::temp_dir().join("vaht-lid-test-missing-directory");
        assert_eq!(Lid::read_under(&empty), None);
    }

    #[test]
    fn the_first_button_that_says_decides() {
        let directory = std::env::temp_dir().join(format!("vaht-lid-test-{}", std::process::id()));
        for (name, text) in [("LID0", "state:      closed\n"), ("LID1", "state: open\n")] {
            let button = directory.join(name);
            std::fs::create_dir_all(&button).expect("a directory in the temporary one");
            std::fs::write(button.join("state"), text).expect("a file in it");
        }
        assert_eq!(Lid::read_under(&directory), Some(Lid::Closed));
        std::fs::remove_dir_all(&directory).expect("the directory just made");
    }
}
