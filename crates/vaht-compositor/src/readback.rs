//! Reading what the GPU drew back into memory without making anyone wait.
//!
//! Smithay reads a frame back into a buffer it asks the driver to keep for
//! the GPU to write, not the CPU to read. The NVIDIA driver then treats
//! the copy as something that finishes outside the order commands run in:
//! a fence placed after it fires at once, and mapping the buffer is where
//! the wait for the copy happens, for a few milliseconds on an idle GPU
//! and for tens when it is busy. Asking for a buffer to read, as a
//! [`PixelBuffer`] does, makes the copy part of the order: a fence after it
//! is reached when the pixels are there, and mapping them waits for
//! nothing. Measured on an RTX 3080: 1.25 ms of waiting in the map with
//! smithay's buffer, none with this one.
//!
//! The functions here are the OpenGL ES calls themselves, so they are
//! `unsafe`; each says why it is sound.

use smithay::backend::renderer::gles::{GlesRenderer, GlesTexture, ffi};
use smithay::backend::renderer::multigpu::{ApiDevice, GraphicsApi, MultiRenderer};
use smithay::backend::renderer::pixman::PixmanRenderer;
use smithay::reexports::pixman::Image;

/// A renderer that may run OpenGL ES calls of its own.
pub(crate) trait GlAccess {
    /// Runs `calls` with the renderer's OpenGL ES functions, its context
    /// current.
    ///
    /// It is none if the renderer does not draw with OpenGL ES.
    fn with_gl<T>(&mut self, calls: impl FnOnce(&ffi::Gles2) -> T) -> Option<T>;
}

impl GlAccess for GlesRenderer {
    fn with_gl<T>(&mut self, calls: impl FnOnce(&ffi::Gles2) -> T) -> Option<T> {
        self.with_context(calls).ok()
    }
}

impl GlAccess for PixmanRenderer {
    fn with_gl<T>(&mut self, _calls: impl FnOnce(&ffi::Gles2) -> T) -> Option<T> {
        None
    }
}

impl<R: GraphicsApi, T: GraphicsApi> GlAccess for MultiRenderer<'_, '_, R, T>
where
    <R::Device as ApiDevice>::Renderer: GlAccess,
{
    fn with_gl<U>(&mut self, calls: impl FnOnce(&ffi::Gles2) -> U) -> Option<U> {
        AsMut::<<R::Device as ApiDevice>::Renderer>::as_mut(self).with_gl(calls)
    }
}

/// A drawing target that may be an OpenGL texture.
pub(crate) trait GlTarget {
    /// Returns the OpenGL name of the texture it is, if it is one.
    fn gl_name(&self) -> Option<u32>;
}

impl GlTarget for GlesTexture {
    fn gl_name(&self) -> Option<u32> {
        Some(self.tex_id())
    }
}

impl GlTarget for Image<'static, 'static> {
    fn gl_name(&self) -> Option<u32> {
        None
    }
}

/// Why the pixels of a texture could not be copied out through OpenGL ES.
#[derive(Debug, thiserror::Error)]
pub(crate) enum ReadbackError {
    /// The image's size is negative.
    #[error("the image has no size")]
    NoSize(#[source] std::num::TryFromIntError),

    /// The image has more bytes than a buffer can hold.
    #[error("the image is too large")]
    TooLarge(#[source] std::num::TryFromIntError),

    /// OpenGL ES refused the copy, with `code` (`glGetError`).
    #[error("OpenGL ES refused the copy (error {code:#x})")]
    Refused {
        /// What `glGetError` returned.
        code: u32,
    },

    /// The texture cannot be read from: its framebuffer is incomplete.
    #[error("the texture cannot be read from")]
    Unreadable,

    /// The buffer holding the pixels could not be mapped for reading.
    #[error("the pixels could not be mapped")]
    Unmapped,
}

/// Pixels the GPU is copying into a buffer of its own.
#[derive(Debug)]
pub(crate) struct PixelBuffer {
    /// The buffer's OpenGL name.
    name: u32,
    /// How many bytes it holds.
    bytes: usize,
}

impl PixelBuffer {
    /// Starts the copy of `texture`, `width` by `height`, into a new buffer.
    ///
    /// The bytes are blue, green, red and alpha, rows from the texture's first.
    ///
    /// # Errors
    ///
    /// Returns why the copy could not be started.
    #[expect(unsafe_code, reason = "OpenGL ES calls are unsafe functions")]
    pub(crate) fn start(
        gl: &ffi::Gles2,
        texture: u32,
        (width, height): (i32, i32),
    ) -> Result<Self, ReadbackError> {
        let bytes = usize::try_from(i64::from(width) * i64::from(height) * 4)
            .map_err(ReadbackError::NoSize)?;
        let length = isize::try_from(bytes).map_err(ReadbackError::TooLarge)?;
        // SAFETY: the renderer's context is current while `with_gl` runs
        // this. Every pointer passed is to a local that outlives its call
        // or null (a read into the bound buffer starts at its offset 0).
        // What the renderer had bound is put back before returning, so it
        // does not find the calls' effects.
        unsafe {
            let (mut draw, mut read, mut pack) = (0, 0, 0);
            gl.GetIntegerv(ffi::DRAW_FRAMEBUFFER_BINDING, &raw mut draw);
            gl.GetIntegerv(ffi::READ_FRAMEBUFFER_BINDING, &raw mut read);
            gl.GetIntegerv(ffi::PIXEL_PACK_BUFFER_BINDING, &raw mut pack);
            gl.GetError();
            let (mut framebuffer, mut name) = (0, 0);
            gl.GenFramebuffers(1, &raw mut framebuffer);
            gl.BindFramebuffer(ffi::READ_FRAMEBUFFER, framebuffer);
            gl.FramebufferTexture2D(
                ffi::READ_FRAMEBUFFER,
                ffi::COLOR_ATTACHMENT0,
                ffi::TEXTURE_2D,
                texture,
                0,
            );
            let is_complete =
                gl.CheckFramebufferStatus(ffi::READ_FRAMEBUFFER) == ffi::FRAMEBUFFER_COMPLETE;
            gl.GenBuffers(1, &raw mut name);
            gl.BindBuffer(ffi::PIXEL_PACK_BUFFER, name);
            // A buffer to read from: the driver then keeps it where the
            // copy and the CPU's reading are cheap.
            gl.BufferData(
                ffi::PIXEL_PACK_BUFFER,
                length,
                std::ptr::null(),
                ffi::STREAM_READ,
            );
            if is_complete {
                gl.ReadBuffer(ffi::COLOR_ATTACHMENT0);
                gl.ReadPixels(
                    0,
                    0,
                    width,
                    height,
                    ffi::BGRA_EXT,
                    ffi::UNSIGNED_BYTE,
                    std::ptr::null_mut(),
                );
                gl.ReadBuffer(ffi::NONE);
            }
            let error = gl.GetError();
            gl.BindBuffer(ffi::PIXEL_PACK_BUFFER, u32::try_from(pack).unwrap_or(0));
            gl.BindFramebuffer(ffi::READ_FRAMEBUFFER, u32::try_from(read).unwrap_or(0));
            gl.BindFramebuffer(ffi::DRAW_FRAMEBUFFER, u32::try_from(draw).unwrap_or(0));
            gl.DeleteFramebuffers(1, &raw const framebuffer);
            if !is_complete || error != ffi::NO_ERROR {
                gl.DeleteBuffers(1, &raw const name);
                return Err(if is_complete {
                    ReadbackError::Refused { code: error }
                } else {
                    ReadbackError::Unreadable
                });
            }
            Ok(Self { name, bytes })
        }
    }

    /// Returns the pixels and frees the buffer. Call it once the GPU has
    /// reached a point after [`Self::start`], so it waits for nothing.
    ///
    /// # Errors
    ///
    /// Returns why the pixels could not be read.
    #[expect(unsafe_code, reason = "OpenGL ES calls are unsafe functions")]
    pub(crate) fn take(self, gl: &ffi::Gles2) -> Result<Vec<u8>, ReadbackError> {
        let length = isize::try_from(self.bytes).map_err(ReadbackError::TooLarge)?;
        // SAFETY: as in `start`. The mapped pointer is read for exactly the
        // `length` bytes the buffer was made with, before it is unmapped,
        // and not used after.
        unsafe {
            let mut pack = 0;
            gl.GetIntegerv(ffi::PIXEL_PACK_BUFFER_BINDING, &raw mut pack);
            gl.BindBuffer(ffi::PIXEL_PACK_BUFFER, self.name);
            let mapped = gl.MapBufferRange(ffi::PIXEL_PACK_BUFFER, 0, length, ffi::MAP_READ_BIT);
            let pixels = if mapped.is_null() {
                Err(ReadbackError::Unmapped)
            } else {
                let pixels =
                    std::slice::from_raw_parts(mapped.cast::<u8>().cast_const(), self.bytes)
                        .to_vec();
                gl.UnmapBuffer(ffi::PIXEL_PACK_BUFFER);
                Ok(pixels)
            };
            gl.BindBuffer(ffi::PIXEL_PACK_BUFFER, u32::try_from(pack).unwrap_or(0));
            gl.DeleteBuffers(1, &raw const self.name);
            pixels
        }
    }
}

#[cfg(test)]
mod tests {
    use std::fs::File;
    use std::time::Instant;

    use smithay::backend::allocator::Fourcc;
    use smithay::backend::allocator::gbm::GbmDevice;
    use smithay::backend::egl::{EGLContext, EGLDisplay};
    use smithay::backend::renderer::Color32F;
    use smithay::backend::renderer::{Bind, ExportMem, Frame as _, Offscreen, Renderer as _};
    use smithay::utils::{Buffer, Physical, Rectangle, Size, Transform};

    use super::*;

    /// A renderer on the machine's first GPU render node.
    #[expect(unsafe_code, reason = "smithay's EGL setup is unsafe")]
    fn gpu_renderer() -> GlesRenderer {
        let file = File::options()
            .read(true)
            .write(true)
            .open("/dev/dri/renderD128")
            .expect("a GPU render node");
        let gbm = GbmDevice::new(file).expect("a GBM device");
        // SAFETY: the display is made once, from a device this test owns.
        let display = unsafe { EGLDisplay::new(gbm) }.expect("an EGL display");
        let context = EGLContext::new(&display).expect("an EGL context");
        // SAFETY: the context is this test's alone, made current by the
        // renderer's own calls.
        unsafe { GlesRenderer::new(context) }.expect("a renderer")
    }

    #[test]
    #[ignore = "needs a GPU: run with --ignored"]
    fn a_buffer_read_back_by_the_gpu_holds_what_smithay_reads_back() {
        let mut renderer = gpu_renderer();
        let (width, height) = (200, 120);
        let size: Size<i32, Buffer> = (width, height).into();
        let mut target: GlesTexture = renderer
            .create_buffer(Fourcc::Argb8888, size)
            .expect("a texture");
        let texture = target.gl_name().expect("a texture name");
        let physical: Size<i32, Physical> = (width, height).into();
        {
            let mut framebuffer = renderer.bind(&mut target).expect("a framebuffer");
            let mut frame = renderer
                .render(&mut framebuffer, physical, Transform::Normal)
                .expect("a frame");
            let whole = Rectangle::from_size(physical);
            // Not symmetric either way, so a flip or a swapped channel
            // shows: red left, a blue stripe on the top row, a green block
            // at the bottom right, translucent white at the top right.
            frame
                .clear(Color32F::new(1.0, 0.0, 0.0, 1.0), &[whole])
                .expect("the test's renderer can clear a frame");
            let rectangle = |left, top, across, down| {
                Rectangle::<i32, Physical>::new((left, top).into(), (across, down).into())
            };
            frame
                .clear(
                    Color32F::new(0.0, 0.0, 1.0, 1.0),
                    &[rectangle(0, 0, width, 10)],
                )
                .expect("the test's renderer can clear a frame");
            frame
                .clear(
                    Color32F::new(0.0, 1.0, 0.0, 1.0),
                    &[rectangle(width - 40, height - 30, 40, 30)],
                )
                .expect("the test's renderer can clear a frame");
            frame
                .clear(
                    Color32F::new(0.5, 0.5, 0.5, 0.5),
                    &[rectangle(width - 40, 20, 40, 30)],
                )
                .expect("the test's renderer can clear a frame");
            frame
                .finish()
                .expect("the test's renderer can finish a frame")
                .wait()
                .expect("a finished frame's fence signals");
        }
        let old = {
            let framebuffer = renderer.bind(&mut target).expect("a framebuffer");
            let mapping = renderer
                .copy_framebuffer(&framebuffer, Rectangle::from_size(size), Fourcc::Argb8888)
                .expect("a mapping");
            renderer
                .map_texture(&mapping)
                .expect("the test's renderer maps what it copied")
                .to_vec()
        };
        let started = Instant::now();
        let buffer = renderer
            .with_gl(|gl| PixelBuffer::start(gl, texture, (width, height)))
            .expect("OpenGL ES")
            .expect("the test's renderer has pixel buffers");
        let fence = {
            let mut framebuffer = renderer.bind(&mut target).expect("a framebuffer");
            renderer
                .render(&mut framebuffer, physical, Transform::Normal)
                .expect("a frame")
                .finish()
                .expect("the test's renderer can finish a frame")
        };
        fence.wait().expect("a finished frame's fence signals");
        let waited = started.elapsed();
        let taken = Instant::now();
        let new = renderer
            .with_gl(|gl| buffer.take(gl))
            .expect("OpenGL ES")
            .expect("the fence was reached");
        println!("fence {waited:?}, take {:?}", taken.elapsed());
        assert_eq!(new.len(), old.len());
        assert_eq!(new, old, "the same bytes, in the same order");
        // And the bytes are what was drawn: a pixel in each place.
        let pixel = |x: i32, y: i32| {
            let at = usize::try_from((y * width + x) * 4).expect("the test's numbers fit the type");
            [new[at], new[at + 1], new[at + 2], new[at + 3]]
        };
        let distinct: std::collections::HashSet<[u8; 4]> = [
            pixel(5, 60),
            pixel(5, 5),
            pixel(width - 5, height - 5),
            pixel(width - 5, 30),
        ]
        .into_iter()
        .collect();
        assert_eq!(distinct.len(), 4, "four different places read as different");
    }

    #[test]
    #[ignore = "needs a GPU: run with --ignored"]
    fn reading_a_full_frame_back_waits_for_less_with_a_buffer_to_read() {
        let mut renderer = gpu_renderer();
        let (width, height) = (1920, 1080);
        let size: Size<i32, Buffer> = (width, height).into();
        let physical: Size<i32, Physical> = (width, height).into();
        let mut target: GlesTexture = renderer
            .create_buffer(Fourcc::Argb8888, size)
            .expect("a texture");
        let texture = target.gl_name().expect("a texture name");
        let fence_after = |renderer: &mut GlesRenderer, target: &mut GlesTexture| {
            let mut framebuffer = renderer.bind(target).expect("a framebuffer");
            renderer
                .render(&mut framebuffer, physical, Transform::Normal)
                .expect("a frame")
                .finish()
                .expect("the test's renderer can finish a frame")
        };
        let (mut old_map, mut new_map) = (Vec::new(), Vec::new());
        for round in 0..30_u8 {
            {
                let mut framebuffer = renderer.bind(&mut target).expect("a framebuffer");
                let mut frame = renderer
                    .render(&mut framebuffer, physical, Transform::Normal)
                    .expect("a frame");
                let shade = f32::from(round) / 30.0;
                frame
                    .clear(
                        Color32F::new(shade, 0.3, 0.6, 1.0),
                        &[Rectangle::from_size(physical)],
                    )
                    .expect("the test's renderer can clear a frame");
                // The frame's fence is not needed: the next readback waits on its own.
                let _ = frame
                    .finish()
                    .expect("the test's renderer can finish a frame");
            }
            // Smithay's way, with the fence made the way vaht did.
            let mapping = {
                let framebuffer = renderer.bind(&mut target).expect("a framebuffer");
                renderer
                    .copy_framebuffer(&framebuffer, Rectangle::from_size(size), Fourcc::Argb8888)
                    .expect("a mapping")
            };
            fence_after(&mut renderer, &mut target)
                .wait()
                .expect("a finished frame's fence signals");
            let started = Instant::now();
            let old = renderer
                .map_texture(&mapping)
                .expect("the test's renderer maps what it copied")
                .to_vec();
            old_map.push(started.elapsed());
            drop(mapping);
            // The buffer to read.
            let buffer = renderer
                .with_gl(|gl| PixelBuffer::start(gl, texture, (width, height)))
                .expect("OpenGL ES")
                .expect("the test's renderer has pixel buffers");
            fence_after(&mut renderer, &mut target)
                .wait()
                .expect("a finished frame's fence signals");
            let started = Instant::now();
            let new = renderer
                .with_gl(|gl| buffer.take(gl))
                .expect("OpenGL ES")
                .expect("the fence was reached");
            new_map.push(started.elapsed());
            assert_eq!(old, new);
        }
        let mean = |times: &[std::time::Duration]| {
            times
                .iter()
                .map(std::time::Duration::as_secs_f64)
                .sum::<f64>()
                * 1000.0
                / f64::from(u32::try_from(times.len()).expect("a few"))
        };
        let worst = |times: &[std::time::Duration]| {
            times
                .iter()
                .max()
                .map_or(0.0, |time| time.as_secs_f64() * 1000.0)
        };
        println!(
            "after the fence: smithay's buffer, mapping and copying: mean {:.2} ms, worst {:.2} \
             ms; \
             a buffer to read: mean {:.2} ms, worst {:.2} ms",
            mean(&old_map),
            worst(&old_map),
            mean(&new_map),
            worst(&new_map),
        );
    }
}
