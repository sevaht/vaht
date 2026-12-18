//! Pictures of the screen, and waiting for what they need first.

use std::time::Duration;

use smithay_client_toolkit::reexports::client::protocol::{wl_output, wl_shm};
use smithay_client_toolkit::reexports::protocols::ext::image_capture_source::v1::client::{
    ext_image_capture_source_v1::ExtImageCaptureSourceV1,
};
use smithay_client_toolkit::reexports::protocols::ext::image_copy_capture::v1::client::{
    ext_image_copy_capture_manager_v1::Options,
};

use super::state::{CaptureFrameEvents, CaptureSessionEvents, NoEvents};
use super::{BYTES_PER_PIXEL, TestClient, state};
use crate::screenshot::Screenshot;

impl TestClient {
    /// Waits until vaht has found the icons it was asked for and painted the wallpaper it was set.
    ///
    /// It does both on threads of its own; this returns at once where vaht has
    /// no IPC socket to ask.
    ///
    /// # Panics
    ///
    /// Panics if that does not happen in time.
    pub fn wait_for_background_work(&mut self) {
        let Some(socket) = &self.ipc_socket else {
            return;
        };
        let Ok(mut ipc) = vaht_ipc::Client::connect(socket) else {
            return;
        };
        if ipc
            .subscribe(vec![vaht_ipc::EventKind::BackgroundWork])
            .is_err()
        {
            return;
        }
        ipc.set_read_timeout(Some(Duration::from_secs(20)))
            .expect("a socket takes a read timeout");
        // The count comes at once, then each time it changes.
        loop {
            let event = ipc
                .next_event()
                .expect("vaht says how busy it is in the background in time");
            let vaht_ipc::Event::BackgroundWork { pending } = event else {
                panic!("only background work was subscribed to, not {event:?}");
            };
            if pending == 0 {
                return;
            }
        }
    }

    /// Captures the (first) output as vaht shows it now.
    ///
    /// # Panics
    ///
    /// Panics if the capture fails or the connection to vaht does.
    pub fn screenshot(&mut self) -> Screenshot {
        let output = self.output();
        self.capture(&output, Options::empty())
    }

    /// Captures the (first) output, or the part `region` of it, as older tools
    /// do (`zwlr_screencopy_v1`).
    ///
    /// The region is output-local `x`, `y`, width and height. It waits for
    /// vaht to draw if `waits_for_damage`; none if vaht failed the copy.
    ///
    /// # Panics
    ///
    /// Panics if the connection to vaht fails.
    pub fn wlr_screenshot(
        &mut self,
        region: Option<(i32, i32, i32, i32)>,
        waits_for_damage: bool,
    ) -> Option<Screenshot> {
        let handle = self.queue.handle();
        let output = self.output();
        self.wait_for_background_work();
        self.state.screencopy_buffer = None;
        self.state.screencopy_described = false;
        self.state.screencopy_result = None;
        let frame = match region {
            Some((x, y, width, height)) => self.screencopy.capture_output_region(
                0,
                &output,
                x,
                y,
                width,
                height,
                &handle,
                state::ScreencopyEvents,
            ),
            None => self
                .screencopy
                .capture_output(0, &output, &handle, state::ScreencopyEvents),
        };
        self.dispatch_until(|state| {
            state.screencopy_described || state.screencopy_result.is_some()
        });
        let Some((width, height, stride)) = self.state.screencopy_buffer else {
            frame.destroy();
            return None;
        };
        let signed = |value: u32| i32::try_from(value).expect("output sizes fit in i32");
        let (buffer, _) = self
            .state
            .pool
            .create_buffer(
                signed(width),
                signed(height),
                signed(stride),
                wl_shm::Format::Xrgb8888,
            )
            .expect("the pool grows to fit a screenshot");
        if waits_for_damage {
            frame.copy_with_damage(buffer.wl_buffer());
        } else {
            frame.copy(buffer.wl_buffer());
        }
        self.dispatch_until(|state| state.screencopy_result.is_some());
        frame.destroy();
        if self.state.screencopy_result != Some(Ok(())) {
            return None;
        }
        let pixels = buffer
            .canvas(&mut self.state.pool)
            .expect("the buffer is still the pool's")
            .to_vec();
        Some(Screenshot::new(width, height, pixels))
    }

    /// Captures the (first) output as vaht shows it now, with the pointer
    /// drawn, as a screen recorder asks.
    ///
    /// # Panics
    ///
    /// Panics if the capture fails or the connection to vaht does.
    pub fn screenshot_with_pointer(&mut self) -> Screenshot {
        let output = self.output();
        self.capture(&output, Options::PaintCursors)
    }

    /// Captures the output named `name` (such as `HEADLESS-2`) as vaht
    /// shows it now.
    ///
    /// # Panics
    ///
    /// Panics if vaht has no such output, or the capture fails or the
    /// connection to vaht does.
    pub fn screenshot_of(&mut self, name: &str) -> Screenshot {
        // An output just plugged in is announced, then described.
        self.roundtrip();
        self.roundtrip();
        let output = self
            .state
            .outputs
            .outputs()
            .find(|output| {
                self.state
                    .outputs
                    .info(output)
                    .is_some_and(|info| info.name.as_deref() == Some(name))
            })
            .unwrap_or_else(|| panic!("vaht has an output named {name}"));
        self.capture(&output, Options::empty())
    }

    /// Captures `output` as vaht shows it now, as `options` ask.
    pub(super) fn capture(&mut self, output: &wl_output::WlOutput, options: Options) -> Screenshot {
        self.settle(output);
        self.capture_now(output, options)
    }

    /// Captures `output` now, as `options` ask, whether or not vaht has
    /// found everything it is looking for.
    pub(super) fn capture_now(
        &mut self,
        output: &wl_output::WlOutput,
        options: Options,
    ) -> Screenshot {
        let handle = self.queue.handle();
        let source: ExtImageCaptureSourceV1 = self
            .state
            .capture_sources
            .create_source(output, &handle, NoEvents);
        let session =
            self.state
                .capture
                .create_session(&source, options, &handle, CaptureSessionEvents);
        source.destroy();
        self.state.capture_size = None;
        self.dispatch_until(|state| state.capture_size.is_some());
        let (width, height) = self
            .state
            .capture_size
            .expect("the session announced a size");
        let signed = |value: u32| i32::try_from(value).expect("output sizes fit in i32");
        let (buffer, _) = self
            .state
            .pool
            .create_buffer(
                signed(width),
                signed(height),
                signed(width * BYTES_PER_PIXEL),
                wl_shm::Format::Xrgb8888,
            )
            .expect("the pool grows to fit a screenshot");
        let frame = session.create_frame(&handle, CaptureFrameEvents);
        frame.attach_buffer(buffer.wl_buffer());
        frame.damage_buffer(0, 0, signed(width), signed(height));
        frame.capture();
        self.state.capture_result = None;
        self.state.capture_transform = wl_output::Transform::Normal;
        self.dispatch_until(|state| state.capture_result.is_some());
        let result = self
            .state
            .capture_result
            .take()
            .expect("the frame finished");
        assert!(result.is_ok(), "vaht failed the capture: {result:?}");
        let pixels = buffer
            .canvas(&mut self.state.pool)
            .expect("the buffer is still the pool's")
            .to_vec();
        frame.destroy();
        session.destroy();
        // As grim does: the image as the output's own orientation shows it.
        Screenshot::new(width, height, pixels).with_transform_undone(self.state.capture_transform)
    }
}
