//! Compares vaht with other Wayland compositors: what they use, and how fast
//! frames show.
//!
//! Each compositor is started apart from the user's session ([`instance`]),
//! configured to do the same as the others ([`compositor`]), and loaded by the
//! same client ([`client`], [`load`]). `docs/benchmarks.md` says how to run it
//! and what the numbers mean.

mod client;
mod compositor;
mod frames;
mod gpu_memory;
mod instance;
mod load;
mod output_mode;
mod placement;
mod report;
mod results;
mod size;
mod stage;
mod usage;

use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};
use std::time::Duration;

use anyhow::Context as _;
use clap::Parser as _;
use strum::VariantArray as _;

use crate::compositor::Compositor;
use crate::instance::Instance;
use crate::load::Method;
use crate::output_mode::{Mode, OutputMode};
use crate::results::{CompositorVersion, Results};
use crate::stage::Stage;

/// Compares vaht with other Wayland compositors: memory, processor time and
/// how frames show.
#[derive(Debug, clap::Parser)]
#[command(version)]
struct Arguments {
    /// What to do.
    #[command(subcommand)]
    command: Subcommand,
}

/// What the benchmark does.
#[derive(Debug, clap::Subcommand)]
enum Subcommand {
    /// Lists the compositors: which are installed, and whether each takes the
    /// configuration it is measured with.
    Check(Programs),
    /// Measures the installed compositors, and prints the report.
    ///
    /// On a desktop each runs in a window, which is to stay in sight. From a
    /// text console each runs on the hardware, on the output and mode given.
    Run(RunArguments),
    /// Prints the report of results kept in a file.
    Report {
        /// The file `run` wrote.
        results: PathBuf,
    },
}

/// Which programs are measured.
#[derive(Debug, clap::Args)]
struct Programs {
    /// The compositors, separated by commas; all by default.
    #[arg(long, value_delimiter = ',', value_name = "NAMES")]
    compositors: Vec<Compositor>,
    /// The vaht to measure, instead of the installed one.
    #[arg(long, value_name = "PROGRAM")]
    vaht: Option<PathBuf>,
}

/// How to measure.
#[derive(Debug, clap::Args)]
struct RunArguments {
    /// Which programs.
    #[command(flatten)]
    programs: Programs,
    /// How many times each compositor is measured.
    #[arg(long, default_value_t = 3, value_parser = clap::value_parser!(u32).range(1..))]
    rounds: u32,
    /// How many seconds each is measured under each load.
    #[arg(long, default_value_t = 10, value_parser = clap::value_parser!(u64).range(1..))]
    seconds: u64,
    /// On the hardware: the output to show on, alone.
    #[arg(long, requires = "mode", value_name = "CONNECTOR")]
    output: Option<String>,
    /// On the hardware: its mode, such as `1920x1080@60`.
    #[arg(long, requires = "output")]
    mode: Option<Mode>,
    /// The file to keep the results in; by default one named for the time, in
    /// `~/.local/state/vaht-benchmark`.
    #[arg(long, value_name = "FILE")]
    results: Option<PathBuf>,
}

/// A compositor that is installed.
#[derive(Debug, Clone)]
struct Installed {
    /// The compositor.
    compositor: Compositor,
    /// Its program.
    program: PathBuf,
    /// What it says its version is.
    version: String,
}

fn main() -> ExitCode {
    match run(Arguments::parse()) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            note(&format!("error: {error:#}"));
            ExitCode::FAILURE
        }
    }
}

/// Does what `arguments` ask.
///
/// # Errors
///
/// Returns an error if it cannot.
fn run(arguments: Arguments) -> anyhow::Result<()> {
    match arguments.command {
        Subcommand::Check(programs) => check(&programs),
        Subcommand::Run(arguments) => measure(arguments),
        Subcommand::Report { results } => print(&report::report(&Results::read(&results)?)),
    }
}

impl Programs {
    /// Returns the compositors asked for, each once, and the program of those
    /// that are installed.
    fn find(&self) -> Vec<(Compositor, Option<Installed>)> {
        let asked = if self.compositors.is_empty() {
            Compositor::VARIANTS
        } else {
            &self.compositors
        };
        Compositor::VARIANTS
            .iter()
            .filter(|compositor| asked.contains(compositor))
            .map(|compositor| (*compositor, self.find_one(*compositor)))
            .collect()
    }

    /// Returns the program of `compositor`, if it is installed.
    fn find_one(&self, compositor: Compositor) -> Option<Installed> {
        let program = match (&self.vaht, compositor) {
            (Some(program), Compositor::Vaht) => program.canonicalize().ok()?,
            _ => std::env::split_paths(&std::env::var_os("PATH")?)
                .map(|directory| directory.join(compositor.program()))
                .find(|path| path.is_file())?,
        };
        let output = output_of(&program, ["--version"]).ok()?;
        let version = output.lines().find(|line| !line.trim().is_empty());
        Some(Installed {
            compositor,
            version: version.unwrap_or("unknown").trim().to_owned(),
            program,
        })
    }
}

/// Lists the compositors `programs` names, and whether each can be measured.
///
/// # Errors
///
/// Returns an error if one does not take its configuration.
fn check(programs: &Programs) -> anyhow::Result<()> {
    let mut missing: Vec<&str> = Vec::new();
    let mut refused = Vec::new();
    for (compositor, installed) in programs.find() {
        let Some(installed) = installed else {
            print(&format!("{compositor}: not installed\n"))?;
            missing.extend(compositor.packages());
            continue;
        };
        let state = match check_configuration(&installed) {
            Ok(Some(())) => "takes its configuration".to_owned(),
            Ok(None) => "cannot check its configuration without running".to_owned(),
            Err(error) => {
                refused.push(compositor.to_string());
                format!("does not take its configuration: {error:#}")
            }
        };
        print(&format!("{compositor}: {}; {state}\n", installed.version))?;
    }
    if !missing.is_empty() {
        print(&format!(
            "\nTo install what is missing: sudo pacman -S --needed {}\n",
            missing.join(" ")
        ))?;
    }
    anyhow::ensure!(refused.is_empty(), "to be fixed: {}", refused.join(", "));
    Ok(())
}

/// Has `installed` check the configuration it is measured with; none if it
/// cannot.
///
/// # Errors
///
/// Returns an error with what it says if the configuration is wrong.
fn check_configuration(installed: &Installed) -> anyhow::Result<Option<()>> {
    let place = Instance::make_place()?;
    let file = installed.compositor.write_configuration(&place.empty())?;
    installed
        .compositor
        .configuration_check(&file)
        .map(|arguments| output_of(&installed.program, arguments).map(drop))
        .transpose()
}

/// Measures the compositors as `arguments` say, keeps the results, and prints
/// the report.
///
/// # Errors
///
/// Returns an error if nothing can be measured or the results not be kept.
fn measure(arguments: RunArguments) -> anyhow::Result<()> {
    let mode = arguments
        .output
        .zip(arguments.mode)
        .map(|(output, mode)| OutputMode { output, mode });
    let method = Method {
        stage: Stage::find(mode)?,
        duration: Duration::from_secs(arguments.seconds),
    };
    let mut installed = Vec::new();
    for (compositor, found) in arguments.programs.find() {
        match found {
            Some(found) => installed.push(found),
            None => note(&format!("{compositor} is not installed: left out")),
        }
    }
    anyhow::ensure!(!installed.is_empty(), "no compositor is installed");
    let file = arguments.results.map_or_else(default_results_file, Ok)?;
    let mut results = Results {
        began: jiff::ZonedDateTime::now()
            .strftime("%Y-%m-%d %H:%M")
            .to_string(),
        stage: method.stage.describe(),
        caveat: method.stage.caveat().map(str::to_owned),
        kernel: read_line("/proc/sys/kernel/osrelease").unwrap_or_default(),
        processor_governor: read_line("/sys/devices/system/cpu/cpu0/cpufreq/scaling_governor"),
        seconds: arguments.seconds,
        versions: installed
            .iter()
            .map(|one| CompositorVersion {
                compositor: one.compositor,
                version: one.version.clone(),
            })
            .collect(),
        runs: Vec::new(),
    };
    for round in 1..=arguments.rounds {
        for one in &installed {
            note(&format!(
                "round {round} of {}: {}",
                arguments.rounds, one.compositor
            ));
            let run = method.measure(one.compositor, one.program.clone(), round);
            if let Some(failure) = &run.failure {
                note(&format!("{} failed: {failure}", one.compositor));
            }
            results.runs.push(run);
            // Each time, so that what was measured is kept if this is stopped.
            results.write(&file)?;
        }
        // Each goes first in turn: the machine warms up.
        installed.rotate_left(1);
    }
    print(&report::report(&results))?;
    note(&format!("the results are in {}", file.display()));
    Ok(())
}

/// Returns a file named for the time, in this program's state directory.
///
/// # Errors
///
/// Returns an error if there is none.
fn default_results_file() -> anyhow::Result<PathBuf> {
    let name = jiff::ZonedDateTime::now().strftime("%Y-%m-%d-%H%M%S.json");
    xdg::BaseDirectories::with_prefix("vaht-benchmark")
        .place_state_file(name.to_string())
        .context("could not make a directory for the results")
}

/// Returns the first line of `file`, if it can be read.
fn read_line(file: &str) -> Option<String> {
    let text = std::fs::read_to_string(Path::new(file)).ok()?;
    Some(text.lines().next()?.to_owned())
}

/// Runs `program` with `arguments`, and returns what it prints.
///
/// # Errors
///
/// Returns an error with what it printed if it fails.
fn output_of(
    program: &Path,
    arguments: impl IntoIterator<Item = impl AsRef<std::ffi::OsStr>>,
) -> anyhow::Result<String> {
    #[expect(
        clippy::disallowed_methods,
        reason = "it prints what it is asked and ends by itself"
    )]
    let output = Command::new(program)
        .args(arguments)
        .output()
        .with_context(|| format!("could not run {}", program.display()))?;
    let printed = String::from_utf8_lossy(&output.stdout).into_owned();
    anyhow::ensure!(
        output.status.success(),
        "{}{}",
        printed,
        String::from_utf8_lossy(&output.stderr)
    );
    Ok(printed)
}

/// Prints `text`, which is what was asked for.
///
/// # Errors
///
/// Returns an error if it cannot be written.
fn print(text: &str) -> anyhow::Result<()> {
    std::io::stdout()
        .write_all(text.as_bytes())
        .context("could not print")
}

/// Tells the person how it goes.
#[expect(clippy::print_stderr, reason = "the person watches the terminal")]
fn note(text: &str) {
    eprintln!("{text}");
}
