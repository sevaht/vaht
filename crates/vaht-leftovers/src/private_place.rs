//! A private directory for programs to run in: a runtime directory, home and log.
//!
//! Its launcher removes it at the end. If the launcher is killed instead, the
//! next one does ([`PrivatePlace::make`]): the lock file in the directory is
//! held for as long as the launcher lives, so one that is free has none.

use std::fs::{File, TryLockError};
use std::io;
use std::os::unix::ffi::OsStrExt as _;
use std::path::{Path, PathBuf};

use crate::{Leeway, end_leftovers};

/// Why a private directory could not be made or removed.
#[derive(Debug, thiserror::Error)]
pub enum PlaceError {
    /// Something could not be done with a file or directory.
    #[error("could not {action} {}", path.display())]
    File {
        /// What could not be done.
        action: &'static str,
        /// To which.
        path: PathBuf,
        /// Why.
        source: io::Error,
    },
    /// What runs for it could not be ended.
    #[error("could not end what runs for {}", directory.display())]
    EndLeftovers {
        /// The private directory.
        directory: PathBuf,
        /// Why.
        source: io::Error,
    },
    /// It has files in it that are not its own.
    #[error("a file system is still mounted on {}", .0.display())]
    Mounted(PathBuf),
}

impl PlaceError {
    /// Returns what makes one of the reason that `action` failed on `path`.
    fn file(action: &'static str, path: &Path) -> impl FnOnce(io::Error) -> Self {
        let path = path.to_owned();
        move |source| Self::File {
            action,
            path,
            source,
        }
    }
}

/// A directory for programs to run in, removed when dropped with all that
/// still runs for it.
#[derive(Debug)]
pub struct PrivatePlace {
    /// The directory.
    directory: PathBuf,
    /// Says that the launcher lives.
    _lock: File,
}

impl PrivatePlace {
    /// The file in it that its launcher holds locked.
    const LOCK_FILE: &str = "lock";

    /// Makes one in `runtime`, the user's runtime directory, once those there
    /// whose launcher was killed are removed.
    ///
    /// `kind` begins its name, as in `vaht-nested-a1b2c3`. The file
    /// `vaht-nested.lock` beside it is locked while one is made or the
    /// abandoned ones are removed. It stays: were it removed, two launchers
    /// could hold two of the name.
    ///
    /// # Errors
    ///
    /// Returns an error if the directory cannot be made.
    pub fn make(runtime: &Path, kind: &str) -> Result<Self, PlaceError> {
        // Held until this returns: one just made, and not locked yet, is not
        // taken for abandoned.
        let _starting = Self::lock(&runtime.join(format!("{kind}.lock")))?;
        let prefix = format!("{kind}-");
        Self::remove_abandoned(runtime, &prefix);
        let directory = tempfile::Builder::new()
            .prefix(&prefix)
            .tempdir_in(runtime)
            .map_err(PlaceError::file("make a private directory in", runtime))?;
        let lock = Self::lock(&directory.path().join(Self::LOCK_FILE))?;
        let place = Self {
            directory: directory.keep(),
            _lock: lock,
        };
        for part in [place.runtime(), place.home(), place.log(), place.empty()] {
            std::fs::create_dir(&part).map_err(PlaceError::file("make", &part))?;
        }
        Ok(place)
    }

    /// Makes the file `path` and locks it, once whoever holds it lets go.
    ///
    /// # Errors
    ///
    /// Returns an error if it cannot be made or locked.
    fn lock(path: &Path) -> Result<File, PlaceError> {
        let file = File::create(path).map_err(PlaceError::file("make", path))?;
        file.lock().map_err(PlaceError::file("lock", path))?;
        Ok(file)
    }

    /// Returns the directory itself.
    #[must_use]
    pub fn path(&self) -> &Path {
        &self.directory
    }

    /// Returns its programs' runtime directory, where its sockets are.
    #[must_use]
    pub fn runtime(&self) -> PathBuf {
        self.directory.join("run")
    }

    /// Returns its programs' home directory.
    #[must_use]
    pub fn home(&self) -> PathBuf {
        self.directory.join("home")
    }

    /// Returns the directory they log in.
    #[must_use]
    pub fn log(&self) -> PathBuf {
        self.directory.join("log")
    }

    /// Returns a configuration directory with nothing in it.
    #[must_use]
    pub fn empty(&self) -> PathBuf {
        self.directory.join("configuration")
    }

    /// Removes the directories in `runtime` whose launcher was killed, by
    /// how their names begin.
    fn remove_abandoned(runtime: &Path, prefix: &str) {
        let Ok(entries) = std::fs::read_dir(runtime) else {
            return;
        };
        for entry in entries.filter_map(Result::ok) {
            let is_one = entry.file_name().as_bytes().starts_with(prefix.as_bytes());
            if is_one && entry.path().is_dir() && Self::is_abandoned(&entry.path()) {
                Self::remove(&entry.path());
            }
        }
    }

    /// Returns whether no launcher holds the lock of `directory`.
    fn is_abandoned(directory: &Path) -> bool {
        match File::open(directory.join(Self::LOCK_FILE)) {
            Ok(lock) => match lock.try_lock() {
                Ok(()) => true,
                Err(TryLockError::WouldBlock | TryLockError::Error(_)) => false,
            },
            // Killed before it made the file.
            Err(error) => error.kind() == io::ErrorKind::NotFound,
        }
    }

    /// Ends what still runs for `directory`, and removes it.
    fn remove(directory: &Path) {
        if let Err(error) = Self::try_remove(directory) {
            crate::report_failure(&error);
        }
    }

    /// Ends what still runs for `directory`, and removes it.
    ///
    /// # Errors
    ///
    /// Returns an error if it is still there.
    fn try_remove(directory: &Path) -> Result<(), PlaceError> {
        end_leftovers(directory, Leeway::None).map_err(|source| PlaceError::EndLeftovers {
            directory: directory.to_owned(),
            source,
        })?;
        // Portals show the user's own files in the runtime directory. They
        // take that away as they end; if one did not, what is there is not
        // this program's to delete.
        let list = Path::new("/proc/self/mountinfo");
        let mounts = std::fs::read(list).map_err(PlaceError::file("read", list))?;
        if let Some(mounted) = mount_within(&mounts, directory) {
            return Err(PlaceError::Mounted(mounted));
        }
        std::fs::remove_dir_all(directory).map_err(PlaceError::file("remove", directory))
    }
}

impl Drop for PrivatePlace {
    fn drop(&mut self) {
        Self::remove(&self.directory);
    }
}

/// Returns a mount point in `directory`, if `mounts`, as
/// `/proc/self/mountinfo` lists them, has one.
fn mount_within(mounts: &[u8], directory: &Path) -> Option<PathBuf> {
    mounts
        .split(|byte| *byte == b'\n')
        .filter_map(|line| line.split(|byte| *byte == b' ').nth(4))
        .map(|escaped| PathBuf::from(std::ffi::OsStr::from_bytes(&unescaped(escaped))))
        .find(|mounted| mounted.starts_with(directory))
}

/// Returns `path` with the characters the kernel writes in octal (`\040` for
/// a space) as they are.
fn unescaped(path: &[u8]) -> Vec<u8> {
    let mut plain = Vec::with_capacity(path.len());
    let mut rest = path;
    while let Some((first, after)) = rest.split_first() {
        let octal = after
            .get(..3)
            .filter(|_| *first == b'\\')
            .and_then(|digits| std::str::from_utf8(digits).ok())
            .and_then(|digits| u8::from_str_radix(digits, 8).ok());
        plain.push(octal.unwrap_or(*first));
        rest = if octal.is_some() { &after[3..] } else { after };
    }
    plain
}

#[cfg(test)]
mod tests {
    use rstest::rstest;

    use super::*;

    #[test]
    fn one_whose_launcher_lives_stays_and_an_abandoned_one_goes() {
        let runtime = tempfile::tempdir().expect("a temporary directory");
        let living =
            PrivatePlace::make(runtime.path(), "vaht-nested").expect("a writable directory");
        let abandoned = runtime.path().join("vaht-nested-killed");
        std::fs::create_dir_all(abandoned.join("run")).expect("a writable directory");
        std::fs::write(abandoned.join("lock"), "").expect("a writable directory");
        let unfinished = runtime.path().join("vaht-nested-early");
        std::fs::create_dir(&unfinished).expect("a writable directory");
        let other = runtime.path().join("vaht");
        std::fs::create_dir(&other).expect("a writable directory");

        let next = PrivatePlace::make(runtime.path(), "vaht-nested").expect("a writable directory");
        assert!(living.home().is_dir() && next.home().is_dir());
        assert!(!abandoned.exists() && !unfinished.exists());
        assert!(other.exists());

        let paths = [living.path().to_owned(), next.path().to_owned()];
        drop((living, next));
        assert!(paths.iter().all(|path| !path.exists()));
    }

    #[rstest]
    #[case::inside("/run/user/1000/vaht-nested-a/run/doc", true)]
    #[case::beside("/run/user/1000/vaht-nested-ab/run/doc", false)]
    #[case::around("/run/user/1000", false)]
    fn a_mount_inside_is_found(#[case] mounted: &str, #[case] is_found: bool) {
        let mounts = format!(
            "22 28 0:20 / /sys rw shared:7 - sysfs sys rw\n\
             90 28 0:50 / {mounted} rw,nosuid - fuse.portal portal rw\n"
        );
        let found = mount_within(mounts.as_bytes(), Path::new("/run/user/1000/vaht-nested-a"));
        assert_eq!(found, is_found.then(|| PathBuf::from(mounted)));
    }

    #[test]
    fn a_mount_point_is_read_as_the_kernel_escapes_it() {
        assert_eq!(unescaped(br"/a\040b\134c\0"), br"/a b\c\0");
    }
}
