//! What vaht says of the things it manages: windows, workspaces, outputs, input
//! devices, the tray's items and the session.

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::{OutputTransform, Vrr};

/// One window, as IPC describes it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "the wire format: each is an independent fact about a window"
)]
pub struct WindowDescription {
    /// Its id, which no other window ever has while vaht runs.
    pub id: u64,
    /// Its identifier in `ext_foreign_toplevel_list_v1`, by which programs
    /// that capture or list windows know it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub toplevel_identifier: Option<String>,
    /// Its id for X11 programs, if it is one's.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub x11_window: Option<u32>,
    /// The window's title.
    pub title: String,
    /// Its application id (Wayland's `app_id`).
    pub app_id: String,
    /// Its program's name for which of its windows it is, if it gave one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tag: Option<String>,
    /// What its program says the window is for, if it said.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    /// The number of its workspace, from 1; none when it is on every one.
    pub workspace: Option<usize>,
    /// Whether it has keyboard focus.
    pub is_focused: bool,
    /// The connector of the output it is on, if one is on.
    pub output: Option<String>,
    /// What it covers with its frame, as `move-to` places it.
    pub area: AreaDescription,
    /// What its content covers, as `resize-to` sizes it.
    pub content_area: AreaDescription,
    /// How it is placed.
    pub placement: WindowPlacement,
    /// The layer it is stacked in, as `set-layer` names it.
    pub layer: String,
    /// How opaque it is now, as `set-alpha` takes it: 0 to 255.
    pub alpha: u8,
    /// The process that owns it, if known.
    pub pid: Option<i32>,
    /// Whether it is an X11 program's, shown through Xwayland.
    pub is_x11: bool,
    /// Whether it is minimized.
    pub is_minimized: bool,
    /// Whether it is rolled up into its titlebar.
    pub is_shaded: bool,
    /// Whether its program has stopped answering.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub is_unresponsive: bool,
    /// Whether it wants attention it has not had.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub wants_attention: bool,
    /// The id of the window it is a dialog of, if any.
    #[serde(default)]
    pub parent: Option<u64>,
}

/// One workspace, as IPC describes it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct WorkspaceDescription {
    /// Its number, from 1.
    pub number: usize,
    /// The workspace's name.
    pub name: String,
    /// Whether it is the one shown.
    pub is_current: bool,
    /// How many windows are on it, those on every workspace not counted.
    pub window_count: usize,
    /// Whether a window on it wants attention it has not had.
    pub wants_attention: bool,
    /// The id of the window on it that last had the keyboard focus.
    pub last_focused_window: Option<u64>,
}

/// One output, as IPC describes it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "the wire format: each is an independent fact about an output"
)]
pub struct OutputDescription {
    /// Its connector's name, such as `HDMI-A-1`.
    pub connector: String,
    /// The display's manufacturer, as its EDID gives it.
    pub make: String,
    /// The display's model.
    pub model: String,
    /// The display's serial number; empty when it gives none.
    pub serial: String,
    /// Whether it is on.
    pub is_enabled: bool,
    /// Whether it is the primary output.
    pub is_primary: bool,
    /// Its mode, when it is on.
    pub mode: Option<ModeDescription>,
    /// The modes it offers.
    pub modes: Vec<ModeDescription>,
    /// The mode it prefers, one of `modes`, if it says.
    pub preferred_mode: Option<ModeDescription>,
    /// How it is turned.
    pub transform: OutputTransform,
    /// Where its top left corner is in the layout, in logical pixels.
    pub position: [i32; 2],
    /// How much larger everything is drawn on it.
    pub scale: f64,
    /// When its refresh rate follows what is shown.
    pub vrr: Vrr,
    /// Whether it is to be driven in HDR; it is, if it can be.
    pub hdr: bool,
    /// Whether its last changed frame was a program's own buffer shown with no
    /// copy.
    ///
    /// That is direct scanout, which spares a fullscreen game a draw.
    pub is_scanned_out: bool,
}

/// An output's mode, as IPC describes it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ModeDescription {
    /// Its width, in pixels.
    pub width: i32,
    /// Its height, in pixels.
    pub height: i32,
    /// Its refresh rate, in millihertz.
    pub refresh_millihertz: i32,
}

/// A window the user clicked to choose it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct PickedWindow {
    /// Its id, as [`WindowDescription`] has it.
    pub id: u64,
    /// Its application id (an X11 window's class), which window rules match.
    pub app_id: String,
    /// Its title when clicked.
    pub title: String,
}

/// A rectangle, in logical pixels, from the top left corner of the layout of
/// the outputs.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct AreaDescription {
    /// Where its left edge is.
    pub x: i32,
    /// Where its top edge is.
    pub y: i32,
    /// How wide it is.
    pub width: i32,
    /// How tall it is.
    pub height: i32,
}

/// Written as X11 writes a geometry: `800x600+10-20`.
impl std::fmt::Display for AreaDescription {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            formatter,
            "{}x{}{:+}{:+}",
            self.width, self.height, self.x, self.y
        )
    }
}

/// How a window is placed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub enum WindowPlacement {
    /// Wherever it was put.
    Floating,
    /// Filling the room windows have on its output.
    Maximized,
    /// As wide as that room.
    MaximizedHorizontally,
    /// As tall as that room.
    MaximizedVertically,
    /// On a cell of that room, as `tile` and the layout picker place it.
    Tiled,
    /// Covering its whole output.
    Fullscreen,
}

/// What a bar or a script may want to know of the session as a whole.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "the wire format: each is an independent fact about the session"
)]
pub struct SessionStatus {
    /// The key mode that is on; `default` is the one of `[keys]`.
    pub key_mode: String,
    /// The keyboard layout in use, as its keymap names it: `English (US)`.
    pub keyboard_layout: String,
    /// Whether Caps Lock is on.
    pub is_caps_lock_on: bool,
    /// Whether Num Lock is on.
    pub is_num_lock_on: bool,
    /// Whether the session is locked.
    pub is_locked: bool,
    /// Whether a laptop's lid is closed.
    pub is_lid_closed: bool,
}

/// One item of the tray, as IPC describes it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct TrayItemDescription {
    /// Its place in the tray, from 1 at the left, which `activate-tray-item`
    /// and `tray-item-menu` take.
    pub number: usize,
    /// The application's name for it, which `taskbar.tray.pin_left` and
    /// `pin_right` take.
    pub id: String,
    /// Its title; empty when it gives none.
    pub title: String,
    /// What its tooltip says, if it has one.
    pub tooltip: Option<String>,
    /// The process of its program, if known.
    pub pid: Option<u32>,
    /// Whether it has a menu vaht can show.
    pub has_menu: bool,
    /// Whether it asks for attention.
    pub wants_attention: bool,
}

/// One input device, as IPC describes it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct InputDeviceDescription {
    /// Its name, which `[input.device."<name>"]` of `settings.toml` takes.
    pub name: String,
    /// The USB or PCI id of its maker.
    pub vendor_id: u32,
    /// The maker's id for the product.
    pub product_id: u32,
    /// What it is; a device may be several.
    pub kinds: Vec<InputDeviceKind>,
}

/// What an input device is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub enum InputDeviceKind {
    /// It has keys.
    Keyboard,
    /// It moves the pointer: a mouse or a trackball.
    Pointer,
    /// It moves the pointer, and a finger can tap it.
    Touchpad,
    /// A touchscreen.
    Touch,
    /// A drawing tablet's pen.
    TabletTool,
    /// A drawing tablet's buttons, rings and strips.
    TabletPad,
    /// It knows gestures, such as a swipe of three fingers.
    Gesture,
    /// A switch, such as a laptop's lid.
    Switch,
}

/// Written as the protocol writes it: `tablet-tool`.
impl std::fmt::Display for InputDeviceKind {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(match self {
            Self::Keyboard => "keyboard",
            Self::Pointer => "pointer",
            Self::Touchpad => "touchpad",
            Self::Touch => "touch",
            Self::TabletTool => "tablet-tool",
            Self::TabletPad => "tablet-pad",
            Self::Gesture => "gesture",
            Self::Switch => "switch",
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_area_is_written_as_a_geometry() {
        let area = AreaDescription {
            x: 10,
            y: -20,
            width: 800,
            height: 600,
        };
        assert_eq!(area.to_string(), "800x600+10-20");
    }

    #[test]
    fn a_device_kind_is_shown_as_the_protocol_writes_it() {
        for kind in [
            InputDeviceKind::Keyboard,
            InputDeviceKind::Pointer,
            InputDeviceKind::Touchpad,
            InputDeviceKind::Touch,
            InputDeviceKind::TabletTool,
            InputDeviceKind::TabletPad,
            InputDeviceKind::Gesture,
            InputDeviceKind::Switch,
        ] {
            let written = serde_json::to_value(kind).expect("a plain name");
            assert_eq!(written, kind.to_string());
        }
    }
}
