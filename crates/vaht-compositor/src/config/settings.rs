//! `settings.toml`: how vaht behaves (02 §3).
//!
//! Every key is optional: a missing one keeps its default, which is what
//! [`Settings::default`] gives and what the built-in `settings.toml` (printed
//! by `vaht config check --print-defaults`) says; a unit test keeps the two equal.
//! Sections for features vaht does not have yet are not accepted, so a
//! setting never silently does nothing.

mod blur;
mod input;
mod interface;
mod length;
mod lock;
mod logging;
mod notifications;
mod programs;
mod taskbar;
mod taskbar_button;

use std::collections::BTreeMap;
use std::num::NonZeroU32;
use std::path::{Path, PathBuf};
use std::time::Duration;

use schemars::JsonSchema;
use smithay::utils::{Logical, Point, Size};
use vaht_ipc::{
    DisplayNames, Interface, InterfaceVariants, Look, LookChoice, LookWithVariants, OutputLook,
    StyleVariants, Wallpapers, WorkspaceNumber,
};

pub(crate) use self::blur::BlurSettings;
pub(crate) use self::input::{
    AccelProfile, AccelSpeed, ClickMethod, DeviceSettings, InputSettings, ScrollMethod, SendEvents,
    TapButtonMap,
};
pub(super) use self::interface::built_in_interface;
pub(crate) use self::interface::{FrameShown, FramesShown, InterfaceId, InterfacePart};
pub(crate) use self::length::{Length, WidthPercent};
pub(crate) use self::lock::LockSettings;
pub(crate) use self::logging::{FileCount, LoggingSettings};
pub(crate) use self::notifications::NotificationSettings;
pub(crate) use self::programs::ProgramSettings;
pub use self::programs::{NotificationDaemonChoice, ProgramChoice, ProgramRole};
pub(crate) use self::taskbar::{
    TaskbarAlign, TaskbarEdge, TaskbarRows, TaskbarSettings, TaskbarWidget, WindowListScope,
};
pub(crate) use self::taskbar_button::{ButtonName, ClickCommand, TaskbarButton};
use crate::input_emulation::InputEmulationSettings;
use crate::session_environment::ActivationUpdate;
use crate::window_manager::{
    ColumnDirection, PlacementStrategy, Room, RowDirection, TileCell, TitlebarButtons, WindowAlpha,
};

/// Every setting.
#[derive(
    Debug, Clone, PartialEq, Eq, Default, serde::Deserialize, serde::Serialize, JsonSchema,
)]
#[serde(default, deny_unknown_fields)]
pub(crate) struct Settings {
    /// The style: `styles/<name>.toml`; `classic` when absent.
    #[schemars(extend("x-vaht-names" = "styles"))]
    pub(crate) style: Option<String>,
    /// The variant of the style, by its name in `style_variants`; the style as
    /// it comes when absent.
    pub(crate) style_variant: Option<String>,
    /// The workspaces that show another style variant, by number:
    /// `[workspace_styles.2]`.
    pub(crate) workspace_styles: BTreeMap<WorkspaceNumber, LookChoice>,
    /// The outputs, by connector or by the display's make and model, that show
    /// another style variant, perhaps others on some workspaces:
    /// `[outputs.HDMI-A-1]`, `[outputs."Dell Inc. DELL E2416H".workspaces.2]`.
    pub(crate) outputs: BTreeMap<String, OutputLook>,
    /// The style variants: choices of a style's options, and the GTK theme of
    /// vaht's windows, under a name; by style, then by name:
    /// `[style_variants.classic."red tint"]`.
    ///
    /// These settings and the output profiles say which is shown where. The
    /// Output settings window edits them.
    #[schemars(extend("x-vaht-window" = "outputs"))]
    pub(crate) style_variants: StyleVariants,
    /// The taskbar's settings: whether it is on, its edge and rows, and what it holds.
    pub(crate) taskbar: TaskbarSettings,
    /// How windows behave and look.
    pub(crate) windows: WindowSettings,
    /// The wallpapers.
    pub(crate) wallpaper: Wallpapers,
    /// Whether and how strongly what is behind windows asking for it is
    /// blurred.
    pub(crate) blur: BlurSettings,
    /// Which window gets keyboard focus, and when windows rise.
    pub(crate) focus: FocusSettings,
    /// Where new windows go.
    pub(crate) placement: PlacementSettings,
    /// The workspaces' names, which also say how many there are.
    pub(crate) workspaces: WorkspaceSettings,
    /// How menus search, and which icons they show.
    pub(crate) menus: MenuSettings,
    /// Which interface variant each output shows, perhaps others on some
    /// workspaces: `variant` in `[interface]`, `[interface.outputs.HDMI-A-1]`,
    /// `[interface.workspaces.2]` and
    /// `[interface.outputs.HDMI-A-1.workspaces.2]`.
    pub(crate) interface: Interface,
    /// The interface variants: what the taskbar, frames and menus show, and
    /// blur, under a name: `[interface_variants.compact]`.
    ///
    /// `interface` and the output profiles say which is shown where. The Output
    /// settings window edits them.
    #[schemars(extend("x-vaht-window" = "outputs"))]
    pub(crate) interface_variants: InterfaceVariants<InterfacePart>,
    /// How pointing devices behave.
    pub(crate) input: InputSettings,
    /// How a held key repeats.
    pub(crate) keyboard: KeyboardSettings,
    /// Starting the session.
    pub(crate) session: SessionSettings,
    /// What happens while the session is locked: screens going to sleep,
    /// and outputs left as they are.
    pub(crate) lock: LockSettings,
    /// X11 programs.
    pub(crate) xwayland: XwaylandSettings,
    /// Screenshots, as the `screenshot` action takes them.
    pub(crate) screenshots: ScreenshotSettings,
    /// The picture of the outputs in the Output settings window.
    pub(crate) outputs_picture: OutputsPictureSettings,
    /// How long vaht's notifications stay.
    pub(crate) notifications: NotificationSettings,
    /// The terminal, web browser and screen locker the person's keys start.
    pub(crate) programs: ProgramSettings,
    /// vaht's IPC socket.
    pub(crate) ipc: IpcSettings,
    /// How big the log file may grow, and how many are kept.
    pub(crate) logging: LoggingSettings,
    /// What the displays connected are called, which the tables of one output
    /// may be named after.
    ///
    /// The outputs say it, not the file: see [`super::Config::show_on`].
    #[serde(skip)]
    pub(super) displays: DisplayNames,
}

impl Settings {
    /// Returns what every output looks like by these settings.
    pub(crate) fn whole_look(&self) -> Look {
        Look {
            style: self.style.clone(),
            style_variant: self.style_variant.clone(),
            workspace_styles: self.workspace_styles.clone(),
            outputs: self.outputs.clone(),
        }
    }

    /// Returns [`Self::whole_look`] with the style variants it may name.
    pub(crate) fn look_with_variants(&self) -> LookWithVariants {
        LookWithVariants {
            look: self.whole_look(),
            variants: self.style_variants.clone(),
            displays: self.displays.clone(),
        }
    }
}

impl Settings {
    /// Returns what vaht has built in for every setting, in
    /// `settings.toml`'s shape.
    pub(crate) fn built_in_table() -> toml::Table {
        toml::Table::try_from(Self::default())
            .expect("the built-in settings are plain data, always a TOML table")
    }

    /// Reads the settings from `table`, `settings.toml`'s.
    ///
    /// # Errors
    ///
    /// Returns what is wrong.
    pub(crate) fn from_table(table: toml::Table) -> Result<Self, String> {
        toml::Value::Table(table)
            .try_into()
            .map_err(|error: toml::de::Error| error.message().trim_end().to_owned())
    }
}

/// Which window gets keyboard focus, and when windows rise.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, serde::Deserialize, serde::Serialize, schemars::JsonSchema,
)]
#[serde(default, deny_unknown_fields)]
pub(crate) struct FocusSettings {
    /// How focus moves.
    pub(crate) model: FocusModel,
    /// Whether clicking a window raises it.
    pub(crate) raise_on_click: bool,
    /// Whether a window focused by the pointer rises, after
    /// `auto_raise_delay_milliseconds`; with sloppy focus only, as in Fluxbox.
    pub(crate) auto_raise: bool,
    /// How long the pointer must rest on a window before it rises.
    auto_raise_delay_milliseconds: u64,
    /// Whether a new window takes focus.
    pub(crate) focus_new_windows: bool,
}

impl FocusSettings {
    /// Returns how long the pointer must rest on a window before it rises.
    pub(crate) const fn auto_raise_delay(&self) -> Duration {
        Duration::from_millis(self.auto_raise_delay_milliseconds)
    }
}

impl Default for FocusSettings {
    fn default() -> Self {
        Self {
            model: FocusModel::Click,
            raise_on_click: true,
            auto_raise: true,
            auto_raise_delay_milliseconds: 250,
            focus_new_windows: true,
        }
    }
}

/// How keyboard focus moves between windows.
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
pub(crate) enum FocusModel {
    /// A window takes focus when clicked (Fluxbox's `ClickFocus`).
    #[default]
    Click,
    /// A window takes focus when the pointer enters it.
    ///
    /// It keeps it while the pointer is on the desktop (Fluxbox's
    /// `MouseFocus`).
    Sloppy,
    /// As sloppy, but a window takes focus only when the pointer moves into it from elsewhere.
    ///
    /// One raised, opened or moved under the pointer does not, however the
    /// pointer moves within it after (Fluxbox's `StrictMouseFocus`).
    StrictSloppy,
}

impl FocusModel {
    /// Returns whether the pointer moves focus.
    pub(crate) const fn follows_pointer(self) -> bool {
        matches!(self, Self::Sloppy | Self::StrictSloppy)
    }
}

/// Where new windows go.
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
#[serde(default, deny_unknown_fields)]
pub(crate) struct PlacementSettings {
    /// How a place is chosen.
    pub(crate) strategy: PlacementStrategy,
    /// Which way rows are scanned.
    pub(crate) row_direction: RowDirection,
    /// Which way columns are scanned.
    pub(crate) column_direction: ColumnDirection,
}

impl PlacementSettings {
    /// Returns where the top-left corner of a new window of `size` (frame
    /// included) goes in `room`.
    pub(crate) fn place(self, size: Size<i32, Logical>, room: &Room) -> Point<i32, Logical> {
        self.strategy
            .place(size, room, self.row_direction, self.column_direction)
    }
}

/// How windows behave and look.
#[derive(
    Debug, Clone, PartialEq, Eq, serde::Deserialize, serde::Serialize, schemars::JsonSchema,
)]
#[serde(default, deny_unknown_fields)]
pub(crate) struct WindowSettings {
    /// How close, in pixels, a moved window's edge must come to snap to an
    /// edge.
    ///
    /// It snaps to an output's or another window's edge; 0 is never.
    pub(crate) edge_snap_distance: u16,
    /// The longest time between the presses of a double click.
    double_click_milliseconds: u64,
    /// How opaque a focused window is, 0 to 255.
    #[serde(skip)]
    focused_alpha: u8,
    /// How opaque an unfocused window is, 0 to 255.
    #[serde(skip)]
    unfocused_alpha: u8,
    /// Whether a window resized by hand takes each size as the pointer moves.
    ///
    /// Otherwise an outline shows the size, which the window takes when the
    /// drag ends.
    pub(crate) opaque_resize: bool,
    /// What the frame shows.
    pub(crate) frame: FrameSettings,
    /// Snapping a dragged window to the output's edges.
    pub(crate) snapping: SnapSettings,
}

impl WindowSettings {
    /// Returns the longest time between the presses of a double click.
    pub(crate) const fn double_click_interval(&self) -> Duration {
        Duration::from_millis(self.double_click_milliseconds)
    }

    /// Returns how opaque windows are, focused and not.
    pub(crate) const fn alpha(&self) -> WindowAlpha {
        WindowAlpha {
            focused: self.focused_alpha,
            unfocused: self.unfocused_alpha,
        }
    }
}

impl Default for WindowSettings {
    fn default() -> Self {
        Self {
            edge_snap_distance: 10,
            double_click_milliseconds: 250,
            focused_alpha: 255,
            unfocused_alpha: 255,
            opaque_resize: false,
            frame: FrameSettings::default(),
            snapping: SnapSettings::default(),
        }
    }
}

/// Snapping a dragged window to the output's edges (fluxland's snap
/// zones and layout picker).
#[derive(
    Debug, Clone, PartialEq, Eq, serde::Deserialize, serde::Serialize, schemars::JsonSchema,
)]
#[serde(default, deny_unknown_fields)]
pub(crate) struct SnapSettings {
    /// Whether a window dragged to an edge takes that half, quarter or
    /// the whole usable area when let go.
    pub(crate) enabled: bool,
    /// How close, in pixels, the pointer must come to an edge.
    pub(crate) zone_distance: u16,
    /// Whether dragging to the middle of the top edge shows the layout picker.
    #[serde(skip)]
    pub(crate) layout_picker: bool,
    /// How wide each layout's thumbnail is, in pixels (60 to 300).
    pub(crate) picker_size: u16,
    /// How many thumbnails to a row; 0 for as many as fit.
    pub(crate) picker_columns: u16,
    /// The picker's layouts, each a list of cells.
    ///
    /// A cell is `[x, y, width, height]` in thousandths of the usable area, as
    /// `tile` takes them.
    #[serde(deserialize_with = "SnapSettings::deserialize_layouts")]
    pub(crate) layouts: Vec<Vec<TileCell>>,
}

impl SnapSettings {
    /// Returns the thumbnail width, kept to 60 to 300 pixels.
    pub(crate) fn thumbnail_size(&self) -> u16 {
        self.picker_size.clamp(60, 300)
    }

    /// Reads the layouts, refusing a cell outside the usable area.
    fn deserialize_layouts<'de, D: serde::Deserializer<'de>>(
        deserializer: D,
    ) -> Result<Vec<Vec<TileCell>>, D::Error> {
        let layouts: Vec<Vec<[u16; 4]>> = serde::Deserialize::deserialize(deserializer)?;
        layouts
            .into_iter()
            .map(|cells| {
                cells
                    .into_iter()
                    .map(|[x, y, width, height]| {
                        TileCell::new(x, y, width, height).ok_or_else(|| {
                            serde::de::Error::custom(format!(
                                "[{x}, {y}, {width}, {height}] is no cell: thousandths, \
                                 not empty, inside 1000"
                            ))
                        })
                    })
                    .collect()
            })
            .collect()
    }

    /// fluxland's layouts, in two rows of four.
    ///
    /// They are splits in two (left heavy, even, right heavy, top and bottom),
    /// then a wide middle, three columns, a big cell with two beside it, and
    /// four quarters.
    fn default_layouts() -> Vec<Vec<TileCell>> {
        let layouts: [&[[u16; 4]]; 8] = [
            &[[0, 0, 667, 1000], [667, 0, 333, 1000]],
            &[[0, 0, 500, 1000], [500, 0, 500, 1000]],
            &[[0, 0, 333, 1000], [333, 0, 667, 1000]],
            &[[0, 0, 1000, 500], [0, 500, 1000, 500]],
            &[[0, 0, 250, 1000], [250, 0, 500, 1000], [750, 0, 250, 1000]],
            &[[0, 0, 333, 1000], [333, 0, 334, 1000], [667, 0, 333, 1000]],
            &[[0, 0, 500, 1000], [500, 0, 500, 500], [500, 500, 500, 500]],
            &[
                [0, 0, 500, 500],
                [500, 0, 500, 500],
                [0, 500, 500, 500],
                [500, 500, 500, 500],
            ],
        ];
        layouts
            .iter()
            .map(|cells| {
                cells
                    .iter()
                    .filter_map(|&[x, y, width, height]| TileCell::new(x, y, width, height))
                    .collect()
            })
            .collect()
    }
}

impl Default for SnapSettings {
    fn default() -> Self {
        Self {
            enabled: true,
            zone_distance: 10,
            layout_picker: true,
            picker_size: 120,
            picker_columns: 4,
            layouts: Self::default_layouts(),
        }
    }
}

/// What a window's frame shows.
#[derive(
    Debug, Clone, PartialEq, Eq, serde::Deserialize, serde::Serialize, schemars::JsonSchema,
)]
#[serde(default, deny_unknown_fields)]
pub(crate) struct FrameSettings {
    /// The buttons on each side of the title.
    #[serde(skip)]
    pub(crate) titlebar_buttons: TitlebarButtons,
    /// Whether frames have a handle along the bottom, with grips, as tall
    /// as the style's `window.handle` height.
    #[serde(skip)]
    pub(crate) handle: bool,
    /// Whether the titlebar shows the window's icon left of its title.
    #[serde(skip)]
    pub(crate) icon: bool,
    /// Whether a window maximized along both axes has no borders along its
    /// outer edges, and square corners.
    ///
    /// The lines inside the frame, such as the one under the titlebar, stay.
    /// There is nothing at the screen's edge to press by mistake, and the
    /// edge, thrown at with the pointer, reaches the window's content.
    pub(crate) hide_outer_borders_when_maximized: bool,
}

impl Default for FrameSettings {
    fn default() -> Self {
        Self {
            titlebar_buttons: TitlebarButtons::default(),
            handle: false,
            icon: true,
            hide_outer_borders_when_maximized: true,
        }
    }
}

/// The workspaces.
#[derive(
    Debug, Clone, PartialEq, Eq, serde::Deserialize, serde::Serialize, schemars::JsonSchema,
)]
#[serde(default, deny_unknown_fields)]
pub(crate) struct WorkspaceSettings {
    /// Their names, which also say how many there are; never empty.
    #[serde(deserialize_with = "WorkspaceSettings::deserialize_names")]
    names: Vec<String>,
}

impl WorkspaceSettings {
    /// Returns the workspaces' names; there is at least one.
    pub(crate) fn names(&self) -> &[String] {
        &self.names
    }

    /// Reads the names, refusing an empty list: there is always a workspace.
    fn deserialize_names<'de, D: serde::Deserializer<'de>>(
        deserializer: D,
    ) -> Result<Vec<String>, D::Error> {
        let names: Vec<String> = serde::Deserialize::deserialize(deserializer)?;
        if names.is_empty() {
            return Err(serde::de::Error::custom(
                "there must be at least one workspace",
            ));
        }
        Ok(names)
    }
}

impl Default for WorkspaceSettings {
    fn default() -> Self {
        Self {
            names: (1..=4)
                .map(|number| format!("Workspace {number}"))
                .collect(),
        }
    }
}

/// Menus.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, serde::Deserialize, serde::Serialize, schemars::JsonSchema,
)]
#[serde(default, deny_unknown_fields)]
pub(crate) struct MenuSettings {
    /// How long the pointer rests on a submenu's item before it opens.
    submenu_delay_milliseconds: u64,
    /// How typing in an open menu finds an item.
    pub(crate) search: MenuSearch,
    /// Whether menus show icons at all.
    ///
    /// With this off, no item has one, whatever its own or the settings below
    /// say.
    #[serde(skip)]
    pub(crate) icons: bool,
    /// Whether lists of windows show each window's icon.
    #[serde(skip)]
    pub(crate) window_icons: bool,
    /// Whether an item that runs a program and names no icon shows the
    /// program's.
    #[serde(skip)]
    pub(crate) infer_icons: bool,
}

/// How typing in an open menu finds an item (Fluxbox's `menuSearch`).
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
pub(crate) enum MenuSearch {
    /// Typing finds nothing.
    Off,
    /// The first item whose label starts with what was typed.
    #[default]
    ItemStart,
    /// The first item whose label has what was typed anywhere in it.
    Anywhere,
}

impl MenuSearch {
    /// Returns whether `label` is found by `typed`, in any letter case.
    pub(crate) fn finds(self, label: &str, typed: &str) -> bool {
        let (label, typed) = (label.to_lowercase(), typed.to_lowercase());
        match self {
            Self::Off => false,
            Self::ItemStart => label.starts_with(&typed),
            Self::Anywhere => label.contains(&typed),
        }
    }
}

impl MenuSettings {
    /// Returns how long the pointer rests on a submenu's item before it
    /// opens.
    pub(crate) const fn submenu_delay(self) -> Duration {
        Duration::from_millis(self.submenu_delay_milliseconds)
    }
}

impl Default for MenuSettings {
    fn default() -> Self {
        Self {
            submenu_delay_milliseconds: 200,
            search: MenuSearch::ItemStart,
            icons: true,
            window_icons: true,
            infer_icons: true,
        }
    }
}

/// vaht's IPC socket.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, serde::Deserialize, serde::Serialize, schemars::JsonSchema,
)]
#[serde(default, deny_unknown_fields)]
pub(crate) struct IpcSettings {
    /// Whether programs other than vaht's own dialogs may run commands
    /// over IPC; asking for windows and workspaces is always allowed.
    pub(crate) allow_commands: bool,
}

impl Default for IpcSettings {
    fn default() -> Self {
        Self {
            allow_commands: true,
        }
    }
}

/// How a held key repeats.
///
/// It is told to clients, which repeat it by their own clocks, and used for
/// repeating key bindings.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, serde::Deserialize, serde::Serialize, schemars::JsonSchema,
)]
#[serde(default, deny_unknown_fields)]
pub(crate) struct KeyboardSettings {
    /// How many milliseconds a held key waits before it repeats. Clients
    /// repeat it until they see it released, so a delay shorter than a
    /// moment vaht or the client is held up (a game's exit, for the GPU
    /// driver's lock) repeats keys that were only tapped.
    pub(crate) repeat_delay_milliseconds: u32,
    /// How many times a second a held key repeats once it has begun.
    pub(crate) repeat_rate: NonZeroU32,
}

impl KeyboardSettings {
    /// Keys a second a held key repeats at by default, as X servers do.
    const DEFAULT_REPEAT_RATE: NonZeroU32 = NonZeroU32::new(25).unwrap();

    /// Returns the repeat delay as the protocol sends it, in milliseconds.
    pub(crate) fn protocol_repeat_delay(self) -> i32 {
        i32::try_from(self.repeat_delay_milliseconds).unwrap_or(i32::MAX)
    }

    /// Returns the repeat rate as the protocol sends it, per second.
    pub(crate) fn protocol_repeat_rate(self) -> i32 {
        i32::try_from(self.repeat_rate.get()).unwrap_or(i32::MAX)
    }
}

impl Default for KeyboardSettings {
    fn default() -> Self {
        Self {
            repeat_delay_milliseconds: 600,
            repeat_rate: Self::DEFAULT_REPEAT_RATE,
        }
    }
}

/// Screenshots, as the `screenshot` action takes them.
#[derive(
    Debug, Clone, PartialEq, Eq, Default, serde::Deserialize, serde::Serialize, JsonSchema,
)]
#[serde(default, deny_unknown_fields)]
pub(crate) struct ScreenshotSettings {
    /// Where they are saved, `~/` being the home directory, for a binding
    /// that names no directory of its own. Unset, `Screenshots` in the
    /// pictures directory (`XDG_PICTURES_DIR`, from the environment or
    /// `user-dirs.dirs`), else in `~/Pictures`.
    #[schemars(title = "Folder")]
    pub(crate) directory: Option<String>,
}

/// The picture of the outputs in the Output settings window.
#[derive(
    Debug, Clone, PartialEq, Eq, Default, serde::Deserialize, serde::Serialize, JsonSchema,
)]
#[serde(default, deny_unknown_fields)]
pub(crate) struct OutputsPictureSettings {
    /// Whether the selected output has a line around it, outside its frame.
    /// Without it, the selected one is told by its frame, which looks focused.
    ///
    /// One drawn without a frame has the line either way.
    pub(crate) outline_selected: bool,
}

/// X11 programs, through Xwayland.
#[derive(
    Debug, Clone, PartialEq, Eq, serde::Deserialize, serde::Serialize, schemars::JsonSchema,
)]
#[serde(default, deny_unknown_fields)]
pub(crate) struct XwaylandSettings {
    /// Whether vaht starts Xwayland, so X11 programs run; read at start.
    pub(crate) enabled: bool,
    /// The X resources file loaded into Xwayland when it starts, as xrdb does
    /// in an X session.
    ///
    /// `~/.Xresources` unless this names another, or is `false` for none.
    pub(crate) resources: XResources,
    /// Which X programs may move the pointer and press keys through XTest.
    pub(crate) input_emulation: InputEmulationSettings,
}

impl Default for XwaylandSettings {
    fn default() -> Self {
        Self {
            enabled: true,
            resources: XResources::default(),
            input_emulation: InputEmulationSettings::default(),
        }
    }
}

impl XwaylandSettings {
    /// Returns the X resources file's path (see
    /// [`vaht_ipc::places::file_path`]), if one is set.
    pub(crate) fn resources_path(&self, config_directory: &Path) -> Option<PathBuf> {
        match &self.resources {
            XResources::Off => None,
            XResources::File(path) => vaht_ipc::places::file_path(path, config_directory),
        }
    }
}

/// Which X resources file Xwayland loads: a path, or none (`false`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum XResources {
    /// None is loaded.
    Off,
    /// This file, as [`vaht_ipc::places::file_path`] reads it.
    File(String),
}

impl XResources {
    /// The file an X session loads, as `xrdb` does from its startup script.
    pub(crate) const DEFAULT_FILE: &'static str = "~/.Xresources";

    /// Returns whether this is the default file, which a home without it
    /// need not be told of.
    pub(crate) fn is_default(&self) -> bool {
        *self == Self::default()
    }
}

impl Default for XResources {
    fn default() -> Self {
        Self::File(Self::DEFAULT_FILE.to_owned())
    }
}

/// How `resources` is written: a path, or a flag.
#[derive(serde::Deserialize)]
#[serde(untagged)]
enum WrittenXResources {
    /// `false` for none, or `true` for the default file.
    Flag(bool),
    /// A path.
    Path(String),
}

impl<'de> serde::Deserialize<'de> for XResources {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        match WrittenXResources::deserialize(deserializer).map_err(|_unmatched| {
            serde::de::Error::custom("resources is a file's path, or false for none")
        })? {
            WrittenXResources::Flag(false) => Ok(Self::Off),
            WrittenXResources::Flag(true) => Ok(Self::default()),
            WrittenXResources::Path(path) => Ok(Self::File(path)),
        }
    }
}

impl serde::Serialize for XResources {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        match self {
            Self::Off => serializer.serialize_bool(false),
            Self::File(path) => serializer.serialize_str(path),
        }
    }
}

impl JsonSchema for XResources {
    fn schema_name() -> std::borrow::Cow<'static, str> {
        "XResources".into()
    }

    fn json_schema(_generator: &mut schemars::SchemaGenerator) -> schemars::Schema {
        schemars::json_schema!({
            "oneOf": [
                {
                    "type": "string",
                    "title": "A file",
                    "description": "The X resources file loaded into Xwayland, such as \
                                    ~/.Xresources (the default); a relative path is from the \
                                    configuration directory.",
                    "default": Self::DEFAULT_FILE,
                },
                {
                    "const": false,
                    "title": "None",
                    "description": "Load no X resources.",
                },
            ],
        })
    }
}

/// Starting the session.
#[derive(
    Debug, Clone, PartialEq, Eq, Default, serde::Deserialize, serde::Serialize, JsonSchema,
)]
#[serde(default, deny_unknown_fields)]
pub(crate) struct SessionSettings {
    /// When the D-Bus and systemd activation environment is told of the
    /// session, so portals find it; read at start.
    pub(crate) update_activation_environment: ActivationUpdate,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::Config;

    #[test]
    fn the_built_in_file_says_what_the_defaults_are() {
        let file = Config::FILES
            .iter()
            .find(|file| file.name == "settings.toml")
            .expect("settings.toml is a configuration file");
        let parsed: Settings = toml::from_str(file.defaults).expect("the built-in file is valid");
        assert_eq!(parsed, Settings::default());
    }

    #[test]
    fn the_built_in_table_reads_back_as_the_defaults() {
        let table = Settings::built_in_table();
        assert_eq!(Settings::from_table(table), Ok(Settings::default()));
    }

    #[rstest::rstest]
    #[case::unset("", XResources::File("~/.Xresources".to_owned()))]
    #[case::a_file(
        "resources = \"custom/Xresources\"\n",
        XResources::File("custom/Xresources".to_owned())
    )]
    #[case::none("resources = false\n", XResources::Off)]
    #[case::the_default_again("resources = true\n", XResources::File("~/.Xresources".to_owned()))]
    fn x_resources_are_the_users_file_by_default_and_can_be_changed_or_turned_off(
        #[case] text: &str,
        #[case] expected: XResources,
    ) {
        let parsed: Settings =
            toml::from_str(&format!("[xwayland]\n{text}")).expect("the test's TOML is well-formed");
        assert_eq!(parsed.xwayland.resources, expected);
    }

    #[test]
    fn x_resources_that_are_neither_a_path_nor_false_are_refused() {
        let error =
            toml::from_str::<Settings>("[xwayland]\nresources = 3\n").expect_err("a number");
        assert!(error.to_string().contains("false for none"), "{error}");
    }

    #[test]
    fn only_the_users_own_file_is_the_default_that_may_be_missing() {
        assert!(XResources::default().is_default());
        assert!(!XResources::File("other".to_owned()).is_default());
        assert!(!XResources::Off.is_default());
    }

    #[test]
    fn missing_keys_keep_their_defaults() {
        let parsed: Settings =
            toml::from_str("[focus]\nmodel = \"sloppy\"\n").expect("a valid file");
        assert_eq!(parsed.focus.model, FocusModel::Sloppy);
        assert!(parsed.focus.raise_on_click, "the rest stays default");
        assert_eq!(parsed.windows, WindowSettings::default());
    }

    #[test]
    fn there_is_always_a_workspace() {
        let error =
            toml::from_str::<Settings>("[workspaces]\nnames = []\n").expect_err("no workspaces");
        assert!(
            error.message().contains("at least one workspace"),
            "{error}"
        );
    }

    #[test]
    fn settings_for_features_vaht_lacks_are_refused() {
        let error = toml::from_str::<Settings>("[taskbar]\ncolumns = 2\n").expect_err("no columns");
        assert!(error.message().contains("unknown field"), "{error}");
    }
}
