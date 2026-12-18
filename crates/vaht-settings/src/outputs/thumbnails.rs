//! The wallpapers painted small, to draw on the picture of the outputs.
//!
//! A wallpaper is painted as vaht paints it, at the size of its output, on a
//! thread, then shrunk; the picture shows the background color until it is
//! ready, and each image is decoded once.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, mpsc};
use std::thread;

use eframe::egui::{self, ColorImage, TextureHandle, TextureOptions};
use vaht_ipc::WallpaperChoice;
use vaht_ui::{Pixmap, Size, Wallpaper};

/// A thumbnail: a wallpaper painted for an output of this many pixels.
type Key = (WallpaperChoice, [u32; 2]);

/// What a thread made.
type Made = (Key, Option<ColorImage>);

/// Each image decoded, by its file; none for one that could not be.
type Decoded = Arc<Mutex<HashMap<PathBuf, Option<Arc<Wallpaper>>>>>;

/// Where a thumbnail is.
enum Slot {
    /// A thread is painting it.
    Making,
    /// It is a texture.
    Ready(TextureHandle),
    /// It could not be painted.
    Failed,
}

impl std::fmt::Debug for Slot {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(match self {
            Self::Making => "Making",
            Self::Ready(_) => "Ready",
            Self::Failed => "Failed",
        })
    }
}

/// The thumbnails asked for so far.
#[derive(Debug)]
pub(super) struct Thumbnails {
    /// The window's context, to make textures and to repaint with.
    context: egui::Context,
    /// What threads made.
    made: mpsc::Receiver<Made>,
    /// Where threads send what they make.
    maker: mpsc::Sender<Made>,
    /// Each thumbnail asked for.
    slots: HashMap<Key, Slot>,
    /// The images decoded.
    decoded: Decoded,
}

impl Thumbnails {
    /// Returns an empty set that makes textures in `context`.
    pub(super) fn new(context: egui::Context) -> Self {
        let (maker, made) = mpsc::channel();
        Self {
            context,
            made,
            maker,
            slots: HashMap::new(),
            decoded: Arc::default(),
        }
    }

    /// Returns the texture of `choice` painted for an output of `pixels`, if it
    /// is ready.
    ///
    /// A thread paints it the first time it is asked for. A relative image path
    /// is from `directory`.
    pub(super) fn get(
        &mut self,
        choice: &WallpaperChoice,
        pixels: [u32; 2],
        directory: &Path,
    ) -> Option<&TextureHandle> {
        while let Ok(made) = self.made.try_recv() {
            self.keep(made);
        }
        let key = (choice.clone(), pixels);
        if !self.slots.contains_key(&key) {
            self.slots.insert(key.clone(), Slot::Making);
            self.make(key.clone(), directory.to_owned());
        }
        match self.slots.get(&key) {
            Some(Slot::Ready(texture)) => Some(texture),
            Some(Slot::Making | Slot::Failed) | None => None,
        }
    }

    /// Keeps what a thread made, as a texture.
    fn keep(&mut self, (key, image): Made) {
        let slot = match image {
            Some(image) => {
                let [width, height] = key.1;
                let name = format!("wallpaper {} {width}x{height}", self.slots.len());
                Slot::Ready(
                    self.context
                        .load_texture(name, image, TextureOptions::LINEAR),
                )
            }
            None => Slot::Failed,
        };
        self.slots.insert(key, slot);
    }

    /// Takes a thumbnail made elsewhere, so it is not painted here.
    pub(super) fn offer(&mut self, choice: WallpaperChoice, pixels: [u32; 2], image: ColorImage) {
        self.keep(((choice, pixels), Some(image)));
    }

    /// Forgets every thumbnail and image, so a changed file is read again.
    pub(super) fn forget(&mut self) {
        self.slots.clear();
        self.decoded
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clear();
    }

    /// Has a thread paint the thumbnail `key`.
    fn make(&self, key: Key, directory: PathBuf) {
        let (maker, decoded, context) = (
            self.maker.clone(),
            Arc::clone(&self.decoded),
            self.context.clone(),
        );
        let spawned = thread::Builder::new()
            .name("vaht-outputs thumbnail".to_owned())
            .spawn(move || {
                let image = Self::render(&key, &directory, &decoded);
                if maker.send((key, image)).is_ok() {
                    context.request_repaint();
                }
            });
        if let Err(error) = spawned {
            tracing::warn!(%error, "a thumbnail cannot be painted");
        }
    }

    /// Returns the wallpaper in `key`, painted at its output's size and
    /// shrunk to a thumbnail.
    fn render(key: &Key, directory: &Path, decoded: &Decoded) -> Option<ColorImage> {
        let (choice, pixels) = key;
        let size = Size::new(pixels[0], pixels[1]);
        let image = choice
            .image_path(directory)
            .and_then(|path| Self::decode(decoded, path));
        let full = match image {
            Some(image) => image.paint(size, choice.fit, choice.background),
            None => Wallpaper::paint_background(choice.background, size),
        }?;
        Wallpaper::preview(&full).map(|preview| Self::color_image(&preview))
    }

    /// Returns `preview` as an image of the window's.
    pub(super) fn color_image(preview: &Pixmap) -> ColorImage {
        let size = [preview.width(), preview.height()]
            .map(|side| usize::try_from(side).unwrap_or_default());
        ColorImage::from_rgba_premultiplied(size, preview.data())
    }

    /// Returns the image at `path`, decoded now if it was not before; none if
    /// it cannot be.
    fn decode(decoded: &Decoded, path: PathBuf) -> Option<Arc<Wallpaper>> {
        let mut known = decoded
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        known
            .entry(path)
            .or_insert_with_key(|path| match Wallpaper::load(path) {
                Ok(image) => Some(Arc::new(image)),
                Err(error) => {
                    tracing::warn!(%error, "a wallpaper image cannot be read");
                    None
                }
            })
            .clone()
    }
}

#[cfg(test)]
mod tests {
    use vaht_ipc::{Background, Color, GradientDirection};

    use super::*;

    /// Returns the wallpaper of `background` alone.
    fn choice(background: Background) -> WallpaperChoice {
        WallpaperChoice {
            background,
            ..WallpaperChoice::default()
        }
    }

    #[test]
    fn a_background_is_painted_and_shrunk_to_a_thumbnail() {
        let key = (
            choice(Background::Solid(Color::rgb(10, 20, 30))),
            [1920, 1080],
        );
        let image = Thumbnails::render(&key, Path::new("/"), &Decoded::default()).expect("painted");
        assert_eq!(image.resolution(), [480, 270]);
        assert_eq!(image.pixels()[0], egui::Color32::from_rgb(10, 20, 30));
    }

    #[test]
    fn an_offered_thumbnail_is_there_the_first_time_it_is_drawn() {
        let mut thumbnails = Thumbnails::new(egui::Context::default());
        let choice = choice(Background::Solid(Color::BLACK));
        let image = ColorImage::filled([2, 2], egui::Color32::BLACK);
        thumbnails.offer(choice.clone(), [1920, 1080], image);
        assert!(
            thumbnails
                .get(&choice, [1920, 1080], Path::new("/"))
                .is_some()
        );
    }

    #[test]
    fn a_gradient_keeps_running_from_one_color_to_the_other_when_shrunk() {
        let background = Background::Gradient {
            direction: GradientDirection::Horizontal,
            from: Color::BLACK,
            to: Color::rgb(255, 255, 255),
        };
        let key = (choice(background), [960, 540]);
        let image = Thumbnails::render(&key, Path::new("/"), &Decoded::default()).expect("painted");
        let across = image.resolution()[0];
        assert!(image.pixels()[0].r() < 8);
        assert!(image.pixels()[across - 1].r() > 240);
    }
}
