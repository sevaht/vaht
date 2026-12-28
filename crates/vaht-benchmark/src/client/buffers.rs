//! The buffers of the client's windows, filled once and shown over and over.

use std::collections::BTreeSet;
use std::fs::{File, OpenOptions};
use std::os::fd::AsFd as _;
use std::os::unix::ffi::OsStrExt as _;
use std::os::unix::fs::MetadataExt as _;
use std::path::{Path, PathBuf};

use anyhow::Context as _;
use gbm::{BufferObject, BufferObjectFlags, Device, Format, Modifier};
use smithay_client_toolkit::dmabuf::{DmabufFeedback, DmabufFormat, DmabufState};
use smithay_client_toolkit::reexports::client::QueueHandle;
use smithay_client_toolkit::reexports::client::protocol::{wl_buffer, wl_shm, wl_surface};
use smithay_client_toolkit::reexports::protocols::wp::linux_dmabuf::zv1::client::zwp_linux_buffer_params_v1;
use smithay_client_toolkit::shm::slot::{self, SlotPool};

use super::state::ClientState;
use crate::size::Size;

/// Makes the windows' buffers, and tells the compositor of them.
#[derive(Debug)]
pub(super) struct BufferFactory {
    /// Where their memory is from.
    pub(super) source: BufferSource,
    /// Shares the GPU's memory with the compositor.
    pub(super) dmabuf: DmabufState,
}

/// Where the memory of the windows' buffers is from.
#[derive(Debug)]
pub(super) enum BufferSource {
    /// Makes them in the GPU's memory.
    Gpu(GpuAllocator),
    /// Makes them in shared memory.
    Shared(SlotPool),
}

/// Makes buffers in the GPU's memory that the compositor can use.
#[derive(Debug)]
pub(super) struct GpuAllocator {
    /// The GPU.
    device: Device<File>,
    /// The layouts the compositor takes.
    modifiers: Vec<Modifier>,
}

/// A buffer of a window.
#[derive(Debug)]
pub(super) enum Buffer {
    /// One in the GPU's memory.
    Gpu {
        /// It, as the compositor knows it.
        buffer: wl_buffer::WlBuffer,
        /// Whether the compositor still uses it.
        is_busy: bool,
        /// The memory, which is given back with this.
        _memory: BufferObject<()>,
    },
    /// One in shared memory.
    Shared(slot::Buffer),
}

/// The buffers of one window, all alike.
#[derive(Debug, Default)]
pub(super) struct Buffers(Vec<Buffer>);

impl GpuAllocator {
    /// The pixels' layout: the one every compositor takes.
    const FORMAT: Format = Format::Xrgb8888;

    /// Returns one for the GPU the compositor's `feedback` names, and the
    /// layouts it takes there.
    ///
    /// # Errors
    ///
    /// Returns an error if there is none, or it cannot be used.
    pub(super) fn from_feedback(feedback: &DmabufFeedback) -> anyhow::Result<Self> {
        let table = feedback.format_table();
        let formats = feedback
            .tranches()
            .iter()
            .flat_map(|tranche| &tranche.formats)
            .filter_map(|index| table.get(usize::from(*index)));
        let wanted = feedback.main_device();
        // It may be the device that drives the outputs, which can make buffers
        // too.
        let device = Self::open(|path| {
            std::fs::metadata(path).is_ok_and(|metadata| metadata.rdev() == wanted)
        })?;
        Self::new(device, formats)
    }

    /// Returns one for a compositor that lists `formats` and names no GPU, as
    /// one does before version 4 of the protocol: for the first there is.
    ///
    /// # Errors
    ///
    /// Returns an error if there is none, or it cannot be used.
    pub(super) fn from_formats(formats: &[DmabufFormat]) -> anyhow::Result<Self> {
        let device = Self::open(|path| {
            path.file_name()
                .is_some_and(|name| name.as_bytes().starts_with(b"renderD"))
        })?;
        Self::new(device, formats)
    }

    /// Returns one that makes buffers on `device`, laid out as one of `formats`.
    ///
    /// # Errors
    ///
    /// Returns an error if none is of the kind the windows use.
    fn new<'formats>(
        device: Device<File>,
        formats: impl IntoIterator<Item = &'formats DmabufFormat>,
    ) -> anyhow::Result<Self> {
        let modifiers: BTreeSet<u64> = formats
            .into_iter()
            .filter(|entry| entry.format == Self::FORMAT as u32)
            .map(|entry| entry.modifier)
            .filter(|modifier| Modifier::from(*modifier) != Modifier::Invalid)
            .collect();
        anyhow::ensure!(!modifiers.is_empty(), "the compositor names no layout");
        Ok(Self {
            device,
            modifiers: modifiers.into_iter().map(Modifier::from).collect(),
        })
    }

    /// Opens the first GPU, by its device file, that `is_wanted`.
    ///
    /// # Errors
    ///
    /// Returns an error if none is, or it cannot be opened.
    fn open(is_wanted: impl Fn(&Path) -> bool) -> anyhow::Result<Device<File>> {
        let mut paths: Vec<PathBuf> = std::fs::read_dir("/dev/dri")
            .context("there is no GPU")?
            .filter_map(Result::ok)
            .map(|entry| entry.path())
            .collect();
        paths.sort_unstable();
        let path = paths
            .into_iter()
            .find(|path| is_wanted(path))
            .context("the compositor's GPU is not in /dev/dri")?;
        let file = OpenOptions::new()
            .read(true)
            .write(true)
            .open(&path)
            .with_context(|| format!("could not open {}", path.display()))?;
        Device::new(file).context("the GPU makes no buffers")
    }

    /// Makes a buffer of `size` through `protocol`.
    ///
    /// # Errors
    ///
    /// Returns an error if the GPU cannot make one.
    fn make(
        &self,
        size: Size,
        protocol: &DmabufState,
        handle: &QueueHandle<ClientState>,
    ) -> anyhow::Result<Buffer> {
        let Size { width, height } = size;
        let make = |usage| {
            self.device.create_buffer_object_with_modifiers2::<()>(
                width,
                height,
                Self::FORMAT,
                self.modifiers.iter().copied(),
                usage,
            )
        };
        // One an output can show directly, if there is such a layout.
        let memory = make(BufferObjectFlags::SCANOUT | BufferObjectFlags::RENDERING)
            .or_else(|_| make(BufferObjectFlags::RENDERING))
            .context("the GPU could not make a buffer")?;
        let params = protocol.create_params(handle)?;
        for plane in 0..memory.plane_count() {
            let number = i32::try_from(plane)?;
            let descriptor = memory
                .fd_for_plane(number)
                .context("the GPU's buffer cannot be shared")?;
            params.add(
                descriptor.as_fd(),
                plane,
                memory.offset(number),
                memory.stride_for_plane(number),
                memory.modifier().into(),
            );
        }
        let (buffer, params) = params.create_immed(
            i32::try_from(width)?,
            i32::try_from(height)?,
            Self::FORMAT as u32,
            zwp_linux_buffer_params_v1::Flags::empty(),
            handle,
        );
        params.destroy();
        Ok(Buffer::Gpu {
            buffer,
            is_busy: false,
            _memory: memory,
        })
    }
}

impl BufferFactory {
    /// The value of every byte of a buffer in shared memory: a gray.
    const FILL: u8 = 0x80;

    /// Makes a buffer of `size`.
    ///
    /// # Errors
    ///
    /// Returns an error if there is no memory for it.
    fn make(&mut self, size: Size, handle: &QueueHandle<ClientState>) -> anyhow::Result<Buffer> {
        match &mut self.source {
            BufferSource::Gpu(allocator) => allocator.make(size, &self.dmabuf, handle),
            BufferSource::Shared(pool) => {
                let (width, height) = (i32::try_from(size.width)?, i32::try_from(size.height)?);
                let (buffer, canvas) =
                    pool.create_buffer(width, height, width * 4, wl_shm::Format::Xrgb8888)?;
                canvas.fill(Self::FILL);
                Ok(Buffer::Shared(buffer))
            }
        }
    }
}

impl Buffer {
    /// Attaches it to `surface`, and returns whether it was free to.
    fn attach(&mut self, surface: &wl_surface::WlSurface) -> bool {
        match self {
            Self::Gpu { is_busy: true, .. } => false,
            Self::Gpu {
                buffer, is_busy, ..
            } => {
                surface.attach(Some(buffer), 0, 0);
                *is_busy = true;
                true
            }
            Self::Shared(buffer) => buffer.attach_to(surface).is_ok(),
        }
    }
}

impl Drop for Buffer {
    fn drop(&mut self) {
        match self {
            Self::Gpu { buffer, .. } => buffer.destroy(),
            // It does so itself.
            Self::Shared(_) => {}
        }
    }
}

impl Buffers {
    /// The most a window has: one shown, one to be shown next, one the client
    /// has, and one for compositors that let go late.
    const MOST: usize = 4;

    /// Attaches one that is free to `surface`, making it of `size` if need be,
    /// and returns whether there was one.
    ///
    /// # Errors
    ///
    /// Returns an error if one cannot be made.
    pub(super) fn attach_free(
        &mut self,
        surface: &wl_surface::WlSurface,
        size: Size,
        factory: &mut BufferFactory,
        handle: &QueueHandle<ClientState>,
    ) -> anyhow::Result<bool> {
        if self.0.iter_mut().any(|buffer| buffer.attach(surface)) {
            return Ok(true);
        }
        if self.0.len() == Self::MOST {
            return Ok(false);
        }
        let mut buffer = factory.make(size, handle)?;
        let is_attached = buffer.attach(surface);
        self.0.push(buffer);
        Ok(is_attached)
    }

    /// Notes that the compositor let go of `released`, if it is one of these.
    pub(super) fn release(&mut self, released: &wl_buffer::WlBuffer) {
        for buffer in &mut self.0 {
            if let Buffer::Gpu {
                buffer, is_busy, ..
            } = buffer
                && buffer == released
            {
                *is_busy = false;
            }
        }
    }
}
