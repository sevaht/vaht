//! Window activation (`xdg_activation_v1`): a program asking for one of its
//! windows to come forward.
//!
//! It comes with a token proving the user asked.
//!
//! vaht honors a token made by the client that had keyboard focus, used within
//! [`ACTIVATION_PATIENCE`]: the window is restored, its workspace shown, and it
//! is raised and focused. So is a token made from a click on a layer surface by
//! the client clicked (a notification, a panel, a launcher). Any other request
//! is refused and logged, so a program in the background cannot take focus by
//! itself, unless the program was started by a key or menu item a moment ago
//! (it has the token vaht gave it in `XDG_ACTIVATION_TOKEN`), or a rule says
//! the window may (`focus_stealing = "allow"`), or the user clicked the
//! program's tray item a moment ago
//! (`[taskbar.tray] activation_grace_milliseconds`) or a notification
//! (`[notifications] activation_grace_milliseconds`, for one request); a rule
//! saying `"deny"` refuses even a good token.

use crate::window_manager::ClientRequest;
use std::time::{Duration, Instant};

use smithay::reexports::wayland_server::Resource as _;
use smithay::reexports::wayland_server::backend::ClientId;
use smithay::reexports::wayland_server::protocol::wl_surface::WlSurface;
use smithay::utils::Serial;
use smithay::wayland::xdg_activation::{
    XdgActivationHandler, XdgActivationState, XdgActivationToken, XdgActivationTokenData,
};

use crate::Compositor;
use crate::config::FocusStealing;
use crate::toplevels::Toplevel;
use crate::window_manager::Window;

/// How long after its making a token still activates a window.
const ACTIVATION_PATIENCE: Duration = Duration::from_secs(10);

/// Marks a token vaht made for a program it started because the user asked.
///
/// The user asked with a key or a menu item, so any window that program asks
/// to bring forward is brought.
#[derive(Debug)]
struct LaunchToken;

/// The layer-shell namespace notification daemons give their surfaces.
pub(crate) const NOTIFICATION_NAMESPACE: &str = "notifications";

/// The user's clicks on layer surfaces, which let a window come forward.
#[derive(Debug, Default)]
pub(crate) struct LayerClicks {
    /// The client clicked last, and the serials of the press and release.
    clicked: Option<(ClientId, Vec<Serial>)>,
    /// Whether a button pressed on a layer surface is still down.
    is_held: bool,
    /// When a notification was clicked, until a window has come forward.
    notification: Option<Instant>,
}

impl LayerClicks {
    /// A button went down, with `serial`, on a surface of `client`, of a
    /// notification daemon if `is_notification`.
    pub(crate) fn press(&mut self, client: ClientId, serial: Serial, is_notification: bool) {
        self.clicked = Some((client, vec![serial]));
        self.is_held = true;
        self.notification = is_notification.then(Instant::now);
    }

    /// The button came up, with `serial`: a program may act on either.
    pub(crate) fn release(&mut self, serial: Serial) {
        if !std::mem::take(&mut self.is_held) {
            return;
        }
        if let Some((_, serials)) = &mut self.clicked {
            serials.push(serial);
        }
        if let Some(clicked_at) = &mut self.notification {
            *clicked_at = Instant::now();
        }
    }

    /// Returns whether `client` made a token with `serial` from the click.
    fn is_from_click(&self, client: Option<&ClientId>, serial: Option<Serial>) -> bool {
        self.clicked.as_ref().is_some_and(|(clicked, serials)| {
            client == Some(clicked) && serial.is_some_and(|serial| serials.contains(&serial))
        })
    }

    /// Returns whether a notification was clicked within `grace`, and uses
    /// that up: it brings one window forward.
    fn take_notification(&mut self, grace: Duration) -> bool {
        self.notification
            .take()
            .is_some_and(|clicked_at| clicked_at.elapsed() < grace)
    }
}

impl Compositor {
    /// Returns a new activation token for a program the user just asked to
    /// start.
    ///
    /// It is in the form the program reads from `XDG_ACTIVATION_TOKEN`.
    pub(crate) fn launch_token(&mut self) -> String {
        // Tokens too old to be honored are forgotten.
        self.protocols
            .activation
            .retain_tokens(|_, data| data.timestamp.elapsed() < ACTIVATION_PATIENCE);
        let (token, data) = self.protocols.activation.create_external_token(None);
        data.user_data.insert_if_missing_threadsafe(|| LaunchToken);
        token.as_str().to_owned()
    }
}

impl XdgActivationHandler for Compositor {
    fn activation_state(&mut self) -> &mut XdgActivationState {
        &mut self.protocols.activation
    }

    fn request_activation(
        &mut self,
        _token: XdgActivationToken,
        token_data: XdgActivationTokenData,
        surface: WlSurface,
    ) {
        let Some(window) = self.toplevels.window_of(&surface) else {
            return;
        };
        let focused_client = self
            .window_manager
            .focused()
            .and_then(|focused| self.toplevels.get(focused))
            .and_then(Toplevel::wl_surface)
            .and_then(|surface| self.display_handle.get_client(surface.id()).ok())
            .map(|client| client.id());
        let is_from_focus = focused_client.is_some() && token_data.client_id == focused_client;
        let is_asked_for = is_from_focus && token_data.timestamp.elapsed() < ACTIVATION_PATIENCE;
        let is_launched = token_data.user_data.get::<LaunchToken>().is_some()
            && token_data.timestamp.elapsed() < ACTIVATION_PATIENCE;
        let is_clicked = self.layer_clicks.is_from_click(
            token_data.client_id.as_ref(),
            token_data.serial.as_ref().map(|(serial, _)| *serial),
        ) && token_data.timestamp.elapsed() < ACTIVATION_PATIENCE;
        let policy = self
            .window_manager
            .window(window)
            .map_or(FocusStealing::Default, Window::focus_stealing);
        let grace = self.config.settings.taskbar.tray.activation_grace();
        let is_granted = self.tray_grant.is_some_and(|(pid, at)| {
            at.elapsed() <= grace
                && self
                    .display_handle
                    .get_client(surface.id())
                    .ok()
                    .and_then(|client| client.get_credentials(&self.display_handle).ok())
                    .is_some_and(|credentials| {
                        u32::try_from(credentials.pid).is_ok_and(|client| client == pid)
                    })
        });
        // The first request after the click uses its allowance up, so a
        // window brought forward by the click's token leaves none for another.
        let notification_grace = self.config.settings.notifications.activation_grace();
        let is_after_notification = self.layer_clicks.take_notification(notification_grace);
        let is_allowed =
            is_asked_for || is_granted || is_launched || is_clicked || is_after_notification;
        if policy.honors(is_allowed) {
            tracing::debug!(window = %window, "activation honored");
            self.window_manager.activate(window);
        } else {
            tracing::debug!(
                window = %window,
                "activation refused: not asked for by the focused program"
            );
            self.window_manager
                .honor(window, ClientRequest::DemandAttention);
        }
    }
}
