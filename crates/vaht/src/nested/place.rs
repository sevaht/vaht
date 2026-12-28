//! The private directory of a nested vaht: its runtime directory, home and log.
//!
//! Its launcher removes it at the end. If the launcher is killed instead, the
//! next one does ([`PrivatePlace::make`]): the lock file in the directory is
//! held for as long as the launcher lives, so one that is free has none.

use std::fs::{File, TryLockError};
use std::io;
use std::os::unix::ffi::OsStrExt as _;
use std::path::{Path, PathBuf};

use anyhow::Context as _;
use vaht_leftovers::{Leeway, end_leftovers};

/// A directory for one nested vaht, removed when dropped with all that still
/// runs for it.
#[derive(Debug)]
pub(super) struct PrivatePlace {
    /// The directory.
    directory: PathBuf,
    /// Says that the launcher lives.
    _lock: File,
}

impl PrivatePlace {
    /// What each directory's name begins with.
    const PREFIX: &str = "vaht-nested-";

    /// The file in it that its launcher holds locked.
    const LOCK_FILE: &str = "lock";

    /// The file, beside the directories, locked while one is made or the
    /// abandoned ones are removed.
    ///
    /// It stays: were it removed, two launchers could hold two of the name.
    const STARTING_LOCK_FILE: &str = "vaht-nested.lock";

    /// Makes one in `runtime`, the user's runtime directory, once those there
    /// whose launcher was killed are removed.
    ///
    /// # Errors
    ///
    /// Returns an error if the directory cannot be made.
    pub(super) fn make(runtime: &Path) -> anyhow::Result<Self> {
        // Held until this returns: one just made, and not locked yet, is not
        // taken for abandoned.
        let starting = File::create(runtime.join(Self::STARTING_LOCK_FILE))
            .context("could not make a lock file in the runtime directory")?;
        starting
            .lock()
            .context("could not wait for another nested vaht to start")?;
        Self::remove_abandoned(runtime);
        let directory = tempfile::Builder::new()
            .prefix(Self::PREFIX)
            .tempdir_in(runtime)
            .context("could not make a private directory")?;
        let lock = File::create(directory.path().join(Self::LOCK_FILE))
            .context("could not make the private directory's lock file")?;
        lock.lock()
            .context("could not lock the private directory")?;
        let place = Self {
            directory: directory.keep(),
            _lock: lock,
        };
        for part in [place.runtime(), place.home(), place.log(), place.empty()] {
            std::fs::create_dir(&part)
                .with_context(|| format!("could not make {}", part.display()))?;
        }
        Ok(place)
    }

    /// Returns the directory itself.
    pub(super) fn path(&self) -> &Path {
        &self.directory
    }

    /// Returns the nested vaht's runtime directory, where its sockets are.
    pub(super) fn runtime(&self) -> PathBuf {
        self.directory.join("run")
    }

    /// Returns its programs' home directory.
    pub(super) fn home(&self) -> PathBuf {
        self.directory.join("home")
    }

    /// Returns the directory it logs in.
    pub(super) fn log(&self) -> PathBuf {
        self.directory.join("log")
    }

    /// Returns a configuration directory with nothing in it.
    pub(super) fn empty(&self) -> PathBuf {
        self.directory.join("configuration")
    }

    /// Removes the directories in `runtime` whose launcher was killed.
    fn remove_abandoned(runtime: &Path) {
        let Ok(entries) = std::fs::read_dir(runtime) else {
            return;
        };
        for entry in entries.filter_map(Result::ok) {
            let is_one = entry
                .file_name()
                .as_bytes()
                .starts_with(Self::PREFIX.as_bytes());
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
            crate::terminal::report_error(
                &error.context(format!("could not remove {}", directory.display())),
            );
        }
    }

    /// Ends what still runs for `directory`, and removes it.
    ///
    /// # Errors
    ///
    /// Returns an error if it is still there.
    fn try_remove(directory: &Path) -> anyhow::Result<()> {
        end_leftovers(directory, Leeway::None).context("could not end what runs for it")?;
        // Portals show the user's own files in the runtime directory. They
        // take that away as they end; if one did not, what is there is not
        // vaht's to delete.
        let mounts = std::fs::read("/proc/self/mountinfo").context("could not list the mounts")?;
        if let Some(mounted) = mount_within(&mounts, directory) {
            anyhow::bail!("a file system is still mounted on {}", mounted.display());
        }
        std::fs::remove_dir_all(directory)?;
        Ok(())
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
        let living = PrivatePlace::make(runtime.path()).expect("a writable directory");
        let abandoned = runtime.path().join("vaht-nested-killed");
        std::fs::create_dir_all(abandoned.join("run")).expect("a writable directory");
        std::fs::write(abandoned.join("lock"), "").expect("a writable directory");
        let unfinished = runtime.path().join("vaht-nested-early");
        std::fs::create_dir(&unfinished).expect("a writable directory");
        let other = runtime.path().join("vaht");
        std::fs::create_dir(&other).expect("a writable directory");

        let next = PrivatePlace::make(runtime.path()).expect("a writable directory");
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
