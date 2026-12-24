//! Where the user's files are: the home directory and the XDG base
//! directories.
//!
//! Every vaht crate finds them here, so the rule for where files live is in
//! one place (RUST.md's platform directories).

use std::path::{Path, PathBuf};

/// The name vaht's own directories have under each base directory
/// (`~/.config/vaht`, `~/.local/state/vaht`).
pub const PROGRAM: &str = "vaht";

/// Returns the user's home directory: `HOME`, else the password database's.
#[must_use]
pub fn home() -> Option<PathBuf> {
    std::env::home_dir().filter(|home| !home.as_os_str().is_empty())
}

/// Returns the XDG base directories, as the environment gives them now.
///
/// A variable that is unset, empty or relative is replaced by the
/// specification's default.
#[must_use]
pub fn base_directories() -> xdg::BaseDirectories {
    xdg::BaseDirectories::new()
}

/// Returns the XDG base directories with vaht's own under each, as
/// [`base_directories`] finds them.
#[must_use]
pub fn vaht_directories() -> xdg::BaseDirectories {
    xdg::BaseDirectories::with_prefix(PROGRAM)
}

/// Returns `XDG_RUNTIME_DIR`, the user's runtime directory, if it is set
/// and absolute.
///
/// It is taken as given: a test's vaht runs in a temporary directory.
#[must_use]
pub fn runtime_directory() -> Option<PathBuf> {
    std::env::var_os("XDG_RUNTIME_DIR")
        .map(PathBuf::from)
        .filter(|directory| directory.is_absolute())
}

/// Returns the file a setting or file names as `path`.
///
/// `~/` starts at the home directory, a relative path at `directory`, and
/// an absolute one is as written. None for `~/` without a home.
#[must_use]
pub fn file_path(path: &str, directory: &Path) -> Option<PathBuf> {
    match path.strip_prefix("~/") {
        Some(rest) => Some(home()?.join(rest)),
        None => Some(directory.join(path)),
    }
}

/// Returns `path` as a setting writes a file: under the home directory, as
/// `~/` and the rest.
#[must_use]
pub fn as_written(path: &Path) -> String {
    home()
        .and_then(|home| path.strip_prefix(home).ok().map(Path::to_path_buf))
        .map_or_else(
            || path.display().to_string(),
            |rest| format!("~/{}", rest.display()),
        )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_file_is_from_home_from_the_directory_or_as_written() {
        let directory = Path::new("/etc/vaht");
        let home = home().expect("the tests run with a home directory");
        assert_eq!(
            file_path("~/sky.png", directory),
            Some(home.join("sky.png"))
        );
        assert_eq!(
            file_path("sky.png", directory),
            Some(PathBuf::from("/etc/vaht/sky.png"))
        );
        assert_eq!(
            file_path("/srv/sky.png", directory),
            Some(PathBuf::from("/srv/sky.png"))
        );
    }

    #[test]
    fn a_file_under_home_is_written_from_the_tilde() {
        let home = home().expect("the tests run with a home directory");
        assert_eq!(
            as_written(&home.join("Pictures/sky.png")),
            "~/Pictures/sky.png"
        );
        assert_eq!(as_written(Path::new("/srv/sky.png")), "/srv/sky.png");
    }
}
