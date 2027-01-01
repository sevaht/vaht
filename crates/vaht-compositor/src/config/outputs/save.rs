//! The live layout of the outputs, written as a `[[profile]]` of
//! `outputs.toml`.
//!
//! So what was arranged with a tool (wdisplays, wlr-randr) is kept and can be
//! cycled to.
//!
//! [`profile_table`] is pure: it takes what the outputs are now and returns
//! the table; `ConfigSource::write_profile` puts it in the file.

use toml_edit::{Array, InlineTable, Table, Value, value};

use vaht_ipc::ProfileOutput;

use super::{OutputEntry, OutputMatches, OutputScale, OutputTransform, SdrWhite, Vrr, WantedMode};

/// One connected output as it is now.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct LiveOutput {
    /// Its connector's name.
    pub(crate) connector: String,
    /// Whether it is on.
    pub(crate) is_enabled: bool,
    /// Whether it is the primary output.
    pub(crate) is_primary: bool,
    /// Its mode, while on.
    pub(crate) mode: Option<WantedMode>,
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

/// Returns `values` as an array of one inline table per line.
pub(crate) fn lines(values: Vec<InlineTable>) -> Array {
    lines_of(values.into_iter().map(Value::InlineTable))
}

/// Returns `values` as an array of one value per line.
fn lines_of(values: impl IntoIterator<Item = Value>) -> Array {
    let mut array = Array::new();
    for mut value in values {
        value.decor_mut().set_prefix("\n    ");
        array.push_formatted(value);
    }
    array.set_trailing_comma(true);
    array.set_trailing("\n");
    array
}

impl LiveOutput {
    /// Returns its inline table, it being on: what it takes in the profile,
    /// which names it as `matches` say.
    fn to_table(&self, matches: &OutputMatches) -> InlineTable {
        let mut table = InlineTable::new();
        table.insert("match", self.written_match(matches).into());
        if let Some(mode) = self.mode {
            table.insert("mode", mode.to_string().into());
        }
        let position: Array = self.position.iter().map(|&axis| i64::from(axis)).collect();
        table.insert("position", position.into());
        if (self.scale - 1.0).abs() > f64::EPSILON {
            table.insert("scale", self.scale.into());
        }
        if self.transform != OutputTransform::Normal {
            table.insert("transform", self.transform.name().into());
        }
        if let Some(entry) = &self.entry {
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

    /// Returns its match in the profile, which names it as `matches` say.
    fn written_match(&self, matches: &OutputMatches) -> InlineTable {
        matches.of_connector(&self.connector).to_written()
    }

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

/// What a profile is to say of its outputs.
///
/// That is the entries of its `outputs`, and its candidates for primary if
/// they change.
#[derive(Debug, Clone)]
pub(crate) struct GivenLayout {
    /// The entries, one per line.
    pub(crate) outputs: Array,
    /// The candidates for primary, the primary output first; none to keep
    /// those written.
    pub(crate) primary: Option<Array>,
}

/// The parts of a profile a given layout is written over.
///
/// They are its entries and its candidates for primary, as written now.
#[derive(Debug, Clone, Copy)]
pub(crate) struct WrittenLayout<'profile> {
    /// The entries of its `outputs`.
    pub(crate) outputs: &'profile [InlineTable],
    /// Its `primary` list.
    pub(crate) primary: &'profile [Value],
}

impl WrittenLayout<'_> {
    /// Returns what sets the outputs up as `layout` says, over these.
    ///
    /// An output that is one of the profile's entries keeps what else it says
    /// (its match, VRR, HDR); one it turned off is given an entry, matching it
    /// as `matches` say; the primary output goes first among the candidates.
    ///
    /// # Errors
    ///
    /// Returns what is wrong for a person: an output that is neither one of the
    /// profile's nor connected, or none on.
    pub(crate) fn given(
        self,
        layout: &[ProfileOutput],
        matches: &OutputMatches,
    ) -> Result<GivenLayout, String> {
        let mut entries = Vec::new();
        let mut primary = None;
        for output in layout.iter().filter(|output| output.is_enabled) {
            let mut entry =
                if let Some(entry) = output.entry.and_then(|index| self.outputs.get(index)) {
                    entry.clone()
                } else {
                    let connector = output.connector.as_deref().ok_or_else(|| {
                        format!(
                            "{} is neither one of the profile's outputs nor connected",
                            output.label
                        )
                    })?;
                    let mut entry = InlineTable::new();
                    entry.insert("match", matches.of_connector(connector).to_written().into());
                    entry
                };
            set_up(&mut entry, output);
            entry.fmt();
            entry.decor_mut().clear();
            if output.is_primary {
                primary = entry.get("match").cloned();
            }
            entries.push(entry);
        }
        if entries.is_empty() {
            return Err("a profile turns at least one output on".to_owned());
        }
        let primary = primary.map(|primary| {
            let same = |matcher: &Value| matcher.to_string().trim() == primary.to_string().trim();
            let others = self.primary.iter().filter(|matcher| !same(matcher));
            lines_of(std::iter::once(primary.clone()).chain(others.cloned()))
        });
        Ok(GivenLayout {
            outputs: lines(entries),
            primary,
        })
    }
}

/// Makes `entry` set its output up as `output` says, writing only what
/// differs from what an entry means unsaid.
fn set_up(entry: &mut InlineTable, output: &ProfileOutput) {
    match output.mode {
        Some(mode) => {
            entry.insert("mode", mode.to_string().into());
        }
        None => {
            entry.remove("mode");
        }
    }
    match output.position {
        Some(position) => {
            let position: Array = position.iter().map(|&axis| i64::from(axis)).collect();
            entry.insert("position", position.into());
        }
        None => {
            entry.remove("position");
        }
    }
    if (output.scale - 1.0).abs() > f64::EPSILON {
        entry.insert("scale", output.scale.into());
    } else {
        entry.remove("scale");
    }
    if output.transform == OutputTransform::Normal {
        entry.remove("transform");
    } else {
        entry.insert("transform", output.transform.name().into());
    }
    entry.remove("enabled");
}

/// Returns the `[[profile]]` named `name` for `outputs` as they are now, which
/// it names as `matches` say.
///
/// It is applied by itself when the outputs on now are connected, with them
/// set up as they are and the rest off, and the primary output first among
/// the candidates for primary.
pub(crate) fn profile_table(name: &str, outputs: &[LiveOutput], matches: &OutputMatches) -> Table {
    let mut on: Vec<&LiveOutput> = outputs.iter().filter(|output| output.is_enabled).collect();
    // The leftmost, then topmost, as the candidates go when none is primary.
    on.sort_by_key(|output| (output.position[0], output.position[1]));
    let mut candidates = on.clone();
    candidates.sort_by_key(|output| !output.is_primary);
    let mut table = Table::new();
    table["name"] = value(name);
    table["when_connected"] = value(lines(
        on.iter()
            .map(|output| output.written_match(matches))
            .collect(),
    ));
    table["primary"] = value(lines(
        candidates
            .iter()
            .map(|output| output.written_match(matches))
            .collect(),
    ));
    table["outputs"] = value(lines(
        on.iter().map(|output| output.to_table(matches)).collect(),
    ));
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
            mode: WantedMode::parse("1920x1080@60"),
            position: [x, 0],
            scale: 1.0,
            transform: OutputTransform::Normal,
            entry: None,
        }
    }

    /// What outputs not saying what they are are found by: their connectors.
    fn by_connector() -> OutputMatches {
        OutputMatches::of(&[], None)
    }

    /// The text of `outputs` as a profile `desk` in a document.
    fn written(outputs: &[LiveOutput]) -> String {
        let mut document = DocumentMut::new();
        let mut profiles = toml_edit::ArrayOfTables::new();
        profiles.push(profile_table("desk", outputs, &by_connector()));
        document["profile"] = toml_edit::Item::ArrayOfTables(profiles);
        document.to_string()
    }

    #[test]
    fn two_outputs_become_a_profile_that_reads_back() {
        let laptop = LiveOutput {
            is_enabled: false,
            ..on("eDP-1", 0, false)
        };
        let text = written(&[on("DP-2", 1920, false), laptop, on("HDMI-A-1", 0, true)]);
        // The output that is off is not needed for the profile to apply itself.
        assert_eq!(
            text,
            "[[profile]]\n\
             name = \"desk\"\n\
             when_connected = [\n    { connector = \"HDMI-A-1\" },\n    { connector = \"DP-2\" },\n\
             ]\n\
             primary = [\n    { connector = \"HDMI-A-1\" },\n    { connector = \"DP-2\" },\n]\n\
             outputs = [\n    { match = { connector = \"HDMI-A-1\" }, mode = \"1920x1080@60\", \
             position = [0, 0] },\n    \
             { match = { connector = \"DP-2\" }, mode = \"1920x1080@60\", position = [1920, 0] },\n\
             ]\n"
        );
        let settings: super::super::OutputSettings =
            toml::from_str(&text).expect("the test's TOML is well-formed");
        assert_eq!(settings.profiles()[0].name(), "desk");
    }

    #[test]
    fn what_is_off_is_left_out_and_the_rest_is_written_when_it_differs() {
        let mut turned = on("DP-2", 0, true);
        turned.scale = 1.5;
        turned.transform = OutputTransform::Turned90;
        turned.mode = WantedMode::parse("2560x1440@59.951");
        let mut off = on("eDP-1", 0, false);
        off.is_enabled = false;
        off.mode = None;
        let text = written(&[turned, off]);
        assert!(!text.contains("eDP-1"), "{text}");
        assert!(text.contains("mode = \"2560x1440@59.951\""), "{text}");
        assert!(text.contains("scale = 1.5"), "{text}");
        assert!(text.contains("transform = \"90\""), "{text}");
        let settings: super::super::OutputSettings =
            toml::from_str(&text).expect("the test's TOML is well-formed");
        assert_eq!(settings.profiles().len(), 1);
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
        let _: super::super::OutputSettings =
            toml::from_str(&text).expect("the test's TOML is well-formed");
    }

    /// An output of a given layout: on, at `position`, the profile's entry
    /// `entry` if it is one.
    fn given(entry: Option<usize>, connector: &str, position: [i32; 2]) -> ProfileOutput {
        ProfileOutput {
            entry,
            label: connector.to_owned(),
            table: connector.to_owned(),
            connector: Some(connector.to_owned()),
            is_enabled: true,
            mode: None,
            position: Some(position),
            scale: 1.0,
            transform: OutputTransform::Normal,
            is_primary: false,
        }
    }

    #[test]
    fn a_given_layout_keeps_what_an_entry_says_besides_and_puts_the_primary_first() {
        let written: InlineTable = "{ match = { make = \"Dell\" }, vrr = \"off\", scale = 2.0 }"
            .parse::<Value>()
            .expect("an inline table")
            .as_inline_table()
            .cloned()
            .expect("an inline table");
        let candidates: Vec<Value> = vec!["{ make = \"Dell\" }".parse().expect("a value")];
        let mut second = given(None, "HDMI-A-1", [2560, 0]);
        second.is_primary = true;
        let layout = WrittenLayout {
            outputs: &[written],
            primary: &candidates,
        }
        .given(&[given(Some(0), "DP-2", [0, 0]), second], &by_connector())
        .expect("the test's layout suits the file");
        assert_eq!(
            layout.outputs.to_string(),
            "[\n    { match = { make = \"Dell\" }, vrr = \"off\", position = [0, 0] },\n    \
             { match = { connector = \"HDMI-A-1\" }, position = [2560, 0] },\n]"
        );
        assert_eq!(
            layout
                .primary
                .expect("the test's layout changes the primary output")
                .to_string(),
            "[\n    { connector = \"HDMI-A-1\" },\n    { make = \"Dell\" },\n]"
        );
    }

    #[test]
    fn a_given_layout_needs_an_output_on_and_a_new_one_connected() {
        let mut off = given(None, "DP-2", [0, 0]);
        off.is_enabled = false;
        let none = WrittenLayout {
            outputs: &[],
            primary: &[],
        };
        assert!(none.given(&[off], &by_connector()).is_err());
        let mut gone = given(None, "DP-3", [0, 0]);
        gone.connector = None;
        assert!(none.given(&[gone], &by_connector()).is_err());
    }
}
