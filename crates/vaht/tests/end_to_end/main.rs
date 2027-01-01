//! End-to-end tests: each module drives a headless vaht, its clients and
//! its command line, as a user's programs would.
//!
//! They are one test binary, not one per file, since each links all of
//! vaht and Smithay; nextest still runs every test in a process of its own.

#![expect(
    clippy::disallowed_methods,
    reason = "the tests run the programs under test and read their output; Launcher starts a \
              user's programs"
)]

mod bindings;
mod blur;
mod changed_outputs;
mod clipboard;
mod color;
mod color_preference;
mod command_line;
mod common;
mod config;
mod config_definition;
mod config_problems;
mod cursor;
mod headless;
mod idle;
mod input_method;
mod interface_variants;
mod ipc;
mod layers;
mod lock;
mod menus;
mod nested;
mod outputs;
mod outputs_commands;
mod pointer;
mod presentation;
mod queries;
mod render_stall;
mod rules;
mod sandbox;
mod scripted_pointer;
mod settings;
mod style_commands;
mod styles;
mod taskbar;
mod ui;
mod wallpaper;
mod window_list;
mod window_management;
mod window_queries;
mod xwayland;
