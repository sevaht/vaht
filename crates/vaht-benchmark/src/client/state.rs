//! What the client knows and has, and how it answers the compositor's events.

use std::time::Duration;

use anyhow::Context as _;
use nix::time::{ClockId, clock_gettime};
use smithay_client_toolkit::compositor::{CompositorHandler, CompositorState, FrameCallbackData};
use smithay_client_toolkit::dispatch2::Dispatch2;
use smithay_client_toolkit::dmabuf::{DmabufFeedback, DmabufHandler, DmabufState};
use smithay_client_toolkit::output::{OutputHandler, OutputState};
use smithay_client_toolkit::reexports::client::globals::GlobalList;
use smithay_client_toolkit::reexports::client::protocol::{wl_buffer, wl_output, wl_surface};
use smithay_client_toolkit::reexports::client::{Connection, QueueHandle};
use smithay_client_toolkit::reexports::protocols::wp::linux_dmabuf::zv1::client::{
    zwp_linux_buffer_params_v1::ZwpLinuxBufferParamsV1,
    zwp_linux_dmabuf_feedback_v1::ZwpLinuxDmabufFeedbackV1,
};
use smithay_client_toolkit::reexports::protocols::wp::presentation_time::client::{
    wp_presentation::{self, WpPresentation},
    wp_presentation_feedback::{self, WpPresentationFeedback},
};
use smithay_client_toolkit::registry::{ProvidesRegistryState, RegistryState};
use smithay_client_toolkit::shell::WaylandSurface as _;
use smithay_client_toolkit::shell::xdg::XdgShell;
use smithay_client_toolkit::shell::xdg::window::{
    Window, WindowConfigure, WindowDecorations, WindowHandler,
};
use smithay_client_toolkit::shm::slot::SlotPool;
use smithay_client_toolkit::shm::{Shm, ShmHandler};
use smithay_client_toolkit::{delegate_dispatch2, delegate_registry, registry_handlers};

use super::buffers::{BufferFactory, BufferSource, Buffers, GpuAllocator};
use super::{BufferKind, Client, ShownOutput, WindowKind};
use crate::frames::{FrameLog, ShownFrame};
use crate::output_mode::Mode;
use crate::placement::WindowPlace;
use crate::size::Size;

/// What the client knows and has.
#[derive(Debug)]
pub(super) struct ClientState {
    /// The protocols the compositor offers.
    registry: RegistryState,
    /// The outputs.
    outputs: OutputState,
    /// Makes surfaces.
    compositor: CompositorState,
    /// Makes windows.
    xdg_shell: XdgShell,
    /// Shares memory.
    shm: Shm,
    /// What the compositor's GPU is, once it said.
    gpu: Option<DmabufFeedback>,
    /// Tells when frames showed.
    presentation: WpPresentation,
    /// The clock it tells it by.
    clock: ClockId,
    /// Makes the windows' buffers.
    buffers: BufferFactory,
    /// The windows.
    windows: Vec<LoadWindow>,
}

/// A window of the client.
#[derive(Debug)]
struct LoadWindow {
    /// The window.
    window: Window,
    /// What it covers.
    kind: WindowKind,
    /// The size it draws at, once told it may.
    size: Option<Size>,
    /// Its buffers.
    buffers: Buffers,
    /// Whether it draws a frame each time it may.
    is_animated: bool,
    /// Whether it may draw a frame that it has not drawn yet.
    is_due: bool,
    /// Whether a frame of it has shown.
    has_shown: bool,
    /// When the frames that are counted start.
    counted_from: Duration,
    /// The frames shown.
    frames: FrameLog,
}

/// Has the compositor say when a frame showed.
#[derive(Debug)]
struct FrameTicket {
    /// The surface it is of.
    surface: wl_surface::WlSurface,
    /// When it was handed over.
    committed: Duration,
}

/// Hears which clock the compositor tells times by.
#[derive(Debug)]
struct ClockEvents;

impl ClientState {
    /// The memory to start with, for one buffer; it grows.
    const POOL_SIZE: usize = 1 << 20;

    /// Binds the protocols the client uses.
    ///
    /// # Errors
    ///
    /// Returns an error if the compositor lacks one.
    pub(super) fn bind(globals: &GlobalList, handle: &QueueHandle<Self>) -> anyhow::Result<Self> {
        let shm = Shm::bind(globals, handle).context("the compositor shares no memory")?;
        let pool = SlotPool::new(Self::POOL_SIZE, &shm).context("could not share memory")?;
        let dmabuf = DmabufState::new(globals, handle);
        // One that cannot is measured with shared memory, which its results say.
        let _asked = dmabuf.get_default_feedback(handle);
        Ok(Self {
            registry: RegistryState::new(globals),
            outputs: OutputState::new(globals, handle),
            compositor: CompositorState::bind(globals, handle)
                .context("the compositor makes no surfaces")?,
            xdg_shell: XdgShell::bind(globals, handle).context("the compositor has no windows")?,
            shm,
            gpu: None,
            presentation: globals
                .bind(handle, 1..=1, ClockEvents)
                .context("the compositor does not tell when frames show")?,
            clock: ClockId::CLOCK_MONOTONIC,
            buffers: BufferFactory {
                source: BufferSource::Shared(pool),
                dmabuf,
            },
            windows: Vec::new(),
        })
    }

    /// Has windows draw in the GPU's memory if the compositor takes that.
    ///
    /// Where it does not, or the GPU makes no such buffers, they stay in shared
    /// memory, which the report tells.
    pub(super) fn choose_buffers(&mut self) {
        let allocator = match &self.gpu {
            Some(feedback) => GpuAllocator::from_feedback(feedback),
            None => GpuAllocator::from_formats(self.buffers.dmabuf.modifiers()),
        };
        if let Ok(allocator) = allocator {
            self.buffers.source = BufferSource::Gpu(allocator);
        }
    }

    /// Returns where the windows' buffers are.
    pub(super) const fn buffer_kind(&self) -> BufferKind {
        match self.buffers.source {
            BufferSource::Gpu(_) => BufferKind::Gpu,
            BufferSource::Shared(_) => BufferKind::Shared,
        }
    }

    /// Returns the outputs that are on.
    pub(super) fn shown_outputs(&self) -> Vec<ShownOutput> {
        self.outputs
            .outputs()
            .filter_map(|output| self.outputs.info(&output))
            .filter_map(|info| {
                let mode = info.modes.iter().find(|mode| mode.current)?;
                Some(ShownOutput {
                    name: info.name.clone().unwrap_or(info.model),
                    mode: mode_of(mode)?,
                })
            })
            .collect()
    }

    /// Returns the modes the output `name` says it has.
    pub(super) fn modes_of(&self, name: &str) -> Vec<Mode> {
        self.outputs
            .outputs()
            .filter_map(|output| self.outputs.info(&output))
            .filter(|info| info.name.as_deref() == Some(name))
            .flat_map(|info| info.modes)
            .filter_map(|mode| mode_of(&mode))
            .collect()
    }

    /// Opens a window, which draws once the compositor says it may.
    pub(super) fn open_window(
        &mut self,
        handle: &QueueHandle<Self>,
        application_id: &str,
        kind: WindowKind,
    ) {
        let surface = self.compositor.create_surface(handle);
        let window =
            self.xdg_shell
                .create_window(surface, WindowDecorations::RequestServer, handle);
        window.set_title(WindowPlace::title(self.windows.len() + 1));
        window.set_app_id(application_id);
        if kind == WindowKind::Fullscreen {
            window.set_fullscreen(None);
        }
        window.commit();
        self.windows.push(LoadWindow {
            window,
            kind,
            size: None,
            buffers: Buffers::default(),
            is_animated: false,
            is_due: false,
            has_shown: false,
            counted_from: Duration::ZERO,
            frames: FrameLog::default(),
        });
    }

    /// Closes every window.
    pub(super) fn close_windows(&mut self) {
        self.windows.clear();
    }

    /// Returns whether every window has shown a frame.
    pub(super) fn have_all_shown(&self) -> bool {
        self.unshown_count() == 0
    }

    /// Returns how many windows have shown no frame.
    pub(super) fn unshown_count(&self) -> usize {
        self.windows
            .iter()
            .filter(|window| !window.has_shown)
            .count()
    }

    /// Has every window draw a frame, and one each time it may from then on.
    pub(super) fn animate(&mut self) {
        for window in &mut self.windows {
            window.is_animated = true;
            window.is_due = true;
        }
    }

    /// Forgets the frames shown, and those on their way.
    pub(super) fn forget_frames(&mut self) {
        let now = self.now();
        for window in &mut self.windows {
            window.frames = FrameLog::default();
            window.counted_from = now;
        }
    }

    /// Returns each window's frames.
    pub(super) fn frame_logs(&self) -> impl Iterator<Item = &FrameLog> {
        self.windows.iter().map(|window| &window.frames)
    }

    /// Draws the windows that may draw and have not, where a buffer is free.
    ///
    /// # Errors
    ///
    /// Returns an error if a window's buffer cannot be made.
    pub(super) fn draw_waiting(&mut self, handle: &QueueHandle<Self>) -> anyhow::Result<()> {
        let committed = self.now();
        for load in &mut self.windows {
            let (true, Some(size)) = (load.is_due, load.size) else {
                continue;
            };
            let surface = load.window.wl_surface();
            let is_attached = load
                .buffers
                .attach_free(surface, size, &mut self.buffers, handle)?;
            if !is_attached {
                // Tried again when the compositor lets go of one.
                continue;
            }
            load.is_due = false;
            surface.damage_buffer(0, 0, i32::MAX, i32::MAX);
            if load.is_animated || load.kind == WindowKind::Fullscreen {
                surface.frame(handle, FrameCallbackData(surface.clone()));
            }
            self.presentation.feedback(
                surface,
                handle,
                FrameTicket {
                    surface: surface.clone(),
                    committed,
                },
            );
            surface.commit();
        }
        Ok(())
    }

    /// Returns the time by the clock the compositor tells times by.
    ///
    /// # Panics
    ///
    /// Panics if the compositor names a clock the system has not.
    fn now(&self) -> Duration {
        clock_gettime(self.clock)
            .expect("the compositor tells times by a clock of the system")
            .into()
    }

    /// Returns the window whose surface is `surface`, unless it was closed.
    fn window_of(&mut self, surface: &wl_surface::WlSurface) -> Option<&mut LoadWindow> {
        self.windows
            .iter_mut()
            .find(|window| window.window.wl_surface() == surface)
    }
}

/// Returns `mode` as the benchmark names one, unless the output has no rate.
fn mode_of(mode: &smithay_client_toolkit::output::Mode) -> Option<Mode> {
    Some(Mode {
        width: u32::try_from(mode.dimensions.0).ok()?,
        height: u32::try_from(mode.dimensions.1).ok()?,
        refresh_hertz: f64::from(mode.refresh_rate) / 1000.0,
    })
}

impl CompositorHandler for ClientState {
    fn scale_factor_changed(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &wl_surface::WlSurface,
        _: i32,
    ) {
    }

    fn transform_changed(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &wl_surface::WlSurface,
        _: wl_output::Transform,
    ) {
    }

    fn frame(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        surface: &wl_surface::WlSurface,
        _: u32,
    ) {
        if let Some(window) = self.window_of(surface) {
            window.is_due = window.is_animated;
            // A nested KWin hands a fullscreen window's picture to the desktop
            // above its own, and waits to hear that its own showed, which the
            // desktop does not tell of what is covered.
            window.has_shown |= window.kind == WindowKind::Fullscreen;
        }
    }

    fn surface_enter(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &wl_surface::WlSurface,
        _: &wl_output::WlOutput,
    ) {
    }

    fn surface_leave(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &wl_surface::WlSurface,
        _: &wl_output::WlOutput,
    ) {
    }
}

impl WindowHandler for ClientState {
    fn request_close(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &Window) {}

    fn configure(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        window: &Window,
        configure: WindowConfigure,
        _: u32,
    ) {
        let Some(load) = self.window_of(window.wl_surface()) else {
            return;
        };
        let size = match (load.kind, configure.new_size) {
            // All compositors are to show windows of one size.
            (WindowKind::Normal, _) | (WindowKind::Fullscreen, (None, _) | (_, None)) => {
                Client::WINDOW_SIZE
            }
            (WindowKind::Fullscreen, (Some(width), Some(height))) => Size {
                width: width.get(),
                height: height.get(),
            },
        };
        if load.size != Some(size) {
            load.size = Some(size);
            load.buffers = Buffers::default();
            load.is_due = true;
        }
    }
}

impl DmabufHandler for ClientState {
    fn dmabuf_state(&mut self) -> &mut DmabufState {
        &mut self.buffers.dmabuf
    }

    fn dmabuf_feedback(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &ZwpLinuxDmabufFeedbackV1,
        feedback: DmabufFeedback,
    ) {
        self.gpu = Some(feedback);
    }

    fn created(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &ZwpLinuxBufferParamsV1,
        _: wl_buffer::WlBuffer,
    ) {
    }

    fn failed(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &ZwpLinuxBufferParamsV1) {}

    fn released(&mut self, _: &Connection, _: &QueueHandle<Self>, buffer: &wl_buffer::WlBuffer) {
        for window in &mut self.windows {
            window.buffers.release(buffer);
        }
    }
}

impl OutputHandler for ClientState {
    fn output_state(&mut self) -> &mut OutputState {
        &mut self.outputs
    }

    fn new_output(&mut self, _: &Connection, _: &QueueHandle<Self>, _: wl_output::WlOutput) {}

    fn update_output(&mut self, _: &Connection, _: &QueueHandle<Self>, _: wl_output::WlOutput) {}

    fn output_destroyed(&mut self, _: &Connection, _: &QueueHandle<Self>, _: wl_output::WlOutput) {}
}

impl ShmHandler for ClientState {
    fn shm_state(&mut self) -> &mut Shm {
        &mut self.shm
    }
}

impl Dispatch2<WpPresentation, ClientState> for ClockEvents {
    fn event(
        &self,
        state: &mut ClientState,
        _: &WpPresentation,
        event: wp_presentation::Event,
        _: &Connection,
        _: &QueueHandle<ClientState>,
    ) {
        if let wp_presentation::Event::ClockId { clk_id } = event
            && let Ok(number) = i32::try_from(clk_id)
        {
            state.clock = ClockId::from_raw(number);
        }
    }
}

impl Dispatch2<WpPresentationFeedback, ClientState> for FrameTicket {
    fn event(
        &self,
        state: &mut ClientState,
        _: &WpPresentationFeedback,
        event: wp_presentation_feedback::Event,
        _: &Connection,
        _: &QueueHandle<ClientState>,
    ) {
        let Some(window) = state.window_of(&self.surface) else {
            return;
        };
        let is_counted = self.committed >= window.counted_from;
        #[expect(
            clippy::wildcard_enum_match_arm,
            reason = "which output showed the frame does not matter, and later events are not known"
        )]
        match event {
            wp_presentation_feedback::Event::Presented {
                tv_sec_hi,
                tv_sec_lo,
                tv_nsec,
                refresh,
                ..
            } => {
                window.has_shown = true;
                if is_counted {
                    let seconds = (u64::from(tv_sec_hi) << 32) | u64::from(tv_sec_lo);
                    window.frames.note_shown(ShownFrame {
                        committed: self.committed,
                        shown: Duration::new(seconds, tv_nsec),
                        refresh: Duration::from_nanos(u64::from(refresh)),
                    });
                }
            }
            wp_presentation_feedback::Event::Discarded if is_counted => {
                window.frames.note_discarded();
            }
            _ => {}
        }
    }
}

impl ProvidesRegistryState for ClientState {
    fn registry(&mut self) -> &mut RegistryState {
        &mut self.registry
    }

    registry_handlers![OutputState];
}

delegate_registry!(ClientState);
delegate_dispatch2!(ClientState);
