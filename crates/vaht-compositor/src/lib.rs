//! The vaht compositor: windows, outputs, input and rendering, built on Smithay.
//!
//! The design is in `docs/design/01-object-model.md`. The window manager
//! (`window_manager`) decides everything about windows, workspaces and
//! focus, with no Wayland in it; one [`Compositor`] state holds it and the
//! other subsystems, routes events between them and carries its decisions
//! out through Smithay, whose handler traits in `protocols` are thin
//! gateways.
//!
//! The foundations every subsystem uses are public: counted resources ([`resources`]) and self-removing event-loop
//! registrations ([`event_source`]).

mod backend;
mod backlight;
mod brightness;
mod buffer_fences;
mod bus;
mod button_codes;
mod capture;
mod chord_recording;
mod client;
mod client_cleanup;
mod color;
mod compositor;
mod computer_alias;
mod config;
mod config_banner;
mod config_state;
mod cursor;
mod debug_hooks;
mod desktop_settings;
mod draw_prompt;
mod entry_watch;
mod event_loop_handles;
pub mod event_source;
mod execution;
mod file_watch;
mod focus_target;
mod frame_pacing;
mod frame_preview;
mod gamma;
mod gestures;
mod grab;
mod gtk_3_settings;
mod hang_watch;
mod icon_reader;
mod idle;
mod input;
mod input_emulation;
mod input_latency;
mod ipc;
mod key_chain;
mod key_mode_popup;
mod launcher;
mod layers;
mod level_indicator;
mod lid;
mod lock_requests;
mod locked_screens;
mod log_fields;
mod log_filter;
mod log_rotation;
mod mailbox;
mod menu;
mod modifier_tap;
mod not_done;
mod notifications;
mod output_management;
mod output_power;
mod outputs;
mod picker;
mod pointer_glide;
mod pointer_lock;
mod pointing_devices;
mod presentation;
mod program_finder;
mod protocols;
mod rate_limit;
mod readback;
mod readiness;
mod realtime;
mod release_thread;
mod render;
mod render_failures;
pub mod resources;
mod scene;
mod scene_changes;
mod screenshot;
mod screenshot_flow;
mod session_dialogs;
mod session_environment;
mod session_lock;
mod shared_memory;
mod signals;
mod tablet;
mod taskbar;
mod taskbars;
mod tooltip;
mod toplevel_list;
mod toplevel_management;
mod toplevels;
mod touch;
mod tray;
mod typesetting;
mod waiting_trust;
mod wall_clock;
mod window_manager;
mod window_picking;
mod workspace_pager;
mod xwayland;

pub use backend::{
    BackendChoice, BackendError, NESTED_SWAP_VARIABLES, RenderError, RequestedOutputs,
    RequestedOutputsError,
};
pub use client::ListenError;
pub use compositor::{Compositor, RunError, RunOptions};
pub use computer_alias::ComputerAlias;
pub use config::{
    ACTIONS, ActionDescription, Config, ConfigError, ConfigFile, NotificationDaemonChoice,
    ProgramChoice, ProgramRole,
};
pub use focus_target::FocusTarget;
pub use key_mode_popup::{KEY_MODE_POPUP_HIDDEN, KEY_MODE_POPUP_SHOWN};
pub use log_filter::{LogFilterControl, LogFilterHandle};
pub use log_rotation::LogRotation;
pub use program_finder::{FoundProgram, ProgramFinder, ProgramSource};
pub use readiness::{DISPLAY_FIELD as READY_DISPLAY_FIELD, VARIABLE as READY_VARIABLE};
pub use realtime::RealtimeRight;
pub use signals::ProcessSignals;
pub use window_manager::WindowId;
