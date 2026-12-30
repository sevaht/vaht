//! The window manager: windows, workspaces and focus, and every action on
//! them.
//!
//! It has no Wayland in it (DESIGN.md, "Where behavior lives").
//!
//! [`WindowManager`] decides everything about windows. The compositor feeds
//! it what clients commit ([`CommittedState`]) and what they ask
//! ([`ClientRequest`]), runs its actions ([`WindowManagerAction`]), and
//! carries out what it decides:
//! - each window's [`RequestedState`] and [`Ending`], taken together as
//!   [`ClientUpdates`];
//! - keyboard focus, which it reads from [`WindowManager::focused`];
//! - a new frame, when [`WindowManager::take_redraw`] says one is needed.
//!
//! It holds no protocol object and never calls Smithay's seat, so every
//! rule here is tested on its own, by unit and property tests below.

mod arrange;
mod client_requests;
mod desktop;
mod direction;
mod family;
mod focus;
mod output_areas;
mod output_changes;
mod placement_strategy;
mod snap_zones;
mod state_change;
mod window;
mod windows;
mod workspaces;

use smithay::utils::{Logical, Point, Rectangle};
use vaht_ui::{IconStore, Typesetter, WidgetIcon};

pub(crate) use self::arrange::ArrangeStyle;
pub(crate) use self::client_requests::ClientRequest;
pub(crate) use self::desktop::DesktopView;
use self::desktop::ShownDesktops;
use self::focus::Focus;
pub(crate) use self::focus::{CycleDirection, FocusPlace};
pub(crate) use self::output_areas::{OutputAreas, OutputTarget, WorkspaceAreas};
pub(crate) use self::placement_strategy::{ColumnDirection, PlacementStrategy, Room, RowDirection};
use self::snap_zones::{LayoutPicker, SnapTarget};
pub(crate) use self::state_change::StateChange;
pub(crate) use self::window::AlphaChange;
pub(crate) use self::window::Exemption;
pub use self::window::WindowId;
pub(crate) use self::window::{
    Area, Axes, ClientIcon, CommittedState, Direction, EdgeSnap, Edges, Ending, Frame,
    FrameGeometry, FrameHandle, FrameLook, FramePart, FrameShape, GripSide, HorizontalEdge,
    MaximizedBorders, OuterLines, OutputArea, Placement, PlacementKind, ProgramTraits,
    RequestedState, ResizeEdges, ResizeStyle, Responsiveness, SizeLimits, SnapStep, TileCell,
    TitlebarArrangement, TitlebarButton, TitlebarButtons, VerticalEdge, Visibility, Window,
    WindowAlpha, WindowDrag, WindowRole,
};
pub(crate) use self::windows::StackLayer;
use self::windows::Windows;
use self::workspaces::Workspaces;
pub(crate) use self::workspaces::{Workspace, WorkspaceTarget};
use crate::config::{
    Action, Config, FrameShown, FramesShown, Looks, Settings, SnapSettings, WindowManagerAction,
};
use crate::launcher::{COMMAND_DIALOG_APP_ID, RUN_DIALOG_APP_ID, TITLE_DIALOG_APP_ID};
use crate::not_done::NotDone;
use crate::resources::ResourceLedger;

mod dragging;

mod titlebar;

mod placing;

mod focusing;

mod workspace_moves;

/// Where the window being moved would snap.
#[derive(Debug, Clone, PartialEq, Eq)]
struct DragSnap {
    /// The window being dragged.
    window: WindowId,
    /// Where it would go, if anywhere.
    target: Option<SnapTarget>,
    /// The usable area of the output the pointer is on, which the target
    /// is a part of.
    usable: Area,
    /// The layout picker, if it shows, and the layout and cell under the
    /// pointer.
    picker: Option<(LayoutPicker, Option<(usize, usize)>)>,
}

/// The layout picker as it shows.
#[derive(Debug, Clone, Copy)]
pub(crate) struct ShownPicker<'manager> {
    /// Where it and its thumbnails are.
    pub(crate) picker: &'manager LayoutPicker,
    /// The layouts, one per thumbnail.
    pub(crate) layouts: &'manager [Vec<TileCell>],
    /// The layout and cell under the pointer.
    pub(crate) hovered: Option<(usize, usize)>,
}

/// What the compositor must tell clients: each changed [`RequestedState`],
/// and the windows asked to end.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct ClientUpdates {
    /// The windows whose requested state changed, and that state.
    pub(crate) states: Vec<(WindowId, RequestedState)>,
    /// The windows asked to end, and how.
    pub(crate) endings: Vec<(WindowId, Ending)>,
}

/// The windows, the workspaces and focus, and every rule about them.
#[derive(Debug)]
pub(crate) struct WindowManager {
    /// Every window, and their stacking order.
    windows: Windows,
    /// The workspaces, and which one is shown.
    workspaces: Workspaces,
    /// Which window has keyboard focus, and which had it before.
    focus: Focus,
    /// How many times a window has asked for attention, to order the asks.
    attention_asks: u64,
    /// The workspaces whose desktop is shown.
    desktops: ShownDesktops,
    /// The window a snap step down just minimized.
    ///
    /// A step up restores it while the modifiers that went down for it are
    /// held.
    snap_minimized: Option<WindowId>,
    /// The window whose titlebar button the pointer holds down, if any.
    held_titlebar: Option<WindowId>,
    /// The window whose titlebar button the pointer is on, if any.
    hovered_titlebar: Option<WindowId>,
    /// Where windows can be placed on each output.
    outputs: WorkspaceAreas,
    /// What frames show and how opaque windows are unless `set-alpha` says,
    /// on each output and workspace, from the settings.
    frames: FramesShown,
    /// How a resize by hand is shown, from the settings.
    resize_style: ResizeStyle,
    /// Snapping dragged windows to the output's edges, from the settings.
    snapping: SnapSettings,
    /// Where the window being moved would snap, while one is.
    drag_snap: Option<DragSnap>,
    /// Windows asked to end, until the compositor takes them.
    endings: Vec<(WindowId, Ending)>,
    /// Whether anything shown changed since the compositor last asked.
    is_redraw_needed: bool,
    /// The windows marked (`mark-window`), each with its key.
    marks: Vec<(String, WindowId)>,
}

impl WindowManager {
    /// The application ids of vaht's own dialogs, which open mid-output under
    /// the pointer.
    ///
    /// They are `vaht-dialog`'s run, command, set title and save profile
    /// dialogs.
    const OWN_DIALOGS: [&'static str; 3] = [
        RUN_DIALOG_APP_ID,
        COMMAND_DIALOG_APP_ID,
        TITLE_DIALOG_APP_ID,
    ];

    /// Creates a window manager with no windows, its workspaces and frames
    /// as `settings` say, placing windows on `outputs`.
    pub(crate) fn new(settings: &Settings, outputs: OutputAreas) -> Self {
        Self {
            windows: Windows::default(),
            workspaces: Workspaces::named(settings.workspaces.names()),
            focus: Focus::default(),
            attention_asks: 0,
            desktops: ShownDesktops::default(),
            snap_minimized: None,
            held_titlebar: None,
            hovered_titlebar: None,
            outputs: outputs.into(),
            frames: settings.frames_shown(),
            resize_style: Self::resize_style(settings),
            snapping: settings.windows.snapping.clone(),
            drag_snap: None,
            endings: Vec::new(),
            is_redraw_needed: false,
            marks: Vec::new(),
        }
    }

    /// Returns how `settings` say a resize by hand is shown.
    const fn resize_style(settings: &Settings) -> ResizeStyle {
        if settings.windows.opaque_resize {
            ResizeStyle::Live
        } else {
            ResizeStyle::Outline
        }
    }

    /// Returns whether `window` is in the above-dock layer: over the
    /// taskbar.
    pub(crate) fn is_above_dock(&self, window: WindowId) -> bool {
        self.windows.layer_of(window) == Some(StackLayer::AboveDock)
    }

    /// Returns the layer `window` is in.
    pub(crate) fn layer_of(&self, window: WindowId) -> Option<StackLayer> {
        self.windows.layer_of(window)
    }

    /// Gives `window` `title` in place of its client's, or its client's
    /// again with none.
    fn set_title(&mut self, window: Option<WindowId>, title: Option<String>) {
        if let Some(target) = window.and_then(|window| self.window_mut(window)) {
            target.set_title(title);
            self.is_redraw_needed = true;
        }
    }

    /// Moves `window` to the top of `layer`.
    fn set_layer(&mut self, window: Option<WindowId>, layer: StackLayer) {
        if let Some(window) = window
            && self.windows.set_layer(window, layer)
        {
            self.is_redraw_needed = true;
        }
    }

    /// Changes `window`'s opacity as `change` says.
    fn change_alpha(&mut self, window: Option<WindowId>, change: AlphaChange) {
        let Some(window) = window else {
            return;
        };
        let defaults = self
            .windows
            .get(window)
            .map(|target| self.frame_shown(target).alpha);
        if let (Some(defaults), Some(target)) = (defaults, self.window_mut(window)) {
            target.change_alpha(change, defaults);
            self.is_redraw_needed = true;
        }
    }

    /// Returns how opaque `window` is drawn, 0.0 to 1.0.
    pub(crate) fn opacity(&self, window: &Window) -> f32 {
        window.opacity(self.frame_shown(window).alpha)
    }

    /// Returns how opaque `window` is drawn, as `set-alpha` takes it.
    pub(crate) fn alpha(&self, window: &Window) -> u8 {
        window.alpha(self.frame_shown(window).alpha)
    }

    /// Returns whether what is behind `window` is blurred where its program
    /// asks.
    ///
    /// It uses the look of the output and workspace it is on.
    pub(crate) fn blurs(&self, window: &Window) -> bool {
        self.frame_shown(window).blurs
    }

    /// Returns whether what is behind a surface at `point` is blurred where
    /// its program asks.
    ///
    /// It uses the output there and the workspace shown.
    pub(crate) fn blurs_at(&self, point: Point<i32, Logical>) -> bool {
        self.frames.get(self.areas().at(point).look.interface).blurs
    }

    /// Returns what `window`'s frame shows, and how opaque it is, on the
    /// output and workspace whose look it has.
    fn frame_shown(&self, window: &Window) -> &FrameShown {
        self.frames.get(window.frame().look().interface)
    }

    /// Makes `window`'s frame show what `choice` says; returns whether its
    /// size changed (its handle came or went).
    fn show_frame(window: &mut Window, choice: &FrameShown) -> bool {
        window.set_titlebar_buttons(&choice.frame.titlebar_buttons);
        window.set_maximized_borders(MaximizedBorders::of_setting(
            choice.frame.hide_outer_borders_when_maximized,
        ));
        window.set_handle(FrameHandle::of_setting(choice.frame.handle))
    }

    /// Returns where an outline resize in progress would put its window's
    /// frame; none without one.
    pub(crate) fn outline(&self) -> Option<Area> {
        self.windows_top_down().find_map(Window::outline)
    }

    /// Returns the window with keyboard focus.
    pub(crate) const fn focused(&self) -> Option<WindowId> {
        self.focus.focused()
    }

    /// Returns the workspace shown.
    pub(crate) const fn current_workspace(&self) -> Workspace {
        self.workspaces.current()
    }

    /// Returns every workspace, first to last, with its name.
    pub(crate) fn workspaces(&self) -> impl Iterator<Item = (Workspace, &str)> {
        self.workspaces
            .all()
            .map(|workspace| (workspace, self.workspaces.name(workspace)))
    }

    /// Returns the name of the workspace shown.
    pub(crate) fn current_workspace_name(&self) -> &str {
        self.workspaces.name(self.workspaces.current())
    }

    /// Sets whether `window`'s program is answering.
    pub(crate) fn set_responsiveness(&mut self, window: WindowId, responsiveness: Responsiveness) {
        if let Some(window) = self.windows.get_mut(window) {
            window.set_responsiveness(responsiveness);
        }
    }

    /// Returns the window with `id`, if it still exists.
    pub(crate) fn window(&self, id: WindowId) -> Option<&Window> {
        self.windows.get(id)
    }

    /// Returns how many windows there are.
    pub(crate) fn window_count(&self) -> usize {
        self.windows.len()
    }

    /// Returns every window, from top to bottom.
    pub(crate) fn windows_top_down(&self) -> impl Iterator<Item = &Window> + '_ {
        self.windows.top_down()
    }

    /// Returns the window with `id`, if it is shown.
    pub(crate) fn shown_window(&self, id: WindowId) -> Option<&Window> {
        self.window(id)
            .filter(|window| window.is_shown_on(self.workspaces.current()))
    }

    /// Returns the windows shown, from top to bottom: the order drawing and
    /// hit-testing use.
    pub(crate) fn shown_top_down(&self) -> impl Iterator<Item = &Window> + '_ {
        self.windows.shown_top_down(self.workspaces.current())
    }

    /// Returns whether the topmost window shown on the output covering `whole` is fullscreen.
    ///
    /// It then covers that output's top layer and taskbar, which neither show
    /// nor take clicks, and only the overlay layer is above it (01 §9). The
    /// other outputs are not covered.
    pub(crate) fn is_fullscreen_on_top_of(&self, whole: Rectangle<i32, Logical>) -> bool {
        self.shown_top_down()
            .find(|window| window.outer_area().overlaps(whole))
            .is_some_and(|window| window.placement().is_fullscreen())
    }

    /// Starts managing a new window, on top of the current workspace and
    /// focused if `settings` say new windows take focus. It is placed once
    /// its client commits a size.
    pub(crate) fn add_window(&mut self, settings: &Settings, ledger: &ResourceLedger) -> WindowId {
        self.add_window_on(
            ledger,
            self.workspaces.current(),
            settings.focus.focus_new_windows,
        )
    }

    /// Starts managing a new window on `workspace`, focused if `is_focused`.
    ///
    /// It is for one that takes the place of another of its program's, which
    /// keeps where the other was and whether it had the focus.
    pub(crate) fn add_window_on(
        &mut self,
        ledger: &ResourceLedger,
        workspace: Workspace,
        is_focused: bool,
    ) -> WindowId {
        let look = self.areas().primary_look();
        let choice = self.frames.get(look.interface).clone();
        let frame = Frame::new(choice.frame.titlebar_buttons.clone(), look, ledger);
        let id = self.windows.insert(frame, workspace, ledger);
        if let Some(window) = self.windows.get_mut(id) {
            Self::show_frame(window, &choice);
        }
        tracing::debug!(window = %id, "window opened");
        if is_focused {
            self.focus(Some(id));
        }
        id
    }

    /// Stops managing the window `id`, which is gone.
    pub(crate) fn remove_window(&mut self, id: WindowId) {
        let Some(window) = self.windows.remove(id) else {
            return;
        };
        tracing::debug!(window = %id, app_id = window.app_id(), "window closed");
        let was_focused = self.focused() == Some(id);
        self.focus.forget(id);
        if self.snap_minimized == Some(id) {
            self.snap_minimized = None;
        }
        if self.held_titlebar == Some(id) {
            self.held_titlebar = None;
        }
        if self.hovered_titlebar == Some(id) {
            self.hovered_titlebar = None;
        }
        self.endings.retain(|(ending, _)| *ending != id);
        self.marks.retain(|(_, marked)| *marked != id);
        self.orphan_dialogs_of(id);
        if was_focused {
            self.focus_most_recent();
        }
        self.is_redraw_needed = true;
    }

    /// Brings the window `id` up to date with what its client committed.
    ///
    /// It gives the window its first place once it has a size: by `config`'s
    /// rules and placement settings, with the pointer at `pointer`.
    ///
    /// Every output is drawn again if anything but what the client drew may
    /// show differently.
    pub(crate) fn commit(
        &mut self,
        id: WindowId,
        committed: CommittedState,
        config: &Config,
        pointer: Point<i32, Logical>,
    ) {
        let Some(window) = self.windows.get_mut(id) else {
            return;
        };
        let was_framed = window.has_frame();
        // A window not placed yet is placed now, or is told its room below.
        let is_changed = window.commit(committed) || !window.is_placed();
        self.is_redraw_needed |= is_changed;
        let current = self.workspaces.current();
        if let Some(window) = self.windows.get_mut(id)
            && !window.is_placed()
        {
            // Said before its first configure, so it opens no larger.
            let areas = self.outputs.on(window.styled_workspace(current));
            window.fit_within(areas.at(pointer).usable);
        }
        let Some(window) = self.windows.get_mut(id) else {
            return;
        };
        if window.is_ready_for_placement() {
            self.place_new_window(id, config, pointer);
        } else if window.is_placed() && window.has_frame() != was_framed {
            // Its client now draws its own frame, or no longer does (the
            // decoration mode it acknowledged changed): what it covers is
            // worked out again.
            self.is_redraw_needed = true;
            self.refit_window(id);
        }
    }

    /// Runs `action` on `window` as [`WindowManager::run`] does, for a click or
    /// a pager, neither of which is told of one that did nothing.
    pub(crate) fn run_or_log(&mut self, action: &WindowManagerAction, window: Option<WindowId>) {
        if let Err(reason) = self.run(action, window) {
            reason.log(&Action::WindowManager(action.clone()));
        }
    }

    /// Runs `action` on `window`: the one clicked for a mouse binding, the
    /// focused one for a key binding.
    ///
    /// # Errors
    ///
    /// Returns why it did nothing: what it names is not there.
    #[expect(
        clippy::too_many_lines,
        reason = "one short arm for each action, which the match keeps complete"
    )]
    pub(crate) fn run(
        &mut self,
        action: &WindowManagerAction,
        window: Option<WindowId>,
    ) -> Result<(), NotDone> {
        if window.is_none() && action.needs_window() {
            return Err(NotDone::NoWindow);
        }
        if action.places_window() {
            self.placed_by_person(window);
        }
        match action {
            WindowManagerAction::Close => self.end(window, Ending::Close),
            WindowManagerAction::Kill => self.end(window, Ending::Kill),
            WindowManagerAction::FocusAttention => return self.focus_attention(),
            WindowManagerAction::Raise => {
                if let Some(window) = window {
                    self.raise(window);
                }
            }
            WindowManagerAction::Lower => {
                if let Some(window) = window {
                    self.lower(window);
                }
            }
            WindowManagerAction::Focus => {
                if let Some(window) = window {
                    return self.focus_in_sight(window);
                }
            }
            WindowManagerAction::Activate => {
                if let Some(window) = window {
                    self.activate(window);
                }
            }
            WindowManagerAction::Maximize(axes, change) => {
                self.change_placement(window, |placement, current| {
                    placement.with_maximized(*axes, *change, current)
                });
            }
            WindowManagerAction::Fullscreen(change) => {
                self.change_placement(window, |placement, current| {
                    placement.with_fullscreen(*change, current)
                });
            }
            WindowManagerAction::SnapStep(direction) => {
                return self.snap_step(window, *direction);
            }
            WindowManagerAction::Tile(cell) => {
                self.change_placement(window, |placement, current| Placement::Tiled {
                    cell: *cell,
                    restore: placement.restore_area(current),
                });
            }
            WindowManagerAction::Minimize => self.minimize(window),
            WindowManagerAction::Restore => self.unminimize(window),
            WindowManagerAction::Shade(change) => self.change_shaded(window, *change),
            WindowManagerAction::Stick(change) => self.change_sticky(window, *change),
            WindowManagerAction::PseudoTransparent(change) => {
                self.change_window(window, |target| {
                    let is_on = change.applied_to(target.is_pseudo_transparent());
                    target.set_pseudo_transparent(is_on);
                });
            }
            WindowManagerAction::Blur(change) => {
                self.change_window(window, |target| {
                    let is_on = change.applied_to(target.is_blur_allowed());
                    target.set_blur_allowed(is_on);
                });
            }
            WindowManagerAction::Move(distance) => {
                self.change_window(window, |target| target.move_by(*distance));
            }
            WindowManagerAction::MoveTo(position) => {
                self.change_window(window, |target| {
                    let corner = target.outer_area().loc;
                    target.move_by(*position - corner);
                });
            }
            WindowManagerAction::Resize(growth) => {
                self.change_window(window, |target| {
                    let size = target.content_area().size;
                    let grown = ((size.w + growth.x).max(1), (size.h + growth.y).max(1));
                    target.resize_to(grown.into());
                });
            }
            WindowManagerAction::ResizeTo(size) => {
                self.change_window(window, |target| target.resize_to(*size));
            }
            WindowManagerAction::Workspace(target) => {
                let workspace = self.workspace_at(target)?;
                self.show(workspace);
                self.focus_most_recent();
            }
            WindowManagerAction::SendToWorkspace(target) => {
                self.send_to_workspace(window, target)?;
            }
            WindowManagerAction::TakeToWorkspace(target) => {
                let workspace = self.send_to_workspace(window, target)?;
                self.show(workspace);
                self.focus_most_recent();
            }
            WindowManagerAction::AddWorkspace => {
                let added = self.workspaces.add();
                tracing::debug!(workspace = %added, "workspace added");
            }
            WindowManagerAction::RemoveLastWorkspace => return self.remove_last_workspace(),
            WindowManagerAction::NextWindow(cycle) => {
                self.cycle_focus(cycle, CycleDirection::Forward);
            }
            WindowManagerAction::PreviousWindow(cycle) => {
                self.cycle_focus(cycle, CycleDirection::Backward);
            }
            WindowManagerAction::ShowDesktop => self.show_desktop(),
            WindowManagerAction::SetTitle(title) => self.set_title(window, title.clone()),
            WindowManagerAction::SetLayer(layer) => self.set_layer(window, *layer),
            WindowManagerAction::SetAlpha(change) => self.change_alpha(window, *change),
            WindowManagerAction::FocusDirection(direction) => self.focus_direction(*direction),
            WindowManagerAction::MarkWindow(key) => self.mark(window, key),
            WindowManagerAction::SendToOutput(target) => {
                return self.send_to_output(window, target);
            }
            WindowManagerAction::Arrange(style) => self.arrange(window, *style),
            WindowManagerAction::RenameWorkspace(name) => {
                self.workspaces.rename_current(name);
                self.is_redraw_needed = true;
            }
            WindowManagerAction::ToggleFrame => {
                self.change_window(window, Window::toggle_frame);
                // Its content stays where it is, or fills its place again.
                self.refit_placed_windows();
            }
            WindowManagerAction::GoToMarkedWindow(key) => return self.go_to_marked(key),
        }
        Ok(())
    }

    /// Tiles the windows shown on the output of `window` (or the primary one)
    /// as `style` arranges them.
    ///
    /// They go in the order they opened.
    fn arrange(&mut self, window: Option<WindowId>, style: ArrangeStyle) {
        let output = window.and_then(|window| self.window(window)).map_or_else(
            || self.areas().iter().next().copied(),
            |window| Some(self.areas().for_area(window.outer_area())),
        );
        let Some(output) = output else {
            return;
        };
        let mut windows: Vec<WindowId> = self
            .shown_top_down()
            .filter(|shown| shown.is_placed() && !shown.placement().is_fullscreen())
            .filter(|shown| self.areas().for_area(shown.outer_area()) == output)
            .map(Window::id)
            .collect();
        windows.sort_unstable();
        let cells = arrange::cells(windows.len(), style);
        for (window, cell) in windows.into_iter().zip(cells) {
            self.placed_by_person(Some(window));
            self.change_placement(Some(window), |placement, current| Placement::Tiled {
                cell,
                restore: placement.restore_area(current),
            });
        }
    }

    /// Brings what follows the settings up to date with them: the
    /// workspaces' names and number, and what frames show.
    pub(crate) fn apply_settings(&mut self, settings: &Settings) {
        if let Some(last) = self.workspaces.rename(settings.workspaces.names()) {
            for window in self.windows.iter_mut() {
                if window.workspace() > last {
                    window.move_to_workspace(last);
                }
            }
        }
        self.resize_style = Self::resize_style(settings);
        self.snapping = settings.windows.snapping.clone();
        let frames = settings.frames_shown();
        if frames != self.frames {
            self.frames = frames;
            for window in self.windows.iter_mut() {
                let choice = self.frames.get(window.frame().look().interface);
                Self::show_frame(window, choice);
            }
            self.repaint_frames();
            self.refit_placed_windows();
        }
        // A window is chosen to focus only where the focused one was taken
        // away (its workspace went); a reload never gives focus to a window
        // when none had it.
        if self.focused().is_some() {
            self.focus_most_recent();
        }
        self.is_redraw_needed = true;
    }

    /// Places windows on `outputs` from now on; maximized, tiled and
    /// fullscreen windows follow at once, as when a panel appears.
    pub(crate) fn set_output_areas(&mut self, outputs: impl Into<WorkspaceAreas>) {
        let outputs = outputs.into();
        if outputs == self.outputs {
            return;
        }
        let before = std::mem::replace(&mut self.outputs, outputs);
        self.carry_windows(&before);
        self.refit_placed_windows();
        self.adopt_looks();
        self.is_redraw_needed = true;
    }

    /// Paints every frame again, as when a style changed.
    pub(crate) fn repaint_frames(&mut self) {
        for window in self.windows.iter_mut() {
            window.invalidate_frame();
        }
        self.is_redraw_needed = true;
    }

    /// Returns the connector of the output `point` is on.
    ///
    /// If a `window` is given, it is the output showing that window.
    pub(crate) fn connector_of(
        &self,
        window: Option<WindowId>,
        point: Point<i32, Logical>,
    ) -> Option<&str> {
        let area = window
            .and_then(|window| self.window(window))
            .map_or_else(|| self.areas().at(point).whole, Window::outer_area);
        self.areas().name_for(area)
    }

    /// Returns the outputs' areas on the workspace shown.
    fn areas(&self) -> &OutputAreas {
        self.outputs.on(self.workspaces.current())
    }

    /// Places windows again after one may have come to a workspace with other
    /// areas: shown another, or sent to one.
    fn follow_workspace_areas(&mut self) {
        if !self.outputs.is_same_everywhere() {
            self.refit_placed_windows();
            self.adopt_looks();
        }
    }

    /// Gives each window the look of the output showing most of it, on its
    /// workspace.
    ///
    /// A window moved by hand may have left it behind.
    pub(crate) fn adopt_looks(&mut self) {
        let current = self.workspaces.current();
        let mut resized = Vec::new();
        for window in self.windows.iter_mut().filter(|window| window.is_placed()) {
            let areas = self.outputs.on(window.styled_workspace(current));
            let look = areas.for_area(window.content_area()).look;
            window.adopt_look(look);
            if Self::show_frame(window, self.frames.get(look.interface)) {
                resized.push(window.id());
            }
        }
        // A handle that came or went changes the frame's size, which a
        // window filling its area must keep to.
        for id in resized {
            self.refit_window(id);
        }
    }

    /// Paints every window's frame that changed, each with its style among
    /// `looks`.
    ///
    /// It uses the scale `scale_over` gives the area it covers.
    pub(crate) fn paint_frames(
        &mut self,
        looks: &Looks,
        (typesetter, icons): (&mut Typesetter, &mut IconStore),
        scale_over: impl Fn(Rectangle<i32, Logical>) -> f64,
    ) {
        self.adopt_looks();
        for window in self.windows.iter_mut() {
            typesetter.set_scale(scale_over(window.frame_geometry().outer));
            let look = window.frame().look();
            let icon_size = WidgetIcon::side(look.metrics.titlebar_height);
            let shows_icons = self.frames.get(look.interface).frame.icon && icon_size > 0;
            window.show_frame_icon(shows_icons.then_some(&mut *icons), icon_size);
            window.paint_frame(looks.style(look.id), typesetter);
        }
    }

    /// Returns what clients must be told since the last call.
    pub(crate) fn take_client_updates(&mut self) -> ClientUpdates {
        self.follow_surroundings();
        ClientUpdates {
            states: self
                .windows
                .iter_mut()
                .filter_map(|window| Some((window.id(), window.take_request()?)))
                .collect(),
            endings: std::mem::take(&mut self.endings),
        }
    }

    /// Returns whether anything shown changed since the last call.
    pub(crate) const fn take_redraw(&mut self) -> bool {
        std::mem::replace(&mut self.is_redraw_needed, false)
    }

    /// Returns the window with `id` to change it; the change shows.
    fn window_mut(&mut self, id: WindowId) -> Option<&mut Window> {
        let window = self.windows.get_mut(id)?;
        self.is_redraw_needed = true;
        Some(window)
    }

    /// Minimizes `window`; focus goes to the window that had it before.
    fn minimize(&mut self, window: Option<WindowId>) {
        if let Some(window) = window {
            for member in self.family_bottom_up(window) {
                self.change_window(Some(member), |target| target.set_minimized(true));
            }
        }
        self.focus_most_recent();
    }

    /// Rolls `window` up into its titlebar or down again, as `change` says.
    fn change_shaded(&mut self, window: Option<WindowId>, change: StateChange) {
        self.change_window(window, |target| {
            target.set_shaded(change.applied_to(target.state().is_shaded));
        });
    }

    /// Shows `window` on every workspace, or, when it was and `change` ends
    /// it, only on the current one.
    fn change_sticky(&mut self, window: Option<WindowId>, change: StateChange) {
        let current = self.workspaces.current();
        self.change_window(window, |target| {
            let was_sticky = target.state().is_sticky;
            let is_sticky = change.applied_to(was_sticky);
            target.set_sticky(is_sticky);
            if was_sticky && !is_sticky {
                target.move_to_workspace(current);
            }
        });
    }

    /// Shows `workspace`.
    fn show(&mut self, workspace: Workspace) {
        if self.workspaces.show(workspace) {
            tracing::debug!(%workspace, "workspace shown");
            self.follow_workspace_areas();
            self.is_redraw_needed = true;
        }
    }

    /// Asks `window` to end as `ending` says.
    fn end(&mut self, window: Option<WindowId>, ending: Ending) {
        if let Some(window) = window.filter(|id| self.windows.get(*id).is_some()) {
            self.endings.push((window, ending));
        }
    }

    /// Returns the edges a move of `window` snaps to within `distance` pixels.
    ///
    /// They are the outputs' usable areas', and the other shown windows'.
    fn edge_snap_for(&self, window: WindowId, distance: u16) -> EdgeSnap {
        let others = self
            .shown_top_down()
            .filter(|other| other.id() != window)
            .map(Window::outer_area)
            .collect();
        let usable = self.areas().iter().map(|output| output.usable).collect();
        EdgeSnap::new(distance, usable, others)
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;
    use std::path::Path;

    use proptest::prelude::*;
    use rstest::rstest;
    use smithay::utils::Size;
    use vaht_ui::Style;
    use vaht_ui::style::Metrics;

    use super::*;
    use crate::config::{Rules, TaskbarSettings};
    use crate::taskbars::Taskbars;

    /// A 1920 × 1080 output, `panel` pixels of it at the bottom taken by a
    /// panel.
    fn output(panel: i32) -> OutputArea {
        let whole = Rectangle::from_size((1920, 1080).into());
        let mut usable = whole;
        usable.size.h -= panel;
        OutputArea {
            whole,
            usable,
            look: FrameLook::test(),
        }
    }

    /// Only the output [`output`] makes.
    fn only(panel: i32) -> OutputAreas {
        OutputAreas::new(output(panel), Vec::new())
    }

    /// A window manager with the built-in configuration, whose clients do
    /// exactly what they are asked.
    struct Desk {
        /// The window manager.
        manager: WindowManager,
        /// The configuration it is given.
        config: Config,
        /// Counts what it creates.
        ledger: ResourceLedger,
        /// What each client last committed.
        committed: HashMap<WindowId, CommittedState>,
        /// Every ending asked for, in order.
        endings: Vec<(WindowId, Ending)>,
    }

    impl Desk {
        /// An empty desk with the built-in configuration, but frames that show
        /// the handle.
        ///
        /// Every part of a frame is then laid out.
        fn new() -> Self {
            let mut config = Config::built_in();
            config.settings.windows.frame.handle = true;
            Self::with_config(config)
        }

        /// An empty desk with `config`.
        fn with_config(config: Config) -> Self {
            Self {
                manager: WindowManager::new(&config.settings, only(0)),
                config,
                ledger: ResourceLedger::new(),
                committed: HashMap::new(),
                endings: Vec::new(),
            }
        }

        /// Opens a window of `app_id` whose client draws content of `size`,
        /// and lets it be placed.
        fn open_app(&mut self, app_id: &str, size: (i32, i32)) -> WindowId {
            let window = self.manager.add_window(&self.config.settings, &self.ledger);
            let committed = CommittedState {
                title: format!("window {window}"),
                app_id: app_id.to_owned(),
                app_id_alternate: String::new(),
                tag: String::new(),
                tag_description: String::new(),
                icon: None,
                geometry: Rectangle::from_size(size.into()),
                size_limits: SizeLimits::default(),
                is_self_decorated: false,
                answers_asked: false,
            };
            self.commit(window, committed);
            self.settle();
            window
        }

        /// Opens a window of 400 × 300 content that draws its own frame.
        fn open_self_decorated(&mut self) -> WindowId {
            let window = self.manager.add_window(&self.config.settings, &self.ledger);
            let committed = CommittedState {
                title: format!("window {window}"),
                app_id: "self".to_owned(),
                app_id_alternate: String::new(),
                tag: String::new(),
                tag_description: String::new(),
                icon: None,
                geometry: Rectangle::from_size((400, 300).into()),
                size_limits: SizeLimits::default(),
                is_self_decorated: true,
                answers_asked: false,
            };
            self.commit(window, committed);
            self.settle();
            window
        }

        /// Opens a window of 400 × 300 content.
        fn open(&mut self) -> WindowId {
            self.open_app("app", (400, 300))
        }

        /// Opens a dialog of `parent`, modal if `is_modal`, of 200 × 100
        /// content.
        fn open_dialog(&mut self, parent: WindowId, is_modal: bool) -> WindowId {
            let window = self.manager.add_window(&self.config.settings, &self.ledger);
            // As the compositor does: the family before the first commit.
            self.manager.set_family(window, Some(parent), is_modal);
            let committed = CommittedState {
                title: format!("dialog {window}"),
                app_id: "app".to_owned(),
                app_id_alternate: String::new(),
                tag: String::new(),
                tag_description: String::new(),
                icon: None,
                geometry: Rectangle::from_size((200, 100).into()),
                size_limits: SizeLimits::default(),
                is_self_decorated: false,
                answers_asked: false,
            };
            self.commit(window, committed);
            self.settle();
            window
        }

        /// Closes `window`, as its client does.
        fn close(&mut self, window: WindowId) {
            self.committed.remove(&window);
            self.manager.remove_window(window);
        }

        /// Runs `action` on `window`, and lets clients answer.
        fn run_on(&mut self, action: &WindowManagerAction, window: Option<WindowId>) {
            self.manager
                .run(action, window)
                .expect("the test asks for what can be done");
            self.settle();
        }

        /// Runs `action` on the focused window, as a key binding does.
        fn run(&mut self, action: &WindowManagerAction) {
            self.run_on(action, self.manager.focused());
        }

        /// Lets every client do what it was asked, until nothing new is.
        fn settle(&mut self) {
            loop {
                let updates = self.manager.take_client_updates();
                if updates == ClientUpdates::default() {
                    return;
                }
                self.endings.extend(updates.endings);
                for (window, requested) in updates.states {
                    let (Some(size), Some(committed)) =
                        (requested.size, self.committed.get(&window).cloned())
                    else {
                        continue;
                    };
                    let mut committed = committed;
                    committed.geometry.size = size;
                    committed.answers_asked = true;
                    self.commit(window, committed);
                }
            }
        }

        /// Returns the size `window` is asked for once it loses and regains focus.
        fn asked_after_refocus(&mut self, window: WindowId) -> Option<Size<i32, Logical>> {
            let target = self.manager.window_mut(window).expect("the window exists");
            target.set_focused(false);
            target.set_focused(true);
            target.take_request().and_then(|request| request.size)
        }

        /// Returns what the client of `window` would commit at `size`.
        fn resized(&self, window: WindowId, size: (i32, i32)) -> CommittedState {
            let mut committed = self.committed[&window].clone();
            committed.geometry.size = size.into();
            committed
        }

        /// Gives the window manager what the client of `window` committed.
        fn commit(&mut self, window: WindowId, committed: CommittedState) {
            self.committed.insert(window, committed.clone());
            let pointer = Point::from((960, 540));
            self.manager
                .commit(window, committed, &self.config, pointer);
        }

        /// Returns the window `id`.
        fn window(&self, id: WindowId) -> &Window {
            self.manager.window(id).expect("the window exists")
        }

        /// Returns the area `window` covers, frame included.
        fn outer(&self, window: WindowId) -> Area {
            self.window(window).outer_area()
        }

        /// Returns the windows shown, from top to bottom.
        fn shown(&self) -> Vec<WindowId> {
            self.manager.shown_top_down().map(Window::id).collect()
        }
    }

    /// The action of `text`, as a binding would give it.
    fn action(text: &str) -> WindowManagerAction {
        match Action::parse(text) {
            Ok(Action::WindowManager(action)) => action,
            other => panic!("`{text}` is a window-management action, not {other:?}"),
        }
    }

    #[test]
    fn a_dialog_opens_centered_over_its_parent() {
        let mut desk = Desk::new();
        desk.open();
        let parent = desk.open();
        let dialog = desk.open_dialog(parent, false);
        let (over, placed) = (desk.outer(parent), desk.outer(dialog));
        let middle = |area: Area| area.loc + area.size.downscale(2).to_point();
        assert!(
            (middle(over) - middle(placed)).x.abs() <= 1
                && (middle(over) - middle(placed)).y.abs() <= 1,
            "{placed:?} is centered over {over:?}"
        );
    }

    #[test]
    fn a_modal_dialog_keeps_the_focus_from_its_parent() {
        let mut desk = Desk::new();
        let parent = desk.open();
        let other = desk.open();
        let dialog = desk.open_dialog(parent, true);
        desk.manager.focus(Some(other));
        desk.manager.focus(Some(parent));
        assert_eq!(desk.manager.focused(), Some(dialog));
        let free = desk.open_dialog(other, false);
        desk.manager.focus(Some(other));
        assert_eq!(
            desk.manager.focused(),
            Some(other),
            "a dialog that is not modal leaves the focus be"
        );
        desk.close(dialog);
        desk.manager.focus(Some(parent));
        assert_eq!(desk.manager.focused(), Some(parent), "once it closes");
        assert!(desk.manager.window(free).is_some());
    }

    #[test]
    fn a_window_and_its_dialogs_are_raised_lowered_and_minimized_together() {
        let mut desk = Desk::new();
        let parent = desk.open();
        let dialog = desk.open_dialog(parent, false);
        let inner = desk.open_dialog(dialog, false);
        let other = desk.open();
        desk.manager.raise(parent);
        assert_eq!(desk.shown(), [inner, dialog, parent, other]);
        desk.manager.lower(parent);
        assert_eq!(desk.shown(), [other, inner, dialog, parent]);
        desk.run_on(&action("minimize"), Some(parent));
        assert_eq!(desk.shown(), [other], "the dialogs go with it");
        desk.manager.activate(parent);
        assert_eq!(
            desk.shown(),
            [inner, dialog, parent, other],
            "and come back"
        );
    }

    #[test]
    fn a_family_has_no_loops_and_outlives_its_parent() {
        let mut desk = Desk::new();
        let parent = desk.open();
        let dialog = desk.open_dialog(parent, true);
        desk.manager.set_family(parent, Some(dialog), false);
        assert_eq!(desk.window(parent).parent(), None, "a loop is ignored");
        desk.close(parent);
        assert_eq!(desk.window(dialog).parent(), None);
        assert!(!desk.window(dialog).is_modal());
    }

    #[test]
    fn new_windows_are_placed_flush_beside_each_other() {
        let mut desk = Desk::new();
        let first = desk.open();
        let second = desk.open();
        assert_eq!(desk.outer(first).loc, Point::from((0, 0)));
        assert_eq!(
            desk.outer(second).loc,
            Point::from((desk.outer(first).size.w, 0)),
            "the row strategy puts it right of the first"
        );
    }

    #[test]
    fn focus_moves_to_the_window_beside_the_focused_one() {
        let mut desk = Desk::new();
        let left = desk.open();
        let right = desk.open();
        assert_eq!(desk.manager.focused(), Some(right), "the newest has focus");
        desk.manager
            .run(&action("focus-direction left"), None)
            .expect("the test asks for what can be done");
        assert_eq!(desk.manager.focused(), Some(left));
        assert_eq!(desk.shown().first(), Some(&left), "and is raised");
        desk.manager
            .run(&action("focus-direction left"), None)
            .expect("the test asks for what can be done");
        assert_eq!(desk.manager.focused(), Some(left), "nothing further left");
        desk.manager
            .run(&action("focus-direction right"), None)
            .expect("the test asks for what can be done");
        assert_eq!(desk.manager.focused(), Some(right));
    }

    #[test]
    fn a_window_sent_to_another_output_keeps_its_place_there() {
        let mut desk = Desk::new();
        let window = desk.open();
        let right = Rectangle::new((1920, 0).into(), (1280, 1024).into());
        desk.manager.set_output_areas(OutputAreas::new(
            output(0),
            vec![OutputArea {
                whole: right,
                usable: right,
                look: FrameLook::test(),
            }],
        ));
        desk.run(&action("send-to-output next"));
        assert!(
            right.contains_rect(desk.outer(window)),
            "on the right output"
        );
        desk.run(&action("send-to-output 1"));
        assert_eq!(
            desk.outer(window).loc,
            Point::from((0, 0)),
            "back where it was"
        );
        desk.run(&action("maximize"));
        desk.run(&action("send-to-output next"));
        assert_eq!(desk.outer(window), right, "maximized there");
    }

    #[test]
    fn a_snap_step_at_the_edge_of_an_output_goes_on_to_the_next_one() {
        let mut desk = Desk::new();
        let window = desk.open();
        let right = Rectangle::new((1920, 0).into(), (1280, 1024).into());
        let first = output(0).usable;
        desk.manager.set_output_areas(OutputAreas::new(
            output(0),
            vec![OutputArea {
                whole: right,
                usable: right,
                look: FrameLook::test(),
            }],
        ));
        desk.run(&action("snap-step right"));
        let half = desk.outer(window);
        assert!(first.contains_rect(half), "the right half of the first");
        assert_eq!(half.loc.x, first.size.w / 2);
        desk.run(&action("snap-step right"));
        let across = desk.outer(window);
        assert!(right.contains_rect(across), "on the next output");
        assert_eq!(across.loc.x, right.loc.x, "at its left half");
        assert_eq!(across.size.w, right.size.w / 2);
        desk.run(&action("snap-step left"));
        assert_eq!(desk.outer(window), half, "left goes back across");
        desk.run(&action("snap-step right"));
        desk.run(&action("snap-step right"));
        assert_eq!(
            *desk.window(window).placement(),
            Placement::Floating,
            "right on a left half undoes the snap, as on one output"
        );
    }

    #[test]
    fn only_a_window_without_the_focus_wants_attention_and_focus_answers_it() {
        let mut desk = Desk::new();
        let (first, second, focused) = (desk.open(), desk.open(), desk.open());
        let demand = ClientRequest::DemandAttention;
        assert!(!desk.manager.honor(focused, demand), "it has the focus");
        assert!(desk.manager.honor(second, demand));
        assert!(desk.manager.honor(first, demand));
        assert!(!desk.manager.honor(first, demand), "asked already");
        assert_eq!(desk.manager.latest_wanting_attention(), Some(first));
        desk.run(&action("focus-attention"));
        assert_eq!(desk.manager.focused(), Some(first));
        assert_eq!(desk.manager.latest_wanting_attention(), Some(second));
        assert!(desk.manager.honor(second, ClientRequest::UndemandAttention));
        assert_eq!(desk.manager.latest_wanting_attention(), None);
    }

    #[test]
    fn a_taskbar_under_a_fullscreen_window_is_painted_once_it_shows() {
        let mut desk = Desk::new();
        desk.open();
        let mut taskbars = Taskbars::new(&desk.config.settings.taskbar);
        taskbars.follow_outputs("OUT", ["OUT"], |_| TaskbarSettings::default());
        let mut typesetter = Typesetter::new(Typesetter::DEFAULT_DOTS_PER_INCH);
        let mut icons = IconStore::from_environment();
        let looks = Looks::of_one(Style::built_in());
        let mut paint = |manager: &WindowManager| {
            let has_resized = taskbars.prepare(
                |_| (output(0).whole, 1.0),
                manager,
                (&looks, Path::new("")),
                (&mut typesetter, &mut icons),
            );
            let bar = taskbars.main().expect("the taskbar is on");
            (bar.generation(), bar.area(), has_resized)
        };
        let (shown, area, _) = paint(&desk.manager);
        desk.run(&action("fullscreen"));
        let game = desk.manager.focused();
        desk.open_app("other", (400, 300));
        desk.manager.focus(game);
        desk.manager.raise(game.expect("it has the focus"));
        let (covered, covered_area, has_resized) = paint(&desk.manager);
        assert_eq!(covered, shown, "nobody sees it");
        assert!(covered_area == area && !has_resized, "its room is kept");
        desk.run(&action("fullscreen"));
        assert_ne!(paint(&desk.manager).0, shown, "it shows the new window");
    }

    #[test]
    fn a_resize_drag_leaves_a_fullscreen_window_as_it_is() {
        let mut desk = Desk::new();
        let window = desk.open();
        desk.run(&action("fullscreen"));
        let covering = desk.outer(window);
        let edges = ResizeEdges {
            horizontal: HorizontalEdge::Right,
            vertical: VerticalEdge::None,
        };
        let drag = WindowDrag::Resize { edges };
        desk.manager.begin_drag(window, drag, (960.0, 40.0).into());
        desk.manager.follow_drag(window, (-200, 0).into(), 0);
        desk.manager.end_drag(window);
        assert_eq!(desk.outer(window), covering);
        assert!(desk.window(window).placement().is_fullscreen());
    }

    #[test]
    fn a_snap_step_left_past_the_first_output_wraps_to_the_last() {
        let mut desk = Desk::new();
        let window = desk.open();
        let right = Rectangle::new((1920, 0).into(), (1280, 1024).into());
        desk.manager.set_output_areas(OutputAreas::new(
            output(0),
            vec![OutputArea {
                whole: right,
                usable: right,
                look: FrameLook::test(),
            }],
        ));
        desk.run(&action("snap-step left"));
        desk.run(&action("snap-step left"));
        let across = desk.outer(window);
        assert!(right.contains_rect(across), "wrapped to the last output");
        assert_eq!(
            across.loc.x,
            right.loc.x + right.size.w / 2,
            "its right half"
        );
    }

    #[test]
    fn a_snap_step_at_the_edge_of_the_only_output_changes_nothing() {
        let mut desk = Desk::new();
        let window = desk.open();
        desk.run(&action("snap-step right"));
        let snapped = desk.outer(window);
        desk.run(&action("snap-step right"));
        assert_eq!(desk.outer(window), snapped);
    }

    #[test]
    fn a_window_shown_without_its_frame_keeps_its_content_still() {
        let mut desk = Desk::new();
        let window = desk.open();
        let content = desk.window(window).content_area();
        desk.run(&action("toggle-frame"));
        assert!(!desk.window(window).has_frame());
        assert_eq!(desk.window(window).content_area(), content);
        assert_eq!(desk.outer(window), content, "nothing around it");
        desk.run(&action("maximize"));
        assert_eq!(
            desk.window(window).content_area(),
            output(0).usable,
            "fills it all"
        );
        desk.run(&action("maximize"));
        desk.run(&action("toggle-frame"));
        assert!(desk.window(window).has_frame());
        assert_eq!(desk.window(window).content_area(), content);
    }

    #[test]
    fn arranging_tiles_the_windows_in_a_grid() {
        let mut desk = Desk::new();
        let first = desk.open();
        let second = desk.open();
        let third = desk.open();
        desk.run(&action("arrange"));
        let usable = output(0).usable;
        assert_eq!(desk.outer(first).loc, usable.loc, "the first top left");
        assert_eq!(
            desk.outer(second).loc.y,
            usable.loc.y,
            "the second beside it"
        );
        assert!(desk.outer(second).loc.x > desk.outer(first).loc.x);
        assert_eq!(
            desk.outer(third).loc.x,
            usable.loc.x,
            "the third below the first"
        );
        assert!(desk.outer(third).loc.y > usable.loc.y);
    }

    #[test]
    fn the_workspace_shown_is_renamed() {
        let mut desk = Desk::new();
        desk.manager
            .run(&action("workspace 2"), None)
            .expect("the test asks for what can be done");
        desk.manager
            .run(&action("rename-workspace Games and more"), None)
            .expect("the test asks for what can be done");
        assert_eq!(desk.manager.current_workspace_name(), "Games and more");
        desk.manager
            .run(&action("workspace 1"), None)
            .expect("the test asks for what can be done");
        assert_ne!(desk.manager.current_workspace_name(), "Games and more");
    }

    #[test]
    fn a_marked_window_is_brought_forward_by_its_key() {
        let mut desk = Desk::new();
        let marked = desk.open();
        let other = desk.open();
        desk.manager
            .run(&action("mark-window e"), Some(marked))
            .expect("the test asks for what can be done");
        desk.manager
            .run(&action("minimize"), Some(marked))
            .expect("the test asks for what can be done");
        desk.manager
            .run(&action("go-to-marked-window e"), Some(other))
            .expect("the test asks for what can be done");
        assert_eq!(desk.manager.focused(), Some(marked));
        assert!(!desk.window(marked).state().is_minimized, "restored");
        desk.manager
            .run(&action("mark-window e"), Some(other))
            .expect("the test asks for what can be done");
        desk.manager
            .run(&action("go-to-marked-window e"), None)
            .expect("the test asks for what can be done");
        assert_eq!(
            desk.manager.focused(),
            Some(other),
            "a key marks one window"
        );
        desk.manager.remove_window(other);
        assert_eq!(
            desk.manager.run(&action("go-to-marked-window e"), None),
            Err(NotDone::NotMarked("e".to_owned()))
        );
        assert_eq!(
            desk.manager.focused(),
            Some(marked),
            "a closed window's mark is gone"
        );
    }

    #[test]
    fn a_taskbar_click_brings_a_window_forward_or_minimizes_the_focused_one() {
        let mut desk = Desk::new();
        let behind = desk.open();
        let front = desk.open();
        desk.manager.activate_or_minimize(front);
        assert!(desk.window(front).state().is_minimized, "it had focus");
        assert_eq!(desk.manager.focused(), Some(behind));
        desk.manager.activate_or_minimize(front);
        assert!(!desk.window(front).state().is_minimized);
        assert_eq!(desk.manager.focused(), Some(front));
        assert_eq!(desk.shown().first(), Some(&front), "and raised");
    }

    #[test]
    fn closing_the_focused_window_focuses_the_one_before() {
        let mut desk = Desk::new();
        let first = desk.open();
        let second = desk.open();
        assert_eq!(
            desk.manager.focused(),
            Some(second),
            "new windows take focus"
        );
        desk.close(second);
        assert_eq!(desk.manager.focused(), Some(first));
    }

    /// A desk whose rules say `focus_stealing = policy` for app `rude`, and
    /// whose settings say whether new windows take focus.
    fn desk_with_focus_rule(policy: &str, focus_new_windows: bool) -> Desk {
        let mut config = Config::built_in();
        config.settings.focus.focus_new_windows = focus_new_windows;
        config.rules = toml::from_str(&format!(
            "[[rule]]\nmatch = {{ app_id = \"rude\" }}\nfocus_stealing = \"{policy}\"\n"
        ))
        .expect("the test's TOML is well-formed");
        Desk::with_config(config)
    }

    #[test]
    fn a_rule_refusing_focus_gives_it_back_to_the_window_that_had_it() {
        let mut desk = desk_with_focus_rule("deny", true);
        let first = desk.open();
        let rude = desk.open_app("rude", (300, 200));
        assert_ne!(desk.manager.focused(), Some(rude));
        assert_eq!(desk.manager.focused(), Some(first));
        let polite = desk.open();
        assert_eq!(desk.manager.focused(), Some(polite), "others still take it");
    }

    #[test]
    fn a_rule_allowing_focus_takes_it_when_new_windows_do_not() {
        let mut desk = desk_with_focus_rule("allow", false);
        let first = desk.open();
        let rude = desk.open_app("rude", (300, 200));
        assert_eq!(desk.manager.focused(), Some(rude), "taken from {first}");
        desk.open();
        assert_eq!(desk.manager.focused(), Some(rude), "others do not take it");
    }

    #[test]
    fn window_cycling_follows_recency_and_reorders_only_when_it_ends() {
        let mut desk = Desk::new();
        let [first, second, third] = [desk.open(), desk.open(), desk.open()];
        let next = action("next-window");
        desk.run(&next);
        assert_eq!(desk.manager.focused(), Some(second));
        desk.run(&next);
        assert_eq!(desk.manager.focused(), Some(first), "still cycling: onward");
        desk.manager.modifiers_released();
        desk.run(&next);
        assert_eq!(
            desk.manager.focused(),
            Some(third),
            "the first is now the most recent, so the next is the one before it"
        );
        assert_eq!(desk.shown().first(), Some(&third), "and it is raised");
    }

    #[test]
    fn a_snap_step_down_minimizes_and_up_restores_while_the_modifiers_are_held() {
        let mut desk = Desk::new();
        let behind = desk.open();
        let window = desk.open();
        desk.run(&action("snap-step down"));
        assert!(desk.window(window).state().is_minimized);
        assert_eq!(desk.manager.focused(), Some(behind));
        desk.run(&action("snap-step up"));
        assert!(!desk.window(window).state().is_minimized);
        assert_eq!(desk.manager.focused(), Some(window));
    }

    #[test]
    fn once_the_modifiers_are_released_a_step_up_acts_on_the_focused_window() {
        let mut desk = Desk::new();
        let behind = desk.open();
        let window = desk.open();
        desk.run(&action("snap-step down"));
        desk.manager.modifiers_released();
        desk.run(&action("snap-step up"));
        assert!(
            desk.window(window).state().is_minimized,
            "it stays minimized"
        );
        assert!(desk.window(behind).placement().is_fully_maximized());
    }

    #[test]
    fn maximizing_fills_the_usable_area_and_toggling_restores_the_floating_area() {
        let mut desk = Desk::new();
        let window = desk.open();
        let floating = desk.outer(window);
        desk.run(&action("maximize"));
        assert_eq!(desk.outer(window), output(0).usable);
        desk.run(&action("maximize"));
        assert_eq!(desk.outer(window), floating);
    }

    #[test]
    fn a_maximized_windows_frame_shows_it_so_and_restoring_shows_it_back() {
        let mut desk = Desk::new();
        let window = desk.open();
        let mut typesetter = Typesetter::new(Typesetter::DEFAULT_DOTS_PER_INCH);
        let mut icons = IconStore::from_environment();
        let looks = Looks::of_one(Style::built_in());
        let mut shows_maximized = |desk: &mut Desk| {
            desk.manager
                .paint_frames(&looks, (&mut typesetter, &mut icons), |_| 1.0);
            desk.window(window).frame().shows_maximized()
        };
        assert!(!shows_maximized(&mut desk), "floating");
        desk.run(&action("maximize"));
        assert!(shows_maximized(&mut desk), "maximized");
        desk.run(&action("maximize"));
        assert!(!shows_maximized(&mut desk), "restored");
    }

    #[test]
    fn a_window_drawing_its_own_frame_gets_none_and_maximizes_its_content() {
        let mut desk = Desk::new();
        let window = desk.open_self_decorated();
        assert!(!desk.window(window).has_frame());
        assert_eq!(
            desk.outer(window),
            desk.window(window).content_area(),
            "nothing around its content"
        );
        desk.run(&action("maximize"));
        assert_eq!(desk.window(window).content_area(), output(0).usable);
    }

    #[test]
    fn a_panel_appearing_makes_maximized_and_tiled_windows_give_way() {
        let mut desk = Desk::new();
        let maximized = desk.open();
        desk.run(&action("maximize"));
        let tiled = desk.open();
        desk.run(&action("tile 500 500 500 500"));
        let floating = desk.open();
        let floating_area = desk.outer(floating);
        desk.manager.set_output_areas(only(30));
        desk.settle();
        let usable = output(30).usable;
        assert_eq!(desk.outer(maximized), usable);
        assert_eq!(
            desk.outer(tiled).loc.y + desk.outer(tiled).size.h,
            usable.size.h,
            "the bottom-right quarter ends where the panel begins"
        );
        assert_eq!(
            desk.outer(floating),
            floating_area,
            "a floating window stays"
        );
    }

    #[test]
    fn a_new_style_keeps_floating_content_still_and_refits_maximized_windows() {
        let mut desk = Desk::new();
        let floating = desk.open();
        let content = desk.window(floating).content_area();
        let maximized = desk.open();
        desk.run(&action("maximize"));
        let taller = Metrics {
            titlebar_height: 40,
            ..FrameLook::test().metrics
        };
        desk.manager.set_output_areas(OutputAreas::new(
            OutputArea {
                look: FrameLook {
                    metrics: taller,
                    ..FrameLook::test()
                },
                ..output(0)
            },
            Vec::new(),
        ));
        desk.settle();
        assert_eq!(desk.window(floating).content_area(), content);
        assert_eq!(
            desk.window(floating).outer_area().size.h,
            content.size.h + 40 + 3 + 1 + 1,
            "the frame grew around it: titlebar, three lines, the handle and its line"
        );
        assert_eq!(desk.window(maximized).outer_area(), output(0).usable);
    }

    #[test]
    fn hiding_the_handle_shrinks_floating_frames_and_refits_maximized_windows() {
        let mut desk = Desk::new();
        let floating = desk.open();
        let content = desk.window(floating).content_area();
        let maximized = desk.open();
        desk.run(&action("maximize"));
        let mut settings = desk.config.settings.clone();
        settings.windows.frame.handle = false;
        desk.manager.apply_settings(&settings);
        desk.settle();
        assert_eq!(desk.window(floating).content_area(), content);
        assert_eq!(
            desk.outer(floating).size.h,
            content.size.h + 20 + 3,
            "titlebar and three lines, no handle"
        );
        assert_eq!(desk.outer(maximized), output(0).usable);
        assert_eq!(
            desk.window(maximized).content_area().size.h,
            1080 - 20 - 1,
            "the content takes the handle's room; maximized, only the titlebar and its line are \
             above it"
        );
    }

    #[test]
    fn a_maximized_window_has_no_borders_unless_the_settings_keep_them() {
        let mut desk = Desk::new();
        let id = desk.open();
        desk.run(&action("maximize"));
        let usable = output(0).usable;
        let content = desk.window(id).content_area();
        assert_eq!(
            (content.loc.x, content.size.w),
            (usable.loc.x, usable.size.w),
            "no side lines: the content spans the width"
        );
        assert_eq!(desk.outer(id), usable, "the frame still fills the area");
        let mut settings = desk.config.settings.clone();
        settings.windows.frame.hide_outer_borders_when_maximized = false;
        desk.manager.apply_settings(&settings);
        desk.settle();
        let content = desk.window(id).content_area();
        assert_eq!(
            (content.loc.x, content.size.w),
            (usable.loc.x + 1, usable.size.w - 2),
            "kept: a line down each side"
        );
        assert_eq!(desk.outer(id), usable);
    }

    #[test]
    fn only_a_window_maximized_along_both_axes_loses_its_borders() {
        let mut desk = Desk::new();
        let id = desk.open();
        desk.run(&action("maximize horizontal"));
        let usable = output(0).usable;
        let content = desk.window(id).content_area();
        assert_eq!(
            (content.loc.x, content.size.w),
            (usable.loc.x + 1, usable.size.w - 2),
            "still framed on its sides"
        );
    }

    #[test]
    fn sending_a_window_away_focuses_the_one_left_and_showing_it_again_refocuses() {
        let mut desk = Desk::new();
        let staying = desk.open();
        let leaving = desk.open();
        desk.run(&action("send-to-workspace 2"));
        assert_eq!(desk.shown(), [staying]);
        assert_eq!(desk.manager.focused(), Some(staying));
        desk.run(&action("workspace 2"));
        assert_eq!(desk.shown(), [leaving]);
        assert_eq!(desk.manager.focused(), Some(leaving));
    }

    #[test]
    fn taking_a_window_shows_its_new_workspace_with_it_focused() {
        let mut desk = Desk::new();
        desk.open();
        let taken = desk.open();
        desk.run(&action("take-to-workspace 3"));
        assert_eq!(desk.shown(), [taken]);
        assert_eq!(desk.manager.focused(), Some(taken));
    }

    #[test]
    fn removing_the_last_workspace_moves_its_windows_to_the_one_before() {
        let mut desk = Desk::new();
        let window = desk.open();
        desk.run(&action("take-to-workspace 4"));
        desk.run(&action("remove-last-workspace"));
        assert_eq!(
            desk.window(window).workspace(),
            Workspace::numbered(3.try_into().expect("3"))
        );
        assert_eq!(desk.shown(), [window], "and its workspace is shown");
    }

    #[test]
    fn showing_the_desktop_minimizes_every_window_and_again_restores_them() {
        let mut desk = Desk::new();
        let windows = [desk.open(), desk.open()];
        desk.run(&action("show-desktop"));
        assert_eq!(desk.shown(), []);
        assert_eq!(desk.manager.focused(), None);
        desk.run(&action("show-desktop"));
        assert_eq!(desk.shown().len(), windows.len());
    }

    #[test]
    fn showing_the_desktop_again_restores_only_what_it_hid_and_its_focus() {
        let mut desk = Desk::new();
        let [hidden_before, focused, other] = [desk.open(), desk.open(), desk.open()];
        desk.run_on(&action("minimize"), Some(hidden_before));
        desk.manager.focus(Some(focused));
        desk.run(&action("show-desktop"));
        desk.run(&action("workspace 2"));
        let elsewhere = desk.open();
        desk.run(&action("workspace 1"));
        desk.run(&action("show-desktop"));
        let shown = desk.shown();
        assert!(
            shown.contains(&focused) && shown.contains(&other),
            "{shown:?}"
        );
        assert!(!shown.contains(&hidden_before) && !shown.contains(&elsewhere));
        assert_eq!(desk.manager.focused(), Some(focused));
    }

    #[test]
    fn a_window_restored_by_hand_is_all_the_next_two_presses_move() {
        let mut desk = Desk::new();
        let [first, second] = [desk.open(), desk.open()];
        desk.run(&action("show-desktop"));
        desk.manager.activate(first);
        desk.run(&action("show-desktop"));
        assert_eq!(desk.shown(), []);
        desk.run(&action("show-desktop"));
        assert_eq!(desk.shown(), [first], "not {second:?}");
    }

    #[test]
    fn after_a_window_is_restored_and_minimized_again_nothing_is_put_back() {
        let mut desk = Desk::new();
        let [first, _second] = [desk.open(), desk.open()];
        desk.run(&action("show-desktop"));
        desk.manager.activate(first);
        desk.run_on(&action("minimize"), Some(first));
        desk.run(&action("show-desktop"));
        assert_eq!(desk.shown(), []);
    }

    #[test]
    fn a_sticky_window_is_shown_on_every_workspace_until_unstuck() {
        let mut desk = Desk::new();
        let window = desk.open();
        desk.run(&action("stick"));
        desk.run(&action("workspace 2"));
        assert_eq!(desk.shown(), [window]);
        desk.run_on(&action("stick"), Some(window));
        desk.run(&action("workspace 1"));
        assert!(
            desk.shown().is_empty(),
            "unstuck on workspace 2, it stays there"
        );
    }

    #[rstest]
    #[case::close("close", Ending::Close)]
    #[case::kill("kill", Ending::Kill)]
    fn ending_a_window_is_asked_of_its_client(#[case] text: &str, #[case] ending: Ending) {
        let mut desk = Desk::new();
        let window = desk.open();
        desk.run(&action(text));
        assert_eq!(desk.endings, [(window, ending)]);
        assert!(
            desk.manager.window(window).is_some(),
            "until the client closes it"
        );
    }

    #[rstest]
    #[case::maximize(ClientRequest::Maximize, true)]
    #[case::unmaximize_a_floating_window(ClientRequest::Unmaximize, false)]
    #[case::unfullscreen_a_floating_window(ClientRequest::Unfullscreen, false)]
    #[case::minimize(ClientRequest::Minimize, true)]
    fn a_client_request_changes_only_what_it_would_change(
        #[case] request: ClientRequest,
        #[case] is_honored: bool,
    ) {
        let mut desk = Desk::new();
        let window = desk.open();
        assert_eq!(desk.manager.honor(window, request), is_honored);
    }

    #[rstest]
    #[case::the_answer_is_kept(true, (640, 360))]
    #[case::an_earlier_commit_leaves_the_ask(false, (800, 600))]
    fn a_floating_window_is_asked_again_for_the_size_it_answered_with(
        #[case] answers_asked: bool,
        #[case] expected: (i32, i32),
    ) {
        let mut desk = Desk::new();
        let window = desk.open();
        desk.run(&action("resize-to 800 600"));
        let mut committed = desk.resized(window, (640, 360));
        committed.answers_asked = answers_asked;
        desk.commit(window, committed);
        assert_eq!(desk.asked_after_refocus(window), Some(expected.into()));
    }

    #[test]
    fn a_maximized_window_is_asked_again_for_its_area_whatever_it_answered() {
        let mut desk = Desk::new();
        let window = desk.open();
        desk.run(&action("maximize"));
        let area = desk.window(window).content_area().size;
        let mut committed = desk.resized(window, (640, 360));
        committed.answers_asked = true;
        desk.commit(window, committed);
        assert_eq!(desk.asked_after_refocus(window), Some(area));
    }

    #[test]
    fn resizing_to_less_than_the_client_accepts_asks_for_its_minimum() {
        let mut desk = Desk::new();
        let window = desk.manager.add_window(&desk.config.settings, &desk.ledger);
        let committed = CommittedState {
            title: "browser".to_owned(),
            app_id: "app".to_owned(),
            app_id_alternate: String::new(),
            tag: String::new(),
            tag_description: String::new(),
            icon: None,
            geometry: Rectangle::from_size((800, 600).into()),
            size_limits: SizeLimits::from_client((500, 83).into(), (0, 0).into()),
            is_self_decorated: false,
            answers_asked: false,
        };
        desk.commit(window, committed);
        desk.settle();
        desk.manager
            .run(&action("resize-to 500 60"), Some(window))
            .expect("the test asks for what can be done");
        let asked = desk
            .manager
            .window_mut(window)
            .expect("the window exists")
            .take_request()
            .and_then(|request| request.size);
        assert_eq!(asked, Some(Size::from((500, 83))), "not 500 by 60");
    }

    #[test]
    fn a_program_that_opens_maximized_is_floated_at_a_real_size_not_a_sliver() {
        // Brave asks to be maximized before it has drawn anything, so the
        // window remembers, as the size to return to, a frame round nothing.
        let mut desk = Desk::new();
        let window = desk.manager.add_window(&desk.config.settings, &desk.ledger);
        assert!(desk.manager.honor(window, ClientRequest::Maximize));
        let committed = CommittedState {
            title: "browser".to_owned(),
            app_id: "brave-browser".to_owned(),
            app_id_alternate: String::new(),
            tag: String::new(),
            tag_description: String::new(),
            icon: None,
            geometry: Rectangle::from_size((1918, 1000).into()),
            size_limits: SizeLimits::default(),
            is_self_decorated: false,
            answers_asked: false,
        };
        desk.commit(window, committed);
        desk.settle();
        assert!(desk.window(window).placement().is_fully_maximized());
        for drag in [
            WindowDrag::Move,
            WindowDrag::Resize {
                edges: ResizeEdges {
                    horizontal: HorizontalEdge::Right,
                    vertical: VerticalEdge::Bottom,
                },
            },
        ] {
            desk.manager.begin_drag(window, drag, (960.0, 40.0).into());
            // A maximized window is floated once the pointer has moved.
            desk.manager.follow_drag(window, (6, 6).into(), 0);
            // The size the client is asked to be: what the drag floats it at.
            let asked = desk
                .manager
                .window_mut(window)
                .expect("the window exists")
                .take_request()
                .and_then(|request| request.size)
                .expect("the client is asked for a size");
            assert!(
                asked.w >= 400 && asked.h >= 300,
                "{drag:?} floats it at a size a window can have: {asked:?}"
            );
            desk.manager.end_drag(window);
            // Back to maximized for the next kind of drag.
            desk.manager.honor(window, ClientRequest::Maximize);
        }
    }

    #[test]
    fn the_application_ids_of_vahts_dialogs_are_the_ones_the_dialogs_have() {
        use vaht_dialog::{CommandDialog, RunDialog, TitleDialog};
        assert_eq!(
            WindowManager::OWN_DIALOGS,
            [
                RunDialog::APP_ID,
                CommandDialog::APP_ID,
                TitleDialog::APP_ID
            ]
        );
    }

    #[test]
    fn vahts_dialogs_open_in_the_middle_of_the_output_without_a_rule_and_a_rule_overrides() {
        let middle = |area: Area| (area.loc.x + area.size.w / 2, area.loc.y + area.size.h / 2);
        let mut desk = Desk::new();
        for app_id in WindowManager::OWN_DIALOGS {
            let dialog = desk.open_app(app_id, (400, 60));
            let (x, y) = middle(desk.outer(dialog));
            assert!(
                (x - 960).abs() <= 1 && (y - 540).abs() <= 1,
                "{app_id} opens in the middle: {:?}",
                desk.outer(dialog)
            );
        }
        let other = desk.open_app("some-program", (400, 60));
        let (x, y) = middle(desk.outer(other));
        assert!(
            (x - 960).abs() > 1 || (y - 540).abs() > 1,
            "others are placed as usual"
        );
        // A rule places it where it says instead.
        let mut config = Config::built_in();
        config.rules = toml::from_str::<Rules>(
            "[[rule]]\nmatch = { app_id = \"vaht-run\" }\nposition = { anchor = \"top-left\" }\n",
        )
        .expect("the test's TOML is well-formed");
        let mut desk = Desk::with_config(config);
        let run = desk.open_app("vaht-run", (400, 60));
        assert_eq!(desk.outer(run).loc, Point::from((0, 0)));
    }

    #[test]
    fn rules_place_a_new_window_where_they_say() {
        let mut config = Config::built_in();
        config.rules = toml::from_str::<Rules>(
            "[[rule]]\nmatch = { app_id = \"steam\" }\nworkspace = 2\nsize = [800, 600]\n\
             position = { anchor = \"center\" }\n",
        )
        .expect("the test's TOML is well-formed");
        let mut desk = Desk::with_config(config);
        let other = desk.open();
        let steam = desk.open_app("steam", (300, 200));
        assert_eq!(desk.shown(), [other], "steam opened on workspace 2");
        assert_eq!(
            desk.manager.focused(),
            Some(other),
            "out of sight, it is not focused"
        );
        assert_eq!(
            desk.outer(steam),
            Rectangle::new((560, 240).into(), Size::from((800, 600))),
            "centered at the size the rule sets"
        );
    }

    #[test]
    fn a_window_has_blur_unless_a_rule_or_the_blur_action_turns_it_off() {
        let mut config = Config::built_in();
        config.rules =
            toml::from_str::<Rules>("[[rule]]\nmatch = { app_id = \"frosted\" }\nblur = false\n")
                .expect("the test's TOML is well-formed");
        let mut desk = Desk::with_config(config);
        let plain = desk.open();
        let frosted = desk.open_app("frosted", (300, 200));
        assert!(desk.window(plain).is_blur_allowed(), "on without a rule");
        assert!(!desk.window(frosted).is_blur_allowed(), "the rule's");
        desk.manager
            .run(&WindowManagerAction::Blur(StateChange::Toggle), Some(plain))
            .expect("the test asks for what can be done");
        assert!(
            !desk.window(plain).is_blur_allowed(),
            "the action turns it off"
        );
        desk.manager
            .run(&WindowManagerAction::Blur(StateChange::Toggle), Some(plain))
            .expect("the test asks for what can be done");
        assert!(desk.window(plain).is_blur_allowed(), "and on again");
    }

    #[test]
    fn rules_choose_the_output_frame_and_state_and_what_a_window_is_spared() {
        let mut config = Config::built_in();
        config.rules = toml::from_str::<Rules>(
            "[[rule]]\nmatch = { app_id = \"player\" }\noutput = \"RIGHT\"\n\
             frame = \"none\"\nshaded = true\nalpha = 128\nhidden_from_cycling = true\n\
             refuse_fullscreen = true\nhidden_from_window_list = true\n",
        )
        .expect("the test's TOML is well-formed");
        let mut desk = Desk::with_config(config);
        let right = OutputArea {
            whole: Rectangle::new((1920, 0).into(), (1920, 1080).into()),
            usable: Rectangle::new((1920, 0).into(), (1920, 1080).into()),
            look: FrameLook::test(),
        };
        desk.manager.set_output_areas(
            OutputAreas::new(output(0), vec![right])
                .named(vec!["LEFT".to_owned(), "RIGHT".to_owned()]),
        );
        let other = desk.open();
        let player = desk.open_app("player", (300, 200));
        let window = desk.window(player);
        assert!(
            right.whole.contains(desk.outer(player).loc),
            "on the output named"
        );
        assert!(!window.has_frame());
        assert!(window.state().is_shaded);
        assert!(window.is_exempt(Exemption::WindowList));
        assert!(
            (window.opacity(WindowAlpha {
                focused: 255,
                unfocused: 255
            }) - 128.0 / 255.0)
                .abs()
                < 0.01
        );
        assert!(
            !desk.manager.honor(player, ClientRequest::Fullscreen),
            "its program may not make it fullscreen"
        );
        desk.manager.focus(Some(other));
        desk.run(&action("next-window"));
        assert_eq!(desk.manager.focused(), Some(other), "cycling skips it");
    }

    #[test]
    fn a_moved_window_snaps_to_the_edge_it_comes_near() {
        let mut desk = Desk::new();
        let window = desk.open();
        desk.run(&action("move-to 100 100"));
        assert!(
            desk.manager
                .begin_drag(window, WindowDrag::Move, (150.0, 110.0).into())
        );
        desk.manager.follow_drag(window, (-95, 0).into(), 10);
        assert_eq!(
            desk.outer(window).loc,
            Point::from((0, 100)),
            "5 pixels away: snapped"
        );
        desk.manager.follow_drag(window, (-50, 0).into(), 10);
        assert_eq!(
            desk.outer(window).loc,
            Point::from((50, 100)),
            "out of reach"
        );
        desk.manager.end_drag(window);
    }

    /// A desk whose windows snap to the edges, the layout picker on.
    fn snapping_desk() -> Desk {
        let mut config = Config::built_in();
        config.settings.windows.snapping.enabled = true;
        config.settings.windows.snapping.layout_picker = true;
        Desk::with_config(config)
    }

    #[test]
    fn a_window_let_go_at_the_left_edge_takes_the_left_half_and_restores_back() {
        let mut desk = snapping_desk();
        let window = desk.open();
        desk.run(&action("move-to 100 100"));
        let before = desk.outer(window);
        assert!(
            desk.manager
                .begin_drag(window, WindowDrag::Move, (150.0, 110.0).into())
        );
        desk.manager.follow_drag(window, (-145, 300).into(), 0);
        desk.manager.follow_drag_pointer(window, (5, 410).into());
        let usable = output(0).usable;
        let left_half = Rectangle::new(usable.loc, (usable.size.w / 2, usable.size.h).into());
        assert_eq!(desk.manager.snap_preview(), Some((window, left_half)));
        desk.manager.end_drag(window);
        desk.settle();
        assert_eq!(desk.outer(window), left_half);
        assert_eq!(desk.manager.snap_preview(), None, "the preview goes");
        desk.run(&action("maximize"));
        desk.run(&action("maximize"));
        assert_eq!(desk.outer(window), before, "back where the move began");
    }

    #[test]
    fn the_top_edge_maximizes_and_the_picker_puts_the_window_on_a_cell() {
        let mut desk = snapping_desk();
        let window = desk.open();
        assert!(
            desk.manager
                .begin_drag(window, WindowDrag::Move, (150.0, 110.0).into())
        );
        desk.manager.follow_drag_pointer(window, (960, 2).into());
        assert_eq!(
            desk.manager.snap_preview().map(|(_, area)| area),
            Some(output(0).usable),
            "the top edge maximizes"
        );
        let shown = desk.manager.layout_picker().expect("the picker shows");
        let thumb = shown.picker.thumbs()[1];
        let right_cell = thumb.loc + Point::from((thumb.size.w * 3 / 4, thumb.size.h / 2));
        desk.manager.follow_drag_pointer(window, right_cell);
        let usable = output(0).usable;
        let right_half = Rectangle::new(
            (usable.loc.x + usable.size.w / 2, usable.loc.y).into(),
            (usable.size.w / 2, usable.size.h).into(),
        );
        assert_eq!(
            desk.manager.snap_preview().map(|(_, area)| area),
            Some(right_half),
            "the even split's right cell"
        );
        desk.manager.end_drag(window);
        desk.settle();
        assert_eq!(desk.outer(window), right_half);
    }

    #[test]
    fn the_top_edge_beside_the_picker_maximizes_without_showing_it() {
        let mut desk = snapping_desk();
        let window = desk.open();
        assert!(
            desk.manager
                .begin_drag(window, WindowDrag::Move, (150.0, 110.0).into())
        );
        desk.manager.follow_drag_pointer(window, (960, 2).into());
        let panel = desk
            .manager
            .layout_picker()
            .expect("the middle of the top edge shows the picker")
            .picker
            .panel();
        let right_of_it = panel.loc.x + panel.size.w;
        for x in [panel.loc.x - 1, right_of_it] {
            desk.manager.follow_drag_pointer(window, (x, 2).into());
            assert!(desk.manager.layout_picker().is_none(), "no picker at {x}");
            assert_eq!(
                desk.manager.snap_preview().map(|(_, area)| area),
                Some(output(0).usable),
                "the top edge maximizes at {x}"
            );
        }
        desk.manager
            .follow_drag_pointer(window, (right_of_it - 1, 2).into());
        assert!(
            desk.manager.layout_picker().is_some(),
            "it shows again above its panel"
        );
    }

    #[test]
    fn a_window_placed_while_being_moved_stays_where_it_was_placed() {
        let mut desk = Desk::new();
        let window = desk.open();
        assert!(
            desk.manager
                .begin_drag(window, WindowDrag::Move, (50.0, 10.0).into())
        );
        desk.run(&action("maximize"));
        desk.manager.follow_drag(window, (200, 150).into(), 0);
        assert_eq!(
            desk.outer(window),
            output(0).usable,
            "the drag no longer moves it"
        );
    }

    #[test]
    fn resizing_from_the_top_left_keeps_the_bottom_right_corner_still() {
        let mut desk = Desk::new();
        let window = desk.open();
        desk.run(&action("move-to 300 300"));
        let before = desk.window(window).content_area();
        let edges = ResizeEdges {
            horizontal: HorizontalEdge::Left,
            vertical: VerticalEdge::Top,
        };
        desk.manager
            .begin_drag(window, WindowDrag::Resize { edges }, (300.0, 300.0).into());
        desk.manager.follow_drag(window, (-40, -30).into(), 0);
        desk.settle();
        desk.manager.end_drag(window);
        desk.settle();
        let after = desk.window(window).content_area();
        assert_eq!(after.size, before.size + Size::from((40, 30)));
        assert_eq!(
            after.loc + after.size.to_point(),
            before.loc + before.size.to_point()
        );
    }

    #[test]
    fn a_resize_from_the_left_stays_anchored_when_the_client_commits_the_old_size_first() {
        // An X11 program commits again at its old size for changes of its
        // own (its title, say) before it takes the new size: the window must
        // not take that commit for the answer and stop holding its right edge.
        let mut desk = Desk::new();
        let window = desk.open();
        desk.run(&action("move-to 300 300"));
        let before = desk.window(window).content_area();
        let edges = ResizeEdges {
            horizontal: HorizontalEdge::Left,
            vertical: VerticalEdge::Bottom,
        };
        desk.manager
            .begin_drag(window, WindowDrag::Resize { edges }, (300.0, 300.0).into());
        desk.manager.follow_drag(window, (-40, 30).into(), 0);
        desk.manager.end_drag(window);
        let committing = |desk: &mut Desk, size: Size<i32, Logical>| {
            let mut committed = desk.committed[&window].clone();
            committed.geometry = Rectangle::from_size(size);
            desk.commit(window, committed);
        };
        committing(&mut desk, before.size);
        committing(&mut desk, before.size + Size::from((40, 30)));
        let after = desk.window(window).content_area();
        assert_eq!(after.size, before.size + Size::from((40, 30)));
        assert_eq!(
            after.loc.x + after.size.w,
            before.loc.x + before.size.w,
            "the right edge did not move: the window grew to the left"
        );
        assert_eq!(after.loc.y, before.loc.y, "the top did not move");
    }

    #[test]
    fn changes_between_settles_reach_the_client_as_one_request() {
        let mut desk = Desk::new();
        let window = desk.open();
        desk.manager
            .run(&action("maximize"), Some(window))
            .expect("the test asks for what can be done");
        desk.manager
            .run(&action("shade"), Some(window))
            .expect("the test asks for what can be done");
        desk.manager
            .run(&action("maximize vertical"), Some(window))
            .expect("the test asks for what can be done");
        let updates = desk.manager.take_client_updates();
        assert_eq!(updates.states.len(), 1);
        let (_, requested) = updates.states[0];
        assert_eq!(
            requested.placement,
            PlacementKind::Maximized(Axes::Horizontal)
        );
        assert!(requested.is_activated);
    }

    #[test]
    fn a_window_out_of_sight_cannot_take_focus() {
        let mut desk = Desk::new();
        let shown = desk.open();
        let hidden = desk.open();
        desk.run(&action("minimize"));
        desk.manager.focus(Some(hidden));
        assert_eq!(desk.manager.focused(), Some(shown));
        assert_eq!(
            desk.manager.run(&action("focus"), Some(hidden)),
            Err(NotDone::OutOfSight)
        );
        assert_eq!(desk.manager.run(&action("focus"), Some(shown)), Ok(()));
    }

    #[test]
    fn activating_a_window_shows_its_workspace_and_restores_it() {
        let mut desk = Desk::new();
        let window = desk.open();
        desk.run(&action("minimize"));
        desk.run(&action("workspace 2"));
        desk.run_on(&action("activate"), Some(window));
        assert_eq!(desk.shown(), [window]);
        assert_eq!(desk.manager.focused(), Some(window));
    }

    #[rstest]
    #[case::shade("shade")]
    #[case::stick("stick")]
    #[case::minimize("minimize")]
    #[case::fullscreen("fullscreen")]
    #[case::maximize("maximize")]
    #[case::maximize_one_way("maximize vertical")]
    #[case::blur("blur")]
    #[case::pseudo_transparent("pseudo-transparent")]
    fn a_state_set_twice_stays_as_it_was_set(#[case] name: &str) {
        let mut desk = Desk::new();
        let window = desk.open();
        let states = |desk: &Desk| {
            let window = desk.manager.window(window).expect("the window is open");
            (
                window.state(),
                window.placement().kind(),
                window.is_blur_allowed(),
                window.is_pseudo_transparent(),
            )
        };
        let set = |desk: &mut Desk, to: &str| {
            desk.run_on(&action(&format!("{name} {to}")), Some(window));
            states(desk)
        };
        let off = set(&mut desk, "off");
        let on = set(&mut desk, "on");
        assert_ne!(off, on);
        assert_eq!(set(&mut desk, "on"), on);
        assert_eq!(set(&mut desk, "off"), off);
        assert_eq!(set(&mut desk, "off"), off);
    }

    /// One thing that can happen to a desk.
    #[derive(Debug, Clone)]
    enum Event {
        /// A client opens a window with content of this size.
        Open(i32, i32),
        /// The client of the window at this position among the windows
        /// closes it.
        Close(usize),
        /// A binding runs an action on the window at this position, or the
        /// focused one.
        Run(WindowManagerAction, Option<usize>),
        /// The client of the window at this position asks something.
        Ask(usize, ClientRequest),
        /// The user lets go of the modifiers.
        ReleaseModifiers,
        /// A panel this tall appears at the bottom, or goes for 0.
        Panel(i32),
        /// The user drags the window at this position by this much.
        Drag(usize, WindowDrag, i32, i32),
    }

    /// The window-management actions a random desk runs.
    fn actions() -> Vec<WindowManagerAction> {
        [
            "close",
            "raise",
            "lower",
            "focus",
            "maximize",
            "maximize horizontal",
            "fullscreen",
            "minimize",
            "shade",
            "stick",
            "snap-step left",
            "snap-step right",
            "snap-step up",
            "snap-step down",
            "tile 0 0 500 1000",
            "move 30 -20",
            "move-to 50 60",
            "resize 25 -40",
            "resize-to 640 480",
            "workspace next",
            "workspace last",
            "workspace 3",
            "send-to-workspace 2",
            "take-to-workspace previous",
            "add-workspace",
            "remove-last-workspace",
            "next-window",
            "previous-window",
            "show-desktop",
        ]
        .into_iter()
        .map(action)
        .collect()
    }

    /// Any event.
    fn event() -> impl Strategy<Value = Event> {
        let edges = ResizeEdges {
            horizontal: HorizontalEdge::Right,
            vertical: VerticalEdge::Bottom,
        };
        prop_oneof![
            3 => (50..1500_i32, 50..900_i32).prop_map(|(width, height)| Event::Open(width, height)),
            1 => any::<usize>().prop_map(Event::Close),
            8 => (proptest::sample::select(actions()), proptest::option::of(any::<usize>()))
                .prop_map(|(action, window)| Event::Run(action, window)),
            2 => (any::<usize>(), proptest::sample::select(vec![
                ClientRequest::Maximize,
                ClientRequest::Unmaximize,
                ClientRequest::Fullscreen,
                ClientRequest::Unfullscreen,
                ClientRequest::Minimize,
            ]))
                .prop_map(|(window, request)| Event::Ask(window, request)),
            2 => Just(Event::ReleaseModifiers),
            1 => prop_oneof![Just(0), Just(30), Just(200)].prop_map(Event::Panel),
            2 => (
                any::<usize>(),
                proptest::sample::select(vec![WindowDrag::Move, WindowDrag::Resize { edges }]),
                -300..300_i32,
                -300..300_i32,
            )
                .prop_map(|(window, drag, x, y)| Event::Drag(window, drag, x, y)),
        ]
    }

    impl Desk {
        /// Returns the window at `position` among the windows, top first.
        fn nth(&self, position: usize) -> Option<WindowId> {
            let windows: Vec<WindowId> = self.manager.windows_top_down().map(Window::id).collect();
            (!windows.is_empty()).then(|| windows[position % windows.len()])
        }

        /// Lets `event` happen.
        fn apply(&mut self, event: &Event) {
            match event {
                Event::Open(width, height) => {
                    self.open_app("app", (*width, *height));
                }
                Event::Close(position) => {
                    if let Some(window) = self.nth(*position) {
                        self.close(window);
                    }
                }
                Event::Run(action, position) => {
                    let window =
                        position.map_or(self.manager.focused(), |position| self.nth(position));
                    // Any action at any time: some have nothing to do.
                    drop(self.manager.run(action, window));
                    self.settle();
                }
                Event::Ask(position, request) => {
                    if let Some(window) = self.nth(*position) {
                        self.manager.honor(window, *request);
                    }
                }
                Event::ReleaseModifiers => self.manager.modifiers_released(),
                Event::Panel(height) => self.manager.set_output_areas(only(*height)),
                Event::Drag(position, drag, x, y) => {
                    if let Some(window) = self.nth(*position) {
                        let pointer = self.outer(window).loc.to_f64() + Point::from((5.0, 5.0));
                        self.manager.begin_drag(window, *drag, pointer);
                        self.manager.follow_drag(window, (*x, *y).into(), 10);
                        self.settle();
                        self.manager.end_drag(window);
                    }
                }
            }
            self.settle();
        }

        /// Panics unless every invariant of the window manager holds.
        fn check(&self) {
            let manager = &self.manager;
            let current = manager.workspaces.current();
            if let Some(focused) = manager.focused() {
                let window = manager.window(focused).expect("the focused window exists");
                assert!(window.is_shown_on(current), "the focused window is shown");
            }
            assert_eq!(
                manager.windows_top_down().count(),
                manager.window_count(),
                "every window is stacked once"
            );
            assert!(manager.workspaces.contains(current));
            let usable = manager.areas().primary().usable;
            for window in manager.windows_top_down() {
                assert!(
                    manager.workspaces.contains(window.workspace()),
                    "its workspace exists"
                );
                if !window.is_placed() {
                    continue;
                }
                match window.placement() {
                    Placement::Maximized {
                        axes: Axes::Both, ..
                    }
                    | Placement::Tiled { .. } => {
                        let outer = window.outer_area();
                        assert!(
                            usable.contains_rect(outer),
                            "{outer:?} lies within the usable {usable:?}"
                        );
                    }
                    Placement::Fullscreen { .. } => {
                        assert_eq!(window.content_area(), manager.areas().primary().whole);
                    }
                    Placement::Floating | Placement::Maximized { .. } => {}
                }
            }
        }
    }

    proptest! {
        #![proptest_config(ProptestConfig::with_cases(256))]

        #[test]
        fn every_invariant_holds_whatever_happens(
            events in proptest::collection::vec(event(), 1..60),
        ) {
            let mut desk = Desk::new();
            for event in &events {
                desk.apply(event);
                desk.check();
            }
        }
    }

    /// An output of `whole`, all of it usable.
    fn whole_output(whole: Area) -> OutputArea {
        OutputArea {
            whole,
            usable: whole,
            look: FrameLook::test(),
        }
    }

    /// Outputs of the connectors and areas `list`, the first the primary.
    fn named_outputs(list: &[(&str, Area)]) -> OutputAreas {
        let areas = list.iter().map(|(_, whole)| whole_output(*whole));
        let names = list.iter().map(|(name, _)| (*name).to_owned()).collect();
        let mut areas = areas;
        let primary = areas.next().expect("an output");
        OutputAreas::new(primary, areas.collect()).named(names)
    }

    /// A 1920 × 1080 area at `x`.
    fn screen(x: i32) -> Area {
        Rectangle::new((x, 0).into(), (1920, 1080).into())
    }

    /// A desk with a window at `(x, y)` among the outputs `list`.
    fn desk_with_window_at(list: &[(&str, Area)], (x, y): (i32, i32)) -> (Desk, WindowId) {
        let mut desk = Desk::new();
        desk.manager.set_output_areas(named_outputs(list));
        let window = desk.open();
        desk.run(&action(&format!("move-to {x} {y}")));
        (desk, window)
    }

    #[test]
    fn a_floating_window_stays_still_on_its_output_when_the_layout_shifts() {
        let (mut desk, window) = desk_with_window_at(&[("A", screen(0))], (100, 200));
        // An output appears to its left: the first one's corner is now 1920.
        let left = Rectangle::new((0, 0).into(), (1280, 1024).into());
        desk.manager
            .set_output_areas(named_outputs(&[("A", screen(1920)), ("B", left)]));
        assert_eq!(desk.outer(window).loc, Point::from((2020, 200)));
        assert!(desk.window(window).home().is_none(), "nothing left");
    }

    #[test]
    fn a_window_is_pulled_inside_an_output_that_shrinks() {
        let (mut desk, window) = desk_with_window_at(&[("A", screen(0))], (1500, 900));
        let smaller = Rectangle::new((0, 0).into(), (1280, 720).into());
        desk.manager
            .set_output_areas(named_outputs(&[("A", smaller)]));
        assert!(
            smaller.contains_rect(desk.outer(window)),
            "inside the smaller output: {:?}",
            desk.outer(window)
        );
    }

    #[test]
    fn a_window_on_an_output_that_leaves_goes_to_the_nearest_one_in_proportion() {
        let right = Rectangle::new((1920, 0).into(), (1920, 1080).into());
        let far = Rectangle::new((6000, 0).into(), (1920, 1080).into());
        let (mut desk, window) =
            desk_with_window_at(&[("FAR", far), ("A", screen(0)), ("B", right)], (2400, 300));
        // B leaves: A touches it and the primary, FAR, is a long way off.
        desk.manager
            .set_output_areas(named_outputs(&[("FAR", far), ("A", screen(0))]));
        assert!(screen(0).contains_rect(desk.outer(window)), "on A, not FAR");
        let home = desk.window(window).home().expect("it remembers B");
        assert_eq!(home.connector, "B");
        assert_eq!(home.offset, Point::from((480, 300)));
    }

    #[test]
    fn a_window_goes_home_when_its_output_comes_back_unless_it_was_placed_since() {
        let right = Rectangle::new((1920, 0).into(), (1920, 1080).into());
        let (mut desk, window) =
            desk_with_window_at(&[("A", screen(0)), ("B", right)], (2400, 300));
        let other = desk.open();
        desk.run(&action("move-to 2500 500"));
        desk.manager
            .set_output_areas(named_outputs(&[("A", screen(0))]));
        // The person moves one of them, the other is left.
        desk.manager
            .run(&action("move-to 50 60"), Some(other))
            .expect("the test asks for what can be done");
        desk.manager
            .set_output_areas(named_outputs(&[("A", screen(0)), ("B", right)]));
        assert_eq!(desk.outer(window).loc, Point::from((2400, 300)), "home");
        assert_eq!(desk.outer(other).loc, Point::from((50, 60)), "placed");
        assert!(desk.window(window).home().is_none(), "home once, then none");
    }

    #[test]
    fn a_maximized_window_leaves_and_returns_maximized() {
        let right = Rectangle::new((1920, 0).into(), (1280, 1024).into());
        let (mut desk, window) =
            desk_with_window_at(&[("A", screen(0)), ("B", right)], (2000, 100));
        desk.run(&action("maximize"));
        assert_eq!(desk.outer(window), right);
        desk.manager
            .set_output_areas(named_outputs(&[("A", screen(0))]));
        desk.settle();
        assert_eq!(desk.outer(window), screen(0), "maximized on A");
        desk.manager
            .set_output_areas(named_outputs(&[("A", screen(0)), ("B", right)]));
        desk.settle();
        assert_eq!(desk.outer(window), right, "maximized on B again");
        assert!(desk.window(window).placement().is_fully_maximized());
    }

    #[test]
    fn a_window_keeps_its_first_home_through_further_moves() {
        let mid = Rectangle::new((1920, 0).into(), (1920, 1080).into());
        let last = Rectangle::new((3840, 0).into(), (1920, 1080).into());
        let (mut desk, window) =
            desk_with_window_at(&[("C", last), ("A", screen(0)), ("B", mid)], (100, 100));
        desk.manager
            .set_output_areas(named_outputs(&[("C", last), ("B", mid)]));
        assert!(mid.contains_rect(desk.outer(window)), "nearest is B");
        desk.manager.set_output_areas(named_outputs(&[("C", last)]));
        assert!(last.contains_rect(desk.outer(window)), "then C");
        desk.manager
            .set_output_areas(named_outputs(&[("C", last), ("A", screen(0))]));
        assert_eq!(desk.outer(window).loc, Point::from((100, 100)), "home on A");
    }

    #[test]
    fn a_window_whose_program_placed_it_otherwise_is_left_as_it_is_when_its_output_returns() {
        let right = Rectangle::new((1920, 0).into(), (1280, 1024).into());
        let (mut desk, window) =
            desk_with_window_at(&[("A", screen(0)), ("B", right)], (2000, 100));
        desk.manager
            .set_output_areas(named_outputs(&[("A", screen(0))]));
        assert!(desk.manager.honor(window, ClientRequest::Fullscreen));
        desk.settle();
        desk.manager
            .set_output_areas(named_outputs(&[("A", screen(0)), ("B", right)]));
        desk.settle();
        assert!(desk.window(window).placement().is_fullscreen());
        assert_eq!(desk.outer(window), screen(0), "still on A, fullscreen");
        assert!(desk.window(window).home().is_none());
    }

    #[test]
    fn a_window_returns_inside_an_output_that_comes_back_smaller() {
        let right = Rectangle::new((1920, 0).into(), (1920, 1080).into());
        let (mut desk, window) =
            desk_with_window_at(&[("A", screen(0)), ("B", right)], (3000, 800));
        desk.manager
            .set_output_areas(named_outputs(&[("A", screen(0))]));
        let smaller = Rectangle::new((1920, 0).into(), (1280, 720).into());
        desk.manager
            .set_output_areas(named_outputs(&[("A", screen(0)), ("B", smaller)]));
        assert!(
            smaller.contains_rect(desk.outer(window)),
            "{:?}",
            desk.outer(window)
        );
    }

    #[test]
    fn a_change_that_only_moves_panels_neither_moves_windows_nor_ends_a_home() {
        let right = Rectangle::new((1920, 0).into(), (1920, 1080).into());
        let (mut desk, window) =
            desk_with_window_at(&[("A", screen(0)), ("B", right)], (2400, 300));
        desk.manager
            .set_output_areas(named_outputs(&[("A", screen(0))]));
        let before = desk.outer(window);
        let with_panel = OutputAreas::new(
            OutputArea {
                usable: Rectangle::new((0, 0).into(), (1920, 1040).into()),
                ..whole_output(screen(0))
            },
            Vec::new(),
        )
        .named(vec!["A".to_owned()]);
        desk.manager.set_output_areas(with_panel);
        assert_eq!(desk.outer(window), before);
        assert_eq!(
            desk.window(window)
                .home()
                .map(|home| home.connector.as_str()),
            Some("B")
        );
    }

    #[test]
    fn dragging_a_window_ends_its_home_but_a_drag_that_goes_nowhere_does_not() {
        let right = Rectangle::new((1920, 0).into(), (1920, 1080).into());
        let (mut desk, window) =
            desk_with_window_at(&[("A", screen(0)), ("B", right)], (2400, 300));
        desk.manager
            .set_output_areas(named_outputs(&[("A", screen(0))]));
        let start = desk.outer(window).loc.to_f64();
        desk.manager.begin_drag(window, WindowDrag::Move, start);
        desk.manager.follow_drag(window, (0, 0).into(), 0);
        assert!(desk.window(window).home().is_some(), "not moved yet");
        desk.manager.follow_drag(window, (-20, 0).into(), 0);
        assert!(desk.window(window).home().is_none(), "moved by the person");
    }
}
