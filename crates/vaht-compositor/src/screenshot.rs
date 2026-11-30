//! Saving what an output or a window shows as a PNG file (`screenshot`).
//!
//! The pixels come from the same capture that screen sharing uses
//! ([`crate::capture`]), always in sRGB. A [`Screenshot`] is one such
//! image: it encodes itself and says where it should go.

use std::fmt;
use std::io::Write as _;
use std::path::{Path, PathBuf};

use tiny_skia::{IntSize, Pixmap};

use crate::capture::CapturedImage;

/// The directory under the pictures directory that screenshots go in.
const SCREENSHOT_SUBDIRECTORY: &str = "Screenshots";

/// What a screenshot is of.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) enum ScreenshotTarget {
    /// The output the pointer is on, as it shows.
    #[default]
    Output,
    /// The focused window's content alone.
    Window,
}

impl ScreenshotTarget {
    /// Parses `screenshot`'s arguments: what to shoot (the output without
    /// it), then, if given, the directory to save in.
    pub(crate) fn parse(arguments: &str) -> Result<(Self, Option<String>), String> {
        let arguments = arguments.trim();
        let (word, rest) = arguments
            .split_once(char::is_whitespace)
            .map_or((arguments, ""), |(word, rest)| (word, rest.trim()));
        let directory = (!rest.is_empty()).then(|| rest.to_owned());
        match word {
            "" => Ok((Self::Output, None)),
            "output" => Ok((Self::Output, directory)),
            "window" => Ok((Self::Window, directory)),
            _ => Err(format!(
                "`screenshot` takes `output` or `window`, then a directory, not `{arguments}`"
            )),
        }
    }
}

impl fmt::Display for ScreenshotTarget {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(match self {
            Self::Output => "output",
            Self::Window => "window",
        })
    }
}

/// Why a screenshot could not be saved.
#[derive(Debug, thiserror::Error)]
pub(crate) enum ScreenshotError {
    /// The image has no size, or is too large to encode.
    #[error("the image is {width} by {height} pixels")]
    BadSize {
        /// Its width, in pixels.
        width: usize,
        /// Its height, in pixels.
        height: usize,
    },

    /// The image could not be encoded as PNG.
    #[error("the image could not be encoded as PNG: {0}")]
    Encode(String),

    /// The file or its directory could not be written.
    #[error("{path} could not be written")]
    Write {
        /// What could not be written.
        path: PathBuf,
        /// Why not.
        #[source]
        source: std::io::Error,
    },
}

/// One image of a screen or a window.
#[derive(Debug)]
pub(crate) struct Screenshot {
    /// What was captured.
    image: CapturedImage,
}

impl Screenshot {
    /// Returns the screenshot of `image`.
    pub(crate) const fn of(image: CapturedImage) -> Self {
        Self { image }
    }

    /// Returns the file name for a screenshot taken at `time`:
    /// `vaht-2026-11-29-143005.png`.
    pub(crate) fn file_name(time: &jiff::Zoned) -> String {
        time.strftime("vaht-%Y-%m-%d-%H%M%S.png").to_string()
    }

    /// Returns the directory screenshots go in unless one is asked for:
    /// `Screenshots` in the pictures directory, which `pictures` says (the
    /// user's `XDG_PICTURES_DIR`), else `Pictures` in `home`.
    pub(crate) fn default_directory(pictures: Option<PathBuf>, home: &Path) -> PathBuf {
        pictures
            .unwrap_or_else(|| home.join("Pictures"))
            .join(SCREENSHOT_SUBDIRECTORY)
    }

    /// Returns the directory `given` names: `~/` is `home`; anything else
    /// as it is written.
    pub(crate) fn directory_named(given: &str, home: &Path) -> PathBuf {
        given
            .strip_prefix("~/")
            .map_or_else(|| PathBuf::from(given), |rest| home.join(rest))
    }

    /// Returns the image as a PNG file's bytes.
    ///
    /// # Errors
    ///
    /// Returns why the image cannot be encoded.
    pub(crate) fn png(&self) -> Result<Vec<u8>, ScreenshotError> {
        let bad_size = || ScreenshotError::BadSize {
            width: self.image.width,
            height: self.image.height,
        };
        let size = u32::try_from(self.image.width)
            .ok()
            .zip(u32::try_from(self.image.height).ok())
            .and_then(|(width, height)| IntSize::from_wh(width, height))
            .ok_or_else(bad_size)?;
        // Blue, green, red, alpha in memory; the encoder wants red first.
        let mut pixels = self.image.pixels.clone();
        for pixel in pixels.as_chunks_mut::<4>().0 {
            pixel.swap(0, 2);
        }
        let pixmap = Pixmap::from_vec(pixels, size).ok_or_else(bad_size)?;
        pixmap
            .encode_png()
            .map_err(|error| ScreenshotError::Encode(error.to_string()))
    }

    /// Writes the image as `file_name` in `directory`, which is made if it
    /// is not there, and never over a file that is; returns the path.
    ///
    /// # Errors
    ///
    /// Returns why the image could not be encoded or written.
    pub(crate) fn save(
        &self,
        directory: &Path,
        file_name: &str,
    ) -> Result<PathBuf, ScreenshotError> {
        let path = directory.join(file_name);
        let bytes = self.png()?;
        let write = |path: &Path| -> std::io::Result<()> {
            std::fs::create_dir_all(directory)?;
            std::fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(path)?
                .write_all(&bytes)
        };
        write(&path).map_err(|source| ScreenshotError::Write {
            path: path.clone(),
            source,
        })?;
        Ok(path)
    }
}

#[cfg(test)]
mod tests {
    use rstest::rstest;

    use super::*;

    /// An image of `pixels` (blue, green, red, alpha each) in one row.
    fn row(pixels: &[[u8; 4]]) -> Screenshot {
        Screenshot::of(CapturedImage {
            pixels: pixels.concat(),
            width: pixels.len(),
            height: 1,
        })
    }

    #[rstest]
    #[case("", ScreenshotTarget::Output, None)]
    #[case("output", ScreenshotTarget::Output, None)]
    #[case("window", ScreenshotTarget::Window, None)]
    #[case("window ~/Shots", ScreenshotTarget::Window, Some("~/Shots"))]
    #[case("output /tmp/a b", ScreenshotTarget::Output, Some("/tmp/a b"))]
    fn arguments_name_what_to_shoot_and_where_to_save(
        #[case] text: &str,
        #[case] target: ScreenshotTarget,
        #[case] directory: Option<&str>,
    ) {
        assert_eq!(
            ScreenshotTarget::parse(text),
            Ok((target, directory.map(str::to_owned)))
        );
    }

    #[test]
    fn something_else_to_shoot_is_refused() {
        assert!(ScreenshotTarget::parse("monitor").is_err());
    }

    #[test]
    fn a_directory_asked_for_may_start_at_home() {
        let home = Path::new("/home/someone");
        assert_eq!(
            Screenshot::directory_named("~/Shots", home),
            Path::new("/home/someone/Shots")
        );
        assert_eq!(
            Screenshot::directory_named("/tmp/shots", home),
            Path::new("/tmp/shots")
        );
    }

    #[test]
    fn the_file_is_named_for_when_it_was_taken() {
        let time: jiff::Zoned = "2026-11-29T14:30:05[UTC]".parse().expect("a timestamp");
        assert_eq!(Screenshot::file_name(&time), "vaht-2026-11-29-143005.png");
    }

    #[test]
    fn screenshots_go_in_the_pictures_directory_or_the_one_in_home() {
        let home = Path::new("/home/someone");
        assert_eq!(
            Screenshot::default_directory(Some("/data/Pics".into()), home),
            Path::new("/data/Pics/Screenshots")
        );
        assert_eq!(
            Screenshot::default_directory(None, home),
            Path::new("/home/someone/Pictures/Screenshots")
        );
    }

    #[test]
    fn the_png_has_the_pixels_with_red_and_blue_the_right_way_round() {
        // Blue, green, red, alpha: opaque red, then opaque blue.
        let png = row(&[[0, 0, 255, 255], [255, 0, 0, 255]])
            .png()
            .expect("encodes");
        let decoded = Pixmap::decode_png(&png).expect("decodes");
        assert_eq!((decoded.width(), decoded.height()), (2, 1));
        let [red, blue] = [decoded.pixel(0, 0), decoded.pixel(1, 0)].map(|pixel| {
            let pixel = pixel.expect("inside");
            (pixel.red(), pixel.green(), pixel.blue())
        });
        assert_eq!((red, blue), ((255, 0, 0), (0, 0, 255)));
    }

    #[test]
    fn an_image_with_no_pixels_cannot_be_saved() {
        let empty = Screenshot::of(CapturedImage {
            pixels: Vec::new(),
            width: 0,
            height: 0,
        });
        assert!(matches!(empty.png(), Err(ScreenshotError::BadSize { .. })));
    }

    #[test]
    fn saving_makes_the_directory_and_never_replaces_a_file() {
        let root = std::env::temp_dir().join(format!("vaht-screenshot-{}", std::process::id()));
        let directory = root.join("new").join("Screenshots");
        let shot = row(&[[0, 0, 0, 255]]);
        let path = shot.save(&directory, "a.png").expect("saves");
        assert!(path.is_file());
        assert!(matches!(
            shot.save(&directory, "a.png"),
            Err(ScreenshotError::Write { .. })
        ));
        std::fs::remove_dir_all(&root).expect("the directory just made");
    }
}
