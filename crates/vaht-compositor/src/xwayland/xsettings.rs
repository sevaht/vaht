//! The settings X programs are told over XSETTINGS, as plain values.
//!
//! GTK reads its font settings from the XSETTINGS protocol, and from the
//! `Xft.*` lines of `.Xresources` only those XSETTINGS leaves out. A [`SettingsTable`] holds what vaht
//! publishes: it reads the `Xft.*` lines of a resources file
//! ([`SettingsTable::from_resources`]), takes the other settings by name, and
//! lays one table over another ([`SettingsTable::overridden_by`]).
//! Smithay's X11 window manager owns the XSETTINGS selection and writes the
//! property; [`SettingsTable::into_values`] hands it the settings. A table
//! does no I/O, so every case is a unit test.

use std::collections::BTreeMap;

use smithay::xwayland::xwm::settings::Value;

/// The value of one setting.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum SettingValue {
    /// A number: a flag (0 or 1), a size or a scaled quantity.
    Integer(i32),
    /// A name, such as a hint style or a cursor theme.
    Text(String),
}

/// How an `Xft.*` resource's text becomes a setting's value.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ResourceKind {
    /// A resolution in dots per inch; XSETTINGS counts 1024ths of one.
    Dpi,
    /// A yes or no, which XSETTINGS holds as 1 or 0.
    Flag,
    /// A name, kept as written.
    Text,
}

impl ResourceKind {
    /// What XSETTINGS counts a dot per inch in: 1024ths.
    const DPI_UNITS_PER_DOT: f64 = 1024.0;

    /// Returns the value `text` means, or `None` if it does not mean one.
    fn parse(self, text: &str) -> Option<SettingValue> {
        match self {
            Self::Dpi => Self::parse_dpi(text).map(SettingValue::Integer),
            Self::Flag => Self::parse_flag(text).map(SettingValue::Integer),
            Self::Text => (!text.is_empty()).then(|| SettingValue::Text(text.to_owned())),
        }
    }

    /// Returns `dpi` in 1024ths of a dot per inch, if it is a positive number
    /// that fits.
    fn parse_dpi(dpi: &str) -> Option<i32> {
        let dots: f64 = dpi.parse().ok()?;
        let units = (dots * Self::DPI_UNITS_PER_DOT).round();
        let is_representable = units >= 1.0 && units <= f64::from(i32::MAX);
        #[expect(
            clippy::cast_possible_truncation,
            reason = "the value was checked to be a whole number within i32's range"
        )]
        is_representable.then_some(units as i32)
    }

    /// Returns 1 or 0 for a flag written as X resources write one (`true`,
    /// `off`, `1`…), or as any number.
    fn parse_flag(flag: &str) -> Option<i32> {
        match flag.to_ascii_lowercase().as_str() {
            "true" | "yes" | "on" => Some(1),
            "false" | "no" | "off" => Some(0),
            number => number.parse().ok(),
        }
    }
}

/// The `Xft.*` resources XSETTINGS carries: the resource, the setting it is
/// published as, and what its text means.
///
/// The setting names are the ones GTK and Qt read (`Xft/DPI`…).
const XFT_RESOURCES: [(&str, &str, ResourceKind); 6] = [
    ("Xft.dpi", "Xft/DPI", ResourceKind::Dpi),
    ("Xft.antialias", "Xft/Antialias", ResourceKind::Flag),
    ("Xft.hinting", "Xft/Hinting", ResourceKind::Flag),
    ("Xft.hintstyle", "Xft/HintStyle", ResourceKind::Text),
    ("Xft.rgba", "Xft/RGBA", ResourceKind::Text),
    ("Xft.lcdfilter", "Xft/lcdfilter", ResourceKind::Text),
];

/// The settings to publish, by name.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct SettingsTable {
    /// Each setting's value, by name; kept sorted, as the protocol lists them.
    values: BTreeMap<&'static str, SettingValue>,
}

impl SettingsTable {
    /// Returns the table the `Xft.*` lines of `resources` make.
    ///
    /// `resources` is the text of an `.Xresources` file. A line is
    /// `Name: value`; blank lines, `!` comments and preprocessor lines are
    /// skipped; for a name written twice the last wins. A line whose value
    /// means nothing is skipped, and the toolkits keep their own default.
    pub(crate) fn from_resources(resources: &str) -> Self {
        let mut table = Self::default();
        for line in resources.lines() {
            let line = line.trim();
            if line.starts_with(['!', '#']) {
                continue;
            }
            let Some((name, value)) = line.split_once(':') else {
                continue;
            };
            let (name, value) = (name.trim(), value.trim());
            let Some((_, setting, kind)) = XFT_RESOURCES
                .iter()
                .find(|(resource, _, _)| *resource == name)
            else {
                continue;
            };
            if let Some(parsed) = kind.parse(value) {
                table.values.insert(*setting, parsed);
            } else {
                // An earlier, good line of the same name stands no more.
                table.values.remove(*setting);
                tracing::debug!(resource = name, value, "an X resource means nothing");
            }
        }
        table
    }

    /// Returns the table with the integer setting `name` set to `value`.
    #[must_use]
    pub(crate) fn with_integer(mut self, name: &'static str, value: i32) -> Self {
        self.values.insert(name, SettingValue::Integer(value));
        self
    }

    /// Returns the table with the text setting `name` set to `value`.
    #[must_use]
    pub(crate) fn with_text(mut self, name: &'static str, value: &str) -> Self {
        self.values
            .insert(name, SettingValue::Text(value.to_owned()));
        self
    }

    /// Returns the table with each setting `other` has set to its value
    /// there.
    #[must_use]
    pub(crate) fn overridden_by(mut self, other: Self) -> Self {
        self.values.extend(other.values);
        self
    }

    /// Returns the value of the setting `name`, if the table has one.
    #[cfg(test)]
    pub(crate) fn value(&self, name: &str) -> Option<&SettingValue> {
        self.values.get(name)
    }

    /// Returns the settings as the window manager takes them, by name.
    pub(crate) fn into_values(self) -> impl Iterator<Item = (String, Value)> {
        self.values.into_iter().map(|(name, value)| {
            let value = match value {
                SettingValue::Integer(number) => Value::Integer(number),
                SettingValue::Text(text) => Value::String(text),
            };
            (name.to_owned(), value)
        })
    }
}

#[cfg(test)]
mod tests {
    use rstest::rstest;

    use super::*;

    /// A table of one `Xft.dpi` line of `value`.
    fn dpi_of(value: &str) -> Option<SettingValue> {
        SettingsTable::from_resources(&format!("Xft.dpi: {value}"))
            .value("Xft/DPI")
            .cloned()
    }

    #[rstest]
    #[case::the_usual("96", Some(98304))]
    #[case::high("144", Some(147_456))]
    #[case::fractional("96.5", Some(98_816))]
    #[case::zero("0", None)]
    #[case::negative("-96", None)]
    #[case::words("big", None)]
    #[case::too_large("99999999999", None)]
    #[case::not_a_number("NaN", None)]
    fn xft_dpi_is_published_in_1024ths_of_a_dot_per_inch(
        #[case] written: &str,
        #[case] expected: Option<i32>,
    ) {
        assert_eq!(dpi_of(written), expected.map(SettingValue::Integer));
    }

    #[rstest]
    #[case::number("Xft.antialias: 1", "Xft/Antialias", 1)]
    #[case::zero("Xft.hinting: 0", "Xft/Hinting", 0)]
    #[case::true_word("Xft.antialias: true", "Xft/Antialias", 1)]
    #[case::on_in_capitals("Xft.hinting: ON", "Xft/Hinting", 1)]
    #[case::false_word("Xft.hinting: false", "Xft/Hinting", 0)]
    #[case::no_word("Xft.antialias: no", "Xft/Antialias", 0)]
    fn xft_flags_are_published_as_one_or_zero(
        #[case] line: &str,
        #[case] setting: &str,
        #[case] expected: i32,
    ) {
        let table = SettingsTable::from_resources(line);
        assert_eq!(table.value(setting), Some(&SettingValue::Integer(expected)));
    }

    #[rstest]
    #[case::hint_style("Xft.hintstyle: hintfull", "Xft/HintStyle", "hintfull")]
    #[case::subpixel_order("Xft.rgba: rgb", "Xft/RGBA", "rgb")]
    #[case::filter("Xft.lcdfilter: lcddefault", "Xft/lcdfilter", "lcddefault")]
    #[case::spaces_around("  Xft.rgba :\t bgr  ", "Xft/RGBA", "bgr")]
    fn xft_names_are_published_as_text(
        #[case] line: &str,
        #[case] setting: &str,
        #[case] expected: &str,
    ) {
        let table = SettingsTable::from_resources(line);
        assert_eq!(
            table.value(setting),
            Some(&SettingValue::Text(expected.to_owned()))
        );
    }

    #[test]
    fn the_last_line_of_a_name_wins() {
        let table = SettingsTable::from_resources("Xft.dpi: 96\nXft.dpi: 120\n");
        assert_eq!(
            table.value("Xft/DPI"),
            Some(&SettingValue::Integer(122_880))
        );
    }

    #[test]
    fn a_meaningless_later_line_leaves_the_setting_unpublished() {
        let table = SettingsTable::from_resources("Xft.dpi: 96\nXft.dpi: huge\n");
        assert_eq!(table.value("Xft/DPI"), None);
    }

    #[test]
    fn comments_blank_lines_and_other_resources_are_skipped() {
        let resources = "\
! Xft.dpi: 200
# Xft.dpi: 300

XTerm*VT100.foreground: #dddddd
Xft.autohint: 0
no colon at all
Xft.rgba: rgb
";
        let table = SettingsTable::from_resources(resources);
        assert_eq!(table, SettingsTable::default().with_text("Xft/RGBA", "rgb"));
    }

    #[test]
    fn a_table_hands_over_each_setting_by_name_in_order() {
        let table = SettingsTable::default()
            .with_text("Xft/RGBA", "rgb")
            .with_integer("Gdk/WindowScalingFactor", 2);
        let values: Vec<(String, Value)> = table.into_values().collect();
        assert!(matches!(
            values.as_slice(),
            [(first, Value::Integer(2)), (second, Value::String(text))]
                if first == "Gdk/WindowScalingFactor" && second == "Xft/RGBA" && text == "rgb"
        ));
    }

    #[test]
    fn the_resources_file_of_the_author_makes_the_xsettingsd_settings_it_replaces() {
        let resources = "\
Xft.autohint: 0
Xft.lcdfilter: lcddefault
Xft.hintstyle: hintfull
Xft.hinting: 1
Xft.antialias: 1
Xft.rgba: rgb
Xft.dpi: 96
";
        let expected = SettingsTable::default()
            .with_integer("Xft/DPI", 98304)
            .with_integer("Xft/Antialias", 1)
            .with_integer("Xft/Hinting", 1)
            .with_text("Xft/HintStyle", "hintfull")
            .with_text("Xft/lcdfilter", "lcddefault")
            .with_text("Xft/RGBA", "rgb");
        assert_eq!(SettingsTable::from_resources(resources), expected);
    }
}
