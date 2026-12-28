//! Locking the session: `ext_session_lock_manager_v1`.

use smithay::output::Output;
use smithay::reexports::wayland_protocols::ext::session_lock::v1::server::ext_session_lock_v1::ExtSessionLockV1;
use smithay::reexports::wayland_server::protocol::wl_output::WlOutput;
use smithay::wayland::session_lock::{
    LockSurface, SessionLockHandler, SessionLockManagerState, SessionLocker,
};

use crate::Compositor;
use crate::outputs::Outputs;

impl SessionLockHandler for Compositor {
    fn lock_state(&mut self) -> &mut SessionLockManagerState {
        &mut self.protocols.session_lock
    }

    fn lock(&mut self, confirmation: SessionLocker) {
        self.menus.close();
        // Nothing an X program held stays held behind the lock.
        self.release_all_emulated();
        self.release_scripted_buttons();
        self.session_lock.lock(confirmation);
        self.begin_locked_screens();
        self.settle();
        self.schedule_render();
    }

    fn unlock(&mut self) {
        self.session_lock.unlock();
        self.end_locked_screens();
        self.settle();
        self.schedule_render();
    }

    fn lock_destroyed(&mut self, _lock: &ExtSessionLockV1) {
        if self.session_lock.abandon() {
            self.end_locked_screens();
            self.settle();
            self.schedule_render();
        }
    }

    fn new_surface(&mut self, surface: LockSurface, output: WlOutput) {
        let Some(output) = Output::from_resource(&output) else {
            return;
        };
        let area = Outputs::geometry(&output);
        self.session_lock.add_surface(surface, output, area);
        self.settle();
        self.schedule_render();
    }
}
