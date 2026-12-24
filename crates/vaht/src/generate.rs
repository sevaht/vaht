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
    if shell == Shell::Bash && program == Program::Vaht {
        script.extend_from_slice(bash_run_words(&Arguments::command()).as_bytes());
    }
    script
}

/// Returns bash that keeps the names of actions to the first word after `vaht
/// run`.
///
/// clap's bash completion offers every value an argument takes at any
/// position; the words after the action are its own, so files are offered
/// there instead. It counts the words after `run`, skipping the options
/// `command` says take a value, and leaves the rest to clap's.
fn bash_run_words(command: &clap::Command) -> String {
    let run = command
        .find_subcommand("run")
        .expect("vaht has a run subcommand");
    let taking_values: Vec<String> = run
        .get_arguments()
        .chain(
            command
                .get_arguments()
                .filter(|argument| argument.is_global_set()),
        )
        .filter(|argument| !argument.is_positional() && argument.get_action().takes_values())
        .flat_map(|argument| {
            argument
                .get_long()
                .map(|long| format!("--{long}"))
                .into_iter()
                .chain(argument.get_short().map(|short| format!("-{short}")))
        })
        .collect();
    let options = taking_values.join("|");
    format!(
        r#"
# The names of actions only for the word after `vaht run`; files after it.
_vaht_run_words() {{
    local index run=0 words=0
    for ((index = 1; index < COMP_CWORD; index++)); do
        if ((run == 0)); then
            [[ ${{COMP_WORDS[index]}} == run ]] && run=index
            continue
        fi
        case ${{COMP_WORDS[index]}} in
            {options}) ((index++)) ;;
            -*) ;;
            *) ((words++)) ;;
        esac
    done
    if ((run > 0 && words > 0)); then
        mapfile -t COMPREPLY < <(compgen -f -- "${{COMP_WORDS[COMP_CWORD]}}")
        return
    fi
    _vaht "$@"
}}
if [[ "${{BASH_VERSINFO[0]}}" -eq 4 && "${{BASH_VERSINFO[1]}}" -ge 4 \
    || "${{BASH_VERSINFO[0]}}" -gt 4 ]]; then
    complete -F _vaht_run_words -o nosort -o bashdefault -o default vaht
else
    complete -F _vaht_run_words -o bashdefault -o default vaht
fi
"#
    )
}

/// Writes the man pages of every program into `directory`, made if need be,
/// and returns their paths.
///
/// It writes those of each of their subcommands too.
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
        let vaht = String::from_utf8(completions(Shell::Bash, Program::Vaht))
            .expect("the output is UTF-8 text");
        assert!(vaht.contains("doctor"), "{vaht}");
        // `vaht run` completes the names of actions.
        assert!(
            vaht.contains("screenshot") && vaht.contains("focus-or-exec"),
            "{vaht}"
        );
        let audio = String::from_utf8(completions(Shell::Fish, Program::VahtAudio))
            .expect("the output is UTF-8 text");
        assert!(audio.contains("for-profile"), "{audio}");
    }

    /// Returns what bash completes for the command line `line`, cursor at
    /// its end, with vaht's completion loaded.
    fn bash_completes(line: &str) -> Vec<String> {
        let script =
            std::env::temp_dir().join(format!("vaht-completion-{}.bash", std::process::id()));
        std::fs::write(&script, completions(Shell::Bash, Program::Vaht))
            .expect("a test's temporary directory takes files");
        let program = format!(
            r#"source '{}'
read -ra COMP_WORDS <<<"$LINE"
[[ $LINE == *" " ]] && COMP_WORDS+=("")
COMP_CWORD=$((${{#COMP_WORDS[@]}} - 1)); COMP_LINE=$LINE; COMP_POINT=${{#LINE}}
_vaht_run_words vaht "${{COMP_WORDS[COMP_CWORD]}}" "${{COMP_WORDS[COMP_CWORD-1]}}"
printf '%s\n' "${{COMPREPLY[@]}}""#,
            script.display()
        );
        #[expect(
            clippy::disallowed_methods,
            reason = "the generator reads the program's output, so it is no Launcher program"
        )]
        let output = std::process::Command::new("bash")
            .args(["-c", &program])
            .env("LINE", line)
            .current_dir(std::env::temp_dir())
            .output()
            .expect("bash runs");
        std::fs::remove_file(&script).expect("the script just written");
        String::from_utf8(output.stdout)
            .expect("the output is UTF-8 text")
            .lines()
            .map(str::to_owned)
            .collect()
    }

    #[test]
    fn bash_offers_action_names_only_for_the_word_after_run() {
        assert_eq!(bash_completes("vaht run screensh"), ["screenshot"]);
        assert!(
            !bash_completes("vaht run screenshot a")
                .iter()
                .any(|word| word == "apply-profile"),
            "the action's own words are not actions"
        );
        assert!(
            !bash_completes("vaht run --window 3 set-layer a")
                .iter()
                .any(|word| word == "apply-profile"),
            "an option's value is not the action"
        );
        assert!(
            bash_completes("vaht --json run --window 3 scr")
                .iter()
                .any(|word| word == "screenshot")
        );
    }

    #[test]
    fn every_program_and_subcommand_has_a_man_page() {
        let directory = std::env::temp_dir().join(format!("vaht-man-pages-{}", std::process::id()));
        let pages = man_pages(&directory).expect("a test's temporary directory takes files");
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
