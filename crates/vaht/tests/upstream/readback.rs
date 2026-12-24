//! Issue 2: reading a frame back from the GPU. Smithay's `copy_framebuffer`
//! asks for a buffer the CPU is not meant to read, and on NVIDIA mapping it
//! waits for the copy even after a fence made after the copy was reached.
//!
//! Three readings of the same frame are timed, each after a fence made after
//! the copy:
//! - Smithay's `copy_framebuffer` then `map_texture`;
//! - the same copy made by hand into a `STREAM_DRAW` buffer, as Smithay does
//!   (a control: if Smithay changed, this still shows what the driver does);
//! - the same copy made by hand into a `STREAM_READ` buffer (a control: it
//!   shows the probe can see a map that waits for nothing).

#![allow(
    unsafe_code,
    reason = "the probe makes the OpenGL ES calls Smithay makes, to compare them"
)]

use std::fs::File;
use std::time::{Duration, Instant};

use smithay::backend::allocator::Fourcc;
use smithay::backend::allocator::gbm::GbmDevice;
use smithay::backend::egl::{EGLContext, EGLDisplay};
use smithay::backend::renderer::gles::{GlesRenderer, GlesTexture, ffi};
use smithay::backend::renderer::{Bind, Color32F, ExportMem, Frame as _, Offscreen, Renderer as _};
use smithay::utils::{Buffer, Physical, Rectangle, Size, Transform};

use super::{Verdict, report};

/// The frame's size.
const SIZE: (i32, i32) = (1920, 1080);

/// How many times each reading is timed.
const ROUNDS: usize = 25;

/// A map that waits for the copy takes more than this.
const WAITS: Duration = Duration::from_micros(400);

/// A map that waits for nothing takes less than this.
const FREE: Duration = Duration::from_micros(150);

/// Returns the middle of `times`.
fn median(mut times: Vec<Duration>) -> Duration {
    times.sort();
    times[times.len() / 2]
}

/// Makes the renderer on the machine's first render node, if it has one.
fn renderer() -> Result<GlesRenderer, String> {
    let file = File::options()
        .read(true)
        .write(true)
        .open("/dev/dri/renderD128")
        .map_err(|error| format!("no render node: {error}"))?;
    let gbm = GbmDevice::new(file).map_err(|error| format!("no GBM device: {error}"))?;
    // SAFETY: the display is made once, from a device this probe owns.
    let display =
        unsafe { EGLDisplay::new(gbm) }.map_err(|error| format!("no EGL display: {error}"))?;
    let context = EGLContext::new(&display).map_err(|error| format!("no EGL context: {error}"))?;
    // SAFETY: the context is this probe's alone.
    unsafe { GlesRenderer::new(context) }.map_err(|error| format!("no renderer: {error}"))
}

/// Draws something into `target`.
fn draw(renderer: &mut GlesRenderer, target: &mut GlesTexture, shade: f32) {
    let physical: Size<i32, Physical> = SIZE.into();
    let mut framebuffer = renderer.bind(target).expect("a framebuffer");
    let mut frame = renderer
        .render(&mut framebuffer, physical, Transform::Normal)
        .expect("a frame");
    frame
        .clear(
            Color32F::new(shade, 0.3, 0.6, 1.0),
            &[Rectangle::from_size(physical)],
        )
        .expect("the test's renderer can clear a frame");
    // The frame's fence is not needed: the readback waits on its own.
    let _ = frame
        .finish()
        .expect("the test's renderer can finish a frame");
}

/// Returns a fence made after everything issued so far.
fn fence_after(renderer: &mut GlesRenderer, target: &mut GlesTexture) {
    let physical: Size<i32, Physical> = SIZE.into();
    let mut framebuffer = renderer.bind(target).expect("a framebuffer");
    renderer
        .render(&mut framebuffer, physical, Transform::Normal)
        .expect("a frame")
        .finish()
        .expect("the test's renderer can finish a frame")
        .wait()
        .expect("a finished frame's fence signals");
}

/// Times mapping the pixels after Smithay's copy and a fence.
fn smithay_map(renderer: &mut GlesRenderer, target: &mut GlesTexture) -> Duration {
    let size: Size<i32, Buffer> = SIZE.into();
    let mapping = {
        let framebuffer = renderer.bind(target).expect("a framebuffer");
        renderer
            .copy_framebuffer(&framebuffer, Rectangle::from_size(size), Fourcc::Argb8888)
            .expect("a mapping")
    };
    fence_after(renderer, target);
    let started = Instant::now();
    // Only the time the mapping takes is measured, not what it holds.
    let _ = renderer
        .map_texture(&mapping)
        .expect("the test's renderer maps what it copied")
        .len();
    started.elapsed()
}

/// Times mapping the pixels after a copy by hand into a buffer made with
/// `usage` and a fence.
fn by_hand_map(renderer: &mut GlesRenderer, target: &mut GlesTexture, usage: u32) -> Duration {
    let texture = target.tex_id();
    let bytes = isize::try_from(SIZE.0 * SIZE.1 * 4).expect("the test's size fits the type");
    let buffer = renderer
        .with_context(|gl| {
            // SAFETY: the context is current; every pointer is to a local that
            // outlives its call, or null (a read into the bound buffer).
            unsafe {
                let (mut framebuffer, mut buffer) = (0, 0);
                gl.GenFramebuffers(1, &raw mut framebuffer);
                gl.BindFramebuffer(ffi::READ_FRAMEBUFFER, framebuffer);
                gl.FramebufferTexture2D(
                    ffi::READ_FRAMEBUFFER,
                    ffi::COLOR_ATTACHMENT0,
                    ffi::TEXTURE_2D,
                    texture,
                    0,
                );
                gl.GenBuffers(1, &raw mut buffer);
                gl.BindBuffer(ffi::PIXEL_PACK_BUFFER, buffer);
                gl.BufferData(ffi::PIXEL_PACK_BUFFER, bytes, std::ptr::null(), usage);
                gl.ReadPixels(
                    0,
                    0,
                    SIZE.0,
                    SIZE.1,
                    ffi::BGRA_EXT,
                    ffi::UNSIGNED_BYTE,
                    std::ptr::null_mut(),
                );
                gl.BindBuffer(ffi::PIXEL_PACK_BUFFER, 0);
                gl.BindFramebuffer(ffi::READ_FRAMEBUFFER, 0);
                gl.DeleteFramebuffers(1, &raw const framebuffer);
                buffer
            }
        })
        .expect("a context");
    fence_after(renderer, target);
    let started = Instant::now();
    renderer
        .with_context(|gl| {
            // SAFETY: as above; the mapping is read for no bytes and unmapped.
            unsafe {
                gl.BindBuffer(ffi::PIXEL_PACK_BUFFER, buffer);
                let mapped = gl.MapBufferRange(ffi::PIXEL_PACK_BUFFER, 0, bytes, ffi::MAP_READ_BIT);
                assert!(!mapped.is_null(), "the buffer maps");
                gl.UnmapBuffer(ffi::PIXEL_PACK_BUFFER);
                gl.BindBuffer(ffi::PIXEL_PACK_BUFFER, 0);
                gl.DeleteBuffers(1, &raw const buffer);
            }
        })
        .expect("a context");
    started.elapsed()
}

#[test]
#[ignore = "upstream probe: run tools/upstream-watch --probe"]
fn mapping_a_frame_after_a_fence_that_follows_the_copy() {
    let mut renderer = match renderer() {
        Ok(renderer) => renderer,
        Err(why) => {
            report(2, Verdict::Inconclusive, &why);
            return;
        }
    };
    let size: Size<i32, Buffer> = SIZE.into();
    let mut target: GlesTexture = renderer
        .create_buffer(Fourcc::Argb8888, size)
        .expect("a texture");
    let (mut smithay, mut draw_hint, mut read_hint) = (Vec::new(), Vec::new(), Vec::new());
    for round in 0..ROUNDS {
        let shade = f32::from(u8::try_from(round).expect("the test's numbers fit the type")) / 25.0;
        draw(&mut renderer, &mut target, shade);
        smithay.push(smithay_map(&mut renderer, &mut target));
        draw_hint.push(by_hand_map(&mut renderer, &mut target, ffi::STREAM_DRAW));
        read_hint.push(by_hand_map(&mut renderer, &mut target, ffi::STREAM_READ));
    }
    let (smithay, draw_hint, read_hint) = (median(smithay), median(draw_hint), median(read_hint));
    let numbers = format!(
        "after a fence, mapping takes (median of {ROUNDS}): Smithay's copy {smithay:?}, \
         STREAM_DRAW by hand {draw_hint:?}, STREAM_READ by hand {read_hint:?}"
    );
    if read_hint >= WAITS {
        // Even a buffer made for reading waits: the probe cannot tell.
        report(
            2,
            Verdict::Inconclusive,
            &format!("the control that should wait for nothing waits; {numbers}"),
        );
    } else if smithay >= WAITS {
        report(2, Verdict::Reproduced, &numbers);
    } else if smithay < FREE && draw_hint >= WAITS {
        report(
            2,
            Verdict::Gone,
            &format!(
                "Smithay's copy no longer waits in the map, though the driver still does for \
                 STREAM_DRAW; {numbers}"
            ),
        );
    } else if smithay < FREE && draw_hint < FREE {
        report(
            2,
            Verdict::Gone,
            &format!("the driver no longer waits in the map for STREAM_DRAW either; {numbers}"),
        );
    } else {
        report(
            2,
            Verdict::Inconclusive,
            &format!("between the two thresholds; {numbers}"),
        );
    }
}
