//! The interface settings, as the interface variants say them (02 §10.3).
//!
//! `settings.toml`'s `interface_variants` table holds the variants, each saying
//! only what differs from its parent, and its `interface` table which shows
//! where. [`Settings`]' `*_on` methods give what an output uses.
//!
//! Each setting is in the type of the settings it is among
//! ([`TaskbarSettings`] and the others), which holds what vaht has built in for
//! it, and is not read or written there: a variant's is laid over it.

use std::borrow::Cow;

use schemars::JsonSchema;
use vaht_ipc::{
    ChildVariant, InterfaceSettings, InterfaceVariantName, InterfaceWithVariants, Scoped as _,
    VariantFamily as _, WorkspaceNumber,
};

use super::taskbar::{ClockFormat, TaskbarEdge, TaskbarRows, TaskbarWidget};
use super::{FrameSettings, MenuSettings, Settings, TaskbarSettings};
use crate::window_manager::{TitlebarButtons, WindowAlpha};

/// Returns whether `value` is its type's default: a table that says nothing,
/// left out when written.
fn is_default<T: Default + PartialEq>(value: &T) -> bool {
    *value == T::default()
}

/// What an interface variant says itself: each setting left out is its
/// parent's, in the end the built-in one's.
#[derive(
    Debug, Clone, Default, PartialEq, Eq, serde::Deserialize, serde::Serialize, JsonSchema,
)]
#[serde(default, deny_unknown_fields)]
pub(crate) struct InterfacePart {
    /// The variant it has all it leaves out from; the built-in one when absent.
    #[serde(skip_serializing_if = "Option::is_none")]
    parent: Option<InterfaceVariantName>,
    /// Windows' frames and opacity, and the layout picker.
    #[serde(skip_serializing_if = "is_default")]
    windows: WindowsPart,
    /// The taskbar.
    #[serde(skip_serializing_if = "is_default")]
    taskbar: TaskbarPart,
    /// The icons of menus.
    #[serde(skip_serializing_if = "is_default")]
    menus: MenusPart,
    /// Blur.
    #[serde(skip_serializing_if = "is_default")]
    blur: BlurPart,
}

/// What a variant says of windows: as `windows` says it.
#[derive(
    Debug, Clone, Default, PartialEq, Eq, serde::Deserialize, serde::Serialize, JsonSchema,
)]
#[serde(default, deny_unknown_fields)]
struct WindowsPart {
    /// What the frame shows.
    #[serde(skip_serializing_if = "is_default")]
    frame: FramePart,
    /// How opaque a focused window is, 0 to 255.
    #[schemars(extend("default" = Settings::default().windows.focused_alpha))]
    #[serde(skip_serializing_if = "Option::is_none")]
    focused_alpha: Option<u8>,
    /// How opaque an unfocused window is, 0 to 255.
    #[schemars(extend("default" = Settings::default().windows.unfocused_alpha))]
    #[serde(skip_serializing_if = "Option::is_none")]
    unfocused_alpha: Option<u8>,
    /// The layout picker.
    #[serde(skip_serializing_if = "is_default")]
    snapping: SnappingPart,
}

/// What a variant says of frames: as `windows.frame` says it.
#[derive(
    Debug, Clone, Default, PartialEq, Eq, serde::Deserialize, serde::Serialize, JsonSchema,
)]
#[serde(default, deny_unknown_fields)]
struct FramePart {
    /// The buttons on each side of the title.
    #[schemars(extend("default" = Settings::default().windows.frame.titlebar_buttons))]
    #[serde(skip_serializing_if = "Option::is_none")]
    titlebar_buttons: Option<TitlebarButtons>,
    /// Whether frames have a handle along the bottom, with grips, as tall
    /// as the style's `window.handle` height.
    #[schemars(extend("default" = Settings::default().windows.frame.handle))]
    #[serde(skip_serializing_if = "Option::is_none")]
    handle: Option<bool>,
    /// Whether the titlebar shows the window's icon left of its title.
    #[schemars(extend("default" = Settings::default().windows.frame.icon))]
    #[serde(skip_serializing_if = "Option::is_none")]
    icon: Option<bool>,
}

/// What a variant says of snapping: as `windows.snapping` says it.
#[derive(
    Debug,
    Clone,
    Copy,
    Default,
    PartialEq,
    Eq,
    serde::Deserialize,
    serde::Serialize,
    schemars::JsonSchema,
)]
#[serde(default, deny_unknown_fields)]
struct SnappingPart {
    /// Whether dragging to the middle of the top edge shows the layout picker.
    #[schemars(extend("default" = Settings::default().windows.snapping.layout_picker))]
    #[serde(skip_serializing_if = "Option::is_none")]
    layout_picker: Option<bool>,
}

/// What a variant says of the taskbar: as `taskbar` says it.
#[derive(
    Debug, Clone, Default, PartialEq, Eq, serde::Deserialize, serde::Serialize, JsonSchema,
)]
#[serde(default, deny_unknown_fields)]
struct TaskbarPart {
    /// The output edge it runs along.
    #[schemars(extend("default" = Settings::default().taskbar.edge))]
    #[serde(skip_serializing_if = "Option::is_none")]
    edge: Option<TaskbarEdge>,
    /// How many rows tall it is: a number, or `"auto"`.
    ///
    /// `"auto"` is one row and another whenever the window list reaches its
    /// `row_limit` (and fewer again when it no longer does), up to `max_rows`.
    #[schemars(extend("default" = Settings::default().taskbar.rows))]
    #[serde(skip_serializing_if = "Option::is_none")]
    rows: Option<TaskbarRows>,
    /// Whether it hides until the pointer touches its edge.
    #[schemars(extend("default" = Settings::default().taskbar.auto_hide))]
    #[serde(skip_serializing_if = "Option::is_none")]
    auto_hide: Option<bool>,
    /// What it shows, left to right.
    #[schemars(extend("default" = Settings::default().taskbar.widgets))]
    #[serde(skip_serializing_if = "Option::is_none")]
    widgets: Option<Vec<TaskbarWidget>>,
    /// Its clock.
    #[serde(skip_serializing_if = "is_default")]
    clock: ClockPart,
}

/// What a variant says of the clock: as `taskbar.clock` says it.
#[derive(
    Debug, Clone, Default, PartialEq, Eq, serde::Deserialize, serde::Serialize, JsonSchema,
)]
#[serde(default, deny_unknown_fields)]
struct ClockPart {
    /// How it writes the time.
    #[schemars(extend("default" = Settings::default().taskbar.clock.format))]
    #[serde(skip_serializing_if = "Option::is_none")]
    format: Option<ClockFormat>,
}

/// What a variant says of menus: as `menus` says it.
#[derive(
    Debug,
    Clone,
    Copy,
    Default,
    PartialEq,
    Eq,
    serde::Deserialize,
    serde::Serialize,
    schemars::JsonSchema,
)]
#[serde(default, deny_unknown_fields)]
struct MenusPart {
    /// Whether menus show icons at all.
    ///
    /// With this off, no item has one, whatever its own or the settings below
    /// say.
    #[schemars(extend("default" = Settings::default().menus.icons))]
    #[serde(skip_serializing_if = "Option::is_none")]
    icons: Option<bool>,
    /// Whether lists of windows show each window's icon.
    #[schemars(extend("default" = Settings::default().menus.window_icons))]
    #[serde(skip_serializing_if = "Option::is_none")]
    window_icons: Option<bool>,
    /// Whether an item that runs a program and names no icon shows the
    /// program's.
    #[schemars(extend("default" = Settings::default().menus.infer_icons))]
    #[serde(skip_serializing_if = "Option::is_none")]
    infer_icons: Option<bool>,
}

/// What a variant says of blur: as `blur` says it.
#[derive(
    Debug,
    Clone,
    Copy,
    Default,
    PartialEq,
    Eq,
    serde::Deserialize,
    serde::Serialize,
    schemars::JsonSchema,
)]
#[serde(default, deny_unknown_fields)]
struct BlurPart {
    /// Whether programs may have what is behind them blurred.
    #[schemars(extend("default" = Settings::default().blur.enabled))]
    #[serde(skip_serializing_if = "Option::is_none")]
    enabled: Option<bool>,
}

/// Puts `said`, if a variant says it, in `setting`.
fn lay<T: Clone>(setting: &mut T, said: Option<&T>) {
    if let Some(said) = said {
        setting.clone_from(said);
    }
}

impl InterfacePart {
    /// Lays what it says over `frame`.
    fn lay_over_frame(&self, frame: &mut FrameSettings) {
        let part = &self.windows.frame;
        lay(&mut frame.titlebar_buttons, part.titlebar_buttons.as_ref());
        lay(&mut frame.handle, part.handle.as_ref());
        lay(&mut frame.icon, part.icon.as_ref());
    }

    /// Lays what it says over `alpha`.
    fn lay_over_alpha(&self, alpha: &mut WindowAlpha) {
        lay(&mut alpha.focused, self.windows.focused_alpha.as_ref());
        lay(&mut alpha.unfocused, self.windows.unfocused_alpha.as_ref());
    }

    /// Lays what it says over `taskbar`.
    fn lay_over_taskbar(&self, taskbar: &mut TaskbarSettings) {
        let part = &self.taskbar;
        lay(&mut taskbar.edge, part.edge.as_ref());
        lay(&mut taskbar.rows, part.rows.as_ref());
        lay(&mut taskbar.auto_hide, part.auto_hide.as_ref());
        lay(&mut taskbar.widgets, part.widgets.as_ref());
        lay(&mut taskbar.clock.format, part.clock.format.as_ref());
    }

    /// Returns whether it says anything of the taskbar.
    fn has_taskbar(&self) -> bool {
        !is_default(&self.taskbar)
    }

    /// Lays what it says over `menus`.
    fn lay_over_menus(&self, menus: &mut MenuSettings) {
        lay(&mut menus.icons, self.menus.icons.as_ref());
        lay(&mut menus.window_icons, self.menus.window_icons.as_ref());
        lay(&mut menus.infer_icons, self.menus.infer_icons.as_ref());
    }
}

/// Returns every interface setting as the built-in variant has it.
pub(in crate::config) fn built_in_interface() -> InterfaceSettings {
    let Settings {
        windows,
        taskbar,
        menus,
        blur,
        ..
    } = Settings::default();
    let part = InterfacePart {
        parent: None,
        windows: WindowsPart {
            frame: FramePart {
                titlebar_buttons: Some(windows.frame.titlebar_buttons),
                handle: Some(windows.frame.handle),
                icon: Some(windows.frame.icon),
            },
            focused_alpha: Some(windows.focused_alpha),
            unfocused_alpha: Some(windows.unfocused_alpha),
            snapping: SnappingPart {
                layout_picker: Some(windows.snapping.layout_picker),
            },
        },
        taskbar: TaskbarPart {
            edge: Some(taskbar.edge),
            rows: Some(taskbar.rows),
            auto_hide: Some(taskbar.auto_hide),
            widgets: Some(taskbar.widgets),
            clock: ClockPart {
                format: Some(taskbar.clock.format),
            },
        },
        menus: MenusPart {
            icons: Some(menus.icons),
            window_icons: Some(menus.window_icons),
            infer_icons: Some(menus.infer_icons),
        },
        blur: BlurPart {
            enabled: Some(blur.enabled),
        },
    };
    let said = serde_json::to_value(part).expect("the settings are plain data");
    InterfaceSettings::of(&said)
}

impl ChildVariant for InterfacePart {
    fn parent(&self) -> Option<&InterfaceVariantName> {
        self.parent.as_ref()
    }
}

/// The interface variant an output uses on a workspace.
///
/// 0 for the built-in one, else 1 and up for each of the settings', by name.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub(crate) struct InterfaceId(usize);

/// What a window's frame shows, how opaque the window is, and whether what is
/// behind it is blurred.
///
/// It is for an output.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct FrameShown {
    /// What the frame shows.
    pub(crate) frame: FrameSettings,
    /// How opaque the window is.
    pub(crate) alpha: WindowAlpha,
    /// Whether dragging to the middle of the top edge shows the layout picker.
    pub(crate) layout_picker: bool,
    /// Whether what is behind the window is blurred where its program
    /// asks.
    pub(crate) blurs: bool,
}

impl Settings {
    /// Returns which interface variant shows where, and the variants there are,
    /// as they are sent.
    pub(crate) fn interface_with_variants(&self) -> InterfaceWithVariants {
        InterfaceWithVariants {
            interface: self.interface.clone(),
            variants: serde_json::to_value(&self.interface_variants)
                .and_then(serde_json::from_value)
                .expect("the variants are plain data of the same shape"),
            displays: self.displays.clone(),
        }
    }

    /// Returns the variant the output `connector` shows on `workspace`.
    fn interface_variant_on(
        &self,
        connector: &str,
        workspace: Option<WorkspaceNumber>,
    ) -> InterfaceVariantName {
        let shown = self
            .interface
            .shown_on(connector, workspace, &self.displays);
        shown.choice.variant.unwrap_or_default()
    }

    /// Returns what the variant `name` and each parent of it says, the variant
    /// itself last.
    fn interface_parts(&self, name: &InterfaceVariantName) -> Vec<&InterfacePart> {
        let lineage = self.interface_variants.lineage(name);
        lineage
            .iter()
            .rev()
            .filter_map(|name| self.interface_variants.get(name))
            .collect()
    }

    /// Returns how windows look with the variant `name`.
    ///
    /// That is what their frames show, how opaque they are, and whether they
    /// are blurred.
    fn frame_of(&self, name: &InterfaceVariantName) -> FrameShown {
        let mut choice = FrameShown {
            frame: self.windows.frame.clone(),
            alpha: self.windows.alpha(),
            layout_picker: self.windows.snapping.layout_picker,
            blurs: self.blur.enabled,
        };
        for part in self.interface_parts(name) {
            part.lay_over_frame(&mut choice.frame);
            part.lay_over_alpha(&mut choice.alpha);
            lay(
                &mut choice.layout_picker,
                part.windows.snapping.layout_picker.as_ref(),
            );
            lay(&mut choice.blurs, part.blur.enabled.as_ref());
        }
        choice
    }

    /// Returns how windows look on every output without an interface variant of
    /// its own.
    pub(crate) fn common_frame(&self) -> FrameShown {
        self.frame_of(&self.interface.variant.clone().unwrap_or_default())
    }

    /// Returns how windows look on the output `connector` on `workspace`.
    pub(crate) fn frame_on(
        &self,
        connector: &str,
        workspace: Option<WorkspaceNumber>,
    ) -> FrameShown {
        self.frame_of(&self.interface_variant_on(connector, workspace))
    }

    /// Returns what the taskbar on the output `connector` is like on
    /// `workspace`.
    pub(crate) fn taskbar_on(
        &self,
        connector: &str,
        workspace: Option<WorkspaceNumber>,
    ) -> Cow<'_, TaskbarSettings> {
        let variant = self.interface_variant_on(connector, workspace);
        let parts = self.interface_parts(&variant);
        if !parts.iter().any(|part| part.has_taskbar()) {
            return Cow::Borrowed(&self.taskbar);
        }
        let mut taskbar = self.taskbar.clone();
        for part in parts {
            part.lay_over_taskbar(&mut taskbar);
        }
        Cow::Owned(taskbar)
    }

    /// Returns how menus on the output `connector` on `workspace` show
    /// icons.
    pub(crate) fn menus_on(
        &self,
        connector: &str,
        workspace: Option<WorkspaceNumber>,
    ) -> MenuSettings {
        let mut menus = self.menus;
        for part in self.interface_parts(&self.interface_variant_on(connector, workspace)) {
            part.lay_over_menus(&mut menus);
        }
        menus
    }

    /// Returns every widget some variant's taskbar lists, the built-in one's
    /// first.
    pub(crate) fn listed_taskbar_widgets(&self) -> impl Iterator<Item = &TaskbarWidget> {
        let of_variants = self
            .interface_variants
            .iter()
            .filter_map(|(_, part)| part.taskbar.widgets.as_ref());
        std::iter::once(&self.taskbar.widgets)
            .chain(of_variants)
            .flatten()
    }

    /// Returns whether any output blurs on any workspace.
    pub(crate) fn blurs_anywhere(&self) -> bool {
        self.interface.choices().into_iter().any(|made| {
            let variant = made.choice.variant.unwrap_or_default();
            self.frame_of(&variant).blurs
        })
    }

    /// Returns which interface variant the output `connector` uses on
    /// `workspace`.
    pub(crate) fn interface_id(
        &self,
        connector: &str,
        workspace: Option<WorkspaceNumber>,
    ) -> InterfaceId {
        let shown = self.interface_variant_on(connector, workspace);
        let index = self
            .interface_variants
            .iter()
            .position(|(name, _)| *name == shown);
        InterfaceId(index.map_or(0, |index| index + 1))
    }

    /// Returns what frames show by each [`InterfaceId`].
    pub(crate) fn frames_shown(&self) -> FramesShown {
        FramesShown {
            built_in: self.frame_of(&InterfaceVariantName::default()),
            variants: self
                .interface_variants
                .iter()
                .map(|(name, _)| self.frame_of(name))
                .collect(),
        }
    }
}

/// What frames show by each [`InterfaceId`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct FramesShown {
    /// The built-in variant's.
    built_in: FrameShown,
    /// Each other variant's, by name.
    variants: Vec<FrameShown>,
}

impl FramesShown {
    /// Returns what frames show by `id`; by one these do not know (from
    /// other settings), the built-in variant's.
    pub(crate) fn get(&self, id: InterfaceId) -> &FrameShown {
        id.0.checked_sub(1)
            .and_then(|index| self.variants.get(index))
            .unwrap_or(&self.built_in)
    }
}

#[cfg(test)]
mod tests {
    use rstest::rstest;
    use vaht_ipc::Scope;

    use super::*;

    /// Returns the settings `text` says.
    fn settings(text: &str) -> Settings {
        toml::from_str(text).expect("the test's TOML is well-formed")
    }

    /// Returns workspace `number`.
    fn workspace(number: usize) -> Option<WorkspaceNumber> {
        number.to_string().parse().ok()
    }

    /// The settings of the tests.
    ///
    /// Every output has a handle; DP-2 that and its taskbar on top, but on
    /// workspace 2 the built-in variant; workspace 2 a taskbar that hides.
    const VARIANTS: &str = r#"
        [interface_variants.grips]
        windows = { frame = { handle = true } }
        [interface_variants.top]
        parent = "grips"
        taskbar = { edge = "top" }
        [interface_variants.quiet]
        taskbar = { auto_hide = true }
        menus = { icons = false }
        blur = { enabled = false }
        [interface]
        variant = "grips"
        [interface.workspaces.2]
        variant = "quiet"
        [interface.outputs.DP-2]
        variant = "top"
        [interface.outputs.DP-2.workspaces.2]
        variant = "built-in"
    "#;

    #[test]
    fn each_output_uses_the_variant_of_the_narrowest_scope_with_one() {
        let settings = settings(VARIANTS);
        let taskbar = |connector, number| {
            let on = settings.taskbar_on(connector, workspace(number));
            (on.edge, on.auto_hide)
        };
        assert_eq!(taskbar("HDMI-1", 1), (TaskbarEdge::Bottom, false));
        assert_eq!(taskbar("DP-2", 1), (TaskbarEdge::Top, false));
        assert_eq!(taskbar("HDMI-1", 2), (TaskbarEdge::Bottom, true));
        assert_eq!(taskbar("DP-2", 2), (TaskbarEdge::Bottom, false));
        let handle =
            |connector, number| settings.frame_on(connector, workspace(number)).frame.handle;
        assert!(handle("HDMI-1", 1));
        assert!(handle("DP-2", 1), "its parent's");
        assert!(!handle("HDMI-1", 2));
        assert!(!settings.menus_on("HDMI-1", workspace(2)).icons);
        assert!(settings.menus_on("HDMI-1", workspace(1)).icons);
        assert!(settings.blurs_anywhere(), "all but one variant do");
    }

    #[test]
    fn an_output_on_a_workspace_names_the_frames_it_shows() {
        let settings = settings(VARIANTS);
        let frames = settings.frames_shown();
        for (connector, number) in [("HDMI-1", 1), ("DP-2", 1), ("DP-2", 2), ("HDMI-1", 2)] {
            let number = workspace(number);
            assert_eq!(
                *frames.get(settings.interface_id(connector, number)),
                settings.frame_on(connector, number)
            );
        }
        assert_eq!(
            settings.interface_id("DP-2", workspace(2)),
            InterfaceId::default()
        );
    }

    #[test]
    fn the_variants_are_sent_as_they_are_written() {
        let sent = settings(VARIANTS).interface_with_variants();
        let top = InterfaceVariantName::named("top");
        assert_eq!(
            sent.variants.resolved(&top).to_value(),
            serde_json::json!({
                "windows": { "frame": { "handle": true } },
                "taskbar": { "edge": "top" },
            })
        );
        assert_eq!(sent.variant_of(&Scope::output("DP-2")), top);
    }

    #[rstest]
    #[case::not_an_interface_setting("[interface_variants.a.taskbar]\nheight = 3\n", "height")]
    #[case::a_value_it_cannot_hold(
        "[interface_variants.a.taskbar]\nedge = \"left\"\n",
        "unknown variant"
    )]
    #[case::not_a_workspace("[interface.workspaces.two]\nvariant = \"a\"\n", "two")]
    #[case::outside_a_variant("[taskbar]\nedge = \"top\"\n", "edge")]
    fn what_no_variant_can_say_is_refused(#[case] text: &str, #[case] expected: &str) {
        let error = toml::from_str::<Settings>(text).expect_err("refused");
        assert!(error.to_string().contains(expected), "{error}");
    }

    #[test]
    fn the_settings_file_documents_every_interface_setting_as_it_is_built_in() {
        const EXAMPLE: &str = "# [interface_variants.compact.";
        let file = include_str!("../defaults/settings.toml");
        let example: Vec<&str> = file
            .lines()
            .skip_while(|line| !line.starts_with(EXAMPLE))
            .take_while(|line| line.starts_with('#'))
            .map(|line| line.strip_prefix("# ").unwrap_or_default())
            .collect();
        let said: serde_json::Value =
            toml::from_str(&example.join("\n")).expect("the example is TOML");
        let compact = said
            .pointer("/interface_variants/compact")
            .expect("the example is of a variant called compact");
        let built_in = built_in_interface();
        assert_eq!(InterfaceSettings::of(compact), built_in);
        assert_eq!(built_in.said().count(), vaht_ipc::interface::KEYS.len());
    }

    #[test]
    fn a_display_has_its_variant_on_whatever_connector_it_is() {
        let mut settings = settings(
            "[interface_variants.grip.windows.frame]\nhandle = true\n\
             [interface.outputs.\"Dell Inc. E2416H\"]\nvariant = \"grip\"\n",
        );
        let handle = |settings: &Settings| settings.frame_on("DP-3", None).frame.handle;
        assert!(!handle(&settings), "not connected");
        settings
            .displays
            .insert("DP-3", "Dell Inc. E2416H".to_owned());
        assert!(handle(&settings));
    }
}
