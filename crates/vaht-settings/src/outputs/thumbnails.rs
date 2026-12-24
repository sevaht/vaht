//! The wallpapers painted small, to draw on the picture of the outputs.
//!
//! A wallpaper is painted as vaht paints it, at the size of its output, on a
//! thread, then shrunk; the picture shows the background color until it is
//! ready, and each image is decoded once.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, mpsc};
use std::thread;

use gtk::prelude::Cast as _;
use gtk::{gdk, glib};
use vaht_ipc::WallpaperChoice;
use vaht_ui::{Pixmap, Size, Wallpaper};

/// A picture's pixels, each red, green, blue and alpha, the colors
/// premultiplied by the alpha, row by row.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Pixels {
    /// How many across and down.
    pub size: [u32; 2],
    /// The bytes, four for each pixel.
    pub bytes: Vec<u8>,
}

impl Pixels {
    /// Returns the pixels of `pixmap`.
    #[must_use]
    pub fn of(pixmap: &Pixmap) -> Self {
        Self {
            size: [pixmap.width(), pixmap.height()],
            bytes: pixmap.data().to_vec(),
        }
    }

    /// Returns them as a texture GTK draws.
    fn texture(&self) -> gdk::Texture {
        let [width, height] = self
            .size
            .map(|side| i32::try_from(side).unwrap_or(i32::MAX));
        let stride = self.size[0].saturating_mul(4);
        gdk::MemoryTexture::new(
            width,
            height,
            gdk::MemoryFormat::R8g8b8a8Premultiplied,
            &glib::Bytes::from(&self.bytes),
            usize::try_from(stride).unwrap_or(usize::MAX),
        )
        .upcast()
    }
}

/// A thumbnail: a wallpaper painted for an output of this many pixels.
type Key = (WallpaperChoice, [u32; 2]);

/// What a thread made.
type Made = (Key, Option<Pixels>);

/// Each image decoded, by its file; none for one that could not be.
type Decoded = Arc<Mutex<HashMap<PathBuf, Option<Arc<Wallpaper>>>>>;

/// What is called from a thread when it has made a thumbnail.
type Wake = Arc<dyn Fn() + Send + Sync>;

/// Where a thumbnail is.
#[derive(Debug)]
enum Slot {
    /// A thread is painting it.
    Making,
    /// It is a texture.
    Ready(gdk::Texture),
    /// It could not be painted.
    Failed,
}

/// The thumbnails asked for so far.
pub(super) struct Thumbnails {
    /// What threads made.
    made: mpsc::Receiver<Made>,
    /// Where threads send what they make.
    maker: mpsc::Sender<Made>,
    /// Called from a thread when it has made one, so the picture is drawn
    /// again.
    wake: Wake,
    /// Each thumbnail asked for.
    slots: HashMap<Key, Slot>,
    /// The images decoded.
    decoded: Decoded,
}

impl std::fmt::Debug for Thumbnails {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("Thumbnails")
            .field("slots", &self.slots)
            .finish_non_exhaustive()
    }
}

impl Thumbnails {
    /// Returns an empty set, which calls `wake` from a thread whenever one is
    /// made.
    pub(super) fn new(wake: impl Fn() + Send + Sync + 'static) -> Self {
        let (maker, made) = mpsc::channel();
        Self {
            made,
            maker,
            wake: Arc::new(wake),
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
    ) -> Option<gdk::Texture> {
        while let Ok(made) = self.made.try_recv() {
            self.keep(made);
        }
        let key = (choice.clone(), pixels);
        if !self.slots.contains_key(&key) {
            self.slots.insert(key.clone(), Slot::Making);
            self.make(key.clone(), directory.to_owned());
        }
        match self.slots.get(&key) {
            Some(Slot::Ready(texture)) => Some(texture.clone()),
            Some(Slot::Making | Slot::Failed) | None => None,
        }
    }

    /// Keeps what a thread made, as a texture.
    fn keep(&mut self, (key, image): Made) {
        let slot = image.map_or(Slot::Failed, |image| Slot::Ready(image.texture()));
        self.slots.insert(key, slot);
    }

    /// Takes a thumbnail made elsewhere, so it is not painted here.
    pub(super) fn offer(&mut self, choice: WallpaperChoice, pixels: [u32; 2], image: Pixels) {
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
        let (maker, decoded, wake) = (
            self.maker.clone(),
            Arc::clone(&self.decoded),
            Arc::clone(&self.wake),
        );
        let spawned = thread::Builder::new()
            .name("vaht-outputs thumbnail".to_owned())
            .spawn(move || {
                let image = Self::render(&key, &directory, &decoded);
                if maker.send((key, image)).is_ok() {
                    wake();
                }
            });
        if let Err(error) = spawned {
            tracing::warn!(%error, "a thumbnail cannot be painted");
        }
    }

    /// Returns the wallpaper in `key`, painted at its output's size and
    /// shrunk to a thumbnail.
    fn render(key: &Key, directory: &Path, decoded: &Decoded) -> Option<Pixels> {
        let (choice, pixels) = key;
        let size = Size::new(pixels[0], pixels[1]);
        let image = choice
            .image_path(directory)
            .and_then(|path| Self::decode(decoded, path));
        let full = match image {
            Some(image) => image.paint(size, choice.fit, choice.background),
            None => Wallpaper::paint_background(choice.background, size),
        }?;
        Wallpaper::preview(&full).map(|preview| Pixels::of(&preview))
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

    /// Returns the red, green and blue of the pixel at `at` of `image`.
    fn rgb(image: &Pixels, at: usize) -> [u8; 3] {
        let start = at * 4;
        [
            image.bytes[start],
            image.bytes[start + 1],
            image.bytes[start + 2],
        ]
    }

    #[test]
    fn a_background_is_painted_and_shrunk_to_a_thumbnail() {
        let key = (
            choice(Background::Solid(Color::rgb(10, 20, 30))),
            [1920, 1080],
        );
        let image = Thumbnails::render(&key, Path::new("/"), &Decoded::default())
            .expect("a thumbnail of nothing is painted plain");
        assert_eq!(image.size, [480, 270]);
        assert_eq!(rgb(&image, 0), [10, 20, 30]);
    }

    #[test]
    fn an_offered_thumbnail_is_there_the_first_time_it_is_drawn() {
        let mut thumbnails = Thumbnails::new(|| {});
        let choice = choice(Background::Solid(Color::BLACK));
        let image = Pixels {
            size: [2, 2],
            bytes: [0, 0, 0, 255].repeat(4),
        };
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
        let image = Thumbnails::render(&key, Path::new("/"), &Decoded::default())
            .expect("a thumbnail of nothing is painted plain");
        let across = usize::try_from(image.size[0]).expect("the test's numbers fit the type");
        assert!(rgb(&image, 0)[0] < 8);
        assert!(rgb(&image, across - 1)[0] > 240);
    }
}
