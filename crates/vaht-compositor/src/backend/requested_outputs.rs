//! The outputs a vaht without hardware of its own is asked to have.
//!
//! Nested in a window or headless, vaht has as many outputs as it is told
//! ([`RequestedOutputs`], `vaht --outputs`), each of a size and, if wanted, a
//! name by which `outputs.toml` and commands know it.

use std::fmt;
use std::str::FromStr;

use smithay::utils::{Physical, Size};

/// The outputs asked for, in order from the left; at least one.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RequestedOutputs {
    /// Each output: either all have a name, or none has.
    outputs: Vec<RequestedOutput>,
}

/// One output asked for.
#[derive(Debug, Clone, PartialEq, Eq)]
struct RequestedOutput {
    /// What it is to be called, if that was said.
    name: Option<String>,
    /// How large it is, in pixels.
    size: Size<i32, Physical>,
}

/// An output of a backend that makes its own.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct NamedOutput {
    /// Its connector, as clients and the configuration see it.
    pub(crate) name: String,
    /// How large it is, in pixels.
    pub(crate) size: Size<i32, Physical>,
}

/// Why a list of outputs could not be read.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum RequestedOutputsError {
    /// A size is not a width and a height.
    #[error("\"{0}\" is not a size such as 1920x1080")]
    Size(String),
    /// An output has an empty name, or one with a space in it.
    #[error("\"{0}\" is not a name for an output")]
    Name(String),
    /// Two outputs have one name.
    #[error("two outputs are named {0}")]
    Repeated(String),
    /// Some outputs have a name and some have none.
    #[error("name every output or none of them")]
    PartlyNamed,
}

impl RequestedOutputs {
    /// Returns the outputs, those without a name called `prefix` and their
    /// number from 1: `HEADLESS-1`.
    pub(crate) fn named(&self, prefix: &str) -> Vec<NamedOutput> {
        self.outputs
            .iter()
            .zip(1..)
            .map(|(output, number)| NamedOutput {
                name: output
                    .name
                    .clone()
                    .unwrap_or_else(|| format!("{prefix}-{number}")),
                size: output.size,
            })
            .collect()
    }

    /// Reads a size such as `1920x1080`, both numbers above 0.
    ///
    /// # Errors
    ///
    /// Returns an error if `text` is not one.
    pub(crate) fn parse_size(text: &str) -> Result<Size<i32, Physical>, RequestedOutputsError> {
        text.split_once('x')
            .and_then(|(width, height)| Some((width.parse().ok()?, height.parse().ok()?)))
            .filter(|(width, height): &(i32, i32)| *width > 0 && *height > 0)
            .map(Size::from)
            .ok_or_else(|| RequestedOutputsError::Size(text.to_owned()))
    }
}

impl fmt::Display for RequestedOutputs {
    /// Writes them as they are read: `left=960x600,right=960x600`.
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        for (index, output) in self.outputs.iter().enumerate() {
            if index > 0 {
                formatter.write_str(",")?;
            }
            if let Some(name) = &output.name {
                write!(formatter, "{name}=")?;
            }
            write!(formatter, "{}x{}", output.size.w, output.size.h)?;
        }
        Ok(())
    }
}

impl FromStr for RequestedOutputs {
    type Err = RequestedOutputsError;

    /// Reads sizes separated by commas, each with a name and `=` before it or
    /// none with one: `1920x1080,1280x1024`, or `left=960x600,right=960x600`.
    fn from_str(text: &str) -> Result<Self, Self::Err> {
        let mut outputs: Vec<RequestedOutput> = Vec::new();
        for item in text.split(',').map(str::trim) {
            let (name, size) = match item.split_once('=') {
                Some((name, size)) => (Some(name), size),
                None => (None, item),
            };
            if let Some(name) = name {
                if name.is_empty() || name.contains(char::is_whitespace) {
                    return Err(RequestedOutputsError::Name(name.to_owned()));
                }
                if outputs
                    .iter()
                    .any(|known| known.name.as_deref() == Some(name))
                {
                    return Err(RequestedOutputsError::Repeated(name.to_owned()));
                }
            }
            outputs.push(RequestedOutput {
                name: name.map(str::to_owned),
                size: Self::parse_size(size)?,
            });
        }
        let named_count = outputs
            .iter()
            .filter(|output| output.name.is_some())
            .count();
        if named_count != 0 && named_count != outputs.len() {
            return Err(RequestedOutputsError::PartlyNamed);
        }
        Ok(Self { outputs })
    }
}

#[cfg(test)]
mod tests {
    use rstest::rstest;

    use super::*;

    #[rstest]
    #[case::sizes("1920x1080, 1280x1024", &[("TEST-1", 1920, 1080), ("TEST-2", 1280, 1024)])]
    #[case::one("800x600", &[("TEST-1", 800, 600)])]
    #[case::names("left=960x600,right=640x480", &[("left", 960, 600), ("right", 640, 480)])]
    fn outputs_have_their_names_or_numbers(
        #[case] written: &str,
        #[case] expected: &[(&str, i32, i32)],
    ) {
        let read: RequestedOutputs = written.parse().expect(written);
        let expected: Vec<NamedOutput> = expected
            .iter()
            .map(|&(name, width, height)| NamedOutput {
                name: name.to_owned(),
                size: Size::from((width, height)),
            })
            .collect();
        assert_eq!(read.named("TEST"), expected);
    }

    #[rstest]
    #[case::nothing("", RequestedOutputsError::Size(String::new()))]
    #[case::no_height("1920", RequestedOutputsError::Size("1920".to_owned()))]
    #[case::zero("1920x0", RequestedOutputsError::Size("1920x0".to_owned()))]
    #[case::no_name("=800x600", RequestedOutputsError::Name(String::new()))]
    #[case::twice("a=8x6,a=8x6", RequestedOutputsError::Repeated("a".to_owned()))]
    #[case::partly("a=8x6,8x6", RequestedOutputsError::PartlyNamed)]
    fn mistakes_are_explained(#[case] written: &str, #[case] expected: RequestedOutputsError) {
        assert_eq!(written.parse::<RequestedOutputs>(), Err(expected));
    }

    #[rstest]
    #[case::sizes("1920x1080,1280x1024")]
    #[case::names("left=960x600,right=640x480")]
    fn outputs_are_written_as_they_are_read(#[case] written: &str) {
        let read: RequestedOutputs = written.parse().expect(written);
        assert_eq!(read.to_string(), written);
    }
}
