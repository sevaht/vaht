//! Noticing that one file changed, without polling.
//!
//! A [`FileWatch`] watches the directory of its file rather than the file,
//! because editors save by writing a new file and renaming it over the old
//! one, which a watch on the old file would never see; a file not made yet is
//! noticed when it is.
//!
//! A file that is a link to one kept elsewhere (in a repository of dotfiles)
//! is followed: the directory of the file it leads to is watched too, for that
//! file alone. Making, replacing or removing the link follows its new target.

use std::ffi::OsString;
use std::path::{Path, PathBuf};

use nix::sys::inotify::{AddWatchFlags, InitFlags, Inotify, InotifyEvent, WatchDescriptor};
use smithay::reexports::calloop::generic::Generic;
use smithay::reexports::calloop::{Interest, LoopHandle, Mode, PostAction};

use crate::event_source::{EventSource, read_changes};
use crate::resources::ResourceLedger;

/// What happens to a file that changes it: written, renamed into or out of
/// its directory, created (a link made) or deleted.
const EVENTS: AddWatchFlags = AddWatchFlags::IN_CLOSE_WRITE
    .union(AddWatchFlags::IN_MOVED_TO)
    .union(AddWatchFlags::IN_MOVED_FROM)
    .union(AddWatchFlags::IN_CREATE)
    .union(AddWatchFlags::IN_DELETE);

/// A watch on one file; dropping it stops watching.
#[derive(Debug)]
pub(crate) struct FileWatch<State: 'static> {
    /// The file watched.
    path: PathBuf,
    /// The inotify descriptor, registered with the event loop.
    _source: EventSource<State>,
}

/// One file watched by its directory's watch.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Watched {
    /// The watch of the file's directory.
    directory: WatchDescriptor,
    /// The file's name in it.
    name: OsString,
}

impl Watched {
    /// Returns whether `event` is about this file.
    fn is_about(&self, event: &InotifyEvent) -> bool {
        event.wd == self.directory && event.name.as_deref() == Some(self.name.as_os_str())
    }
}

impl<State: 'static> FileWatch<State> {
    /// Starts watching the file at `path`, called `what` in the log; whenever
    /// it, or the file it is a link to, changes, `on_change` is called.
    ///
    /// # Errors
    ///
    /// Returns an error if no inotify instance can be made or registered, or
    /// if the file's directory cannot be watched (it does not exist).
    pub(crate) fn start(
        handle: &LoopHandle<'static, State>,
        ledger: &ResourceLedger,
        path: &Path,
        what: &'static str,
        mut on_change: impl FnMut(&mut State) + 'static,
    ) -> Result<Self, FileWatchError> {
        let (Some(directory), Some(name)) = (path.parent(), path.file_name()) else {
            return Err(FileWatchError::NotAFile(path.to_owned()));
        };
        let inotify = Inotify::init(InitFlags::IN_NONBLOCK | InitFlags::IN_CLOEXEC)
            .map_err(FileWatchError::Create)?;
        let file = Watched {
            directory: inotify
                .add_watch(directory, EVENTS)
                .map_err(FileWatchError::Watch)?,
            name: name.to_owned(),
        };
        let watched_path = path.to_owned();
        let path = path.to_owned();
        let mut target = Self::watch_target(&inotify, &path, &file, None);
        let source = EventSource::insert(
            handle,
            ledger,
            Generic::new(inotify, Interest::READ, Mode::Level),
            move |_, inotify, state| {
                let events = read_changes(inotify, what);
                let file_changed = events.iter().any(|event| file.is_about(event));
                let target_changed = target
                    .as_ref()
                    .is_some_and(|target| events.iter().any(|event| target.is_about(event)));
                if file_changed {
                    // The link may have been made, replaced or removed.
                    target = Self::watch_target(inotify, &path, &file, target.take());
                }
                if file_changed || target_changed {
                    on_change(state);
                }
                Ok(PostAction::Continue)
            },
        )
        .map_err(|error| FileWatchError::Register(error.error))?;
        Ok(Self {
            path: watched_path,
            _source: source,
        })
    }

    /// Returns the file watched.
    pub(crate) fn path(&self) -> &Path {
        &self.path
    }

    /// Watches the file the link at `path` leads to, if it is one, in place
    /// of `before`, the target watched until now.
    ///
    /// Returns the target watched; none if `path` is no link, its target is
    /// beside it (the file's own watch sees it), or its target's directory
    /// cannot be watched.
    fn watch_target(
        inotify: &Inotify,
        path: &Path,
        file: &Watched,
        before: Option<Watched>,
    ) -> Option<Watched> {
        // Inotify gives one watch to a directory however often it is added;
        // the file's own is kept.
        if let Some(before) = before
            && before.directory != file.directory
        {
            // A directory removed since has lost its watch already.
            let _ = inotify.rm_watch(before.directory);
        }
        let is_link = std::fs::symlink_metadata(path).is_ok_and(|metadata| metadata.is_symlink());
        if !is_link {
            return None;
        }
        let target = std::fs::canonicalize(path).ok()?;
        let directory = inotify.add_watch(target.parent()?, EVENTS).ok()?;
        let target = Watched {
            directory,
            name: target.file_name()?.to_owned(),
        };
        (target != *file).then_some(target)
    }
}

/// Why a file cannot be watched.
#[derive(Debug, thiserror::Error)]
pub(crate) enum FileWatchError {
    /// The path names no file in a directory.
    #[error("{} names no file in a directory", .0.display())]
    NotAFile(PathBuf),
    /// No inotify instance could be created.
    #[error("could not create an inotify instance")]
    Create(#[source] nix::Error),
    /// The file's directory could not be watched.
    #[error("could not watch the file's directory")]
    Watch(#[source] nix::Error),
    /// The watch could not be registered with the event loop.
    #[error("could not register the watch with the event loop")]
    Register(#[source] calloop::Error),
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;
    use std::rc::Rc;
    use std::time::Duration;

    use calloop::EventLoop;

    use super::*;

    /// How long one dispatch waits for a change to be heard.
    const WAIT: Duration = Duration::from_millis(200);

    /// A loop watching `path`, and how many changes it has heard.
    struct Probe {
        /// The loop the watch is registered with.
        event_loop: EventLoop<'static, Rc<Cell<u32>>>,
        /// The changes heard.
        heard: Rc<Cell<u32>>,
        /// The watch under test.
        _watch: FileWatch<Rc<Cell<u32>>>,
    }

    impl Probe {
        /// Starts watching `path`.
        fn watching(path: &Path) -> Self {
            let event_loop = EventLoop::try_new().expect("an event loop can be made");
            let watch = FileWatch::start(
                &event_loop.handle(),
                &ResourceLedger::new(),
                path,
                "a test file",
                |heard: &mut Rc<Cell<u32>>| heard.set(heard.get() + 1),
            )
            .expect("a temporary directory can be watched");
            Self {
                event_loop,
                heard: Rc::new(Cell::new(0)),
                _watch: watch,
            }
        }

        /// Returns how many changes were heard by now, and starts counting
        /// anew.
        fn heard(&mut self) -> u32 {
            let mut heard = Rc::clone(&self.heard);
            self.event_loop
                .dispatch(WAIT, &mut heard)
                .expect("the loop dispatches");
            self.heard.replace(0)
        }
    }

    /// Writes `text` to `path` as an editor saves: a new file renamed over it.
    fn save(path: &Path, text: &str) {
        let new = path.with_extension("new");
        std::fs::write(&new, text).expect("a temporary directory takes files");
        std::fs::rename(&new, path).expect("a temporary file can be renamed");
    }

    #[test]
    fn a_file_saved_made_or_removed_is_heard_and_one_beside_it_is_not() {
        let directory = tempfile::tempdir().expect("a temporary directory can be made");
        let path = directory.path().join("watched");
        let mut probe = Probe::watching(&path);
        save(&path, "made");
        assert!(probe.heard() >= 1, "a file made is heard");
        std::fs::write(&path, "written in place").expect("the file can be written");
        assert!(probe.heard() >= 1, "a file written in place is heard");
        std::fs::write(directory.path().join("other"), "beside").expect("a file can be made");
        assert_eq!(probe.heard(), 0, "another file is not heard");
        std::fs::remove_file(&path).expect("the file can be removed");
        assert!(probe.heard() >= 1, "a file removed is heard");
    }

    #[test]
    fn a_link_is_followed_to_its_target_and_to_a_new_target() {
        let directory = tempfile::tempdir().expect("a temporary directory can be made");
        let (first, second) = (
            directory.path().join("first"),
            directory.path().join("second"),
        );
        for target in [&first, &second] {
            std::fs::create_dir(target).expect("a temporary directory takes directories");
            save(&target.join("file"), "a target");
        }
        let link = directory.path().join("home").join("link");
        std::fs::create_dir(link.parent().expect("the link is in a directory"))
            .expect("a temporary directory takes directories");
        std::os::unix::fs::symlink(first.join("file"), &link).expect("a link can be made");
        let mut probe = Probe::watching(&link);
        save(&first.join("file"), "the target edited");
        assert!(probe.heard() >= 1, "the target edited is heard");
        save(&first.join("beside"), "another file");
        assert_eq!(probe.heard(), 0, "a file beside the target is not heard");

        let replacement = link.with_extension("new");
        std::os::unix::fs::symlink(second.join("file"), &replacement).expect("a link can be made");
        std::fs::rename(&replacement, &link).expect("a link can be renamed over another");
        assert!(probe.heard() >= 1, "the link replaced is heard");
        save(&second.join("file"), "the new target edited");
        assert!(probe.heard() >= 1, "the new target is followed");
        save(&first.join("file"), "the old target edited");
        assert_eq!(probe.heard(), 0, "the old target is no longer followed");
    }
}
