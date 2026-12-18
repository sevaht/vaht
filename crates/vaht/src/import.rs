//! `vaht import`: converts another window manager's configuration.
//!
//! It runs without logging, writing to the terminal: the files written,
//! then every line not converted and why.

use std::collections::HashSet;
use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use vaht_import::{FluxboxSetup, ImportError, Overwrite};

use crate::terminal;

/// Converts the Fluxbox setup in `from` (or `~/.fluxbox`) into `to`,
/// replacing existing files only with [`Overwrite::Replace`].
#[must_use]
pub fn fluxbox(from: Option<&Path>, to: &Path, overwrite: Overwrite) -> ExitCode {
    let from = from.map_or_else(default_fluxbox_directory, Path::to_path_buf);
    let conversion = match FluxboxSetup::read(&from) {
        Ok(setup) => setup.convert(),
        Err(error) => {
            terminal::report_error(&anyhow::Error::new(error));
            return ExitCode::FAILURE;
        }
    };
    if let Err(error) = conversion.write(to, overwrite) {
        terminal::report_error(&anyhow::Error::new(error));
        return ExitCode::FAILURE;
    }
    let mut output = String::new();
    for file in conversion.files() {
        writeln!(output, "Wrote {}", to.join(&file.name).display())
            .expect("writing to a String cannot fail");
    }
    let notes = conversion.report().notes().len();
    if notes > 0 {
        write!(
            output,
            "\nNot converted ({notes}):\n{}",
            conversion.report()
        )
        .expect("writing to a String cannot fail");
    }
    terminal::print(&output);
    ExitCode::SUCCESS
}

/// What `vaht import fluxbox-menu` is asked.
#[derive(Debug, Clone, Copy)]
pub struct MenuImportAsk<'ask> {
    /// The menu file, if one was given.
    pub file: Option<&'ask Path>,
    /// The setup's directory, where the default file is.
    pub from: Option<&'ask Path>,
    /// What the top menu is called.
    pub name: &'ask str,
    /// Whether to print what would be added, and add nothing.
    pub is_preview: bool,
}

impl MenuImportAsk<'_> {
    /// Adds the Fluxbox menu file this names to the running vaht's menus, or
    /// prints what would be added.
    #[must_use]
    pub fn run(&self) -> ExitCode {
        match self.add() {
            Ok(text) => {
                terminal::print(&text);
                ExitCode::SUCCESS
            }
            Err(error) => {
                terminal::report_error(&error);
                ExitCode::FAILURE
            }
        }
    }

    /// Converts the menu file and, unless previewing, adds its menus in one
    /// edit; returns what to print.
    fn add(&self) -> anyhow::Result<String> {
        use anyhow::Context as _;
        use vaht_ipc::{Client, MenuEdit, Reply, Request};

        let file = self.file.map_or_else(
            || {
                vaht_import::default_menu_file(
                    &self
                        .from
                        .map_or_else(default_fluxbox_directory, Path::to_path_buf),
                )
            },
            Path::to_path_buf,
        );
        let mut client = Client::connect_from_environment().context("vaht cannot be reached")?;
        let reply = client
            .request(&Request::MenusRead {})
            .context("asking for the menus")?;
        let Reply::Menus {
            menus, built_in, ..
        } = reply
        else {
            anyhow::bail!("vaht did not say what its menus are");
        };
        let taken: Vec<String> = menus
            .iter()
            .chain(&built_in)
            .map(|menu| menu.menu.clone())
            .collect();
        let import = vaht_import::convert_menu_file(&file, self.name, &taken)?;
        if self.is_preview {
            return Ok(format!("{}\n", serde_json::to_string(&import)?));
        }
        let edits = import
            .menus
            .iter()
            .map(|menu| MenuEdit::Set {
                menu: menu.menu.clone(),
                title: menu.title.clone(),
                items: menu.items.clone(),
            })
            .collect();
        let reply = client
            .request(&Request::MenusEdit { edits })
            .context("vaht refused the menus")?;
        let Reply::Done {} = reply else {
            anyhow::bail!("vaht did not say the menus were added");
        };
        let mut output = format!(
            "Added {} from {}; the top menu is `{}`.\nOpen it with `custom-menu {}`, or make the \
         root menu open it: vaht menus opens root {}\nThey wait to be saved: vaht config save\n",
            match import.menus.len() {
                1 => "1 menu".to_owned(),
                count => format!("{count} menus"),
            },
            import.file,
            import.top,
            import.top,
            import.top,
        );
        if !import.notes.is_empty() {
            write!(output, "\nNot converted ({}):\n", import.notes.len())
                .expect("writing to a String cannot fail");
            for note in &import.notes {
                writeln!(output, "{note}").expect("writing to a String cannot fail");
            }
        }
        Ok(output)
    }
}

/// What happened to one style.
enum Outcome {
    /// Written, with this many lines not converted.
    Written(usize),
    /// Left alone: the file exists and `--force` was not given.
    Left,
    /// Failed, or its name was already taken by a style of this run.
    Failed,
}

/// How variants of one style are written: folded into one style with
/// options, or each a style of its own.
#[derive(Debug, Clone, Copy)]
pub struct Folding<'names> {
    /// Whether every variant stays a style of its own.
    pub is_separate: bool,
    /// What the options of a family whose names have several parts are
    /// called, in order.
    pub option_names: &'names [String],
}

/// Whether every line of a style that was not converted is printed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NoteDetail {
    /// Only how many.
    Count,
    /// Each line.
    All,
}

impl NoteDetail {
    /// Returns what a `--notes` flag asks for: every line if it is given.
    #[must_use]
    pub const fn from_notes_flag(is_all: bool) -> Self {
        if is_all { Self::All } else { Self::Count }
    }
}

/// How a run of style conversions treats what is there and what it says.
#[derive(Debug, Clone, Copy)]
pub struct StyleImportOptions {
    /// What is done with a style that exists.
    pub overwrite: Overwrite,
    /// How much is said about lines not converted.
    pub notes: NoteDetail,
}

/// Converts the Fluxbox styles at `paths` (each a style, or a directory of
/// them) into the directory `to`.
///
/// Each makes one `<name>.toml` (variants of one style folded into one, unless
/// `folding` keeps them apart). `options` says whether styles that exist are
/// replaced, and whether every line not converted is printed (one style prints
/// them anyway).
///
/// A style that fails does not stop the others. The exit code is a failure if
/// any failed, or if the one style asked for was left alone.
#[must_use]
pub fn fluxbox_styles(
    paths: &[PathBuf],
    to: &Path,
    options: StyleImportOptions,
    folding: &Folding<'_>,
) -> ExitCode {
    let mut styles = Vec::new();
    for path in paths {
        match vaht_import::find_styles(path) {
            Ok(found) if found.is_empty() => {
                terminal::report_error(&anyhow::anyhow!(
                    "no Fluxbox styles found in {}",
                    path.display()
                ));
                return ExitCode::FAILURE;
            }
            Ok(found) => styles.extend(found),
            Err(error) => {
                terminal::report_error(&anyhow::Error::new(error));
                return ExitCode::FAILURE;
            }
        }
    }
    let sources = styles.len();
    let mut outcomes = Vec::new();
    let mut converted = Vec::new();
    for path in &styles {
        match vaht_import::convert_style(path) {
            Ok(style) => converted.push(style),
            Err(error) => {
                terminal::report_error(
                    &anyhow::Error::new(error).context(path.display().to_string()),
                );
                outcomes.push(Outcome::Failed);
            }
        }
    }
    let unfolded = converted.len();
    if !folding.is_separate {
        converted = vaht_import::fold_variants(converted, folding.option_names);
    }
    let folded = unfolded - converted.len();
    let notes = if sources == 1 {
        NoteDetail::All
    } else {
        options.notes
    };
    let mut writer = StyleWriter {
        to,
        options: StyleImportOptions { notes, ..options },
        taken: HashSet::new(),
    };
    for style in &converted {
        outcomes.push(writer.write(style));
    }
    let written = outcomes
        .iter()
        .filter(|outcome| matches!(outcome, Outcome::Written(_)))
        .count();
    let left = outcomes
        .iter()
        .filter(|outcome| matches!(outcome, Outcome::Left))
        .count();
    let failed = outcomes
        .iter()
        .filter(|outcome| matches!(outcome, Outcome::Failed))
        .count();
    if sources > 1 {
        let notes: usize = outcomes
            .iter()
            .map(|outcome| match outcome {
                Outcome::Written(notes) => *notes,
                Outcome::Left | Outcome::Failed => 0,
            })
            .sum();
        terminal::print(&format!(
            "\nConverted {} in {} ({left} left alone, {failed} failed); {notes} lines not \
             converted{}.\n",
            if folded > 0 {
                format!("{sources} styles into {written}")
            } else {
                format!("{written} of {sources} styles")
            },
            to.display(),
            if options.notes == NoteDetail::All {
                ""
            } else {
                " (--notes lists them)"
            },
        ));
    }
    if failed > 0 || (sources == 1 && left == 1) {
        ExitCode::FAILURE
    } else {
        ExitCode::SUCCESS
    }
}

/// Writes one run's converted styles into a directory.
struct StyleWriter<'run> {
    /// The directory.
    to: &'run Path,
    /// What is done with a style that exists, and how much is said.
    options: StyleImportOptions,
    /// The names written so far, which another style of the run may not
    /// take.
    taken: HashSet<String>,
}

impl StyleWriter<'_> {
    /// Writes the converted `converted` style, printing what happened.
    fn write(&mut self, converted: &vaht_import::ConvertedStyle) -> Outcome {
        if !self.taken.insert(converted.name().to_owned()) {
            terminal::report_error(&anyhow::anyhow!(
                "{}: its name, {}, is taken by another style of this run; convert them separately \
                 or into other directories",
                converted.source().display(),
                converted.name()
            ));
            return Outcome::Failed;
        }
        match converted.write(self.to, self.options.overwrite) {
            Ok(written) => {
                let notes = converted.report().notes().len();
                let mut output = format!("Wrote {}", written.display());
                if converted.variants() > 1 {
                    write!(
                        output,
                        " ({} variants folded into options)",
                        converted.variants()
                    )
                    .expect("writing to a String cannot fail");
                }
                if notes > 0 {
                    write!(output, " ({notes} lines not converted)")
                        .expect("writing to a String cannot fail");
                }
                output.push('\n');
                if self.options.notes == NoteDetail::All && notes > 0 {
                    write!(output, "\n{}\n", converted.report())
                        .expect("writing to a String cannot fail");
                }
                terminal::print(&output);
                Outcome::Written(notes)
            }
            Err(ImportError::Exists(existing)) => {
                terminal::report_error(&anyhow::anyhow!(
                    "{} exists; pass --force to replace it",
                    existing.display()
                ));
                Outcome::Left
            }
            Err(error) => {
                terminal::report_error(
                    &anyhow::Error::new(error).context(converted.source().display().to_string()),
                );
                Outcome::Failed
            }
        }
    }
}

/// Returns `~/.fluxbox`, Fluxbox's own directory.
fn default_fluxbox_directory() -> PathBuf {
    std::env::var_os("HOME").map_or_else(
        || PathBuf::from(".fluxbox"),
        |home| Path::new(&home).join(".fluxbox"),
    )
}

#[cfg(test)]
mod tests {
    #[test]
    fn imported_rules_for_the_run_window_match_the_run_dialog() {
        assert_eq!(
            vaht_import::RUN_DIALOG_APP_ID,
            vaht_dialog::RunDialog::APP_ID
        );
    }
}
