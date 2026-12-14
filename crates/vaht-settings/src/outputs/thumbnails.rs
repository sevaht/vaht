//! The wallpapers painted small, to draw on the picture of the outputs.
//!
//! A wallpaper is painted as vaht paints it, at the size of its output, on a
//! thread, then shrunk; the picture shows the background color until it is
//! ready, and each image is decoded once.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, mpsc};
use std::thread;
use std::time::Instant;

use eframe::egui::{self, ColorImage, TextureHandle, TextureOptions};
use vaht_ipc::WallpaperChoice;
use vaht_ui::{Pixmap, Size, Wallpaper};

/// How wide a thumbnail is, in pixels, at most.
const WIDTH: u32 = 480;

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

    /// Returns the texture of `choice` painted for an output of `pixels`, if
    /// it is ready, having a thread paint it if it was not asked for before;
    /// a relative image path is from `directory`.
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

    /// Waits until every thumbnail asked for is painted, or until `deadline`.
    pub(super) fn finish(&mut self, deadline: Instant) {
        while self.slots.values().any(|slot| matches!(slot, Slot::Making)) {
            let remaining = deadline.saturating_duration_since(Instant::now());
            let Ok(made) = self.made.recv_timeout(remaining) else {
                return;
            };
            self.keep(made);
        }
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
        Self::shrunk(&full)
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

    /// Returns `full` shrunk to at most [`WIDTH`] pixels across, each pixel the
    /// average of those it covers.
    fn shrunk(full: &Pixmap) -> Option<ColorImage> {
        let (width, height) = (full.width(), full.height());
        let across = width.min(WIDTH);
        let down = (u64::from(height) * u64::from(across) / u64::from(width.max(1))).max(1);
        let down = u32::try_from(down).ok()?;
        let to_index = |value: u32| usize::try_from(value).ok();
        let columns = to_index(width)?;
        let data = full.data();
        let mut pixels = Vec::with_capacity(to_index(across)? * to_index(down)? * 4);
        for y in 0..down {
            let (top, bottom) = Self::span(y, down, height);
            for x in 0..across {
                let (left, right) = Self::span(x, across, width);
                let mut sum = [0_u64; 4];
                for row in top..bottom {
                    for column in left..right {
                        let at = (to_index(row)? * columns + to_index(column)?) * 4;
                        for (channel, total) in sum.iter_mut().enumerate() {
                            *total += u64::from(*data.get(at + channel)?);
                        }
                    }
                }
                let count = u64::from((bottom - top) * (right - left)).max(1);
                pixels.extend(sum.map(|total| u8::try_from(total / count).unwrap_or(u8::MAX)));
            }
        }
        Some(ColorImage::from_rgba_premultiplied(
            [to_index(across)?, to_index(down)?],
            &pixels,
        ))
    }

    /// Returns the range of the `of` source pixels that make pixel `index` of
    /// `count`.
    fn span(index: u32, count: u32, of: u32) -> (u32, u32) {
        let edge = |at: u32| {
            u32::try_from(u64::from(at) * u64::from(of) / u64::from(count.max(1))).unwrap_or(of)
        };
        let start = edge(index);
        (start, edge(index + 1).max(start + 1).min(of.max(start + 1)))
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
    fn a_thumbnail_waited_for_is_there_the_first_time_it_is_drawn() {
        let mut thumbnails = Thumbnails::new(egui::Context::default());
        let choice = choice(Background::Solid(Color::BLACK));
        let pixels = [1920, 1080];
        assert!(thumbnails.get(&choice, pixels, Path::new("/")).is_none());
        thumbnails.finish(Instant::now() + std::time::Duration::from_secs(30));
        assert!(thumbnails.get(&choice, pixels, Path::new("/")).is_some());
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
