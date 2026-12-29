//! What a compositor uses: processor time, wakeups and memory.

use std::path::Path;
use std::time::Duration;

use anyhow::Context as _;
use procfs::process::Process;
use serde::{Deserialize, Serialize};
use vaht_leftovers::processes_naming;

use crate::gpu_memory;

/// The processes of a running compositor.
#[derive(Debug, Clone)]
pub(crate) struct CompositorProcesses {
    /// The compositor's own.
    compositor: i32,
    /// Those of the programs it started.
    helpers: Vec<i32>,
}

/// Processor time used, and how often a process woke up to use it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Activity {
    /// Processor time since each process started.
    processor: Duration,
    /// How many times a thread stopped to wait since then.
    waits: u64,
}

/// What a compositor did over some time.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub(crate) struct ActivityRate {
    /// Processor time used, as a share of one processor.
    pub(crate) processor_percent: f64,
    /// How many times a second a thread woke up.
    pub(crate) wakeups_per_second: f64,
}

/// An amount of memory.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub(crate) struct Kibibytes(pub(crate) u64);

impl Kibibytes {
    /// Returns it in mebibytes, exactly up to 4 tebibytes.
    pub(crate) fn in_mebibytes(self) -> f64 {
        f64::from(u32::try_from(self.0).unwrap_or(u32::MAX)) / 1024.0
    }
}

impl std::iter::Sum for Kibibytes {
    fn sum<Amounts: Iterator<Item = Self>>(iter: Amounts) -> Self {
        Self(iter.map(|amount| amount.0).sum())
    }
}

/// Memory in use.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Memory {
    /// The compositor's, with its share of what it has in common with other
    /// programs (`Pss`).
    pub(crate) compositor: Kibibytes,
    /// The compositor's that no other program shares.
    pub(crate) private: Kibibytes,
    /// The part of `private` the kernel cannot drop and read again from a file,
    /// as it can program code.
    pub(crate) written: Kibibytes,
    /// That of the programs it started, with their share.
    pub(crate) helpers: Kibibytes,
    /// The GPU's memory in use for the compositor, if the driver says.
    pub(crate) gpu: Option<Kibibytes>,
}

impl CompositorProcesses {
    /// Returns those that run for the private directory `place`: the
    /// `compositor`, and what is neither it nor among `others`.
    ///
    /// # Errors
    ///
    /// Returns an error if the processes cannot be listed.
    pub(crate) fn find(place: &Path, compositor: u32, others: &[u32]) -> anyhow::Result<Self> {
        let compositor = i32::try_from(compositor)?;
        let mut helpers = processes_naming(place).context("could not list the processes")?;
        helpers.retain(|process| {
            *process != compositor
                && !others
                    .iter()
                    .any(|other| i32::try_from(*other) == Ok(*process))
        });
        Ok(Self {
            compositor,
            helpers,
        })
    }

    /// Returns what they have done since they started.
    ///
    /// # Errors
    ///
    /// Returns an error if the compositor has ended.
    pub(crate) fn activity(&self) -> anyhow::Result<Activity> {
        let mut total = Self::activity_of(self.compositor)?;
        for helper in &self.helpers {
            // One that has ended does no more.
            if let Ok(activity) = Self::activity_of(*helper) {
                total.processor += activity.processor;
                total.waits += activity.waits;
            }
        }
        Ok(total)
    }

    /// Returns what the process `number` has done since it started.
    ///
    /// # Errors
    ///
    /// Returns an error if it has ended.
    fn activity_of(number: i32) -> anyhow::Result<Activity> {
        let process = Process::new(number).context("the compositor has ended")?;
        let stat = process.stat()?;
        let ticks = stat.utime + stat.stime;
        let nanoseconds = ticks.saturating_mul(1_000_000_000) / procfs::ticks_per_second();
        let waits = process
            .tasks()?
            .filter_map(Result::ok)
            .filter_map(|task| task.status().ok())
            .filter_map(|status| status.voluntary_ctxt_switches)
            .sum();
        Ok(Activity {
            processor: Duration::from_nanos(nanoseconds),
            waits,
        })
    }

    /// Returns the memory in use.
    ///
    /// # Errors
    ///
    /// Returns an error if the compositor has ended.
    pub(crate) fn memory(&self) -> anyhow::Result<Memory> {
        let compositor = ProcessMemory::of(self.compositor)?;
        let helpers = self
            .helpers
            .iter()
            .filter_map(|helper| ProcessMemory::of(*helper).ok())
            .map(|memory| memory.proportional)
            .sum();
        Ok(Memory {
            compositor: compositor.proportional,
            private: compositor.private,
            written: compositor.written,
            helpers,
            gpu: gpu_memory::used_by(self.compositor),
        })
    }
}

impl Activity {
    /// Returns the rate at which it grew from `earlier`, `elapsed` ago.
    pub(crate) fn rate_since(&self, earlier: &Self, elapsed: Duration) -> ActivityRate {
        let processor = self.processor.saturating_sub(earlier.processor);
        // A program that ended took its count along.
        let waits = self.waits.saturating_sub(earlier.waits);
        ActivityRate {
            processor_percent: 100.0 * processor.as_secs_f64() / elapsed.as_secs_f64(),
            wakeups_per_second: f64::from(u32::try_from(waits).unwrap_or(u32::MAX))
                / elapsed.as_secs_f64(),
        }
    }
}

/// One process's memory.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct ProcessMemory {
    /// With its share of what others use too.
    proportional: Kibibytes,
    /// What it alone uses.
    private: Kibibytes,
    /// What it alone uses and has written, in memory or swapped out.
    written: Kibibytes,
}

impl ProcessMemory {
    /// Returns that of the process `number`.
    ///
    /// # Errors
    ///
    /// Returns an error if it has ended.
    fn of(number: i32) -> anyhow::Result<Self> {
        let file = format!("/proc/{number}/smaps_rollup");
        let text = std::fs::read_to_string(&file)
            .with_context(|| format!("could not read {file}: has it ended?"))?;
        Self::parse(&text).with_context(|| format!("{file} is not as expected"))
    }

    /// Reads it from what the kernel says of all of a process's memory.
    fn parse(text: &str) -> Option<Self> {
        let field = |name: &str| -> Option<u64> {
            let line = text.lines().find_map(|line| line.strip_prefix(name))?;
            line.split_whitespace().next()?.parse().ok()
        };
        Some(Self {
            proportional: Kibibytes(field("Pss:")?),
            private: Kibibytes(field("Private_Clean:")? + field("Private_Dirty:")?),
            written: Kibibytes(field("Private_Dirty:")? + field("SwapPss:")?),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn memory_is_read_from_the_kernels_summary() {
        let text = "00400000-7fff0000 ---p 00000000 00:00 0 [rollup]\n\
                    Rss:              522540 kB\nPss:              372040 kB\n\
                    Pss_Dirty:        316900 kB\nPrivate_Clean:     24700 kB\n\
                    Private_Dirty:    316868 kB\nSwapPss:              32 kB\n";
        assert_eq!(
            ProcessMemory::parse(text),
            Some(ProcessMemory {
                proportional: Kibibytes(372_040),
                private: Kibibytes(341_568),
                written: Kibibytes(316_900),
            })
        );
        assert_eq!(ProcessMemory::parse(""), None);
    }

    #[test]
    fn a_rate_is_by_the_time_that_went_by() {
        let earlier = Activity {
            processor: Duration::from_millis(100),
            waits: 50,
        };
        let later = Activity {
            processor: Duration::from_millis(600),
            waits: 650,
        };
        let rate = later.rate_since(&earlier, Duration::from_secs(10));
        assert!((rate.processor_percent - 5.0).abs() < 1e-9);
        assert!((rate.wakeups_per_second - 60.0).abs() < 1e-9);
    }
}
