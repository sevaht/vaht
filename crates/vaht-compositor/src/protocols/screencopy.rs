//! `zwlr_screencopy_manager_v1`: screen capture as older tools ask for it.
//!
//! wf-recorder, OBS's wlrobs and grim before 1.5 use it, beside
//! `ext-image-copy-capture`, which newer ones use.
//!
//! A frame offers a shared-memory format and, for a whole output on the
//! hardware, a GPU buffer format; the client copies into a buffer of its
//! own. Both `copy` and `copy_with_damage` wait until vaht next draws, so a
//! program that asks again as soon as it is answered (a recorder, or a
//! display arranger showing each screen) goes at vaht's pace rather than as
//! fast as it can ask. What is drawn is kept: while nothing that shows has
//! changed, the next copy of the same output is that picture again, not a new
//! drawing and read back of the screen. A region is cut from the whole
//! output's image, so it is offered in shared memory only.

use std::borrow::Cow;
use std::collections::HashMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use smithay::output::{Output, WeakOutput};
use smithay::reexports::wayland_protocols_wlr::screencopy::v1::server::{
    zwlr_screencopy_frame_v1::{self, ZwlrScreencopyFrameV1},
    zwlr_screencopy_manager_v1::{self, ZwlrScreencopyManagerV1},
};
use smithay::reexports::wayland_server::protocol::wl_buffer::WlBuffer;
use smithay::reexports::wayland_server::protocol::wl_output::WlOutput;
use smithay::reexports::wayland_server::protocol::wl_shm;
use smithay::reexports::wayland_server::{
    Client, DataInit, Dispatch, DisplayHandle, GlobalDispatch, New, Resource as _,
};
use smithay::utils::{Physical, Rectangle, Size, Transform};

use crate::Compositor;
use crate::backend::{PendingCapture, Readiness};
use crate::capture::{CaptureError, CaptureView, CapturedImage, CapturedPointer};
use crate::client::ClientState;

/// The bytes of one pixel, `XRGB8888`.
const BYTES_PER_PIXEL: i32 = 4;

/// The frames waiting to be copied the next time vaht draws.
#[derive(Debug, Default)]
pub(crate) struct Screencopies {
    /// Each frame, with the client's buffer to copy into and whether it is
    /// told what changed (`copy_with_damage`).
    waiting: Vec<(ZwlrScreencopyFrameV1, WlBuffer, bool)>,
    /// The last picture taken of each output (by name).
    ///
    /// It also says how many changes had happened to what shows when it was.
    last: HashMap<String, KeptImage>,
}

/// A picture of an output, kept while what shows does not change.
#[derive(Debug)]
struct KeptImage {
    /// The count of [`Compositor::scene_changes`] it was taken at.
    changes: u64,
    /// The picture.
    image: Arc<CapturedImage>,
}

impl Screencopies {
    /// The protocol version vaht speaks.
    const VERSION: u32 = 3;

    /// Offers the manager on `display`, to unsandboxed clients.
    pub(crate) fn new(display: &DisplayHandle) -> Self {
        display.create_global::<Compositor, ZwlrScreencopyManagerV1, _>(Self::VERSION, ());
        Self::default()
    }
}

/// What a frame captures.
#[derive(Debug)]
pub(crate) struct ScreencopyRequest {
    /// The output to copy; weak, so a gone output fails the copy.
    output: WeakOutput,
    /// The part of the output's image, if not all of it.
    region: Option<Rectangle<i32, Physical>>,
    /// How large the image is.
    size: Size<i32, Physical>,
    /// Whether the pointer is drawn in it.
    draws_pointer: bool,
    /// Whether the client copied it already: a frame is copied once.
    is_used: AtomicBool,
}

impl GlobalDispatch<ZwlrScreencopyManagerV1, ()> for Compositor {
    fn bind(
        _state: &mut Self,
        _handle: &DisplayHandle,
        _client: &Client,
        resource: New<ZwlrScreencopyManagerV1>,
        (): &(),
        data_init: &mut DataInit<'_, Self>,
    ) {
        data_init.init(resource, ());
    }

    fn can_view(client: Client, (): &()) -> bool {
        ClientState::is_unrestricted(&client)
    }
}

impl Dispatch<ZwlrScreencopyManagerV1, ()> for Compositor {
    fn request(
        state: &mut Self,
        _client: &Client,
        _resource: &ZwlrScreencopyManagerV1,
        request: zwlr_screencopy_manager_v1::Request,
        (): &(),
        _dhandle: &DisplayHandle,
        data_init: &mut DataInit<'_, Self>,
    ) {
        let (frame, overlay_cursor, output, region) = match request {
            zwlr_screencopy_manager_v1::Request::CaptureOutput {
                frame,
                overlay_cursor,
                output,
            } => (frame, overlay_cursor, output, None),
            zwlr_screencopy_manager_v1::Request::CaptureOutputRegion {
                frame,
                overlay_cursor,
                output,
                x,
                y,
                width,
                height,
            } => (
                frame,
                overlay_cursor,
                output,
                Some(Rectangle::new((x, y).into(), (width, height).into())),
            ),
            zwlr_screencopy_manager_v1::Request::Destroy | _ => return,
        };
        let Some((output_object, region, size)) = frame_extent(&output, region) else {
            let frame = data_init.init(
                frame,
                ScreencopyRequest {
                    output: WeakOutput::default(),
                    region: None,
                    size: Size::default(),
                    draws_pointer: false,
                    is_used: AtomicBool::new(true),
                },
            );
            frame.failed();
            return;
        };
        let frame = data_init.init(
            frame,
            ScreencopyRequest {
                output: output_object.downgrade(),
                region,
                size,
                draws_pointer: overlay_cursor != 0,
                is_used: AtomicBool::new(false),
            },
        );
        frame.buffer(
            wl_shm::Format::Xrgb8888,
            unsigned(size.w),
            unsigned(size.h),
            unsigned(size.w * BYTES_PER_PIXEL),
        );
        if frame.version() >= 3 {
            // A GPU buffer for a whole output, which the hardware draws
            // into straight.
            if region.is_none()
                && let Some(constraints) = state.backend.capture_dmabuf_constraints()
                && let Some((format, _)) = constraints.formats.first()
            {
                frame.linux_dmabuf(*format as u32, unsigned(size.w), unsigned(size.h));
            }
            frame.buffer_done();
        }
    }
}

impl Dispatch<ZwlrScreencopyFrameV1, ScreencopyRequest> for Compositor {
    fn request(
        state: &mut Self,
        _client: &Client,
        resource: &ZwlrScreencopyFrameV1,
        request: zwlr_screencopy_frame_v1::Request,
        data: &ScreencopyRequest,
        _dhandle: &DisplayHandle,
        _data_init: &mut DataInit<'_, Self>,
    ) {
        let (buffer, reports_damage) = match request {
            zwlr_screencopy_frame_v1::Request::Copy { buffer } => (buffer, false),
            zwlr_screencopy_frame_v1::Request::CopyWithDamage { buffer } => (buffer, true),
            zwlr_screencopy_frame_v1::Request::Destroy | _ => return,
        };
        if data.is_used.swap(true, Ordering::Relaxed) {
            resource.post_error(
                zwlr_screencopy_frame_v1::Error::AlreadyUsed,
                "the frame was copied already",
            );
            return;
        }
        state
            .protocols
            .screencopies
            .waiting
            .push((resource.clone(), buffer, reports_damage));
        state.schedule_capture_render();
    }
}

impl Compositor {
    /// Copies the frames waiting for vaht to draw: it just drew.
    pub(crate) fn copy_waiting_screens(&mut self) {
        let waiting = std::mem::take(&mut self.protocols.screencopies.waiting);
        for (frame, buffer, reports_damage) in waiting {
            if frame.is_alive() {
                self.copy_screen(&frame, &buffer, reports_damage);
            }
        }
    }

    /// Returns the picture of `view`, reusing the last one if nothing that
    /// shows changed.
    ///
    /// Otherwise it is a new drawing, whose pixels the GPU is still delivering.
    fn shared_memory_picture(
        &mut self,
        view: &CaptureView,
        draws_pointer: bool,
    ) -> Result<Picture, CaptureError> {
        let changes = self.scene_changes.count();
        // The pointer moves without the scene changing: its pictures are
        // not kept.
        let name = match view {
            CaptureView::Output(output) if !draws_pointer => Some(output.name()),
            CaptureView::Output(_) | CaptureView::Window { .. } => None,
        };
        if let Some(name) = &name
            && let Some(kept) = self.protocols.screencopies.last.get(name)
            && kept.changes == changes
        {
            tracing::debug!(output = name, "a screen copy is the last one again");
            return Ok(Picture::Kept(Arc::clone(&kept.image)));
        }
        let pending = self.with_capture_scene(
            CapturedPointer::from_drawn(draws_pointer),
            |backend, scene| backend.begin_capture(scene, view),
        )?;
        Ok(Picture::Coming {
            pending,
            keep_as: name.map(|name| (name, changes)),
        })
    }

    /// Draws `frame`'s output into the client's `buffer`, and tells it the
    /// image is ready or failed.
    ///
    /// The damage is reported if `reports_damage`. The image is ready once the
    /// GPU is done with it, not before, and without the compositor waiting for
    /// that.
    fn copy_screen(
        &mut self,
        frame: &ZwlrScreencopyFrameV1,
        buffer: &WlBuffer,
        reports_damage: bool,
    ) {
        let Some(data) = frame.data::<ScreencopyRequest>() else {
            return;
        };
        let Some(output) = data.output.upgrade() else {
            frame.failed();
            return;
        };
        let view = CaptureView::Output(output);
        let (region, size) = (data.region, data.size);
        let report = {
            let frame = frame.clone();
            move |drawn: Result<(), CaptureError>| {
                Self::report_copy(&frame, size, reports_damage, drawn);
            }
        };
        if let Ok(dmabuf) = smithay::wayland::dmabuf::get_dmabuf(buffer) {
            if region.is_some() {
                report(Err(CaptureError::RegionNeedsSharedMemory));
                return;
            }
            let dmabuf = dmabuf.clone();
            let drawn = self.with_capture_scene(
                CapturedPointer::from_drawn(data.draws_pointer),
                |backend, scene| backend.capture_into(scene, &view, &dmabuf),
            );
            match drawn {
                Ok(ticket) => {
                    self.when_capture_done(
                        "a screen copy (GPU buffer)",
                        Readiness::Remote(ticket),
                        move |state| report(state.backend.take_capture_into(ticket)),
                    );
                }
                Err(error) => report(Err(error)),
            }
            return;
        }
        let buffer = buffer.clone();
        let write = move |image: &CapturedImage| {
            let (pixels, width, height) = cut(image, region)?;
            crate::shared_memory::write_frame(&buffer, &pixels, width, height)
                .map_err(CaptureError::Write)
        };
        match self.shared_memory_picture(&view, data.draws_pointer) {
            Ok(Picture::Kept(image)) => report(write(&image)),
            Ok(Picture::Coming { pending, keep_as }) => {
                let readiness = pending.readiness();
                self.when_capture_done("a screen copy (shared memory)", readiness, move |state| {
                    match state.backend.finish_capture(pending) {
                        Ok(image) => {
                            let image = Arc::new(image);
                            if let Some((name, changes)) = keep_as {
                                state.protocols.screencopies.last.insert(
                                    name,
                                    KeptImage {
                                        changes,
                                        image: Arc::clone(&image),
                                    },
                                );
                            }
                            report(write(&image));
                        }
                        Err(error) => report(Err(error)),
                    }
                });
            }
            Err(error) => report(Err(error)),
        }
    }

    /// Tells `frame`'s client its image, of `size`, is ready, or that it
    /// failed, as `drawn` says.
    ///
    /// The damage is included if `reports_damage`.
    fn report_copy(
        frame: &ZwlrScreencopyFrameV1,
        size: Size<i32, Physical>,
        reports_damage: bool,
        drawn: Result<(), CaptureError>,
    ) {
        match drawn {
            Ok(()) => {
                frame.flags(zwlr_screencopy_frame_v1::Flags::empty());
                if reports_damage && frame.version() >= 2 {
                    frame.damage(0, 0, unsigned(size.w), unsigned(size.h));
                }
                let time = crate::presentation::now();
                let seconds = time.as_secs();
                frame.ready(
                    u32::try_from(seconds >> 32).unwrap_or(u32::MAX),
                    u32::try_from(seconds & u64::from(u32::MAX)).unwrap_or(u32::MAX),
                    time.subsec_nanos(),
                );
            }
            Err(error) => {
                tracing::debug!(
                    error = &error as &dyn std::error::Error,
                    "a screen copy failed"
                );
                frame.failed();
            }
        }
    }
}

/// A picture of an output for a shared-memory copy.
enum Picture {
    /// The one taken before, which nothing since has changed.
    Kept(Arc<CapturedImage>),
    /// A new drawing, whose pixels are on their way.
    Coming {
        /// Its pixels.
        pending: PendingCapture,
        /// The output's name and the changes the scene had had, to keep the
        /// picture by.
        ///
        /// It is none if the pointer is in the picture.
        keep_as: Option<(String, u64)>,
    },
}

/// An output, the part of its image a frame covers (all of it when none),
/// and the image's size.
type FrameExtent = (
    Output,
    Option<Rectangle<i32, Physical>>,
    Size<i32, Physical>,
);

/// Returns the output `output` names, the part of its image `region` covers in
/// pixels, and the image's size.
///
/// The region is output-local and logical. None if the output is gone or has
/// no mode, or the region is empty or turned (a rotated output's region is not
/// cut).
fn frame_extent(
    output: &WlOutput,
    region: Option<Rectangle<i32, smithay::utils::Logical>>,
) -> Option<FrameExtent> {
    let output = Output::from_resource(output)?;
    let whole = output.current_mode()?.size;
    let Some(region) = region else {
        return Some((output, None, whole));
    };
    if output.current_transform() != Transform::Normal {
        return None;
    }
    let scale = output.current_scale().fractional_scale();
    let pixels = region
        .to_f64()
        .to_physical(scale)
        .to_i32_round()
        .intersection(Rectangle::from_size(whole))?;
    (pixels.size.w > 0 && pixels.size.h > 0).then_some((output, Some(pixels), pixels.size))
}

/// Returns the pixels, width and height of the part `region` of `image`, or
/// all of it without one.
fn cut(
    image: &CapturedImage,
    region: Option<Rectangle<i32, Physical>>,
) -> Result<(Cow<'_, [u8]>, usize, usize), CaptureError> {
    let Some(region) = region else {
        return Ok((Cow::Borrowed(&image.pixels), image.width, image.height));
    };
    let index = |value: i32| usize::try_from(value).unwrap_or(0);
    let (left, top) = (index(region.loc.x), index(region.loc.y));
    let (width, height) = (index(region.size.w), index(region.size.h));
    if left + width > image.width || top + height > image.height {
        return Err(CaptureError::RegionOutsideImage);
    }
    let bytes = usize::try_from(BYTES_PER_PIXEL).unwrap_or(4);
    let row_length = image.width * bytes;
    let mut pixels = Vec::with_capacity(width * height * bytes);
    for row in top..top + height {
        let start = row * row_length + left * bytes;
        pixels.extend_from_slice(&image.pixels[start..start + width * bytes]);
    }
    Ok((Cow::Owned(pixels), width, height))
}

/// Returns `value`, a size, as the protocol's unsigned number.
fn unsigned(value: i32) -> u32 {
    u32::try_from(value).unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_region_is_cut_from_the_image_row_by_row() {
        // A 3 × 2 image whose pixels are numbered 0 to 5.
        let pixels: Vec<u8> = (0..6_u8).flat_map(|pixel| [pixel; 4]).collect();
        let image = CapturedImage {
            pixels,
            width: 3,
            height: 2,
        };
        let (pixels, width, height) =
            cut(&image, Some(Rectangle::new((1, 0).into(), (2, 2).into())))
                .expect("the area is within the image");
        let numbers: Vec<u8> = pixels.chunks(4).map(|pixel| pixel[0]).collect();
        assert_eq!((width, height), (2, 2));
        assert_eq!(numbers, [1, 2, 4, 5]);
        // All of it, without a region, is not copied.
        let (all, ..) = cut(&image, None).expect("the whole image can be cut");
        assert!(matches!(all, Cow::Borrowed(_)));
    }

    #[test]
    fn a_region_outside_the_image_is_refused() {
        let image = CapturedImage {
            pixels: vec![0; 4],
            width: 1,
            height: 1,
        };
        assert!(cut(&image, Some(Rectangle::new((0, 0).into(), (2, 1).into()))).is_err());
    }
}
