//! Showing results as tables, in Markdown.

use std::fmt::Write as _;

use strum::VariantArray as _;

use crate::client::BufferKind;
use crate::compositor::Compositor;
use crate::frames::FrameSummary;
use crate::load::Load;
use crate::output_mode::Mode;
use crate::results::{Measurement, Results, Run};
use crate::usage::Kibibytes;

/// Takes a value from a run, if it was measured.
type TakeValue = Box<dyn Fn(&Run) -> Option<f64>>;

/// A column of a table: its heading, and what it takes from a run.
struct Column {
    /// The heading.
    heading: String,
    /// How many digits follow the point.
    digits: usize,
    /// Returns its value in a run, if that was measured.
    value: TakeValue,
}

impl Column {
    /// Returns one under `heading`.
    fn new(
        heading: impl Into<String>,
        digits: usize,
        value: impl Fn(&Run) -> Option<f64> + 'static,
    ) -> Self {
        Self {
            heading: heading.into(),
            digits,
            value: Box::new(value),
        }
    }

    /// Returns one of what `value` takes from the measurement under `load`.
    fn under(
        load: Load,
        heading: impl Into<String>,
        digits: usize,
        value: impl Fn(&Measurement) -> Option<f64> + 'static,
    ) -> Self {
        Self::new(heading, digits, move |run| {
            value(run.measurements.iter().find(|one| one.load == load)?)
        })
    }

    /// Returns the cell for the rounds `runs`: the middle value, and the range
    /// where there is more than one.
    fn cell(&self, runs: &[&Run]) -> String {
        let mut values: Vec<f64> = runs.iter().filter_map(|run| (self.value)(run)).collect();
        values.sort_unstable_by(f64::total_cmp);
        let digits = self.digits;
        match values.as_slice() {
            [] => "–".to_owned(),
            [only] => format!("{only:.digits$}"),
            [least, .., most] => format!(
                "{:.digits$} ({least:.digits$}–{most:.digits$})",
                median(&values)
            ),
        }
    }
}

/// Returns the middle of the `sorted` values, of which there is at least one.
fn median(sorted: &[f64]) -> f64 {
    let middle = sorted.len() / 2;
    if sorted.len().is_multiple_of(2) {
        f64::midpoint(sorted[middle - 1], sorted[middle])
    } else {
        sorted[middle]
    }
}

/// Returns the report of `results`.
pub(crate) fn report(results: &Results) -> String {
    let mut text = format!(
        "# Wayland compositors compared\n\n{}, {}. {} s under each load. Kernel {}{}.\n\n",
        results.began,
        results.stage,
        results.seconds,
        results.kernel,
        results
            .processor_governor
            .as_ref()
            .map(|governor| format!(", `{governor}` processor governor"))
            .unwrap_or_default()
    );
    text.push_str(
        "Each cell is the middle one of the rounds, with the least and the most. Lower is better, \
         but for frames per second.\n",
    );
    if let Some(caveat) = &results.caveat {
        text.push('\n');
        text.push_str(caveat);
        text.push('\n');
    }
    write_setup(&mut text, results);
    write_table(&mut text, results, "Memory", memory_columns());
    write_table(
        &mut text,
        results,
        "Processor time, in percent of one processor",
        Load::VARIANTS
            .iter()
            .filter(|load| **load != Load::AllClosed)
            .map(|load| {
                Column::under(*load, load.to_string(), 2, |measured| {
                    Some(measured.activity.processor_percent)
                })
            })
            .chain([Column::under(
                Load::NoWindows,
                "wakeups per second, no windows",
                1,
                |measured| Some(measured.activity.wakeups_per_second),
            )]),
    );
    for load in Load::VARIANTS.iter().filter(|load| load.is_changing()) {
        write_table(
            &mut text,
            results,
            &format!("Frames of {load}"),
            frame_columns(*load),
        );
    }
    write_failures(&mut text, results);
    text
}

/// Returns the columns on memory and starting.
fn memory_columns() -> Vec<Column> {
    let compositor = |measured: &Measurement| Some(measured.memory.compositor.in_mebibytes());
    let still = Load::ManyStill;
    vec![
        Column::new("first window, ms", 0, |run| run.first_window_milliseconds),
        Column::under(Load::NoWindows, "no windows, MiB", 1, compositor),
        Column::under(Load::NoWindows, "of it private", 1, |measured| {
            Some(measured.memory.private.in_mebibytes())
        }),
        Column::under(Load::NoWindows, "of it written", 1, |measured| {
            Some(measured.memory.written.in_mebibytes())
        }),
        Column::under(Load::NoWindows, "its helpers", 1, |measured| {
            Some(measured.memory.helpers.in_mebibytes())
        }),
        Column::under(still, format!("{still}, MiB"), 1, compositor),
        Column::under(Load::AllClosed, "all closed again, MiB", 1, compositor),
        Column::under(Load::NoWindows, "GPU, no windows, MiB", 0, |measured| {
            measured.memory.gpu.map(Kibibytes::in_mebibytes)
        }),
        Column::under(still, format!("GPU, {still}, MiB"), 0, |measured| {
            measured.memory.gpu.map(Kibibytes::in_mebibytes)
        }),
    ]
}

/// Returns the columns on how frames showed under `load`.
fn frame_columns(load: Load) -> Vec<Column> {
    let column = |heading: &str, digits, value: fn(&FrameSummary) -> Option<f64>| {
        Column::under(load, heading, digits, move |measured| {
            measured.frames.as_ref().and_then(value)
        })
    };
    vec![
        column("frames per second", 1, |frames| {
            Some(frames.frames_per_second)
        }),
        column("refreshes missed, %", 2, |frames| frames.missed_percent),
        column("middle latency, ms", 2, |frames| {
            Some(frames.median_latency_milliseconds)
        }),
        column("slowest 1% latency, ms", 2, |frames| {
            Some(frames.slowest_percent_latency_milliseconds)
        }),
    ]
}

/// Returns the rounds of `compositor`.
fn rounds(results: &Results, compositor: Compositor) -> Vec<&Run> {
    results
        .runs
        .iter()
        .filter(|run| run.compositor == compositor)
        .collect()
}

/// Adds what each compositor was and showed, and a warning where that was not
/// alike.
fn write_setup(text: &mut String, results: &Results) {
    text.push_str("\n| | version | output | buffers |\n|---|---|---|---|\n");
    let mut modes: Vec<Mode> = Vec::new();
    let mut kinds: Vec<BufferKind> = Vec::new();
    for one in &results.versions {
        let mut outputs: Vec<String> = Vec::new();
        let mut buffers: Vec<String> = Vec::new();
        for run in rounds(results, one.compositor) {
            modes.extend(run.outputs.iter().map(|output| output.mode));
            kinds.extend(run.buffers);
            let shown: Vec<String> = run
                .outputs
                .iter()
                .map(|output| format!("{} {}", output.name, output.mode))
                .collect();
            outputs.push(shown.join(" + "));
            buffers.extend(run.buffers.map(|kind| kind.to_string()));
        }
        for list in [&mut outputs, &mut buffers] {
            list.retain(|one| !one.is_empty());
            list.sort_unstable();
            list.dedup();
        }
        writeln!(
            text,
            "| {} | {} | {} | {} |",
            one.compositor,
            one.version.replace('|', "/"),
            outputs.join(", "),
            buffers.join(", ")
        )
        .expect("a string takes any text");
    }
    if let Some(difference) = warning(&modes, &kinds) {
        writeln!(
            text,
            "\n**Not a fair comparison: {difference}, so the compositors did not have the same \
             work.**"
        )
        .expect("a string takes any text");
    }
}

/// Returns what was not alike among the `modes` and `kinds` of buffers that
/// compositors were measured with, if anything was.
fn warning(modes: &[Mode], kinds: &[BufferKind]) -> Option<&'static str> {
    // In a window some give no refresh rate, and all have the desktop's.
    let sizes_differ = modes
        .windows(2)
        .any(|pair| (pair[0].width, pair[0].height) != (pair[1].width, pair[1].height));
    let kinds_differ = kinds.windows(2).any(|pair| pair[0] != pair[1]);
    match (sizes_differ, kinds_differ) {
        (false, false) => None,
        (true, false) => Some("the outputs had different sizes"),
        (false, true) => Some("the windows had different kinds of buffers"),
        (true, true) => Some("the outputs' sizes and the windows' buffers differed"),
    }
}

/// Adds the table called `title` with `columns`, a row for each compositor.
fn write_table(
    text: &mut String,
    results: &Results,
    title: &str,
    columns: impl IntoIterator<Item = Column>,
) {
    let columns: Vec<Column> = columns.into_iter().collect();
    let headings: Vec<&str> = columns
        .iter()
        .map(|column| column.heading.as_str())
        .collect();
    write!(
        text,
        "\n## {title}\n\n| | {} |\n|---|{}\n",
        headings.join(" | "),
        "---:|".repeat(columns.len())
    )
    .expect("a string takes any text");
    for one in &results.versions {
        let runs = rounds(results, one.compositor);
        let cells: Vec<String> = columns.iter().map(|column| column.cell(&runs)).collect();
        writeln!(text, "| {} | {} |", one.compositor, cells.join(" | "))
            .expect("a string takes any text");
    }
}

/// Adds why rounds stopped early, if any did.
fn write_failures(text: &mut String, results: &Results) {
    let failures: Vec<String> = results
        .runs
        .iter()
        .filter_map(|run| {
            let failure = run.failure.as_ref()?;
            Some(format!(
                "- {}, round {}:\n\n  ```\n  {}\n  ```\n",
                run.compositor,
                run.round,
                failure.replace('\n', "\n  ")
            ))
        })
        .collect();
    if !failures.is_empty() {
        text.push_str("\n## Rounds that failed\n\n");
        text.push_str(&failures.concat());
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::results::CompositorVersion;
    use crate::usage::{ActivityRate, Memory};

    /// Returns a round of vaht in which it used `mebibytes` with no windows.
    fn round(number: u32, mebibytes: u64) -> Run {
        Run {
            first_window_milliseconds: Some(100.0),
            measurements: vec![Measurement {
                load: Load::NoWindows,
                activity: ActivityRate {
                    processor_percent: 0.5,
                    wakeups_per_second: 2.0,
                },
                memory: Memory {
                    compositor: Kibibytes(mebibytes * 1024),
                    private: Kibibytes(1024),
                    written: Kibibytes(512),
                    helpers: Kibibytes(0),
                    gpu: None,
                },
                frames: None,
            }],
            ..Run::new(Compositor::Vaht, number)
        }
    }

    /// Returns the report of `runs`.
    fn report_of(runs: Vec<Run>) -> String {
        report(&Results {
            began: "2026-12-28".to_owned(),
            stage: "in a test".to_owned(),
            caveat: None,
            kernel: "6".to_owned(),
            processor_governor: None,
            seconds: 1,
            versions: vec![CompositorVersion {
                compositor: Compositor::Vaht,
                version: "vaht 1".to_owned(),
            }],
            runs,
        })
    }

    #[test]
    fn a_cell_has_the_middle_round_and_the_range() {
        let text = report_of(vec![round(1, 50), round(2, 40), round(3, 90)]);
        assert!(text.contains("| 50.0 (40.0–90.0) |"), "{text}");
    }

    #[test]
    fn work_that_was_not_alike_is_warned_of() {
        let with = |buffers| Run {
            buffers: Some(buffers),
            ..Run::new(Compositor::Vaht, 1)
        };
        let alike = report_of(vec![with(BufferKind::Gpu), with(BufferKind::Gpu)]);
        assert!(!alike.contains("Not a fair comparison"), "{alike}");
        let unlike = report_of(vec![with(BufferKind::Gpu), with(BufferKind::Shared)]);
        assert!(unlike.contains("Not a fair comparison"), "{unlike}");
    }

    #[test]
    fn what_was_not_measured_is_a_dash_and_the_failure_is_told() {
        let mut failed = Run::new(Compositor::Vaht, 1);
        failed.failure = Some("it ended as it started".to_owned());
        let text = report_of(vec![failed]);
        assert!(text.contains("| vaht | – |"), "{text}");
        assert!(text.contains("- vaht, round 1:"), "{text}");
        assert!(text.contains("it ended as it started"), "{text}");
    }
}
