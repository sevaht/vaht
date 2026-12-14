//! vaht's notifications, and what clicking one allows (02 §7).

use std::time::Duration;

/// The notifications vaht shows through the notification daemon, or draws itself
/// without one, and clicks on any notification.
#[derive(
    Debug, Clone, PartialEq, Eq, serde::Deserialize, serde::Serialize, schemars::JsonSchema,
)]
#[serde(default, deny_unknown_fields)]
pub(crate) struct NotificationSettings {
    /// How many seconds the notification of a new brightness stays (1 to 60).
    /// Others stay as long as the notification daemon's own rules say.
    #[schemars(title = "Show brightness for (seconds)")]
    pub(crate) brightness_seconds: BrightnessSeconds,
    /// How long after a click on a notification a program may bring its window forward without a token.
    ///
    /// Some notification daemons (dunst) pass none. 0 for never.
    #[schemars(title = "Focus allowed after a click (milliseconds)")]
    pub(crate) activation_grace_milliseconds: u64,
}

impl Default for NotificationSettings {
    fn default() -> Self {
        Self {
            brightness_seconds: BrightnessSeconds::default(),
            activation_grace_milliseconds: 500,
        }
    }
}

impl NotificationSettings {
    /// Returns how long after a click on a notification a program may bring
    /// its window forward.
    pub(crate) const fn activation_grace(&self) -> Duration {
        Duration::from_millis(self.activation_grace_milliseconds)
    }
}

/// How long a brightness notification stays: from 1 to 60 seconds.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Deserialize, serde::Serialize)]
#[serde(try_from = "u32")]
pub(crate) struct BrightnessSeconds(u32);

impl BrightnessSeconds {
    /// The longest: a level is news only while it is new.
    const MAX: u32 = 60;

    /// Returns it as a duration.
    pub(crate) fn duration(self) -> Duration {
        Duration::from_secs(u64::from(self.0))
    }
}

impl Default for BrightnessSeconds {
    fn default() -> Self {
        Self(2)
    }
}

impl schemars::JsonSchema for BrightnessSeconds {
    fn schema_name() -> std::borrow::Cow<'static, str> {
        "BrightnessSeconds".into()
    }

    fn json_schema(_generator: &mut schemars::SchemaGenerator) -> schemars::Schema {
        crate::config::schema::bounded_integer(1, i64::from(Self::MAX))
    }
}

impl TryFrom<u32> for BrightnessSeconds {
    type Error = String;

    fn try_from(seconds: u32) -> Result<Self, String> {
        (1..=Self::MAX)
            .contains(&seconds)
            .then_some(Self(seconds))
            .ok_or_else(|| {
                format!(
                    "brightness_seconds is from 1 to {}, not {seconds}",
                    Self::MAX
                )
            })
    }
}

#[cfg(test)]
mod tests {
    use rstest::rstest;

    use super::*;

    #[rstest]
    #[case::unset("", Some(2))]
    #[case::set("brightness_seconds = 5", Some(5))]
    #[case::none("brightness_seconds = 0", None)]
    #[case::too_long("brightness_seconds = 61", None)]
    fn a_brightness_notification_stays_from_1_to_60_seconds(
        #[case] text: &str,
        #[case] seconds: Option<u64>,
    ) {
        let read = toml::from_str::<NotificationSettings>(text).ok();
        assert_eq!(
            read.map(|settings| settings.brightness_seconds.duration()),
            seconds.map(Duration::from_secs)
        );
    }
}
