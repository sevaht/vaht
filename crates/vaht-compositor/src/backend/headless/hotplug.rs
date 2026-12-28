//! Simulated outputs coming and going, for tests.
//!
//! With `VAHT_HEADLESS_OUTPUTS_FILE` set, the headless backend's outputs are
//! the ones that file lists, one `NAME WIDTHxHEIGHT` a line, and rewriting
//! it plugs in, unplugs and changes them as a real output would. What the
//! file asks for ([`OutputList`]) and what that changes ([`OutputList::changes_from`])
//! are plain values; the watch on the file only reads it in.

use std::path::Path;

use smithay::reexports::calloop::LoopHandle;

use crate::Compositor;
use crate::backend::RequestedOutputs;
use crate::backend::requested_outputs::NamedOutput;
use crate::file_watch::{FileWatch, FileWatchError};
use crate::resources::ResourceLedger;

/// The outputs a file asks for, in order.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub(crate) struct OutputList {
    /// Each output, by its name and size.
    outputs: Vec<NamedOutput>,
}

/// What changes to make one list of outputs another.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub(crate) struct OutputListChanges {
    /// The names of the outputs to remove.
    pub(crate) removed: Vec<String>,
    /// The outputs to add, by name and size.
    pub(crate) added: Vec<NamedOutput>,
    /// The outputs whose size changed, by name and new size.
    pub(crate) resized: Vec<NamedOutput>,
}

/// A watch on the outputs file; dropping it stops watching.
#[derive(Debug)]
pub(crate) struct OutputFileWatch {
    /// The file's watch.
    _watch: FileWatch<Compositor>,
}

impl OutputList {
    /// Reads `text`: one `NAME WIDTHxHEIGHT` a line, blank lines and lines
    /// starting with `#` skipped.
    ///
    /// # Errors
    ///
    /// Returns the first line that is not one, or a name given twice.
    pub(crate) fn parse(text: &str) -> Result<Self, String> {
        let mut outputs: Vec<NamedOutput> = Vec::new();
        for line in text.lines().map(str::trim) {
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            let mut words = line.split_whitespace();
            let (Some(name), Some(size), None) = (words.next(), words.next(), words.next()) else {
                return Err(format!("\"{line}\" is not NAME WIDTHxHEIGHT"));
            };
            let size = RequestedOutputs::parse_size(size).map_err(|error| error.to_string())?;
            if outputs.iter().any(|known| known.name == name) {
                return Err(format!("{name} is listed twice"));
            }
            outputs.push(NamedOutput {
                name: name.to_owned(),
                size,
            });
        }
        Ok(Self { outputs })
    }

    /// Returns the outputs listed, in order.
    pub(crate) fn into_outputs(self) -> Vec<NamedOutput> {
        self.outputs
    }

    /// Returns what turns `current` into this list.
    pub(crate) fn changes_from(&self, current: &[NamedOutput]) -> OutputListChanges {
        let removed = current
            .iter()
            .filter(|known| !self.outputs.iter().any(|wanted| wanted.name == known.name))
            .map(|known| known.name.clone())
            .collect();
        let mut added = Vec::new();
        let mut resized = Vec::new();
        for wanted in &self.outputs {
            match current.iter().find(|known| known.name == wanted.name) {
                None => added.push(wanted.clone()),
                Some(known) if known.size != wanted.size => resized.push(wanted.clone()),
                Some(_) => {}
            }
        }
        OutputListChanges {
            removed,
            added,
            resized,
        }
    }
}

impl OutputFileWatch {
    /// Starts watching the file at `path`; the compositor hears of each
    /// change.
    ///
    /// # Errors
    ///
    /// Returns why the file's directory cannot be watched.
    pub(crate) fn start(
        handle: &LoopHandle<'static, Compositor>,
        ledger: &ResourceLedger,
        path: &Path,
    ) -> Result<Self, FileWatchError> {
        let file = path.to_owned();
        let watch = FileWatch::start(
            handle,
            ledger,
            path,
            "headless outputs",
            move |compositor| {
                compositor.reread_headless_outputs(&file);
            },
        )?;
        Ok(Self { _watch: watch })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Returns the output `name` of `width` by `height`.
    fn entry(name: &str, width: i32, height: i32) -> NamedOutput {
        NamedOutput {
            name: name.to_owned(),
            size: (width, height).into(),
        }
    }

    #[test]
    fn a_list_reads_one_output_a_line() {
        let list = OutputList::parse("# a desk\nLEFT 1920x1080\n\nRIGHT 1280x720\n")
            .expect("the test's input is well-formed");
        assert_eq!(
            list.into_outputs(),
            [entry("LEFT", 1920, 1080), entry("RIGHT", 1280, 720)]
        );
    }

    #[test]
    fn mistakes_in_a_list_are_explained() {
        assert!(OutputList::parse("LEFT").is_err());
        assert!(OutputList::parse("LEFT 0x10").is_err());
        assert!(OutputList::parse("LEFT 10x10\nLEFT 20x20").is_err());
    }

    #[test]
    fn changes_say_what_was_plugged_unplugged_and_resized() {
        let current = [entry("A", 800, 600), entry("B", 640, 480)];
        let wanted =
            OutputList::parse("B 1024x768\nC 320x240").expect("the test's input is well-formed");
        assert_eq!(
            wanted.changes_from(&current),
            OutputListChanges {
                removed: vec!["A".to_owned()],
                added: vec![entry("C", 320, 240)],
                resized: vec![entry("B", 1024, 768)],
            }
        );
    }
}
