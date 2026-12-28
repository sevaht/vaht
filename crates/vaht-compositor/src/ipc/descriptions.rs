//! How what vaht manages is described for IPC.

use smithay::output::Mode;
use smithay::utils::{Logical, Point, Rectangle};
use smithay::wayland::foreign_toplevel_list::ForeignToplevelHandle;
use smithay::xwayland::X11Surface;
use vaht_ipc::{
    AreaDescription, ModeDescription, OutputDescription, OutputTransform, SessionStatus,
    TrayItemDescription, WindowDescription, WindowPlacement, WorkspaceDescription,
};

use crate::Compositor;
use crate::WindowId;
use crate::backend::Backend;
use crate::config::{KeyModeSwitch, SmithayTransform};
use crate::outputs::Outputs;
use crate::toplevels::Toplevel;
use crate::window_manager::{Axes, PlacementKind, Window};

impl Compositor {
    /// Describes each window for IPC, topmost first.
    pub(super) fn window_infos(&self) -> Vec<WindowDescription> {
        let focused = self.window_manager.focused();
        self.window_manager
            .windows_top_down()
            .map(|window| {
                let state = window.state();
                let toplevel = self.toplevels.get(window.id());
                WindowDescription {
                    id: window.id().get(),
                    toplevel_identifier: self
                        .toplevel_list
                        .handle(window.id())
                        .map(ForeignToplevelHandle::identifier),
                    x11_window: toplevel.and_then(Toplevel::x11).map(X11Surface::window_id),
                    title: window.title().to_owned(),
                    app_id: window.app_id().to_owned(),
                    tag: Some(window.tag().to_owned()).filter(|tag| !tag.is_empty()),
                    description: Some(window.tag_description().to_owned())
                        .filter(|description| !description.is_empty()),
                    workspace: (!state.is_sticky).then(|| window.workspace().number().get()),
                    is_focused: focused == Some(window.id()),
                    output: self
                        .window_manager
                        .connector_of(Some(window.id()), Point::default())
                        .map(str::to_owned),
                    area: area_info(window.outer_area()),
                    content_area: area_info(window.content_area()),
                    placement: placement_info(window.placement().kind()),
                    layer: self
                        .window_manager
                        .layer_of(window.id())
                        .unwrap_or_default()
                        .name()
                        .to_owned(),
                    alpha: self.window_manager.alpha(window),
                    pid: toplevel.and_then(|toplevel| toplevel.program(&self.display_handle)),
                    is_x11: toplevel.is_some_and(|toplevel| toplevel.x11().is_some()),
                    is_minimized: state.is_minimized,
                    is_shaded: state.is_shaded,
                    is_unresponsive: window.is_unresponsive(),
                    wants_attention: state.attention.is_some(),
                    parent: window.parent().map(WindowId::get),
                }
            })
            .collect()
    }

    /// Describes each workspace for IPC, in order.
    pub(super) fn workspace_infos(&self) -> Vec<WorkspaceDescription> {
        let current = self.window_manager.current_workspace();
        self.window_manager
            .workspaces()
            .map(|(workspace, name)| {
                let windows: Vec<&Window> = self
                    .window_manager
                    .windows_top_down()
                    .filter(|window| !window.state().is_sticky && window.workspace() == workspace)
                    .collect();
                WorkspaceDescription {
                    number: workspace.number().get(),
                    name: name.to_owned(),
                    is_current: workspace == current,
                    window_count: windows.len(),
                    wants_attention: windows
                        .iter()
                        .any(|window| window.state().attention.is_some()),
                    last_focused_window: self
                        .window_manager
                        .last_focused_among(
                            &windows.iter().map(|window| window.id()).collect::<Vec<_>>(),
                        )
                        .map(WindowId::get),
                }
            })
            .collect()
    }

    /// Describes the session for IPC.
    pub(super) fn session_status(&mut self) -> SessionStatus {
        let keyboard = self
            .seat
            .get_keyboard()
            .expect("the seat gets a keyboard at startup");
        let modifiers = keyboard.modifier_state();
        let keyboard_layout = keyboard.with_xkb_state(self, |context| {
            let xkb = context.xkb().lock().expect("nothing panics holding it");
            xkb.layout_name(xkb.active_layout()).to_owned()
        });
        SessionStatus {
            key_mode: self
                .input
                .key_mode()
                .map_or(KeyModeSwitch::DEFAULT, |mode| mode.name.as_str())
                .to_owned(),
            keyboard_layout,
            is_caps_lock_on: modifiers.caps_lock,
            is_num_lock_on: modifiers.num_lock,
            is_locked: self.session_lock.is_locked(),
            is_lid_closed: self.outputs.is_lid_closed(),
        }
    }

    /// Describes each of the tray's items for IPC, from the left.
    pub(super) fn tray_item_infos(&self) -> Vec<TrayItemDescription> {
        (1..)
            .zip(self.taskbars.tray_items())
            .map(|(number, item)| TrayItemDescription {
                number,
                id: item.id.clone(),
                title: item.title.clone(),
                tooltip: item.tooltip.clone(),
                pid: item.pid,
                has_menu: item.menu.is_some(),
                wants_attention: item.wants_attention,
            })
            .collect()
    }
}

/// Describes `area` for IPC.
pub(super) const fn area_info(area: Rectangle<i32, Logical>) -> AreaDescription {
    AreaDescription {
        x: area.loc.x,
        y: area.loc.y,
        width: area.size.w,
        height: area.size.h,
    }
}

/// Returns `placement` as IPC names it.
const fn placement_info(placement: PlacementKind) -> WindowPlacement {
    match placement {
        PlacementKind::Floating => WindowPlacement::Floating,
        PlacementKind::Maximized(Axes::Both) => WindowPlacement::Maximized,
        PlacementKind::Maximized(Axes::Horizontal) => WindowPlacement::MaximizedHorizontally,
        PlacementKind::Maximized(Axes::Vertical) => WindowPlacement::MaximizedVertically,
        PlacementKind::Tiled => WindowPlacement::Tiled,
        PlacementKind::Fullscreen => WindowPlacement::Fullscreen,
    }
}

/// Describes `mode` for IPC.
fn mode_info(mode: Mode) -> ModeDescription {
    ModeDescription {
        width: mode.size.w,
        height: mode.size.h,
        refresh_millihertz: mode.refresh,
    }
}

/// Describes each of `outputs`, on or off, for IPC.
pub(super) fn output_infos(outputs: &Outputs, backend: &Backend) -> Vec<OutputDescription> {
    outputs
        .connected()
        .map(|output| {
            let identity = Outputs::identity(output);
            let is_enabled = outputs.iter().any(|on| on == output);
            let location = output.current_location();
            OutputDescription {
                connector: identity.connector,
                make: identity.make,
                model: identity.model,
                serial: identity.serial,
                is_enabled,
                is_primary: output == outputs.primary(),
                mode: output.current_mode().filter(|_| is_enabled).map(mode_info),
                position: [location.x, location.y],
                modes: output.modes().into_iter().map(mode_info).collect(),
                preferred_mode: output.preferred_mode().map(mode_info),
                transform: OutputTransform::from_smithay(output.current_transform()),
                scale: output.current_scale().fractional_scale(),
                vrr: outputs.vrr_of(output),
                hdr: outputs.hdr_of(output).is_some(),
                is_scanned_out: is_enabled && backend.is_scanned_out(output),
            }
        })
        .collect()
}
