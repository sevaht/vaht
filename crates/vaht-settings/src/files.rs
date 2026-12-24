//! Writing the text files the windows make or change.

use std::fs;
use std::path::Path;

use anyhow::Context as _;
use gtk::gio;
use gtk::prelude::*;

/// Writes `text` to `path`, making its directory: in full or not at all.
///
/// GIO writes a file beside it and renames it over the old one, so a crash
/// part way through leaves the old file whole. A link is followed, so a file
/// kept elsewhere (in a repository of one's own files, say) is the one
/// changed, and the file keeps its permissions.
///
/// # Errors
///
/// Returns why the directory or the file cannot be written.
pub(crate) fn replace(path: &Path, text: &str) -> anyhow::Result<()> {
    if let Some(directory) = path.parent() {
        fs::create_dir_all(directory)
            .with_context(|| format!("cannot make {}", directory.display()))?;
    }
    gio::File::for_path(path)
        .replace_contents(
            text.as_bytes(),
            None,
            false,
            gio::FileCreateFlags::NONE,
            None::<&gio::Cancellable>,
        )
        .with_context(|| format!("cannot write {}", path.display()))?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::os::unix::fs::PermissionsExt as _;

    use tempfile::TempDir;

    use super::*;

    #[test]
    fn a_new_file_is_made_in_a_new_directory() {
        let root = TempDir::new().expect("the system's temporary directory takes new directories");
        let path = root.path().join("mako/config");
        replace(&path, "font=Sans 10\n").expect("a test's temporary directory takes files");
        assert_eq!(
            fs::read_to_string(&path).expect("the file was written before it is read"),
            "font=Sans 10\n"
        );
    }

    #[test]
    fn a_file_keeps_its_permissions() {
        let root = TempDir::new().expect("the system's temporary directory takes new directories");
        let path = root.path().join("config");
        fs::write(&path, "old").expect("a test's temporary directory takes files");
        fs::set_permissions(&path, fs::Permissions::from_mode(0o600))
            .expect("the test owns the file it changes");
        replace(&path, "new").expect("a test's temporary directory takes files");
        assert_eq!(
            fs::read_to_string(&path).expect("the file was written before it is read"),
            "new"
        );
        let mode = fs::metadata(&path)
            .expect("the file was made before it is looked at")
            .permissions()
            .mode();
        assert_eq!(mode & 0o777, 0o600);
    }

    #[test]
    fn a_linked_file_is_changed_where_it_is_kept() {
        let root = TempDir::new().expect("the system's temporary directory takes new directories");
        let kept = root.path().join("dotfiles-config");
        fs::write(&kept, "old").expect("a test's temporary directory takes files");
        let link = root.path().join("config");
        std::os::unix::fs::symlink(&kept, &link).expect("a test's temporary directory takes links");
        replace(&link, "new").expect("a test's temporary directory takes files");
        assert!(
            fs::symlink_metadata(&link)
                .expect("the link was made before it is looked at")
                .is_symlink()
        );
        assert_eq!(
            fs::read_to_string(&kept).expect("the file was written before it is read"),
            "new"
        );
    }
}
