//! The previews of wallpapers and window frames, written beside the socket: a
//! message is too small to hold them.

use std::io;
use std::path::{Path, PathBuf};

use vaht_ipc::{FramePreviewRequest, Reply, WallpaperPreview, WorkspaceNumber};

use super::descriptions::area_info;
use crate::Compositor;
use crate::frame_preview::PreviewedFrame;
use crate::outputs::Outputs;
use crate::scene::PaintedPreview;

/// A directory beside the socket that previews are written in, removed with
/// what is in it when this is dropped.
#[derive(Debug)]
struct PreviewDirectory(PathBuf);

impl PreviewDirectory {
    /// The one named after the socket at `socket`, with `extension`.
    fn beside(socket: &Path, extension: &str) -> Self {
        let mut name = socket.as_os_str().to_owned();
        name.push(extension);
        Self(name.into())
    }

    /// Removes the directory and what is in it.
    ///
    /// # Errors
    ///
    /// Returns why it cannot be removed.
    fn remove(&self) -> io::Result<()> {
        match std::fs::remove_dir_all(&self.0) {
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
            removed => removed,
        }
    }
}

impl Drop for PreviewDirectory {
    fn drop(&mut self) {
        if let Err(error) = self.remove() {
            tracing::warn!(%error, path = %self.0.display(), "could not remove the previews");
        }
    }
}

/// The files of the wallpaper previews: those asked for last.
#[derive(Debug)]
pub(super) struct WallpaperPreviewFiles(PreviewDirectory);

impl WallpaperPreviewFiles {
    /// The files beside the socket at `socket`.
    pub(super) fn beside(socket: &Path) -> Self {
        Self(PreviewDirectory::beside(socket, ".previews"))
    }

    /// Writes `previews` in place of those written before, and describes
    /// them.
    fn write(&self, previews: &[PaintedPreview<'_>]) -> io::Result<Vec<WallpaperPreview>> {
        let Self(directory) = self;
        directory.remove()?;
        std::fs::create_dir(&directory.0)?;
        previews
            .iter()
            .enumerate()
            .map(|(number, preview)| {
                let path = directory.0.join(format!("{number}.rgba"));
                std::fs::write(&path, preview.pixels.data())?;
                Ok(WallpaperPreview {
                    wallpaper: preview.wallpaper.clone(),
                    output_pixels: preview.output_pixels,
                    preview_pixels: [preview.pixels.width(), preview.pixels.height()],
                    path: path.to_string_lossy().into_owned(),
                })
            })
            .collect()
    }
}

/// The files frames are painted into: each in turn, over and over, so they
/// never pile up and one written is not written over while it is read.
#[derive(Debug)]
pub(super) struct FramePreviewFiles {
    /// Where they are.
    directory: PreviewDirectory,
    /// The number of the file written next.
    next: usize,
}

impl FramePreviewFiles {
    /// How many files there are: several times what a window that pictures
    /// every output asks for at once.
    const COUNT: usize = 64;

    /// The files beside the socket at `socket`.
    pub(super) fn beside(socket: &Path) -> Self {
        Self {
            directory: PreviewDirectory::beside(socket, ".frames"),
            next: 0,
        }
    }

    /// Writes `png` into the next file, and returns its path.
    fn write(&mut self, png: &[u8]) -> io::Result<PathBuf> {
        std::fs::create_dir_all(&self.directory.0)?;
        let path = self.directory.0.join(format!("{}.png", self.next));
        std::fs::write(&path, png)?;
        self.next = (self.next + 1) % Self::COUNT;
        Ok(path)
    }
}

impl Compositor {
    /// The most pixels across or down a frame is painted with.
    const LARGEST_FRAME_PREVIEW: f64 = 4096.0;

    /// The scales a frame is painted at.
    const FRAME_PREVIEW_SCALES: std::ops::RangeInclusive<f64> = 0.5..=8.0;

    /// Answers with the frame `asked` for, painted, or why it cannot be.
    pub(super) fn frame_preview(&mut self, asked: FramePreviewRequest) -> Reply {
        self.painted_frame(asked).unwrap_or_else(Reply::failed)
    }

    /// Paints the frame `asked` for into a file, and tells of it.
    fn painted_frame(&mut self, asked: FramePreviewRequest) -> Result<Reply, String> {
        let [width, height] = asked.size;
        let largest = f64::from(width.max(height)) * asked.scale;
        if !Self::FRAME_PREVIEW_SCALES.contains(&asked.scale)
            || largest > Self::LARGEST_FRAME_PREVIEW
        {
            return Err(format!(
                "a frame is painted at a scale from {} to {}, at most {} pixels across and down",
                Self::FRAME_PREVIEW_SCALES.start(),
                Self::FRAME_PREVIEW_SCALES.end(),
                Self::LARGEST_FRAME_PREVIEW
            ));
        }
        let output = asked
            .output
            .as_deref()
            .filter(|connector| self.has_output(connector));
        let (_, style) = self.style_asked_for(asked.style, asked.style_options, output)?;
        let workspace = WorkspaceNumber::new(self.window_manager.current_workspace().number());
        let settings = &self.config.settings;
        let shown = output
            .map_or_else(
                || settings.common_frame(),
                |connector| settings.frame_on(connector, Some(workspace)),
            )
            .frame;
        let frame = PreviewedFrame {
            title: &asked.title,
            size: (width.cast_signed(), height.cast_signed()).into(),
            is_focused: asked.is_focused,
            shown: &shown,
        };
        let scale_before = self.typesetter.scale();
        self.typesetter.set_scale(asked.scale);
        let painted = frame.paint(&style, &mut self.typesetter, &self.ledger);
        self.typesetter.set_scale(scale_before);
        let painted = painted.ok_or("the frame leaves no room for a window's content")?;
        let png = painted
            .pixels
            .encode_png()
            .map_err(|error| format!("the frame cannot be written as PNG: {error}"))?;
        let server = self
            .ipc
            .as_mut()
            .ok_or("vaht has no socket to write a frame beside")?;
        let path = server
            .frame_previews
            .write(&png)
            .map_err(|error| format!("the frame cannot be written: {error}"))?;
        Ok(Reply::FramePreview {
            path: path.to_string_lossy().into_owned(),
            content: area_info(painted.content),
            complete_size: [painted.complete_size.w, painted.complete_size.h]
                .map(i32::cast_unsigned),
        })
    }

    /// Answers with the previews of the wallpapers painted.
    pub(super) fn wallpaper_previews(&self) -> Reply {
        let Some(server) = &self.ipc else {
            return Reply::failed("vaht has no socket to write previews beside");
        };
        let outputs: Vec<_> = self
            .outputs
            .iter()
            .map(|output| {
                (
                    Outputs::geometry(output),
                    output.current_scale().fractional_scale(),
                )
            })
            .collect();
        match server
            .wallpaper_previews
            .write(&self.backdrop.previews(&outputs))
        {
            Ok(previews) => Reply::WallpaperPreviews { previews },
            Err(error) => {
                Reply::failed(format!("the wallpaper previews cannot be written: {error}"))
            }
        }
    }
}
