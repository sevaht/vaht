//! The vaht IPC protocol: the messages exchanged over vaht's Unix socket,
//! and a small blocking client.
//!
//! One JSON message per line, in both directions: a client writes a
//! [`Request`] and reads one [`Reply`] for it, in order; a client that
//! subscribed also reads [`Event`]s. The types here are
//! the single source of the protocol: vaht answers with them, `vaht`'s own
//! commands and the dialogs ask with them (02 §12).
//!
//! vaht listens at [`socket_path`] and tells the programs it starts where,
//! in [`SOCKET_VARIABLE`].

mod bindings;
mod client;
mod color;
mod computer;
mod config_path;
mod descriptions;
mod dialog;
mod display_names;
pub mod interface;
mod look;
mod look_with_variants;
mod menus;
mod message;
mod output_setup;
pub mod places;
mod pointer;
mod rules;
mod scope;
mod style_files;
mod style_variant;
mod targets;
mod variant_family;
mod wallpaper;
mod workspace_number;

use std::ffi::OsStr;
use std::path::{Path, PathBuf};

pub use bindings::{
    Binding, BindingEdit, BindingList, BindingTable, KeyModePopup, ModifierKey, MouseContext,
    NotABindingTable, PopupShow, SwitchFlip,
};
pub use client::{Client, ClientError, socket_from_environment, subscribed};
pub use color::{Color, ParseColorError};
pub use computer::{
    ComputerEdit, ComputerName, Computers, KnownComputer, NoComputers, NotAComputerName,
    ProfilesOfRemoved, ThisComputer,
};
pub use config_path::{ConfigPath, ConfigPathError};
pub use descriptions::{
    AreaDescription, InputDeviceDescription, InputDeviceKind, ModeDescription, OutputDescription,
    PickedWindow, SessionStatus, TrayItemDescription, WindowDescription, WindowPlacement,
    WorkspaceDescription,
};
pub use dialog::DialogTheme;
pub use display_names::{DisplayNames, OutputKey};
pub use interface::{
    ChildVariant, Interface, InterfaceChoice, InterfaceSettings, InterfaceVariant,
    InterfaceVariantEdit, InterfaceVariantName, InterfaceVariants, InterfaceWithVariants,
    OutputInterface,
};
#[doc(inline)]
pub use look::{Look, LookChoice, OutputLook};
pub use look_with_variants::LookWithVariants;
pub use menus::{MenuAction, MenuChoice, MenuEdit, MenuImportPreview, MenuListing, MenuOpening};
pub use message::{
    ConfigChange, ConfigEdit, ConfigFile, ConfigFileStatus, ConfigState, DefinitionExtent,
    ErrorCode, Event, EventKind, FramePreviewRequest, Reply, Request, StyleOptionChoice,
    StyleOptionKind, WallpaperPreview,
};
pub use output_setup::{
    OutputChange, OutputTransform, ProfileDescription, ProfileEdit, ProfileFields, ProfileLayout,
    ProfileOutput, Vrr, WantedMode,
};
pub use pointer::{Distance, DistanceError, PointerButton, PointerFrame, PointerPlace};
pub use rules::RuleEdit;
pub use scope::{CommonChoices, OwnChoices, Scope, Scoped, ScopedChoice};
pub use style_files::{NotAStyleFileName, StyleFileDescription, StyleFileEdit, StyleFileName};
pub use style_variant::{
    ResolvedStyleVariant, StyleVariant, StyleVariantEdit, StyleVariantName, StyleVariantTitles,
    StyleVariants,
};
pub use targets::{Target, WaitUntil, WindowMatch};
pub use variant_family::{
    UsesOfRemoved, VariantFamily, VariantNameError, VariantProblem, check_variant_name,
    unused_variant_name,
};
#[doc(inline)]
pub use wallpaper::{
    Background, GradientDirection, OutputWallpaper, WallpaperChoice, WallpaperFit, Wallpapers,
};
pub use workspace_number::{NotAWorkspaceNumber, WorkspaceNumber};

/// Returns what to call a style option's choice for people.
///
/// It is the name with each `_` a space (`match_taskbar` is "match taskbar").
#[must_use]
pub fn choice_title(choice: &str) -> String {
    choice.replace('_', " ")
}

/// The environment variable that names vaht's IPC socket, set for every
/// program vaht starts.
pub const SOCKET_VARIABLE: &str = "VAHT_SOCKET";

/// The longest message either side accepts, in bytes, its newline included.
///
/// That is far more than a whole configuration takes, so a peer that sends more
/// is broken or hostile, and is disconnected rather than buffered.
pub const MAX_MESSAGE_BYTES: usize = 1024 * 1024;

/// Returns the protocol's JSON Schema (draft 2020-12).
///
/// Every message is a [`Request`], a [`Reply`] or an [`Event`], each defined
/// in `$defs`, which is how other languages can check or generate their own
/// types.
///
/// # Panics
///
/// Never: the schema is plain data that always encodes.
#[must_use]
pub fn schema() -> serde_json::Value {
    let mut generator = schemars::generate::SchemaSettings::draft2020_12().into_generator();
    let messages = [
        generator.subschema_for::<Request>(),
        generator.subschema_for::<Reply>(),
        generator.subschema_for::<Event>(),
    ];
    let definitions = generator.take_definitions(true);
    serde_json::json!({
        "$schema": "https://json-schema.org/draft/2020-12/schema",
        "title": "vaht IPC message",
        "description": "One JSON object per line over vaht's IPC socket: a request a client sends, \
                        or a reply or event vaht sends.",
        "oneOf": messages,
        "$defs": definitions,
    })
}

/// Returns where the vaht serving Wayland display `display` listens:
/// beside the display's own socket in `runtime_directory`.
#[must_use]
pub fn socket_path(runtime_directory: &Path, display: &OsStr) -> PathBuf {
    let mut name = display.to_os_string();
    name.push(".vaht.sock");
    runtime_directory.join(name)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_schema_defines_every_message_and_kind() {
        let schema = schema();
        let definitions = schema["$defs"]
            .as_object()
            .expect("the schema has definitions");
        for name in [
            "Request",
            "Reply",
            "Event",
            "WindowDescription",
            "EventKind",
        ] {
            assert!(definitions.contains_key(name), "{name}: {schema}");
        }
        let request = definitions["Request"].to_string();
        for kind in [
            "version",
            "run",
            "windows",
            "workspaces",
            "outputs",
            "subscribe",
        ] {
            assert!(
                request.contains(&format!("\"{kind}\"")),
                "{kind}: {request}"
            );
        }
    }

    #[test]
    fn the_socket_sits_beside_the_displays() {
        assert_eq!(
            socket_path(Path::new("/run/user/1000"), OsStr::new("wayland-1")),
            Path::new("/run/user/1000/wayland-1.vaht.sock")
        );
    }
}
