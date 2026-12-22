//! The sound server, as `vaht-audio` asks it: the sinks there are, the
//! default one, and setting it.

use std::process::Command;

use anyhow::{Context as _, Result, bail};

/// An audio sink.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Sink {
    /// Its name, as the sound server calls it, such as
    /// `alsa_output.pci-0000_06_00.6.analog-stereo`.
    pub name: String,
    /// What to call a sink for a person, such as "Built-in Audio Analog
    /// Stereo".
    ///
    /// It is the sink's name where the server says nothing else.
    pub description: String,
}

/// What `vaht-audio` needs of the sound server.
pub trait Backend {
    /// Returns the sinks there are, in the order the server lists them.
    ///
    /// # Errors
    ///
    /// Returns an error if the server cannot be asked.
    fn sinks(&self) -> Result<Vec<Sink>>;

    /// Returns the name of the default sink.
    ///
    /// # Errors
    ///
    /// Returns an error if the server cannot be asked.
    fn default_sink(&self) -> Result<String>;

    /// Makes the sink called `name` the default.
    ///
    /// # Errors
    ///
    /// Returns an error if the server cannot be told.
    fn set_default_sink(&self, name: &str) -> Result<()>;
}

/// The sound server through `pactl`: `PulseAudio`, or `PipeWire`'s pulse server.
#[derive(Debug, Clone, Default)]
pub struct Pactl;

impl Pactl {
    /// Runs `pactl` with `arguments` and returns what it printed.
    fn run(arguments: &[&str]) -> Result<String> {
        #[expect(
            clippy::disallowed_methods,
            reason = "the output of pactl is read: it is no program Launcher starts for a user"
        )]
        let output = Command::new("pactl")
            .args(arguments)
            .output()
            .context("could not run pactl (the libpulse package)")?;
        if !output.status.success() {
            bail!(
                "pactl {} failed: {}",
                arguments.join(" "),
                String::from_utf8_lossy(&output.stderr).trim()
            );
        }
        Ok(String::from_utf8_lossy(&output.stdout).into_owned())
    }

    /// Reads the sinks out of the JSON `pactl -f json list sinks` prints.
    ///
    /// They are those on a sound card (`alsa.card`) or a Bluetooth device,
    /// which are the ones with speakers; not the virtual ones programs make.
    ///
    /// # Errors
    ///
    /// Returns an error if `json` is not that list.
    pub fn parse_sinks(json: &str) -> Result<Vec<Sink>> {
        let listed: serde_json::Value =
            serde_json::from_str(json).context("pactl did not print JSON")?;
        let listed = listed.as_array().context("pactl did not print a list")?;
        Ok(listed
            .iter()
            .filter_map(|sink| {
                let name = sink.get("name")?.as_str()?;
                let properties = sink.get("properties")?;
                let is_card = properties.get("alsa.card").is_some();
                let is_bluetooth = properties
                    .get("device.api")
                    .and_then(serde_json::Value::as_str)
                    .is_some_and(|api| api.starts_with("bluez"));
                let description = sink
                    .get("description")
                    .and_then(serde_json::Value::as_str)
                    .unwrap_or(name);
                (is_card || is_bluetooth).then(|| Sink {
                    name: name.to_owned(),
                    description: description.to_owned(),
                })
            })
            .collect())
    }
}

impl Backend for Pactl {
    fn sinks(&self) -> Result<Vec<Sink>> {
        Self::parse_sinks(&Self::run(&["-f", "json", "list", "sinks"])?)
    }

    fn default_sink(&self) -> Result<String> {
        Ok(Self::run(&["get-default-sink"])?.trim().to_owned())
    }

    fn set_default_sink(&self, name: &str) -> Result<()> {
        Self::run(&["set-default-sink", name]).map(drop)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sinks_on_a_card_or_a_bluetooth_device_are_listed_and_virtual_ones_are_not() {
        let json = r#"[
            {"index": 54, "name": "alsa_output.usb-Blue.analog-stereo",
             "properties": {"alsa.card": "0", "device.api": "alsa"}},
            {"index": 56, "name": "bluez_output.AA_BB.1",
             "properties": {"device.api": "bluez5"}},
            {"index": 60, "name": "easyeffects_sink",
             "properties": {"device.api": "virtual"}},
            {"index": 61, "properties": {"alsa.card": "1"}}
        ]"#;
        let names: Vec<String> = Pactl::parse_sinks(json)
            .expect("a list")
            .into_iter()
            .map(|sink| sink.name)
            .collect();
        assert_eq!(
            names,
            ["alsa_output.usb-Blue.analog-stereo", "bluez_output.AA_BB.1"]
        );
    }

    #[test]
    fn something_that_is_not_a_list_of_sinks_is_an_error() {
        assert!(Pactl::parse_sinks("not json").is_err());
        assert!(Pactl::parse_sinks("{}").is_err());
    }
}
