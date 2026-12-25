//! The GTK themes a GTK 4 program can be drawn in, found where GTK finds them.
//!
//! GTK 4 looks for a theme named `<name>` in `themes/<name>` of the user's
//! data directory, in `~/.themes/<name>`, and in `themes/<name>` of each of the
//! system's data directories, and takes one that has a `gtk-4.<minor>`
//! directory holding a `gtk.css`. A theme made for GTK 2 or 3 alone (the
//! `/usr/share/themes` most packages install) does nothing in GTK 4. GTK's
//! own themes are built in, and answer to the names [`BUILT_IN`] lists.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

/// The names GTK 4's built-in themes answer to.
pub(crate) const BUILT_IN: [&str; 4] = [
    "Adwaita",
    "Adwaita-dark",
    "HighContrast",
    "HighContrastInverse",
];

/// Returns the name of every GTK theme GTK 4 can draw in, sorted.
pub(crate) fn installed() -> Vec<String> {
    let directories = [
        gtk::glib::user_data_dir().join("themes"),
        gtk::glib::home_dir().join(".themes"),
    ]
    .into_iter()
    .chain(
        gtk::glib::system_data_dirs()
            .into_iter()
            .map(|directory| directory.join("themes")),
    )
    .collect::<Vec<PathBuf>>();
    names_in(&directories)
}

/// Returns the built-in themes' names and those of the themes for GTK 4 in
/// `directories`, sorted, each once.
fn names_in(directories: &[PathBuf]) -> Vec<String> {
    let found = directories
        .iter()
        .flat_map(|directory| std::fs::read_dir(directory).into_iter().flatten().flatten())
        .map(|entry| entry.path())
        .filter(|theme| is_for_gtk_4(theme))
        .filter_map(|theme| Some(theme.file_name()?.to_str()?.to_owned()));
    BUILT_IN
        .iter()
        .map(|&name| name.to_owned())
        .chain(found)
        .collect::<BTreeSet<String>>()
        .into_iter()
        .collect()
}

/// Returns whether the theme directory `theme` has a stylesheet for GTK 4.
fn is_for_gtk_4(theme: &Path) -> bool {
    std::fs::read_dir(theme)
        .into_iter()
        .flatten()
        .flatten()
        .any(|entry| {
            let name = entry.file_name();
            let is_versioned = name
                .to_str()
                .and_then(|name| name.strip_prefix("gtk-4."))
                .is_some_and(|minor| minor.parse::<u32>().is_ok());
            is_versioned && entry.path().join("gtk.css").is_file()
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Makes `files` (paths and contents) under `root`.
    fn make(root: &Path, files: &[&str]) {
        for file in files {
            let path = root.join(file);
            std::fs::create_dir_all(path.parent().expect("a test's file is in a directory"))
                .expect("a temporary directory takes directories");
            std::fs::write(path, "").expect("a temporary directory takes files");
        }
    }

    #[test]
    fn a_theme_with_a_stylesheet_for_gtk_4_is_listed_with_the_built_in_ones() {
        let user = tempfile::tempdir().expect("a temporary directory can be made");
        let system = tempfile::tempdir().expect("a temporary directory can be made");
        make(
            user.path(),
            &[
                "Orchis/gtk-4.0/gtk.css",
                "Orchis/gtk-3.0/gtk.css",
                "Newer/gtk-4.12/gtk.css",
            ],
        );
        make(
            system.path(),
            &[
                "Orchis/gtk-4.0/gtk.css",
                "Raleigh/gtk-2.0/gtkrc",
                "Emacs/gtk-3.0/gtk-keys.css",
                "Empty/gtk-4.0/thumbnail.png",
                "Odd/gtk-4.x/gtk.css",
            ],
        );
        let names = names_in(&[
            user.path().to_owned(),
            system.path().to_owned(),
            PathBuf::from("/a/directory/that/is/not/there"),
        ]);
        assert_eq!(
            names,
            [
                "Adwaita",
                "Adwaita-dark",
                "HighContrast",
                "HighContrastInverse",
                "Newer",
                "Orchis"
            ]
        );
    }
}
