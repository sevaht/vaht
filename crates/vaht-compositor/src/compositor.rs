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
use std::io;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant};

use smithay::backend::input::{
    AbsolutePositionEvent, Event, InputBackend, InputEvent, KeyState, KeyboardKeyEvent,
    PointerMotionEvent, Switch, SwitchState, SwitchToggleEvent as _,
};
use smithay::backend::renderer::sync::SyncPoint;
use smithay::desktop::utils::OutputPresentationFeedback;
use smithay::desktop::utils::send_frames_surface_tree;
use smithay::desktop::{
    PopupKind, PopupManager, find_popup_root_surface, get_popup_toplevel_coords,
};
use smithay::input::keyboard::{KeyboardSource, KeymapFile, XkbConfig};
use smithay::input::pointer::{Focus, GrabStartData, RelativeMotionEvent};
use smithay::input::{Seat, SeatState};
use smithay::output::Output;
use smithay::reexports::calloop::{EventLoop, LoopHandle};
use smithay::reexports::wayland_server::protocol::wl_data_source::WlDataSource;
use smithay::reexports::wayland_server::protocol::wl_seat::WlSeat;
use smithay::reexports::wayland_server::protocol::wl_surface::WlSurface;
use smithay::reexports::wayland_server::{Display, DisplayHandle, Resource as _};
use smithay::utils::{Logical, Point, Rectangle, Serial};
use smithay::wayland::compositor::{get_parent, is_sync_subsurface};
use smithay::wayland::dmabuf::DmabufGlobal;
use smithay::wayland::keyboard_shortcuts_inhibit::KeyboardShortcutsInhibitorSeat as _;
use smithay::wayland::shell::xdg::{PopupSurface, ToplevelSurface};
use vaht_ipc::WorkspaceNumber;
use vaht_ui::Typesetter;

use crate::backend::{Backend, BackendChoice, BackendError};
use crate::event_loop_handles::EventLoopHandles;
use crate::log_fields;
use crate::protocols::LayerClicks;
use crate::render::RenderTicket;
use std::collections::HashMap;

use crate::appearance_portal::AppearancePortal;
use crate::backend::{FrameReport, Readiness, RenderError, RenderPass};
use crate::brightness::Brightness;
use crate::buffer_fences::FenceWaits;
use crate::bus::Bus;
use crate::capture::ScreenCapture;
use crate::chord_recording::ChordRecording;
use crate::client::{ClientListener, ListenError};
use crate::client_cleanup::{ClientCleanup, FrameCounted};
use crate::config::KeyboardSettings;
use crate::config::SwitchKind;
use crate::config::{
    Action, Command, Config, ConfigSource, Delay, ResizeFrom, WindowManagerAction,
};
use crate::config_banner::BannerOutput;
use crate::config_state::ConfigState;
use crate::cursor::Cursor;
use crate::debug_hooks::DebugHooks;
use crate::event_source::{self, EndingSource, EventSource, GpuWait, Timer};
use crate::execution::ExecutionContext;
use crate::focus_target::FocusTarget;
use crate::frame_pacing::FramePacing;
use crate::gestures;
use crate::grab::{GrabKind, WindowGrab};
use crate::icon_reader::IconReader;
use crate::idle::IdleInhibitors;
use crate::input::Input;
use crate::input_emulation::InputEmulation;
use crate::ipc::IpcServer;
use crate::key_mode_popup::ModePopup;
use crate::launcher::{
    BINDINGS_PROGRAM, Launcher, MENUS_PROGRAM, OUTPUTS_PROGRAM, RULES_PROGRAM, SETTINGS_PROGRAM,
};
use crate::layers::{LayerMaps, Layers};
use crate::level_indicator::LevelIndicator;
use crate::locked_screens::{LockedInput, LockedScreens};
use crate::log_filter::LogFilterHandle;
use crate::log_rotation::LogRotation;
use crate::mailbox::Mailbox;
use crate::menu::MenuStack;
use crate::notifications::Notifications;
use crate::output_memory::OutputMemory;
use crate::outputs::{OutputChanges, Outputs};
use crate::picker::Pick;
use crate::presentation::{PresentationQueue, PresentationTicket};
use crate::protocols::{OutputControls, ProtocolStates};
use crate::rate_limit::RateLimit;
use crate::render::RenderEvent;
use crate::render_failures::{FailureResponse, RenderFailures};
use crate::resources::{self, ResourceKind, ResourceLedger};
use crate::scene::{Backdrop, Drawn, FrameTextures, Outline, Scene, SnapOverlay};
use crate::session_lock::SessionLock;
use crate::signals::ProcessSignals;
use crate::tablet;
use crate::taskbar::UserButton;
use crate::taskbars::Taskbars;
use crate::tooltip::Tooltip;
use crate::toplevel_list::{ForeignToplevels, ToplevelList};
use crate::toplevel_management::{
    Covering, HandleRequest, ToplevelManagement, ToplevelStates, WindowFacts,
};
use crate::toplevels::{Standing, Succession, Toplevel, Toplevels};
use crate::touch;
use crate::window_manager::{
    Axes, ClientIcon, ClientRequest, Placement, Window, WindowDrag, WindowId, WindowManager,
    WorkspaceTarget,
};
use crate::window_picking::WindowPicking;
use crate::workspace_pager::{WorkspaceFacts, WorkspaceRequest};
use crate::xwayland::{XwaylandLifecycle, XwaylandServer};
use smithay::wayland::foreign_toplevel_list::ForeignToplevelHandle;
use smithay::xwayland::X11Surface;

mod pointer_constraints;

mod x11;

mod session_activation;

mod input_emulation_flow;

mod menu_flow;

mod taskbar_flow;

mod output_flow;

/// Arranging outputs and changing output profiles, as asked.
mod outputs_window_flow;

mod keyboard_flow;

mod pointer_flow;

mod configuration_flow;

mod icon_flow;

/// The popup of the key mode that is on.
mod key_mode_flow;
/// Telling the user something, by their notification daemon or vaht's drawing.
mod notification_flow;
mod panel_flow;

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
    /// Whether a client has locked the session, and the lock's surfaces.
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
    capture_waiters: HashMap<RenderTicket, CaptureWaiter>,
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
    /// The taskbar button of the user's own whose command is running: a menu
    /// it opens starts at it.
    pub(crate) clicked_button: Option<UserButton>,
    /// The button of the user's own whose click opened the menu that is open,
    /// which is drawn pressed until the menu closes.
    pub(crate) menu_button: Option<UserButton>,
    /// The clicks on layer surfaces that let a window come forward.
    pub(crate) layer_clicks: LayerClicks,
    /// The tooltip for what the pointer rests on.
    pub(crate) tooltip: Tooltip,
    /// The panel that shows a level just changed (the brightness).
    pub(crate) level_indicator: LevelIndicator,
    /// The popup of the key mode that is on.
    pub(crate) key_mode_popup: ModePopup,
    /// The laptop screen's backlight.
    pub(crate) brightness: Brightness,
    /// The notifications sent to the user's notification daemon.
    pub(crate) notifications: Notifications,
    /// Telling programs which colors are preferred, once started.
    pub(crate) appearance_portal: Option<AppearancePortal>,
    /// What the screens of a locked session are doing.
    pub(crate) locked_screens: LockedScreens,
    /// The run of frames that failed to draw, if one is going.
    render_failures: RenderFailures,
    /// Draws again after a failed frame.
    render_retry: Option<Timer<Compositor>>,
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
    /// What clients that released something or left still owe a cleanup of:
    /// renderers and Smithay may still reference their memory.
    pub(crate) client_cleanup: ClientCleanup,
    /// The connected clients, whose requests are handled one at a time.
    pub(crate) clients: crate::client::ClientRoster,
    /// What waits for a better moment.
    due_later: DueLater,
    /// The configuration in effect.
    pub(crate) config: Config,
    /// Where the configuration comes from, what was changed in place, and
    /// its problems notice.
    pub(crate) config_state: ConfigState,
    /// Starts programs and reaps them.
    pub(crate) launcher: Launcher,
    /// Registers timers and other sources with the event loop.
    pub(crate) loop_handle: LoopHandle<'static, Self>,
    /// What was tried on the outputs and goes back unless kept.
    pub(crate) pending_revert: Option<outputs_window_flow::PendingRevert>,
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
    /// The program waiting for the next key chord, if one is.
    pub(crate) chord_recording: Option<ChordRecording>,
    /// The program waiting for the next click on a window, if one is.
    pub(crate) window_picking: Option<WindowPicking>,
    /// The button of the click that picked a window, whose release is not
    /// passed on either.
    pub(crate) picking_button: Option<u32>,
    /// The application a window rule was asked for, until the Window rules
    /// window takes it.
    pub(crate) rule_subject: Option<String>,
    /// The signals vaht handles, registered with the event loop.
    _signals: EventSource<Self>,
    /// What waits for the GPU to finish drawing a capture.
    gpu_waits: Vec<GpuWait<Self>>,
    /// Where threads hand back what they made.
    pub(crate) mailbox: Mailbox,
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
        let on_their_way = compositor.land_frames();
        if !on_their_way.is_empty() {
            tracing::warn!(
                outputs = ?on_their_way,
                "a frame is still on its way to an output as vaht lets go of it"
            );
        }
        // Letting go of the outputs and the GPU is where the outputs go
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
        self.follow_chord_recording();
        self.follow_window_picking();
        self.follow_menu_button();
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
    /// The longest vaht waits at exit for frames on their way to land: many
    /// refreshes even at 24 Hz.
    const LANDING_WAIT: Duration = Duration::from_millis(500);
    /// How often it looks whether they have.
    const LANDING_POLL: Duration = Duration::from_millis(2);

    /// How many waits vaht finishes in before it gives up and says so.
    const QUIESCE_PASSES: usize = 20;

    /// Returns whether nothing is left to do for what clients released.
    ///
    /// That is no cleanup waiting, no frame due to drop the last references,
    /// and every client that left counted as gone.
    fn is_idle(&self) -> bool {
        self.client_cleanup
            .is_settled(self.ledger.count(ResourceKind::Client).live)
            && !self.due_later.after_clients_left
            && self.background_work() == 0
    }

    /// Draws nothing more, and waits a moment for the frames on their way to
    /// reach their outputs; returns the outputs whose frame has not.
    ///
    /// On NVIDIA, an exit with a flip still pending once saw every display
    /// head's commit time out, 3 s each, twice over: the outputs sat on the
    /// console with vaht holding the keyboard for 20 s. A pending flip is the
    /// suspected trigger, not a proven one (upstream.md, issue 4).
    fn land_frames(&mut self) -> Vec<String> {
        let started = Instant::now();
        self.backend.stop_drawing(Self::LANDING_WAIT);
        loop {
            let on_their_way = self.backend.outputs_with_frame_on_its_way();
            if on_their_way.is_empty() || started.elapsed() >= Self::LANDING_WAIT {
                tracing::debug!(
                    took_milliseconds = log_fields::milliseconds(started.elapsed()),
                    "the frames on their way were waited for"
                );
                return on_their_way;
            }
            // The render thread finishes the flips on its own loop.
            std::thread::sleep(Self::LANDING_POLL);
        }
    }

    /// Does what is still left to do before vaht stops.
    ///
    /// That is the cleanup of a client that left just before the signal, and
    /// the frame that lets go of its buffers, so what vaht holds at exit does
    /// not depend on when the signal came. What is held after that is held for
    /// good.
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
        // Read first: the outputs are set up in the modes it wants.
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
        let window_manager =
            WindowManager::new(&config.settings, Self::bare_output_areas(&outputs, &config));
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
            level_indicator: LevelIndicator::default(),
            key_mode_popup: ModePopup::default(),
            brightness: Brightness::find(Bus::System),
            notifications: Notifications::new(Bus::Session),
            appearance_portal: None,
            render_failures: RenderFailures::default(),
            locked_screens: LockedScreens::default(),
            render_retry: None,
            tray_grant: None,
            clicked_button: None,
            menu_button: None,
            layer_clicks: LayerClicks::default(),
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
            client_cleanup: ClientCleanup::default(),
            clients: crate::client::ClientRoster::default(),
            due_later: DueLater {
                at_start: true,
                after_clients_left: false,
                fonts_warm: true,
            },
            config,
            config_state: ConfigState::new(config_source, config_banner),
            launcher,
            pending_revert: None,
            loop_handle: handle.clone(),
            start_time: Instant::now(),
            is_running: true,
            listener,
            sandbox_listeners: Vec::new(),
            ipc,
            pick: None,
            chord_recording: None,
            window_picking: None,
            picking_button: None,
            rule_subject: None,
            _signals: signals,
            gpu_waits: Vec::new(),
            mailbox,
            _mailbox_source: mailbox_source,
        };
        compositor.start(&output_changes);
        Ok(compositor)
    }

    /// Starts what runs alongside the compositor once it is made.
    ///
    /// That is the configuration's watch, the taskbar's services, input
    /// devices' settings, Xwayland (if the command line allows it), the
    /// autostart programs (once Xwayland is ready, if it is starting), and the
    /// outputs' `output_changes`.
    fn start(&mut self, output_changes: &OutputChanges) {
        if let Some(rotation) = &self.log_rotation {
            rotation.follow(self.config.settings.logging);
        }
        self.config_state
            .source
            .watch(&self.loop_handle, &self.ledger);
        self.watch_desktop_entries();
        self.start_taskbar_services();
        self.follow_color_scheme();
        self.warm_menu_icons();
        if let Backend::Drm(backend) = &mut self.backend {
            backend.set_input_settings(&self.config.settings.input);
        }
        self.apply_keyboard_settings(self.config.settings.keyboard);
        self.start_xwayland();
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
                level_indicator: self.level_indicator.panel(),
                key_mode_popup: &self.key_mode_popup,
                config_banner: &self.config_state.banner,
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

    /// Follows each output's report of the frame it drew.
    ///
    /// It tells clients which buffers suit the output now, and keeps the
    /// feedback of the frame sent to it until the frame shows.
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
                level_indicator: self.level_indicator.panel(),
                key_mode_popup: &self.key_mode_popup,
                config_banner: &self.config_state.banner,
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

    /// Follows a frame the backend drew: tells clients, the outputs' and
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
        // A frame under way when its output was turned off is drawn, but
        // what shows there is not told to draw again until it wakes.
        let awake: Vec<Output> = pass
            .drawn
            .iter()
            .filter(|output| self.output_controls.power.is_on(output))
            .cloned()
            .collect();
        self.tell_frames_drawn(&self.scene(), &awake, time);
        self.follow_render_result(pass.result);
        self.note_cleanup_frame();
        // What shows changed, and with it whether idle is inhibited.
        self.refresh_idle_inhibition();
        self.confirm_session_lock(&pass.drawn, time);
        // An animated pointer moves on by itself.
        if draws_pointer && self.cursor.is_animated() {
            self.schedule_render();
        }
        // An output refreshes when its page flips; other outputs refresh as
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
            RenderEvent::SnapshotWanted { frame, mut outputs } => {
                // The render thread asked before hearing of an output turned
                // off since: it stays dark, and its windows are not told to
                // draw.
                outputs.retain(|&key| {
                    self.backend
                        .output_for(key)
                        .is_none_or(|output| self.output_controls.power.is_on(&output))
                });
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
    fn run_capture_waiter(&mut self, ticket: RenderTicket) {
        if let Some(then) = self.capture_waiters.remove(&ticket) {
            then(self);
        }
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

    /// Styles the taskbars and menus for the workspace shown, if it is not
    /// the one they were.
    fn follow_shown_workspace(&mut self) {
        let shown = WorkspaceNumber::new(self.window_manager.current_workspace().number());
        if !self.config.looks.show(shown) {
            return;
        }
        for taskbar in self.taskbars.iter_mut() {
            taskbar.invalidate();
        }
        if let Some(snapshot) = self.menus.snapshot() {
            self.reopen_menus(&snapshot);
        }
    }

    /// Brings every frame's pixels up to date with what it shows.
    ///
    /// Drawing a frame and taking a screenshot both start here, so a
    /// screenshot shows the same as the screen would.
    pub(crate) fn prepare_frames(&mut self) {
        self.follow_shown_workspace();
        // Each panel is painted at the scale of the screen it is shown on.
        let outputs = &self.outputs;
        self.window_manager.paint_frames(
            &self.config.looks,
            (&mut self.typesetter, &mut self.icons),
            |area| outputs.scale_over(area),
        );
        self.frame_textures
            .update(&self.window_manager, &self.config.looks, &self.ledger);
        self.sync_taskbars();
        let outputs = &self.outputs;
        let has_resized = self.taskbars.prepare(
            |name| {
                let whole = outputs.geometry_named(name);
                (whole, outputs.scale_over(whole))
            },
            &self.window_manager,
            (&self.config.looks, self.config_state.source.directory()),
            (&mut self.typesetter, &mut self.icons),
        );
        if has_resized {
            // A taskbar took or gave up a row: maximized windows follow.
            self.refresh_output_area();
        }
        let outputs = &self.outputs;
        self.menus
            .prepare(&self.config.looks, &mut self.typesetter, |name| {
                outputs.scale_over(outputs.geometry_named(name))
            });
        let banner_outputs: Vec<_> = self
            .outputs
            .iter()
            .map(|output| BannerOutput {
                area: Outputs::geometry(output),
                scale: output.current_scale().fractional_scale(),
            })
            .collect();
        self.config_state
            .banner
            .prepare(&banner_outputs, &mut self.typesetter);
        let wallpapered: Vec<_> = self
            .outputs
            .iter()
            .map(|output| {
                let scale = output.current_scale().fractional_scale();
                (output.name(), Outputs::geometry(output), scale)
            })
            .collect();
        self.backdrop.prepare(&wallpapered, &self.window_manager);
        let outline = self.window_manager.outline();
        let outline_look = outline.map(|area| self.look_at(area.loc.to_f64()));
        self.outline.update(
            outline,
            self.config.looks.style(outline_look.unwrap_or_default()),
            outline.map_or(1.0, |area| self.outputs.scale_over(area)),
        );
        self.snap_overlay.update(&self.window_manager);
        self.cursor.prepare(self.start_time.elapsed());
        // What is painted between frames (a menu opening, a tooltip) is
        // painted where the pointer is.
        let pointer = self.pointer_output_bounds();
        self.typesetter.set_scale(self.outputs.scale_over(pointer));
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

    /// Moves the window attached to the drag in progress, if there is one.
    ///
    /// The pointer then holds it where its program said, as the pointer moves,
    /// and as it maps.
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

    /// Notes that the user did something: idle timers start over, and
    /// outputs turned off come on again.
    pub(crate) fn note_activity(&mut self) {
        self.protocols.idle_notifier.notify_activity(&self.seat);
        for output in self.output_controls.power.wake_all() {
            tracing::info!(output = output.name(), "output woken by input");
            self.power_backend(&output, true);
        }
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
                    let flip = switch.flip(is_on);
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

    /// Starts `drag` on the window of `surface`, as its client asks, if the request is genuine.
    ///
    /// It is genuine if the pointer button behind `serial` is still held, on a
    /// surface of the same client. Anything else is a stale or forged request,
    /// and is ignored.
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
        let mut target = self.outputs.geometry_at(location.to_f64());
        target.loc -= get_popup_toplevel_coords(&kind);
        target.loc -= location;
        popup.with_pending_state(|state| {
            state.geometry = state.positioner.get_unconstrained_geometry(target);
        });
    }

    /// Returns how much is being found or painted on threads, or waits to
    /// be, that what shows will show when it is done.
    pub(crate) fn background_work(&self) -> usize {
        self.icons.pending() + self.backdrop.pending()
    }

    /// Carries out what the window manager decided since the last call.
    ///
    /// That is places windows can be put, what clients are asked, where
    /// keyboard focus goes, and whether a frame is needed.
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

    /// Tells the window manager where windows can be placed now.
    fn refresh_output_area(&mut self) {
        self.sync_taskbars_quietly();
        let outputs = self.workspace_areas();
        self.window_manager.set_output_areas(outputs);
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
        if self.client_cleanup.begin_if_due(connected) {
            self.protocols.image_copy_capture.cleanup();
            self.backend.release_unused_textures();
            // The last references to a gone client's buffers go with the
            // frames after it: a frame holds what it draws until it ends, and
            // the renderer what the last one drew until the next. Make sure
            // they are drawn.
            self.schedule_render();
        }
    }

    /// Brings forward the window of the application `app_id`, or runs
    /// `command_line` to start it if there is none.
    fn focus_or_exec(&mut self, app_id: &str, command_line: &str) {
        if !self.focus_window_of(app_id) {
            let token = self.launch_token();
            self.launcher.run_activating(command_line, &token);
        }
    }

    /// Brings forward the topmost window whose application id is `app_id`,
    /// without regard to case; returns whether there is one.
    fn focus_window_of(&mut self, app_id: &str) -> bool {
        let found = self
            .window_manager
            .windows_top_down()
            .find(|window| window.app_id().eq_ignore_ascii_case(app_id))
            .map(Window::id);
        if let Some(window) = found {
            self.window_manager.activate(window);
        }
        found.is_some()
    }

    /// Brings forward or starts the Window rules window, with a new rule
    /// asked for the application of `subject`, if any.
    fn show_rules_window(&mut self, subject: Option<WindowId>) {
        // Before the window comes forward, which is when it looks.
        self.rule_subject = subject
            .and_then(|window| self.window_manager.window(window))
            .map(|window| window.app_id().to_owned());
        self.bring_or_show(RULES_PROGRAM, Launcher::show_rules_window);
    }

    /// Brings forward the window of `program`, or starts it as `show` does:
    /// there is one of each of vaht's windows.
    fn bring_or_show(&mut self, program: &'static str, show: fn(&mut Launcher)) {
        if !self.focus_window_of(program) {
            show(&mut self.launcher);
        }
    }

    /// Runs one action.
    #[expect(clippy::too_many_lines, reason = "one arm for each action")]
    fn run_action(&mut self, action: &Action, context: &mut ExecutionContext<'_>) {
        tracing::debug!(%action, window = ?context.window, "running an action");
        match action {
            Action::WindowManager(action) => self.window_manager.run(action, context.window),
            Action::FocusOrExec {
                app_id,
                command_line,
            } => self.focus_or_exec(app_id, command_line),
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
            Action::GlobalSettings => {
                self.bring_or_show(SETTINGS_PROGRAM, Launcher::show_settings);
            }
            Action::OutputSettings => {
                self.bring_or_show(OUTPUTS_PROGRAM, Launcher::show_outputs_window);
            }
            Action::BindingsSettings => {
                self.bring_or_show(BINDINGS_PROGRAM, Launcher::show_bindings_window);
            }
            Action::MenuSettings => {
                self.bring_or_show(MENUS_PROGRAM, Launcher::show_menus_window);
            }
            Action::RuleSettings => self.show_rules_window(None),
            Action::AddWindowRule => self.show_rules_window(context.window),
            Action::SetStyle(assignment) => {
                if let Err(error) = self.change_settings(assignment.changes()) {
                    tracing::warn!(error, "the style was not set");
                }
            }
            Action::SetSetting(change) | Action::UnsetSetting(change) => {
                self.change_setting(change.clone());
            }
            Action::ApplyProfile(name) => {
                if let Err(message) = self.apply_profile(name) {
                    tracing::warn!(message, "the profile was not applied");
                }
            }
            Action::SaveProfile(name) => {
                if let Err(message) = self.save_profile(name) {
                    tracing::warn!(message, "the outputs were not saved as a profile");
                }
            }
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
                if let Err(error) = self.save_changes() {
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
            Action::KeyMode(switch) => {
                self.input.switch_key_mode(switch, &self.config.bindings);
                self.sync_key_mode_popup(false);
            }
        }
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
        let Some(target) = self.window_manager.window(window) else {
            return;
        };
        let pointer = press.start.location;
        let drag = match resize {
            None => WindowDrag::Move,
            Some(from) => WindowDrag::Resize {
                edges: from.edges(target.frame_geometry().outer, pointer),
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

    /// Tells what `scene` shows on the outputs in `drawn` (those drawn in this pass) that they may draw their next frame.
    ///
    /// Every shown window is told for the outputs it is on. A program told on
    /// every pass, whatever its output, would draw as fast as vaht passes
    /// (every commit of any program), not as fast as its output shows frames.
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

    /// Counts a frame drawn toward letting go of what a gone client held,
    /// and makes sure the next comes while any are due.
    fn note_cleanup_frame(&mut self) {
        match self.client_cleanup.count_frame() {
            FrameCounted::NotWaiting => {}
            FrameCounted::Complete => self.due_later.after_clients_left = true,
            FrameCounted::MoreDue => self.schedule_render(),
        }
    }

    /// Reports that what a gone client held is let go, for the tests that wait for it.
    ///
    /// That is once the frames due are drawn and the last has returned (and
    /// with it what it held).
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

    /// Creates the seat with its keyboard and pointer.
    fn create_seat(
        state: &mut SeatState<Self>,
        display: &DisplayHandle,
    ) -> Result<Seat<Self>, RunError> {
        let mut seat = state.new_wl_seat(display, "seat0");
        seat.add_keyboard(
            XkbConfig::default(),
            KeyboardSettings::default().protocol_repeat_delay(),
            KeyboardSettings::default().protocol_repeat_rate(),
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
    /// vaht's own program; its dialogs and Global settings window are the programs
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
    /// The count of the descriptors held at start.
    ///
    /// It waits for the work threads to be done, since a file one is reading
    /// at that moment is not held for good.
    at_start: bool,
    /// The same count after the clients that left were let go of, for the
    /// tests that wait for it.
    after_clients_left: bool,
    /// Laying text out once in each typeface the style uses: it waits for
    /// the first frame, so that frame, and the outputs showing it, do not.
    fonts_warm: bool,
}

/// What runs when the render thread says a capture is done.
type CaptureWaiter = Box<dyn FnOnce(&mut Compositor)>;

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
