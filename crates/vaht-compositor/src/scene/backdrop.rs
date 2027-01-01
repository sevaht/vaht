//! What the desktop shows beneath everything: the wallpaper, and the
//! pieces of it pseudo-transparent windows show through (00 §4).
//!
//! Each output shows the wallpaper its connector and the workspace shown give
//! it ([`vaht_ipc::Wallpapers`]). An image is decoded when the settings name
//! it, let go once painted, and decoded again if an output needs another
//! painting of it. Each wallpaper is painted for an output the first time it
//! shows there, at its size; both on threads of their own, the results
//! posted to the compositor's [`Mailbox`], so a big picture never holds the
//! compositor up, and what showed before shows until its replacement is
//! there. Paintings are kept, so switching workspaces paints nothing again. A window a rule makes
//! pseudo-transparent shows the piece of the wallpaper under its content on
//! each output it is over, drawn beneath its surface and over the windows
//! below, so where it is translucent only the wallpaper shows (fluxland's
//! `pseudo_transparency.c`, as a render pass). A piece is a region of the
//! wallpaper's own texture under an id of its own ([`super::RegionElement`]),
//! so moving the window copies nothing: it only draws another region.
//!
//! Each output's wallpaper is painted at that output's scale, so a screen
//! of a low scale beside one of a high scale draws no more pixels than it
//! shows, and the painting is made ready for the renderer on the thread
//! that paints it. A wallpaper of one color is no picture: it is drawn as the
//! color.

use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::SystemTime;

use smithay::backend::renderer::element::Id;
use smithay::backend::renderer::element::solid::SolidColorBuffer;
use smithay::utils::{Buffer, Logical, Rectangle, Scale, Size};
use vaht_ipc::{
    Background, DisplayNames, Scoped, WallpaperChoice, WallpaperFit, Wallpapers, WorkspaceNumber,
};
use vaht_ui::{Color, Pixmap, Wallpaper};

use super::{ImageBytes, PanelTexture, SceneItem};
use crate::mailbox::Mailbox;
use crate::window_manager::{Window, WindowId, WindowManager};

/// What a file was when it was read.
///
/// It is read again only when it is not the same: its modification time and
/// length.
#[derive(Debug, Clone, PartialEq, Eq)]
struct FileStamp {
    /// When it was last changed, if the system says.
    modified: Option<SystemTime>,
    /// How many bytes it has.
    length: u64,
}

impl FileStamp {
    /// Returns what the file at `path` is now; none if it cannot be looked
    /// at.
    fn of(path: &Path) -> Option<Self> {
        let metadata = std::fs::metadata(path).ok()?;
        Some(Self {
            modified: metadata.modified().ok(),
            length: metadata.len(),
        })
    }
}

/// An image file read, and what the file was then.
#[derive(Debug)]
struct ReadImage {
    /// The file as it was when read; none if it could not be looked at.
    stamp: Option<FileStamp>,
    /// The image itself.
    image: DecodedImage,
}

/// A wallpaper's image, which is let go once every output is painted: decoded
/// it takes far more memory than the paintings that show.
#[derive(Debug)]
enum DecodedImage {
    /// It is there to be painted.
    Held(Arc<Wallpaper>),
    /// It could not be read.
    Unreadable,
    /// It was let go, and is read again when a painting is missing.
    Released,
    /// A thread reads it again.
    ReadingAgain,
}

impl ReadImage {
    /// Returns whether it is to be read for a file that is now as `stamp` says.
    fn is_other_than(&self, stamp: Option<&FileStamp>) -> bool {
        self.stamp.as_ref() != stamp || self.is_being_read_again()
    }

    /// Returns whether a thread reads it again.
    const fn is_being_read_again(&self) -> bool {
        matches!(self.image, DecodedImage::ReadingAgain)
    }
}

/// The wallpaper, and the pieces of it under pseudo-transparent windows.
#[derive(Debug)]
pub(crate) struct Backdrop {
    /// What the settings say.
    settings: Wallpapers,
    /// What the displays connected are called, which the wallpapers may name.
    displays: DisplayNames,
    /// Where the configuration is, which a relative image path is from.
    config_directory: PathBuf,
    /// Where threads post what they made.
    mailbox: Mailbox,
    /// Each image read, by its path; none for one that could not be.
    images: HashMap<PathBuf, ReadImage>,
    /// Counts the times the settings were taken.
    ///
    /// What a thread was decoding for earlier settings is then not taken for
    /// this.
    epoch: u64,
    /// Counts what changes what the paintings should be (settings taken, an
    /// image decoded).
    ///
    /// A painting made before is then made again.
    version: u64,
    /// How many images the thread reading them has not posted yet.
    loading: usize,
    /// Whether what shows should be looked at again before it is right.
    ///
    /// The settings were taken, or an image or painting arrived, and no
    /// painting pass since.
    is_stale: bool,
    /// The paintings being made, by wallpaper and area, and the version each
    /// is made for.
    painting: Vec<(WallpaperChoice, Rectangle<i32, Logical>, u64)>,
    /// Each wallpaper painted for each output it showed on.
    paintings: Vec<Painting>,
    /// Counts paintings, so the renderer takes each new one.
    generation: u64,
    /// Each pseudo-transparent window's pieces, one for each output its
    /// content is over.
    pieces: BTreeMap<WindowId, Vec<Piece>>,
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
    /// How many of the output's pixels it covers.
    pixels: Size<i32, Buffer>,
    /// The pixels shrunk, for windows that picture the outputs.
    preview: Option<Pixmap>,
    /// How many of the pixels make a logical one.
    ///
    /// It is its output's scale, so the wallpaper is shown at the resolution
    /// of that screen.
    scale: f64,
    /// The backdrop's version it was made for.
    version: u64,
    /// What draws it.
    look: PaintingLook,
}

/// What draws a painting.
#[derive(Debug)]
enum PaintingLook {
    /// Its one color.
    Color {
        /// The color.
        buffer: SolidColorBuffer,
        /// Which painting it is, so that its pieces are drawn again with it.
        generation: u64,
    },
    /// Its pixels, as the renderer takes them.
    Pixels(PanelTexture),
}

impl PaintingLook {
    /// Returns what draws `made` over an area of `size`, as the `generation`th
    /// painting.
    fn new(made: PaintedLook, size: Size<i32, Logical>, generation: u64) -> Self {
        match made {
            PaintedLook::Color(color) => Self::Color {
                buffer: SolidColorBuffer::new(size, SceneItem::solid_color(color)),
                generation,
            },
            PaintedLook::Pixels(pixels) => {
                let mut texture = PanelTexture::new();
                texture.upload_bytes(pixels, size, generation);
                Self::Pixels(texture)
            }
        }
    }
}

/// What a thread painted.
#[derive(Debug)]
enum PaintedLook {
    /// One color.
    Color(Color),
    /// A picture's pixels, as the renderer takes them.
    Pixels(ImageBytes),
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
    /// How many of the output's pixels it covers.
    pixels: Size<i32, Buffer>,
    /// What it looks like, if there was anything to paint.
    look: Option<PaintedLook>,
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
    /// The part of the output's painting it shows, in the painting's pixels.
    source: Rectangle<f64, Logical>,
    /// What the renderer knows it by.
    id: Id,
}

impl Piece {
    /// Returns a piece of `output`'s wallpaper, not placed yet.
    fn new(output: Rectangle<i32, Logical>) -> Self {
        Self {
            output,
            area: Rectangle::default(),
            source: Rectangle::default(),
            id: Id::new(),
        }
    }

    /// Shows `area` of `painting`.
    fn place(&mut self, painting: &Painting, area: Rectangle<i32, Logical>) {
        self.area = area;
        self.source = Backdrop::source_of(painting, area);
    }
}

impl Backdrop {
    /// Creates the backdrop `settings` describe, reading its images on a
    /// thread, which post them to `mailbox`.
    ///
    /// A relative image path is from `config_directory`.
    pub(crate) fn new(settings: &Wallpapers, config_directory: &Path, mailbox: Mailbox) -> Self {
        let mut backdrop = Self {
            settings: settings.clone(),
            displays: DisplayNames::default(),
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
            pieces: BTreeMap::new(),
        };
        backdrop.read_images();
        backdrop
    }

    /// Takes `settings`, reading again the images that are not the files they
    /// were.
    ///
    /// A reload is how a changed image file is seen, and one that is the same
    /// costs nothing, nor do settings that are. What showed shows until the new
    /// paintings are made.
    pub(crate) fn apply(&mut self, settings: &Wallpapers) {
        if *settings != self.settings {
            self.settings = settings.clone();
            self.version += 1;
        }
        self.read_images();
    }

    /// Notes that the displays connected are `displays`.
    pub(crate) fn show_on(&mut self, displays: DisplayNames) {
        self.displays = displays;
    }

    /// Has a thread read the images the settings name that are not read yet.
    ///
    /// An image read before its file changed is read again. Each is posted as
    /// it is decoded; one that cannot be read is posted as none, with a
    /// warning.
    fn read_images(&mut self) {
        self.epoch += 1;
        let mut paths: Vec<PathBuf> = self
            .settings
            .choices()
            .into_iter()
            .filter_map(|made| self.image_path(&made.choice))
            .collect();
        paths.sort();
        paths.dedup();
        self.images.retain(|path, _| paths.contains(path));
        let stale: Vec<(PathBuf, Option<FileStamp>)> = paths
            .into_iter()
            .map(|path| {
                let stamp = FileStamp::of(&path);
                (path, stamp)
            })
            .filter(|(path, stamp)| {
                self.images
                    .get(path)
                    .is_none_or(|read| read.is_other_than(stamp.as_ref()))
            })
            .collect();
        self.loading = stale.len();
        self.is_stale = true;
        if stale.is_empty() {
            return;
        }
        self.read(stale);
    }

    /// Has a thread read the image files `wanted`, of the stamps they have now.
    fn read(&mut self, wanted: Vec<(PathBuf, Option<FileStamp>)>) {
        let epoch = self.epoch;
        let mailbox = self.mailbox.clone();
        let spawned = std::thread::Builder::new()
            .name("wallpaper".to_owned())
            .spawn(move || {
                for (path, stamp) in wanted {
                    let image = Self::load(&path).map_or(DecodedImage::Unreadable, |image| {
                        DecodedImage::Held(Arc::new(image))
                    });
                    let read = ReadImage { stamp, image };
                    if !mailbox.post("a wallpaper decoded", move |state| {
                        state.backdrop.accept_image(epoch, path, read);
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
    fn accept_image(&mut self, epoch: u64, path: PathBuf, read: ReadImage) {
        if epoch != self.epoch {
            return;
        }
        let stamp = read.stamp.clone();
        let is_unreadable = matches!(read.image, DecodedImage::Unreadable);
        self.loading = self.loading.saturating_sub(1);
        self.is_stale = true;
        // The paintings made of it before stay as long as it is the same
        // picture, or gone.
        let is_kept = self.images.insert(path, read).is_some_and(|before| {
            before.is_being_read_again() && (is_unreadable || before.stamp == stamp)
        });
        if !is_kept {
            self.version += 1;
        }
    }

    /// Lets go of the decoded images, once nothing is left to paint.
    fn release_images(&mut self) {
        if self.loading > 0 || !self.painting.is_empty() {
            return;
        }
        for read in self.images.values_mut() {
            if let DecodedImage::Held(_) = read.image {
                read.image = DecodedImage::Released;
            }
        }
    }

    /// Returns how much is still being read or painted on threads, or waits to
    /// be.
    ///
    /// What the screen shows is not what it will until then.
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
            look,
            preview,
            scale,
            version,
        } = made;
        self.painting
            .retain(|(of, within, _)| !(*of == choice && *within == area));
        let Some(look) = look else {
            return;
        };
        self.generation += 1;
        self.is_stale = true;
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
            version,
            look: PaintingLook::new(look, area.size, self.generation),
        };
        match kept {
            Some(index) => self.paintings[index] = painting,
            None => self.paintings.push(painting),
        }
    }

    /// Paints each output's wallpaper if it is not painted already, and places
    /// the pieces windows need.
    ///
    /// `outputs` gives each by connector, area and scale. The pieces are for
    /// the pseudo-transparent windows `window_manager` shows.
    pub(crate) fn prepare(
        &mut self,
        outputs: &[(String, Rectangle<i32, Logical>, f64)],
        window_manager: &WindowManager,
    ) {
        let workspace = WorkspaceNumber::new(window_manager.current_workspace().number());
        self.paint(outputs, workspace);
        self.pieces.retain(|window, _| {
            window_manager
                .window(*window)
                .is_some_and(Window::is_pseudo_transparent)
        });
        for window in window_manager.shown_top_down() {
            if !window.is_pseudo_transparent() || !window.shows_content() {
                continue;
            }
            self.place_pieces(window);
        }
    }

    /// Shows on each of `outputs` the painting of its wallpaper on `workspace`.
    ///
    /// Threads make those missing or made before what they show changed.
    /// Paintings of outputs gone or changed, and of wallpapers no longer named,
    /// are dropped.
    fn paint(
        &mut self,
        outputs: &[(String, Rectangle<i32, Logical>, f64)],
        workspace: WorkspaceNumber,
    ) {
        // The scale of the output covering `area`, if one does.
        let scale_at = |area: &Rectangle<i32, Logical>| {
            outputs
                .iter()
                .find(|(_, output, _)| output == area)
                .map(|(_, _, scale)| *scale)
        };
        let named: Vec<WallpaperChoice> = self
            .settings
            .choices()
            .into_iter()
            .map(|made| made.choice)
            .collect();
        self.rehome_paintings(outputs, workspace);
        self.paintings.retain(|painting| {
            scale_at(&painting.area) == Some(painting.scale)
                && (painting.is_shown || named.contains(&painting.choice))
        });
        self.painting
            .retain(|(_, area, _)| scale_at(area).is_some());
        self.is_stale = false;
        for (index, (connector, area, _)) in outputs.iter().enumerate() {
            // Outputs mirroring one another share the first one's.
            if outputs[..index].iter().any(|(_, other, _)| other == area) {
                continue;
            }
            let choice = self
                .settings
                .shown_on(connector, Some(workspace), &self.displays)
                .choice;
            let scale = scale_at(area).unwrap_or(1.0);
            self.show(*area, &choice);
            self.request_painting(*area, &choice, scale);
        }
        self.release_images();
    }

    /// Gives an output that moved the painting it had, so it shows the same
    /// pixels.
    ///
    /// Each of `outputs` with no painting of its wallpaper takes one made for
    /// an output no longer where it was, if it is as big, at the same scale and
    /// not out of date. Profiles move outputs so.
    fn rehome_paintings(
        &mut self,
        outputs: &[(String, Rectangle<i32, Logical>, f64)],
        workspace: WorkspaceNumber,
    ) {
        for (connector, area, scale) in outputs {
            let wanted = self
                .settings
                .shown_on(connector, Some(workspace), &self.displays)
                .choice;
            if self
                .paintings
                .iter()
                .any(|painting| painting.area == *area && painting.choice == wanted)
            {
                continue;
            }
            let version = self.version;
            #[expect(
                clippy::float_cmp,
                reason = "a scale that is the same, exactly, paints the same"
            )]
            let is_left_behind = |painting: &Painting| {
                !outputs.iter().any(|(_, other, other_scale)| {
                    *other == painting.area && *other_scale == painting.scale
                })
            };
            #[expect(
                clippy::float_cmp,
                reason = "a scale that is the same, exactly, paints the same"
            )]
            let moved = self.paintings.iter_mut().find(|painting| {
                painting.choice == wanted
                    && painting.version == version
                    && painting.scale == *scale
                    && painting.area.size == area.size
                    && is_left_behind(painting)
            });
            if let Some(painting) = moved {
                painting.area = *area;
            }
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

    /// Has a thread paint `choice` for the output covering `area`.
    ///
    /// It does not if it is painted or being painted, or its image is still
    /// being read.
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
            Some(path) => match self.images.get_mut(&path) {
                Some(read) => match &read.image {
                    DecodedImage::Held(image) => Some(Arc::clone(image)),
                    DecodedImage::Unreadable => None,
                    DecodedImage::ReadingAgain => return,
                    DecodedImage::Released => {
                        read.image = DecodedImage::ReadingAgain;
                        self.loading += 1;
                        let stamp = FileStamp::of(&path);
                        self.read(vec![(path, stamp)]);
                        return;
                    }
                },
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
        let pixels = Size::from((
            i32::try_from(size.width).unwrap_or(i32::MAX),
            i32::try_from(size.height).unwrap_or(i32::MAX),
        ));
        let mailbox = self.mailbox.clone();
        let painted = choice.clone();
        let spawned = std::thread::Builder::new()
            .name("wallpaper".to_owned())
            .spawn(move || {
                let painting = match &image {
                    Some(image) => image.paint(size, painted.fit, painted.background),
                    None => Wallpaper::paint_background(painted.background, size),
                };
                let preview = painting.as_ref().and_then(Wallpaper::preview);
                let look = match (&image, painted.background) {
                    (None, Background::Solid(color)) => Some(PaintedLook::Color(color)),
                    _ => painting
                        .as_ref()
                        .map(ImageBytes::of)
                        .map(PaintedLook::Pixels),
                };
                mailbox.post("a wallpaper painted", move |state| {
                    state.backdrop.accept_painting(Painted {
                        choice: painted,
                        area,
                        pixels,
                        look,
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

    /// Places the pieces of the wallpaper under `window`'s content, one on
    /// each output it is over.
    fn place_pieces(&mut self, window: &Window) {
        let content = window.content_area();
        let mut old = self.pieces.remove(&window.id()).unwrap_or_default();
        let pieces: Vec<Piece> = Self::shown_in(&self.paintings)
            .filter_map(|painting| {
                let area = painting.area.intersection(content)?;
                let mut piece = old
                    .iter()
                    .position(|piece| piece.output == painting.area)
                    .map_or_else(|| Piece::new(painting.area), |index| old.swap_remove(index));
                piece.place(painting, area);
                Some(piece)
            })
            .collect();
        if !pieces.is_empty() {
            self.pieces.insert(window.id(), pieces);
        }
    }

    /// Returns the part of `painting` under `area`, in its pixels.
    ///
    /// Each edge is scaled on its own, so pieces meet as the pixels do.
    fn source_of(painting: &Painting, area: Rectangle<i32, Logical>) -> Rectangle<f64, Logical> {
        let within = area.loc - painting.area.loc;
        let limits = [painting.pixels.w, painting.pixels.h].map(f64::from);
        let edge =
            |logical: i32, limit: f64| f64::from(Self::scaled(logical, painting.scale)).min(limit);
        let (left, top) = (edge(within.x, limits[0]), edge(within.y, limits[1]));
        let (right, bottom) = (
            edge(within.x + area.size.w, limits[0]),
            edge(within.y + area.size.h, limits[1]),
        );
        Rectangle::new((left, top).into(), (right - left, bottom - top).into())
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
            .filter_map(|painting| match &painting.look {
                PaintingLook::Color { buffer, .. } => {
                    SceneItem::solid(buffer, painting.area, scale, 1.0)
                }
                PaintingLook::Pixels(texture) => texture.item(painting.area.loc, scale, 1.0),
            })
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
            .filter_map(move |piece| {
                let painting = Self::shown_in(&self.paintings)
                    .find(|painting| painting.area == piece.output)?;
                match &painting.look {
                    PaintingLook::Color { buffer, generation } => {
                        SceneItem::solid_region(buffer, (&piece.id, *generation), piece.area, scale)
                    }
                    PaintingLook::Pixels(texture) => {
                        texture.region_item(piece.area, piece.source, (scale, &piece.id))
                    }
                }
            })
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

#[cfg(test)]
mod tests {
    use super::*;

    /// Returns a backdrop of the default wallpaper, with no images to read.
    fn backdrop() -> (Backdrop, impl Sized) {
        let event_loop = calloop::EventLoop::<crate::Compositor>::try_new().expect("an event loop");
        let (mailbox, source) = Mailbox::open(
            &event_loop.handle(),
            &crate::resources::ResourceLedger::default(),
        )
        .expect("the system has an event descriptor to spare");
        let backdrop = Backdrop::new(&Wallpapers::default(), Path::new("/nonexistent"), mailbox);
        (backdrop, (event_loop, source))
    }

    /// Returns a painting of the default wallpaper, for `area`.
    fn painting(area: Rectangle<i32, Logical>, scale: f64, version: u64) -> Painting {
        Painting {
            choice: Wallpapers::default().common().clone(),
            area,
            is_shown: true,
            pixels: Size::new(0, 0),
            preview: None,
            scale,
            version,
            look: PaintingLook::Pixels(PanelTexture::new()),
        }
    }

    fn area(x: i32, width: i32) -> Rectangle<i32, Logical> {
        Rectangle::new((x, 0).into(), (width, 1080).into())
    }

    #[test]
    fn a_painting_follows_its_output_when_the_output_moves() {
        let (mut backdrop, _keep) = backdrop();
        backdrop.paintings.push(painting(area(1920, 1920), 1.0, 0));
        let workspace = WorkspaceNumber::new(std::num::NonZeroUsize::MIN);
        let outputs = [("DP-2".to_owned(), area(0, 1920), 1.0)];
        backdrop.rehome_paintings(&outputs, workspace);
        assert_eq!(backdrop.paintings[0].area, area(0, 1920));
    }

    #[test]
    fn a_painting_of_another_size_scale_or_version_stays_to_be_made_again() {
        let (mut backdrop, _keep) = backdrop();
        backdrop.version = 1;
        backdrop.paintings.push(painting(area(1920, 1920), 1.0, 1));
        let workspace = WorkspaceNumber::new(std::num::NonZeroUsize::MIN);
        for (output, scale) in [(area(0, 1280), 1.0), (area(0, 1920), 2.0)] {
            backdrop.rehome_paintings(&[("DP-2".to_owned(), output, scale)], workspace);
            assert_eq!(backdrop.paintings[0].area, area(1920, 1920));
        }
        backdrop.paintings[0].version = 0;
        backdrop.rehome_paintings(&[("DP-2".to_owned(), area(0, 1920), 1.0)], workspace);
        assert_eq!(backdrop.paintings[0].area, area(1920, 1920), "out of date");
    }

    #[test]
    fn a_painting_an_output_still_uses_is_not_taken_by_another() {
        let (mut backdrop, _keep) = backdrop();
        backdrop.paintings.push(painting(area(0, 1920), 1.0, 0));
        let outputs = [
            ("HDMI-A-1".to_owned(), area(0, 1920), 1.0),
            ("DP-2".to_owned(), area(1920, 1920), 1.0),
        ];
        backdrop.rehome_paintings(&outputs, WorkspaceNumber::new(std::num::NonZeroUsize::MIN));
        assert_eq!(backdrop.paintings[0].area, area(0, 1920));
    }

    #[test]
    fn an_image_file_is_read_again_only_when_it_is_not_the_file_it_was() {
        let directory =
            tempfile::tempdir().expect("the system's temporary directory takes new directories");
        let path = directory.path().join("picture.png");
        std::fs::write(&path, b"one").expect("a test's temporary directory takes files");
        let first = FileStamp::of(&path);
        assert_eq!(first, FileStamp::of(&path), "the same file");
        std::fs::write(&path, b"another").expect("a test's temporary directory takes files");
        assert_ne!(first, FileStamp::of(&path), "a different length");
        assert_eq!(FileStamp::of(&directory.path().join("missing.png")), None);
    }

    /// Returns whether `backdrop` holds a decoded image.
    fn holds_an_image(backdrop: &Backdrop) -> bool {
        backdrop
            .images
            .values()
            .any(|read| matches!(read.image, DecodedImage::Held(_)))
    }

    #[test]
    fn a_decoded_image_is_let_go_once_painted_and_read_again_when_needed() {
        let (mut backdrop, _keep) = backdrop();
        let directory =
            tempfile::tempdir().expect("the system's temporary directory takes new directories");
        let path = directory.path().join("picture.png");
        std::fs::write(&path, b"any").expect("a test's temporary directory takes files");
        backdrop.settings.image = Some(path.display().to_string());
        let choice = backdrop.settings.common().clone();
        let read = || {
            let image = Wallpaper::from_pixmap(Pixmap::new(2, 1).expect("a pixmap"));
            ReadImage {
                stamp: FileStamp::of(&path),
                image: DecodedImage::Held(Arc::new(image)),
            }
        };
        let painted = |area, version| Painted {
            choice: choice.clone(),
            area,
            pixels: Size::new(1920, 1080),
            look: Some(PaintedLook::Color(Color::rgb(1, 2, 3))),
            preview: None,
            scale: 1.0,
            version,
        };
        let workspace = WorkspaceNumber::new(std::num::NonZeroUsize::MIN);
        let first = ("DP-1".to_owned(), area(0, 1920), 1.0);
        let second = ("DP-2".to_owned(), area(1920, 1920), 1.0);

        backdrop.accept_image(backdrop.epoch, path.clone(), read());
        let version = backdrop.version;
        backdrop.paint(std::slice::from_ref(&first), workspace);
        assert!(holds_an_image(&backdrop), "it is being painted");
        backdrop.accept_painting(painted(first.1, version));
        backdrop.paint(std::slice::from_ref(&first), workspace);
        assert!(!holds_an_image(&backdrop), "every output is painted");

        let both = [first, second];
        backdrop.paint(&both, workspace);
        assert_eq!(backdrop.pending(), 1, "the image is read again, once");
        backdrop.paint(&both, workspace);
        assert_eq!(backdrop.pending(), 1);
        backdrop.accept_image(backdrop.epoch, path.clone(), read());
        backdrop.paint(&both, workspace);
        assert_eq!(
            backdrop.version, version,
            "the first painting is still right"
        );
        let [(_, painting_of, _)] = backdrop.painting.as_slice() else {
            panic!("only the new output is painted: {:?}", backdrop.painting);
        };
        assert_eq!(*painting_of, both[1].1);
    }
}
