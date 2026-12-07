//! The live layout of the outputs, written as a `[[profile]]` of
//! `outputs.toml`, so what was arranged with a tool (wdisplays, wlr-randr)
//! is kept and can be cycled to.
//!
//! [`profile_table`] is pure: it takes what the outputs are now and returns
//! the table; `ConfigSource::write_profile` puts it in the file.

use toml_edit::{Array, InlineTable, Table, Value, value};

use super::{OutputEntry, OutputMode, OutputScale, OutputTransform, SdrWhite, Vrr};

/// One connected output as it is now.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct LiveOutput {
    /// Its connector's name, which the profile finds it by.
    pub(crate) connector: String,
    /// Whether it is on.
    pub(crate) is_enabled: bool,
    /// Whether it is the primary output.
    pub(crate) is_primary: bool,
    /// Its mode, while on.
    pub(crate) mode: Option<OutputMode>,
    /// Where its corner is in the layout.
    pub(crate) position: [i32; 2],
    /// How much larger everything is drawn on it.
    pub(crate) scale: f64,
    /// How it is turned.
    pub(crate) transform: OutputTransform,
    /// The entry of `outputs.toml` it follows now, whose settings a layout
    /// does not show (adaptive sync, HDR) are kept.
    pub(crate) entry: Option<OutputEntry>,
}

/// Returns the connector matcher `{ connector = "..." }`.
fn matcher(connector: &str) -> InlineTable {
    let mut table = InlineTable::new();
    table.insert("connector", connector.into());
    table
}

/// Returns `values` as an array of one inline table per line.
fn lines(values: Vec<InlineTable>) -> Array {
    let mut array = Array::new();
    for mut table in values {
        table.decor_mut().set_prefix("\n    ");
        array.push_formatted(Value::InlineTable(table));
    }
    array.set_trailing_comma(true);
    array.set_trailing("\n");
    array
}

/// Returns the inline table for `output`, which is on: what it takes in the
/// profile.
fn entry_of(output: &LiveOutput) -> InlineTable {
    let mut table = InlineTable::new();
    table.insert("match", matcher(&output.connector).into());
    if let Some(mode) = output.mode {
        table.insert("mode", mode.to_string().into());
    }
    let position: Array = output
        .position
        .iter()
        .map(|&axis| i64::from(axis))
        .collect();
    table.insert("position", position.into());
    if (output.scale - 1.0).abs() > f64::EPSILON {
        table.insert("scale", output.scale.into());
    }
    if output.transform != OutputTransform::Normal {
        table.insert("transform", output.transform.name().into());
    }
    if let Some(entry) = &output.entry {
        match entry.vrr {
            Vrr::Fullscreen => {}
            Vrr::Off => {
                table.insert("vrr", "off".into());
            }
            Vrr::On => {
                table.insert("vrr", "on".into());
            }
        }
        if entry.hdr {
            table.insert("hdr", true.into());
            if entry.sdr_white != SdrWhite::default() {
                table.insert("sdr_white", i64::from(entry.sdr_white.0).into());
            }
            if let Some(peak) = entry.hdr_peak {
                table.insert("hdr_peak", i64::from(peak.0).into());
            }
        }
    }
    table
}

impl LiveOutput {
    /// Returns the entry that sets it up as it is, keeping what the entry it
    /// follows says besides.
    pub(crate) fn to_entry(&self) -> OutputEntry {
        let mut entry = self
            .entry
            .clone()
            .unwrap_or_else(|| OutputEntry::for_connector(&self.connector));
        entry.matcher = OutputEntry::for_connector(&self.connector).matcher;
        entry.enabled = self.is_enabled;
        entry.primary = self.is_primary;
        entry.mode = self.mode;
        entry.position = Some(self.position);
        entry.scale = OutputScale::new(self.scale);
        entry.transform = self.transform;
        entry
    }
}

/// Returns the `[[profile]]` named `name` for `outputs` as they are now.
///
/// It is applied by itself when the same outputs are connected, with the ones
/// on set up as they are and the rest off, and the primary output first among
/// the candidates for primary.
pub(crate) fn profile_table(name: &str, outputs: &[LiveOutput]) -> Table {
    let mut on: Vec<&LiveOutput> = outputs.iter().filter(|output| output.is_enabled).collect();
    // The leftmost, then topmost, as the candidates go when none is primary.
    on.sort_by_key(|output| (output.position[0], output.position[1]));
    let mut candidates = on.clone();
    candidates.sort_by_key(|output| !output.is_primary);
    let mut table = Table::new();
    table["name"] = value(name);
    table["when_connected"] = value(lines(
        outputs
            .iter()
            .map(|output| matcher(&output.connector))
            .collect(),
    ));
    table["primary"] = value(lines(
        candidates
            .iter()
            .map(|output| matcher(&output.connector))
            .collect(),
    ));
    table["outputs"] = value(lines(on.iter().map(|output| entry_of(output)).collect()));
    table
}

#[cfg(test)]
mod tests {
    use toml_edit::DocumentMut;

    use super::*;

    /// An output that is on, 1920 wide, at `x`.
    fn on(connector: &str, x: i32, is_primary: bool) -> LiveOutput {
        LiveOutput {
            connector: connector.to_owned(),
            is_enabled: true,
            is_primary,
            mode: OutputMode::parse("1920x1080@60"),
            position: [x, 0],
            scale: 1.0,
            transform: OutputTransform::Normal,
            entry: None,
        }
    }

    /// The text of `outputs` as a profile `desk` in a document.
    fn written(outputs: &[LiveOutput]) -> String {
        let mut document = DocumentMut::new();
        let mut profiles = toml_edit::ArrayOfTables::new();
        profiles.push(profile_table("desk", outputs));
        document["profile"] = toml_edit::Item::ArrayOfTables(profiles);
        document.to_string()
    }

    #[test]
    fn two_outputs_become_a_profile_that_reads_back() {
        let text = written(&[on("DP-2", 1920, false), on("HDMI-A-1", 0, true)]);
        assert_eq!(
            text,
            "[[profile]]\n\
             name = \"desk\"\n\
             when_connected = [\n    { connector = \"DP-2\" },\n    { connector = \"HDMI-A-1\" },\n]\n\
             primary = [\n    { connector = \"HDMI-A-1\" },\n    { connector = \"DP-2\" },\n]\n\
             outputs = [\n    { match = { connector = \"HDMI-A-1\" }, mode = \"1920x1080@60\", position = [0, 0] },\n    \
             { match = { connector = \"DP-2\" }, mode = \"1920x1080@60\", position = [1920, 0] },\n]\n"
        );
        let settings: super::super::OutputSettings = toml::from_str(&text).expect("valid");
        assert_eq!(settings.profile_names().collect::<Vec<_>>(), ["desk"]);
    }

    #[test]
    fn what_is_off_is_connected_but_not_listed_and_the_rest_is_written_when_it_differs() {
        let mut turned = on("DP-2", 0, true);
        turned.scale = 1.5;
        turned.transform = OutputTransform::Turned90;
        turned.mode = OutputMode::parse("2560x1440@59.951");
        let mut off = on("eDP-1", 0, false);
        off.is_enabled = false;
        off.mode = None;
        let text = written(&[turned, off]);
        assert!(text.contains("{ connector = \"eDP-1\" }"), "{text}");
        assert!(
            !text.contains("match = { connector = \"eDP-1\" }"),
            "{text}"
        );
        assert!(text.contains("mode = \"2560x1440@59.951\""), "{text}");
        assert!(text.contains("scale = 1.5"), "{text}");
        assert!(text.contains("transform = \"90\""), "{text}");
        let settings: super::super::OutputSettings = toml::from_str(&text).expect("valid");
        assert_eq!(settings.profile_names().count(), 1);
    }

    #[test]
    fn what_a_layout_does_not_show_is_kept_from_the_entry_the_output_follows() {
        let mut output = on("DP-2", 0, true);
        let mut entry = OutputEntry::for_connector("DP-2");
        entry.vrr = Vrr::Off;
        entry.hdr = true;
        output.entry = Some(entry);
        let text = written(&[output]);
        assert!(text.contains("vrr = \"off\""), "{text}");
        assert!(text.contains("hdr = true"), "{text}");
        let _: super::super::OutputSettings = toml::from_str(&text).expect("valid");
    }
}
