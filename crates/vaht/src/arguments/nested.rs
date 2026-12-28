//! `vaht nested`: a vaht in a window, with its own configuration.

use std::ffi::OsString;
use std::path::PathBuf;

use vaht_compositor::RequestedOutputs;

use crate::nested::{AfterCommand, NestedOptions, NestedView};

/// What `vaht nested` is given.
#[derive(Debug, Clone, clap::Args)]
pub struct NestedArguments {
    /// The configuration it uses and saves, laid out as `~/.config/vaht`; the
    /// built-in one, saved nowhere, without it.
    directory: Option<PathBuf>,
    /// Its outputs from the left: `left=960x600,right=960x600`, or their sizes
    /// alone.
    #[arg(
        long = "outputs",
        value_name = "SIZES",
        default_value = "left=960x600,right=960x600"
    )]
    nested_outputs: RequestedOutputs,
    /// Shows it nowhere: to try a script out.
    #[arg(long)]
    headless: bool,
    /// Keeps it open when the command has ended, until its window is closed.
    #[arg(long, requires = "command")]
    stay: bool,
    /// What to run in it, after `--`: a script, or a program with its
    /// arguments. It ends when that does.
    #[arg(last = true, value_name = "COMMAND")]
    command: Vec<OsString>,
}

impl NestedArguments {
    /// Returns how to run it.
    #[must_use]
    pub fn options(&self) -> NestedOptions {
        NestedOptions {
            configuration: self.directory.clone(),
            outputs: self.nested_outputs.clone(),
            view: if self.headless {
                NestedView::Headless
            } else {
                NestedView::Window
            },
            command: self.command.clone(),
            after_command: if self.stay {
                AfterCommand::Stay
            } else {
                AfterCommand::End
            },
        }
    }
}
