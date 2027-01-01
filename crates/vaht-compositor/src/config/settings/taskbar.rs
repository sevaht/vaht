//! `settings.toml`'s `[taskbar]`: whether there is a taskbar, where, and
//! what it shows (02 §3.1).

use std::collections::BTreeMap;
use std::fmt;
use std::num::NonZeroU32;
use std::time::Duration;

use jiff::ZonedDateTime;
use jiff::civil::date;
use jiff::tz::TimeZone;
use schemars::JsonSchema;
use serde::de::{self, Deserializer};

use super::{ButtonName, Length, TaskbarButton, WidthPercent};
use crate::config::WindowMatcher;

/// The taskbar.
#[derive(
    Debug, Clone, PartialEq, Eq, serde::Deserialize, serde::Serialize, schemars::JsonSchema,
)]
#[serde(default, deny_unknown_fields)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "each is a switch of settings.toml's own, independent of the others"
)]
pub(crate) struct TaskbarSettings {
    /// Whether there is one.
    #[schemars(extend("x-vaht-group" = "Taskbar"))]
    pub(crate) enabled: bool,
    /// How many rows tall it is: a number, or `"auto"`.
    ///
    /// `"auto"` is one row and another whenever the window list reaches its
    /// `row_limit` (and fewer again when it no longer does), up to `max_rows`.
    #[serde(skip)]
    pub(crate) rows: TaskbarRows,
    /// The most rows an `"auto"` taskbar grows to.
    #[schemars(
        title = "Most rows when automatic",
        extend("x-vaht-group" = "Taskbar")
    )]
    pub(crate) max_rows: NonZeroU32,
    /// What makes an `"auto"` taskbar take another row.
    ///
    /// Entries narrower than a percent of the output's width, a number of
    /// pixels or a number of taskbar heights, or more windows in a row than a
    /// number. The taskbar uses the fewest rows that stay within the limit,
    /// up to `max_rows`.
    #[schemars(
        title = "When to take another row",
        extend("x-vaht-group" = "Taskbar")
    )]
    pub(crate) row_limit: RowLimit,
    /// Whether every output has a taskbar, not only `output`.
    #[schemars(extend("x-vaht-group" = "Taskbar"))]
    pub(crate) on_every_output: bool,
    /// The name of the output it shows on, such as `HDMI-A-1`.
    ///
    /// Without one, or while that output is not there, it is the primary
    /// output. With `on_every_output`, this is the main taskbar, the one with
    /// the tray.
    #[schemars(extend("x-vaht-group" = "Taskbar"))]
    pub(crate) output: Option<String>,
    /// Whose windows a taskbar lists: every output's, or only those on its own
    /// output.
    ///
    /// The second is for a taskbar on every output.
    #[schemars(title = "Windows listed", extend("x-vaht-group" = "Taskbar"))]
    pub(crate) windows: WindowListScope,
    /// The output edge it runs along.
    #[serde(skip)]
    pub(crate) edge: TaskbarEdge,
    /// How much of the edge it spans.
    #[schemars(extend("x-vaht-group" = "Position"))]
    pub(crate) width_percent: WidthPercent,
    /// Where along the edge it sits, when narrower than the edge.
    #[schemars(extend("x-vaht-group" = "Position"))]
    pub(crate) align: TaskbarAlign,
    /// Whether maximized and tiled windows leave it uncovered; an
    /// auto-hiding taskbar never reserves its space.
    #[schemars(extend("x-vaht-group" = "Position"))]
    pub(crate) reserve_space: bool,
    /// Whether it hides until the pointer touches its edge.
    #[serde(skip)]
    pub(crate) auto_hide: bool,
    /// How long after the pointer leaves it an auto-hiding taskbar hides.
    #[schemars(extend("x-vaht-group" = "Hiding"))]
    pub(crate) auto_hide_delay_milliseconds: u64,
    /// What it shows, left to right.
    #[serde(skip)]
    pub(crate) widgets: Vec<TaskbarWidget>,
    /// Buttons of your own, each named in `widgets` as `button:<name>`.
    ///
    /// vaht's own `root-menu` is one too, which a table of that name replaces.
    #[schemars(extend("x-vaht-group" = "Contents"))]
    #[serde(deserialize_with = "TaskbarButton::deserialize_with_root_menu")]
    pub(crate) buttons: BTreeMap<String, TaskbarButton>,
    /// Which windows the list shows, how wide its entries are, and whether they have icons.
    pub(crate) window_list: WindowListSettings,
    /// Whether tooltips appear, and after what delay.
    pub(crate) tooltips: TooltipSettings,
    /// How the clock's text is formatted.
    #[serde(skip)]
    pub(crate) clock: ClockSettings,
    /// Which tray items are pinned to each end, and the activation grace period.
    pub(crate) tray: TraySettings,
}

impl TaskbarSettings {
    /// How many rows the taskbar grows to when it has none to say.
    const DEFAULT_MAX_ROWS: NonZeroU32 = NonZeroU32::new(2).unwrap();

    /// Returns the fewest and the most rows the taskbar is.
    pub(crate) const fn row_range(&self) -> (u32, u32) {
        match self.rows {
            TaskbarRows::Fixed(rows) => (rows.get(), rows.get()),
            TaskbarRows::Auto => (1, self.max_rows.get()),
        }
    }

    /// Returns how long the pointer rests before a tooltip shows; none
    /// when tooltips are off.
    pub(crate) const fn tooltip_delay(&self) -> Option<Duration> {
        if self.tooltips.enabled {
            Some(Duration::from_millis(self.tooltips.delay_milliseconds))
        } else {
            None
        }
    }

    /// Returns how long after the pointer leaves it an auto-hiding taskbar
    /// hides; none when it does not hide.
    pub(crate) const fn hide_delay(&self) -> Option<Duration> {
        if self.auto_hide {
            Some(Duration::from_millis(self.auto_hide_delay_milliseconds))
        } else {
            None
        }
    }
}

impl Default for TaskbarSettings {
    fn default() -> Self {
        Self {
            enabled: true,
            output: None,
            windows: WindowListScope::default(),
            on_every_output: true,
            edge: TaskbarEdge::Bottom,
            width_percent: WidthPercent::WHOLE,
            rows: TaskbarRows::default(),
            max_rows: Self::DEFAULT_MAX_ROWS,
            row_limit: RowLimit::default(),
            align: TaskbarAlign::Center,
            reserve_space: true,
            auto_hide: false,
            auto_hide_delay_milliseconds: 500,
            tooltips: TooltipSettings::default(),
            widgets: vec![
                TaskbarWidget::WorkspacePrevious,
                TaskbarWidget::WorkspaceName,
                TaskbarWidget::WorkspaceNext,
                TaskbarWidget::WindowList,
                TaskbarWidget::Tray,
                TaskbarWidget::Clock,
            ],
            buttons: BTreeMap::from([(
                TaskbarButton::ROOT_MENU.to_owned(),
                TaskbarButton::root_menu(),
            )]),
            window_list: WindowListSettings::default(),
            clock: ClockSettings::default(),
            tray: TraySettings::default(),
        }
    }
}

/// How many rows the taskbar is.
///
/// Either always a number of them (`rows = 2`), or (`"auto"`) one, and another
/// whenever the window list's entries would be narrower than its `row_limit`
/// allows (or hold more windows), up to `max_rows`. Each row is as tall as the
/// style's taskbar.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub(crate) enum TaskbarRows {
    /// Always this many.
    Fixed(NonZeroU32),
    /// As many as the window list needs.
    #[default]
    Auto,
}

impl TaskbarRows {
    /// Returns always `count` rows; none for 0.
    pub(crate) fn fixed(count: u32) -> Option<Self> {
        NonZeroU32::new(count).map(Self::Fixed)
    }
}

impl serde::Serialize for TaskbarRows {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        match self {
            Self::Fixed(rows) => serializer.serialize_u32(rows.get()),
            Self::Auto => serializer.serialize_str("auto"),
        }
    }
}

impl JsonSchema for TaskbarRows {
    fn schema_name() -> std::borrow::Cow<'static, str> {
        "TaskbarRows".into()
    }

    fn json_schema(_generator: &mut schemars::SchemaGenerator) -> schemars::Schema {
        schemars::json_schema!({
            "oneOf": [
                {
                    "type": "integer", "minimum": 1,
                    "title": "A fixed number",
                    "description": "Always this many rows.",
                },
                {
                    "const": "auto", "title": "Automatic",
                    "description": "One row, and another whenever the window list's entries would \
                                    be narrower than its minimum entry width, up to the most rows.",
                },
            ],
        })
    }
}

impl<'de> serde::Deserialize<'de> for TaskbarRows {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        /// What `rows` may say.
        #[derive(serde::Deserialize)]
        #[serde(untagged)]
        enum Given {
            /// A number of rows.
            Count(i64),
            /// A keyword: `"auto"`.
            Keyword(String),
        }
        match Given::deserialize(deserializer)? {
            Given::Count(count) => u32::try_from(count)
                .ok()
                .and_then(NonZeroU32::new)
                .map(Self::Fixed)
                .ok_or_else(|| {
                    de::Error::custom(format!("{count} is no number of rows: at least 1"))
                }),
            Given::Keyword(keyword) if keyword == "auto" => Ok(Self::Auto),
            Given::Keyword(other) => Err(de::Error::custom(format!(
                "`rows` is a number of rows or \"auto\", not `{other}`"
            ))),
        }
    }
}

/// The tray: which items go first and last.
#[derive(
    Debug, Clone, PartialEq, Eq, serde::Deserialize, serde::Serialize, schemars::JsonSchema,
)]
#[serde(default, deny_unknown_fields)]
pub(crate) struct TraySettings {
    /// Items first, in this order, named by their id in any case.
    pub(crate) pin_left: Vec<String>,
    /// Items last, in this order.
    pub(crate) pin_right: Vec<String>,
    /// How long after a click on an item its program may bring its windows
    /// forward.
    ///
    /// It needs no token from the focused program in that time.
    ///
    /// The item's own menu often cannot pass one. 0 for never.
    pub(crate) activation_grace_milliseconds: u64,
}

impl Default for TraySettings {
    fn default() -> Self {
        Self {
            pin_left: Vec::new(),
            pin_right: Vec::new(),
            activation_grace_milliseconds: 500,
        }
    }
}

impl TraySettings {
    /// Returns how long after a click on an item its program may bring its
    /// windows forward.
    pub(crate) const fn activation_grace(&self) -> Duration {
        Duration::from_millis(self.activation_grace_milliseconds)
    }
}

/// Where along its edge a taskbar narrower than the edge sits.
#[derive(
    Debug,
    Clone,
    Copy,
    PartialEq,
    Eq,
    Hash,
    Default,
    serde::Deserialize,
    serde::Serialize,
    schemars::JsonSchema,
)]
#[serde(rename_all = "kebab-case")]
pub(crate) enum TaskbarAlign {
    /// At the left end.
    Left,
    /// In the middle.
    #[default]
    Center,
    /// At the right end.
    Right,
}

impl TaskbarAlign {
    /// Returns where a taskbar `width` wide starts along an edge from
    /// `start`, `length` long.
    pub(crate) const fn start(self, start: i32, length: i32, width: i32) -> i32 {
        match self {
            Self::Left => start,
            Self::Center => start + (length - width) / 2,
            Self::Right => start + length - width,
        }
    }
}

/// The output edge the taskbar runs along.
#[derive(
    Debug,
    Clone,
    Copy,
    PartialEq,
    Eq,
    Hash,
    Default,
    serde::Deserialize,
    serde::Serialize,
    schemars::JsonSchema,
)]
#[serde(rename_all = "kebab-case")]
pub(crate) enum TaskbarEdge {
    /// The top.
    Top,
    /// The bottom.
    #[default]
    Bottom,
}

/// Something the taskbar shows.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub(crate) enum TaskbarWidget {
    /// A button showing the workspace before.
    WorkspacePrevious,
    /// The name of the workspace shown.
    WorkspaceName,
    /// A button showing the workspace after.
    WorkspaceNext,
    /// A button focusing the window before in the window list (Fluxbox's
    /// `prevwindow`).
    WindowPrevious,
    /// A button focusing the window after in the window list (Fluxbox's
    /// `nextwindow`).
    WindowNext,
    /// An entry per window.
    WindowList,
    /// The time.
    Clock,
    /// Programs' status icons.
    Tray,
    /// A button of the user's own.
    Button(ButtonName),
}

impl TaskbarWidget {
    /// The widgets by name.
    const NAMES: [(&str, Self); 8] = [
        ("workspace-previous", Self::WorkspacePrevious),
        ("workspace-name", Self::WorkspaceName),
        ("workspace-next", Self::WorkspaceNext),
        ("window-previous", Self::WindowPrevious),
        ("window-list", Self::WindowList),
        ("window-next", Self::WindowNext),
        ("tray", Self::Tray),
        ("clock", Self::Clock),
    ];

    /// Returns where the widget comes among the others in the order they are
    /// usually in.
    ///
    /// That is the order they are listed in.
    ///
    /// A button of the user's own first, where a menu button usually is.
    fn rank(&self) -> usize {
        Self::NAMES
            .iter()
            .position(|(_, widget)| widget == self)
            .map_or(0, |index| index + 1)
    }

    /// Returns `widgets` with this one as well, before the first that usually
    /// comes after it.
    ///
    /// The order of the others is not touched.
    pub(crate) fn added_to(&self, widgets: &[Self]) -> Vec<Self> {
        let mut added = widgets.to_vec();
        if !added.contains(self) {
            let rank = self.rank();
            let index = added
                .iter()
                .position(|other| other.rank() > rank)
                .unwrap_or(added.len());
            added.insert(index, self.clone());
        }
        added
    }

    /// Returns `widgets` without this one.
    pub(crate) fn removed_from(&self, widgets: &[Self]) -> Vec<Self> {
        widgets
            .iter()
            .filter(|&widget| widget != self)
            .cloned()
            .collect()
    }
}

impl serde::Serialize for TaskbarWidget {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        if let Self::Button(button) = self {
            return serializer.serialize_str(&button.as_widget());
        }
        let name = Self::NAMES
            .iter()
            .find(|(_, widget)| widget == self)
            .map(|(name, _)| *name)
            .expect("every built-in widget is in NAMES");
        serializer.serialize_str(name)
    }
}

impl JsonSchema for TaskbarWidget {
    fn schema_name() -> std::borrow::Cow<'static, str> {
        "TaskbarWidget".into()
    }

    fn json_schema(_generator: &mut schemars::SchemaGenerator) -> schemars::Schema {
        let mut ways: Vec<serde_json::Value> = Self::NAMES
            .iter()
            .map(|(name, _)| serde_json::json!({ "const": name }))
            .collect();
        ways.push(ButtonName::widget_schema());
        schemars::json_schema!({ "oneOf": ways })
    }
}

impl<'de> serde::Deserialize<'de> for TaskbarWidget {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let name = String::deserialize(deserializer)?;
        Self::NAMES
            .iter()
            .find(|(known, _)| *known == name)
            .map(|(_, widget)| widget.clone())
            .or_else(|| ButtonName::in_widget(&name).map(Self::Button))
            .ok_or_else(|| {
                de::Error::custom(format!(
                    "`{name}` is no taskbar widget; they are workspace-previous, \
                     workspace-name, workspace-next, window-previous, window-list, \
                     window-next, tray, clock and button:<name>"
                ))
            })
    }
}

/// The taskbar's window list.
#[derive(
    Debug, Clone, PartialEq, Eq, serde::Deserialize, serde::Serialize, schemars::JsonSchema,
)]
#[serde(default, deny_unknown_fields)]
pub(crate) struct WindowListSettings {
    /// Which windows have an entry.
    pub(crate) show: WindowMatcher,
    /// How wide an entry may be.
    pub(crate) entry_width: EntryWidth,
    /// Whether entries show their application's icon.
    pub(crate) icons: bool,
}

impl Default for WindowListSettings {
    fn default() -> Self {
        Self {
            show: WindowMatcher::on_current_workspace(),
            entry_width: EntryWidth::default(),
            icons: true,
        }
    }
}

/// Whose windows a taskbar's window list lists.
#[derive(
    Debug,
    Clone,
    Copy,
    PartialEq,
    Eq,
    Default,
    serde::Deserialize,
    serde::Serialize,
    schemars::JsonSchema,
)]
#[serde(rename_all = "kebab-case")]
pub(crate) enum WindowListScope {
    /// Every output's.
    All,
    /// Those mostly on the taskbar's own output.
    #[default]
    OwnOutput,
}

/// How wide a window list's entries are.
///
/// Equal parts of the whole list (`"fill"`, Fluxbox's `Relative` alignment), or
/// of it up to a length (`{ max = <length> }`: pixels, a percent of the
/// output's width, or taskbar heights).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) enum EntryWidth {
    /// Equal parts of the whole list.
    #[default]
    Fill,
    /// Equal parts, each at most this long.
    AtMost(Length),
}

impl EntryWidth {
    /// Returns the most an entry is wide, in pixels, on an output
    /// `output_width` wide with taskbar rows `row_height` tall.
    ///
    /// No limit when the entries fill the list.
    pub(crate) fn max(self, output_width: i32, row_height: u32) -> u32 {
        match self {
            Self::Fill => u32::MAX,
            Self::AtMost(length) => length.in_pixels(output_width, row_height),
        }
    }
}

impl serde::Serialize for EntryWidth {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        use serde::ser::SerializeMap as _;
        match self {
            Self::Fill => serializer.serialize_str("fill"),
            Self::AtMost(max) => {
                let mut limit = serializer.serialize_map(Some(1))?;
                limit.serialize_entry("max", max)?;
                limit.end()
            }
        }
    }
}

impl JsonSchema for EntryWidth {
    fn schema_name() -> std::borrow::Cow<'static, str> {
        "EntryWidth".into()
    }

    fn json_schema(generator: &mut schemars::SchemaGenerator) -> schemars::Schema {
        schemars::json_schema!({
            "oneOf": [
                {
                    "const": "fill", "title": "Fill the list",
                    "description": "Equal parts of the whole list.",
                },
                {
                    "type": "object", "title": "At most",
                    "description": "Equal parts of the list, each at most this wide: a number of \
                                    pixels, a percent of the output's width, or a number of \
                                    taskbar heights.",
                    "properties": { "max": generator.subschema_for::<Length>() },
                    "required": ["max"],
                    "additionalProperties": false,
                    "default": { "max": Length::SUGGESTED_PIXELS },
                },
            ],
        })
    }
}

impl<'de> serde::Deserialize<'de> for EntryWidth {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        /// What `entry_width` may say.
        #[derive(serde::Deserialize)]
        #[serde(untagged)]
        enum Given {
            /// A keyword: `"fill"`.
            Keyword(String),
            /// A limit.
            Limit(Limit),
        }
        /// `{ max = <length> }`.
        #[derive(serde::Deserialize)]
        #[serde(deny_unknown_fields)]
        struct Limit {
            /// The most an entry is wide.
            max: Length,
        }
        match Given::deserialize(deserializer) {
            Ok(Given::Keyword(keyword)) if keyword == "fill" => Ok(Self::Fill),
            Ok(Given::Limit(Limit { max })) => Ok(Self::AtMost(max)),
            Ok(Given::Keyword(_)) | Err(_) => Err(de::Error::custom(
                "entry_width is \"fill\" or { max = <length> }: a number of pixels, \
                 { percent = <1 to 100> } or { heights = <1 or more> }",
            )),
        }
    }
}

/// What makes an `"auto"` taskbar take another row.
///
/// Either its window list's entries getting too narrow, as a length (pixels,
/// `row_limit = 100`; a percent of the width of the output the taskbar is on,
/// `{ percent = 15 }`, so one setting suits a laptop's screen and a
/// television; or taskbar heights, `{ heights = 6 }`), or a row holding too
/// many windows (`{ windows = 8 }`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum RowLimit {
    /// Entries narrower than this.
    Narrower(Length),
    /// More windows than this in a row.
    Windows(NonZeroU32),
}

impl RowLimit {
    /// The percent of the output's width that is the default.
    const DEFAULT_PERCENT: u32 = 9;

    /// The number of windows a row holds, when the limit is a count, that
    /// the schema suggests.
    const SUGGESTED_WINDOWS: u32 = 8;

    /// The number of pixels the schema suggests for a limit in pixels.
    const SUGGESTED_PIXELS: u32 = 200;

    /// The number of taskbar heights the schema suggests.
    const SUGGESTED_HEIGHTS: u32 = 6;

    /// Returns the narrowest an entry may be, in pixels, on an output
    /// `output_width` wide with taskbar rows `row_height` tall.
    ///
    /// None when the limit is a number of windows.
    pub(crate) fn narrowest_entry(self, output_width: i32, row_height: u32) -> Option<u32> {
        match self {
            Self::Narrower(length) => Some(length.in_pixels(output_width, row_height)),
            Self::Windows(_) => None,
        }
    }

    /// Returns how many rows `windows` windows need, when the limit is a
    /// number of windows in a row.
    ///
    /// It is none when it is a width.
    pub(crate) fn rows_for(self, windows: usize) -> Option<u32> {
        match self {
            Self::Windows(most) => {
                let per_row = usize::try_from(most.get()).unwrap_or(usize::MAX);
                Some(
                    u32::try_from(windows.div_ceil(per_row))
                        .unwrap_or(u32::MAX)
                        .max(1),
                )
            }
            Self::Narrower(_) => None,
        }
    }
}

impl Default for RowLimit {
    fn default() -> Self {
        Self::Narrower(Length::Percent(
            WidthPercent::new(Self::DEFAULT_PERCENT).expect("the default percent is from 1 to 100"),
        ))
    }
}

impl serde::Serialize for RowLimit {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        use serde::ser::SerializeMap as _;
        match self {
            Self::Narrower(length) => length.serialize(serializer),
            Self::Windows(windows) => {
                let mut count = serializer.serialize_map(Some(1))?;
                count.serialize_entry("windows", windows)?;
                count.end()
            }
        }
    }
}

impl JsonSchema for RowLimit {
    fn schema_name() -> std::borrow::Cow<'static, str> {
        "RowLimit".into()
    }

    fn json_schema(_generator: &mut schemars::SchemaGenerator) -> schemars::Schema {
        schemars::json_schema!({
            "oneOf": [
                {
                    "type": "object",
                    "title": "Entry narrower than a percent of the output's width",
                    "description": "Another row when an entry would be narrower than this percent \
                                    of the width of the output the taskbar is on, so the setting \
                                    suits a small screen and a large one alike.",
                    "properties": {
                        "percent": {
                            "type": "integer", "title": "Percent",
                            "minimum": 1, "maximum": WidthPercent::WHOLE.get(),
                            "x-unit": "%",
                        },
                    },
                    "required": ["percent"],
                    "additionalProperties": false,
                    "default": { "percent": Self::DEFAULT_PERCENT },
                },
                {
                    "type": "integer", "minimum": 1,
                    "title": "Entry narrower than a number of pixels",
                    "description": "Another row when an entry would be narrower than this many \
                                    pixels, whatever the output.",
                    "x-unit": "pixels",
                    "default": Self::SUGGESTED_PIXELS,
                },
                {
                    "type": "object",
                    "title": "Entry narrower than a number of taskbar heights",
                    "description": "Another row when an entry would be narrower than this many \
                                    times the height of a taskbar row, so it follows the style's \
                                    size.",
                    "properties": {
                        "heights": {
                            "type": "integer", "title": "Heights", "minimum": 1,
                            "x-unit": "taskbar heights",
                        },
                    },
                    "required": ["heights"],
                    "additionalProperties": false,
                    "default": { "heights": Self::SUGGESTED_HEIGHTS },
                },
                {
                    "type": "object",
                    "title": "More windows in a row than a number",
                    "description": "Another row when a row would hold more than this many windows.",
                    "properties": {
                        "windows": {
                            "type": "integer", "title": "Windows", "minimum": 1,
                            "x-unit": "windows",
                        },
                    },
                    "required": ["windows"],
                    "additionalProperties": false,
                    "default": { "windows": Self::SUGGESTED_WINDOWS },
                },
            ],
        })
    }
}

impl<'de> serde::Deserialize<'de> for RowLimit {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        /// What `row_limit` may say.
        #[derive(serde::Deserialize)]
        #[serde(untagged)]
        enum Given {
            /// A number of windows in a row.
            Count(Count),
            /// A length.
            Length(Length),
        }
        /// `{ windows = <1 or more> }`.
        #[derive(serde::Deserialize)]
        #[serde(deny_unknown_fields)]
        struct Count {
            /// The most windows in a row.
            windows: u32,
        }
        let message = "row_limit is a number of pixels, { percent = <1 to 100> }, \
                       { heights = <1 or more> } or { windows = <1 or more> }";
        match Given::deserialize(deserializer) {
            Ok(Given::Length(length)) => Ok(Self::Narrower(length)),
            Ok(Given::Count(Count { windows })) => NonZeroU32::new(windows)
                .map(Self::Windows)
                .ok_or_else(|| de::Error::custom(message)),
            Err(_) => Err(de::Error::custom(message)),
        }
    }
}

/// The taskbar's clock.
#[derive(
    Debug, Clone, PartialEq, Eq, Default, serde::Deserialize, serde::Serialize, JsonSchema,
)]
#[serde(default, deny_unknown_fields)]
pub(crate) struct ClockSettings {
    /// What it shows.
    pub(crate) format: ClockFormat,
}

/// A clock's format, as `strftime` writes it: checked when read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ClockFormat(String);

impl ClockFormat {
    /// Returns `time` in this format.
    pub(crate) fn format(&self, time: &ZonedDateTime) -> String {
        jiff::fmt::strtime::format(&self.0, time).unwrap_or_else(|error| format!("{error}"))
    }

    /// Returns whether the clock shows seconds: whether two times a second
    /// apart read differently.
    pub(crate) fn shows_seconds(&self) -> bool {
        let at = |second| {
            date(2026, 1, 1)
                .at(12, 0, second, 0)
                .to_zoned_datetime(TimeZone::UTC)
                .map(|time| self.format(&time))
                .ok()
        };
        at(0) != at(1)
    }
}

impl Default for ClockFormat {
    fn default() -> Self {
        Self("%k:%M".to_owned())
    }
}

impl fmt::Display for ClockFormat {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.0)
    }
}

impl serde::Serialize for ClockFormat {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(&self.0)
    }
}

impl JsonSchema for ClockFormat {
    fn schema_name() -> std::borrow::Cow<'static, str> {
        "ClockFormat".into()
    }

    fn json_schema(_generator: &mut schemars::SchemaGenerator) -> schemars::Schema {
        // Checked as it is read, against `strftime`'s conversions.
        schemars::json_schema!({
            "type": "string",
            "description": "A strftime format, such as %k:%M."
        })
    }
}

impl<'de> serde::Deserialize<'de> for ClockFormat {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let format = String::deserialize(deserializer)?;
        let sample = date(2026, 1, 1)
            .at(12, 0, 0, 0)
            .to_zoned_datetime(TimeZone::UTC)
            .map_err(de::Error::custom)?;
        jiff::fmt::strtime::format(&format, &sample).map_err(|error| {
            de::Error::custom(format!(
                "the clock's format `{format}` is not valid: {error}"
            ))
        })?;
        Ok(Self(format))
    }
}

#[cfg(test)]
mod tests {
    use rstest::rstest;

    use super::*;
    use crate::config::Settings;

    /// Parses a `[taskbar]` table.
    fn taskbar(text: &str) -> Result<TaskbarSettings, String> {
        toml::from_str(text).map_err(|error| error.message().to_owned())
    }

    /// Returns the taskbar of an interface variant that says `text`, with
    /// `max_rows` at `max_rows`.
    fn variant_taskbar(text: &str, max_rows: u32) -> Result<TaskbarSettings, String> {
        let said: toml::Table = toml::from_str(text).expect("the test's TOML is well-formed");
        let settings = toml::Table::from_iter([
            (
                "interface".to_owned(),
                toml::toml! { variant = "mine" }.into(),
            ),
            (
                "interface_variants".to_owned(),
                toml::toml! { mine = { taskbar = said } }.into(),
            ),
            (
                "taskbar".to_owned(),
                toml::toml! { max_rows = max_rows }.into(),
            ),
        ]);
        Settings::from_table(settings)
            .map(|settings| settings.taskbar_on("DP-1", None).into_owned())
    }

    #[rstest]
    #[case::fill("\"fill\"", EntryWidth::Fill)]
    #[case::limit("{ max = 200 }", EntryWidth::AtMost(Length::pixels(200).expect("the test's length is within range")))]
    #[case::a_percent(
        "{ max = { percent = 20 } }",
        EntryWidth::AtMost(Length::Percent(WidthPercent::new(20).expect("a percent")))
    )]
    #[case::heights(
        "{ max = { heights = 8 } }",
        EntryWidth::AtMost(Length::Heights(NonZeroU32::new(8).expect("a count")))
    )]
    fn an_entry_width_fills_the_list_or_stops_at_a_width(
        #[case] given: &str,
        #[case] expected: EntryWidth,
    ) {
        let parsed = taskbar(&format!("[window_list]\nentry_width = {given}\n"))
            .expect("the test's input is well-formed");
        assert_eq!(parsed.window_list.entry_width, expected);
    }

    #[test]
    fn entries_fill_the_list_unless_told_otherwise() {
        let parsed = taskbar("").expect("the test's input is well-formed");
        assert_eq!(parsed.window_list.entry_width.max(1920, 24), u32::MAX);
    }

    #[rstest]
    #[case::other_keyword("\"relative\"")]
    #[case::other_key("{ min = 20 }")]
    fn an_entry_width_neither_fill_nor_a_limit_is_refused(#[case] given: &str) {
        let error =
            taskbar(&format!("[window_list]\nentry_width = {given}\n")).expect_err("refused");
        assert!(error.contains("\"fill\" or { max = <length> }"), "{error}");
    }

    #[rstest]
    #[case::minutes("%k:%M", false)]
    #[case::seconds("%H:%M:%S", true)]
    #[case::day("%a %d %b", false)]
    fn a_clock_knows_whether_it_shows_seconds(#[case] format: &str, #[case] seconds: bool) {
        let parsed = variant_taskbar(&format!("clock.format = \"{format}\"\n"), 2)
            .expect("the test's input is well-formed");
        assert_eq!(parsed.clock.format.shows_seconds(), seconds);
    }

    #[test]
    fn a_clock_writes_the_time_as_its_format_says() {
        let format = ClockFormat("%k:%M".to_owned());
        let time = date(2026, 3, 4)
            .at(7, 5, 0, 0)
            .to_zoned_datetime(TimeZone::UTC)
            .expect("the test's time is well-formed");
        assert_eq!(format.format(&time), " 7:05");
    }

    #[rstest]
    #[case::auto_by_default("", 2, (1, 2))]
    #[case::fixed("rows = 2\n", 3, (2, 2))]
    #[case::one("rows = 1\n", 2, (1, 1))]
    #[case::auto_to_five("rows = \"auto\"\n", 5, (1, 5))]
    fn rows_are_fixed_or_grow_up_to_a_limit(
        #[case] text: &str,
        #[case] max_rows: u32,
        #[case] range: (u32, u32),
    ) {
        assert_eq!(
            variant_taskbar(text, max_rows)
                .expect("the test's input is well-formed")
                .row_range(),
            range
        );
    }

    #[rstest]
    #[case::a_percent_by_default("", Some(172))]
    #[case::pixels("row_limit = 100\n", Some(100))]
    #[case::a_percent("row_limit = { percent = 25 }\n", Some(480))]
    #[case::the_whole_width("row_limit = { percent = 100 }\n", Some(1920))]
    #[case::heights("row_limit = { heights = 6 }\n", Some(144))]
    #[case::a_count("row_limit = { windows = 8 }\n", None)]
    fn the_narrowest_entry_is_pixels_or_a_percent_of_the_output(
        #[case] text: &str,
        #[case] pixels: Option<u32>,
    ) {
        let limit = taskbar(text)
            .expect("the test's input is well-formed")
            .row_limit;
        assert_eq!(limit.narrowest_entry(1920, 24), pixels);
    }

    #[test]
    fn the_narrowest_entry_follows_the_width_of_the_output() {
        let limit = RowLimit::default();
        assert_eq!(
            limit.narrowest_entry(1920, 24),
            Some(172),
            "9% of a 1080p output"
        );
        assert_eq!(
            limit.narrowest_entry(1280, 24),
            Some(115),
            "9% of a smaller one"
        );
        assert_eq!(
            RowLimit::Narrower(Length::pixels(100).expect("the test's length is within range"))
                .narrowest_entry(1280, 24),
            Some(100)
        );
    }

    #[rstest]
    #[case::none(0, 1)]
    #[case::one(1, 1)]
    #[case::a_full_row(8, 1)]
    #[case::one_over(9, 2)]
    #[case::two_full_rows(16, 2)]
    #[case::three(17, 3)]
    fn a_count_of_windows_takes_a_row_for_each_set_of_that_many(
        #[case] windows: usize,
        #[case] rows: u32,
    ) {
        let limit = RowLimit::Windows(NonZeroU32::new(8).expect("8 is not 0"));
        assert_eq!(limit.rows_for(windows), Some(rows));
        assert_eq!(
            RowLimit::default().rows_for(windows),
            None,
            "a width is laid out"
        );
    }

    #[rstest]
    #[case::no_pixels("row_limit = 0\n")]
    #[case::no_percent("row_limit = { percent = 0 }\n")]
    #[case::no_heights("row_limit = { heights = 0 }\n")]
    #[case::too_much("row_limit = { percent = 101 }\n")]
    #[case::no_windows("row_limit = { windows = 0 }\n")]
    #[case::a_word("row_limit = \"wide\"\n")]
    #[case::another_key("row_limit = { max = 5 }\n")]
    fn a_limit_that_is_none_of_the_four_is_refused(#[case] text: &str) {
        let error = taskbar(text).expect_err(text);
        assert!(error.contains("row_limit is a number of pixels"), "{error}");
    }

    #[rstest]
    #[case::unknown_widget("widgets = [\"pager\"]\n", "no taskbar widget")]
    #[case::bad_format("clock.format = \"%k:%\"\n", "not valid")]
    #[case::no_rows("rows = 0\n", "at least 1")]
    #[case::bad_rows("rows = \"many\"\n", "not `many`")]
    fn a_mistake_in_a_variant_is_explained(#[case] text: &str, #[case] expected: &str) {
        let error = variant_taskbar(text, 2).expect_err(text);
        assert!(error.contains(expected), "{error}");
    }

    #[test]
    fn a_taskbar_has_at_least_one_row() {
        let error = taskbar("max_rows = 0\n").expect_err("no rows");
        assert!(error.contains("nonzero"), "{error}");
    }
}

/// The taskbar's tooltips.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, serde::Deserialize, serde::Serialize, schemars::JsonSchema,
)]
#[serde(default, deny_unknown_fields)]
pub(crate) struct TooltipSettings {
    /// Whether resting the pointer on an entry whose title does not fit,
    /// or on a tray item, shows a tooltip.
    pub(crate) enabled: bool,
    /// How long the pointer rests before a tooltip shows.
    pub(crate) delay_milliseconds: u64,
}

impl Default for TooltipSettings {
    fn default() -> Self {
        Self {
            enabled: true,
            delay_milliseconds: 500,
        }
    }
}

#[cfg(test)]
mod widget_tests {
    use super::TaskbarWidget::{Clock, Tray, WindowList, WorkspaceName};

    #[test]
    fn a_widget_is_added_before_those_that_usually_follow_it() {
        assert_eq!(
            WindowList.added_to(&[WorkspaceName, Tray, Clock]),
            [WorkspaceName, WindowList, Tray, Clock]
        );
        assert_eq!(Clock.added_to(&[Tray]), [Tray, Clock]);
    }

    #[test]
    fn the_clock_formats_the_menu_offers_read_as_they_say() {
        use super::ClockFormat;
        let time = jiff::civil::date(2026, 1, 1)
            .at(15, 4, 5, 0)
            .to_zoned_datetime(jiff::tz::TimeZone::UTC)
            .expect("a time");
        for (format, shown) in [
            ("%k:%M", "15:04"),
            ("%k:%M:%S", "15:04:05"),
            ("%l:%M %p", " 3:04 PM"),
            ("%l:%M:%S %p", " 3:04:05 PM"),
        ] {
            let format: ClockFormat = serde::Deserialize::deserialize(toml::Value::from(format))
                .expect("the test's input is well-formed");
            assert_eq!(format.format(&time), shown);
        }
    }

    #[test]
    fn the_window_arrows_go_either_side_of_the_window_list() {
        use super::TaskbarWidget::{WindowNext, WindowPrevious, WorkspaceNext};
        let widgets = [WorkspaceNext, WindowList, Tray, Clock];
        assert_eq!(
            WindowPrevious.added_to(&widgets),
            [WorkspaceNext, WindowPrevious, WindowList, Tray, Clock]
        );
        assert_eq!(
            WindowNext.added_to(&widgets),
            [WorkspaceNext, WindowList, WindowNext, Tray, Clock]
        );
    }

    #[test]
    fn adding_a_widget_leaves_an_order_of_the_users_own_alone() {
        assert_eq!(
            WindowList.added_to(&[Clock, WorkspaceName]),
            [WindowList, Clock, WorkspaceName],
            "before the first that usually comes after it"
        );
        assert_eq!(Clock.added_to(&[Clock, Tray]), [Clock, Tray], "once");
    }

    #[test]
    fn removing_a_widget_takes_only_it_out() {
        assert_eq!(
            Tray.removed_from(&[WorkspaceName, Tray, Clock]),
            [WorkspaceName, Clock]
        );
    }
}
