//! Writing a profile's `audio` pattern for a sink, so a person picks which
//! devices it is to find rather than writing a regular expression.

use crate::backend::Sink;

/// A pattern offered for a sink, and what to call it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PatternChoice {
    /// What it finds, for a menu: "Analog output of any USB device".
    pub label: String,
    /// The pattern.
    pub pattern: String,
}

/// A sink's name taken apart: `alsa_output.pci-0000_06_00.6.analog-stereo`
/// is the API `alsa_output`, the address `pci-0000_06_00.6` and the output
/// `analog-stereo`.
#[derive(Debug, Clone, Copy)]
struct NameParts<'name> {
    /// The sound system's part: `alsa_output`, `bluez_output`.
    api: &'name str,
    /// Where the device is: its bus and its place there.
    address: &'name str,
    /// Which of its outputs, as the sound server's profile names it.
    output: &'name str,
}

impl<'name> NameParts<'name> {
    /// Returns `name` taken apart, if it has the three parts.
    fn of(name: &'name str) -> Option<Self> {
        let (api, rest) = name.split_once('.')?;
        let (address, output) = rest.rsplit_once('.')?;
        Some(Self {
            api,
            address,
            output,
        })
    }

    /// Returns the bus the device is on (`pci`, `usb`), if the address
    /// says.
    fn bus(self) -> Option<&'name str> {
        self.address.split_once('-').map(|(bus, _)| bus)
    }

    /// Returns the output without the number that tells apart several of the
    /// same on one card (`hdmi-stereo-extra2` is `hdmi-stereo`).
    ///
    /// Patterns match the start of a name, so this finds every one of them.
    fn output_kind(self) -> &'name str {
        self.output
            .rsplit_once("-extra")
            .filter(|(_, number)| number.chars().all(|digit| digit.is_ascii_digit()))
            .map_or(self.output, |(kind, _)| kind)
    }

    /// Returns what a person calls the sort of device: "internal sound
    /// card", "USB device".
    fn device_words(self) -> String {
        if self.api.starts_with("bluez") {
            return "Bluetooth device".to_owned();
        }
        match self.bus() {
            Some("pci") => "internal sound card".to_owned(),
            Some("usb") => "USB device".to_owned(),
            Some("platform") => "built-in device".to_owned(),
            Some(bus) => format!("{bus} device"),
            None => "device".to_owned(),
        }
    }

    /// Returns what a person calls the output: "Analog output", "HDMI or
    /// `DisplayPort` output".
    fn output_words(self) -> String {
        let kind = self.output_kind();
        let words = if kind.starts_with("analog-surround") {
            "Surround analog output"
        } else if kind.starts_with("analog") {
            "Analog output"
        } else if kind.starts_with("hdmi") {
            "HDMI or DisplayPort output"
        } else if kind.starts_with("iec958") {
            "Digital (S/PDIF) output"
        } else {
            return format!("Output {kind}");
        };
        words.to_owned()
    }
}

/// Names like those of the common sorts of device, which the choices for
/// devices not connected are made from.
///
/// The analog, HDMI and digital outputs of an internal card, a USB device and a
/// Bluetooth one.
const TYPICAL_NAMES: [&str; 5] = [
    "alsa_output.usb-0.analog-stereo",
    "bluez_output.0.1",
    "alsa_output.pci-0.analog-stereo",
    "alsa_output.pci-0.hdmi-stereo",
    "alsa_output.pci-0.iec958-stereo",
];

/// Returns the patterns for the common sorts of device, to offer whether or not
/// one is connected.
///
/// Any USB device, any Bluetooth one, an internal card's analog output, and so
/// on. They are those [`Sink::pattern_choices`] offers for such a device, so
/// the same choice reads the same either way.
#[must_use]
pub fn general_choices() -> Vec<PatternChoice> {
    let mut choices: Vec<PatternChoice> = Vec::new();
    for name in TYPICAL_NAMES {
        let typical = Sink {
            name: name.to_owned(),
            description: String::new(),
        };
        for choice in typical.kind_choices() {
            if !choices.contains(&choice) {
                choices.push(choice);
            }
        }
    }
    choices
}

impl Sink {
    /// Returns the patterns offered for this sink, those finding the fewest
    /// devices first.
    ///
    /// This device alone, then the same output of any device like it, then for
    /// a USB or Bluetooth device any such device at all.
    #[must_use]
    pub fn pattern_choices(&self) -> Vec<PatternChoice> {
        let mut choices = vec![PatternChoice {
            label: "Only this device".to_owned(),
            pattern: self.device_pattern(),
        }];
        choices.extend(self.kind_choices());
        choices
    }

    /// Returns the patterns offered for any device like this sink.
    ///
    /// The same output of any such device, then for a USB or Bluetooth device
    /// any such device at all.
    #[must_use]
    pub fn kind_choices(&self) -> Vec<PatternChoice> {
        let mut choices = Vec::new();
        if let Some(parts) = NameParts::of(&self.name) {
            let api = Self::literal(parts.api);
            let bus = parts
                .bus()
                .map_or_else(String::new, |bus| format!("{}-", Self::literal(bus)));
            let any = format!("Any {}", parts.device_words());
            let is_bluetooth = parts.api.starts_with("bluez");
            if !is_bluetooth {
                choices.push(PatternChoice {
                    label: format!("{} of any {}", parts.output_words(), parts.device_words()),
                    pattern: format!(r"{api}\.{bus}.*\.{}", Self::literal(parts.output_kind())),
                });
            }
            if is_bluetooth || parts.bus() == Some("usb") {
                choices.push(PatternChoice {
                    label: any,
                    pattern: format!(r"{api}\.{bus}"),
                });
            }
        }
        choices
    }

    /// Returns the pattern that matches this sink and no other device.
    #[must_use]
    pub fn device_pattern(&self) -> String {
        // Patterns match the start of a name: the end is said, so that
        // `hdmi-stereo` does not find `hdmi-stereo-extra1` too.
        format!("{}$", Self::literal(&self.name))
    }

    /// Returns `text` as a regular expression matching it alone.
    fn literal(text: &str) -> String {
        // A hyphen means itself outside brackets, and reads better unmarked.
        regex::escape(text).replace(r"\-", "-")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::select;

    /// Returns a sink called `name`.
    fn sink(name: &str) -> Sink {
        Sink {
            name: name.to_owned(),
            description: String::new(),
        }
    }

    /// Returns the labels and patterns offered for `name`.
    fn choices(name: &str) -> Vec<(String, String)> {
        sink(name)
            .pattern_choices()
            .into_iter()
            .map(|choice| (choice.label, choice.pattern))
            .collect()
    }

    /// Returns whether `pattern` finds `name`.
    fn finds(pattern: &str, name: &str) -> bool {
        select::rule(pattern).expect("a pattern").is_match(name)
    }

    #[test]
    fn each_choice_says_what_it_finds_and_finds_the_sink_it_was_made_for() {
        let pairs = |list: &[(&str, &str)]| -> Vec<(String, String)> {
            list.iter()
                .map(|&(label, pattern)| (label.to_owned(), pattern.to_owned()))
                .collect()
        };
        let cases = [
            (
                "alsa_output.pci-0000_06_00.6.analog-stereo",
                pairs(&[
                    (
                        "Only this device",
                        r"alsa_output\.pci-0000_06_00\.6\.analog-stereo$",
                    ),
                    (
                        "Analog output of any internal sound card",
                        r"alsa_output\.pci-.*\.analog-stereo",
                    ),
                ]),
            ),
            (
                "alsa_output.pci-0000_01_00.1.hdmi-stereo-extra2",
                pairs(&[
                    (
                        "Only this device",
                        r"alsa_output\.pci-0000_01_00\.1\.hdmi-stereo-extra2$",
                    ),
                    (
                        "HDMI or DisplayPort output of any internal sound card",
                        r"alsa_output\.pci-.*\.hdmi-stereo",
                    ),
                ]),
            ),
            (
                "alsa_output.usb-Blue_Yeti_REV8-00.analog-stereo",
                pairs(&[
                    (
                        "Only this device",
                        r"alsa_output\.usb-Blue_Yeti_REV8-00\.analog-stereo$",
                    ),
                    (
                        "Analog output of any USB device",
                        r"alsa_output\.usb-.*\.analog-stereo",
                    ),
                    ("Any USB device", r"alsa_output\.usb-"),
                ]),
            ),
            (
                "bluez_output.AA_BB.1",
                pairs(&[
                    ("Only this device", r"bluez_output\.AA_BB\.1$"),
                    ("Any Bluetooth device", r"bluez_output\."),
                ]),
            ),
            (
                "easyeffects_sink",
                pairs(&[("Only this device", "easyeffects_sink$")]),
            ),
        ];
        for (name, expected) in cases {
            assert_eq!(choices(name), expected, "{name}");
            for (_, pattern) in &expected {
                assert!(finds(pattern, name), "{pattern} finds {name}");
            }
        }
    }

    #[test]
    fn the_general_choices_are_those_of_typical_devices_each_once() {
        let labels: Vec<String> = general_choices()
            .into_iter()
            .map(|choice| choice.label)
            .collect();
        assert_eq!(
            labels,
            [
                "Analog output of any USB device",
                "Any USB device",
                "Any Bluetooth device",
                "Analog output of any internal sound card",
                "HDMI or DisplayPort output of any internal sound card",
                "Digital (S/PDIF) output of any internal sound card",
            ]
        );
        let yeti =
            sink("alsa_output.usb-Blue_Microphones_Yeti_Stereo_Microphone_REV8-00.analog-stereo");
        for choice in yeti.kind_choices() {
            assert!(general_choices().contains(&choice), "{choice:?}");
        }
    }

    #[test]
    fn only_this_device_finds_no_other_and_a_kind_finds_the_same_output_elsewhere() {
        let one = sink("alsa_output.pci-0000_01_00.1.hdmi-stereo");
        let patterns: Vec<String> = one
            .pattern_choices()
            .into_iter()
            .map(|choice| choice.pattern)
            .collect();
        let [device, kind] = patterns.as_slice() else {
            panic!("two choices: {patterns:?}");
        };
        let same_card_other_port = "alsa_output.pci-0000_01_00.1.hdmi-stereo-extra1";
        let other_card = "alsa_output.pci-0000_08_00.1.hdmi-stereo";
        assert!(!finds(device, same_card_other_port));
        assert!(!finds(device, other_card));
        assert!(finds(kind, same_card_other_port));
        assert!(finds(kind, other_card));
        assert!(!finds(kind, "alsa_output.pci-0000_06_00.6.analog-stereo"));
    }
}
