//! Shell completions and man pages, made from the command lines' own
//! definitions so they cannot disagree with `--help`.
//!
//! Packaging runs `vaht generate` at install time, for `vaht` and for
//! `vaht-audio` (whose command line lives in its library).

use std::path::{Path, PathBuf};
use std::process::ExitCode;

use anyhow::Context as _;
use clap::CommandFactory as _;
use clap_complete::Shell;

use crate::arguments::Arguments;

/// A program that has a command line vaht documents.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, clap::ValueEnum)]
pub enum Program {
    /// The `vaht` command.
    #[default]
    Vaht,
    /// The `vaht-audio` command.
    VahtAudio,
}

impl Program {
    /// Every program.
    const ALL: [Self; 2] = [Self::Vaht, Self::VahtAudio];

    /// Returns its command line's definition.
    fn command(self) -> clap::Command {
        match self {
            Self::Vaht => Arguments::command(),
            Self::VahtAudio => vaht_audio::Arguments::command(),
        }
    }
}

/// Returns the completions of `program` for `shell`, as the shell reads
/// them.
#[must_use]
pub fn completions(shell: Shell, program: Program) -> Vec<u8> {
    let mut command = program.command();
    let name = command.get_name().to_owned();
    let mut script = Vec::new();
    clap_complete::generate(shell, &mut command, name, &mut script);
    script
}

/// Writes the man pages of every program, and of each of their
/// subcommands, into `directory` (made if need be); returns their paths.
///
/// # Errors
///
/// Returns why the directory or a page could not be written.
pub fn man_pages(directory: &Path) -> anyhow::Result<Vec<PathBuf>> {
    std::fs::create_dir_all(directory)
        .with_context(|| format!("could not make {}", directory.display()))?;
    for program in Program::ALL {
        clap_mangen::generate_to(program.command(), directory)
            .with_context(|| format!("could not write man pages in {}", directory.display()))?;
    }
    let mut pages: Vec<PathBuf> = std::fs::read_dir(directory)
        .with_context(|| format!("could not list {}", directory.display()))?
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .collect();
    pages.sort();
    Ok(pages)
}

/// Prints the completions of `program` for `shell`.
#[must_use]
pub fn print_completions(shell: Shell, program: Program) -> ExitCode {
    crate::terminal::print(&String::from_utf8_lossy(&completions(shell, program)));
    ExitCode::SUCCESS
}

/// Writes the man pages into `directory`, naming each.
#[must_use]
pub fn write_man_pages(directory: &Path) -> ExitCode {
    match man_pages(directory) {
        Ok(pages) => {
            for page in pages {
                crate::terminal::print(&format!("{}\n", page.display()));
            }
            ExitCode::SUCCESS
        }
        Err(error) => {
            crate::terminal::report_error(&error);
            ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn completions_offer_the_subcommands_of_each_program() {
        let vaht = String::from_utf8(completions(Shell::Bash, Program::Vaht)).expect("text");
        assert!(vaht.contains("doctor"), "{vaht}");
        // `vaht run` completes the names of actions.
        assert!(
            vaht.contains("screenshot") && vaht.contains("focus-or-exec"),
            "{vaht}"
        );
        let audio = String::from_utf8(completions(Shell::Fish, Program::VahtAudio)).expect("text");
        assert!(audio.contains("for-profile"), "{audio}");
    }

    #[test]
    fn every_program_and_subcommand_has_a_man_page() {
        let directory = std::env::temp_dir().join(format!("vaht-man-pages-{}", std::process::id()));
        let pages = man_pages(&directory).expect("written");
        let names: Vec<String> = pages
            .iter()
            .filter_map(|page| Some(page.file_name()?.to_str()?.to_owned()))
            .collect();
        std::fs::remove_dir_all(&directory).expect("the directory just made");
        for expected in [
            "vaht.1",
            "vaht-doctor.1",
            "vaht-audio.1",
            "vaht-audio-cycle.1",
        ] {
            assert!(names.iter().any(|name| name == expected), "{names:?}");
        }
    }
}
