//! Writing a profile's `audio` pattern for a sink, so a person picks a
//! device rather than writing a regular expression.

use crate::backend::Sink;

impl Sink {
    /// Returns the pattern that matches this sink and no other device.
    #[must_use]
    pub fn device_pattern(&self) -> String {
        Self::literal(&self.name)
    }

    /// Returns the pattern that matches any sink of this one's kind: the
    /// same sort of device with the same output, wherever it is plugged in.
    ///
    /// `alsa_output.pci-0000_06_00.6.analog-stereo` gives
    /// `alsa_output\.pci-.*\.analog-stereo`. A name not made of those three
    /// parts has no kind, and gives [`Self::device_pattern`].
    #[must_use]
    pub fn kind_pattern(&self) -> String {
        let parts = self.name.split_once('.').and_then(|(api, rest)| {
            let (address, output) = rest.rsplit_once('.')?;
            Some((api, address, output))
        });
        let Some((api, address, output)) = parts else {
            return self.device_pattern();
        };
        let bus = address
            .split_once('-')
            .map_or_else(String::new, |(bus, _)| format!("{}-", Self::literal(bus)));
        format!(
            r"{}\.{bus}.*\.{}",
            Self::literal(api),
            Self::literal(output)
        )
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

    #[test]
    fn a_kind_keeps_the_sort_of_device_and_its_output_and_a_device_all_of_its_name() {
        for (name, kind) in [
            (
                "alsa_output.pci-0000_06_00.6.analog-stereo",
                r"alsa_output\.pci-.*\.analog-stereo",
            ),
            (
                "alsa_output.usb-Blue_Yeti_REV8-00.analog-stereo",
                r"alsa_output\.usb-.*\.analog-stereo",
            ),
            ("bluez_output.AA_BB.1", r"bluez_output\..*\.1"),
            ("easyeffects_sink", "easyeffects_sink"),
        ] {
            let sink = sink(name);
            assert_eq!(sink.kind_pattern(), kind);
            for pattern in [sink.kind_pattern(), sink.device_pattern()] {
                let rule = select::rule(&pattern).expect("a pattern");
                assert!(rule.is_match(name), "{pattern} matches {name}");
            }
        }
        let other = "alsa_output.pci-0000_01_00.1.analog-stereo";
        let one = sink("alsa_output.pci-0000_06_00.6.analog-stereo");
        let matches = |pattern: String| select::rule(&pattern).expect("a pattern").is_match(other);
        assert!(matches(one.kind_pattern()));
        assert!(!matches(one.device_pattern()));
    }
}
