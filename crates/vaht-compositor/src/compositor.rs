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

use std::collections::{BTreeMap, HashMap};
use std::ffi::OsString;
use std::fmt;
use std::io;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use smithay::backend::allocator::dmabuf::Dmabuf;
use smithay::backend::input::{
    AbsolutePositionEvent, Event, InputBackend, InputEvent, KeyState, KeyboardKeyEvent,
    PointerMotionEvent, Switch, SwitchState, SwitchToggleEvent as _,
};
use smithay::desktop::{PopupGrab, PopupManager};
use smithay::input::keyboard::{ContextFlags, KeyboardSource, KeymapFile, XkbConfig};
use smithay::input::pointer::RelativeMotionEvent;
use smithay::input::{Seat, SeatState};
use smithay::reexports::calloop::{EventLoop, LoopHandle};
use smithay::reexports::wayland_server::protocol::wl_data_source::WlDataSource;
use smithay::reexports::wayland_server::protocol::wl_surface::WlSurface;
use smithay::reexports::wayland_server::{Display, DisplayHandle, Resource as _};
use smithay::utils::{Logical, Point, Rectangle};
use smithay::wayland::compositor::get_parent;
use smithay::wayland::dmabuf::DmabufGlobal;
use smithay::wayland::foreign_toplevel_list::ForeignToplevelHandle;
use smithay::wayland::keyboard_shortcuts_inhibit::KeyboardShortcutsInhibitorSeat as _;
use smithay::xwayland::X11Surface;
use vaht_ipc::WorkspaceNumber;
use vaht_ui::Typesetter;

use self::prompt_flow::HeldPrompts;
use crate::backend::BackendServices;
use crate::backend::{
    Backend, BackendChoice, BackendError, BackendRequest, NESTED_SWAP_VARIABLES, RequestedOutputs,
};
use crate::brightness::Brightness;
use crate::buffer_fences::FenceWaits;
use crate::bus::Bus;
use crate::capture::ScreenCapture;
use crate::chord_recording::ChordRecording;
use crate::client::{ClientListener, ListenError};
use crate::client_cleanup::{ClientCleanup, FrameCounted};
use crate::config::KeyboardSettings;
use crate::config::SwitchKind;
use crate::config::{Action, Command, Config, ConfigSource, Delay, WindowManagerAction};
use crate::config_state::ConfigState;
use crate::cursor::Cursor;
use crate::debug_hooks::DebugHooks;
use crate::desktop_settings::{DesktopSettings, DesktopSettingsWatch};
use crate::event_source::RepeatingTimer;
use crate::event_source::{self, EndingSource, EventSource, GpuWait, Timer};
use crate::execution::ExecutionContext;
use crate::focus_target::FocusTarget;
use crate::frame_pacing::FramePacing;
use crate::gestures;
use crate::hang_watch::HangWatch;
use crate::icon_reader::IconReader;
use crate::idle::IdleInhibitors;
use crate::input::Input;
use crate::input_emulation::InputEmulation;
use crate::ipc::{IpcServer, PointerScript, WindowWait};
use crate::key_mode_popup::ModePopup;
use crate::launcher::{
    BINDINGS_PROGRAM, Launcher, MENUS_PROGRAM, OUTPUTS_PROGRAM, RULES_PROGRAM, SETTINGS_PROGRAM,
};
use crate::layers::{LayerMaps, Layers};
use crate::level_indicator::LevelIndicator;
use crate::lock_requests::LockRequests;
use crate::locked_screens::{LockedInput, LockedScreens};
use crate::log_fields::{self, WorkClock};
use crate::log_filter::LogFilterHandle;
use crate::log_rotation::LogRotation;
use crate::mailbox::Mailbox;
use crate::menu::MenuStack;
use crate::not_done::{NotDone, Undone};
use crate::notifications::Notifications;
use crate::outputs::{OutputChanges, Outputs};
use crate::picker::Pick;
use crate::presentation::PresentationQueue;
use crate::protocols::LayerClicks;
use crate::protocols::{OutputControls, ProtocolStates};
use crate::readiness;
use crate::realtime::RealtimeRight;
use crate::release_thread::ReleaseThread;
use crate::render::RenderTicket;
use crate::render_failures::RenderFailures;
use crate::resources::{self, ResourceKind, ResourceLedger};
use crate::scene::{Backdrop, Drawn, FrameTextures, Outline, Scene, SnapOverlay};
use crate::scene_changes::{Follower, SceneChanges};
use crate::session_dialogs::SessionDialogs;
use crate::session_lock::SessionLock;
use crate::signals::ProcessSignals;
use crate::tablet;
use crate::taskbar::UserButton;
use crate::taskbars::Taskbars;
use crate::tooltip::Tooltip;
use crate::toplevel_list::ToplevelList;
use crate::toplevel_management::ToplevelManagement;
use crate::toplevels::Toplevels;
use crate::touch;
use crate::window_manager::{Window, WindowId, WindowManager, WorkspaceTarget};
use crate::window_picking::WindowPicking;
use crate::workspace_pager::{WorkspaceFacts, WorkspaceRequest};
use crate::xwayland::{XwaylandLifecycle, XwaylandServer};

mod pointer_constraints;
mod popup_flow;

mod computer_flow;
mod variant_flow;
mod x11;
pub(crate) use x11::Modality;

mod session_activation;
mod session_dialogs_flow;

mod input_emulation_flow;

mod menu_flow;

mod area_inputs;
use area_inputs::AreaInputs;
mod taskbar_flow;

mod output_flow;

/// Arranging outputs and changing output profiles, as asked.
mod outputs_window_flow;
/// The files looks are made of, asked for and changed by clients.
mod style_files_flow;

mod keyboard_flow;

mod pointer_flow;

mod configuration_flow;

mod icon_flow;

mod desktop_settings_flow;

/// Drawing frames, showing them, and telling clients when they were shown.
mod frame_flow;
mod hang_flow;
/// The popup of the key mode that is on.
mod key_mode_flow;
/// Telling the user something, by their notification daemon or vaht's drawing.
mod notification_flow;
mod panel_flow;
/// Starting the person's terminal, web browser and screen locker.
mod program_flow;
mod prompt_flow;
/// Windows and layer surfaces coming, committing and going, and their grabs.
mod window_flow;

/// The script in the configuration directory that vaht runs once when it
/// starts, for the session's services and tray programs.
const AUTOSTART_SCRIPT: &str = "autostart";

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
    /// What the desktop's settings say, which GTK programs follow.
    pub(crate) desktop: DesktopSettings,
    /// Follows the desktop's settings, unless they have no schema.
    desktop_watch: Option<DesktopSettingsWatch>,
    /// Xwayland, for X11 programs, unless the settings turn it off or it
    /// could not start.
    pub(crate) xwayland: Option<XwaylandServer>,
    /// Whether Xwayland may run, and what an Xwayland turned off leaves.
    pub(crate) xwayland_lifecycle: XwaylandLifecycle,
    /// Where a game holding the pointer locked last said it is, on its
    /// surface.
    ///
    /// The pointer goes there when the lock ends.
    pub(crate) pointer_lock_hint: Option<(WlSurface, Point<f64, Logical>)>,
    /// The data source of the drag and drop in progress, if a program's
    /// (`wl_data_device`).
    ///
    /// A window attached to it follows the pointer.
    pub(crate) dragged_source: Option<WlDataSource>,
    /// The same drag's source, which is told how the drag ended.
    pub(crate) held_drag: Option<Arc<dyn crate::protocols::toplevel_drag::EndsDrag>>,
    /// The surfaces asking that the session not go idle.
    pub(crate) idle_inhibitors: IdleInhibitors<WlSurface>,
    /// Whether a client has locked the session, and the lock's surfaces.
    pub(crate) session_lock: SessionLock,
    /// Holds back and lets through clients' paced and timed frames.
    pub(crate) frame_pacing: FramePacing,
    /// The windows whose programs are told to draw a little later.
    held_prompts: HeldPrompts,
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
    /// The grab a program's popup holds, if any.
    popup_grab: Option<PopupGrab<Compositor>>,
    /// The pings programs have yet to answer.
    hang_watch: HangWatch,
    /// Fires when the oldest of those runs out of time.
    hang_deadline: Option<Timer<Self>>,
    /// Pings the focused window's program.
    focus_pings: Option<(WindowId, RepeatingTimer<Self>)>,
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
    /// The button of the user's own whose click opened the menu that is open.
    ///
    /// It is drawn pressed until the menu closes.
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
    /// Hears logind's requests to lock the session, once started.
    pub(crate) lock_requests: Option<LockRequests>,
    /// Keeps the session's own dialogs in the desktop's colors, once GTK 3
    /// was told them.
    session_dialogs: Option<SessionDialogs>,
    /// What the screens of a locked session are doing.
    pub(crate) locked_screens: LockedScreens,
    /// The run of frames that failed to draw, if one is going.
    render_failures: RenderFailures,
    /// Draws again after a failed frame.
    render_retry: Option<Timer<Compositor>>,
    /// Shapes and draws text; shared by every panel.
    pub(crate) typesetter: Typesetter,
    /// Finds application icons, for the taskbar and menus.
    icons: vaht_ui::IconStore,
    /// A watch on the desktop entries, which makes the icons forgotten when
    /// one changes.
    entry_watch: Option<crate::entry_watch::EntryWatch>,
    /// The pause before the icons are forgotten after a desktop entry
    /// changed; another change replaces it.
    pub(crate) entry_refresh: Option<Timer<Self>>,
    /// How many times something that shows changed: a render was asked for.
    pub(crate) scene_changes: SceneChanges,
    /// Which of them what vaht paints was brought up to date with.
    painted: Follower,
    /// Which of them programs listing windows, and pagers, were told of.
    announced: Follower,
    /// Which of them programs managing windows were told of.
    windows_told: Follower,
    /// The pointer's place and the count of [`Self::scene_changes`] when the
    /// surface under the pointer was last found.
    ///
    /// It was then the one with its focus.
    pointer_focus_checked: Option<(Point<f64, Logical>, u64)>,
    /// What the output areas the window manager has were worked out from.
    areas_from: Option<AreaInputs>,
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
    /// The GPU buffers clients destroyed since requests were last handled.
    pub(crate) destroyed_buffers: Vec<Dmabuf>,
    /// Lets go of files whose last close takes long.
    releases: ReleaseThread,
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
    /// The IPC clients waiting for a window to open or close.
    pub(crate) window_waits: Vec<WindowWait>,
    /// What scripts have the pointer doing.
    pub(crate) pointer_script: PointerScript,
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
    /// Runs vaht until it is asked to stop.
    ///
    /// It stops when its host window closes, by a termination signal among
    /// `signals`, or by the `exit` action.
    ///
    /// # Errors
    ///
    /// Returns an error if vaht cannot start, or if waiting for events fails.
    pub fn run(
        options: RunOptions,
        signals: ProcessSignals,
        realtime: RealtimeRight,
    ) -> Result<(), RunError> {
        let mut event_loop: EventLoop<'static, Self> =
            EventLoop::try_new().map_err(RunError::EventLoop)?;
        let mut display: Display<Self> = Display::new().map_err(RunError::Display)?;
        let mut compositor = Self::new(&event_loop.handle(), &display, options, signals)?;
        compositor.center_pointer();
        compositor.run_ahead_of_programs(realtime);
        tracing::info!(
            socket = %compositor.listener.socket_name().to_string_lossy(),
            "accepting clients; start them with WAYLAND_DISPLAY set to the socket"
        );
        readiness::announce(compositor.listener.socket_name());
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

    /// Has the threads that handle input and draw run ahead of other programs,
    /// in a session on the hardware.
    ///
    /// Anywhere else vaht is a program like the others, and `realtime` is given
    /// up.
    fn run_ahead_of_programs(&self, realtime: RealtimeRight) {
        let Some(drawing) = self.backend.session_render_thread() else {
            return;
        };
        match realtime.give_to(vec![nix::unistd::gettid(), drawing]) {
            Ok(()) => tracing::info!("input and drawing run ahead of other programs"),
            Err(error) => tracing::warn!(
                %error,
                "input and drawing run at the usual priority: frames may be late while programs keep every processor busy (as root, `setcap cap_sys_nice+ep` on the installed vaht lets them run ahead)"
            ),
        }
    }

    /// What follows each wait for events.
    ///
    /// That is the work that events made, clients dispatched, what clients
    /// released let go of, and what changed announced.
    ///
    /// # Errors
    ///
    /// Returns an error if clients cannot be dispatched.
    fn finish_pass(&mut self, display: &mut Display<Self>) -> Result<(), RunError> {
        let clock = WorkClock::start();
        if let Some(ipc) = &mut self.ipc {
            ipc.release_ended();
        }
        self.launcher.release_ended_outputs();
        self.follow_input_emulation_question();
        self.follow_pick();
        self.follow_chord_recording();
        self.follow_window_picking();
        self.follow_menu_button();
        self.follow_popup_grab();
        self.follow_focus_pings();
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
        // Only now: before, the client's own reference would be the last.
        for buffer in self.destroyed_buffers.drain(..) {
            self.releases.release(buffer);
        }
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
        // First, as IPC tells the identifiers the windows are announced by.
        if self.announced.catch_up(&self.scene_changes) {
            self.announce_windows();
            self.announce_workspaces();
        }
        // Last, so what clients changed just now is in it.
        self.publish_ipc_events();
        self.follow_window_waits();
        self.announce_outputs();
        self.follow_capture_constraints();
        if let Err(error) = display.flush_clients() {
            tracing::warn!(
                error = &error as &dyn std::error::Error,
                "could not send to clients"
            );
        }
        let total = clock.elapsed();
        if total >= event_source::hold::LIMIT {
            tracing::warn!(
                total_milliseconds = log_fields::milliseconds(total),
                on_processor_milliseconds = clock.on_processor().map(log_fields::milliseconds),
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

    /// Says which client took longest to handle, and how long, for the log.
    ///
    /// It names its process id and name, which are all vaht knows of it.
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

    /// How long one wait for events lasts while vaht finishes before it stops.
    ///
    /// It is longer than a frame, which what is left may wait for.
    const QUIESCE_WAIT: Duration = Duration::from_millis(50);
    /// The longest vaht waits at exit for frames on their way to land: many
    /// refreshes even at 24 Hz.
    const LANDING_WAIT: Duration = Duration::from_millis(500);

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
            && self.releases.pending() == 0
    }

    /// Draws nothing more, and waits a moment for the frames on their way to
    /// reach their outputs.
    ///
    /// It returns the outputs whose frame has not.
    ///
    /// On NVIDIA, an exit with a flip still pending once saw every display
    /// head's commit time out, 3 s each, twice over: the outputs sat on the
    /// console with vaht holding the keyboard for 20 s. A pending flip is the
    /// suspected trigger, not a proven one (upstream.md, issue 4).
    fn land_frames(&mut self) -> Vec<String> {
        let started = Instant::now();
        self.backend.stop_drawing(Self::LANDING_WAIT);
        tracing::debug!(
            took_milliseconds = log_fields::milliseconds(started.elapsed()),
            "the frames on their way were waited for"
        );
        self.backend.outputs_with_frame_on_its_way()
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
        let (mut config, config_banner) = Self::first_config(&config_source);
        let (mailbox, mailbox_source) =
            Mailbox::open(handle, &ledger).map_err(RunError::EventLoop)?;
        // Opening the GPU takes far longer than reading the desktop's settings
        // and the fonts, which threads do meanwhile: the first frame would
        // wait for both.
        let desktop_settings = DesktopSettingsWatch::start(mailbox.clone());
        let typesetter = Typesetter::new(Typesetter::DEFAULT_DOTS_PER_INCH);
        let releases = ReleaseThread::start();
        let mut backend = Backend::start(
            BackendRequest {
                choice: options.backend,
                requested: options.outputs.as_ref(),
            },
            handle,
            &display_handle,
            &ledger,
            BackendServices {
                outputs: &config.outputs,
                mailbox: &mailbox,
                releases: &releases,
            },
        )?;
        protocols.dmabuf_global =
            Self::dmabuf_global(&mut protocols, &mut backend, &display_handle);

        let listener = ClientListener::open(handle, display, &ledger)?;
        let signals = signals
            .watch(handle, &ledger)
            .map_err(RunError::WatchSignals)?;

        let (outputs, output_changes) = Self::first_outputs(&mut backend, &config);
        config.show_on(outputs.display_names());
        let (desktop_watch, desktop) = desktop_settings.wait();
        let window_manager =
            WindowManager::new(&config.settings, Self::bare_output_areas(&outputs, &config));
        let mut launcher = Launcher::new(
            listener.socket_name().to_os_string(),
            options.executable,
            handle,
            &ledger,
        );
        launcher.restore_environment(options.withheld_environment);
        if matches!(backend, Backend::Winit(_)) {
            for (name, _) in NESTED_SWAP_VARIABLES {
                launcher.unset_environment(name);
            }
        }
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
            cursor: Cursor::new(&desktop),
            xwayland: None,
            xwayland_lifecycle: XwaylandLifecycle::new(allows_xwayland),
            pointer_lock_hint: None,
            dragged_source: None,
            held_drag: None,
            idle_inhibitors: IdleInhibitors::default(),
            session_lock: SessionLock::default(),
            frame_pacing: FramePacing::default(),
            held_prompts: HeldPrompts::default(),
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
            input_emulation: None,
            toplevel_list: ToplevelList::default(),
            toplevel_management: ToplevelManagement::new(&display.handle()),
            output_controls: OutputControls::new(&display.handle()),
            window_manager,
            toplevels: Toplevels::default(),
            frame_textures: FrameTextures::default(),
            popups: PopupManager::default(),
            popup_grab: None,
            hang_watch: HangWatch::default(),
            hang_deadline: None,
            focus_pings: None,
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
            lock_requests: None,
            session_dialogs: None,
            render_failures: RenderFailures::default(),
            locked_screens: LockedScreens::default(),
            render_retry: None,
            tray_grant: None,
            clicked_button: None,
            menu_button: None,
            layer_clicks: LayerClicks::default(),
            typesetter,
            icons: Self::icons_in_background(&mailbox, desktop.icon_theme.clone()),
            desktop,
            desktop_watch,
            entry_watch: None,
            entry_refresh: None,
            scene_changes: SceneChanges::default(),
            painted: Follower::default(),
            announced: Follower::default(),
            windows_told: Follower::default(),
            pointer_focus_checked: None,
            areas_from: None,
            capture: ScreenCapture::default(),
            physical_keymap,
            keyboard_focus: None,
            input: Input::default(),
            client_cleanup: ClientCleanup::default(),
            destroyed_buffers: Vec::new(),
            releases,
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
            window_waits: Vec::new(),
            pointer_script: PointerScript::default(),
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
        self.tell_programs_the_cursor();
        self.start_taskbar_services();
        self.listen_for_lock_requests();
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
        // Before anything is started: GTK 3 reads it as a program starts.
        self.tell_gtk_3_the_colors_at_start();
        if self.xwayland.is_some() {
            self.autostart = Autostart::WaitingForXwayland;
            // Wayland services find the session meanwhile.
            self.update_activation_environment(false);
        } else {
            self.run_autostart();
        }
        self.follow_output_changes(output_changes);
    }

    /// Offers `linux-dmabuf` with what `backend` reads.
    ///
    /// With feedback where the GPU is known, so that clients make buffers on
    /// it; none where the backend takes no GPU buffers.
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

    /// Opens the IPC socket beside the Wayland one `listener` opened.
    ///
    /// It returns none, with a warning, if it cannot: vaht works without it.
    fn open_ipc(
        handle: &LoopHandle<'static, Self>,
        listener: &ClientListener,
        ledger: &ResourceLedger,
    ) -> Option<IpcServer> {
        let runtime = vaht_ipc::places::runtime_directory()?;
        let path = vaht_ipc::socket_path(&runtime, listener.socket_name());
        match IpcServer::open(path.clone(), handle, ledger) {
            Ok(server) => {
                tracing::info!(socket = %path.display(), "accepting IPC clients");
                Some(server)
            }
            Err(error) => {
                tracing::warn!(
                    %error,
                    socket = %path.display(),
                    "no IPC: could not open its socket"
                );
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

    /// Returns the root surface of everything clients may show, shown or
    /// hidden, each with its subsurfaces beneath it.
    ///
    /// Windows, X programs' menus, layer surfaces, lock surfaces, and their
    /// popups.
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

    /// Tells idle whether a visible surface asks that the session not go idle.
    ///
    /// It may be a shown window's, or a mapped layer surface's.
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
                is_urgent: self.window_manager.windows_top_down().any(|window| {
                    window.state().attention.is_some() && window.workspace() == workspace
                }),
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
                        self.window_manager.run_or_log(
                            &WindowManagerAction::Workspace(WorkspaceTarget::Numbered(number)),
                            None,
                        );
                    }
                }
                WorkspaceRequest::Remove(index) => {
                    if index + 1 == self.window_manager.workspaces().count() {
                        self.window_manager
                            .run_or_log(&WindowManagerAction::RemoveLastWorkspace, None);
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
                let to = event.position_transformed(area.size) + area.loc.to_f64();
                let location = self.outputs.nearest_point(to);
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

    /// Runs `command` in `context`, for a key, a click or a menu, which are not
    /// told of what did nothing.
    pub(crate) fn execute(&mut self, command: &Command, context: &mut ExecutionContext<'_>) {
        for Undone { action, reason } in self.carry_out(command, context) {
            reason.log(&action);
        }
    }

    /// Runs `command` in `context`, each part of it whatever came of those
    /// before, and returns what did nothing, in order.
    pub(crate) fn carry_out(
        &mut self,
        command: &Command,
        context: &mut ExecutionContext<'_>,
    ) -> Vec<Undone> {
        match command {
            Command::Run(action) => self
                .run_action(action, context)
                .err()
                .map(|reason| Undone {
                    action: action.clone(),
                    reason,
                })
                .into_iter()
                .collect(),
            Command::Sequence(commands) => commands
                .iter()
                .flat_map(|command| self.carry_out(command, context))
                .collect(),
            // The key handling repeats it; here it runs once.
            Command::Repeat { command, .. } => self.carry_out(command, context),
            Command::Toggle(toggle) => self.carry_out(toggle.next(), context),
            Command::If {
                condition,
                then,
                otherwise,
            } => {
                let window = context.window.and_then(|id| self.window_manager.window(id));
                let current = self.window_manager.current_workspace();
                if condition.holds(window, current) {
                    self.carry_out(then, context)
                } else if let Some(otherwise) = otherwise {
                    self.carry_out(otherwise, context)
                } else {
                    Vec::new()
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
                matching
                    .into_iter()
                    .flat_map(|window| {
                        self.carry_out(command, &mut ExecutionContext::for_window(Some(window)))
                    })
                    .collect()
            }
            Command::Delay(delay) => {
                self.run_later(delay, context.window);
                Vec::new()
            }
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

    /// Returns how much is being found or painted on threads, or waits to be.
    ///
    /// What shows will show when it is done.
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
        self.tell_x11_desktop_view();
        self.tell_x11_primary_output();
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
            self.end_window(window, ending);
        }
        self.restack_x11_windows();
        self.sync_keyboard_focus();
        self.refresh_pointer_focus();
        if self.window_manager.take_redraw() {
            self.schedule_render();
        }
    }

    /// Puts a taskbar on each output that has one by the settings, and tells
    /// the window manager where windows can be placed now.
    ///
    /// It does nothing unless something that decides this has changed.
    fn refresh_output_area(&mut self) {
        if self.areas_from.as_ref() == Some(&AreaInputs::of(self)) {
            return;
        }
        self.sync_taskbars();
        let outputs = self.workspace_areas();
        self.window_manager.set_output_areas(outputs);
        // Read again, as the taskbars may have come or gone.
        self.areas_from = Some(AreaInputs::of(self));
        tracing::trace!("output areas worked out");
    }

    /// Lets go of everything still referencing what clients released.
    ///
    /// It does so if anything was released, or a client left, since the last
    /// call.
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
    ///
    /// When it has the focus already, the lowest of them comes forward, so
    /// doing it again goes through them all.
    fn focus_window_of(&mut self, app_id: &str) -> bool {
        let mut windows = self
            .window_manager
            .windows_top_down()
            .filter(|window| window.app_id().eq_ignore_ascii_case(app_id))
            .map(Window::id);
        let Some(topmost) = windows.next() else {
            return false;
        };
        let lowest = windows.last().unwrap_or(topmost);
        let is_focused = self.window_manager.focused() == Some(topmost);
        self.window_manager
            .activate(if is_focused { lowest } else { topmost });
        true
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
    pub(crate) fn run_action(
        &mut self,
        action: &Action,
        context: &mut ExecutionContext<'_>,
    ) -> Result<(), NotDone> {
        tracing::debug!(%action, window = ?context.window, "running an action");
        match action {
            Action::WindowManager(action) => {
                return self.window_manager.run(action, context.window);
            }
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
            Action::StartProgram(role) => return self.start_program(*role),
            Action::StartMoving => return self.start_drag(None, context),
            Action::StartResizing(from) => return self.start_drag(Some(*from), context),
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
                let changes = assignment.changes(&self.config.settings.look_with_variants());
                self.change_settings(changes).map_err(NotDone::Failed)?;
            }
            Action::SetSetting(change) | Action::UnsetSetting(change) => {
                self.change_settings(vec![change.clone()])
                    .map_err(NotDone::Failed)?;
            }
            Action::ApplyProfile(name) => {
                self.apply_profile(name).map_err(NotDone::Failed)?;
            }
            Action::SaveProfile(name) => {
                self.save_profile(name).map_err(NotDone::Failed)?;
            }
            Action::Brightness(change) => return self.change_brightness(*change),
            Action::ScreensOff => self.put_screens_to_sleep(),
            Action::Screenshot { target, directory } => {
                return self.take_screenshot(*target, directory.as_deref(), context.window);
            }
            Action::CycleProfile => {
                let changes = self
                    .outputs
                    .cycle_profile(&self.config.outputs, &mut self.backend)
                    .ok_or(NotDone::NoOtherProfile)?;
                self.follow_output_changes(&changes);
            }
            Action::CyclePrimaryOutput => {
                let changes = self
                    .outputs
                    .cycle_primary(&self.config.outputs)
                    .ok_or(NotDone::NoOtherOutput)?;
                self.follow_output_changes(&changes);
            }
            Action::SetPrimaryOutput(connector) => {
                if !self.outputs.iter().any(|on| on.name() == *connector) {
                    return Err(NotDone::NoOutput(connector.clone()));
                }
                if let Some(changes) = self.outputs.choose_primary(connector) {
                    self.follow_output_changes(&changes);
                }
            }
            Action::SaveSettings => {
                self.save_changes(None).map_err(NotDone::Failed)?;
            }
            Action::SetTitleDialog => {
                let window = context.window.ok_or(NotDone::NoWindow)?;
                self.launcher.show_window_dialog("title", window);
            }
            Action::Exit => self.stop(),
            Action::SetEnvironment { name, value } => {
                self.launcher.set_environment(name.clone(), value.clone());
            }
            Action::OpenMenu(request) => return self.open_menu(request, context.window),
            Action::HideMenus => {
                self.menus.close();
                self.schedule_render();
            }
            Action::Taskbar(action) => return self.run_taskbar_action(action),
            Action::KeyMode(switch) => {
                if !switch.is_default() && !self.config.bindings.has_key_mode(&switch.name) {
                    return Err(NotDone::NoKeyMode(switch.name.clone()));
                }
                self.input.switch_key_mode(switch, &self.config.bindings);
                self.sync_key_mode_popup();
            }
        }
        Ok(())
    }

    /// Counts a frame drawn toward letting go of what a gone client held.
    ///
    /// It makes sure the next comes while any are due.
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

    /// Reports the descriptors held at start, if that is still due.
    ///
    /// It is asked once nothing is being found or painted on a thread, and at
    /// exit.
    fn report_start(&mut self) {
        if self.due_later.at_start {
            self.due_later.at_start = false;
            resources::log_process_usage("at start");
        }
    }

    /// Has libxkbcommon take the keyboard's layout from the environment
    /// (`XKB_DEFAULT_LAYOUT`) and a person's own layouts from `~/.config/xkb`.
    ///
    /// Without it, it ignores both in a program with a right others lack, as
    /// the installed vaht has ([`RealtimeRight`]). It is
    /// `XKB_CONTEXT_NO_SECURE_GETENV`, which the xkbcommon crate does not name.
    const KEYMAPS_FROM_THE_ENVIRONMENT: ContextFlags = 1 << 2;

    /// Creates the seat with its keyboard and pointer.
    fn create_seat(
        state: &mut SeatState<Self>,
        display: &DisplayHandle,
    ) -> Result<Seat<Self>, RunError> {
        let mut seat = state.new_wl_seat(display, "seat0");
        seat.add_keyboard_with_context_flags(
            XkbConfig::default(),
            KeyboardSettings::default().protocol_repeat_delay(),
            KeyboardSettings::default().protocol_repeat_rate(),
            Self::KEYMAPS_FROM_THE_ENVIRONMENT,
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
    /// The outputs to have where vaht makes its own, nested or headless; one
    /// without.
    pub outputs: Option<RequestedOutputs>,
    /// Where the configuration files are (normally `~/.config/vaht`).
    pub config_directory: PathBuf,
    /// vaht's own program; its dialogs and Global settings window are the programs
    /// beside it (`vaht-dialog`, `vaht-settings`).
    pub executable: PathBuf,
    /// Variables vaht was started with that its own environment lacks, for the
    /// programs it starts.
    pub withheld_environment: BTreeMap<OsString, OsString>,
    /// Whether Xwayland may start, if the settings want it.
    ///
    /// It is off for runs that need no X11 programs, such as most tests.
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
    /// Laying text out once in each typeface the style uses.
    ///
    /// It waits for the first frame, so that frame, and the outputs showing it,
    /// do not.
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
