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

/// Returns `path` as a setting writes a file, so that [`file_path`] finds it
/// from `directory`, on another computer too.
///
/// One in `directory` is written from there, by whichever name either is
/// reached: the directory may be a link into a repository of dotfiles. Any other
/// under the home directory is `~/` and the rest.
#[must_use]
pub fn as_written(path: &Path, directory: &Path) -> String {
    let within = |path: &Path, directory: &Path| {
        path.strip_prefix(directory)
            .ok()
            .map(|rest| rest.display().to_string())
    };
    let within_by_any_name = || {
        let [path, directory] = [path, directory].map(std::fs::canonicalize);
        within(&path.ok()?, &directory.ok()?)
    };
    if let Some(rest) = within(path, directory).or_else(within_by_any_name) {
        return rest;
    }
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
        let directory = home.join(".config/vaht");
        assert_eq!(
            as_written(&home.join("Pictures/sky.png"), &directory),
            "~/Pictures/sky.png"
        );
        assert_eq!(
            as_written(Path::new("/srv/sky.png"), &directory),
            "/srv/sky.png"
        );
    }

    #[test]
    fn a_file_in_the_directory_is_written_from_there_though_it_is_a_link() {
        let place = tempfile::tempdir().expect("the system takes temporary directories");
        let kept = place.path().join("dotfiles");
        std::fs::create_dir_all(kept.join("wallpapers")).expect("directories can be made");
        std::fs::write(kept.join("wallpapers/sky.png"), "").expect("files can be made");
        let linked = place.path().join("vaht");
        std::os::unix::fs::symlink(&kept, &linked).expect("links can be made");
        for named in [&linked, &kept] {
            let written = as_written(&named.join("wallpapers/sky.png"), &linked);
            assert_eq!(written, "wallpapers/sky.png", "picked in {named:?}");
            let found = file_path(&written, &linked).expect("it needs no home");
            assert!(found.exists(), "{found:?}");
        }
    }
}
