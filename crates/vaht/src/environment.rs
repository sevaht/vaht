//! The environment vaht was started with, whole.
//!
//! Installed with the right to run ahead of other programs
//! ([`vaht_compositor::RealtimeRight`]), vaht counts as a program that is to
//! trust its environment less. The C library then takes variables such as
//! `LD_LIBRARY_PATH` and `TMPDIR` out before `main`, and the programs vaht
//! starts, which have no such right, would miss them. The kernel still has
//! them.

use std::collections::{BTreeMap, BTreeSet};
use std::ffi::{OsStr, OsString};
use std::os::unix::ffi::OsStrExt as _;

use rustix::process::DumpableBehavior;

/// Variables by name.
pub type Variables = BTreeMap<OsString, OsString>;

/// Lets this user's tools look at this process (its files in `/proc`, a
/// profiler, a debugger), and it at itself, as they can at any other.
///
/// The kernel closes a program that has a right others lack to them. Call it
/// before [`withheld`].
pub fn allow_inspection() {
    // Refused, vaht runs all the same, and what it withholds stays so.
    let _ = rustix::process::set_dumpable_behavior(DumpableBehavior::Dumpable);
}

/// Returns the variables vaht was started with that the C library took out.
///
/// Call it before vaht changes its environment.
#[must_use]
pub fn withheld() -> Variables {
    let kept = std::env::vars_os().map(|(name, _)| name).collect();
    // Unreadable, there is nothing to give back.
    std::fs::read("/proc/self/environ")
        .map_or_else(|_| Variables::new(), |block| missing(&block, &kept))
}

/// Returns the variables of `block`, `NAME=value` entries each ended by a NUL,
/// that are not among `kept`.
fn missing(block: &[u8], kept: &BTreeSet<OsString>) -> Variables {
    block
        .split(|&byte| byte == 0)
        .filter_map(|entry| {
            let equals = entry.iter().position(|&byte| byte == b'=')?;
            let (name, value) = (&entry[..equals], &entry[equals + 1..]);
            (!name.is_empty()).then(|| (OsStr::from_bytes(name), OsStr::from_bytes(value)))
        })
        .filter(|(name, _)| !kept.contains(*name))
        .map(|(name, value)| (name.to_owned(), value.to_owned()))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_was_taken_out_is_found() {
        let block = b"HOME=/home/me\0LD_LIBRARY_PATH=/home/me/lib\0TMPDIR=\0OPTIONS=a=b\0";
        let kept = BTreeSet::from([OsString::from("HOME")]);
        let expected = [
            ("LD_LIBRARY_PATH", "/home/me/lib"),
            ("OPTIONS", "a=b"),
            ("TMPDIR", ""),
        ]
        .map(|(name, value)| (OsString::from(name), OsString::from(value)));
        assert_eq!(missing(block, &kept), Variables::from(expected));
    }

    #[test]
    fn entries_that_are_no_variables_are_passed_over() {
        assert_eq!(
            missing(b"\0no-equals\0=nameless\0", &BTreeSet::new()),
            Variables::new()
        );
    }

    #[test]
    fn a_program_without_the_right_is_missing_nothing() {
        allow_inspection();
        assert_eq!(withheld(), Variables::new());
    }
}
