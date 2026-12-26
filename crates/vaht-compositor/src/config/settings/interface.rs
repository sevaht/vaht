//! The interface settings of outputs, workspaces, and outputs on workspaces (02
//! §10.3).
//!
//! `settings.toml`'s `interface` table, each scope saying only those that
//! differ from the wider ones.
//!
//! The settings' own keys (`taskbar.edge`) say them for every output on
//! every workspace. An output shows, for each, what the narrowest scope that
//! says it says: the output on the workspace shown, the output, the
//! workspace, then every output. [`ScopedInterfaces`] holds the scopes'
//! own; [`Settings`]' `*_on` methods give what an output uses.

use std::borrow::Cow;
use std::collections::BTreeMap;

use schemars::JsonSchema;
use vaht_ipc::{Scope, WorkspaceNumber};

use super::taskbar::{ClockFormat, TaskbarEdge, TaskbarRows, TaskbarWidget};
use super::{FrameSettings, MenuSettings, Settings, TaskbarSettings};
use crate::window_manager::{TitlebarButtons, WindowAlpha};

/// Returns whether `value` is its type's default: a table that says nothing,
/// left out when written.
fn is_default<T: Default + PartialEq>(value: &T) -> bool {
    *value == T::default()
}

/// The interface settings a scope says itself: each left out is the wider
/// scope's.
#[derive(
    Debug, Clone, Default, PartialEq, Eq, serde::Deserialize, serde::Serialize, JsonSchema,
)]
#[serde(default, deny_unknown_fields)]
pub(crate) struct InterfacePart {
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

/// What a scope says of windows: as `windows` says it.
#[derive(
    Debug, Clone, Default, PartialEq, Eq, serde::Deserialize, serde::Serialize, JsonSchema,
)]
#[serde(default, deny_unknown_fields)]
struct WindowsPart {
    /// What the frame shows.
    #[serde(skip_serializing_if = "is_default")]
    frame: FramePart,
    /// How opaque a focused window is, 0 to 255.
    #[serde(skip_serializing_if = "Option::is_none")]
    focused_alpha: Option<u8>,
    /// How opaque an unfocused window is, 0 to 255.
    #[serde(skip_serializing_if = "Option::is_none")]
    unfocused_alpha: Option<u8>,
    /// The layout picker.
    #[serde(skip_serializing_if = "is_default")]
    snapping: SnappingPart,
}

/// What a scope says of frames: as `windows.frame` says it.
#[derive(
    Debug, Clone, Default, PartialEq, Eq, serde::Deserialize, serde::Serialize, JsonSchema,
)]
#[serde(default, deny_unknown_fields)]
struct FramePart {
    /// The titlebar's buttons.
    #[serde(skip_serializing_if = "Option::is_none")]
    titlebar_buttons: Option<TitlebarButtons>,
    /// Whether frames have a handle.
    #[serde(skip_serializing_if = "Option::is_none")]
    handle: Option<bool>,
    /// Whether the titlebar shows the window's icon.
    #[serde(skip_serializing_if = "Option::is_none")]
    icon: Option<bool>,
}

/// What a scope says of snapping: as `windows.snapping` says it.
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
    #[serde(skip_serializing_if = "Option::is_none")]
    layout_picker: Option<bool>,
}

/// What a scope says of the taskbar: as `taskbar` says it.
#[derive(
    Debug, Clone, Default, PartialEq, Eq, serde::Deserialize, serde::Serialize, JsonSchema,
)]
#[serde(default, deny_unknown_fields)]
struct TaskbarPart {
    /// The edge it is on.
    #[serde(skip_serializing_if = "Option::is_none")]
    edge: Option<TaskbarEdge>,
    /// How many rows it is.
    #[serde(skip_serializing_if = "Option::is_none")]
    rows: Option<TaskbarRows>,
    /// Whether it hides until the pointer touches its edge.
    #[serde(skip_serializing_if = "Option::is_none")]
    auto_hide: Option<bool>,
    /// What it shows.
    #[serde(skip_serializing_if = "Option::is_none")]
    widgets: Option<Vec<TaskbarWidget>>,
    /// Its clock.
    #[serde(skip_serializing_if = "is_default")]
    clock: ClockPart,
}

/// What a scope says of the clock: as `taskbar.clock` says it.
#[derive(
    Debug, Clone, Default, PartialEq, Eq, serde::Deserialize, serde::Serialize, JsonSchema,
)]
#[serde(default, deny_unknown_fields)]
struct ClockPart {
    /// How it writes the time.
    #[serde(skip_serializing_if = "Option::is_none")]
    format: Option<ClockFormat>,
}

/// What a scope says of menus: as `menus` says it.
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
    /// Whether menus show icons.
    #[serde(skip_serializing_if = "Option::is_none")]
    icons: Option<bool>,
    /// Whether lists of windows show each window's icon.
    #[serde(skip_serializing_if = "Option::is_none")]
    window_icons: Option<bool>,
    /// Whether items that run a program show the program's icon.
    #[serde(skip_serializing_if = "Option::is_none")]
    infer_icons: Option<bool>,
}

/// What a scope says of blur: as `blur` says it.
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
    /// Whether programs that ask have what is behind them blurred.
    #[serde(skip_serializing_if = "Option::is_none")]
    enabled: Option<bool>,
}

/// Puts `said`, if a scope says it, in `setting`.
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

/// An output's own interface settings: as every workspace has them, and on
/// some workspaces.
///
/// It repeats [`InterfacePart`]'s tables rather than flattening one in, as
/// serde cannot both flatten and refuse unknown keys.
#[derive(
    Debug, Clone, Default, PartialEq, Eq, serde::Deserialize, serde::Serialize, JsonSchema,
)]
#[serde(default, deny_unknown_fields)]
struct OutputInterface {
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
    /// The output's own on each workspace, by number.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    workspaces: BTreeMap<WorkspaceNumber, InterfacePart>,
}

impl OutputInterface {
    /// Returns what it says for every workspace.
    fn usual(&self) -> InterfacePart {
        InterfacePart {
            windows: self.windows.clone(),
            taskbar: self.taskbar.clone(),
            menus: self.menus,
            blur: self.blur,
        }
    }
}

/// The `interface` table: the interface settings of outputs, workspaces,
/// and outputs on workspaces, each only those that differ.
#[derive(
    Debug, Clone, Default, PartialEq, Eq, serde::Deserialize, serde::Serialize, JsonSchema,
)]
#[serde(default, deny_unknown_fields)]
pub(crate) struct ScopedInterfaces {
    /// Each output's own, by connector.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    outputs: BTreeMap<String, OutputInterface>,
    /// Each workspace's own, on every output, by number.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    workspaces: BTreeMap<WorkspaceNumber, InterfacePart>,
}

/// Which interface settings an output uses on a workspace.
///
/// 0 for every output's on every workspace, else 1 and up for each scope of
/// [`ScopedInterfaces`], in the order it lists them.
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

impl ScopedInterfaces {
    /// Returns every widget some scope's taskbar lists.
    pub(crate) fn taskbar_widgets(&self) -> impl Iterator<Item = &TaskbarWidget> {
        let outputs = self.outputs.values().flat_map(|output| {
            std::iter::once(&output.taskbar)
                .chain(output.workspaces.values().map(|part| &part.taskbar))
        });
        self.workspaces
            .values()
            .map(|part| &part.taskbar)
            .chain(outputs)
            .filter_map(|taskbar| taskbar.widgets.as_ref())
            .flatten()
    }

    /// Returns whether it says nothing: every output uses the settings'.
    fn is_empty(&self) -> bool {
        self.outputs.is_empty() && self.workspaces.is_empty()
    }

    /// Returns what the scopes the output `connector` on `workspace` takes
    /// from say, widest first.
    ///
    /// They are the workspace's, the output's, then the output's on the
    /// workspace.
    fn parts_on(
        &self,
        connector: Option<&str>,
        workspace: Option<WorkspaceNumber>,
    ) -> Vec<Cow<'_, InterfacePart>> {
        let mut parts = Vec::new();
        if let Some(part) = workspace.and_then(|number| self.workspaces.get(&number)) {
            parts.push(Cow::Borrowed(part));
        }
        if let Some(output) = connector.and_then(|connector| self.outputs.get(connector)) {
            parts.push(Cow::Owned(output.usual()));
            if let Some(part) = workspace.and_then(|number| output.workspaces.get(&number)) {
                parts.push(Cow::Borrowed(part));
            }
        }
        parts
    }

    /// Returns the scope whose choices the output `connector` on `workspace`
    /// uses, narrowed to what any scope names.
    ///
    /// An output or workspace with none of its own is every output or every
    /// workspace.
    fn scope_of(&self, connector: &str, workspace: Option<WorkspaceNumber>) -> Scope {
        let named = workspace.filter(|number| {
            self.workspaces.contains_key(number)
                || self
                    .outputs
                    .values()
                    .any(|output| output.workspaces.contains_key(number))
        });
        Scope {
            output: self
                .outputs
                .contains_key(connector)
                .then(|| connector.to_owned()),
            workspace: named,
        }
    }

    /// Returns every scope [`Self::scope_of`] can give but every output on
    /// every workspace, in a fixed order.
    fn scopes(&self) -> Vec<Scope> {
        let mut numbers: Vec<WorkspaceNumber> = self.workspaces.keys().copied().collect();
        for output in self.outputs.values() {
            numbers.extend(output.workspaces.keys().copied());
        }
        numbers.sort_unstable();
        numbers.dedup();
        let workspaces = std::iter::once(None).chain(numbers.into_iter().map(Some));
        let outputs = std::iter::once(None).chain(self.outputs.keys().cloned().map(Some));
        let workspaces: Vec<Option<WorkspaceNumber>> = workspaces.collect();
        outputs
            .flat_map(|output| {
                workspaces.iter().map(move |workspace| Scope {
                    output: output.clone(),
                    workspace: *workspace,
                })
            })
            .filter(|scope| !scope.is_everywhere())
            .collect()
    }

    /// Returns whether any scope says blur is on.
    fn turns_blur_on(&self) -> bool {
        let parts = self.workspaces.values().chain(
            self.outputs
                .values()
                .flat_map(|output| output.workspaces.values()),
        );
        parts
            .map(|part| part.blur.enabled)
            .chain(self.outputs.values().map(|output| output.blur.enabled))
            .any(|enabled| enabled == Some(true))
    }
}

impl Settings {
    /// Returns how windows look on the output `connector` on `workspace`.
    ///
    /// That is what their frames show, how opaque they are, and whether they
    /// are blurred. No connector means an output without settings of its own.
    fn frame_of(&self, connector: Option<&str>, workspace: Option<WorkspaceNumber>) -> FrameShown {
        let mut choice = FrameShown {
            frame: self.windows.frame.clone(),
            alpha: self.windows.alpha(),
            layout_picker: self.windows.snapping.layout_picker,
            blurs: self.blur.enabled,
        };
        for part in self.interface.parts_on(connector, workspace) {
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

    /// Returns what the taskbar on the output `connector` is like on
    /// `workspace`.
    pub(crate) fn taskbar_on(
        &self,
        connector: &str,
        workspace: Option<WorkspaceNumber>,
    ) -> Cow<'_, TaskbarSettings> {
        let parts = self.interface.parts_on(Some(connector), workspace);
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
        for part in self.interface.parts_on(Some(connector), workspace) {
            part.lay_over_menus(&mut menus);
        }
        menus
    }

    /// Returns the workspaces any scope has interface settings for, each
    /// once.
    pub(crate) fn interface_workspaces(&self) -> Vec<WorkspaceNumber> {
        let mut numbers: Vec<WorkspaceNumber> = self
            .interface
            .scopes()
            .into_iter()
            .filter_map(|scope| scope.workspace)
            .collect();
        numbers.sort_unstable();
        numbers.dedup();
        numbers
    }

    /// Returns whether any output blurs on any workspace.
    pub(crate) fn blurs_anywhere(&self) -> bool {
        self.blur.enabled || self.interface.turns_blur_on()
    }

    /// Returns which interface settings the output `connector` uses on
    /// `workspace`.
    pub(crate) fn interface_id(
        &self,
        connector: &str,
        workspace: Option<WorkspaceNumber>,
    ) -> InterfaceId {
        if self.interface.is_empty() {
            return InterfaceId::default();
        }
        let scope = self.interface.scope_of(connector, workspace);
        let index = self
            .interface
            .scopes()
            .iter()
            .position(|known| *known == scope)
            .map_or(0, |index| index + 1);
        InterfaceId(index)
    }

    /// Returns what frames show by each [`InterfaceId`].
    pub(crate) fn frames_shown(&self) -> FramesShown {
        let scoped = self
            .interface
            .scopes()
            .iter()
            .map(|scope| self.frame_of(scope.output.as_deref(), scope.workspace))
            .collect();
        FramesShown {
            every: self.frame_of(None, None),
            scoped,
        }
    }
}

/// What frames show by each [`InterfaceId`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct FramesShown {
    /// Every output's on every workspace.
    every: FrameShown,
    /// Those of [`ScopedInterfaces::scopes`], in its order.
    scoped: Vec<FrameShown>,
}

impl FramesShown {
    /// Returns what frames show by `id`; by one these do not know (from
    /// other settings), every output's.
    pub(crate) fn get(&self, id: InterfaceId) -> &FrameShown {
        id.0.checked_sub(1)
            .and_then(|index| self.scoped.get(index))
            .unwrap_or(&self.every)
    }
}

#[cfg(test)]
mod tests {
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
    /// The taskbar at the bottom, on top on DP-2, hiding on workspace 2, and on
    /// DP-2 on workspace 2 back at the bottom.
    const SCOPED: &str = r#"
        [taskbar]
        edge = "bottom"
        [windows.frame]
        handle = true
        [interface.outputs.DP-2.taskbar]
        edge = "top"
        [interface.outputs.DP-2.windows.frame]
        handle = false
        [interface.workspaces.2.taskbar]
        auto_hide = true
        [interface.workspaces.2.menus]
        icons = false
        [interface.outputs.DP-2.workspaces.2.taskbar]
        edge = "bottom"
    "#;

    #[test]
    fn each_output_takes_each_setting_from_the_narrowest_scope_that_says_it() {
        let settings = settings(SCOPED);
        let taskbar = |connector, number| {
            let on = settings.taskbar_on(connector, workspace(number));
            (on.edge, on.auto_hide)
        };
        assert_eq!(taskbar("HDMI-1", 1), (TaskbarEdge::Bottom, false));
        assert_eq!(taskbar("DP-2", 1), (TaskbarEdge::Top, false));
        assert_eq!(taskbar("HDMI-1", 2), (TaskbarEdge::Bottom, true));
        assert_eq!(
            taskbar("DP-2", 2),
            (TaskbarEdge::Bottom, true),
            "the output's own on the workspace over the output's"
        );
        assert!(!settings.frame_of(Some("DP-2"), workspace(3)).frame.handle);
        assert!(settings.frame_of(Some("HDMI-1"), workspace(3)).frame.handle);
        assert!(!settings.menus_on("HDMI-1", workspace(2)).icons);
        assert!(settings.menus_on("HDMI-1", workspace(1)).icons);
    }

    #[test]
    fn an_output_on_a_workspace_names_the_frames_it_shows() {
        let settings = settings(SCOPED);
        let frames = settings.frames_shown();
        let handle = |connector, number| {
            frames
                .get(settings.interface_id(connector, workspace(number)))
                .frame
                .handle
        };
        assert!(handle("HDMI-1", 1));
        assert!(!handle("DP-2", 1));
        assert!(!handle("DP-2", 2));
        assert_eq!(
            settings.interface_id("HDMI-1", workspace(5)),
            InterfaceId::default(),
            "nothing of its own: every output's"
        );
        assert_eq!(
            settings.interface_workspaces(),
            workspace(2).into_iter().collect::<Vec<_>>()
        );
    }

    #[test]
    fn a_scope_may_say_only_interface_settings() {
        let error = toml::from_str::<Settings>("[interface.outputs.DP-2.taskbar]\nheight = 3\n")
            .expect_err("not an interface setting");
        assert!(error.to_string().contains("height"), "{error}");
        let error =
            toml::from_str::<Settings>("[interface.workspaces.two.blur]\nenabled = false\n")
                .expect_err("not a workspace");
        assert!(error.to_string().contains("two"), "{error}");
    }
}
