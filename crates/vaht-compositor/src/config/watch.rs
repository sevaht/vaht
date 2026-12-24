//! Noticing that a configuration file changed, without polling (02 §2).
//!
//! One inotify instance watches the configuration directory, and its
//! `styles` and `options` directories (and the directories in
//! `options` and `styles`) when there are any, and is registered with the event
//! loop. Directories are watched rather than files, because editors save by
//! writing a new file and renaming it over the old one, which a watch on
//! the old file would never see.
//!
//! A file that is a link to one kept elsewhere (in a repository of dotfiles)
//! is followed: the directory of the file it leads to is watched too, for
//! that file alone. Making or replacing a link starts the watch anew, so it
//! follows the new target.

use std::ffi::{OsStr, OsString};
use std::path::{Path, PathBuf};

use nix::sys::inotify::{AddWatchFlags, InitFlags, Inotify, InotifyEvent, WatchDescriptor};
use smithay::reexports::calloop::generic::Generic;
use smithay::reexports::calloop::{Interest, LoopHandle, Mode, PostAction};

use super::ConfigFile;
use super::library::Library;
use super::options;
use crate::Compositor;
use crate::event_source::{EventSource, read_changes};
use crate::resources::ResourceLedger;

/// What each watch of the inotify instance is of.
#[derive(Debug)]
struct Watched {
    /// The configuration directory's.
    root: WatchDescriptor,
    /// Those of the directories [`ConfigWatch::library_directories`] names.
    libraries: Vec<WatchDescriptor>,
    /// The file each linked file leads to, by the watch of its directory.
    targets: Vec<(WatchDescriptor, OsString)>,
}

/// A watch on the configuration directory; dropping it stops watching.
#[derive(Debug)]
pub(crate) struct ConfigWatch {
    /// The inotify descriptor, registered with the event loop.
    _source: EventSource<Compositor>,
}

impl ConfigWatch {
    /// What happens to a file that may change the configuration.
    ///
    /// It is written, renamed into or out of the directory, created or
    /// deleted.
    const EVENTS: AddWatchFlags = AddWatchFlags::IN_CLOSE_WRITE
        .union(AddWatchFlags::IN_MOVED_TO)
        .union(AddWatchFlags::IN_MOVED_FROM)
        .union(AddWatchFlags::IN_CREATE)
        .union(AddWatchFlags::IN_DELETE)
        .union(AddWatchFlags::IN_DELETE_SELF)
        .union(AddWatchFlags::IN_MOVE_SELF);

    /// Starts watching `directory`; the compositor hears of every change to
    /// a configuration file in it.
    ///
    /// # Errors
    ///
    /// Returns an error if the directory cannot be watched, for example
    /// because it does not exist.
    pub(crate) fn start(
        handle: &LoopHandle<'static, Compositor>,
        ledger: &ResourceLedger,
        directory: &Path,
    ) -> Result<Self, WatchError> {
        let inotify = Inotify::init(InitFlags::IN_NONBLOCK | InitFlags::IN_CLOEXEC)
            .map_err(WatchError::Create)?;
        let root = inotify
            .add_watch(directory, Self::EVENTS)
            .map_err(WatchError::Watch)?;
        let library_directories = Self::library_directories(directory);
        let libraries = library_directories
            .iter()
            .filter_map(|path| inotify.add_watch(path, Self::EVENTS).ok())
            .collect();
        // A target whose directory cannot be watched is not followed.
        let targets = Self::link_targets(directory, &library_directories)
            .iter()
            .filter_map(|target| {
                let watch = inotify.add_watch(target.parent()?, Self::EVENTS).ok()?;
                Some((watch, target.file_name()?.to_owned()))
            })
            .collect();
        let watched = Watched {
            root,
            libraries,
            targets,
        };
        let source = EventSource::insert(
            handle,
            ledger,
            Generic::new(inotify, Interest::READ, Mode::Level),
            move |_, inotify, compositor| {
                let events = read_changes(inotify, "configuration");
                if let Some(must_rewatch) = Self::change_in(&events, &watched) {
                    compositor.config_state.source.note_change(
                        must_rewatch,
                        &compositor.loop_handle,
                        &compositor.ledger,
                    );
                }
                Ok(PostAction::Continue)
            },
        )
        .map_err(|error| WatchError::Register(error.error))?;
        Ok(Self { _source: source })
    }

    /// Returns the directories watched besides `directory` itself.
    ///
    /// They are the directory of styles, the options' (a directory of
    /// choices for each option), and every directory in either: a style
    /// keeps the choice files it names in one. A directory not made yet is
    /// left out; making it is a change like any other, and the reload that
    /// follows watches it.
    fn library_directories(directory: &Path) -> Vec<PathBuf> {
        let options = directory.join(options::DIRECTORY);
        let mut watched: Vec<PathBuf> = Library::ALL
            .iter()
            .map(|library| directory.join(library.directory))
            .collect();
        watched.push(options.clone());
        for parent in [options, directory.join(Library::STYLES.directory)] {
            watched.extend(
                std::fs::read_dir(parent)
                    .into_iter()
                    .flatten()
                    .flatten()
                    .map(|entry| entry.path())
                    .filter(|path| path.is_dir()),
            );
        }
        watched
    }

    /// Returns the files that the configuration files in `directory`, and
    /// the library files in `libraries`, lead to, for those that are links.
    fn link_targets(directory: &Path, libraries: &[PathBuf]) -> Vec<PathBuf> {
        let files_in = |directory: &Path, is_wanted: &dyn Fn(&Path) -> bool| {
            std::fs::read_dir(directory)
                .into_iter()
                .flatten()
                .flatten()
                .map(|entry| entry.path())
                .filter(|path| is_wanted(path))
                .collect::<Vec<_>>()
        };
        let is_config_file = |path: &Path| path.file_name().is_some_and(ConfigFile::is_named);
        let is_library_file = |path: &Path| path.extension() == Some("toml".as_ref());
        files_in(directory, &is_config_file)
            .into_iter()
            .chain(
                libraries
                    .iter()
                    .flat_map(|library| files_in(library, &is_library_file)),
            )
            .filter(|path| {
                std::fs::symlink_metadata(path).is_ok_and(|metadata| metadata.is_symlink())
            })
            .filter_map(|link| std::fs::canonicalize(link).ok())
            .collect()
    }

    /// Returns what `events` mean to the watches `watched`: none if no
    /// configuration file changed, else whether the directories must be
    /// watched anew (the directory itself, or one of the libraries, came or
    /// went, or a link was made or replaced).
    fn change_in(events: &[InotifyEvent], watched: &Watched) -> Option<bool> {
        let Watched {
            root,
            libraries,
            targets,
        } = watched;
        let directory_gone = events.iter().any(|event| {
            event
                .mask
                .intersects(AddWatchFlags::IN_DELETE_SELF | AddWatchFlags::IN_MOVE_SELF)
        });
        let is_library = |name: Option<&OsStr>| {
            Library::ALL
                .iter()
                .map(|library| library.directory)
                .chain([options::DIRECTORY])
                .any(|directory| name == Some(directory.as_ref()))
        };
        let is_target = |event: &InotifyEvent| {
            targets
                .iter()
                .any(|(watch, target)| *watch == event.wd && event.name.as_deref() == Some(target))
        };
        let file_changed = events.iter().any(|event| {
            let name = event.name.as_deref();
            if is_target(event) {
                true
            } else if libraries.contains(&event.wd) {
                // A file of the library, or a directory in one (a new
                // option's, or a style's own).
                event.mask.contains(AddWatchFlags::IN_ISDIR)
                    || name.is_some_and(|name| Path::new(name).extension() == Some("toml".as_ref()))
            } else if event.wd == *root {
                is_library(name) || name.is_some_and(ConfigFile::is_named)
            } else {
                // Another file beside a link's target.
                false
            }
        });
        let libraries_moved = events.iter().any(|event| {
            if libraries.contains(&event.wd) {
                event.mask.contains(AddWatchFlags::IN_ISDIR)
            } else {
                event.wd == *root && is_library(event.name.as_deref())
            }
        });
        // A link is made where it is, and replaced the same way; a file
        // saved by renaming over the old looks so too, and costs a new
        // watch only.
        let link_made = events.iter().any(|event| {
            event
                .mask
                .intersects(AddWatchFlags::IN_CREATE | AddWatchFlags::IN_MOVED_TO)
                && (event.wd == *root || libraries.contains(&event.wd))
                && !event.mask.contains(AddWatchFlags::IN_ISDIR)
        });
        (directory_gone || file_changed).then_some(directory_gone || libraries_moved || link_made)
    }
}

/// Why the configuration directory cannot be watched.
#[derive(Debug, thiserror::Error)]
pub(crate) enum WatchError {
    /// No inotify instance could be created.
    #[error("could not create an inotify instance")]
    Create(#[source] nix::Error),
    /// The directory could not be watched.
    #[error("could not watch the directory")]
    Watch(#[source] nix::Error),
    /// The watch could not be registered with the event loop.
    #[error("could not register the watch with the event loop")]
    Register(#[source] calloop::Error),
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_libraries_and_each_directory_in_them_are_watched() {
        let directory =
            tempfile::tempdir().expect("the system's temporary directory takes new directories");
        let root = directory.path();
        for made in ["styles/mine", "options/scheme"] {
            std::fs::create_dir_all(root.join(made))
                .expect("a test's temporary directory takes directories");
        }
        std::fs::write(root.join("styles/plain.toml"), "")
            .expect("a test's temporary directory takes files");
        let mut watched = ConfigWatch::library_directories(root);
        watched.sort();
        let expected: Vec<PathBuf> = ["options", "options/scheme", "styles", "styles/mine"]
            .iter()
            .map(|path| root.join(path))
            .collect();
        assert_eq!(watched, expected);
    }

    #[test]
    fn linked_configuration_and_library_files_lead_to_their_targets() {
        let directory =
            tempfile::tempdir().expect("the system's temporary directory takes new directories");
        let root = directory.path();
        let kept = root.join("dotfiles");
        std::fs::create_dir_all(root.join("styles"))
            .expect("a test's temporary directory takes directories");
        std::fs::create_dir(&kept).expect("a test's temporary directory takes directories");
        for name in ["settings.toml", "mine.toml"] {
            std::fs::write(kept.join(name), "").expect("a test's temporary directory takes files");
        }
        let link = |target: &str, link: &str| {
            std::os::unix::fs::symlink(kept.join(target), root.join(link))
                .expect("a test's temporary directory takes links");
        };
        link("settings.toml", "settings.toml");
        link("mine.toml", "styles/mine.toml");
        std::fs::write(root.join("bindings.toml"), "")
            .expect("a test's temporary directory takes files");
        let libraries = ConfigWatch::library_directories(root);
        let mut targets = ConfigWatch::link_targets(root, &libraries);
        targets.sort();
        let kept = std::fs::canonicalize(&kept).expect("the directory is there");
        assert_eq!(
            targets,
            [kept.join("mine.toml"), kept.join("settings.toml")]
        );
    }
}
