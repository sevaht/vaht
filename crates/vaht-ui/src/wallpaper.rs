//! A wallpaper: a background, and an image over it.
//!
//! [`vaht_ipc::Wallpapers`] is what the settings say each output and workspace shows.
//! [`Wallpaper`] holds a decoded image; [`Wallpaper::paint`] scales it into a
//! pixmap the size of an output as its [`WallpaperFit`] says, over its
//! [`Background`] where the image does not reach. The compositor paints once
//! per output size and draws the result as the lowest thing on the output.

use std::path::{Path, PathBuf};

use tiny_skia::{
    FilterQuality, Pattern, Pixmap, PixmapPaint, Rect as SkiaRect, SpreadMode, Transform,
};

#[doc(inline)]
pub use vaht_ipc::{Background, WallpaperFit};

use crate::color::ToSkia;
use crate::geometry::Size;
use crate::texture::render::GradientImage;

/// A decoded wallpaper image.
#[derive(Debug, Clone, PartialEq)]
pub struct Wallpaper {
    /// The picture drawn, at the size it was loaded.
    image: Pixmap,
}

impl Wallpaper {
    /// How wide a preview is, in pixels, at most.
    const PREVIEW_WIDTH: u32 = 480;

    /// Returns `painted` shrunk to a preview at most 480 pixels wide, each
    /// pixel the average of those it covers.
    #[must_use]
    pub fn preview(painted: &Pixmap) -> Option<Pixmap> {
        let (width, height) = (painted.width(), painted.height());
        let across = width.min(Self::PREVIEW_WIDTH);
        let down = (u64::from(height) * u64::from(across) / u64::from(width.max(1))).max(1);
        let down = u32::try_from(down).ok()?;
        let to_index = |value: u32| usize::try_from(value).ok();
        let columns = to_index(width)?;
        let data = painted.data();
        let mut preview = Pixmap::new(across, down)?;
        let mut pixels = preview.data_mut().as_chunks_mut::<4>().0.iter_mut();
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
                let average = sum.map(|total| u8::try_from(total / count).unwrap_or(u8::MAX));
                *pixels.next()? = average;
            }
        }
        Some(preview)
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

    /// Decodes the image at `path`, in any format [`crate::raster`] reads.
    ///
    /// # Errors
    ///
    /// Returns an error if the file cannot be read or is not an image vaht
    /// can decode.
    pub fn load(path: &Path) -> Result<Self, WallpaperError> {
        let data = std::fs::read(path).map_err(|source| WallpaperError::Read {
            path: path.to_owned(),
            source,
        })?;
        let image = crate::raster::decode(&data, path).map_err(|error| WallpaperError::Decode {
            path: path.to_owned(),
            reason: error.to_string(),
        })?;
        Ok(Self { image })
    }

    /// Wraps an image already decoded.
    #[must_use]
    pub const fn from_pixmap(image: Pixmap) -> Self {
        Self { image }
    }

    /// Returns `background` painted into a pixmap of `size`; none for an
    /// empty size.
    #[must_use]
    pub fn paint_background(background: Background, size: Size) -> Option<Pixmap> {
        let mut target = Pixmap::new(size.width, size.height)?;
        match background {
            Background::Solid(color) => target.fill(color.to_skia()),
            Background::Gradient {
                direction,
                from,
                to,
            } => {
                let image = GradientImage::render(
                    direction,
                    (from, to),
                    crate::texture::Bevel::Flat,
                    (size.width, size.height),
                );
                for (pixel, color) in target.pixels_mut().iter_mut().zip(image.pixels) {
                    let straight = tiny_skia::ColorU8::from_rgba(
                        color.red,
                        color.green,
                        color.blue,
                        color.alpha,
                    );
                    *pixel = straight.premultiply();
                }
            }
        }
        Some(target)
    }

    /// Returns the image painted into a pixmap of `size` as `fit` says,
    /// over `background`; none for an empty size.
    #[must_use]
    pub fn paint(&self, size: Size, fit: WallpaperFit, background: Background) -> Option<Pixmap> {
        let mut target = Self::paint_background(background, size)?;
        #[expect(
            clippy::cast_precision_loss,
            reason = "output and image sizes are far below 2^24, where f32 stays exact"
        )]
        let (output_width, output_height, image_width, image_height) = (
            size.width as f32,
            size.height as f32,
            self.image.width() as f32,
            self.image.height() as f32,
        );
        let (scale_x, scale_y) = match fit {
            WallpaperFit::Fill => {
                let scale = (output_width / image_width).max(output_height / image_height);
                (scale, scale)
            }
            WallpaperFit::Fit => {
                let scale = (output_width / image_width).min(output_height / image_height);
                (scale, scale)
            }
            WallpaperFit::Center | WallpaperFit::Tile => (1.0, 1.0),
            WallpaperFit::Stretch => (output_width / image_width, output_height / image_height),
        };
        let paint = PixmapPaint {
            quality: FilterQuality::Bicubic,
            ..PixmapPaint::default()
        };
        if fit == WallpaperFit::Tile {
            let pattern = Pattern::new(
                self.image.as_ref(),
                SpreadMode::Repeat,
                FilterQuality::Nearest,
                1.0,
                Transform::identity(),
            );
            let area = SkiaRect::from_xywh(0.0, 0.0, output_width, output_height)?;
            let tiles = tiny_skia::Paint {
                shader: pattern,
                ..tiny_skia::Paint::default()
            };
            target.fill_rect(area, &tiles, Transform::identity(), None);
            return Some(target);
        }
        // Centered: what does not fit is cut off evenly on both sides.
        let offset_x = (output_width - image_width * scale_x) / 2.0;
        let offset_y = (output_height - image_height * scale_y) / 2.0;
        let transform = Transform::from_row(scale_x, 0.0, 0.0, scale_y, offset_x, offset_y);
        target.draw_pixmap(0, 0, self.image.as_ref(), &paint, transform, None);
        Some(target)
    }
}

/// Why a wallpaper could not be loaded.
#[derive(Debug, thiserror::Error)]
pub enum WallpaperError {
    /// The file could not be read.
    #[error("could not read the wallpaper {}", path.display())]
    Read {
        /// The file.
        path: PathBuf,
        /// Why.
        #[source]
        source: std::io::Error,
    },
    /// The file is not an image vaht can decode.
    #[error("the wallpaper {} is not an image vaht can read: {reason}", path.display())]
    Decode {
        /// The file.
        path: PathBuf,
        /// Why, as the decoder says.
        reason: String,
    },
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::color::Color;

    /// A 4 by 2 image: its left half red, its right half blue.
    fn halves() -> Wallpaper {
        let mut image = Pixmap::new(4, 2).expect("the size is not empty");
        let mut paint = tiny_skia::Paint::default();
        paint.set_color(Color::rgb(255, 0, 0).to_skia());
        let left = SkiaRect::from_xywh(0.0, 0.0, 2.0, 2.0).expect("the size is not empty");
        image.fill_rect(left, &paint, Transform::identity(), None);
        paint.set_color(Color::rgb(0, 0, 255).to_skia());
        let right = SkiaRect::from_xywh(2.0, 0.0, 2.0, 2.0).expect("the size is not empty");
        image.fill_rect(right, &paint, Transform::identity(), None);
        Wallpaper::from_pixmap(image)
    }

    /// Returns the color at `x`, `y` of `pixmap`.
    fn at(pixmap: &Pixmap, x: u32, y: u32) -> (u8, u8, u8) {
        let pixel = pixmap.pixel(x, y).expect("the point is within the picture");
        (pixel.red(), pixel.green(), pixel.blue())
    }

    #[test]
    fn fill_covers_the_output_cutting_the_overflow_evenly() {
        // A 4:2 image on a square: scaled to the height, its sides cut.
        let painted = halves()
            .paint(
                Size::new(40, 40),
                WallpaperFit::Fill,
                Background::Solid(Color::BLACK),
            )
            .expect("the test's wallpaper is painted");
        assert_eq!(at(&painted, 2, 20), (255, 0, 0));
        assert_eq!(at(&painted, 37, 20), (0, 0, 255));
        assert_eq!(at(&painted, 2, 1), (255, 0, 0), "no background shows");
    }

    #[test]
    fn fit_leaves_the_background_beside_the_image() {
        let painted = halves()
            .paint(
                Size::new(40, 40),
                WallpaperFit::Fit,
                Background::Solid(Color::BLACK),
            )
            .expect("the test's wallpaper is painted");
        assert_eq!(at(&painted, 20, 2), (0, 0, 0), "above the image");
        assert_eq!(at(&painted, 5, 20), (255, 0, 0));
    }

    #[test]
    fn center_and_tile_keep_the_image_size() {
        let wallpaper = halves();
        let centered = wallpaper
            .paint(
                Size::new(8, 4),
                WallpaperFit::Center,
                Background::Solid(Color::BLACK),
            )
            .expect("the test's wallpaper is painted");
        assert_eq!(at(&centered, 0, 0), (0, 0, 0));
        assert_eq!(at(&centered, 2, 1), (255, 0, 0));
        assert_eq!(at(&centered, 5, 2), (0, 0, 255));
        let tiled = wallpaper
            .paint(
                Size::new(8, 4),
                WallpaperFit::Tile,
                Background::Solid(Color::BLACK),
            )
            .expect("the test's wallpaper is painted");
        assert_eq!(at(&tiled, 4, 3), (255, 0, 0), "the second tile");
        assert_eq!(at(&tiled, 7, 3), (0, 0, 255));
    }

    #[test]
    fn stretch_takes_the_outputs_shape() {
        let painted = halves()
            .paint(
                Size::new(10, 40),
                WallpaperFit::Stretch,
                Background::Solid(Color::BLACK),
            )
            .expect("the test's wallpaper is painted");
        assert_eq!(at(&painted, 1, 39), (255, 0, 0));
        assert_eq!(at(&painted, 9, 0), (0, 0, 255));
    }

    #[test]
    fn a_gradient_runs_from_one_color_to_the_other() {
        let background = Background::Gradient {
            direction: crate::texture::GradientDirection::Horizontal,
            from: Color::BLACK,
            to: Color::rgb(0xff, 0xff, 0xff),
        };
        let pixels = Wallpaper::paint_background(background, Size::new(64, 2)).expect("a size");
        let red = |x| {
            pixels
                .pixel(x, 1)
                .expect("the point is within the picture")
                .red()
        };
        assert_eq!(red(0), 0);
        assert!(red(63) > 240, "{}", red(63));
    }
}
