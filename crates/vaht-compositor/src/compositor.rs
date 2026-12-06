//! The compositor's state, and the loop that runs it.
//!
//! [`Compositor`] is the state Smithay's handler traits are implemented on.
//! It owns the subsystems and routes events between them; it decides
//! nothing about windows. The window manager ([`WindowManager`]) decides,
//! and the compositor carries its decisions out through Smithay:
//! - each event loop round ends by *settling* ([`Compositor::run`]): what
//!   the window manager asked of clients is sent, keyboard focus follows its
//!   choice, and a frame is drawn if anything shown changed;
//! - before an input event reaches a client, the same settling happens, so
//!   a key typed right after a binding moved focus goes where focus went.
//!
//! Its methods are the ones that need the whole state: Smithay's seat calls
//! (`set_focus`, pointer motion and buttons, grabs) take `&mut Compositor`
//! and call back into its handler traits, so they cannot run inside a
//! subsystem's method (DESIGN.md, "Where behavior lives").
//!
//! The Wayland [`Display`] is deliberately *not* part of that state. Clients
//! are dispatched with `display.dispatch_clients(&mut compositor)`, which
//! needs both mutably at once; keeping them apart makes that an ordinary
//! borrow, where Smithay's examples reach the display through `unsafe`
//! (R-X3). The event loop only watches a duplicate of the display's
//! descriptor to wake up, and clients are dispatched after every wake-up.

use std::cell::Cell;
use std::fmt;
use std::io::{self, Read as _};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use jiff::ZonedDateTime;
use smithay::backend::input::{
    AbsolutePositionEvent, Axis, ButtonState, Event, InputBackend, InputEvent, InputTime, KeyState,
    KeyboardKeyEvent, PointerAxisEvent, PointerButtonEvent, PointerMotionEvent, Switch,
    SwitchState, SwitchToggleEvent as _,
};
use smithay::backend::renderer::sync::SyncPoint;
use smithay::backend::renderer::utils::with_renderer_surface_state;
use smithay::desktop::utils::OutputPresentationFeedback;
use smithay::desktop::utils::send_frames_surface_tree;
use smithay::desktop::{
    PopupKind, PopupManager, find_popup_root_surface, get_popup_toplevel_coords,
};
use smithay::input::keyboard::{
    FilterResult, KeyboardSource, Keycode, KeymapFile, KeysymHandle, ModifiersState, XkbConfig,
};
use smithay::input::pointer::{
    ButtonEvent, Focus, GrabStartData, MotionEvent, RelativeMotionEvent,
};
use smithay::input::{Seat, SeatState};
use smithay::output::Output;
use smithay::reexports::calloop::{EventLoop, LoopHandle};
use smithay::reexports::wayland_server::protocol::wl_data_source::WlDataSource;
use smithay::reexports::wayland_server::protocol::wl_seat::WlSeat;
use smithay::reexports::wayland_server::protocol::wl_surface::WlSurface;
use smithay::reexports::wayland_server::{Display, DisplayHandle, Resource as _};
use smithay::utils::{IsAlive as _, Logical, Point, Rectangle, SERIAL_COUNTER, Serial, Transform};
use smithay::wayland::compositor::{get_parent, is_sync_subsurface};
use smithay::wayland::dmabuf::DmabufGlobal;
use smithay::wayland::keyboard_shortcuts_inhibit::KeyboardShortcutsInhibitorSeat as _;
use smithay::wayland::pointer_constraints::{PointerConstraint, with_pointer_constraint};
use smithay::wayland::selection::data_device::set_data_device_focus;
use smithay::wayland::selection::primary_selection::set_primary_focus;
use smithay::wayland::shell::xdg::{PopupSurface, ToplevelSurface};
use smithay::wayland::virtual_keyboard::VirtualKeyboardKeyEvent;
use vaht_ui::Typesetter;

use crate::backend::{
    Backend, BackendChoice, BackendError, OutputEvent, PendingCapture, TopWindow, virtual_terminal,
};
use crate::event_loop_handles::EventLoopHandles;
use crate::log_fields;
use std::collections::HashMap;

use crate::backend::{FrameReport, Readiness, RenderError, RenderPass};
use crate::backlight::BrightnessChange;
use crate::brightness::Brightness;
use crate::buffer_fences::FenceWaits;
use crate::bus::Bus;
use crate::capture::CaptureView;
use crate::capture::ScreenCapture;
use crate::client::{ClientListener, ListenError};
use crate::config::{
    Action, Command, Config, ConfigProblem, ConfigSource, Delay, FocusModel, KeyChord, LayoutFile,
    Loaded, MenuGenerator, MenuRequest, Menus, Modifiers, ResizeFrom, SettingChange,
    SettingOverrides, StyleFile, WindowManagerAction,
};
use crate::config::{CycleOrder, KeyboardSettings, WindowCycle};
use crate::config::{
    FocusStealing, InferredIcon, MenuEntry, OutputEntry, OutputMode, OutputScale, OutputTransform,
    SwitchFlip, SwitchKind, TaskbarAction, TaskbarOutput,
};
use crate::config_banner::ConfigBanner;
use crate::cursor::Cursor;
use crate::debug_hooks::DebugHooks;
use crate::event_source::{self, EndingSource, EventSource, GpuWait, Timer};
use crate::execution::{ExecutionContext, Press};
use crate::focus_target::FocusTarget;
use crate::frame_pacing::FramePacing;
use crate::gestures;
use crate::grab::{GrabKind, WindowGrab};
use crate::icon_reader::IconReader;
use crate::idle::IdleInhibitors;
use crate::input::{self, AfterClick, ButtonPress, Input, KeyPress, PressOutcome};
use crate::input_emulation::{DeviceSetup, Emulated, InputEmulation};
use crate::ipc::IpcServer;
use crate::launcher::Launcher;
use crate::layers::{LayerMaps, Layers, OutputLayers};
use crate::lid::Lid;
use crate::locked_screens::{LockedInput, LockedScreens};
use crate::log_filter::LogFilterHandle;
use crate::log_rotation::LogRotation;
use crate::mailbox::Mailbox;
use crate::menu::{
    MenuBuilder, MenuChoice, MenuItem, MenuKey, MenuModel, MenuSnapshot, MenuStack, OutputChoices,
    PipeRead, parse_printed,
};
use crate::output_management::{HeadRequest, HeadState};
use crate::output_memory::OutputMemory;
use crate::outputs::{OutputChanges, Outputs};
use crate::picker::Pick;
use crate::pointer_lock::{self, PointerHold};
use crate::presentation::{PresentationQueue, PresentationTicket};
use crate::protocols::{OutputControls, ProtocolStates};
use crate::rate_limit::RateLimit;
use crate::render::{OutputKey, RenderEvent};
use crate::render_failures::{FailureResponse, RenderFailures};
use crate::resources::{self, ResourceKind, ResourceLedger};
use crate::scene::{
    Backdrop, Drawn, FrameTextures, Outline, PointerTarget, Scene, SnapOverlay, WindowPart,
    WindowTarget,
};
use crate::screenshot::{OutputShot, Screenshot, ScreenshotTarget, Shots};
use crate::session_environment::{self, LiveSessionSettings};
use crate::session_lock::SessionLock;
use crate::signals::ProcessSignals;
use crate::tablet;
use crate::taskbar::TaskbarHit;
use crate::taskbars::Taskbars;
use crate::tooltip::Tooltip;
use crate::toplevel_list::{ForeignToplevels, ToplevelList};
use crate::toplevel_management::{
    Covering, HandleRequest, ToplevelManagement, ToplevelStates, WindowFacts,
};
use crate::toplevels::{Standing, Succession, Toplevel, Toplevels};
use crate::touch;
use crate::tray::{TrayAction, TrayMenu};
use crate::window_manager::{
    Axes, ClientIcon, ClientRequest, FramePart, OutputArea, OutputAreas, Placement, PlacementKind,
    Window, WindowDrag, WindowId, WindowManager, WorkspaceTarget,
};
use crate::workspace_pager::{WorkspaceFacts, WorkspaceRequest};
use crate::xwayland::{XwaylandLifecycle, XwaylandServer};
use smithay::wayland::foreign_toplevel_list::ForeignToplevelHandle;
use smithay::xwayland::{X11Surface, X11Wm};

/// The script in the configuration directory that vaht runs once when it
/// starts, for the session's services and tray programs.
const AUTOSTART_SCRIPT: &str = "autostart";

thread_local! {
    /// Lets a frame that took long to prepare be warned of once a second,
    /// counting those left out.
    static SLOW_FRAMES: Cell<RateLimit> =
        const { Cell::new(RateLimit::new(Duration::from_secs(1))) };
}

/// Where the autostart programs are.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Autostart {
    /// Held until Xwayland is ready, so that X programs among them find it
    /// in `DISPLAY`.
    WaitingForXwayland,
    /// Started, or never held.
    Started,
}

/// What vaht tells the user's service manager of its session.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Activation {
    /// Nothing: nested or headless, or told not to.
    Left,
    /// The activation environment, not yet the session target.
    Exported,
    /// The environment, and the session target started, so it is stopped
    /// at exit.
    SessionStarted,
}

/// The running compositor.
pub struct Compositor {
    /// Issues ids, creates globals and inserts clients.
    pub(crate) display_handle: DisplayHandle,
    /// Counts every tracked resource.
    pub(crate) ledger: ResourceLedger,
    /// Smithay's state for each protocol global.
    pub(crate) protocols: ProtocolStates,
    /// The one seat: its keyboard and pointer.
    pub(crate) seat: Seat<Self>,
    /// Where frames go and input comes from.
    pub(crate) backend: Backend,
    /// The outputs the backend shows on, and where each is.
    pub(crate) outputs: Outputs,
    /// The pointer's picture, for outputs vaht draws the pointer on.
    pub(crate) cursor: Cursor,
    /// Xwayland, for X11 programs, unless the settings turn it off or it
    /// could not start.
    pub(crate) xwayland: Option<XwaylandServer>,
    /// Whether Xwayland may run, and what an Xwayland turned off leaves.
    pub(crate) xwayland_lifecycle: XwaylandLifecycle,
    /// Where a game holding the pointer locked last said it is, on its
    /// surface: where the pointer goes when the lock ends.
    pub(crate) pointer_lock_hint: Option<(WlSurface, Point<f64, Logical>)>,
    /// The data source of the drag and drop in progress, if a program's
    /// (`wl_data_device`): a window attached to it follows the pointer.
    pub(crate) dragged_source: Option<WlDataSource>,
    /// The same drag's source, which is told how the drag ended.
    pub(crate) held_drag: Option<Arc<dyn crate::protocols::toplevel_drag::EndsDrag>>,
    /// The surfaces asking that the session not go idle.
    pub(crate) idle_inhibitors: IdleInhibitors<WlSurface>,
    /// The session lock.
    pub(crate) session_lock: SessionLock,
    /// Holds back and lets through clients' paced and timed frames.
    pub(crate) frame_pacing: FramePacing,
    /// Holds clients' frames until the GPU has drawn them.
    pub(crate) fence_waits: FenceWaits,
    /// Whether the activation environment is told of the session, and
    /// whether vaht's session target is started.
    activation: Activation,
    /// Where the autostart programs are.
    autostart: Autostart,
    /// The log file's limits, which `[logging]` sets; none without a log
    /// file.
    log_rotation: Option<LogRotation>,
    /// Which events are recorded, changed over IPC.
    pub(crate) log_filter: Option<LogFilterHandle>,
    /// The deliberate misbehaviors tests and hardware runs may ask for.
    pub(crate) debug_hooks: DebugHooks,
    /// The presentation feedback of frames sent to outputs and not shown yet.
    presentation: PresentationQueue,
    /// What waits for the render thread's captures, by capture.
    capture_waiters: HashMap<u64, CaptureWaiter>,
    /// Reads windows' icons out of their clients' memory, on the CPU.
    icon_reader: IconReader,
    /// Delayed commands waiting to run.
    delays: Vec<(Delay, Timer<Self>)>,
    /// Where windows were on outputs that left, to go back to them.
    output_memory: OutputMemory<WindowId>,
    /// The EIS server X programs emulate input through, with Xwayland.
    input_emulation: Option<InputEmulation>,
    /// The windows as programs outside vaht see them listed.
    pub(crate) toplevel_list: ToplevelList<WindowId, ForeignToplevelHandle>,
    /// The windows as `zwlr_foreign_toplevel_manager_v1` tells them.
    pub(crate) toplevel_management: ToplevelManagement,
    /// What programs outside vaht do to the outputs: arrange them, turn
    /// them off and change their colors.
    pub(crate) output_controls: OutputControls,
    /// Windows, workspaces and focus, and every rule about them.
    pub(crate) window_manager: WindowManager,
    /// The client's side of every window.
    pub(crate) toplevels: Toplevels,
    /// Every window's frame, as the renderer takes it.
    pub(crate) frame_textures: FrameTextures,
    /// Popups, by the surface they belong to.
    pub(crate) popups: PopupManager,
    /// The mapped layer surfaces.
    pub(crate) layers: Layers,
    /// The taskbar, if the settings want one.
    pub(crate) taskbars: Taskbars,
    /// The menus open.
    pub(crate) menus: MenuStack,
    /// The wallpaper.
    pub(crate) backdrop: Backdrop,
    /// The outline of an outline resize.
    pub(crate) outline: Outline,
    /// Where a moved window would snap, and the layout picker.
    pub(crate) snap_overlay: SnapOverlay,
    /// The program of the tray item last clicked, and when: it may bring
    /// its windows forward for `activation_grace_milliseconds`.
    pub(crate) tray_grant: Option<(u32, Instant)>,
    /// The tooltip for what the pointer rests on.
    pub(crate) tooltip: Tooltip,
    /// The panel that shows a level just changed (the brightness).
    pub(crate) level_indicator: Tooltip,
    /// Hides the level indicator after a moment.
    level_indicator_timer: Option<Timer<Compositor>>,
    /// The laptop screen's backlight.
    pub(crate) brightness: Brightness,
    /// What the screens of a locked session are doing.
    pub(crate) locked_screens: LockedScreens,
    /// The run of frames that failed to draw, if one is going.
    render_failures: RenderFailures,
    /// Draws again after a failed frame.
    render_retry: Option<Timer<Compositor>>,
    /// The red notice that the configuration has problems.
    pub(crate) config_banner: ConfigBanner,
    /// Shapes and draws text; shared by every panel.
    typesetter: Typesetter,
    /// Finds application icons, for the taskbar and menus.
    icons: vaht_ui::IconStore,
    /// A watch on the desktop entries, which makes the icons forgotten when
    /// one changes.
    entry_watch: Option<crate::entry_watch::EntryWatch>,
    /// The pause before the icons are forgotten after a desktop entry
    /// changed; another change replaces it.
    pub(crate) entry_refresh: Option<Timer<Self>>,
    /// How many times something that shows changed (a render was asked
    /// for), so a picture of the screen taken before is the same while this
    /// is.
    pub(crate) scene_changes: u64,
    /// The pointer's place and [`Self::scene_changes`] when the surface
    /// under the pointer was last found to be the one with its focus.
    pointer_focus_checked: Option<(Point<f64, Logical>, u64)>,
    /// Draws screenshots for capture clients.
    pub(crate) capture: ScreenCapture,
    /// vaht's own keymap, restored after a virtual keyboard used its own.
    physical_keymap: KeymapFile,
    /// The surface keyboard focus was last given to: the seat's focus as
    /// vaht set it. Held weakly, so it never keeps a gone client's surface,
    /// and the buffers it holds, alive.
    pub(crate) keyboard_focus: Option<FocusTarget>,
    /// Key and button state between events: repeats, double clicks.
    pub(crate) input: Input,
    /// Whether a client released a surface or a capture session since the
    /// last cleanup: renderers and Smithay may still reference its memory.
    pub(crate) client_cleanup_pending: bool,
    /// How many clients were connected at the last cleanup; fewer now means
    /// some left, and what they held must be let go.
    connected_clients: usize,
    /// The connected clients, whose requests are handled one at a time.
    pub(crate) clients: crate::client::ClientRoster,
    /// How many more frames are to be drawn before what a client that left
    /// held counts as let go ([`Self::CLEANUP_FRAMES`]).
    cleanup_frames_due: u8,
    /// What waits for a better moment.
    due_later: DueLater,
    /// The configuration in effect.
    pub(crate) config: Config,
    /// Where the configuration comes from, and when it is read again.
    pub(crate) config_source: ConfigSource,
    /// Settings changed in place, not yet saved.
    pub(crate) overrides: SettingOverrides,
    /// How many configurations vaht has run, for those following them.
    pub(crate) config_generation: u64,
    /// Starts programs and reaps them.
    pub(crate) launcher: Launcher,
    /// Registers timers and other sources with the event loop.
    pub(crate) loop_handle: LoopHandle<'static, Self>,
    /// When vaht started; frame times are measured from it.
    pub(crate) start_time: Instant,
    /// False once vaht has been asked to stop.
    is_running: bool,
    /// The socket clients connect to.
    listener: ClientListener,
    /// The sockets sandboxed programs connect to, one per sandbox; dropped
    /// once ended.
    pub(crate) sandbox_listeners: Vec<EndingSource<Self>>,
    /// The IPC socket, unless it could not be opened.
    pub(crate) ipc: Option<IpcServer>,
    /// The pick an IPC client asked for, while the user has not answered.
    pub(crate) pick: Option<Pick>,
    /// The signals vaht handles, registered with the event loop.
    _signals: EventSource<Self>,
    /// What waits for the GPU to finish drawing a capture.
    gpu_waits: Vec<GpuWait<Self>>,
    /// Where threads hand back what they made.
    mailbox: Mailbox,
    /// Runs what threads post to the mailbox.
    _mailbox_source: EventSource<Self>,
}

impl Compositor {
    /// Runs vaht until it is asked to stop: by its host window closing, by
    /// a termination signal among `signals`, or by the `exit` action.
    ///
    /// # Errors
    ///
    /// Returns an error if vaht cannot start, or if waiting for events fails.
    pub fn run(options: RunOptions, signals: ProcessSignals) -> Result<(), RunError> {
        let mut event_loop: EventLoop<'static, Self> =
            EventLoop::try_new().map_err(RunError::EventLoop)?;
        let mut display: Display<Self> = Display::new().map_err(RunError::Display)?;
        let mut compositor = Self::new(&event_loop.handle(), &display, options, signals)?;
        compositor.center_pointer();
        tracing::info!(
            socket = %compositor.listener.socket_name().to_string_lossy(),
            "accepting clients; start them with WAYLAND_DISPLAY set to the socket"
        );
        // Reports the descriptors held at start once nothing is being found
        // or painted on a thread; a pass for it is asked for now.
        compositor.schedule_capture_render();
        while compositor.is_running {
            event_loop
                .dispatch(None, &mut compositor)
                .map_err(RunError::WaitForEvents)?;
            compositor.finish_pass(&mut display)?;
        }
        compositor.report_start();
        compositor.quiesce(&mut event_loop, &mut display)?;
        compositor.update_activation_environment(true);
        tracing::info!("stopping");
        tracing::debug!(resources = %compositor.ledger, "resources at exit");
        resources::log_process_usage("at exit");
        let on_their_way = compositor.backend.outputs_with_frame_on_its_way();
        if !on_their_way.is_empty() {
            tracing::warn!(
                outputs = ?on_their_way,
                "a frame is still on its way to a monitor as vaht lets go of it"
            );
        }
        // Letting go of the outputs and the GPU is where the monitors go
        // dark and the console comes back; how long it takes is logged.
        let letting_go = Instant::now();
        compositor.backend.prepare_to_let_go();
        drop(compositor);
        tracing::info!(
            took_milliseconds = log_fields::milliseconds(letting_go.elapsed()),
            "let go of the outputs and the GPU"
        );
        Ok(())
    }

    /// What follows each wait for events: the work that events made,
    /// clients dispatched, what clients released let go of, and what
    /// changed announced.
    ///
    /// # Errors
    ///
    /// Returns an error if clients cannot be dispatched.
    fn finish_pass(&mut self, display: &mut Display<Self>) -> Result<(), RunError> {
        let started = Instant::now();
        if let Some(ipc) = &mut self.ipc {
            ipc.release_ended();
        }
        self.launcher.release_ended_outputs();
        self.follow_input_emulation_question();
        self.follow_pick();
        self.settle();
        let before_clients = Instant::now();
        let mut roster = std::mem::take(&mut self.clients);
        let handled = roster.handle_requests(display, self);
        // Clients that connected while handling any are in `self.clients`.
        roster.absorb(std::mem::take(&mut self.clients));
        self.clients = roster;
        let mut handled = handled.map_err(RunError::DispatchClients)?;
        // Clients Smithay accepted itself (Xwayland) are not in the roster.
        let before_others = Instant::now();
        display
            .dispatch_clients(self)
            .map_err(RunError::DispatchClients)?;
        handled.others = before_others.elapsed();
        let clients_dispatched = before_clients.elapsed();
        self.popups.cleanup();
        // Settled first, so nothing vaht holds for a gone client stays
        // referenced while its resources are released.
        self.settle();
        let before_release = Instant::now();
        self.release_dead_client_resources();
        let released = before_release.elapsed();
        if self.background_work() == 0 {
            self.report_start();
        }
        self.report_cleanup();
        self.protocols.color_management.describe_asked();
        // Last, so what clients changed just now is in it.
        self.publish_ipc_events();
        self.announce_outputs();
        self.announce_workspaces();
        if let Err(error) = display.flush_clients() {
            tracing::warn!(
                error = &error as &dyn std::error::Error,
                "could not send to clients"
            );
        }
        let total = started.elapsed();
        if total >= event_source::hold::LIMIT {
            tracing::warn!(
                total_milliseconds = log_fields::milliseconds(total),
                clients_milliseconds = log_fields::milliseconds(clients_dispatched),
                slowest_client = %self.describe_slowest_client(handled),
                releasing_milliseconds = log_fields::milliseconds(released),
                other_milliseconds = log_fields::milliseconds(
                    total
                        .saturating_sub(clients_dispatched)
                        .saturating_sub(released)
                ),
                "the work after a wait for events took long"
            );
        }
        Ok(())
    }

    /// Says which client took longest to handle, and how long, for the
    /// log: its process id and name, which are all vaht knows of it.
    fn describe_slowest_client(&self, handled: crate::client::Handled) -> String {
        let Some((id, took)) = handled.slowest else {
            return "none".to_owned();
        };
        if handled.others > took {
            return format!(
                "a client vaht does not list, Xwayland among them, {} ms",
                handled.others.as_millis()
            );
        }
        let pid = self
            .display_handle
            .backend_handle()
            .get_client_credentials(id)
            .ok()
            .map(|credentials| credentials.pid);
        let name = pid
            .and_then(|pid| std::fs::read_to_string(format!("/proc/{pid}/comm")).ok())
            .map_or_else(|| "?".to_owned(), |name| name.trim().to_owned());
        format!(
            "{name} (pid {}), {} ms",
            pid.map_or_else(|| "?".to_owned(), |pid| pid.to_string()),
            took.as_millis()
        )
    }

    /// How long one wait for events lasts while vaht finishes before it
    /// stops: longer than a frame, which what is left may wait for.
    const QUIESCE_WAIT: Duration = Duration::from_millis(50);

    /// How many waits vaht finishes in before it gives up and says so.
    const QUIESCE_PASSES: usize = 20;

    /// Returns whether nothing is left to do for what clients released:
    /// no cleanup waiting, no frame due to drop the last references, and
    /// every client that left counted as gone.
    fn is_idle(&self) -> bool {
        !self.client_cleanup_pending
            && self.cleanup_frames_due == 0
            && !self.due_later.after_clients_left
            && self.background_work() == 0
            && self.ledger.count(ResourceKind::Client).live == self.connected_clients
    }

    /// Does what is still left to do before vaht stops (the cleanup of a
    /// client that left just before the signal, and the frame that lets go
    /// of its buffers), so what vaht holds at exit does not depend on when
    /// the signal came. What is held after that is held for good.
    ///
    /// # Errors
    ///
    /// Returns an error if waiting for events or dispatching clients fails.
    fn quiesce(
        &mut self,
        event_loop: &mut EventLoop<'static, Self>,
        display: &mut Display<Self>,
    ) -> Result<(), RunError> {
        for _ in 0..Self::QUIESCE_PASSES {
            if self.is_idle() {
                return Ok(());
            }
            event_loop
                .dispatch(Self::QUIESCE_WAIT, self)
                .map_err(RunError::WaitForEvents)?;
            self.finish_pass(display)?;
        }
        tracing::warn!("work was still left when vaht stopped");
        Ok(())
    }

    /// Sets up every subsystem and starts accepting clients.
    #[expect(clippy::too_many_lines, reason = "it makes each subsystem in turn")]
    fn new(
        handle: &LoopHandle<'static, Self>,
        display: &Display<Self>,
        options: RunOptions,
        signals: ProcessSignals,
    ) -> Result<Self, RunError> {
        let display_handle = display.handle();
        let ledger = ResourceLedger::new();
        let mut protocols = ProtocolStates::new(&display_handle, handle);
        let seat = Self::create_seat(&mut protocols.seat, &display_handle)?;
        let physical_keymap = seat
            .get_keyboard()
            .expect("create_seat adds a keyboard")
            .keymap_file();
        let allows_xwayland = options.allows_xwayland;
        // Read first: the monitors are set up in the modes it wants.
        let config_source = ConfigSource::new(options.config_directory);
        let (config, config_banner) = Self::first_config(&config_source);
        let (mailbox, mailbox_source) =
            Mailbox::open(handle, &ledger).map_err(RunError::EventLoop)?;
        let mut backend = Backend::start(
            options.backend,
            handle,
            &display_handle,
            &ledger,
            (&config.outputs, &mailbox),
        )?;
        protocols.dmabuf_global =
            Self::dmabuf_global(&mut protocols, &mut backend, &display_handle);

        let listener = ClientListener::open(handle, display, &ledger)?;
        let signals = signals
            .watch(handle, &ledger)
            .map_err(RunError::WatchSignals)?;

        let (outputs, output_changes) = Self::first_outputs(&mut backend, &config);
        let window_manager = WindowManager::new(
            &config.settings,
            Self::bare_output_areas(&outputs),
            config.style.metrics(),
        );
        let mut launcher = Launcher::new(
            listener.socket_name().to_os_string(),
            options.executable,
            handle,
            &ledger,
        );
        let ipc = Self::open_ipc(handle, &listener, &ledger);
        if let Some(server) = &ipc {
            launcher.set_environment(
                vaht_ipc::SOCKET_VARIABLE.to_owned(),
                server.path().to_string_lossy().into_owned(),
            );
        }
        let mut compositor = Self {
            display_handle,
            ledger,
            protocols,
            seat,
            backend,
            outputs,
            cursor: Cursor::from_environment(),
            xwayland: None,
            xwayland_lifecycle: XwaylandLifecycle::new(allows_xwayland),
            pointer_lock_hint: None,
            dragged_source: None,
            held_drag: None,
            idle_inhibitors: IdleInhibitors::default(),
            session_lock: SessionLock::default(),
            frame_pacing: FramePacing::default(),
            fence_waits: FenceWaits::default(),
            activation: Activation::Left,
            autostart: Autostart::Started,
            log_rotation: options.log_rotation,
            log_filter: options.log_filter,
            debug_hooks: DebugHooks::from_environment(),
            presentation: PresentationQueue::default(),
            capture_waiters: HashMap::new(),
            icon_reader: IconReader::new(),
            delays: Vec::new(),
            output_memory: OutputMemory::default(),
            input_emulation: None,
            toplevel_list: ToplevelList::default(),
            toplevel_management: ToplevelManagement::new(&display.handle()),
            output_controls: OutputControls::new(&display.handle()),
            window_manager,
            toplevels: Toplevels::default(),
            frame_textures: FrameTextures::default(),
            popups: PopupManager::default(),
            layers: Layers::default(),
            taskbars: Taskbars::new(&config.settings.taskbar),
            menus: MenuStack::with_search(config.settings.menus.search),
            backdrop: Backdrop::new(
                &config.settings.wallpaper,
                config_source.directory(),
                mailbox.clone(),
            ),
            outline: Outline::default(),
            snap_overlay: SnapOverlay::default(),
            tooltip: Tooltip::default(),
            level_indicator: Tooltip::default(),
            level_indicator_timer: None,
            brightness: Brightness::find(Bus::System),
            render_failures: RenderFailures::default(),
            locked_screens: LockedScreens::default(),
            render_retry: None,
            config_banner,
            tray_grant: None,
            typesetter: Typesetter::new(Typesetter::DEFAULT_DOTS_PER_INCH),
            icons: Self::icons_in_background(&mailbox),
            entry_watch: None,
            entry_refresh: None,
            scene_changes: 0,
            pointer_focus_checked: None,
            capture: ScreenCapture::default(),
            physical_keymap,
            keyboard_focus: None,
            input: Input::default(),
            client_cleanup_pending: false,
            connected_clients: 0,
            clients: crate::client::ClientRoster::default(),
            cleanup_frames_due: 0,
            due_later: DueLater {
                at_start: true,
                after_clients_left: false,
                fonts_warm: true,
            },
            config,
            config_source,
            overrides: SettingOverrides::default(),
            config_generation: 0,
            launcher,
            loop_handle: handle.clone(),
            start_time: Instant::now(),
            is_running: true,
            listener,
            sandbox_listeners: Vec::new(),
            ipc,
            pick: None,
            _signals: signals,
            gpu_waits: Vec::new(),
            mailbox,
            _mailbox_source: mailbox_source,
        };
        compositor.start(allows_xwayland, &output_changes);
        Ok(compositor)
    }

    /// Starts what runs alongside the compositor once it is made: the
    /// configuration's watch, the taskbar's services, input devices'
    /// settings, Xwayland (if `allows_xwayland`), the autostart programs
    /// (once Xwayland is ready, if it is starting), and the outputs'
    /// `output_changes`.
    fn start(&mut self, allows_xwayland: bool, output_changes: &OutputChanges) {
        if let Some(rotation) = &self.log_rotation {
            rotation.follow(self.config.settings.logging);
        }
        self.config_source.watch(&self.loop_handle, &self.ledger);
        self.watch_desktop_entries();
        self.start_taskbar_services();
        self.warm_menu_icons();
        if let Backend::Drm(backend) = &mut self.backend {
            backend.set_input_settings(&self.config.settings.input);
        }
        self.apply_keyboard_settings(self.config.settings.keyboard);
        self.start_xwayland(allows_xwayland);
        self.activation = if self.exports_activation_environment() {
            Activation::Exported
        } else {
            Activation::Left
        };
        if self.xwayland.is_some() {
            self.autostart = Autostart::WaitingForXwayland;
            // Wayland services find the session meanwhile.
            self.update_activation_environment(false);
        } else {
            self.run_autostart();
        }
        self.follow_output_changes(output_changes);
    }

    /// Tells the activation environment of the session, then runs the
    /// autostart programs, which may need the services it starts.
    fn run_autostart(&mut self) {
        self.autostart = Autostart::Started;
        let update = self.activation_update(false);
        let autostart: Vec<String> = self.autostart_command().into_iter().collect();
        if let Some(command) = update {
            self.launcher.run_in_order(&command, &autostart);
        } else {
            for command_line in &autostart {
                self.launcher.run(command_line);
            }
        }
    }

    /// Returns the command line that runs the `autostart` script in the
    /// configuration directory, if there is one to run: a program that
    /// starts what the session needs, such as services and tray programs.
    fn autostart_command(&self) -> Option<String> {
        use std::os::unix::fs::PermissionsExt as _;
        let path = self.config_source.directory().join(AUTOSTART_SCRIPT);
        let mode = match std::fs::metadata(&path) {
            Ok(metadata) if metadata.is_file() => metadata.permissions().mode(),
            Ok(_) => {
                tracing::warn!(path = %path.display(), "the autostart script is not a file");
                return None;
            }
            Err(error) if error.kind() == io::ErrorKind::NotFound => return None,
            Err(error) => {
                tracing::warn!(%error, path = %path.display(), "the autostart script is unreadable");
                return None;
            }
        };
        if mode & 0o111 == 0 {
            tracing::warn!(
                path = %path.display(),
                "the autostart script is not executable (chmod +x it); it was not run"
            );
            return None;
        }
        tracing::info!(path = %path.display(), "running the autostart script");
        Some(format!(
            "'{}'",
            path.to_string_lossy().replace('\'', "'\\''")
        ))
    }

    /// Runs the autostart programs held for Xwayland, if they still wait;
    /// else tells the activation environment what changed.
    fn finish_xwayland_start(&mut self) {
        if self.autostart == Autostart::WaitingForXwayland {
            self.run_autostart();
        } else {
            self.update_activation_environment(false);
        }
    }

    /// Hears that Xwayland stopped before it was ready: the autostart
    /// programs run without it.
    pub(crate) fn xwayland_failed(&mut self) {
        tracing::warn!("Xwayland stopped before it was ready; autostart runs without X");
        self.finish_xwayland_start();
    }

    /// Offers `linux-dmabuf` with what `backend` reads: with feedback on
    /// the hardware, where surfaces are told which buffers suit them; none
    /// where the backend takes no GPU buffers.
    fn dmabuf_global(
        protocols: &mut ProtocolStates,
        backend: &mut Backend,
        display: &DisplayHandle,
    ) -> Option<DmabufGlobal> {
        if let Some(feedback) = backend.dmabuf_default_feedback() {
            return Some(
                protocols
                    .dmabuf
                    .create_global_with_default_feedback::<Self>(display, &feedback),
            );
        }
        let formats = backend.dmabuf_formats()?;
        Some(protocols.dmabuf.create_global::<Self>(display, formats))
    }

    /// Returns the configuration in `source`: all of it that is valid, the
    /// built-in version of each file that is not; and the banner naming what
    /// was left out.
    fn first_config(source: &ConfigSource) -> (Config, ConfigBanner) {
        let started = Instant::now();
        let loaded = Config::load_lenient(source.directory(), &SettingOverrides::default(), None);
        tracing::info!(
            elapsed_milliseconds = log_fields::milliseconds(started.elapsed()),
            "the configuration is read"
        );
        Self::log_problems(&loaded.problems);
        let mut banner = ConfigBanner::default();
        banner.set_problems(loaded.problems);
        (loaded.config, banner)
    }

    /// Logs each of `problems` as an error: vaht goes on with what it can
    /// use, so these are all that says what it could not.
    fn log_problems(problems: &[ConfigProblem]) {
        for problem in problems {
            tracing::error!(%problem, "the configuration has a problem");
        }
    }

    /// Opens the IPC socket beside the Wayland one `listener` opened; none,
    /// with a warning, if it cannot be: vaht works without it.
    fn open_ipc(
        handle: &LoopHandle<'static, Self>,
        listener: &ClientListener,
        ledger: &ResourceLedger,
    ) -> Option<IpcServer> {
        let runtime = std::env::var_os("XDG_RUNTIME_DIR")?;
        let path = vaht_ipc::socket_path(Path::new(&runtime), listener.socket_name());
        match IpcServer::open(path.clone(), handle, ledger) {
            Ok(server) => {
                tracing::info!(socket = %path.display(), "accepting IPC clients");
                Some(server)
            }
            Err(error) => {
                tracing::warn!(%error, socket = %path.display(), "no IPC: could not open its socket");
                None
            }
        }
    }

    /// Returns what the output shows now.
    pub(crate) fn scene(&self) -> Scene<'_> {
        Scene::new(
            &self.window_manager,
            &self.toplevels,
            Drawn {
                frames: &self.frame_textures,
                taskbars: &self.taskbars,
                menus: &self.menus,
                backdrop: &self.backdrop,
                outline: &self.outline,
                tooltip: &self.tooltip,
                level_indicator: &self.level_indicator,
                config_banner: &self.config_banner,
                snap: &self.snap_overlay,
                xwayland: self.xwayland.as_ref(),
                lock: &self.session_lock,
                blur: self.config.settings.blur,
            },
            self.layer_maps(),
        )
    }

    /// Returns every output's layer surfaces.
    pub(crate) fn layer_maps(&self) -> LayerMaps<'_> {
        LayerMaps::new(&self.outputs)
    }

    /// Asks vaht to stop after the current events.
    pub(crate) const fn stop(&mut self) {
        self.is_running = false;
    }

    /// Reads the configuration again and applies all of it that is valid: a
    /// file that is not stays as it was, and a setting that is not is the
    /// default. What was left out is logged and shown on every output.
    pub(crate) fn reload_configuration(&mut self) {
        self.config_source.watch(&self.loop_handle, &self.ledger);
        if let Ok(file) = self.config_source.settings_table() {
            self.overrides.follow_file(&file);
        }
        let loaded = Config::load_lenient(
            self.config_source.directory(),
            &self.overrides,
            Some(&self.config),
        );
        if loaded.dropped_overrides {
            tracing::warn!("the settings changed in place no longer apply; they are dropped");
            self.overrides = SettingOverrides::default();
        }
        let problems = loaded.problems.len();
        self.apply_loaded(loaded);
        tracing::info!(
            directory = %self.config_source.directory().display(),
            problems,
            "configuration reloaded"
        );
    }

    /// Makes the configuration `loaded` the one in effect, and what it left
    /// out the problems shown.
    fn apply_loaded(&mut self, loaded: Loaded) {
        Self::log_problems(&loaded.problems);
        self.config_banner.set_problems(loaded.problems);
        self.apply_config(loaded.config);
    }

    /// Makes `change` to the settings in place, until `save-settings`
    /// writes it, if the configuration stays valid with it.
    fn change_setting(&mut self, change: SettingChange) {
        if let Err(error) = self.change_settings(vec![change]) {
            tracing::warn!(error, "the setting was not changed");
        }
    }

    /// Makes `changes` to the settings in place, all of them or none: they
    /// are made, and run, only if the whole configuration stays valid with
    /// them.
    ///
    /// # Errors
    ///
    /// Returns what is wrong, changing nothing.
    pub(crate) fn change_settings(&mut self, changes: Vec<SettingChange>) -> Result<(), String> {
        let file = self
            .config_source
            .settings_table()
            .map_err(|error| error.to_string())?;
        let overrides = changes
            .into_iter()
            .fold(self.overrides.clone(), |overrides, change| {
                overrides.with(change, &file)
            });
        // Refused only if the change itself leaves something out: problems the
        // files already had do not stop settings being changed (the window
        // that fixes them is how they get fixed).
        let directory = self.config_source.directory();
        let before = Config::load_lenient(directory, &self.overrides, Some(&self.config));
        let after = Config::load_lenient(directory, &overrides, Some(&self.config));
        if let Some(introduced) = after
            .problems
            .iter()
            .find(|problem| !before.problems.contains(problem))
        {
            return Err(introduced.reason());
        }
        self.overrides = overrides;
        self.apply_loaded(after);
        Ok(())
    }

    /// Puts the settings back to what `settings.toml` says: the changes
    /// made in place are dropped.
    pub(crate) fn revert_settings(&mut self) {
        let loaded = Config::load_lenient(
            self.config_source.directory(),
            &SettingOverrides::default(),
            Some(&self.config),
        );
        self.overrides = SettingOverrides::default();
        self.apply_loaded(loaded);
    }

    /// Writes the outputs as they are now as the output profile `name` in
    /// `outputs.toml`: the watch then reads the file again.
    ///
    /// # Errors
    ///
    /// Returns what is wrong: no name, no outputs, or a file that cannot be
    /// read or written.
    pub(crate) fn save_profile(&mut self, name: &str) -> Result<(), String> {
        let name = name.trim();
        if name.is_empty() {
            return Err("a profile needs a name".to_owned());
        }
        let live = self.outputs.live(&self.config.outputs);
        if live.is_empty() {
            return Err("there are no outputs to save".to_owned());
        }
        self.config_source
            .write_profile(crate::config::profile_table(name, &live))
            .map_err(|error| error.to_string())?;
        tracing::info!(name, "the outputs were saved as a profile");
        Ok(())
    }

    /// Writes the settings changed in place into their file.
    ///
    /// # Errors
    ///
    /// Returns what is wrong; the changes are kept.
    pub(crate) fn save_settings(&mut self) -> Result<(), String> {
        self.overrides
            .save(&self.config_source)
            .map_err(|error| error.to_string())
    }

    /// Arranges the outputs `backend` has as `config` says, and returns
    /// them with what that changed: at start, the primary output is news to
    /// the hooks whatever it is.
    fn first_outputs(backend: &mut Backend, config: &Config) -> (Outputs, OutputChanges) {
        let mut outputs = backend.outputs();
        if matches!(backend, Backend::Drm(_))
            && let Some(lid) = Lid::read()
        {
            outputs.note_lid_closed(lid.is_closed());
        }
        let mut changes = outputs.configure(&config.outputs, backend);
        changes.primary = Some(outputs.primary().name());
        (outputs, changes)
    }

    /// Makes `config` the configuration in effect, changing what differs.
    fn apply_config(&mut self, config: Config) {
        self.config_generation += 1;
        let session_before = LiveSessionSettings::of(&self.config.settings);
        if let Some(rotation) = &self.log_rotation {
            rotation.follow(config.settings.logging);
        }
        // Menus are made from the configuration being replaced.
        self.menus.close();
        self.menus.set_search(config.settings.menus.search);
        self.window_manager.apply_settings(&config.settings);
        self.taskbars.apply(&config.settings.taskbar);
        if config.style != self.config.style {
            self.window_manager.restyle(config.style.metrics());
            for taskbar in self.taskbars.iter_mut() {
                taskbar.invalidate();
            }
        }
        let output_changes = (config.outputs != self.config.outputs)
            .then(|| self.outputs.configure(&config.outputs, &mut self.backend));
        self.backdrop.apply(&config.settings.wallpaper);
        if let Backend::Drm(backend) = &mut self.backend {
            backend.set_input_settings(&config.settings.input);
        }
        self.apply_keyboard_settings(config.settings.keyboard);
        // A reload is when icons installed or changed since show.
        self.forget_desktop_entries();
        self.input.bindings_changed(&config.bindings);
        self.config = config;
        self.warm_fonts();
        self.warm_menu_icons();
        self.follow_session_settings(&session_before);
        self.start_taskbar_services();
        if let Some(changes) = output_changes {
            self.follow_output_changes(&changes);
        }
    }

    /// Follows udev's news of a GPU on the DRM backend: added, changed (a
    /// monitor plugged or unplugged) or removed. The render thread says what
    /// that did to the outputs.
    pub(crate) fn drm_device_event(&mut self, event: smithay::backend::udev::UdevEvent) {
        if let Backend::Drm(backend) = &mut self.backend {
            backend.device_event(event);
        }
    }

    /// Follows the seat taking the devices away (`is_active` false: another
    /// terminal is shown) or giving them back.
    pub(crate) fn drm_session(&mut self, is_active: bool) {
        if let Backend::Drm(backend) = &mut self.backend {
            if is_active {
                backend.resume();
            } else {
                backend.pause();
            }
        }
    }

    /// Follows `output` refreshing: the frames of clients using fifo that
    /// waited for it go on.
    fn output_refreshed(&mut self, output: &Output) {
        let roots = self.client_roots();
        let released = FramePacing::output_refreshed(&roots, output);
        self.let_frames_go_on(released);
    }

    /// Follows commits that may have asked for frames at a moment: wakes
    /// for the earliest.
    pub(crate) fn follow_timed_frames(&mut self) {
        let deadline = FramePacing::next_deadline(&self.client_roots());
        let interval = crate::presentation::frame_interval(self.outputs.primary());
        self.frame_pacing.wake_for(
            deadline,
            interval,
            EventLoopHandles::new(&self.loop_handle, &self.ledger),
        );
    }

    /// Lets the frames `clients` held back go on: their commits waiting on
    /// a barrier lifted are applied.
    fn let_frames_go_on(&mut self, clients: Vec<smithay::reexports::wayland_server::Client>) {
        let display = self.display_handle.clone();
        for client in clients {
            smithay::wayland::compositor::CompositorHandler::client_compositor_state(self, &client)
                .blocker_cleared(self, &display);
        }
    }

    /// Returns the root surface of everything clients may show, shown or
    /// hidden, each with its subsurfaces beneath it: windows, X programs'
    /// menus, layer surfaces, lock surfaces, and their popups.
    fn client_roots(&self) -> Vec<WlSurface> {
        let mut roots: Vec<WlSurface> = self.toplevels.surfaces().collect();
        if let Some(xwayland) = &self.xwayland {
            roots.extend(xwayland.unmanaged().filter_map(X11Surface::wl_surface));
        }
        roots.extend(
            self.layers
                .iter()
                .map(|(layer, _)| layer.wl_surface().clone()),
        );
        roots.extend(
            self.session_lock
                .surfaces()
                .map(|(_, surface)| surface.clone()),
        );
        let popups: Vec<WlSurface> = roots
            .iter()
            .flat_map(PopupManager::popups_for_surface)
            .map(|(popup, _)| popup.wl_surface().clone())
            .collect();
        roots.extend(popups);
        roots
    }

    /// Follows the headless backend's outputs file (at `path`) changing:
    /// simulated monitors plugged in, unplugged or changed.
    pub(crate) fn reread_headless_outputs(&mut self, path: &Path) {
        let events = match &mut self.backend {
            Backend::Headless(backend) => backend.reread_output_file(path),
            Backend::Winit(_) | Backend::Drm(_) => Vec::new(),
        };
        self.handle_output_events(events);
    }

    /// Tells the surface under the pointer how the mouse moved, before any
    /// constraint or edge holds the pointer: what a game aiming reads.
    fn send_relative_motion(&mut self, event: &RelativeMotionEvent) {
        let from = self.pointer_location();
        let under = self
            .scene()
            .target_at(from)
            .and_then(|target| target.client_surface());
        let pointer = self
            .seat
            .get_pointer()
            .expect("the seat gets a pointer at startup");
        pointer.relative_motion(self, under, event);
    }

    /// Returns where the pointer at `from` goes when the mouse moves it by
    /// `delta`: there, unless a constraint holds it (`pointer_lock`).
    fn constrained_motion(
        &self,
        from: Point<f64, Logical>,
        delta: Point<f64, Logical>,
    ) -> Point<f64, Logical> {
        let Some((surface, origin)) = self
            .scene()
            .target_at(from)
            .and_then(|target| target.client_surface())
        else {
            return from + delta;
        };
        let pointer = self
            .seat
            .get_pointer()
            .expect("the seat gets a pointer at startup");
        let active = with_pointer_constraint(&surface, &pointer, |constraint| {
            let constraint = constraint.filter(|constraint| constraint.is_active())?;
            let hold = match &*constraint {
                PointerConstraint::Locked(_) => PointerHold::Locked,
                PointerConstraint::Confined(_) => PointerHold::Confined,
            };
            Some((hold, constraint.region().cloned()))
        });
        let Some((hold, region)) = active else {
            return from + delta;
        };
        let scene = self.scene();
        pointer_lock::constrain(hold, from, delta, |point| {
            let on_surface = (point - origin).to_i32_round();
            region
                .as_ref()
                .is_none_or(|region| region.contains(on_surface))
                && scene
                    .target_at(point)
                    .and_then(|target| target.client_surface())
                    .is_some_and(|(under, _)| under == surface)
        })
    }

    /// Lets the constraint of the surface under the pointer at `location`
    /// hold the pointer, if its surface has the keyboard.
    fn activate_pointer_constraint_under(&mut self, location: Point<f64, Logical>) {
        if let Some((surface, _)) = self
            .scene()
            .target_at(location)
            .and_then(|target| target.client_surface())
        {
            self.activate_pointer_constraint(&surface);
        }
    }

    /// Lets `surface`'s pointer constraint hold the pointer, if `surface`
    /// is under the pointer and has the keyboard: a game in the
    /// background never takes the pointer.
    pub(crate) fn activate_pointer_constraint(&mut self, surface: &WlSurface) {
        let has_keyboard = self
            .keyboard_focus
            .as_ref()
            .and_then(FocusTarget::surface)
            .is_some_and(|focused| focused == *surface);
        let pointer = self
            .seat
            .get_pointer()
            .expect("the seat gets a pointer at startup");
        let is_under = pointer
            .current_focus()
            .is_some_and(|under| under == *surface);
        if has_keyboard && is_under {
            with_pointer_constraint(surface, &pointer, |constraint| {
                if let Some(constraint) = constraint.filter(|constraint| !constraint.is_active()) {
                    constraint.activate();
                    tracing::debug!("pointer constraint active");
                }
            });
        }
    }

    /// Lets go of `surface`'s pointer constraint: it lost the keyboard.
    fn deactivate_pointer_constraint(&mut self, surface: &WlSurface) {
        let pointer = self
            .seat
            .get_pointer()
            .expect("the seat gets a pointer at startup");
        with_pointer_constraint(surface, &pointer, |constraint| {
            if let Some(constraint) = constraint.filter(|constraint| constraint.is_active()) {
                constraint.deactivate();
                tracing::debug!("pointer constraint released");
            }
        });
        self.end_pointer_lock(surface);
    }

    /// Puts the pointer where the game whose lock on `surface` ended last
    /// said it is, if it said.
    pub(crate) fn end_pointer_lock(&mut self, surface: &WlSurface) {
        let Some((hinted, location)) = self.pointer_lock_hint.take() else {
            return;
        };
        if hinted != *surface {
            self.pointer_lock_hint = Some((hinted, location));
            return;
        }
        let origin = self
            .scene()
            .target_at(self.pointer_location())
            .and_then(|target| target.client_surface())
            .filter(|(under, _)| under == surface)
            .map(|(_, origin)| origin);
        if let Some(origin) = origin {
            self.move_pointer_to(origin + location, InputTime::now());
        }
    }

    /// Returns whether the surface with the keyboard takes every key
    /// (`keyboard-shortcuts-inhibit`), so vaht's bindings rest.
    fn are_shortcuts_inhibited(&self) -> bool {
        self.keyboard_focus
            .as_ref()
            .and_then(FocusTarget::surface)
            .and_then(|surface| self.seat.keyboard_shortcuts_inhibitor_for_surface(&surface))
            .is_some_and(|inhibitor| inhibitor.is_active())
    }

    /// Tells idle whether a visible surface asks that the session not go
    /// idle: a shown window's, or a mapped layer surface's.
    pub(crate) fn refresh_idle_inhibition(&mut self) {
        let shown: Vec<WindowId> = self
            .window_manager
            .shown_top_down()
            .map(Window::id)
            .collect();
        let toplevels = &self.toplevels;
        let layers = &self.layers;
        let is_visible = |surface: &WlSurface| {
            let mut root = surface.clone();
            while let Some(parent) = get_parent(&root) {
                root = parent;
            }
            toplevels
                .window_of(&root)
                .is_some_and(|window| shown.contains(&window))
                || layers.find(&root).is_some()
        };
        let is_inhibited = self
            .idle_inhibitors
            .is_inhibiting(WlSurface::is_alive, is_visible);
        self.protocols.idle_notifier.set_is_inhibited(is_inhibited);
    }

    /// Returns whether vaht tells the activation environment of the
    /// session: when it runs the session, or the settings say always.
    fn exports_activation_environment(&self) -> bool {
        let owns_seat = matches!(self.backend, Backend::Drm(_));
        self.config
            .settings
            .session
            .update_activation_environment
            .applies(owns_seat)
    }

    /// Makes what the session settings control follow a change of them,
    /// with vaht running: Xwayland starts or stops, its X resources load
    /// again, and the activation environment is told of the session or
    /// forgets it. `before` is what they were.
    fn follow_session_settings(&mut self, before: &LiveSessionSettings) {
        let now = LiveSessionSettings::of(&self.config.settings);
        if now.xwayland_enabled != before.xwayland_enabled {
            if now.xwayland_enabled {
                self.start_xwayland(self.xwayland_lifecycle.is_allowed);
            } else {
                self.stop_xwayland();
            }
        } else if now.x_resources != before.x_resources
            && let Some(number) = self
                .xwayland
                .as_ref()
                .and_then(XwaylandServer::display_number)
        {
            self.load_x_resources(number);
        }
        if now.update_activation != before.update_activation {
            self.follow_activation_setting();
        }
    }

    /// Tells the activation environment of the session, or has it forget
    /// the session, as `[session] update_activation_environment` now says.
    fn follow_activation_setting(&mut self) {
        match (self.activation, self.exports_activation_environment()) {
            (Activation::Left, true) => {
                self.activation = Activation::Exported;
                self.update_activation_environment(false);
            }
            (Activation::Exported | Activation::SessionStarted, false) => {
                self.update_activation_environment(true);
                self.activation = Activation::Left;
            }
            (Activation::Left, false)
            | (Activation::Exported | Activation::SessionStarted, true) => {}
        }
    }

    /// Turns Xwayland off with vaht running: the X11 windows go, as do
    /// their programs' connections, and programs started from now on find
    /// no `DISPLAY`.
    fn stop_xwayland(&mut self) {
        if self.xwayland.is_none() {
            return;
        }
        tracing::info!("turning Xwayland off");
        for surface in self.toplevels.x11_surfaces() {
            self.forget_x11_window(&surface);
        }
        // Dropping the server ends Xwayland's connection to vaht, and so
        // Xwayland; its window manager stays until the X connection closes.
        if let Some(mut server) = self.xwayland.take() {
            self.xwayland_lifecycle.retired_wm = server.take_wm();
        }
        self.input_emulation = None;
        self.launcher.unset_environment("DISPLAY");
        if self.activation != Activation::Left {
            self.launcher
                .run(session_environment::forget_display_command());
        }
        self.schedule_render();
    }

    /// Starts Xwayland, unless the settings, or `allows`, turn it off.
    fn start_xwayland(&mut self, allows: bool) {
        if !allows {
            tracing::info!("Xwayland is off (--no-xwayland)");
            return;
        }
        if !self.config.settings.xwayland.enabled {
            tracing::info!("Xwayland is off ([xwayland] enabled)");
            return;
        }
        match InputEmulation::start(&self.loop_handle, &self.ledger) {
            Ok(emulation) => self.input_emulation = Some(emulation),
            Err(error) => tracing::warn!(
                error = log_fields::error_chain(&error),
                "no input emulation for X programs"
            ),
        }
        let socket = self.input_emulation.as_ref().map(InputEmulation::socket);
        match XwaylandServer::start(
            &self.loop_handle,
            &self.display_handle,
            &self.ledger,
            socket,
        ) {
            Ok(server) => self.xwayland = Some(server),
            Err(error) => {
                tracing::warn!(error = log_fields::error_chain(&error), "no X11 programs");
            }
        }
    }

    /// Becomes the window manager of Xwayland, ready on `socket` for
    /// `display_number`, whose Wayland client is `client`; programs started
    /// from now on, the autostart programs first, find it in `DISPLAY`.
    pub(crate) fn xwayland_ready(
        &mut self,
        socket: std::os::unix::net::UnixStream,
        display_number: u32,
        client: smithay::reexports::wayland_server::Client,
    ) {
        let mut wm = match X11Wm::start_wm(
            self.loop_handle.clone(),
            &self.display_handle,
            socket,
            client,
        ) {
            Ok(wm) => wm,
            Err(error) => {
                tracing::warn!(%error, "could not become Xwayland's window manager");
                self.finish_xwayland_start();
                return;
            }
        };
        let frame = self.cursor.default_frame();
        let narrow = |value: u32| u16::try_from(value).unwrap_or(u16::MAX);
        if let Err(error) = wm.set_cursor(
            &frame.pixels,
            (narrow(frame.size.0), narrow(frame.size.1)).into(),
            (narrow(frame.hotspot.0), narrow(frame.hotspot.1)).into(),
        ) {
            tracing::debug!(%error, "X programs keep Xwayland's own pointer");
        }
        self.load_x_resources(display_number);
        if let Some(server) = &mut self.xwayland {
            server.manage(
                wm,
                display_number,
                EventLoopHandles::new(&self.loop_handle, &self.ledger),
            );
            if let Some(name) = server.display_name() {
                self.launcher.set_environment("DISPLAY".to_owned(), name);
            }
        }
        // Services and programs started from now on find X too.
        self.finish_xwayland_start();
    }

    /// Tells the D-Bus and systemd activation environment of the session,
    /// or empties it there (`is_clearing`), if vaht exports it.
    fn update_activation_environment(&mut self, is_clearing: bool) {
        if let Some(command) = self.activation_update(is_clearing) {
            self.launcher.run(&command);
        }
    }

    /// Returns `command`, updating the activation environment, with the
    /// session target started after it the first time (the session
    /// starting), or stopped before it when `is_clearing` (ending).
    fn with_session_target(&mut self, command: String, is_clearing: bool) -> String {
        match (self.activation, is_clearing) {
            (Activation::SessionStarted, true) => {
                self.activation = Activation::Exported;
                session_environment::ending_command(&command)
            }
            (Activation::Exported, false) => {
                self.activation = Activation::SessionStarted;
                session_environment::starting_command(&command)
            }
            (Activation::Left | Activation::Exported, true)
            | (Activation::Left | Activation::SessionStarted, false) => command,
        }
    }

    /// Returns the command that tells the activation environment of the
    /// session, or empties it there (`is_clearing`), if vaht exports it.
    fn activation_update(&mut self, is_clearing: bool) -> Option<String> {
        if self.activation == Activation::Left {
            return None;
        }
        let launcher = &self.launcher;
        let command =
            session_environment::update_command(is_clearing, |name| launcher.is_set(name));
        let command = self.with_session_target(command, is_clearing);
        tracing::info!(command, "activation environment updated");
        Some(command)
    }

    /// Loads the X resources file the settings name into Xwayland on
    /// `display_number`, before programs started from now on read it.
    fn load_x_resources(&self, display_number: u32) {
        /// The largest resources file loaded, as fluxland had it.
        const MAX_BYTES: u64 = 1024 * 1024;
        let Some(path) = self
            .config
            .settings
            .xwayland
            .resources_path(self.config_source.directory())
        else {
            return;
        };
        let resources = std::fs::File::open(&path).and_then(|file| {
            let mut text = Vec::new();
            file.take(MAX_BYTES).read_to_end(&mut text).map(|_| text)
        });
        // A home with no `.Xresources` is the usual case, and no fault.
        if let Err(error) = &resources
            && error.kind() == io::ErrorKind::NotFound
            && self.config.settings.xwayland.resources.is_default()
        {
            tracing::debug!(path = %path.display(), "no X resources file");
            return;
        }
        let loaded = resources
            .map_err(|error| error.to_string())
            .and_then(|text| {
                XwaylandServer::load_resources(&format!(":{display_number}"), &text)
                    .map_err(|error| log_fields::error_chain(&error))
            });
        match loaded {
            Ok(()) => tracing::info!(path = %path.display(), "X resources loaded"),
            Err(error) => tracing::warn!(error, path = %path.display(), "X resources not loaded"),
        }
    }

    /// Starts managing the X11 window `surface`, which asked to be mapped.
    pub(crate) fn add_x11_window(&mut self, surface: X11Surface) {
        let window = self
            .window_manager
            .add_window(&self.config.settings, &self.ledger);
        self.toplevels
            .insert(window, Toplevel::from_x11(surface), &self.ledger);
        // An X11 window's size and class are known already: it is placed
        // now, as an xdg-shell window is at its first commit.
        self.commit_toplevel(window);
        self.schedule_render();
    }

    /// Stops showing the X11 window `surface`, unmapped or gone.
    pub(crate) fn forget_x11_window(&mut self, surface: &X11Surface) {
        if self
            .xwayland
            .as_mut()
            .is_some_and(|server| server.forget_unmanaged(surface))
        {
            self.schedule_render();
            return;
        }
        if let Some(server) = &mut self.xwayland {
            server.untrack_shape(surface);
            server.untrack_icon(surface);
        }
        if let Some(window) = self.toplevels.remove_x11(surface) {
            self.window_manager.remove_window(window);
            self.settle();
            self.schedule_render();
        }
    }

    /// Reads the X11 windows' icons that changed, and shows them.
    pub(crate) fn xwayland_icons_changed(&mut self) {
        let Some(server) = &mut self.xwayland else {
            return;
        };
        let changed = server.follow_icons();
        let toplevels = &self.toplevels;
        let windows: Vec<WindowId> = self
            .window_manager
            .windows_top_down()
            .map(Window::id)
            .filter(|&window| {
                toplevels
                    .get(window)
                    .and_then(Toplevel::x11)
                    .is_some_and(|surface| changed.contains(&surface.window_id()))
            })
            .collect();
        for window in windows {
            self.commit_toplevel(window);
        }
        self.schedule_render();
    }

    /// Reads the X11 windows' shapes that changed, and draws again if any
    /// did.
    pub(crate) fn xwayland_shapes_changed(&mut self) {
        let toplevels = &self.toplevels;
        let windows: Vec<X11Surface> = self
            .window_manager
            .windows_top_down()
            .filter_map(|window| toplevels.get(window.id())?.x11().cloned())
            .collect();
        let Some(server) = &mut self.xwayland else {
            return;
        };
        let unmanaged: Vec<X11Surface> = server.unmanaged().cloned().collect();
        let size_of = |id: u32| {
            windows
                .iter()
                .chain(&unmanaged)
                .find(|window| window.window_id() == id)
                .map(|window| window.last_configure().size)
        };
        if server.follow_shapes(size_of) {
            self.schedule_render();
        }
    }

    /// Follows the X11 window `surface`'s title, class or decorations hint
    /// changing.
    pub(crate) fn x11_properties_changed(&mut self, surface: &X11Surface) {
        if let Some(window) = self.toplevels.window_of_x11(surface) {
            self.commit_toplevel(window);
        }
    }

    /// Answers the X11 window `surface` asking to cover `asked`: a window
    /// vaht does not manage yet goes where it asks; a managed floating one
    /// takes the size it asks where it is; any other keeps its place.
    pub(crate) fn answer_x11_configure(
        &mut self,
        surface: &X11Surface,
        asked: Rectangle<i32, Logical>,
    ) {
        let Some(window) = self.toplevels.window_of_x11(surface) else {
            if let Err(error) = surface.configure(asked) {
                tracing::debug!(%error, "an X11 window could not be configured");
            }
            return;
        };
        let Some(managed) = self.window_manager.window(window) else {
            return;
        };
        let area = if managed.placement().kind() == PlacementKind::Floating {
            Rectangle::new(managed.content_area().loc, asked.size)
        } else {
            managed.content_area()
        };
        tracing::debug!(
            x_window = surface.window_id(),
            ?asked,
            answer = ?area,
            "an X11 window asks to be moved or resized"
        );
        // X expects an answer, even one that changes nothing.
        if let Some(toplevel) = self.toplevels.get_mut(window) {
            toplevel.answer(area);
        }
    }

    /// Notes that the X server has the X11 window `surface`'s content at
    /// `origin`; if the pointer is on it, tells the window where the pointer
    /// is again, now that the X server agrees where the window is.
    pub(crate) fn x11_position_confirmed(
        &mut self,
        surface: &X11Surface,
        origin: Point<i32, Logical>,
    ) {
        let Some(window) = self.toplevels.window_of_x11(surface) else {
            return;
        };
        let Some(toplevel) = self.toplevels.get_mut(window) else {
            return;
        };
        toplevel.confirm_position(origin);
        let own = toplevel.wl_surface();
        let pointer = self
            .seat
            .get_pointer()
            .expect("the seat gets a pointer at startup");
        let is_pointed_at = own.is_some_and(|own| {
            pointer.current_focus().as_ref() == Some(&own)
                || pointer
                    .grab_start_data()
                    .and_then(|start| start.focus)
                    .is_some_and(|(focus, _)| focus == own)
        });
        if is_pointed_at {
            self.move_pointer_to(self.pointer_location(), InputTime::now());
        }
    }

    /// Returns where the pointer goes during a drag of `window` that began
    /// at `start`: for an X11 window dragged from its own surface (it asked
    /// to move), its surface, relative to where the X server has it; none
    /// for any other drag.
    pub(crate) fn x11_drag_focus(
        &self,
        window: WindowId,
        start: &GrabStartData<Self>,
    ) -> Option<(WlSurface, Point<f64, Logical>)> {
        let toplevel = self.toplevels.get(window)?;
        toplevel.x11()?;
        let surface = toplevel.wl_surface()?;
        let (pressed, _) = start.focus.as_ref()?;
        if *pressed != surface {
            return None;
        }
        let placed = self.window_manager.window(window)?.surface_origin();
        Some((surface, toplevel.pointer_origin(placed).to_f64()))
    }

    /// Passes the X11 window `surface`'s `request` on to the window manager.
    pub(crate) fn honor_x11_request(&mut self, surface: &X11Surface, request: ClientRequest) {
        if let Some(window) = self.toplevels.window_of_x11(surface) {
            self.window_manager.honor(window, request);
            self.settle();
        }
    }

    /// Starts `drag` on the X11 window `surface`, as its program asks (its
    /// own title bar dragged), while a button pressed on it is held.
    pub(crate) fn start_x11_drag(&mut self, surface: &X11Surface, drag: WindowDrag) {
        let x_window = surface.window_id();
        tracing::debug!(x_window, ?drag, "an X11 window asks to be dragged");
        let Some(window) = self.toplevels.window_of_x11(surface) else {
            tracing::debug!(x_window, "not dragged: vaht does not manage it");
            return;
        };
        let Some(pointer) = self.seat.get_pointer() else {
            return;
        };
        let Some(start) = pointer.grab_start_data() else {
            tracing::debug!(x_window, "not dragged: no button is held");
            return;
        };
        let is_on_window = start.focus.as_ref().is_some_and(|(focus, _)| {
            self.toplevels
                .get(window)
                .is_some_and(|toplevel| toplevel.has_surface(focus))
        });
        if is_on_window {
            self.start_window_grab(window, drag, start, SERIAL_COUNTER.next_serial());
        } else {
            tracing::debug!(
                x_window,
                "not dragged: the button held was pressed elsewhere"
            );
        }
    }

    /// Brings the X11 window `surface` forward, as its program asks, if
    /// its focus-stealing rule allows: an X program moving between its own
    /// windows (the one active is an X11 window) is asked for.
    pub(crate) fn activate_x11_window(
        &mut self,
        surface: &X11Surface,
        currently_active: Option<&X11Surface>,
    ) {
        let Some(window) = self.toplevels.window_of_x11(surface) else {
            return;
        };
        let is_asked_for =
            currently_active.is_some() && matches!(self.keyboard_focus, Some(FocusTarget::X11(_)));
        let policy = self
            .window_manager
            .window(window)
            .map_or(FocusStealing::Default, Window::focus_stealing);
        if policy.honors(is_asked_for) {
            self.window_manager.activate(window);
            self.settle();
        }
    }

    /// Follows the backend's outputs changing, as `events` say.
    pub(crate) fn handle_output_events(&mut self, events: Vec<OutputEvent>) {
        for event in events {
            let settings = &self.config.outputs;
            let changes = match event {
                OutputEvent::Connected(output) if self.is_layout_held() => {
                    self.hold_connected(output);
                    continue;
                }
                OutputEvent::Disconnected(output) if self.is_layout_held() => {
                    self.output_controls.power.output_gone(&output);
                    self.output_controls.gamma.output_gone(&output);
                    self.remember_windows_on(&output);
                    self.hold_disconnected(&output);
                    let metrics = self.window_manager.metrics();
                    let window_manager = &self.window_manager;
                    self.output_memory.note_brought(|window| {
                        window_manager
                            .window(window)
                            .map(|window| window.outer_area(metrics))
                    });
                    continue;
                }
                OutputEvent::Changed(output) if self.is_layout_held() => {
                    tracing::info!(output = output.name(), "output changed; held while locked");
                    self.hold_changed();
                    continue;
                }
                OutputEvent::Connected(output) => {
                    let changes = self
                        .outputs
                        .connect(output.clone(), settings, &mut self.backend);
                    self.follow_output_changes(&changes);
                    self.bring_windows_back_to(&output);
                    continue;
                }
                OutputEvent::Disconnected(output) => {
                    self.output_controls.power.output_gone(&output);
                    self.output_controls.gamma.output_gone(&output);
                    self.remember_windows_on(&output);
                    let changes =
                        self.outputs
                            .disconnect(&output, &self.config.outputs, &mut self.backend);
                    self.follow_output_changes(&changes);
                    let metrics = self.window_manager.metrics();
                    let window_manager = &self.window_manager;
                    self.output_memory.note_brought(|window| {
                        window_manager
                            .window(window)
                            .map(|window| window.outer_area(metrics))
                    });
                    continue;
                }
                OutputEvent::Changed(output) => {
                    tracing::info!(output = output.name(), "output changed");
                    self.outputs.configure(settings, &mut self.backend)
                }
            };
            self.follow_output_changes(&changes);
        }
    }

    /// Remembers where the windows on `output`, which is leaving, are.
    fn remember_windows_on(&mut self, output: &Output) {
        let metrics = self.window_manager.metrics();
        let windows: Vec<_> = self
            .window_manager
            .windows_top_down()
            .filter(|window| window.is_placed())
            .map(|window| (window.id(), window.outer_area(metrics)))
            .filter(|(_, area)| self.outputs.most_overlapping(*area) == Some(output))
            .collect();
        self.output_memory
            .output_leaving(&output.name(), Outputs::geometry(output).loc, windows);
    }

    /// Puts back on `output`, plugged in again, the windows that were on it
    /// and have not been moved since.
    pub(crate) fn bring_windows_back_to(&mut self, output: &Output) {
        let geometry = Outputs::geometry(output);
        let metrics = self.window_manager.metrics();
        let window_manager = &self.window_manager;
        let back = self
            .output_memory
            .output_back(&output.name(), geometry.loc, |window| {
                window_manager
                    .window(window)
                    .map(|window| window.outer_area(metrics))
            });
        if back.is_empty() {
            return;
        }
        let Some(area) = self
            .output_areas()
            .iter()
            .copied()
            .find(|area| area.whole.loc == geometry.loc)
        else {
            return;
        };
        for (window, corner) in back {
            tracing::debug!(%window, output = output.name(), "window back on its output");
            self.window_manager.return_to(window, area, corner);
        }
        self.settle();
        self.schedule_render();
    }

    /// Follows the outputs being set up again: layer surfaces on outputs
    /// gone are closed, windows are placed again, the taskbar is laid out
    /// anew, and the hooks are told of `changes`.
    pub(crate) fn follow_output_changes(&mut self, changes: &OutputChanges) {
        self.layers.close_off(&self.outputs);
        for taskbar in self.taskbars.iter_mut() {
            taskbar.invalidate();
        }
        let hooks = &self.config.outputs.hooks;
        if let Some(profile) = &changes.applied_profile {
            tracing::info!(profile, "output profile applied");
            if let Some(hook) = &hooks.profile_applied {
                self.launcher.run_hook(hook, profile);
            }
        }
        if let Some(output) = &changes.primary
            && let Some(hook) = &hooks.primary_output_changed
        {
            self.launcher.run_hook(hook, output);
        }
        self.refresh_layer_keyboard();
        self.settle();
        self.schedule_render();
    }

    /// Asks for a frame to be drawn soon, because what shows changed.
    pub(crate) fn schedule_render(&mut self) {
        self.scene_changes = self.scene_changes.wrapping_add(1);
        self.backend.schedule_render();
    }

    /// Asks for a frame to be drawn soon with nothing changed: a screen
    /// copy waits for one.
    pub(crate) fn schedule_capture_render(&mut self) {
        self.backend.schedule_render();
    }

    /// Follows each output's report of the frame it drew: tells clients which
    /// buffers suit the output now, and keeps the feedback of the frame sent
    /// to it until the frame shows.
    fn follow_frames_drawn(
        scene: &Scene<'_>,
        reports: Vec<FrameReport>,
    ) -> Vec<(PresentationTicket, OutputPresentationFeedback)> {
        let mut waiting = Vec::new();
        for report in reports {
            if let Some(dmabuf_feedback) = &report.dmabuf_feedback {
                scene.send_dmabuf_feedback(&report.output, dmabuf_feedback);
            }
            if let Some(ticket) = report.ticket {
                let feedback = scene.presentation_feedback(&report.output, &report.states);
                waiting.push((ticket, feedback));
            }
        }
        waiting
    }

    /// A frame showing nothing of the session went out: the locker hears
    /// the session is locked, and its surfaces on the outputs `drawn` get
    /// their frame callbacks.
    fn confirm_session_lock(&mut self, drawn: &[Output], time: Duration) {
        if !self.session_lock.is_locked() {
            return;
        }
        self.session_lock.confirm();
        for (output, surface) in self.session_lock.surfaces() {
            if drawn.contains(output) {
                send_frames_surface_tree(surface, output, time, Some(Duration::ZERO), |_, _| {
                    Some(output.clone())
                });
            }
        }
    }

    /// Draws a frame, then tells the windows and layer surfaces in it that
    /// they were shown; hidden windows get no frame callbacks, so they stop
    /// drawing.
    pub(crate) fn render(&mut self) {
        let started = Instant::now();
        // Timed frames due by the time this frame shows are let in first.
        let interval = crate::presentation::frame_interval(self.outputs.primary());
        let released =
            FramePacing::release_due(&self.client_roots(), crate::presentation::now() + interval);
        self.let_frames_go_on(released);
        self.prepare_frames();
        self.update_vrr();
        self.update_hdr();
        let prepared = started.elapsed();
        let scene = Scene::new(
            &self.window_manager,
            &self.toplevels,
            Drawn {
                frames: &self.frame_textures,
                taskbars: &self.taskbars,
                menus: &self.menus,
                backdrop: &self.backdrop,
                outline: &self.outline,
                tooltip: &self.tooltip,
                level_indicator: &self.level_indicator,
                config_banner: &self.config_banner,
                snap: &self.snap_overlay,
                xwayland: self.xwayland.as_ref(),
                lock: &self.session_lock,
                blur: self.config.settings.blur,
            },
            LayerMaps::new(&self.outputs),
        );
        let draws_pointer = self.backend.draws_pointer();
        let scene = if draws_pointer {
            scene.with_pointer(&self.cursor, self.pointer_location())
        } else {
            scene
        };
        let before_backend = Instant::now();
        let pass = self.backend.render(&scene);
        let backend_took = before_backend.elapsed();
        if self.backend.draws_on_its_own() {
            return;
        }
        self.debug_hooks.stall_if_asked();
        self.complete_frame(pass, (started, prepared, backend_took));
    }

    /// Follows a frame the backend drew: tells clients, the monitors' and
    /// the session lock's followers, and does what is due after a frame.
    pub(crate) fn complete_frame(
        &mut self,
        pass: RenderPass,
        (started, prepared, backend_took): (Instant, Duration, Duration),
    ) {
        let draws_pointer = self.backend.draws_pointer();
        let time = self.start_time.elapsed();
        let waiting = Self::follow_frames_drawn(&self.scene(), pass.reports);
        for (ticket, feedback) in waiting {
            self.presentation.wait(ticket, feedback);
        }
        for shown in pass.shown {
            self.presentation.report(shown);
        }
        self.tell_frames_drawn(&self.scene(), &pass.drawn, time);
        self.follow_render_result(pass.result);
        self.note_cleanup_frame();
        // What shows changed, and with it whether idle is inhibited.
        self.refresh_idle_inhibition();
        self.confirm_session_lock(&pass.drawn, time);
        // An animated pointer moves on by itself.
        if draws_pointer && self.cursor.is_animated() {
            self.schedule_render();
        }
        // A monitor refreshes when its page flips; other outputs refresh as
        // soon as they are drawn.
        if !matches!(self.backend, Backend::Drm(_)) {
            for output in self.outputs.iter().cloned().collect::<Vec<_>>() {
                self.output_refreshed(&output);
            }
        }
        self.follow_timed_frames();
        // Screen copies waiting for vaht to draw.
        let before_copies = Instant::now();
        self.copy_waiting_screens();
        let copying = before_copies.elapsed();
        // Windows opened, renamed or closed are announced as they show.
        let windows = self
            .window_manager
            .windows_top_down()
            .map(|window| (window.id(), window.title(), window.app_id()));
        self.toplevel_list.follow(
            windows,
            &mut ForeignToplevels {
                state: &mut self.protocols.foreign_toplevel_list,
            },
        );
        let facts = self.window_facts();
        self.toplevel_management.follow(facts, &self.display_handle);
        tracing::trace!("frame drawn");
        let total = started.elapsed();
        if total >= event_source::hold::LIMIT
            && let Some(skipped) = RateLimit::note_in(&SLOW_FRAMES, Instant::now())
        {
            tracing::warn!(
                skipped,
                preparing_milliseconds = log_fields::milliseconds(prepared),
                backend_milliseconds = log_fields::milliseconds(backend_took),
                copying_milliseconds = log_fields::milliseconds(copying),
                other_milliseconds = log_fields::milliseconds(
                    total
                        .saturating_sub(prepared)
                        .saturating_sub(backend_took)
                        .saturating_sub(copying)
                ),
                "a frame took long to prepare, draw and follow up"
            );
        }
        // The first frame is out: now text is laid out once in each typeface.
        if std::mem::take(&mut self.due_later.fonts_warm) {
            self.warm_fonts();
        }
    }

    /// Follows what the render thread says.
    pub(crate) fn follow_render_event(&mut self, event: RenderEvent) {
        match event {
            RenderEvent::SnapshotWanted { frame, outputs } => {
                self.backend.pictures_wanted(frame, outputs);
                self.render();
            }
            RenderEvent::FrameDrawn(done) => {
                let started = Instant::now();
                let pass = self.backend.drawn(*done);
                self.complete_frame(pass, (started, Duration::ZERO, Duration::ZERO));
            }
            RenderEvent::CaptureDone { ticket, result } => {
                self.backend.capture_done(ticket, result);
                self.run_capture_waiter(ticket);
            }
            RenderEvent::CaptureIntoDone { ticket, result } => {
                if let Backend::Drm(backend) = &mut self.backend {
                    backend.capture_into_done(ticket, result);
                }
                self.run_capture_waiter(ticket);
            }
            RenderEvent::Outputs(events) => {
                if let Backend::Drm(backend) = &mut self.backend {
                    backend.note_outputs(&events);
                }
                self.handle_output_events(events);
            }
            RenderEvent::FrameShown { key, shown } => {
                if let Some(shown) = shown {
                    self.presentation.report(shown);
                }
                self.refresh_output_known_as(key);
            }
            RenderEvent::WaitOver(key) => self.refresh_output_known_as(key),
            RenderEvent::ModeRefused { key, mode } => self.follow_mode_refused(key, mode),
            RenderEvent::HdrChanged(key) => {
                if let Some(output) = self.drm_output_known_as(key) {
                    self.protocols.color_management.output_changed(&output);
                }
            }
            RenderEvent::DmabufImported {
                ticket,
                is_imported,
            } => {
                if let Backend::Drm(backend) = &mut self.backend {
                    backend.dmabuf_imported(ticket, is_imported);
                }
            }
            RenderEvent::Headsets { node, headsets } => {
                if let Backend::Drm(backend) = &mut self.backend {
                    backend.headsets(node, &headsets);
                }
            }
            RenderEvent::LeaseReady {
                node,
                connector,
                builder,
            } => {
                if let Backend::Drm(backend) = &mut self.backend {
                    backend.lease_ready(node, connector, builder);
                }
            }
            RenderEvent::Stopped => {
                if self.is_running {
                    tracing::error!("the render thread stopped");
                    self.is_running = false;
                }
            }
        }
    }

    /// Runs what waits for capture `ticket`, if anything does.
    fn run_capture_waiter(&mut self, ticket: u64) {
        if let Some(then) = self.capture_waiters.remove(&ticket) {
            then(self);
        }
    }

    /// Returns the output the DRM backend's render thread knows as `key`.
    fn drm_output_known_as(&self, key: OutputKey) -> Option<Output> {
        match &self.backend {
            Backend::Drm(backend) => backend.output_for(key),
            Backend::Winit(_) | Backend::Headless(_) => None,
        }
    }

    /// Follows the output known as `key` refreshing.
    fn refresh_output_known_as(&mut self, key: OutputKey) {
        if let Some(output) = self.drm_output_known_as(key) {
            self.output_refreshed(&output);
        }
    }

    /// Follows a monitor that would not take the mode the output was given:
    /// the output goes back to the mode it is in, and the layout follows.
    fn follow_mode_refused(&mut self, key: OutputKey, mode: smithay::output::Mode) {
        let Some(output) = self.drm_output_known_as(key) else {
            return;
        };
        tracing::warn!(output = output.name(), ?mode, "the monitor kept its mode");
        output.change_current_state(Some(mode), None, None, None);
        // The layout is made again with the mode the monitor has; asking
        // for the refused one again would only be refused again.
        let changes = self
            .outputs
            .configure(&self.config.outputs, &mut crate::outputs::LayoutOnly);
        self.follow_output_changes(&changes);
    }

    /// Runs `then` once capture `pending` is ready to be taken: once the
    /// GPU has drawn it, or the render thread says it is.
    pub(crate) fn when_capture_done(
        &mut self,
        name: &'static str,
        readiness: Readiness,
        then: impl FnOnce(&mut Self) + 'static,
    ) {
        match readiness {
            Readiness::Remote(ticket) => {
                self.capture_waiters.insert(ticket, Box::new(then));
            }
            Readiness::Gpu(point) => self.when_gpu_done(name, &point, then),
        }
    }

    /// Returns what programs managing windows are told of each placed
    /// window, in the order they opened.
    fn window_facts(&self) -> Vec<(WindowId, WindowFacts<Output>)> {
        let focused = self.window_manager.focused();
        let mut facts: Vec<_> = self
            .window_manager
            .windows_top_down()
            .filter(|window| window.is_placed())
            .map(|window| {
                let area = window.content_area();
                let states = ToplevelStates {
                    covering: match window.placement() {
                        Placement::Maximized { .. } => Covering::Maximized,
                        Placement::Fullscreen { .. } => Covering::Fullscreen,
                        Placement::Floating | Placement::Tiled { .. } => Covering::Placed,
                    },
                    is_minimized: window.state().is_minimized,
                    is_activated: focused == Some(window.id()),
                };
                let outputs = self
                    .outputs
                    .iter()
                    .filter(|output| Outputs::geometry(output).overlaps(area))
                    .cloned()
                    .collect();
                let facts = WindowFacts {
                    title: window.title().to_owned(),
                    app_id: window.app_id().to_owned(),
                    states,
                    outputs,
                };
                (window.id(), facts)
            })
            .collect();
        facts.sort_by_key(|(window, _)| *window);
        facts
    }

    /// Carries out what a program managing windows asked of `window`.
    pub(crate) fn carry_out_toplevel_request(&mut self, window: WindowId, asked: &HandleRequest) {
        let Some(target) = self.window_manager.window(window) else {
            return;
        };
        let placement = target.placement();
        let is_maximized = matches!(placement, Placement::Maximized { .. });
        let is_fullscreen = matches!(placement, Placement::Fullscreen { .. });
        let is_minimized = target.state().is_minimized;
        let action = match asked {
            HandleRequest::Activate | HandleRequest::Minimize(false) => {
                self.window_manager.activate(window);
                None
            }
            HandleRequest::Minimize(true) => {
                (!is_minimized).then_some(WindowManagerAction::Minimize)
            }
            HandleRequest::Maximize(wants) => {
                (*wants != is_maximized).then_some(WindowManagerAction::Maximize(Axes::Both))
            }
            HandleRequest::Fullscreen(wants) => {
                (*wants != is_fullscreen).then_some(WindowManagerAction::Fullscreen)
            }
            HandleRequest::Close => Some(WindowManagerAction::Close),
        };
        if let Some(action) = action {
            self.window_manager.run(&action, Some(window));
        }
        self.schedule_render();
    }

    /// Puts each monitor into HDR or out of it as its `hdr` setting says,
    /// telling programs watching it when it changed.
    fn update_hdr(&mut self) {
        let Backend::Drm(backend) = &mut self.backend else {
            return;
        };
        for output in self.outputs.iter() {
            let request = self.outputs.hdr_of(output, &self.config.outputs);
            backend.set_hdr(output, request);
        }
    }

    /// Turns each monitor's variable refresh on or off as its `vrr` setting
    /// says, with a fullscreen window on top there or not.
    fn update_vrr(&mut self) {
        let Backend::Drm(backend) = &mut self.backend else {
            return;
        };
        for output in self.outputs.iter() {
            let area = Outputs::geometry(output);
            let is_fullscreen = self
                .window_manager
                .shown_top_down()
                .find(|window| {
                    self.outputs
                        .most_overlapping(window.content_area())
                        .is_some_and(|on| on == output)
                        && area.intersection(window.content_area()).is_some()
                })
                .is_some_and(|window| window.placement().is_fullscreen());
            let top = if is_fullscreen {
                TopWindow::Fullscreen
            } else {
                TopWindow::Other
            };
            let vrr = self.outputs.vrr_of(output, &self.config.outputs);
            backend.set_vrr(output, vrr, top);
        }
    }

    /// Brings every frame's pixels up to date with what it shows; drawing a
    /// frame and taking a screenshot both start here, so a screenshot shows
    /// the same as the screen would.
    pub(crate) fn prepare_frames(&mut self) {
        // Panels are painted at the scale of the screen they are shown on.
        self.typesetter.set_scale(self.outputs.ui_scale());
        self.window_manager
            .paint_frames(&self.config.style, (&mut self.typesetter, &mut self.icons));
        self.frame_textures
            .update(&self.window_manager, &self.config.style, &self.ledger);
        self.sync_taskbars();
        let outputs = &self.outputs;
        let has_resized = self.taskbars.prepare(
            |name| {
                outputs
                    .named(name)
                    .map_or_else(|| outputs.primary_geometry(), Outputs::geometry)
            },
            (&self.window_manager, &self.config.settings.taskbar),
            &self.config.style,
            (&mut self.typesetter, &mut self.icons),
        );
        if has_resized {
            // A taskbar took or gave up a row: maximized windows follow.
            self.refresh_output_area();
        }
        self.menus.prepare(&self.config.style, &mut self.typesetter);
        let output_areas: Vec<_> = self.outputs.iter().map(Outputs::geometry).collect();
        self.config_banner
            .prepare(&output_areas, &mut self.typesetter);
        self.backdrop
            .prepare(&output_areas, &self.window_manager, self.typesetter.scale());
        self.outline.update(
            self.window_manager.outline(),
            &self.config.style,
            self.typesetter.scale(),
        );
        self.snap_overlay.update(&self.window_manager);
        self.cursor.prepare(self.start_time.elapsed());
    }

    /// Starts managing the window of a new xdg-shell toplevel.
    ///
    /// A program may give its surface a new toplevel in place of the one it
    /// destroyed (Wine does when a window gains a caption), which is the
    /// same window to the person using it: it takes the focus only if the
    /// old one had it, and is placed where the old one was, below the
    /// window that was above it.
    pub(crate) fn add_window(&mut self, surface: ToplevelSurface) {
        let successor = self.toplevels.take_succession_of(surface.wl_surface());
        let window = match &successor {
            Some(removed) => self.window_manager.add_window_on(
                &self.config.settings,
                &self.ledger,
                removed.standing.workspace,
                removed.was_focused,
            ),
            None => self
                .window_manager
                .add_window(&self.config.settings, &self.ledger),
        };
        if let Some(removed) = &successor {
            if let Some(above) = removed.standing.above {
                self.window_manager.place_below(window, above);
            }
            self.window_manager
                .give_focus_place(window, removed.standing.focus_place);
        }
        let mut toplevel = Toplevel::from_xdg(surface);
        toplevel.place_near(successor.map(|removed| removed.standing.center));
        self.toplevels.insert(window, toplevel, &self.ledger);
    }

    /// Stops managing the window whose root surface is `surface`.
    pub(crate) fn remove_window(&mut self, surface: &WlSurface) {
        if let Some(window) = self.toplevels.remove(surface) {
            let succession = self.succession_of(window, surface);
            self.toplevels.expect_successor(succession);
            self.window_manager.remove_window(window);
        }
    }

    /// Returns what the next toplevel of `surface` takes from `window`,
    /// which is going: where it was and whether it had the focus. Only a
    /// Wayland window's surface outlives it.
    fn succession_of(&self, window: WindowId, surface: &WlSurface) -> Option<Succession> {
        let removed = self.window_manager.window(window)?;
        let area = removed.content_area();
        Some(Succession::new(
            surface.clone(),
            self.window_manager.focused() == Some(window),
            Standing {
                workspace: removed.workspace(),
                center: area.loc + Point::from((area.size.w / 2, area.size.h / 2)),
                above: self.window_manager.window_above(window),
                focus_place: self.window_manager.focus_place_of(window),
            },
        ))
    }

    /// Returns the window attached to the drag and drop in progress
    /// (`xdg_toplevel_drag_v1`), with where the pointer holds it, if one
    /// is.
    pub(crate) fn dragged_window(&self) -> Option<(WindowId, Point<i32, Logical>)> {
        let source = self.dragged_source.as_ref()?;
        let attached = self.protocols.toplevel_drags.attached_to(source)?;
        let window = self.toplevels.window_of(&attached.surface)?;
        Some((window, attached.offset))
    }

    /// Moves the window attached to the drag in progress, if there is one,
    /// so the pointer holds it where its program said: as the pointer
    /// moves, and as it maps.
    pub(crate) fn follow_toplevel_drag(&mut self) {
        let Some((window, offset)) = self.dragged_window() else {
            return;
        };
        let corner = self.pointer_location().to_i32_round() - offset;
        if self.window_manager.move_content_to(window, corner) {
            self.settle();
            self.schedule_render();
        }
    }

    /// Updates what is known of a surface after its client commits it.
    pub(crate) fn handle_commit(&mut self, surface: &WlSurface) {
        if !is_sync_subsurface(surface) {
            let mut root = surface.clone();
            while let Some(parent) = get_parent(&root) {
                root = parent;
            }
            self.commit_window(&root, surface == &root);
        }
        if self.layer_maps().commit(surface) {
            self.refresh_layer_keyboard();
            self.refresh_output_area();
        }
        self.popups.commit(surface);
        if let Some(PopupKind::Xdg(popup)) = self.popups.find_popup(surface)
            && !popup.is_initial_configure_sent()
            && let Err(error) = popup.send_configure()
        {
            tracing::warn!(
                error = &error as &dyn std::error::Error,
                "could not configure a popup"
            );
        }
        self.schedule_render();
    }

    /// Updates layer surfaces after `surface`, one of them, is gone.
    pub(crate) fn remove_layer_surface(&mut self, surface: &WlSurface) {
        self.layers.unmap(surface);
        self.refresh_layer_keyboard();
        self.refresh_output_area();
        self.schedule_render();
    }

    /// Delivers one input event; absolute motion spans every output.
    pub(crate) fn handle_input<B: InputBackend>(&mut self, event: InputEvent<B>) {
        self.handle_input_within(event, None);
    }

    /// Tells pagers of the workspaces, if anything about them changed.
    fn announce_workspaces(&mut self) {
        let current = self.window_manager.current_workspace();
        let last = self.window_manager.workspaces().count();
        let workspaces = self
            .window_manager
            .workspaces()
            .enumerate()
            .map(|(index, (workspace, name))| WorkspaceFacts {
                name: name.to_owned(),
                is_active: workspace == current,
                is_last: index + 1 == last,
            })
            .collect();
        let outputs = self.outputs.iter().cloned().collect();
        self.protocols
            .workspace_pager
            .follow(workspaces, outputs, &self.display_handle);
    }

    /// Carries out what a pager asked at its commit, in order.
    pub(crate) fn carry_out_workspace_requests(&mut self, asked: Vec<WorkspaceRequest>) {
        for request in asked {
            match request {
                WorkspaceRequest::Activate(index) => {
                    if let Some(number) = std::num::NonZeroUsize::new(index + 1) {
                        self.window_manager.run(
                            &WindowManagerAction::Workspace(WorkspaceTarget::Numbered(number)),
                            None,
                        );
                    }
                }
                WorkspaceRequest::Remove(index) => {
                    if index + 1 == self.window_manager.workspaces().count() {
                        self.window_manager
                            .run(&WindowManagerAction::RemoveLastWorkspace, None);
                    }
                }
                WorkspaceRequest::Create(name) => self.window_manager.add_workspace_named(&name),
            }
        }
        self.schedule_render();
    }

    /// Tells programs arranging outputs of the outputs, if anything about
    /// them changed.
    fn announce_outputs(&mut self) {
        let connected = self
            .outputs
            .connected()
            .map(|output| {
                let is_enabled = self.outputs.iter().any(|on| on == output);
                (output.clone(), HeadState::of(output, is_enabled))
            })
            .collect();
        self.output_controls
            .management
            .follow(connected, &self.display_handle);
    }

    /// Arranges the outputs as a program asked: each of `wanted` on, as
    /// asked, or off; or only checks that it could (`is_test`). Returns
    /// whether it could: at least one output stays on, each mode asked
    /// for is one the output has, and each scale is from 0.25 to 8.
    pub(crate) fn apply_output_configuration(
        &mut self,
        wanted: &[(Output, Option<HeadRequest>)],
        is_test: bool,
    ) -> bool {
        if wanted.iter().all(|(_, asked)| asked.is_none()) {
            return false;
        }
        let mut entries = Vec::new();
        for (output, asked) in wanted {
            let mut entry = OutputEntry::for_connector(&output.name());
            entry.primary = output == self.outputs.primary();
            let identity = Outputs::identity(output);
            if let Some(written) = self.config.outputs.entry_for(identity.as_identity()) {
                entry.vrr = written.vrr;
            }
            let Some(asked) = asked else {
                entry.enabled = false;
                entries.push(entry);
                continue;
            };
            let scale = asked
                .scale
                .unwrap_or_else(|| output.current_scale().fractional_scale());
            let Some(scale) = OutputScale::new(scale) else {
                return false;
            };
            entry.scale = Some(scale);
            let mode = asked.mode.or_else(|| {
                output
                    .current_mode()
                    .map(|mode| (mode.size.w, mode.size.h, Some(mode.refresh)))
            });
            if let Some((width, height, refresh)) = mode {
                let is_offered = output.modes().iter().any(|offered| {
                    offered.size.w == width
                        && offered.size.h == height
                        && refresh.is_none_or(|refresh| offered.refresh == refresh)
                });
                if !is_offered {
                    return false;
                }
                entry.mode = Some(OutputMode {
                    width,
                    height,
                    refresh_millihertz: refresh,
                });
            }
            let position = asked.position.unwrap_or_else(|| output.current_location());
            entry.position = Some([position.x, position.y]);
            entry.transform = OutputTransform::from_smithay(
                asked
                    .transform
                    .unwrap_or_else(|| output.current_transform()),
            );
            entries.push(entry);
        }
        if is_test {
            return true;
        }
        let settings = self.config.outputs.exactly(entries);
        let changes = self.outputs.arrange_exactly(&settings, &mut self.backend);
        self.follow_output_changes(&changes);
        tracing::info!("outputs arranged as a program asked");
        true
    }

    /// Notes that the user did something: idle timers start over, and
    /// outputs turned off come on again.
    pub(crate) fn note_activity(&mut self) {
        self.protocols.idle_notifier.notify_activity(&self.seat);
        for output in self.output_controls.power.wake_all() {
            tracing::info!(output = output.name(), "output woken by input");
            self.power_backend(&output, true);
        }
    }

    /// Turns `output` on or off (`is_on`), as a program asked.
    pub(crate) fn set_output_power(&mut self, output: &Output, is_on: bool) {
        if self.output_controls.power.set(output, is_on) {
            tracing::info!(output = output.name(), is_on, "output power changed");
            self.power_backend(output, is_on);
        }
    }

    /// Wakes or sleeps `output`'s monitor (`is_on`), where there is one.
    fn power_backend(&mut self, output: &Output, is_on: bool) {
        self.backend.set_power(output, is_on);
        self.schedule_render();
    }

    /// Delivers one input event; absolute motion spans `absolute_area`
    /// (global coordinates), or every output without it.
    pub(crate) fn handle_input_within<B: InputBackend>(
        &mut self,
        event: InputEvent<B>,
        absolute_area: Option<Rectangle<i32, Logical>>,
    ) {
        // Any input is the user being there; a switch flipping is not
        // (closing the lid is the user leaving).
        if !matches!(event, InputEvent::SwitchToggle { .. }) {
            // The input that wakes a locked session's screens may do only
            // that.
            if self.follow_locked_input(LockedInput::of(&event)) {
                return;
            }
            self.note_activity();
        }
        // A key typed right after a binding moved focus goes where it went.
        self.settle();
        #[expect(
            clippy::wildcard_enum_match_arm,
            reason = "the rest go to touch::handle, tablet::handle and gestures::forward, \
                      which take touches, tablets and gestures"
        )]
        match event {
            InputEvent::Keyboard { event } => {
                crate::input_latency::note(
                    "key",
                    event.key_code().raw(),
                    event.state() == KeyState::Pressed,
                    event.time(),
                );
                self.activate_keymap(None);
                self.press_key(
                    KeyboardSource::Physical,
                    event.key_code(),
                    event.state(),
                    event.time(),
                );
            }
            InputEvent::PointerMotion { event } => {
                let delta = event.delta();
                self.send_relative_motion(&RelativeMotionEvent {
                    delta,
                    delta_unaccel: event.delta_unaccel(),
                    time: event.time(),
                });
                let from = self.pointer_location();
                let to = self.constrained_motion(from, delta);
                let location = self.outputs.clamp(from, to);
                self.move_pointer_to(location, event.time());
                self.activate_pointer_constraint_under(location);
            }
            InputEvent::PointerMotionAbsolute { event } => {
                let area = absolute_area.unwrap_or_else(|| self.outputs.bounds());
                let location = event.position_transformed(area.size) + area.loc.to_f64();
                self.move_pointer_to(location, event.time());
            }
            InputEvent::PointerButton { event } => self.handle_pointer_button::<B>(&event),
            InputEvent::PointerAxis { event } => self.handle_pointer_axis::<B>(&event),
            InputEvent::SwitchToggle { event } => {
                let switch = match event.switch() {
                    Some(Switch::Lid) => Some(SwitchKind::Lid),
                    Some(Switch::TabletMode) => Some(SwitchKind::TabletMode),
                    // A switch libinput knows and vaht does not.
                    _ => None,
                };
                if let Some(switch) = switch {
                    let is_on = event.state() == SwitchState::On;
                    let flip = SwitchFlip::new(switch, is_on);
                    tracing::info!(?flip, "switch flipped");
                    if switch == SwitchKind::Lid {
                        if !is_on {
                            self.note_activity();
                        }
                        let changes = self.outputs.set_lid_closed(
                            is_on,
                            &self.config.outputs,
                            &mut self.backend,
                        );
                        self.follow_output_changes(&changes);
                    }
                    if let Some(command) = self.config.bindings.switch(flip).cloned() {
                        let focused = self.window_manager.focused();
                        self.execute(&command, &mut ExecutionContext::for_window(focused));
                    }
                }
            }
            other => {
                if touch::handle(self, &other, absolute_area)
                    || tablet::handle(self, &other, absolute_area)
                {
                    return;
                }
                let pointer = self
                    .seat
                    .get_pointer()
                    .expect("the seat gets a pointer at startup");
                // A client that is gone cannot be told, and needs nothing more.
                let _ = gestures::forward(self, &pointer, &other);
            }
        }
    }

    /// Sends a key from a virtual keyboard, read with that keyboard's own
    /// keymap (or the seat's, when it sent none).
    pub(crate) fn handle_virtual_key(&mut self, event: &VirtualKeyboardKeyEvent) {
        if self.follow_locked_input(LockedInput::key(
            event.key_code().raw(),
            event.state() == KeyState::Pressed,
        )) {
            return;
        }
        self.note_activity();
        self.settle();
        let device = event.device();
        self.activate_keymap(device.keymap());
        self.press_key(
            device.source(),
            event.key_code(),
            event.state(),
            event.time(),
        );
    }

    /// Releases every key a virtual keyboard still holds; it is going away.
    pub(crate) fn release_virtual_keys(&mut self, source: KeyboardSource) {
        let keyboard = self
            .seat
            .get_keyboard()
            .expect("the seat gets a keyboard at startup");
        keyboard.release_source(self, source);
    }

    /// Sets the modifier state a virtual keyboard asks for: `masks` are its
    /// depressed, latched and locked modifiers and its layout group, relative
    /// to its `keymap` (or the seat's).
    pub(crate) fn set_virtual_modifiers(&mut self, keymap: Option<KeymapFile>, masks: [u32; 4]) {
        self.activate_keymap(keymap);
        let [depressed, latched, locked, group] = masks;
        let keyboard = self
            .seat
            .get_keyboard()
            .expect("the seat gets a keyboard at startup");
        keyboard.with_xkb_state(self, |mut context| {
            context.set_modifier_mask(depressed, latched, locked, group);
        });
        if depressed == 0 {
            self.window_manager.modifiers_released();
        }
    }

    /// Runs `command` in `context`.
    pub(crate) fn execute(&mut self, command: &Command, context: &mut ExecutionContext<'_>) {
        match command {
            Command::Run(action) => self.run_action(action, context),
            Command::Sequence(commands) => {
                for command in commands {
                    self.execute(command, context);
                }
            }
            // The key handling repeats it; here it runs once.
            Command::Repeat { command, .. } => self.execute(command, context),
            Command::Toggle(toggle) => self.execute(toggle.next(), context),
            Command::If {
                condition,
                then,
                otherwise,
            } => {
                let window = context.window.and_then(|id| self.window_manager.window(id));
                let current = self.window_manager.current_workspace();
                if condition.holds(window, current) {
                    self.execute(then, context);
                } else if let Some(otherwise) = otherwise {
                    self.execute(otherwise, context);
                }
            }
            Command::ForEach { windows, command } => {
                let current = self.window_manager.current_workspace();
                let matching: Vec<WindowId> = self
                    .window_manager
                    .windows_top_down()
                    .filter(|window| window.is_placed() && windows.matches(window, current))
                    .map(Window::id)
                    .collect();
                for window in matching {
                    self.execute(command, &mut ExecutionContext::for_window(Some(window)));
                }
            }
            Command::Delay(delay) => self.run_later(delay, context.window),
        }
    }

    /// Runs `delay`'s command for `window` once its time is up; running it
    /// again before then puts it off.
    fn run_later(&mut self, delay: &Delay, window: Option<WindowId>) {
        // Never inside a delay's own callback: that runs only its command.
        self.delays
            .retain(|(pending, timer)| !pending.is(delay) && !timer.has_fired());
        let command = delay.command.clone();
        let timer = Timer::once(
            &self.loop_handle,
            &self.ledger,
            delay.wait,
            move |compositor| {
                compositor.execute(&command, &mut ExecutionContext::for_window(window));
                compositor.schedule_render();
            },
        );
        match timer {
            Ok(timer) => self.delays.push((delay.clone(), timer)),
            Err(error) => tracing::warn!(%error, "a delayed command could not wait"),
        }
    }

    /// Starts `drag` on `window` with the pointer button held since `start`.
    pub(crate) fn start_window_grab(
        &mut self,
        window: WindowId,
        drag: WindowDrag,
        start: GrabStartData<Self>,
        serial: Serial,
    ) {
        if self.window_manager.window(window).is_none() {
            return;
        }
        // The grab first: setting it ends any drag under way, as when a
        // program asks twice (Steam does), which must not end this one.
        let location = start.location;
        self.set_grab(WindowGrab::drag(window, drag, start, serial));
        self.window_manager.begin_drag(window, drag, location);
    }

    /// Passes a client's `request` for the window of `surface` on to the
    /// window manager; the client hears back even when nothing changes, as
    /// xdg-shell requires.
    pub(crate) fn honor_client_request(
        &mut self,
        surface: &ToplevelSurface,
        request: ClientRequest,
    ) {
        let Some(window) = self.toplevels.window_of(surface.wl_surface()) else {
            return;
        };
        if !self.window_manager.honor(window, request)
            && let Some(toplevel) = self.toplevels.get(window)
        {
            toplevel.acknowledge();
        }
    }

    /// Starts `drag` on the window of `surface`, as its client asks, if the
    /// request is genuine: the pointer button behind `serial` is still
    /// held, on a surface of the same client. Anything else is a stale or
    /// forged request, and is ignored.
    pub(crate) fn start_requested_drag(
        &mut self,
        surface: &ToplevelSurface,
        seat: &WlSeat,
        serial: Serial,
        drag: WindowDrag,
    ) {
        let Some(pointer) = Seat::<Self>::from_resource(seat).and_then(|seat| seat.get_pointer())
        else {
            return;
        };
        let Some(start) = pointer
            .grab_start_data()
            .filter(|_| pointer.has_grab(serial))
        else {
            return;
        };
        let is_same_client = start
            .focus
            .as_ref()
            .is_some_and(|(focus, _)| focus.id().same_client_as(&surface.wl_surface().id()));
        if let Some(window) = self.toplevels.window_of(surface.wl_surface())
            && is_same_client
        {
            self.start_window_grab(window, drag, start, serial);
        }
    }

    /// Keeps `popup` within its window's output, flipping or sliding it as
    /// its positioner allows.
    pub(crate) fn unconstrain_popup(&self, popup: &PopupSurface) {
        let kind = PopupKind::Xdg(popup.clone());
        let Some(location) = find_popup_root_surface(&kind)
            .ok()
            .and_then(|root| self.toplevels.window_of(&root))
            .and_then(|window| self.window_manager.window(window))
            .map(Window::location)
        else {
            return;
        };
        // The positioner works relative to the popup's parent.
        let mut target = self
            .outputs
            .at(location.to_f64())
            .map_or_else(|| self.outputs.primary_geometry(), Outputs::geometry);
        target.loc -= get_popup_toplevel_coords(&kind);
        target.loc -= location;
        popup.with_pending_state(|state| {
            state.geometry = state.positioner.get_unconstrained_geometry(target);
        });
    }

    /// Returns the parts of each output windows can be placed in: all of
    /// it, and what panels, the taskbar among them, leave free.
    fn output_areas(&self) -> OutputAreas {
        let area_of = |output: &Output| {
            let whole = Outputs::geometry(output);
            let usable = OutputLayers::new(output, whole).usable_area();
            let usable = match self.taskbars.on_output(&output.name()) {
                Some(taskbar) => {
                    taskbar.reserve(usable, whole, self.config.style.metrics().taskbar_height)
                }
                None => usable,
            };
            OutputArea { whole, usable }
        };
        OutputAreas::new(
            area_of(self.outputs.primary()),
            self.outputs.others().map(area_of).collect(),
        )
        .named(
            std::iter::once(self.outputs.primary())
                .chain(self.outputs.others())
                .map(Output::name)
                .collect(),
        )
    }

    /// Puts a taskbar on each output that has one by the settings, for the
    /// output areas about to be worked out, which then take their room;
    /// returns whether any came or went.
    fn sync_taskbars_quietly(&mut self) -> bool {
        let main = self.taskbar_output().name();
        let others: Vec<String> = self.outputs.iter().map(Output::name).collect();
        let has_changed = self
            .taskbars
            .follow_outputs(&main, others.iter().map(String::as_str));
        if has_changed {
            self.start_taskbar_services();
        }
        has_changed
    }

    /// Puts a taskbar on each output that has one by the settings, the
    /// windows kept off those that came.
    fn sync_taskbars(&mut self) {
        if self.sync_taskbars_quietly() {
            self.refresh_output_area();
        }
    }

    /// Returns the output the main taskbar shows on: the one the settings
    /// name, or the primary one.
    fn taskbar_output(&self) -> &Output {
        self.config
            .settings
            .taskbar
            .output
            .as_deref()
            .and_then(|name| self.outputs.named(name))
            .unwrap_or_else(|| self.outputs.primary())
    }

    /// Returns the connector of the output `target` names, from the one
    /// the taskbar shows on; none if there is no such head.
    fn taskbar_output_named(&self, target: &TaskbarOutput) -> Option<String> {
        let head = match target {
            TaskbarOutput::Connector(connector) => return Some(connector.clone()),
            TaskbarOutput::Head(head) => *head,
        };
        let areas = Self::bare_output_areas(&self.outputs);
        let from = areas.at(Outputs::geometry(self.taskbar_output()).loc);
        let to = areas.target(from, head)?;
        std::iter::once(self.outputs.primary())
            .chain(self.outputs.others())
            .find(|output| Outputs::geometry(output) == to.whole)
            .map(Output::name)
    }

    /// Returns each of `outputs` whole, before panels take any of it.
    fn bare_output_areas(outputs: &Outputs) -> OutputAreas {
        let area_of = |output: &Output| {
            let whole = Outputs::geometry(output);
            OutputArea {
                whole,
                usable: whole,
            }
        };
        OutputAreas::new(
            area_of(outputs.primary()),
            outputs.others().map(area_of).collect(),
        )
    }

    /// Draws the time anew, and wakes vaht when it next changes: the
    /// taskbar's clock's moment came, or the time of day jumped.
    pub(crate) fn show_time_change(&mut self) {
        self.schedule_render();
        self.schedule_clock();
    }

    /// Watches the directories of desktop entries, so a program installed or
    /// an entry edited while vaht runs shows its icon without a reload.
    fn watch_desktop_entries(&mut self) {
        match crate::entry_watch::EntryWatch::start(
            &self.loop_handle,
            &self.ledger,
            self.icons.data_directories(),
        ) {
            Ok(watch) => self.entry_watch = Some(watch),
            Err(error) => tracing::debug!(
                error = &error as &dyn std::error::Error,
                "not watching the desktop entries; a reload looks at them again"
            ),
        }
    }

    /// Forgets what the icon store found, and has the taskbars look again,
    /// so icons and entries installed or changed since show.
    pub(crate) fn forget_desktop_entries(&mut self) {
        self.icons.forget();
        self.warm_menu_icons();
        for taskbar in self.taskbars.iter_mut() {
            taskbar.forget_icons();
        }
        self.schedule_render();
    }

    /// Returns an icon store that finds icons on a thread of its own and
    /// has the compositor look at what it found, once for any number of
    /// icons found together.
    fn icons_in_background(mailbox: &Mailbox) -> vaht_ui::IconStore {
        let is_posted = Arc::new(AtomicBool::new(false));
        let mailbox = mailbox.clone();
        vaht_ui::IconStore::from_environment().in_background(move || {
            if !is_posted.swap(true, Ordering::AcqRel) {
                let is_posted = Arc::clone(&is_posted);
                mailbox.post("icons found", move |state| {
                    is_posted.store(false, Ordering::Release);
                    state.icons_arrived();
                });
            }
        })
    }

    /// Takes in the icons the store's thread found, and has what shows
    /// them (taskbars; window frames, which look their icons up as they
    /// are painted) show them.
    fn icons_arrived(&mut self) {
        if self.icons.receive() {
            for taskbar in self.taskbars.iter_mut() {
                taskbar.forget_icons();
            }
            // An open menu is made with the icons found when it opened.
            if let Some(snapshot) = self.menus.snapshot() {
                self.reopen_menus(&snapshot);
            }
            self.schedule_render();
        } else {
            // Nothing found, but the work is done: a pass reports what waited
            // for that.
            self.schedule_capture_render();
        }
    }

    /// Returns how much is being found or painted on threads, or waits to
    /// be, that what shows will show when it is done.
    pub(crate) fn background_work(&self) -> usize {
        self.icons.pending() + self.backdrop.pending()
    }

    /// Has the typesetter lay text out once in each typeface the style
    /// uses, so the first of each is not paid for by a frame or a tooltip.
    fn warm_fonts(&mut self) {
        self.typesetter.warm(&self.config.style.fonts());
    }

    /// Has the store start finding the icons the menus show, so they are
    /// there when a menu opens: a menu is made with the icons found by
    /// then.
    fn warm_menu_icons(&mut self) {
        self.named_icons_for_menus((&[], &[]));
    }

    /// Starts what the taskbar keeps running: its clock's alarm and its
    /// tray, as it shows them.
    fn start_taskbar_services(&mut self) {
        self.schedule_clock();
        self.taskbars
            .start_tray(EventLoopHandles::new(&self.loop_handle, &self.ledger));
    }

    /// Wakes vaht when a taskbar's clock next changes, if one shows.
    pub(crate) fn schedule_clock(&mut self) {
        self.taskbars.schedule_clock(
            &ZonedDateTime::now(),
            EventLoopHandles::new(&self.loop_handle, &self.ledger),
        );
    }

    /// Hands a wheel turn of `steps` (in 120ths of a notch, positive down)
    /// to the tray item under the pointer; returns whether one was there.
    fn scroll_tray_item(&mut self, steps: Option<f64>, notches: i32) -> bool {
        let location = self.pointer_location();
        let Some(PointerTarget::Taskbar(Some(TaskbarHit::TrayItem(item)))) =
            self.scene().target_at(location)
        else {
            return false;
        };
        if steps.is_some() && notches != 0 {
            self.taskbars
                .act_on_tray(item, TrayAction::Scroll(notches), location);
        }
        true
    }

    /// Lets go of a held taskbar button with the pointer at `location`,
    /// doing what clicking it means if the pointer is still on it.
    fn release_taskbar_button(&mut self, location: Point<f64, Logical>) {
        let Some(clicked) = self
            .taskbars
            .iter_mut()
            .find_map(|taskbar| taskbar.release(location))
        else {
            return;
        };
        tracing::debug!(?clicked, "taskbar button clicked");
        match clicked {
            TaskbarHit::WorkspacePrevious => self.window_manager.run(
                &WindowManagerAction::Workspace(WorkspaceTarget::Previous),
                None,
            ),
            TaskbarHit::WorkspaceNext => self
                .window_manager
                .run(&WindowManagerAction::Workspace(WorkspaceTarget::Next), None),
            TaskbarHit::WindowPrevious | TaskbarHit::WindowNext => {
                // Through the windows the window list shows, in its order.
                let cycle = WindowCycle {
                    windows: self.config.settings.taskbar.window_list.show.clone(),
                    order: CycleOrder::Opening,
                };
                let action = if clicked == TaskbarHit::WindowNext {
                    WindowManagerAction::NextWindow(cycle)
                } else {
                    WindowManagerAction::PreviousWindow(cycle)
                };
                self.window_manager.run(&action, None);
            }
            TaskbarHit::Entry(window) => self.window_manager.activate_or_minimize(window),
            // Never held down: neither is a button, and tray items act as
            // they are pressed.
            TaskbarHit::WorkspaceName | TaskbarHit::Clock | TaskbarHit::TrayItem(_) => {}
        }
        self.schedule_render();
    }

    /// Moves the pointer to `position` on `surface`, as its client asks
    /// with the serial of the pointer's last entering one of its surfaces
    /// (`pointer-warp`); refused unless `surface` has the pointer and the
    /// position is on it.
    pub(crate) fn warp_pointer(
        &mut self,
        surface: &WlSurface,
        position: Point<f64, Logical>,
        serial: Serial,
    ) {
        let pointer = self
            .seat
            .get_pointer()
            .expect("the seat gets a pointer at startup");
        let under = self
            .scene()
            .target_at(self.pointer_location())
            .and_then(|target| target.client_surface());
        let origin = under
            .filter(|(focused, _)| focused == surface)
            .map(|(_, origin)| origin);
        let size = with_renderer_surface_state(surface, |state| state.surface_size())
            .flatten()
            .unwrap_or_default();
        let entered = pointer.last_enter();
        match origin {
            Some(origin) if pointer_lock::may_warp(true, (serial, entered), position, size) => {
                self.move_pointer_to(origin + position, InputTime::now());
            }
            _ => tracing::debug!(?position, "a client's pointer warp was refused"),
        }
    }

    /// Takes a program's new connection to the EIS server.
    pub(crate) fn emulating_client_connected(&mut self, context: reis::eis::Context) {
        if let Some(emulation) = &mut self.input_emulation {
            emulation.add_client(
                context,
                EventLoopHandles::new(&self.loop_handle, &self.ledger),
            );
        }
    }

    /// Follows what emulating client `id` sent on `connection`; returns
    /// what to do with its source.
    pub(crate) fn follow_emulating_client(
        &mut self,
        id: u64,
        event: Result<reis::calloop::EisRequestSourceEvent, reis::Error>,
        connection: &mut reis::request::Connection,
    ) -> calloop::PostAction {
        let display = self
            .xwayland
            .as_ref()
            .and_then(XwaylandServer::display_name);
        let keyboard = self
            .seat
            .get_keyboard()
            .expect("the seat gets a keyboard at startup");
        let outputs = &self.outputs;
        let Some(emulation) = &mut self.input_emulation else {
            return calloop::PostAction::Remove;
        };
        let (action, emulated) = emulation.follow(
            (id, event),
            connection,
            (
                display.as_deref(),
                &self.config.settings.xwayland.input_emulation,
            ),
            || DeviceSetup {
                keymap: keyboard.keymap_file(),
                regions: outputs.iter().map(Outputs::geometry).collect(),
            },
        );
        self.carry_out_emulated(emulated);
        action
    }

    /// Carries out what emulating programs did: their input goes in as a
    /// device's does, but not behind the session lock.
    fn carry_out_emulated(&mut self, emulated: Vec<Emulated>) {
        for emulated in emulated {
            match emulated {
                Emulated::Pointer(event) => {
                    if !self.session_lock.is_locked() {
                        // Absolute motion is in global coordinates.
                        let whole = Rectangle::from_size(self.outputs.bounds().size);
                        self.handle_input_within(event, Some(whole));
                    }
                }
                Emulated::Key {
                    code,
                    is_pressed,
                    source,
                } => {
                    if !self.session_lock.is_locked() {
                        self.note_activity();
                        let state = if is_pressed {
                            KeyState::Pressed
                        } else {
                            KeyState::Released
                        };
                        self.press_key(source, Keycode::new(code + 8), state, InputTime::now());
                    }
                }
                Emulated::Release { buttons, source } => self.release_emulated(source, &buttons),
                Emulated::Ask { id, name } => {
                    tracing::info!(id, program = name, "asking about input emulation");
                }
            }
        }
        self.show_input_emulation_question();
    }

    /// Lets go of the keys of keyboard `source` and of `buttons`, which an
    /// emulating program held.
    fn release_emulated(&mut self, source: KeyboardSource, buttons: &[u32]) {
        let keyboard = self
            .seat
            .get_keyboard()
            .expect("the seat gets a keyboard at startup");
        keyboard.release_source(self, source);
        let pointer = self
            .seat
            .get_pointer()
            .expect("the seat gets a pointer at startup");
        for button in buttons {
            pointer.button(
                self,
                &ButtonEvent {
                    serial: SERIAL_COUNTER.next_serial(),
                    time: InputTime::now(),
                    button: *button,
                    state: ButtonState::Released,
                },
            );
        }
        pointer.frame(self);
    }

    /// Lets go of what every emulating program holds: the session locked.
    pub(crate) fn release_all_emulated(&mut self) {
        if let Some(emulation) = &mut self.input_emulation {
            let emulated = emulation.release_all();
            self.carry_out_emulated(emulated);
        }
    }

    /// Follows the question about input emulation: one closed unanswered
    /// is a refusal, and the next waiting is shown.
    pub(crate) fn follow_input_emulation_question(&mut self) {
        let Some(emulation) = &mut self.input_emulation else {
            return;
        };
        emulation.prune();
        if let Some(asked) = emulation.prompted()
            && !self.menus.is_open()
        {
            let emulated = emulation.answer(asked, false);
            self.carry_out_emulated(emulated);
        }
        self.show_input_emulation_question();
    }

    /// Adds `program` to the programs that may (`is_allowed`) or may not
    /// emulate input, as a change of the settings in place, which lasts
    /// across reloads and which `save-settings` writes.
    fn remember_emulation_answer(&mut self, program: &str, is_allowed: bool) {
        let settings = &self.config.settings.xwayland.input_emulation;
        let (list, name) = if is_allowed {
            (&settings.allow, "allow")
        } else {
            (&settings.deny, "deny")
        };
        if list.iter().any(|known| known == program) {
            return;
        }
        let programs = list
            .iter()
            .map(String::as_str)
            .chain(std::iter::once(program))
            .map(|known| toml::Value::String(known.to_owned()))
            .collect();
        self.change_setting(SettingChange::new(
            &["xwayland", "input_emulation", name],
            &toml::Value::Array(programs),
        ));
    }

    /// Shows the question about the next program waiting to emulate input,
    /// if no question shows.
    fn show_input_emulation_question(&mut self) {
        if self.session_lock.is_locked() {
            return;
        }
        let Some((client, program)) = self
            .input_emulation
            .as_mut()
            .and_then(InputEmulation::next_question)
        else {
            return;
        };
        tracing::info!(program, "asking whether a program may emulate input");
        let choice = |label: &str, is_allowed, is_lasting: bool| MenuItem::Choice {
            label: label.to_owned(),
            choice: MenuChoice::AnswerInputEmulation {
                client,
                is_allowed,
                from_now_on: is_lasting.then(|| program.clone()),
            },
            mark: None,
            icon: None,
        };
        let model = MenuModel {
            title: Some(format!("Let {program} control the pointer and keys?")),
            items: vec![
                choice("Allow", true, false),
                choice("Allow from now on", true, true),
                choice("Deny", false, false),
                choice("Deny from now on", false, true),
            ],
        };
        self.open_menu_at_pointer(model);
    }

    /// Opens `model` as a menu with its corner at the pointer, kept on the
    /// usable part of the output there: a question for the user.
    pub(crate) fn open_menu_at_pointer(&mut self, model: MenuModel) {
        let at = self.pointer_location().to_i32_round();
        let bounds = self.output_areas().at(at).usable;
        self.menus.open(
            model,
            at,
            bounds,
            (&self.config.style, &mut self.typesetter),
        );
        self.schedule_render();
    }

    /// Puts the pointer in the middle of the primary output, where it
    /// starts: not in the corner of the layout, which is where it would be
    /// left otherwise.
    fn center_pointer(&self) {
        let area = self.outputs.primary_geometry();
        let middle = Point::<f64, Logical>::from((
            f64::from(area.loc.x) + f64::from(area.size.w) / 2.0,
            f64::from(area.loc.y) + f64::from(area.size.h) / 2.0,
        ));
        self.seat
            .get_pointer()
            .expect("the seat gets a pointer at startup")
            .set_location(middle);
    }

    /// Returns where the pointer is.
    pub(crate) fn pointer_location(&self) -> Point<f64, Logical> {
        self.seat
            .get_pointer()
            .expect("the seat gets a pointer at startup")
            .current_location()
    }

    /// Returns the modifiers held now.
    fn held_modifiers(&self) -> Modifiers {
        let keyboard = self
            .seat
            .get_keyboard()
            .expect("the seat gets a keyboard at startup");
        Modifiers::held(&keyboard.modifier_state())
    }

    /// Carries out what the window manager decided since the last call:
    /// places windows can be put, what clients are asked, where keyboard
    /// focus goes, and whether a frame is needed.
    pub(crate) fn settle(&mut self) {
        self.refresh_output_area();
        let updates = self.window_manager.take_client_updates();
        for (window, requested) in &updates.states {
            let location = self
                .window_manager
                .window(*window)
                .map(|window| window.content_area().loc);
            if let (Some(toplevel), Some(location)) = (self.toplevels.get_mut(*window), location) {
                toplevel.request(requested, location);
            }
        }
        // An X11 window is told where it is whenever it moves. Its size
        // is what it was last asked for, until it commits that size: the
        // one it has now would undo the asking.
        for window in self.window_manager.windows_top_down() {
            if let Some(toplevel) = self.toplevels.get_mut(window.id()) {
                toplevel.move_to(window.content_area().loc);
            }
        }
        for (window, ending) in updates.endings {
            if let Some(toplevel) = self.toplevels.get(window) {
                toplevel.end(ending, &self.display_handle);
            }
        }
        self.restack_x11_windows();
        self.sync_keyboard_focus();
        self.refresh_pointer_focus();
        if self.window_manager.take_redraw() {
            self.schedule_render();
        }
    }

    /// Tells Xwayland how the X11 windows are stacked, topmost first.
    fn restack_x11_windows(&mut self) {
        if self.xwayland.is_none() {
            return;
        }
        let order: Vec<X11Surface> = self
            .window_manager
            .windows_top_down()
            .filter_map(|window| self.toplevels.get(window.id())?.x11().cloned())
            .collect();
        if let Some(xwayland) = &mut self.xwayland {
            xwayland.restack(&order);
        }
    }

    /// Gives the keyboard to a layer surface that wants it to itself, or
    /// back to the windows when none does any more.
    fn refresh_layer_keyboard(&mut self) {
        self.layers.refresh_keyboard(LayerMaps::new(&self.outputs));
    }

    /// Tells the window manager where windows can be placed now.
    fn refresh_output_area(&mut self) {
        self.sync_taskbars_quietly();
        let outputs = self.output_areas();
        self.window_manager.set_output_areas(outputs);
    }

    /// Gives the seat's keyboard to the focused window, unless a layer
    /// surface holds it (a launcher keeps it), if that changed.
    fn sync_keyboard_focus(&mut self) {
        let window_target = self
            .window_manager
            .focused()
            .and_then(|window| self.toplevels.get(window))
            .map(Toplevel::focus_target);
        let target = if self.session_lock.is_locked() {
            // Only the locker gets keys: its primary output's surface.
            self.session_lock
                .surface_on(self.outputs.primary())
                .or_else(|| {
                    self.session_lock
                        .surfaces()
                        .next()
                        .map(|(_, surface)| surface)
                })
                .cloned()
                .map(FocusTarget::Surface)
        } else {
            self.layers
                .keyboard()
                .cloned()
                .map(FocusTarget::Surface)
                .or(window_target)
        };
        // A focused target that is gone reads as `Some(None)`, unlike any
        // target or none, so its client's focus is always cleared.
        let given = self
            .keyboard_focus
            .as_ref()
            .map(|given| given.alive().then(|| given.clone()));
        if given == target.clone().map(Some) {
            return;
        }
        if let Some(previous) = self.keyboard_focus.as_ref().and_then(FocusTarget::surface)
            && target.as_ref().and_then(FocusTarget::surface).as_ref() != Some(&previous)
        {
            self.deactivate_pointer_constraint(&previous);
        }
        self.keyboard_focus.clone_from(&target);
        // Smithay clears the focus of a destroyed surface without telling
        // SeatHandler::focus_changed, so the clipboard focus is set here too:
        // otherwise it keeps the last focused client's state alive after
        // that client disconnects.
        let client = target
            .as_ref()
            .and_then(FocusTarget::surface)
            .and_then(|surface| self.display_handle.get_client(surface.id()).ok());
        set_data_device_focus(&self.display_handle, &self.seat, client.clone());
        set_primary_focus(&self.display_handle, &self.seat, client);
        let keyboard = self
            .seat
            .get_keyboard()
            .expect("the seat gets a keyboard at startup");
        // vaht decides where the keyboard goes: an X program's keyboard
        // grab, the only one there is, ends when focus moves on.
        if keyboard.is_grabbed() {
            keyboard.unset_grab(self);
        }
        keyboard.set_focus(self, target, SERIAL_COUNTER.next_serial());
    }

    /// Returns the focus an X program's keyboard grab of its window's
    /// `surface` holds the keyboard on: the window, if it has the keyboard
    /// now; a window in the background cannot take it.
    pub(crate) fn x11_keyboard_grab_target(&self, surface: &WlSurface) -> Option<FocusTarget> {
        self.keyboard_focus
            .clone()
            .filter(|focus| matches!(focus, FocusTarget::X11(_)))
            .filter(|focus| focus.surface().as_ref() == Some(surface))
    }

    /// Updates the window whose root surface is `root` after a commit of
    /// it (`is_root`) or of one of its subsurfaces.
    fn commit_window(&mut self, root: &WlSurface, is_root: bool) {
        let Some(window) = self.toplevels.window_of(root) else {
            return;
        };
        let Some(toplevel) = self.toplevels.get_mut(window) else {
            return;
        };
        toplevel.on_commit();
        if is_root {
            self.commit_toplevel(window);
        }
    }

    /// Tells the window manager which window the window whose root
    /// surface is `root` is a dialog of, as its client says now.
    pub(crate) fn follow_family(&mut self, root: &WlSurface) {
        let Some(window) = self.toplevels.window_of(root) else {
            return;
        };
        let Some(toplevel) = self.toplevels.get(window) else {
            return;
        };
        let (parent, is_modal) = toplevel.family();
        let parent = parent.and_then(|link| self.toplevels.window_named(&link));
        self.window_manager.set_family(window, parent, is_modal);
        self.settle();
    }

    /// Tells the window manager what `window`'s client committed, and
    /// carries out what it decides.
    fn commit_toplevel(&mut self, window: WindowId) {
        let Some(toplevel) = self.toplevels.get_mut(window) else {
            return;
        };
        let (parent, is_modal) = toplevel.family();
        let icons = &mut self.icon_reader;
        let mut committed = toplevel.committed_state(|buffer| icons.read(buffer));
        // An X program's icon is a property of its window, which vaht
        // reads over its own connection.
        if let Some(surface) = toplevel.x11()
            && let Some(icon) = self
                .xwayland
                .as_ref()
                .and_then(|server| server.icon_of(surface))
        {
            committed.icon = Some(ClientIcon::Pixels(icon.clone()));
        }
        // Before the commit, so a new dialog is placed over its parent.
        let parent = parent.and_then(|link| self.toplevels.window_named(&link));
        self.window_manager.set_family(window, parent, is_modal);
        // A window that took another's place is placed by where that was,
        // not by where the pointer is.
        let pointer = self
            .toplevels
            .get(window)
            .and_then(Toplevel::placement_hint)
            .unwrap_or_else(|| self.pointer_location().to_i32_round());
        self.window_manager
            .commit(window, committed, &self.config, pointer);
        // The first configure carries what the window manager asked.
        self.settle();
        if let Some(toplevel) = self.toplevels.get(window) {
            toplevel.configure_if_unconfigured();
        }
        // A window attached to a drag maps under the pointer.
        self.follow_toplevel_drag();
    }

    /// Lets go of everything still referencing what clients released, if
    /// anything was released, or a client left, since the last call.
    ///
    /// Smithay keeps a list of capture sessions and renderers cache client
    /// buffers; both are pruned only when asked. Without this, a closed
    /// capture session keeps its client's memory pool mapped forever, and
    /// the list grows with every session (found by the screenshot leak test).
    fn release_dead_client_resources(&mut self) {
        let connected = self.ledger.count(ResourceKind::Client).live;
        let has_client_left = connected < self.connected_clients;
        self.connected_clients = connected;
        if std::mem::take(&mut self.client_cleanup_pending) || has_client_left {
            self.protocols.image_copy_capture.cleanup();
            self.backend.release_unused_textures();
            // The last references to a gone client's buffers go with the
            // frames after it: a frame holds what it draws until it ends, and
            // the renderer what the last one drew until the next. Make sure
            // they are drawn.
            self.cleanup_frames_due = Self::CLEANUP_FRAMES;
            self.schedule_render();
        }
    }

    /// Runs one action.
    #[expect(
        clippy::too_many_lines,
        reason = "one arm per action, each handing off"
    )]
    fn run_action(&mut self, action: &Action, context: &mut ExecutionContext<'_>) {
        tracing::debug!(%action, window = ?context.window, "running an action");
        match action {
            Action::WindowManager(action) => self.window_manager.run(action, context.window),
            Action::FocusOrExec {
                app_id,
                command_line,
            } => {
                let found = self
                    .window_manager
                    .windows_top_down()
                    .find(|window| window.app_id().eq_ignore_ascii_case(app_id))
                    .map(Window::id);
                if let Some(window) = found {
                    self.window_manager.activate(window);
                } else {
                    let token = self.launch_token();
                    self.launcher.run_activating(command_line, &token);
                }
            }
            Action::Exec(command_line) => {
                // What the user asked to start may bring a window of an
                // already running program forward, with this token.
                let token = self.launch_token();
                self.launcher.run_activating(command_line, &token);
            }
            Action::StartMoving => self.start_drag(None, context),
            Action::StartResizing(from) => self.start_drag(Some(*from), context),
            Action::Reload => self.reload_configuration(),
            Action::ReapplyRules => {
                self.window_manager.reapply_rule_traits(&self.config);
                self.settle();
                self.schedule_render();
            }
            Action::RunDialog => self.launcher.show_dialog("run"),
            Action::CommandDialog => self.launcher.show_dialog("command"),
            Action::Settings => self.launcher.show_settings(),
            Action::SetStyle(name) => self.change_setting(SettingChange::style(name)),
            Action::SetLayout(name) => self.change_setting(SettingChange::layout(name)),
            Action::SetSetting(change) | Action::UnsetSetting(change) => {
                self.change_setting(change.clone());
            }
            Action::ApplyProfile(name) => {
                match self
                    .outputs
                    .apply_profile(name, &self.config.outputs, &mut self.backend)
                {
                    Ok(changes) => self.follow_output_changes(&changes),
                    Err(message) => tracing::warn!(message, "the profile was not applied"),
                }
            }
            Action::SaveProfile(name) => {
                if let Err(message) = self.save_profile(name) {
                    tracing::warn!(message, "the outputs were not saved as a profile");
                }
            }
            Action::SaveProfileDialog => self.launcher.show_dialog("profile"),
            Action::Brightness(change) => self.change_brightness(*change),
            Action::ScreensOff => self.put_screens_to_sleep(),
            Action::Screenshot { target, directory } => {
                self.take_screenshot(*target, directory.as_deref(), context.window);
            }
            Action::CycleProfile => {
                if let Some(changes) = self
                    .outputs
                    .cycle_profile(&self.config.outputs, &mut self.backend)
                {
                    self.follow_output_changes(&changes);
                } else {
                    tracing::info!("no other profile fits the outputs connected");
                }
            }
            Action::CyclePrimaryOutput => {
                if let Some(changes) = self.outputs.cycle_primary(&self.config.outputs) {
                    self.follow_output_changes(&changes);
                }
            }
            Action::SetPrimaryOutput(connector) => {
                if let Some(changes) = self.outputs.choose_primary(connector) {
                    self.follow_output_changes(&changes);
                }
            }
            Action::SaveSettings => {
                if let Err(error) = self.save_settings() {
                    tracing::warn!(error, "could not save the settings");
                }
            }
            Action::SetTitleDialog => {
                if let Some(window) = context.window {
                    self.launcher.show_window_dialog("title", window);
                }
            }
            Action::Exit => self.stop(),
            Action::SetEnvironment { name, value } => {
                self.launcher.set_environment(name.clone(), value.clone());
            }
            Action::OpenMenu(request) => self.open_menu(request, context.window),
            Action::HideMenus => {
                self.menus.close();
                self.schedule_render();
            }
            Action::Taskbar(action) => self.run_taskbar_action(action),
            Action::KeyMode(switch) => self.input.switch_key_mode(switch, &self.config.bindings),
        }
    }

    /// Runs one action on the taskbar.
    fn run_taskbar_action(&mut self, action: &TaskbarAction) {
        match action {
            TaskbarAction::Toggle => {
                if self.taskbars.is_enabled() {
                    self.taskbars.toggle();
                    // Their room is given back or taken, and their clocks
                    // rest while they are off.
                    self.refresh_output_area();
                    self.schedule_clock();
                    self.schedule_render();
                }
            }
            TaskbarAction::ActivateEntry(number) => {
                // The taskbar on the output the pointer is on lists the
                // entries counted; the main one otherwise.
                let pointer_output = self.outputs.at(self.pointer_location()).map(Output::name);
                let taskbar = pointer_output
                    .and_then(|name| self.taskbars.on_output(&name))
                    .or_else(|| self.taskbars.main());
                let window = taskbar.and_then(|taskbar| {
                    let whole = self
                        .outputs
                        .named(taskbar.output())
                        .map_or_else(|| self.outputs.primary_geometry(), Outputs::geometry);
                    taskbar.entry(
                        &self.window_manager,
                        &self.config.settings.taskbar,
                        (*number, whole),
                    )
                });
                if let Some(window) = window {
                    self.window_manager.activate_or_minimize(window);
                    self.schedule_render();
                }
            }
            TaskbarAction::TrayItem { number, request } => {
                if let Some((item, location)) = self.taskbars.tray_item(*number) {
                    self.taskbars.act_on_tray(item, request.action(), location);
                    self.tray_grant = self
                        .taskbars
                        .tray_item_pid(item)
                        .map(|pid| (pid, Instant::now()));
                }
            }
            TaskbarAction::ToOutput(target) => {
                if let Some(connector) = self.taskbar_output_named(target) {
                    self.change_setting(SettingChange::new(
                        &["taskbar", "output"],
                        &toml::Value::String(connector),
                    ));
                }
            }
        }
    }

    /// Carries out what a click or key on the menus `chosen`, which were open
    /// as `snapshot` says; the menus that stayed open (the choice keeps them
    /// so, or the click was a middle or Shift one) are opened again from the
    /// configuration as it is after.
    fn finish_menu_choice(&mut self, chosen: Option<MenuChoice>, snapshot: Option<MenuSnapshot>) {
        let stayed_open = self.menus.is_open();
        self.start_pipe_menu();
        self.schedule_render();
        let Some(choice) = chosen else {
            return;
        };
        self.choose_from_menu(choice);
        if stayed_open && let Some(snapshot) = snapshot {
            self.reopen_menus(&snapshot);
        }
    }

    /// The middle button's code (`BTN_MIDDLE`).
    const BUTTON_MIDDLE: u32 = 0x112;

    /// Opens the menus again as `snapshot` found them, built from the
    /// configuration as it is now: what a choice changed (the style, the
    /// checked item) shows, and the pointer's place in the menus stays.
    fn reopen_menus(&mut self, snapshot: &MenuSnapshot) {
        self.menus.close();
        if self.open_menu_at(&snapshot.request, snapshot.window, snapshot.at) {
            self.menus.restore(
                &snapshot.path,
                &snapshot.moved,
                snapshot.bounds,
                (&self.config.style, &mut self.typesetter),
            );
        }
        self.schedule_render();
    }

    /// Opens the menu `request` names, its corner at the pointer, about
    /// `window` (the window menu's; the focused window when none); asked
    /// again while it is open, as fluxland does, it closes.
    fn open_menu(&mut self, request: &MenuRequest, window: Option<WindowId>) {
        if self.menus.is_opened_by(request) {
            self.menus.close();
            self.schedule_render();
            return;
        }
        let at = self.pointer_location().to_i32_round();
        self.open_menu_at(request, window, at);
        self.schedule_render();
    }

    /// Opens the menu `request` names with its corner at `at`; returns
    /// whether there was such a menu to open.
    fn open_menu_at(
        &mut self,
        request: &MenuRequest,
        window: Option<WindowId>,
        at: Point<i32, Logical>,
    ) -> bool {
        let window = window.or_else(|| self.window_manager.focused());
        let model = self.with_menu_builder(window, (&[], &[]), |builder| match request {
            MenuRequest::Root => builder.build(Menus::ROOT),
            MenuRequest::Window => window.and_then(|_| builder.build(Menus::WINDOW)),
            MenuRequest::Workspace => builder.build(Menus::WORKSPACE),
            MenuRequest::WindowList => Some(builder.generated(MenuGenerator::WindowList, None)),
            MenuRequest::Custom(name) => builder.build(name),
        });
        let Some(model) = model else {
            tracing::warn!(?request, "no such menu, or no window for it");
            return false;
        };
        // Off the taskbar, as fluxland keeps menus in the usable area of
        // the output the pointer is on.
        let bounds = self.output_areas().at(at).usable;
        self.menus.open(
            model,
            at,
            bounds,
            (&self.config.style, &mut self.typesetter),
        );
        self.menus.mark_opened_by(request.clone(), window);
        true
    }

    /// Runs `build` with a builder of menus about `window`, as the
    /// configuration and vaht's state make them, with the icons
    /// `menus.toml` and `extra_icons` name found.
    fn with_menu_builder<T>(
        &mut self,
        window: Option<WindowId>,
        extra_icons: (&[&str], &[InferredIcon]),
        build: impl FnOnce(&MenuBuilder<'_>) -> T,
    ) -> T {
        let icons = self.window_icons_for_menus();
        let named_icons = self.named_icons_for_menus(extra_icons);
        let builder = MenuBuilder::new(&self.config.menus, &self.window_manager, window)
            .with_named_icons(named_icons)
            .with_styles(
                StyleFile::available(self.config_source.directory()),
                Some(
                    self.config
                        .settings
                        .style
                        .as_deref()
                        .unwrap_or(vaht_ui::Style::DEFAULT_NAME),
                ),
            )
            .with_layouts(
                LayoutFile::available(self.config_source.directory()),
                // No `layout` setting is the default layout, `default`.
                Some(
                    self.config
                        .settings
                        .layout
                        .as_deref()
                        .unwrap_or(vaht_ui::Style::DEFAULT_NAME),
                ),
            )
            .with_style_options(
                crate::config::options::OptionLibrary::new(self.config_source.directory())
                    .listed(&self.config.style),
            )
            .with_taskbar_edge(match self.config.settings.taskbar.edge {
                crate::config::TaskbarEdge::Top => "top",
                crate::config::TaskbarEdge::Bottom => "bottom",
            })
            .with_window_icons(icons)
            .with_outputs({
                let (profiles, unavailable) =
                    self.outputs.profile_availability(&self.config.outputs);
                OutputChoices {
                    profiles,
                    unavailable,
                    profile: self.outputs.profile().map(str::to_owned),
                    outputs: self.outputs.iter().map(Output::name).collect(),
                    brightness: self.brightness.percent(),
                }
            });
        build(&builder)
    }

    /// Runs the command of the pipe menu just opened, if one did, reading
    /// its output as it comes.
    fn start_pipe_menu(&mut self) {
        let Some((number, command)) = self.menus.take_pipe_command() else {
            return;
        };
        tracing::debug!(command, "pipe menu opened");
        let started = self
            .launcher
            .run_reading(&command)
            .map_err(|error| error.to_string())
            .and_then(|reader| {
                PipeRead::start(
                    number,
                    reader,
                    EventLoopHandles::new(&self.loop_handle, &self.ledger),
                )
                .map_err(|error| error.to_string())
            });
        match started {
            Ok(read) => self.menus.read_pipe(read),
            Err(error) => {
                tracing::warn!(error, command, "a pipe menu's command could not start");
                self.fill_pipe_menu(number, Err(error));
            }
        }
    }

    /// Fills pipe menu `number` with what its command printed, now that it
    /// ended.
    pub(crate) fn finish_pipe_menu(&mut self, number: u64) {
        if let Some(output) = self.menus.take_pipe_output(number) {
            self.fill_pipe_menu(number, output);
        }
    }

    /// Fills pipe menu `number` with the menu `output` holds, or says why
    /// there is none.
    fn fill_pipe_menu(&mut self, number: u64, output: Result<Vec<u8>, String>) {
        let printed = output.and_then(|output| parse_printed(&output));
        let model = match printed {
            Ok(definition) => {
                let icons: Vec<String> = definition
                    .items
                    .iter()
                    .filter_map(MenuEntry::icon)
                    .map(str::to_owned)
                    .collect();
                let icons: Vec<&str> = icons.iter().map(String::as_str).collect();
                let inferred: Vec<InferredIcon> = definition
                    .items
                    .iter()
                    .filter_map(MenuEntry::inferred_icon)
                    .collect();
                let window = self.menus.opened_for();
                self.with_menu_builder(window, (&icons, &inferred), |builder| {
                    builder.build_printed(&definition)
                })
            }
            Err(error) => {
                tracing::warn!(error, "a pipe menu's command printed no menu");
                MenuModel {
                    title: None,
                    items: vec![MenuItem::Inert {
                        label: "(no menu)".to_owned(),
                    }],
                }
            }
        };
        if self
            .menus
            .fill_pipe(number, model, (&self.config.style, &mut self.typesetter))
        {
            tracing::debug!(number, "pipe menu filled");
            self.schedule_render();
        }
    }

    /// Returns each placed window's icon at the size a menu item shows it;
    /// none if the settings want no icons in menus.
    fn window_icons_for_menus(&mut self) -> HashMap<WindowId, vaht_ui::Icon> {
        if !self.config.settings.menus.icons || !self.config.settings.menus.window_icons {
            return HashMap::new();
        }
        let size = vaht_ui::WidgetIcon::side(self.config.style.metrics().menu.item_height);
        self.window_manager
            .windows_top_down()
            .filter_map(|window| Some((window.id(), window.icon_in(&mut self.icons, size)?)))
            .collect()
    }

    /// Returns the icons `menus.toml` names, by the name written, those
    /// found, sized for menu items; and, if the settings want them, the icons
    /// of the programs its items run, by [`InferredIcon::key`].
    fn named_icons_for_menus(
        &mut self,
        (extra, extra_inferred): (&[&str], &[InferredIcon]),
    ) -> HashMap<String, vaht_ui::Icon> {
        if !self.config.settings.menus.icons {
            return HashMap::new();
        }
        let size = vaht_ui::WidgetIcon::side(self.config.style.metrics().menu.item_height);
        let directory = self.config_source.directory();
        let mut found: HashMap<String, vaht_ui::Icon> = self
            .config
            .menus
            .icons()
            .into_iter()
            .chain(extra.iter().copied())
            .filter_map(|icon| {
                let lookup = Menus::icon_lookup(icon, directory)?;
                Some((icon.to_owned(), self.icons.named(&lookup, size)?))
            })
            .collect();
        if self.config.settings.menus.infer_icons {
            let inferred = self.config.menus.inferred_icons();
            for inferred in inferred.iter().chain(extra_inferred) {
                let icon = inferred.names().iter().find_map(|name| {
                    self.icons
                        .app_icon(name, size)
                        .or_else(|| self.icons.named(name, size))
                });
                if let Some(icon) = icon {
                    found.insert(inferred.key(), icon);
                }
            }
        }
        found
    }

    /// Opens the submenu of the item highlighted in the last menu: the
    /// pointer has rested on it.
    pub(crate) fn open_highlighted_submenu(&mut self) {
        self.menus
            .open_highlighted_submenu((&self.config.style, &mut self.typesetter));
        self.start_pipe_menu();
        self.schedule_render();
    }

    /// Shows `menu`, a tray item's, where the click that opened it was,
    /// kept clear of the taskbar.
    pub(crate) fn show_tray_menu(&mut self, menu: &TrayMenu) {
        if menu.entries.is_empty() {
            tracing::debug!("a tray item's menu is empty");
            return;
        }
        let model = MenuModel::of_tray_menu(menu);
        let bounds = self.output_areas().at(menu.at).usable;
        self.menus.open(
            model,
            menu.at,
            bounds,
            (&self.config.style, &mut self.typesetter),
        );
        self.schedule_render();
    }

    /// Does what the menu item chosen does.
    fn choose_from_menu(&mut self, choice: MenuChoice) {
        tracing::debug!(?choice, "menu item chosen");
        match choice {
            MenuChoice::Run { command, window } => {
                self.execute(&command, &mut ExecutionContext::for_window(window));
            }
            MenuChoice::Activate(window) => self.window_manager.activate(window),
            MenuChoice::TrayMenuEntry { item, id } => {
                self.taskbars.choose_tray_menu_entry(item, id);
            }
            MenuChoice::AnswerPick(index) => self.answer_pick(Some(index)),
            MenuChoice::AnswerInputEmulation {
                client,
                is_allowed,
                from_now_on,
            } => {
                if let Some(emulation) = &mut self.input_emulation {
                    let emulated = emulation.answer(client, is_allowed);
                    self.carry_out_emulated(emulated);
                }
                if let Some(program) = from_now_on {
                    self.remember_emulation_answer(&program, is_allowed);
                }
            }
        }
        self.schedule_render();
    }

    /// Starts moving the context's window with the pointer, or resizing it
    /// when `resize` says from where, or turns the drag in progress into
    /// that.
    fn start_drag(&mut self, resize: Option<ResizeFrom>, context: &mut ExecutionContext<'_>) {
        let (Some(window), Some(press)) = (context.window, context.press.as_ref()) else {
            tracing::warn!(
                "start-moving and start-resizing work only in mouse bindings on a window"
            );
            return;
        };
        let metrics = self.window_manager.metrics();
        let Some(target) = self.window_manager.window(window) else {
            return;
        };
        let pointer = press.start.location;
        let drag = match resize {
            None => WindowDrag::Move,
            Some(from) => WindowDrag::Resize {
                edges: from.edges(target.frame_geometry(metrics).outer, pointer),
            },
        };
        if let Some(grab) = context.grab.as_deref_mut() {
            if *grab == GrabKind::Hold && self.window_manager.begin_drag(window, drag, pointer) {
                *grab = GrabKind::Drag(drag);
            }
        } else {
            // A press bound to a drag waits for the pointer to move, so
            // one that never does leaves the window as it was.
            let (start, serial) = (press.start.clone(), press.serial);
            self.set_grab(WindowGrab::pending(window, drag, start, serial));
        }
    }

    /// Gives the pointer to `grab`.
    fn set_grab(&mut self, grab: WindowGrab) {
        let serial = grab.serial();
        let pointer = self
            .seat
            .get_pointer()
            .expect("the seat gets a pointer at startup");
        pointer.set_grab(self, grab, serial, Focus::Clear);
    }

    /// Makes `keymap` the seat's keymap, or vaht's own for `None`, if it is
    /// not already: a virtual keyboard's keycodes mean something only in its
    /// own keymap.
    fn activate_keymap(&mut self, keymap: Option<KeymapFile>) {
        let wanted = keymap.unwrap_or_else(|| self.physical_keymap.clone());
        let keyboard = self
            .seat
            .get_keyboard()
            .expect("the seat gets a keyboard at startup");
        if keyboard.keymap_file().id() != wanted.id()
            && let Err(error) = keyboard.set_keymap_from_keymap_file(self, wanted)
        {
            tracing::warn!(
                error = &error as &dyn std::error::Error,
                "could not switch keymaps"
            );
        }
    }

    /// Sends a key from `source` to the focused window, unless it is bound.
    fn press_key(
        &mut self,
        source: KeyboardSource,
        keycode: Keycode,
        state: KeyState,
        time: InputTime,
    ) {
        let keyboard = self
            .seat
            .get_keyboard()
            .expect("the seat gets a keyboard at startup");
        let bound = keyboard.input_from_source(
            source,
            self,
            keycode,
            state,
            SERIAL_COUNTER.next_serial(),
            time,
            |compositor, modifiers, keysym| {
                compositor.filter_key(keycode, state, modifiers, &keysym)
            },
        );
        match bound {
            Some(Some(KeyPress::Binding(command))) => self.run_key_binding(keycode, command),
            Some(Some(KeyPress::Menu(key))) => {
                let snapshot = self.menus.snapshot();
                let chosen = self
                    .menus
                    .key(key, (&self.config.style, &mut self.typesetter));
                self.finish_menu_choice(chosen, snapshot);
            }
            Some(Some(KeyPress::SwitchTerminal(terminal))) => {
                if let Backend::Drm(backend) = &mut self.backend {
                    backend.switch_terminal(terminal);
                }
            }
            Some(None) | None => {}
        }
    }

    /// Decides whether a key event is vaht's: a bound press, or the release
    /// of one, or any key while a menu is open. Returns what the press does.
    fn filter_key(
        &mut self,
        keycode: Keycode,
        state: KeyState,
        modifiers: &ModifiersState,
        keysym: &KeysymHandle<'_>,
    ) -> FilterResult<Option<KeyPress>> {
        let held = Modifiers::held(modifiers);
        if state == KeyState::Released && held == Modifiers::default() {
            self.window_manager.modifiers_released();
        }
        // Switching terminals comes before everything, so a stuck menu or
        // binding never traps the user on vaht's terminal.
        if state == KeyState::Pressed
            && matches!(self.backend, Backend::Drm(_))
            && let Some(terminal) = virtual_terminal(keysym.modified_sym())
        {
            self.input.claim_release(keycode);
            return FilterResult::Intercept(Some(KeyPress::SwitchTerminal(terminal)));
        }
        // A window taking every key gets them, bound or not; a locked
        // session's keys are its locker's.
        if self.are_shortcuts_inhibited() || self.session_lock.is_locked() {
            return FilterResult::Forward;
        }
        if self.menus.is_open() && state == KeyState::Pressed {
            // Keys are the menus' while one is open, their releases too.
            self.input.claim_release(keycode);
            return FilterResult::Intercept(Some(KeyPress::Menu(MenuKey::of(
                keysym.modified_sym(),
            ))));
        }
        let chord = keysym
            .raw_latin_sym_or_raw_current_sym()
            .map(|key| KeyChord::new(held, key));
        let press = (state, Instant::now());
        match self.input.key(keycode, press, chord, &self.config.bindings) {
            FilterResult::Forward => FilterResult::Forward,
            FilterResult::Intercept(command) => {
                FilterResult::Intercept(command.map(KeyPress::Binding))
            }
        }
    }

    /// Runs a bound key's `command` for the focused window, and starts
    /// repeating it while `keycode` is held if it repeats.
    fn run_key_binding(&mut self, keycode: Keycode, command: Command) {
        let focused = self.window_manager.focused();
        self.execute(&command, &mut ExecutionContext::for_window(focused));
        if let Command::Repeat { rate, .. } = &command {
            // The binding's own rate, if it has one, over the setting's.
            let keyboard = KeyboardSettings {
                repeat_rate: rate.unwrap_or(self.config.settings.keyboard.repeat_rate),
                ..self.config.settings.keyboard
            };
            self.input.repeat_key_binding(
                keycode,
                command,
                keyboard,
                EventLoopHandles::new(&self.loop_handle, &self.ledger),
            );
        }
    }

    /// Notes what has a tooltip under the pointer at `location`: the
    /// taskbar's entries and tray items, while no menu is open.
    fn follow_tooltip(&mut self, location: Point<f64, Logical>) {
        let text = self
            .taskbars
            .at(location)
            .filter(|_| !self.menus.is_open())
            .and_then(|taskbar| {
                taskbar.tooltip_at(location, &self.config.style, &mut self.typesetter)
            });
        let delay = self.config.settings.taskbar.tooltip_delay();
        if self.tooltip.follow(
            text,
            delay,
            EventLoopHandles::new(&self.loop_handle, &self.ledger),
        ) {
            self.schedule_render();
        }
    }

    /// Tells what `scene` shows on the outputs in `drawn` (those drawn in
    /// this pass) that they may draw their next frame, and every shown
    /// window the outputs it is on. A program told on every pass, whatever
    /// its monitor, would draw as fast as vaht passes (every commit of any
    /// program), not as fast as its monitor shows frames.
    fn tell_frames_drawn(&self, scene: &Scene<'_>, drawn: &[Output], time: Duration) {
        for (window, toplevel) in scene.windows() {
            let area = window.content_area();
            toplevel.enter_outputs(&self.outputs, area, window.surface_origin());
            let shown_on = self
                .outputs
                .most_overlapping(area)
                .unwrap_or_else(|| self.outputs.primary());
            toplevel.tell_output_scale(shown_on);
            if drawn.contains(shown_on) {
                tracing::trace!(window = ?window.id(), "frame callbacks sent");
                toplevel.send_frame(shown_on, time);
            }
        }
        for (layer, output) in self.layers.iter() {
            if drawn.contains(output) {
                layer.send_frame(output, time, Some(Duration::ZERO), |_, _| {
                    Some(output.clone())
                });
            }
            crate::protocols::tell_output_scale(layer.wl_surface(), output);
        }
        // An X program's menus and tooltips too: Xwayland sends a window's
        // next picture only once its last one showed.
        for window in self.xwayland.iter().flat_map(XwaylandServer::unmanaged) {
            let Some(surface) = window.wl_surface() else {
                continue;
            };
            let shown_on = self
                .outputs
                .most_overlapping(window.last_configure())
                .unwrap_or_else(|| self.outputs.primary());
            if drawn.contains(shown_on) {
                send_frames_surface_tree(&surface, shown_on, time, Some(Duration::ZERO), |_, _| {
                    Some(shown_on.clone())
                });
            }
        }
    }

    /// How many frames are drawn after a client leaves before what it held
    /// counts as let go: its last buffers go when the frame that still had
    /// them ends, and what the renderer kept of that frame when the next
    /// replaces it, so a few frames, not the first, are the promise.
    const CLEANUP_FRAMES: u8 = 3;

    /// Counts a frame drawn toward letting go of what a gone client held,
    /// and makes sure the next comes while any are due.
    fn note_cleanup_frame(&mut self) {
        if self.cleanup_frames_due == 0 {
            return;
        }
        self.cleanup_frames_due -= 1;
        if self.cleanup_frames_due == 0 {
            self.due_later.after_clients_left = true;
        } else {
            self.schedule_render();
        }
    }

    /// Reports that what a gone client held is let go, once the frames due
    /// are drawn and the last has returned (and with it what it held), for
    /// the tests that wait for it.
    fn report_cleanup(&mut self) {
        // Counted when nothing is being found or painted on a thread: a file
        // one is reading just then is not a descriptor held for good.
        if self.due_later.after_clients_left && self.background_work() == 0 {
            self.due_later.after_clients_left = false;
            tracing::debug!("client resources released");
            resources::log_process_usage("after clients left");
        }
    }

    /// Reports the descriptors held at start, if that is still due: asked
    /// once nothing is being found or painted on a thread, and at exit.
    fn report_start(&mut self) {
        if self.due_later.at_start {
            self.due_later.at_start = false;
            resources::log_process_usage("at start");
        }
    }

    /// Follows how drawing the frame went: a failure is tried again soon,
    /// and enough in a row take the GPU back; frames drawn again end a run.
    fn follow_render_result(&mut self, drawn: Result<(), RenderError>) {
        let Err(error) = drawn else {
            if self.render_failures.succeeded() {
                tracing::info!("frames are drawn again");
                self.render_retry = None;
            }
            return;
        };
        match self.render_failures.failed() {
            FailureResponse::Retry { after, is_first } => {
                if is_first {
                    tracing::warn!(
                        error = &error as &dyn std::error::Error,
                        "a frame failed; trying again"
                    );
                } else {
                    tracing::debug!(
                        error = &error as &dyn std::error::Error,
                        "a frame failed again"
                    );
                }
                match Timer::once(
                    &self.loop_handle,
                    &self.ledger,
                    after,
                    Self::schedule_render,
                ) {
                    Ok(timer) => self.render_retry = Some(timer),
                    Err(error) => tracing::warn!(
                        error = &error as &dyn std::error::Error,
                        "a failed frame cannot be tried again"
                    ),
                }
            }
            FailureResponse::Recover => {
                tracing::warn!(
                    error = &error as &dyn std::error::Error,
                    "frames keep failing; taking the GPU back"
                );
                self.drm_session(false);
                self.drm_session(true);
                self.schedule_render();
            }
        }
    }

    /// How long the panel showing the brightness stays after a change.
    const LEVEL_INDICATOR_SECONDS: f64 = 1.2;

    /// How far above the bottom of the screen the level indicator is.
    const LEVEL_INDICATOR_RISE: i32 = 120;

    /// Changes the laptop screen's brightness by `change` and shows what it
    /// is now, on the screen that brightness is of (the laptop's own while
    /// it is on, else the primary output).
    fn change_brightness(&mut self, change: BrightnessChange) {
        let Some(percent) = self.brightness.change(
            change,
            EventLoopHandles::new(&self.loop_handle, &self.ledger),
        ) else {
            tracing::info!("brightness not changed: this machine has no backlight");
            return;
        };
        let bounds = self
            .outputs
            .internal_panel()
            .map_or_else(|| self.outputs.primary_geometry(), Outputs::geometry);
        self.announce_level_on(format!("Brightness {percent}%"), bounds);
    }

    /// Returns where the output the pointer is on is, where the level
    /// indicator shows by default.
    fn pointer_output_bounds(&self) -> Rectangle<i32, Logical> {
        self.outputs
            .at(self.pointer_location())
            .map_or_else(|| self.outputs.primary_geometry(), Outputs::geometry)
    }

    /// Shows `text` in the level indicator low on the output covering
    /// `bounds`, for a moment.
    fn announce_level_on(&mut self, text: String, bounds: Rectangle<i32, Logical>) {
        let anchor = Point::from((
            bounds.loc.x + bounds.size.w / 2,
            bounds.loc.y + bounds.size.h - Self::LEVEL_INDICATOR_RISE,
        ));
        self.level_indicator.announce(
            text,
            anchor,
            bounds,
            (&self.config.style, &mut self.typesetter),
        );
        match Timer::once(
            &self.loop_handle,
            &self.ledger,
            Duration::from_secs_f64(Self::LEVEL_INDICATOR_SECONDS),
            Self::hide_level_indicator,
        ) {
            Ok(timer) => self.level_indicator_timer = Some(timer),
            Err(error) => tracing::warn!(
                error = &error as &dyn std::error::Error,
                "the level panel cannot wait to hide"
            ),
        }
        self.schedule_render();
    }

    /// Calls `then` once the GPU has reached `point`, without holding up
    /// the compositor meanwhile: a capture drawn is not read, nor its
    /// buffer given to a client, before. If the wait cannot be set up,
    /// waits here instead: late is better than never.
    pub(crate) fn when_gpu_done(
        &mut self,
        name: &'static str,
        point: &SyncPoint,
        then: impl FnOnce(&mut Self) + 'static,
    ) {
        self.gpu_waits.retain(|wait| !wait.is_done());
        let work = Rc::new(Cell::new(Some(then)));
        let waiting = Rc::clone(&work);
        match GpuWait::until(
            &self.loop_handle,
            &self.ledger,
            name,
            point.clone(),
            move |state| {
                if let Some(then) = waiting.take() {
                    then(state);
                }
            },
        ) {
            Ok(wait) => self.gpu_waits.push(wait),
            Err(error) => {
                tracing::warn!(
                    error = &error as &dyn std::error::Error,
                    "could not wait for the GPU on the event loop; waiting here"
                );
                if point.wait().is_err() {
                    tracing::warn!("the GPU did not finish");
                }
                if let Some(then) = work.take() {
                    then(self);
                }
            }
        }
    }

    /// Takes a screenshot of `target` (of `window`, for the window ones)
    /// and saves it in `directory`, or the default one. Nothing here waits
    /// for the GPU or encodes an image: the pixels are asked for now, read
    /// once the GPU has them, and encoded and written by a thread, as a stall
    /// holds up everything, a key's release among it, and a program
    /// repeating the key until it sees that repeats it.
    fn take_screenshot(
        &mut self,
        target: ScreenshotTarget,
        directory: Option<&str>,
        window: Option<WindowId>,
    ) {
        let bounds = self.pointer_output_bounds();
        let pending = match self.begin_shoot(target, window) {
            Ok(pending) => pending,
            Err(message) => {
                tracing::warn!(%target, message, "screenshot not saved");
                self.announce_level_on("Screenshot not saved".to_owned(), bounds);
                return;
            }
        };
        let home = std::env::var_os("HOME").map_or_else(PathBuf::new, PathBuf::from);
        let directory = directory.map_or_else(
            || Self::default_screenshot_directory(&home),
            |given| Screenshot::directory_named(given, &home),
        );
        let file_name = Screenshot::file_name(&ZonedDateTime::now());
        let job = ScreenshotJob {
            target,
            bounds,
            directory,
            file_name,
            pending,
        };
        let readiness = job.pending.readiness();
        self.when_capture_done("a screenshot's pixels", readiness, move |state| {
            state.finish_screenshot(job);
        });
    }

    /// Reads the pixels of `job`'s screenshot, which the GPU has had a
    /// frame to deliver, and has a thread encode and save it.
    fn finish_screenshot(&mut self, job: ScreenshotJob) {
        let ScreenshotJob {
            target,
            bounds,
            directory,
            file_name,
            pending,
        } = job;
        let shots = match self.finish_shoot(pending) {
            Ok(shots) => shots,
            Err(message) => {
                tracing::warn!(%target, message, "screenshot not saved");
                self.announce_level_on("Screenshot not saved".to_owned(), bounds);
                return;
            }
        };
        let mailbox = self.mailbox.clone();
        let spawned = std::thread::Builder::new()
            .name("screenshot".to_owned())
            .spawn(move || {
                let result = shots
                    .into_screenshot()
                    .and_then(|shot| shot.save(&directory, &file_name))
                    .map_err(|error| match std::error::Error::source(&error) {
                        Some(cause) => format!("{error}: {cause}"),
                        None => error.to_string(),
                    });
                let saved = SavedScreenshot {
                    target,
                    bounds,
                    result,
                };
                // The compositor having stopped, there is no one to tell.
                if !mailbox.post("a screenshot's result", move |state| {
                    state.report_screenshot(saved);
                }) {
                    tracing::debug!("the screenshot was saved after vaht stopped");
                }
            });
        if let Err(error) = spawned {
            tracing::warn!(%target, %error, "screenshot not saved");
            self.announce_level_on("Screenshot not saved".to_owned(), bounds);
        }
    }

    /// Tells the person how a screenshot's saving went.
    fn report_screenshot(&mut self, saved: SavedScreenshot) {
        let SavedScreenshot {
            target,
            bounds,
            result,
        } = saved;
        match result {
            Ok(path) => {
                tracing::info!(%target, path = %path.display(), "screenshot saved");
                self.announce_level_on(format!("Saved {}", path.display()), bounds);
            }
            Err(message) => {
                tracing::warn!(%target, message, "screenshot not saved");
                self.announce_level_on("Screenshot not saved".to_owned(), bounds);
            }
        }
    }

    /// Draws what `target` shows as the screen shows it now (the focused
    /// `window` alone, or the outputs it names laid out as they are), and
    /// asks for the pixels without waiting for them.
    ///
    /// # Errors
    ///
    /// Returns why not, for a person: no window is focused, or an image
    /// could not be drawn.
    fn begin_shoot(
        &mut self,
        target: ScreenshotTarget,
        window: Option<WindowId>,
    ) -> Result<PendingShots, String> {
        let part = match target {
            ScreenshotTarget::Window => Some(WindowPart::Content),
            ScreenshotTarget::FramedWindow => Some(WindowPart::Framed),
            ScreenshotTarget::All | ScreenshotTarget::Output => None,
        };
        if let Some(part) = part {
            let view = window
                .and_then(|id| self.window_capture_view(id, part))
                .ok_or_else(|| "no window is focused".to_owned())?;
            let image = self
                .with_capture_scene(false, |backend, scene| backend.begin_capture(scene, &view))
                .map_err(|error| error.to_string())?;
            return Ok(PendingShots::Window(image));
        }
        let outputs: Vec<Output> = if target == ScreenshotTarget::Output {
            vec![
                self.outputs
                    .at(self.pointer_location())
                    .unwrap_or_else(|| self.outputs.primary())
                    .clone(),
            ]
        } else {
            self.outputs.iter().cloned().collect()
        };
        let mut parts = Vec::with_capacity(outputs.len());
        for output in outputs {
            let view = CaptureView::Output(output.clone());
            let image = self
                .with_capture_scene(false, |backend, scene| backend.begin_capture(scene, &view))
                .map_err(|error| error.to_string())?;
            parts.push(PendingOutput {
                image,
                area: Outputs::geometry(&output),
                scale: output.current_scale().fractional_scale(),
                transform: output.current_transform(),
            });
        }
        Ok(PendingShots::Outputs(parts))
    }

    /// Reads the pixels of what [`Self::begin_shoot`] drew.
    ///
    /// # Errors
    ///
    /// Returns why not, for a person.
    fn finish_shoot(&mut self, pending: PendingShots) -> Result<Shots, String> {
        match pending {
            PendingShots::Window(image) => self
                .backend
                .finish_capture(image)
                .map(Shots::Window)
                .map_err(|error| error.to_string()),
            PendingShots::Outputs(parts) => parts
                .into_iter()
                .map(|part| {
                    Ok(OutputShot {
                        image: self
                            .backend
                            .finish_capture(part.image)
                            .map_err(|error| error.to_string())?,
                        area: part.area,
                        scale: part.scale,
                        transform: part.transform,
                    })
                })
                .collect::<Result<_, String>>()
                .map(Shots::Outputs),
        }
    }

    /// Returns where screenshots go unless a directory is given.
    fn default_screenshot_directory(home: &Path) -> PathBuf {
        let pictures = std::env::var_os("XDG_PICTURES_DIR").map(PathBuf::from);
        Screenshot::default_directory(pictures, home)
    }

    /// Hides the level indicator.
    fn hide_level_indicator(&mut self) {
        self.level_indicator_timer = None;
        if self.level_indicator.hide() {
            self.schedule_render();
        }
    }

    /// Shows the tooltip for what the pointer has rested on.
    pub(crate) fn show_tooltip(&mut self) {
        let pointer = self.pointer_location();
        let bounds = self
            .outputs
            .at(pointer)
            .map_or_else(|| self.outputs.primary_geometry(), Outputs::geometry);
        let pointer = pointer.to_i32_round();
        self.tooltip
            .show(pointer, bounds, (&self.config.style, &mut self.typesetter));
        tracing::debug!("tooltip shown");
        self.schedule_render();
    }

    /// Moves the pointer to `location`, telling the surface under it.
    pub(crate) fn move_pointer_to(&mut self, location: Point<f64, Logical>, time: InputTime) {
        // With strict sloppy focus, what was under the pointer where it
        // was, as the windows are stacked now: moving within one window
        // never moves focus, however it came there.
        let was_over = (self.config.settings.focus.model == FocusModel::StrictSloppy)
            .then(|| {
                let from = self.pointer_location();
                self.scene()
                    .target_at(from)
                    .as_ref()
                    .and_then(PointerTarget::window)
            })
            .flatten();
        let outputs = &self.outputs;
        let mut has_shown = false;
        for taskbar in self.taskbars.iter_mut() {
            let whole = outputs
                .named(taskbar.output())
                .map_or_else(|| outputs.primary_geometry(), Outputs::geometry);
            has_shown |= taskbar.follow_pointer(
                location,
                whole,
                EventLoopHandles::new(&self.loop_handle, &self.ledger),
            );
        }
        if has_shown {
            // It showed: its clock ticks again, and the output shows it.
            self.schedule_clock();
            self.schedule_render();
        }
        self.follow_tooltip(location);
        if self.menus.is_dragging() {
            let bounds = self.output_areas().at(location.to_i32_round()).usable;
            if self.menus.drag_to(location, bounds) {
                self.schedule_render();
            }
        }
        if self.menus.is_open()
            && self.menus.follow_pointer(
                location,
                self.config.settings.menus.submenu_delay(),
                EventLoopHandles::new(&self.loop_handle, &self.ledger),
            )
        {
            self.schedule_render();
        }
        // Over a menu, no client has the pointer; a window dragged along
        // with a drag and drop is no drop target.
        let dragged = self.dragged_window().map(|(window, _)| window);
        let target = if self.menus.covers(location) {
            None
        } else {
            self.scene().passing_through(dragged).target_at(location)
        };
        let pointer = self
            .seat
            .get_pointer()
            .expect("the seat gets a pointer at startup");
        if let Some(window) = target.as_ref().and_then(PointerTarget::window)
            && !pointer.is_grabbed()
            && was_over != Some(window)
        {
            self.pointer_entered(window);
        }
        // A titlebar button under the pointer shows it.
        let on_titlebar = match &target {
            Some(PointerTarget::Window(WindowTarget::Frame {
                window,
                part: FramePart::Titlebar(_),
            })) => Some((*window, location)),
            _ => None,
        };
        if self.window_manager.hover_titlebar(on_titlebar) {
            self.schedule_render();
        }
        // Over a frame, no client has the pointer: the frame is vaht's.
        let under = target.as_ref().and_then(PointerTarget::client_surface);
        let moved_from = pointer.current_location();
        pointer.motion(
            self,
            under,
            &MotionEvent {
                location,
                serial: SERIAL_COUNTER.next_serial(),
                time,
            },
        );
        pointer.frame(self);
        self.follow_toplevel_drag();
        // Where vaht draws the pointer itself (on the hardware), it shows
        // where it went only in a new frame; elsewhere the host draws it.
        if self.backend.draws_pointer() && moved_from != location {
            self.schedule_render();
        }
    }

    /// Tells the client surface that came under a still pointer that it is
    /// there now. Windows open, move, change stack order and go fullscreen
    /// without the mouse moving; without this the old surface keeps
    /// `wl_pointer` focus, so a game that hides its cursor or locks the
    /// pointer on enter does not get to do either until the mouse jiggles.
    fn refresh_pointer_focus(&mut self) {
        let pointer = self
            .seat
            .get_pointer()
            .expect("the seat gets a pointer at startup");
        if pointer.is_grabbed() {
            return;
        }
        let location = self.pointer_location();
        // What is under the pointer is the same while the pointer and what
        // shows are: settling runs after every batch of requests, most of
        // which change neither.
        let state = (location, self.scene_changes);
        if self.pointer_focus_checked == Some(state) {
            return;
        }
        let dragged = self.dragged_window().map(|(window, _)| window);
        let target = if self.menus.covers(location) {
            None
        } else {
            self.scene().passing_through(dragged).target_at(location)
        };
        let under = target.as_ref().and_then(PointerTarget::client_surface);
        if under.as_ref().map(|(surface, _)| surface) == pointer.current_focus().as_ref() {
            self.pointer_focus_checked = Some(state);
            return;
        }
        pointer.motion(
            self,
            under.clone(),
            &MotionEvent {
                location,
                serial: SERIAL_COUNTER.next_serial(),
                time: InputTime::now(),
            },
        );
        pointer.frame(self);
        if let Some((surface, _)) = under {
            self.activate_pointer_constraint(&surface);
        }
    }

    /// With sloppy focus, focuses `window`, which the pointer is over, and
    /// with auto-raise raises it once the pointer has rested there a while.
    fn pointer_entered(&mut self, window: WindowId) {
        let focus = self.config.settings.focus;
        if !focus.model.follows_pointer() || self.window_manager.focused() == Some(window) {
            return;
        }
        self.window_manager.focus(Some(window));
        self.input.cancel_raise();
        if focus.auto_raise {
            self.input.raise_later(
                window,
                focus.auto_raise_delay(),
                EventLoopHandles::new(&self.loop_handle, &self.ledger),
            );
        }
    }

    /// Presses or releases a pointer button.
    fn handle_pointer_button<B: InputBackend>(&mut self, event: &B::PointerButtonEvent) {
        crate::input_latency::note(
            "button",
            event.button_code(),
            event.state() == ButtonState::Pressed,
            event.time(),
        );
        self.pointer_button(event.button_code(), event.state(), event.time());
    }

    /// Presses or releases the pointer's `button` (`state`) at `time`: a
    /// mouse's, or a touch on vaht's own parts standing in for one.
    pub(crate) fn pointer_button(&mut self, button: u32, state: ButtonState, time: InputTime) {
        let pointer = self
            .seat
            .get_pointer()
            .expect("the seat gets a pointer at startup");
        let serial = SERIAL_COUNTER.next_serial();
        let location = pointer.current_location();
        // The notice is vaht's own: a click on it hides it, and goes no
        // further, nor does that click's release.
        if state == ButtonState::Pressed && self.config_banner.press(location) {
            self.schedule_render();
            return;
        }
        if state == ButtonState::Released && self.config_banner.release() {
            return;
        }
        match state {
            ButtonState::Pressed if !pointer.is_grabbed() => {
                if self.tooltip.hide() {
                    self.schedule_render();
                }
                self.press_button(button, location, serial);
            }
            ButtonState::Pressed => {}
            ButtonState::Released => {
                let menu_of = self.window_manager.release_titlebar_button(location);
                self.release_taskbar_button(location);
                if self.menus.is_open() {
                    // The middle button, or Shift, chooses without closing the
                    // menus, so a style or theme can be tried and another
                    // after it.
                    let keep_open =
                        button == Self::BUTTON_MIDDLE || self.held_modifiers().has_shift();
                    let snapshot = self.menus.snapshot();
                    let chosen = self.menus.release(
                        location,
                        (&self.config.style, &mut self.typesetter),
                        keep_open,
                    );
                    self.finish_menu_choice(chosen, snapshot);
                }
                // Opened after the menus above took this release, or it would
                // choose the item the menu opens under.
                if let Some(window) = menu_of {
                    self.open_menu(&MenuRequest::Window, Some(window));
                }
            }
        }
        // A client clicked has keyboard focus by the time it hears of it.
        self.settle();
        pointer.button(
            self,
            &ButtonEvent {
                button,
                state,
                serial,
                time,
            },
        );
        pointer.frame(self);
    }

    /// Handles a press of `button` at `location` while nothing holds the
    /// pointer, as `Input` decides: focuses and raises the window there,
    /// then holds a titlebar button, runs a binding, or resizes from a
    /// border.
    fn press_button(&mut self, button: u32, location: Point<f64, Logical>, serial: Serial) {
        self.window_manager.finish_cycle();
        if self.menus.is_open() {
            // A press on a menu is the menu's; elsewhere it closes the
            // menus and goes on to what is there.
            let is_on_menu = self.menus.press(location);
            self.schedule_render();
            if is_on_menu {
                return;
            }
        }
        let target = self.scene().target_at(location);
        let is_on_titlebar_button = match &target {
            Some(PointerTarget::Window(WindowTarget::Frame {
                window,
                part: FramePart::Titlebar(_),
            })) => self
                .window_manager
                .has_titlebar_button_at(*window, location),
            _ => false,
        };
        let press = ButtonPress {
            button,
            target: target.as_ref(),
            modifiers: self.held_modifiers(),
            is_on_titlebar_button,
            time: Instant::now(),
        };
        let (window, then) = match self.input.press(&press, &self.config) {
            PressOutcome::ClickLayer(surface) => {
                self.layers.click(&surface);
                return;
            }
            PressOutcome::ClickUnmanaged => return,
            PressOutcome::ClickTaskbar { window, then } => (window, then),
            PressOutcome::Click {
                window,
                raises,
                then,
            } => {
                if let Some(raised) = window.filter(|_| raises) {
                    self.window_manager.raise(raised);
                }
                self.window_manager.focus(window);
                (window, then)
            }
        };
        let start = Press {
            start: GrabStartData {
                focus: None,
                button,
                location,
            },
            serial,
        };
        match then {
            AfterClick::HoldTitlebarButton(pressed) => {
                self.window_manager.press_titlebar_button(pressed, location);
            }
            AfterClick::HoldTaskbarButton => {
                if let Some(taskbar) = self.taskbars.at_mut(location) {
                    taskbar.press(location);
                }
                self.schedule_render();
            }
            AfterClick::AskTrayItem(item, action) => {
                self.taskbars.act_on_tray(item, action, location);
                self.tray_grant = self
                    .taskbars
                    .tray_item_pid(item)
                    .map(|pid| (pid, Instant::now()));
            }
            AfterClick::RunBinding { press, drag } => {
                if let Some(command) = press {
                    let mut context = ExecutionContext::for_press(window, start.clone());
                    self.execute(&command, &mut context);
                }
                let pointer = self
                    .seat
                    .get_pointer()
                    .expect("the seat gets a pointer at startup");
                // Unless the binding started a drag, hold the press, so it
                // never reaches a client.
                if !pointer.is_grabbed() {
                    self.set_grab(WindowGrab::hold(window, drag.map(|drag| *drag), start));
                }
            }
            AfterClick::DragFrame(dragged, drag) => {
                self.start_window_grab(dragged, drag, start.start, serial);
            }
            AfterClick::PassToClient => {}
        }
    }

    /// Scrolls the surface under the pointer, unless the wheel is bound
    /// there.
    fn handle_pointer_axis<B: InputBackend>(&mut self, event: &B::PointerAxisEvent) {
        let steps = event.amount_v120(Axis::Vertical);
        // A wheel that reports part of a notch at a time makes a notch of
        // them: a binding runs once for it.
        let notches = steps.map_or(0, |steps| {
            self.input.wheel.turn(steps, event.time().millis())
        });
        if self.scroll_tray_item(steps, notches) || self.run_scroll_binding(steps, notches) {
            return;
        }
        let pointer = self
            .seat
            .get_pointer()
            .expect("the seat gets a pointer at startup");
        pointer.axis(self, input::axis_frame::<B>(event));
        pointer.frame(self);
    }

    /// Runs what a wheel turn of `steps` (in 120ths of a notch, positive
    /// down) is bound to where the pointer is; returns whether it was bound.
    fn run_scroll_binding(&mut self, steps: Option<f64>, notches: i32) -> bool {
        let pointer = self
            .seat
            .get_pointer()
            .expect("the seat gets a pointer at startup");
        let Some(steps) = steps.filter(|_| !pointer.is_grabbed()) else {
            return false;
        };
        let target = self.scene().target_at(pointer.current_location());
        let Some(command) = self
            .config
            .bindings
            .scroll(target.as_ref(), self.held_modifiers(), steps)
            .cloned()
        else {
            return false;
        };
        let window = target.as_ref().and_then(PointerTarget::binding_window);
        for _ in 0..notches.unsigned_abs() {
            self.execute(&command, &mut ExecutionContext::for_window(window));
        }
        true
    }

    /// Tells clients how a held key repeats, as `settings` say.
    fn apply_keyboard_settings(&self, settings: KeyboardSettings) {
        if let Some(keyboard) = self.seat.get_keyboard() {
            keyboard.change_repeat_info(repeat_rate(settings), repeat_delay(settings));
        }
    }

    /// Creates the seat with its keyboard and pointer.
    fn create_seat(
        state: &mut SeatState<Self>,
        display: &DisplayHandle,
    ) -> Result<Seat<Self>, RunError> {
        let mut seat = state.new_wl_seat(display, "seat0");
        seat.add_keyboard(
            XkbConfig::default(),
            repeat_delay(KeyboardSettings::default()),
            repeat_rate(KeyboardSettings::default()),
        )
        .map_err(RunError::Keyboard)?;
        seat.add_pointer();
        Ok(seat)
    }
}

impl fmt::Debug for Compositor {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("Compositor")
            .field("socket_name", &self.listener.socket_name())
            .field("windows", &self.window_manager.window_count())
            .field("focused", &self.window_manager.focused())
            .finish_non_exhaustive()
    }
}

/// How vaht should run.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RunOptions {
    /// Which backend to run on.
    pub backend: BackendChoice,
    /// Where the configuration files are (normally `~/.config/vaht`).
    pub config_directory: PathBuf,
    /// vaht's own program; its dialogs and settings window are the programs
    /// beside it (`vaht-dialog`, `vaht-settings`).
    pub executable: PathBuf,
    /// Whether Xwayland may start, if the settings want it; off for runs
    /// that need no X11 programs, such as most tests.
    pub allows_xwayland: bool,
    /// The log file's limits, which `[logging]` sets as it changes; none
    /// when there is no log file.
    pub log_rotation: Option<LogRotation>,
    /// Which events are recorded, which `vaht log-filter` changes; none
    /// when vaht runs without logging of its own (tests).
    pub log_filter: Option<LogFilterHandle>,
}

/// Work that waits for a better moment than the one it is asked at.
#[derive(Debug, Clone, Copy)]
struct DueLater {
    /// The count of the descriptors held at start: it waits for the work
    /// threads to be done, since a file one is reading at that moment is not
    /// held for good.
    at_start: bool,
    /// The same count after the clients that left were let go of, for the
    /// tests that wait for it.
    after_clients_left: bool,
    /// Laying text out once in each typeface the style uses: it waits for
    /// the first frame, so that frame, and the monitors showing it, do not.
    fonts_warm: bool,
}

/// What runs when the render thread says a capture is done.
type CaptureWaiter = Box<dyn FnOnce(&mut Compositor)>;

/// A screenshot drawn, whose pixels are on their way.
enum PendingShots {
    /// A window's.
    Window(PendingCapture),
    /// Each output's.
    Outputs(Vec<PendingOutput>),
}

impl PendingShots {
    /// Returns what is waited for before all of it is drawn: its last part,
    /// drawn after the others by the same renderer.
    fn readiness(&self) -> Readiness {
        match self {
            Self::Window(image) => image.readiness(),
            Self::Outputs(parts) => parts.last().map_or_else(
                || Readiness::Gpu(SyncPoint::signaled()),
                |part| part.image.readiness(),
            ),
        }
    }
}

/// One output's part of a screenshot on its way.
struct PendingOutput {
    /// Its pixels.
    image: PendingCapture,
    /// Where the output is in the layout, in logical pixels.
    area: Rectangle<i32, Logical>,
    /// How much larger than logical pixels its image is.
    scale: f64,
    /// How its monitor is turned.
    transform: Transform,
}

/// A screenshot taken and waiting for its pixels.
struct ScreenshotJob {
    /// What was shot.
    target: ScreenshotTarget,
    /// Where on the screens to say how it went.
    bounds: Rectangle<i32, Logical>,
    /// Where it is saved.
    directory: PathBuf,
    /// What it is called.
    file_name: String,
    /// Its pixels, on their way.
    pending: PendingShots,
}

/// How saving a screenshot went, as its thread reports it.
#[derive(Debug)]
struct SavedScreenshot {
    /// What was shot.
    target: ScreenshotTarget,
    /// Where on the screens to say so.
    bounds: Rectangle<i32, Logical>,
    /// Where it was saved, or why not.
    result: Result<PathBuf, String>,
}

/// Why vaht could not start or keep running.
#[derive(Debug, thiserror::Error)]
pub enum RunError {
    /// The event loop could not be created.
    #[error("could not create the event loop")]
    EventLoop(#[source] calloop::Error),

    /// The Wayland display could not be created.
    #[error("could not create the Wayland display")]
    Display(#[source] smithay::reexports::wayland_server::backend::InitError),

    /// vaht could not listen for clients.
    #[error("could not listen for clients")]
    Listen(#[from] ListenError),

    /// The signals vaht handles could not be registered.
    #[error("could not watch for signals")]
    WatchSignals(#[source] calloop::Error),

    /// The keyboard's keymap could not be compiled.
    #[error("could not set up the keyboard")]
    Keyboard(#[source] smithay::input::keyboard::Error),

    /// No backend could start.
    #[error("could not start a backend")]
    Backend(#[from] BackendError),

    /// Waiting for events failed.
    #[error("could not wait for events")]
    WaitForEvents(#[source] calloop::Error),

    /// Reading from clients failed.
    #[error("could not read from clients")]
    DispatchClients(#[source] io::Error),
}

/// Returns `settings`' repeat delay as the protocol sends it, in milliseconds.
fn repeat_delay(settings: KeyboardSettings) -> i32 {
    i32::try_from(settings.repeat_delay_milliseconds).unwrap_or(i32::MAX)
}

/// Returns `settings`' repeat rate as the protocol sends it, per second.
fn repeat_rate(settings: KeyboardSettings) -> i32 {
    i32::try_from(settings.repeat_rate.get()).unwrap_or(i32::MAX)
}
