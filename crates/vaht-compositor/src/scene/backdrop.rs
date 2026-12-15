//! What the desktop shows beneath everything: the wallpaper, and the
//! pieces of it pseudo-transparent windows show through (00 §4).
//!
//! Each output shows the wallpaper its connector and the workspace shown give
//! it ([`vaht_ipc::Wallpapers`]). An image is decoded once, when the settings
//! name it, and each wallpaper painted for an output the first time it shows
//! there, at its size; both on threads of their own, the results posted to the
//! compositor's [`Mailbox`], so a big picture never holds the compositor up,
//! and what showed before shows until its replacement is there. Paintings are
//! kept, so switching workspaces paints nothing again. A window a rule makes
//! pseudo-transparent gets its own copy of the piece under its content on
//! each output it is over, drawn beneath its surface and over the windows
//! below, so where it is translucent only the wallpaper shows (fluxland's
//! `pseudo_transparency.c`, as a render pass). Each piece is its own buffer: the renderer tracks damage by buffer,
//! so one buffer drawn twice in a frame would confuse it. A piece is copied
//! again only when its window's area or the wallpaper changes.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use smithay::utils::{Logical, Rectangle, Scale};
use vaht_ipc::{WallpaperChoice, WallpaperFit, Wallpapers, WorkspaceNumber};
use vaht_ui::{Pixmap, Wallpaper};

use super::{PanelTexture, SceneItem};
use crate::mailbox::Mailbox;
use crate::window_manager::{Window, WindowId, WindowManager};

/// The wallpaper, and the pieces of it under pseudo-transparent windows.
#[derive(Debug)]
pub(crate) struct Backdrop {
    /// What the settings say.
    settings: Wallpapers,
    /// Where the configuration is, which a relative image path is from.
    config_directory: PathBuf,
    /// Where threads post what they made.
    mailbox: Mailbox,
    /// Each image read, by its path; none for one that could not be.
    images: HashMap<PathBuf, Option<Arc<Wallpaper>>>,
    /// Counts the times the settings were taken, so what a thread was
    /// decoding for earlier settings is not taken for this.
    epoch: u64,
    /// Counts what changes what the paintings should be (settings taken,
    /// an image decoded), so a painting made before is made again.
    version: u64,
    /// How many images the thread reading them has not posted yet.
    loading: usize,
    /// Whether what shows should be looked at again before it is right: the
    /// settings were taken, or an image or painting arrived, and no painting
    /// pass since.
    is_stale: bool,
    /// The paintings being made, by wallpaper and area, and the version each
    /// is made for.
    painting: Vec<(WallpaperChoice, Rectangle<i32, Logical>, u64)>,
    /// Each wallpaper painted for each output it showed on.
    paintings: Vec<Painting>,
    /// Counts paintings, so pieces know when theirs is stale.
    generation: u64,
    /// Each pseudo-transparent window's pieces, one for each output its
    /// content is over.
    pieces: HashMap<WindowId, Vec<Piece>>,
}

/// A wallpaper painted for one output.
#[derive(Debug)]
struct Painting {
    /// Which wallpaper it is.
    choice: WallpaperChoice,
    /// The output's area, in global coordinates.
    area: Rectangle<i32, Logical>,
    /// Whether it is the one its output shows.
    is_shown: bool,
    /// The pixels, `scale` of them to a logical pixel of the area.
    pixels: Pixmap,
    /// The pixels shrunk, for windows that picture the outputs.
    preview: Option<Pixmap>,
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

/// A painted wallpaper's preview.
#[derive(Debug)]
pub(crate) struct PaintedPreview<'backdrop> {
    /// Which wallpaper it is.
    pub(crate) wallpaper: &'backdrop WallpaperChoice,
    /// The size of the output it is for, in its pixels.
    pub(crate) output_pixels: [u32; 2],
    /// The preview.
    pub(crate) pixels: &'backdrop Pixmap,
}

/// A painting a thread made, on its way to the backdrop.
#[derive(Debug)]
pub(crate) struct Painted {
    /// Which wallpaper it is.
    choice: WallpaperChoice,
    /// The output's area, in global coordinates.
    area: Rectangle<i32, Logical>,
    /// The pixels, if there were any to make.
    pixels: Option<Pixmap>,
    /// The pixels shrunk.
    preview: Option<Pixmap>,
    /// How many of the pixels make a logical one.
    scale: f64,
    /// The backdrop's version it was made for.
    version: u64,
}

/// The wallpaper under one pseudo-transparent window on one output.
#[derive(Debug)]
struct Piece {
    /// The output's area, in global coordinates.
    output: Rectangle<i32, Logical>,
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

impl Piece {
    /// Returns a piece of `output`'s wallpaper at `area`, not copied yet.
    fn new(output: Rectangle<i32, Logical>, area: Rectangle<i32, Logical>) -> Self {
        Self {
            output,
            area,
            generation: 0,
            copies: 0,
            texture: PanelTexture::new(),
        }
    }

    /// Copies `area` out of `painting`, unless it holds that already.
    fn copy(&mut self, painting: &Painting, area: Rectangle<i32, Logical>) {
        if self.area == area && self.generation == painting.generation {
            return;
        }
        let within = area.loc - painting.area.loc;
        // Each edge is scaled, so pieces meet as the pixels do.
        let edge =
            |logical: i32| i32::try_from(Backdrop::scaled(logical, painting.scale)).unwrap_or(0);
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
            self.area = area;
            self.generation = painting.generation;
            self.copies += 1;
            self.texture.upload_sized(&copy, area.size, self.copies);
        }
    }
}

impl Backdrop {
    /// Creates the backdrop `settings` describe, reading its images on a
    /// thread, which post them to `mailbox`; a relative image path is from
    /// `config_directory`.
    pub(crate) fn new(settings: &Wallpapers, config_directory: &Path, mailbox: Mailbox) -> Self {
        let mut backdrop = Self {
            settings: settings.clone(),
            config_directory: config_directory.to_owned(),
            mailbox,
            images: HashMap::new(),
            epoch: 0,
            version: 0,
            loading: 0,
            is_stale: false,
            painting: Vec::new(),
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
    pub(crate) fn apply(&mut self, settings: &Wallpapers) {
        self.settings = settings.clone();
        self.version += 1;
        self.read_images();
    }

    /// Has a thread read the images the settings name, and post each as it
    /// is decoded; one that cannot be read is posted as none, with a
    /// warning.
    fn read_images(&mut self) {
        self.epoch += 1;
        let epoch = self.epoch;
        let mut paths: Vec<PathBuf> = self
            .settings
            .choices()
            .filter_map(|(_, choice)| self.image_path(&choice))
            .collect();
        paths.sort();
        paths.dedup();
        self.images.retain(|path, _| paths.contains(path));
        self.loading = paths.len();
        self.is_stale = true;
        if paths.is_empty() {
            return;
        }
        let mailbox = self.mailbox.clone();
        let spawned = std::thread::Builder::new()
            .name("wallpaper".to_owned())
            .spawn(move || {
                for path in paths {
                    let image = Self::load(&path).map(Arc::new);
                    if !mailbox.post("a wallpaper decoded", move |state| {
                        state.backdrop.accept_image(epoch, path, image);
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
            self.loading = 0;
        }
    }

    /// Returns the path of `choice`'s image, if it has one that can be named.
    fn image_path(&self, choice: &WallpaperChoice) -> Option<PathBuf> {
        choice.image_path(&self.config_directory)
    }

    /// Takes the image a thread decoded from `path` for the settings of
    /// `epoch`, or none where it could not.
    fn accept_image(&mut self, epoch: u64, path: PathBuf, image: Option<Arc<Wallpaper>>) {
        if epoch != self.epoch {
            return;
        }
        self.loading = self.loading.saturating_sub(1);
        self.is_stale = true;
        self.version += 1;
        self.images.insert(path, image);
    }

    /// Returns how much is still being read or painted on threads, or
    /// waits to be: what the screen shows is not what it will until then.
    pub(crate) fn pending(&self) -> usize {
        self.loading + self.painting.len() + usize::from(self.is_stale)
    }

    /// Takes a painting a thread made, in place of the one of the same
    /// wallpaper and area.
    pub(crate) fn accept_painting(&mut self, made: Painted) {
        let Painted {
            choice,
            area,
            pixels,
            preview,
            scale,
            version,
        } = made;
        self.painting
            .retain(|(of, within, _)| !(*of == choice && *within == area));
        let Some(pixels) = pixels else {
            return;
        };
        self.generation += 1;
        self.is_stale = true;
        let mut texture = PanelTexture::new();
        texture.upload_sized(&pixels, area.size, self.generation);
        let kept = self
            .paintings
            .iter()
            .position(|kept| kept.choice == choice && kept.area == area);
        let painting = Painting {
            choice,
            area,
            is_shown: kept.is_some_and(|index| self.paintings[index].is_shown),
            pixels,
            preview,
            scale,
            generation: self.generation,
            version,
            texture,
        };
        match kept {
            Some(index) => self.paintings[index] = painting,
            None => self.paintings.push(painting),
        }
    }

    /// Paints for each of `outputs`, by connector and area, the wallpaper it
    /// shows now if that is not painted already, and copies the pieces the
    /// pseudo-transparent windows `window_manager` shows need.
    pub(crate) fn prepare(
        &mut self,
        outputs: &[(String, Rectangle<i32, Logical>)],
        window_manager: &WindowManager,
        scale: f64,
    ) {
        let workspace = WorkspaceNumber::new(window_manager.current_workspace().number());
        self.paint(outputs, workspace, scale);
        self.pieces.retain(|window, _| {
            window_manager
                .window(*window)
                .is_some_and(Window::is_pseudo_transparent)
        });
        for window in window_manager.shown_top_down() {
            if !window.is_pseudo_transparent() || !window.shows_content() {
                continue;
            }
            self.cut_pieces(window);
        }
    }

    /// Shows on each of `outputs` the painting of its wallpaper on
    /// `workspace`, having threads make those missing or made before what
    /// they show changed, and drops the paintings of outputs gone or changed
    /// and of wallpapers no longer named.
    #[expect(
        clippy::float_cmp,
        reason = "a scale that is what it was, exactly, paints the same"
    )]
    fn paint(
        &mut self,
        outputs: &[(String, Rectangle<i32, Logical>)],
        workspace: WorkspaceNumber,
        scale: f64,
    ) {
        let is_there =
            |area: &Rectangle<i32, Logical>| outputs.iter().any(|(_, output)| output == area);
        let named: Vec<WallpaperChoice> =
            self.settings.choices().map(|(_, choice)| choice).collect();
        self.paintings.retain(|painting| {
            is_there(&painting.area)
                && painting.scale == scale
                && (painting.is_shown || named.contains(&painting.choice))
        });
        self.painting.retain(|(_, area, _)| is_there(area));
        self.is_stale = false;
        for (index, (connector, area)) in outputs.iter().enumerate() {
            // Outputs mirroring one another share the first one's.
            if outputs[..index].iter().any(|(_, other)| other == area) {
                continue;
            }
            let (_, choice) = self.settings.shown_on(connector, Some(workspace));
            self.show(*area, &choice);
            self.request_painting(*area, &choice, scale);
        }
    }

    /// Shows the painting of `choice` on the output covering `area`, if
    /// there is one; otherwise what it shows stays.
    fn show(&mut self, area: Rectangle<i32, Logical>, choice: &WallpaperChoice) {
        if !self
            .paintings
            .iter()
            .any(|painting| painting.area == area && painting.choice == *choice)
        {
            return;
        }
        for painting in &mut self.paintings {
            if painting.area == area {
                painting.is_shown = painting.choice == *choice;
            }
        }
    }

    /// Has a thread paint `choice` for the output covering `area`, unless it
    /// is painted or being painted, or its image is still being read.
    fn request_painting(
        &mut self,
        area: Rectangle<i32, Logical>,
        choice: &WallpaperChoice,
        scale: f64,
    ) {
        let version = self.version;
        let is_made = self.paintings.iter().any(|painting| {
            painting.choice == *choice && painting.area == area && painting.version == version
        });
        let is_being_made = self
            .painting
            .iter()
            .any(|(of, within, at)| of == choice && *within == area && *at == version);
        if is_made || is_being_made {
            return;
        }
        let image = match self.image_path(choice) {
            Some(path) => match self.images.get(&path) {
                Some(image) => image.clone(),
                None => return,
            },
            None => None,
        };
        self.painting
            .retain(|(of, within, _)| !(of == choice && *within == area));
        self.painting.push((choice.clone(), area, version));
        let size = vaht_ui::Size::new(
            Self::scaled(area.size.w, scale),
            Self::scaled(area.size.h, scale),
        );
        let mailbox = self.mailbox.clone();
        let painted = choice.clone();
        let spawned = std::thread::Builder::new()
            .name("wallpaper".to_owned())
            .spawn(move || {
                let pixels = match &image {
                    Some(image) => image.paint(size, painted.fit, painted.background),
                    None => Wallpaper::paint_background(painted.background, size),
                };
                let preview = pixels.as_ref().and_then(Wallpaper::preview);
                mailbox.post("a wallpaper painted", move |state| {
                    state.backdrop.accept_painting(Painted {
                        choice: painted,
                        area,
                        pixels,
                        preview,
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
                .retain(|(of, within, _)| !(of == choice && *within == area));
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

    /// Copies the wallpaper under `window`'s content, a piece from each
    /// output it is over, keeping the pieces that are up to date.
    fn cut_pieces(&mut self, window: &Window) {
        let content = window.content_area();
        let mut old = self.pieces.remove(&window.id()).unwrap_or_default();
        let pieces: Vec<Piece> = Self::shown_in(&self.paintings)
            .filter_map(|painting| {
                let area = painting.area.intersection(content)?;
                let mut piece = old
                    .iter()
                    .position(|piece| piece.output == painting.area)
                    .map_or_else(
                        || Piece::new(painting.area, area),
                        |index| old.swap_remove(index),
                    );
                piece.copy(painting, area);
                Some(piece)
            })
            .collect();
        if !pieces.is_empty() {
            self.pieces.insert(window.id(), pieces);
        }
    }

    /// Returns the previews of the wallpapers painted for `outputs`, by
    /// their areas and scales, as they would be painted now.
    ///
    /// One centered or tiled looks different painted at another scale than
    /// the output's, so such a painting is left out.
    pub(crate) fn previews(
        &self,
        outputs: &[(Rectangle<i32, Logical>, f64)],
    ) -> Vec<PaintedPreview<'_>> {
        let mut previews: Vec<PaintedPreview<'_>> = Vec::new();
        for (area, scale) in outputs {
            let output_pixels = [area.size.w, area.size.h].map(|side| Self::scaled(side, *scale));
            for painting in &self.paintings {
                #[expect(
                    clippy::float_cmp,
                    reason = "a scale that is the same, exactly, paints the same"
                )]
                let is_alike = painting.scale == *scale
                    || !matches!(
                        painting.choice.fit,
                        WallpaperFit::Center | WallpaperFit::Tile
                    );
                let is_wanted = painting.area == *area
                    && painting.version == self.version
                    && is_alike
                    && !previews.iter().any(|known| {
                        known.wallpaper == &painting.choice && known.output_pixels == output_pixels
                    });
                if let Some(pixels) = painting.preview.as_ref().filter(|_| is_wanted) {
                    previews.push(PaintedPreview {
                        wallpaper: &painting.choice,
                        output_pixels,
                        pixels,
                    });
                }
            }
        }
        previews
    }

    /// Returns the elements that draw the wallpaper on each output.
    pub(crate) fn render_elements(&self, scale: Scale<f64>) -> Vec<SceneItem> {
        Self::shown_in(&self.paintings)
            .filter_map(|painting| painting.texture.item(painting.area.loc, scale, 1.0))
            .collect()
    }

    /// Returns those of `paintings` their outputs show.
    fn shown_in(paintings: &[Painting]) -> impl Iterator<Item = &Painting> {
        paintings.iter().filter(|painting| painting.is_shown)
    }

    /// Returns the elements that draw the wallpaper under `window`, if it
    /// is pseudo-transparent and the wallpaper is painted.
    pub(crate) fn piece_elements(
        &self,
        window: WindowId,
        scale: Scale<f64>,
    ) -> impl Iterator<Item = SceneItem> {
        self.pieces
            .get(&window)
            .into_iter()
            .flatten()
            .filter_map(move |piece| piece.texture.item(piece.area.loc, scale, 1.0))
    }

    /// Reads the image at `path`; none, with a warning, if it cannot be read.
    fn load(path: &Path) -> Option<Wallpaper> {
        match Wallpaper::load(path) {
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
