//! Drives a headless vaht from tests: real clients, pointer input and
//! screenshots.
//!
//! [`HeadlessVaht`] runs the `vaht` executable with `--backend headless` and
//! private runtime, configuration and log directories, and reads its log and
//! exit report. A
//! [`TestClient`] connects to it like any Wayland program: it opens
//! solid-colored windows, moves and clicks a virtual pointer, types on a
//! virtual keyboard, and takes
//! [`Screenshot`]s through the same capture protocol `grim` uses. Nothing
//! reaches the developer's own session.

#![expect(
    clippy::disallowed_methods,
    reason = "the tests run the programs under test and read their output; Launcher starts a \
              user's programs"
)]

mod client;
mod clipboard;
mod foreign_toplevel_client;
mod gamma_control;
mod headless;
mod icc;
mod input_method;
mod leftovers;
mod metrics;
mod output_configurator;
mod output_power;
mod pager;
mod picture;
mod queue;
mod sandbox;
mod screenshot;
mod session_bus;
mod wait;
mod window_capture;
mod window_list;
mod x11_client;
mod xsettings;

pub use client::{
    BUTTON_LEFT, BUTTON_RIGHT, DragEnd, KdeAsking, KdeExchange, KeyRepeat, KeyboardFocus,
    OUTSIDE_COLOR, POPUP_COLOR, Presentation, TestClient, TestLayer, TheToplevel, Told,
    WINDOW_COLOR, WINDOW_SIZE, keys,
};
pub use clipboard::{ClipboardManager, Selection};
pub use foreign_toplevel_client::{ForeignToplevelClient, ManagedWindow};
pub use gamma_control::GammaControl;
pub use headless::{ExitReport, HeadlessVaht, ProcessStatus};
pub use icc::{SRGB_COLORANTS, matrix_profile};
pub use input_method::InputMethod;
pub use metrics::{BUILT_IN_METRICS, StyleMetrics};
pub use output_configurator::{
    ConfigurationResult, ConfiguredHead, HeadChange, OutputConfigurator,
};
pub use output_power::OutputPowerControl;
pub use pager::{PagedWorkspace, Pager};
pub use picture::{halves_png, solid_png, solid_xcursor};
pub use sandbox::Sandbox;
pub use screenshot::{Bounds, Screenshot};
pub use session_bus::SessionBus;
/// What color management names transfer functions and primaries by.
pub use smithay_client_toolkit::reexports::protocols::wp::color_management::v1::client::{
    wp_color_manager_v1::Primaries, wp_color_manager_v1::TransferFunction,
};
pub use wait::{monotonic_now, wait_for_file};
pub use window_capture::WindowCapturer;
pub use window_list::{ListedWindow, WindowList};
pub use x11_client::{StateChange, X11Client};
pub use xsettings::XSetting;
