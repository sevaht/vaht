//! What the desktop shows beneath everything: the wallpaper, and the
//! pieces of it pseudo-transparent windows show through (00 §4).
//!
//! The image is decoded once, when the settings name it, and painted once
//! for each output, at its size ([`vaht_ui::Wallpaper`]); both on threads
//! of their own, the results posted to the compositor's [`Mailbox`], so a
//! big picture never holds the compositor up, and what showed before shows
//! until its replacement is there. A workspace may
//! show an image of its own in place of it; each image is painted for an
//! output the first time it shows there, and kept, so switching
//! workspaces paints nothing again. A window a rule makes
//! pseudo-transparent gets its own copy of the piece under its content,
//! drawn beneath its surface and over the windows below, so where it is
//! translucent only the wallpaper shows (fluxland's `pseudo_transparency.c`,
//! as a render pass). Each piece is its own buffer: the renderer tracks
//! damage by buffer, so one buffer drawn twice in a frame would confuse it.
//! A piece is copied again only when its window's area or the wallpaper
//! changes.

use std::collections::{BTreeMap, HashMap};
use std::num::NonZeroUsize;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use smithay::backend::renderer::{ImportMem, Renderer};
use smithay::utils::{Logical, Rectangle, Scale};
use vaht_ui::{Color, Pixmap, Wallpaper};

use super::{PanelTexture, SceneElement};
use crate::config::WallpaperSettings;
use crate::mailbox::Mailbox;
use crate::window_manager::{Window, WindowId, WindowManager};

/// The wallpaper, and the pieces of it under pseudo-transparent windows.
#[derive(Debug)]
pub(crate) struct Backdrop {
    /// What the settings say.
    settings: WallpaperSettings,
    /// Where the configuration is, which a relative image path is from.
    config_directory: PathBuf,
    /// Where threads post what they made.
    mailbox: Mailbox,
    /// The decoded image; none without one, or if it could not be read,
    /// or before it is.
    image: Option<Arc<Wallpaper>>,
    /// The decoded images of workspaces with their own, by number; one
    /// that could not be read is left out, so its workspace shows `image`.
    workspace_images: BTreeMap<NonZeroUsize, Arc<Wallpaper>>,
    /// Counts the times the settings were taken, so what a thread was
    /// decoding for earlier settings is not taken for this.
    epoch: u64,
    /// Counts what changes what the paintings should be (settings taken,
    /// an image decoded), so a painting made before is made again.
    version: u64,
    /// How many images the thread reading them has not posted yet.
    loading: usize,
    /// Whether what shows should be painted again before it is right: the
    /// settings were taken, or an image arrived, and no painting pass
    /// since.
    is_stale: bool,
    /// The paintings being made, by image and area, and the version each
    /// is made for.
    painting: Vec<(Option<NonZeroUsize>, Rectangle<i32, Logical>, u64)>,
    /// The workspace whose own image shows now; none while `image` does.
    shown: Option<NonZeroUsize>,
    /// Each image painted for each output it showed on.
    paintings: Vec<Painting>,
    /// Counts paintings, so pieces know when theirs is stale.
    generation: u64,
    /// Each pseudo-transparent window's piece.
    pieces: HashMap<WindowId, Piece>,
}

/// The wallpaper painted for one output.
#[derive(Debug)]
struct Painting {
    /// The workspace whose own image it is; none for `image`.
    image: Option<NonZeroUsize>,
    /// The output's area, in global coordinates.
    area: Rectangle<i32, Logical>,
    /// The pixels, `scale` of them to a logical pixel of the area.
    pixels: Pixmap,
    /// How many of the pixels make a logical one: the screens' scale, so the
    /// wallpaper is shown at the resolution of the screen.
    scale: f64,
    /// Which painting it is, counting every one.
    generation: u64,
    /// The backdrop's version it was made for.
    version: u64,
    /// The pixels, as the renderer takes them.
    texture: PanelTexture,
}

/// A painting a thread made, on its way to the backdrop.
#[derive(Debug)]
pub(crate) struct Painted {
    /// The workspace whose own image it is; none for `image`.
    image: Option<NonZeroUsize>,
    /// The output's area, in global coordinates.
    area: Rectangle<i32, Logical>,
    /// The pixels, if there were any to make.
    pixels: Option<Pixmap>,
    /// How many of the pixels make a logical one.
    scale: f64,
    /// The backdrop's version it was made for.
    version: u64,
}

/// The wallpaper under one pseudo-transparent window.
#[derive(Debug)]
struct Piece {
    /// Where it is, in global coordinates: the window's content, within
    /// the output.
    area: Rectangle<i32, Logical>,
    /// The painting it was copied from.
    generation: u64,
    /// Counts copies, so its texture uploads each new one.
    copies: u64,
    /// The pixels, as the renderer takes them.
    texture: PanelTexture,
}

impl Backdrop {
    /// What shows where the wallpaper does not reach, or there is none:
    /// the renderer's own clear color.
    const BACKGROUND: Color = Color::rgb(0x1a, 0x1a, 0x1a);

    /// Creates the backdrop `settings` describe, reading its images on a
    /// thread, which post them to `mailbox`; a relative image path is from
    /// `config_directory`.
    pub(crate) fn new(
        settings: &WallpaperSettings,
        config_directory: &Path,
        mailbox: Mailbox,
    ) -> Self {
        let mut backdrop = Self {
            settings: settings.clone(),
            config_directory: config_directory.to_owned(),
            mailbox,
            image: None,
            workspace_images: BTreeMap::new(),
            epoch: 0,
            version: 0,
            loading: 0,
            is_stale: false,
            painting: Vec::new(),
            shown: None,
            paintings: Vec::new(),
            generation: 0,
            pieces: HashMap::new(),
        };
        backdrop.read_images();
        backdrop
    }

    /// Takes `settings`, reading the images again: a reload is how a
    /// changed image file is seen. What showed shows until the new
    /// paintings are made.
    pub(crate) fn apply(&mut self, settings: &WallpaperSettings) {
        self.settings = settings.clone();
        let named: Vec<NonZeroUsize> = settings
            .workspace_image_paths(&self.config_directory)
            .map(|(workspace, _)| workspace)
            .collect();
        self.workspace_images
            .retain(|workspace, _| named.contains(workspace));
        self.version += 1;
        self.read_images();
    }

    /// Has a thread read the images the settings name, and post each as it
    /// is decoded; one that cannot be read is posted as none, with a
    /// warning.
    fn read_images(&mut self) {
        self.epoch += 1;
        let epoch = self.epoch;
        let mut jobs: Vec<(Option<NonZeroUsize>, Option<PathBuf>)> =
            vec![(None, self.settings.image_path(&self.config_directory))];
        jobs.extend(
            self.settings
                .workspace_image_paths(&self.config_directory)
                .map(|(workspace, path)| (Some(workspace), path)),
        );
        self.loading = jobs.len();
        self.is_stale = true;
        let mailbox = self.mailbox.clone();
        let spawned = std::thread::Builder::new()
            .name("wallpaper".to_owned())
            .spawn(move || {
                for (slot, path) in jobs {
                    let image = Self::load(path).map(Arc::new);
                    if !mailbox.post("a wallpaper decoded", move |state| {
                        state.backdrop.accept_image(epoch, slot, image);
                        state.schedule_render();
                    }) {
                        return;
                    }
                }
            });
        if let Err(error) = spawned {
            tracing::warn!(
                error = &error as &dyn std::error::Error,
                "the wallpaper could not be read"
            );
        }
    }

    /// Takes the image a thread decoded for the settings of `epoch`, for
    /// `slot` (a workspace's own, or none for the settings' image), or none
    /// where there is not one.
    fn accept_image(
        &mut self,
        epoch: u64,
        slot: Option<NonZeroUsize>,
        image: Option<Arc<Wallpaper>>,
    ) {
        if epoch != self.epoch {
            return;
        }
        self.loading = self.loading.saturating_sub(1);
        self.is_stale = true;
        match (slot, image) {
            (None, image) => self.image = image,
            (Some(workspace), Some(image)) => {
                self.workspace_images.insert(workspace, image);
            }
            (Some(workspace), None) => {
                self.workspace_images.remove(&workspace);
            }
        }
        self.version += 1;
        // What no image is for goes at once.
        self.paintings.retain(|painting| match painting.image {
            None => self.image.is_some(),
            Some(workspace) => self.workspace_images.contains_key(&workspace),
        });
    }

    /// Returns how much is still being read or painted on threads, or
    /// waits to be: what the screen shows is not what it will until then.
    pub(crate) fn pending(&self) -> usize {
        self.loading + self.painting.len() + usize::from(self.is_stale)
    }

    /// Takes a painting a thread made, in place of the one of the same image
    /// and area.
    pub(crate) fn accept_painting(&mut self, made: Painted) {
        let Painted {
            image,
            area,
            pixels,
            scale,
            version,
        } = made;
        self.painting
            .retain(|(of, within, _)| !(*of == image && *within == area));
        let Some(pixels) = pixels else {
            return;
        };
        self.generation += 1;
        let mut texture = PanelTexture::new();
        texture.upload_sized(&pixels, area.size, self.generation);
        let painting = Painting {
            image,
            area,
            pixels,
            scale,
            generation: self.generation,
            version,
            texture,
        };
        match self
            .paintings
            .iter_mut()
            .find(|kept| kept.image == image && kept.area == area)
        {
            Some(kept) => *kept = painting,
            None => self.paintings.push(painting),
        }
    }

    /// Paints the wallpaper for each output covering one of `outputs`
    /// that is not painted for already, and copies the pieces the
    /// pseudo-transparent windows `window_manager` shows need.
    pub(crate) fn prepare(
        &mut self,
        outputs: &[Rectangle<i32, Logical>],
        window_manager: &WindowManager,
        scale: f64,
    ) {
        let current = window_manager.current_workspace().number();
        self.shown = self
            .workspace_images
            .contains_key(&current)
            .then_some(current);
        self.paint(outputs, scale);
        self.pieces.retain(|window, _| {
            window_manager
                .window(*window)
                .is_some_and(Window::is_pseudo_transparent)
        });
        for window in window_manager.shown_top_down() {
            if !window.is_pseudo_transparent() || !window.shows_content() {
                continue;
            }
            self.cut_piece(window);
        }
    }

    /// Has threads paint the image shown for each of `outputs` not painted
    /// for (or painted before what shows changed), and drops the paintings
    /// of outputs gone or changed.
    #[expect(
        clippy::float_cmp,
        reason = "a scale that is what it was, exactly, paints the same"
    )]
    fn paint(&mut self, outputs: &[Rectangle<i32, Logical>], scale: f64) {
        self.paintings
            .retain(|painting| outputs.contains(&painting.area) && painting.scale == scale);
        self.painting.retain(|(_, area, _)| outputs.contains(area));
        let shown = self.shown;
        self.is_stale = false;
        let image = match shown {
            Some(workspace) => self.workspace_images.get(&workspace),
            None => self.image.as_ref(),
        };
        let Some(image) = image else {
            return;
        };
        for output in outputs {
            if self.paintings.iter().any(|painting| {
                painting.image == shown
                    && painting.area == *output
                    && painting.version == self.version
            }) || self.painting.iter().any(|(of, area, version)| {
                *of == shown && area == output && *version == self.version
            }) {
                continue;
            }
            self.painting
                .retain(|(of, area, _)| !(*of == shown && area == output));
            self.painting.push((shown, *output, self.version));
            let size = vaht_ui::Size::new(
                Self::scaled(output.size.w, scale),
                Self::scaled(output.size.h, scale),
            );
            let (image, fit, area, version) =
                (Arc::clone(image), self.settings.fit, *output, self.version);
            let mailbox = self.mailbox.clone();
            let spawned = std::thread::Builder::new()
                .name("wallpaper".to_owned())
                .spawn(move || {
                    let pixels = image.paint(size, fit, Self::BACKGROUND);
                    mailbox.post("a wallpaper painted", move |state| {
                        state.backdrop.accept_painting(Painted {
                            image: shown,
                            area,
                            pixels,
                            scale,
                            version,
                        });
                        state.schedule_render();
                    });
                });
            if let Err(error) = spawned {
                tracing::warn!(
                    error = &error as &dyn std::error::Error,
                    "the wallpaper could not be painted"
                );
                self.painting
                    .retain(|(of, area, _)| !(*of == shown && area == output));
            }
        }
    }

    /// Returns `logical` pixels as `scale` times as many, rounded.
    fn scaled(logical: i32, scale: f64) -> u32 {
        #[expect(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            reason = "an output is far below u32::MAX pixels across"
        )]
        let pixels = (f64::from(logical) * scale).round().max(0.0) as u32;
        pixels
    }

    /// Copies the piece of wallpaper under `window`'s content, from the
    /// output showing most of it, unless its piece is up to date.
    fn cut_piece(&mut self, window: &Window) {
        let content = window.content_area();
        let under = Self::shown_in(&self.paintings, self.shown)
            .filter_map(|painting| Some((painting, painting.area.intersection(content)?)))
            .max_by_key(|(_, area)| area.size.w * area.size.h);
        let Some((painting, area)) = under else {
            self.pieces.remove(&window.id());
            return;
        };
        let piece = self.pieces.entry(window.id()).or_insert_with(|| Piece {
            area,
            generation: 0,
            copies: 0,
            texture: PanelTexture::new(),
        });
        if piece.area == area && piece.generation == painting.generation {
            return;
        }
        let within = area.loc - painting.area.loc;
        // Each edge is scaled, so pieces meet as the pixels do.
        let edge = |logical: i32| i32::try_from(Self::scaled(logical, painting.scale)).unwrap_or(0);
        let (left, top) = (edge(within.x), edge(within.y));
        let (right, bottom) = (edge(within.x + area.size.w), edge(within.y + area.size.h));
        let Some(rect) = tiny_skia::IntRect::from_xywh(
            left,
            top,
            u32::try_from(right - left).unwrap_or(0),
            u32::try_from(bottom - top).unwrap_or(0),
        ) else {
            return;
        };
        if let Some(copy) = painting.pixels.clone_rect(rect) {
            piece.area = area;
            piece.generation = painting.generation;
            piece.copies += 1;
            piece.texture.upload_sized(&copy, area.size, piece.copies);
        }
    }

    /// Returns the elements that draw the wallpaper on each output; none
    /// without one.
    pub(crate) fn render_elements<R>(
        &self,
        renderer: &mut R,
        scale: Scale<f64>,
    ) -> Vec<SceneElement<R>>
    where
        R: Renderer + ImportMem,
        R::TextureId: Send + Clone + 'static,
    {
        Self::shown_in(&self.paintings, self.shown)
            .filter_map(|painting| {
                painting
                    .texture
                    .render_element(renderer, painting.area.loc, scale, 1.0)
            })
            .collect()
    }

    /// Returns those of `paintings` of the image `shown` (a workspace's
    /// own, or none for the settings' image).
    fn shown_in(
        paintings: &[Painting],
        shown: Option<NonZeroUsize>,
    ) -> impl Iterator<Item = &Painting> {
        paintings
            .iter()
            .filter(move |painting| painting.image == shown)
    }

    /// Returns the element that draws the wallpaper under `window`, if it
    /// is pseudo-transparent and there is a wallpaper.
    pub(crate) fn piece_element<R>(
        &self,
        window: WindowId,
        renderer: &mut R,
        scale: Scale<f64>,
    ) -> Option<SceneElement<R>>
    where
        R: Renderer + ImportMem,
        R::TextureId: Send + Clone + 'static,
    {
        let piece = self.pieces.get(&window)?;
        piece
            .texture
            .render_element(renderer, piece.area.loc, scale, 1.0)
    }

    /// Reads the image at `path`; none without a path, or, with a warning,
    /// if it cannot be read.
    fn load(path: Option<PathBuf>) -> Option<Wallpaper> {
        let path = path?;
        match Wallpaper::load(&path) {
            Ok(image) => Some(image),
            Err(error) => {
                tracing::warn!(
                    error = &error as &dyn std::error::Error,
                    path = %path.display(),
                    "a wallpaper image could not be read"
                );
                None
            }
        }
    }
}
