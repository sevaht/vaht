//! The wallpaper previews, written beside the socket: a message is too small
//! to hold them.

use std::io;
use std::path::{Path, PathBuf};

use vaht_ipc::{Reply, WallpaperPreview};

use crate::Compositor;
use crate::outputs::Outputs;
use crate::scene::PaintedPreview;

/// The directory the previews are written in.
#[derive(Debug)]
pub(super) struct PreviewFiles(PathBuf);

impl PreviewFiles {
    /// The directory beside the socket at `socket`.
    pub(super) fn beside(socket: &Path) -> Self {
        let mut name = socket.as_os_str().to_owned();
        name.push(".previews");
        Self(name.into())
    }

    /// Removes the directory and what is in it.
    ///
    /// # Errors
    ///
    /// Returns why it cannot be removed.
    pub(super) fn remove(&self) -> io::Result<()> {
        match std::fs::remove_dir_all(&self.0) {
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
            removed => removed,
        }
    }

    /// Writes `previews` in place of those written before, and describes
    /// them.
    fn write(&self, previews: &[PaintedPreview<'_>]) -> io::Result<Vec<WallpaperPreview>> {
        self.remove()?;
        std::fs::create_dir(&self.0)?;
        previews
            .iter()
            .enumerate()
            .map(|(number, preview)| {
                let path = self.0.join(format!("{number}.rgba"));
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

impl Compositor {
    /// Answers with the previews of the wallpapers painted.
    pub(super) fn wallpaper_previews(&self) -> Reply {
        let Some(server) = &self.ipc else {
            return Reply::Error {
                message: "vaht has no socket to write previews beside".to_owned(),
            };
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
        match PreviewFiles::beside(server.path()).write(&self.backdrop.previews(&outputs)) {
            Ok(previews) => Reply::WallpaperPreviews { previews },
            Err(error) => Reply::Error {
                message: format!("the wallpaper previews cannot be written: {error}"),
            },
        }
    }
}
