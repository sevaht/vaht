//! Saving what the screens or a window show as a PNG file (`screenshot`).
//!
//! The pixels come from the same capture that screen sharing uses
//! ([`crate::capture`]), always in sRGB. An output's capture is the image
//! it scans out, still turned as the output is turned
//! ([`OutputShot::transform`]); a [`Screenshot`] turns each upright, as
//! grim does, and lays every output's where the output is in the layout,
//! at the largest scale among them, so one image shows all the screens as
//! they are arranged. A window's capture is one image as it is.

use std::fmt;
use std::io::Write as _;
use std::path::{Path, PathBuf};

use smithay::utils::{Logical, Rectangle, Transform};
use tiny_skia::{FilterQuality, IntSize, Pixmap, PixmapPaint};

use crate::capture::CapturedImage;

/// The directory under the pictures directory that screenshots go in.
const SCREENSHOT_SUBDIRECTORY: &str = "Screenshots";

/// The name of the user's pictures directory, in the environment and in
/// `user-dirs.dirs`.
pub(crate) const PICTURES_VARIABLE: &str = "XDG_PICTURES_DIR";

/// What a screenshot is of.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) enum ScreenshotTarget {
    /// Every output that is on, laid out as they are arranged.
    #[default]
    All,
    /// The output the pointer is on.
    Output,
    /// The focused window's content alone, inside its frame.
    Window,
    /// The focused window as it looks on screen, its frame included.
    FramedWindow,
}

impl ScreenshotTarget {
    /// The names `screenshot` takes, each with what it means.
    pub(crate) const NAMES: [(&'static str, Self); 4] = [
        ("all", Self::All),
        ("output", Self::Output),
        ("window", Self::Window),
        ("framed-window", Self::FramedWindow),
    ];

    /// Parses `screenshot`'s arguments: what to shoot (every output
    /// without it), then, if given, the directory to save in.
    pub(crate) fn parse(arguments: &str) -> Result<(Self, Option<String>), String> {
        let arguments = arguments.trim();
        let (word, rest) = arguments
            .split_once(char::is_whitespace)
            .map_or((arguments, ""), |(word, rest)| (word, rest.trim()));
        if word.is_empty() {
            return Ok((Self::All, None));
        }
        let directory = (!rest.is_empty()).then(|| rest.to_owned());
        Self::NAMES
            .iter()
            .find(|(name, _)| *name == word)
            .map(|&(_, target)| (target, directory))
            .ok_or_else(|| {
                format!(
                    "`screenshot` takes all, output, window or framed-window, then a \
                     directory, not `{arguments}`"
                )
            })
    }
}

impl fmt::Display for ScreenshotTarget {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let name = Self::NAMES
            .iter()
            .find(|(_, target)| target == self)
            .map_or("all", |(name, _)| name);
        formatter.write_str(name)
    }
}

/// One output's capture, and where it goes among the others.
#[derive(Debug)]
pub(crate) struct OutputShot {
    /// What the output scans out.
    pub(crate) image: CapturedImage,
    /// Where the output is in the layout, in logical pixels.
    pub(crate) area: Rectangle<i32, Logical>,
    /// How much larger than logical pixels its image is.
    pub(crate) scale: f64,
    /// How its output is turned, which the image still is.
    pub(crate) transform: Transform,
}

/// What a screenshot is made of, as captured: a window's image, or each
/// output's.
#[derive(Debug)]
pub(crate) enum Shots {
    /// One window's image.
    Window(CapturedImage),
    /// The outputs', laid out as they are.
    Outputs(Vec<OutputShot>),
}

impl Shots {
    /// Returns the screenshot they make: composing it is work for a thread
    /// that is not the compositor's.
    ///
    /// # Errors
    ///
    /// Returns why not: there is no output, or an image has no size.
    pub(crate) fn into_screenshot(self) -> Result<Screenshot, ScreenshotError> {
        match self {
            Self::Window(image) => Screenshot::of(&image),
            Self::Outputs(shots) => Screenshot::of_outputs(&shots),
        }
    }
}

/// Why a screenshot could not be saved.
#[derive(Debug, thiserror::Error)]
pub(crate) enum ScreenshotError {
    /// An image has no size, or is too large to encode.
    #[error("the image is {width} by {height} pixels")]
    BadSize {
        /// Its width, in pixels.
        width: usize,
        /// Its height, in pixels.
        height: usize,
    },

    /// There was nothing to shoot: no output is on.
    #[error("no output is on")]
    NoOutput,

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

/// One image of the screens or of a window, upright.
#[derive(Debug)]
pub(crate) struct Screenshot {
    /// Its pixels, red first, premultiplied.
    pixmap: Pixmap,
}

impl Screenshot {
    /// Returns the screenshot of a window's `image`.
    ///
    /// # Errors
    ///
    /// Returns why not: the image has no size.
    pub(crate) fn of(image: &CapturedImage) -> Result<Self, ScreenshotError> {
        Ok(Self {
            pixmap: Self::pixmap_of(image)?,
        })
    }

    /// Returns the screenshot of the outputs `shots`.
    ///
    /// Each turned upright and placed where its output is, at the largest of
    /// their scales, what no output covers left transparent. One output is its
    /// image as it is.
    ///
    /// # Errors
    ///
    /// Returns why not: there is no output, or an image has no size.
    pub(crate) fn of_outputs(shots: &[OutputShot]) -> Result<Self, ScreenshotError> {
        let upright: Vec<Pixmap> = shots
            .iter()
            .map(|shot| {
                let mut image = Self::pixmap_of(&shot.image)?;
                Self::make_opaque(&mut image);
                Ok(Self::upright(&image, shot.transform))
            })
            .collect::<Result<_, ScreenshotError>>()?;
        if let [only] = upright.as_slice() {
            return Ok(Self {
                pixmap: only.clone(),
            });
        }
        let bounds = shots
            .iter()
            .map(|shot| shot.area)
            .reduce(Rectangle::merge)
            .ok_or(ScreenshotError::NoOutput)?;
        let scale = shots.iter().map(|shot| shot.scale).fold(1.0_f64, f64::max);
        let pixels = |logical: i32| {
            // Logical pixels times a scale of at most 8: within a `u32`.
            #[expect(
                clippy::cast_possible_truncation,
                clippy::cast_sign_loss,
                reason = "a layout's size times a scale of at most 8, rounded, fits a u32"
            )]
            let pixels = (f64::from(logical) * scale).round().max(0.0) as u32;
            pixels
        };
        let bad_size = || ScreenshotError::BadSize {
            width: usize::try_from(pixels(bounds.size.w)).unwrap_or(usize::MAX),
            height: usize::try_from(pixels(bounds.size.h)).unwrap_or(usize::MAX),
        };
        let mut canvas =
            Pixmap::new(pixels(bounds.size.w), pixels(bounds.size.h)).ok_or_else(bad_size)?;
        for (shot, image) in shots.iter().zip(&upright) {
            let enlarged = scale / shot.scale;
            let offset = shot.area.loc - bounds.loc;
            let paint = PixmapPaint {
                quality: if (enlarged - 1.0).abs() < f64::EPSILON {
                    FilterQuality::Nearest
                } else {
                    FilterQuality::Bilinear
                },
                ..PixmapPaint::default()
            };
            // Narrowed to tiny-skia's precision: positions and scales of a
            // screen's size lose nothing at single precision.
            #[expect(
                clippy::cast_possible_truncation,
                reason = "screen positions and scales fit single precision"
            )]
            let placement = tiny_skia::Transform::from_row(
                enlarged as f32,
                0.0,
                0.0,
                enlarged as f32,
                (f64::from(offset.x) * scale) as f32,
                (f64::from(offset.y) * scale) as f32,
            );
            canvas.draw_pixmap(0, 0, image.as_ref(), &paint, placement, None);
        }
        Ok(Self { pixmap: canvas })
    }

    /// Returns `image` (blue, green, red, alpha in memory) as a pixmap,
    /// red first.
    fn pixmap_of(image: &CapturedImage) -> Result<Pixmap, ScreenshotError> {
        let bad_size = || ScreenshotError::BadSize {
            width: image.width,
            height: image.height,
        };
        let size = u32::try_from(image.width)
            .ok()
            .zip(u32::try_from(image.height).ok())
            .and_then(|(width, height)| IntSize::from_wh(width, height))
            .ok_or_else(bad_size)?;
        let mut pixels = image.pixels.clone();
        for pixel in pixels.as_chunks_mut::<4>().0 {
            pixel.swap(0, 2);
        }
        Pixmap::from_vec(pixels, size).ok_or_else(bad_size)
    }

    /// Makes `image`, an output's, opaque, as the screen shows it.
    ///
    /// A screen ignores alpha. What an output draws keeps what a window put
    /// there where it said it was opaque and was not.
    fn make_opaque(image: &mut Pixmap) {
        for pixel in image.data_mut().as_chunks_mut::<4>().0 {
            pixel[3] = u8::MAX;
        }
    }

    /// Returns `image`, an output's turned as `transform` says, upright.
    ///
    /// Turned a quarter clockwise for each quarter of the transform, then
    /// mirrored if it is flipped, as grim undoes it.
    fn upright(image: &Pixmap, transform: Transform) -> Pixmap {
        let (quarter_turns, is_flipped) = match transform {
            Transform::Normal => (0, false),
            Transform::_90 => (1, false),
            Transform::_180 => (2, false),
            Transform::_270 => (3, false),
            Transform::Flipped => (0, true),
            Transform::Flipped90 => (1, true),
            Transform::Flipped180 => (2, true),
            Transform::Flipped270 => (3, true),
        };
        let mut turned = image.clone();
        for _ in 0..quarter_turns {
            turned = Self::turned_clockwise(&turned);
        }
        if is_flipped {
            Self::mirrored(&turned)
        } else {
            turned
        }
    }

    /// Returns `image` turned a quarter clockwise.
    fn turned_clockwise(image: &Pixmap) -> Pixmap {
        let (width, height) = (image.width(), image.height());
        let mut turned = Pixmap::new(height, width).expect("a turned image has the same area");
        let from = image.pixels();
        let to = turned.pixels_mut();
        for y in 0..width {
            for x in 0..height {
                // The new (x, y) shows the old (y, old height - 1 - x).
                to[(y * height + x) as usize] = from[((height - 1 - x) * width + y) as usize];
            }
        }
        turned
    }

    /// Returns `image` mirrored left to right.
    fn mirrored(image: &Pixmap) -> Pixmap {
        let mut mirrored = image.clone();
        let width = image.width() as usize;
        for row in mirrored.pixels_mut().chunks_mut(width) {
            row.reverse();
        }
        mirrored
    }

    /// Returns the file name for a screenshot taken at `time`:
    /// `vaht-2026-11-29-143005.png`.
    pub(crate) fn file_name(time: &jiff::ZonedDateTime) -> String {
        time.strftime("vaht-%Y-%m-%d-%H%M%S.png").to_string()
    }

    /// Returns the directory screenshots go in unless one is asked for.
    ///
    /// `Screenshots` in the pictures directory, which `pictures` says (the
    /// user's `XDG_PICTURES_DIR`), else in `Pictures` in `home`.
    pub(crate) fn default_directory(pictures: Option<PathBuf>, home: &Path) -> PathBuf {
        pictures
            .unwrap_or_else(|| home.join("Pictures"))
            .join(SCREENSHOT_SUBDIRECTORY)
    }

    /// Returns the pictures directory the user's directories file says
    /// (`user-dirs.dirs`, whose text is `user_dirs`), with `$HOME` in it as
    /// `home`.
    ///
    /// None if it names none, or names one that is neither absolute nor in
    /// `$HOME`, which xdg-user-dirs does not write.
    pub(crate) fn pictures_in_user_dirs(user_dirs: &str, home: &Path) -> Option<PathBuf> {
        let value = user_dirs.lines().rev().find_map(|line| {
            line.trim()
                .strip_prefix(PICTURES_VARIABLE)?
                .strip_prefix('=')
        })?;
        let path = value.strip_prefix('"')?.strip_suffix('"')?;
        if let Some(rest) = path.strip_prefix("$HOME") {
            return Some(home.join(rest.trim_start_matches('/')));
        }
        path.starts_with('/').then(|| PathBuf::from(path))
    }

    /// Returns where a screenshot goes.
    ///
    /// The directory its `screenshot` action `asked` for, else the one `set` in
    /// the settings, else the default in `pictures` or `home`. An empty name
    /// says nothing.
    pub(crate) fn directory(
        asked: Option<&str>,
        set: Option<&str>,
        pictures: Option<PathBuf>,
        home: &Path,
    ) -> PathBuf {
        asked
            .into_iter()
            .chain(set)
            .find(|name| !name.is_empty())
            .map_or_else(
                || Self::default_directory(pictures, home),
                |name| Self::directory_named(name, home),
            )
    }

    /// Returns the directory `given` names: `~` and `~/` are `home`; anything
    /// else as it is written.
    fn directory_named(given: &str, home: &Path) -> PathBuf {
        if given == "~" {
            return home.to_path_buf();
        }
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
        self.pixmap
            .encode_png()
            .map_err(|error| ScreenshotError::Encode(error.to_string()))
    }

    /// Writes the image as `file_name` in `directory`, and returns the path.
    ///
    /// The directory is made if it is not there, and the file is never written
    /// over one that is.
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

    /// Opaque red, green, blue and white, as captures hold them (blue,
    /// green, red, alpha).
    const RED: [u8; 4] = [0, 0, 255, 255];
    const GREEN: [u8; 4] = [0, 255, 0, 255];
    const BLUE: [u8; 4] = [255, 0, 0, 255];
    const WHITE: [u8; 4] = [255, 255, 255, 255];

    /// A captured image of `rows` of pixels.
    fn image(rows: &[&[[u8; 4]]]) -> CapturedImage {
        CapturedImage {
            pixels: rows.iter().flat_map(|row| row.concat()).collect(),
            width: rows[0].len(),
            height: rows.len(),
        }
    }

    /// A captured image `width` by `height`, all `color`.
    fn solid(width: usize, height: usize, color: [u8; 4]) -> CapturedImage {
        CapturedImage {
            pixels: color.repeat(width * height),
            width,
            height,
        }
    }

    /// An output's capture `image` at `(x, y)` in the layout.
    fn shot(
        image: CapturedImage,
        (x, y): (i32, i32),
        scale: f64,
        transform: Transform,
    ) -> OutputShot {
        #[expect(
            clippy::cast_possible_truncation,
            reason = "a test image's size, a few pixels, over a small scale"
        )]
        let logical = |pixels: usize| {
            (f64::from(u32::try_from(pixels).expect("a test image is small")) / scale) as i32
        };
        let size = (logical(image.width), logical(image.height));
        OutputShot {
            area: Rectangle::new((x, y).into(), size.into()),
            image,
            scale,
            transform,
        }
    }

    /// The color at `(x, y)` of `screenshot`, red first.
    fn rgb(screenshot: &Screenshot, x: u32, y: u32) -> (u8, u8, u8) {
        let pixel = screenshot
            .pixmap
            .pixel(x, y)
            .expect("the point is within the picture");
        (pixel.red(), pixel.green(), pixel.blue())
    }

    #[rstest]
    #[case("", ScreenshotTarget::All, None)]
    #[case("all", ScreenshotTarget::All, None)]
    #[case("output", ScreenshotTarget::Output, None)]
    #[case("window", ScreenshotTarget::Window, None)]
    #[case(
        "framed-window ~/Shots",
        ScreenshotTarget::FramedWindow,
        Some("~/Shots")
    )]
    #[case("all /tmp/a b", ScreenshotTarget::All, Some("/tmp/a b"))]
    fn arguments_name_what_to_shoot_and_where_to_save(
        #[case] text: &str,
        #[case] target: ScreenshotTarget,
        #[case] directory: Option<&str>,
    ) {
        assert_eq!(
            ScreenshotTarget::parse(text),
            Ok((target, directory.map(str::to_owned)))
        );
        assert_eq!(
            ScreenshotTarget::parse(&target.to_string()).map(|(parsed, _)| parsed),
            Ok(target),
            "written back as read"
        );
    }

    #[test]
    fn something_else_to_shoot_is_refused() {
        assert!(ScreenshotTarget::parse("monitor").is_err());
    }

    #[test]
    fn the_file_is_named_for_when_it_was_taken() {
        let time: jiff::ZonedDateTime = "2026-11-29T14:30:05[UTC]"
            .parse()
            .expect("the test's time is well-formed");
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

    #[rstest]
    #[case::in_home("XDG_PICTURES_DIR=\"$HOME/Bilder\"\n", Some("/home/someone/Bilder"))]
    #[case::home_itself("XDG_PICTURES_DIR=\"$HOME/\"\n", Some("/home/someone"))]
    #[case::absolute("XDG_PICTURES_DIR=\"/data/Pics\"\n", Some("/data/Pics"))]
    #[case::among_others(
        "# written by xdg-user-dirs-update\nXDG_DESKTOP_DIR=\"$HOME/Desktop\"\n\
         XDG_PICTURES_DIR=\"$HOME/Pictures\"\n",
        Some("/home/someone/Pictures")
    )]
    #[case::relative("XDG_PICTURES_DIR=\"Pictures\"\n", None)]
    #[case::unquoted("XDG_PICTURES_DIR=$HOME/Pictures\n", None)]
    #[case::absent("XDG_MUSIC_DIR=\"$HOME/Music\"\n", None)]
    fn the_user_dirs_file_names_the_pictures_directory(
        #[case] user_dirs: &str,
        #[case] expected: Option<&str>,
    ) {
        assert_eq!(
            Screenshot::pictures_in_user_dirs(user_dirs, Path::new("/home/someone")),
            expected.map(PathBuf::from)
        );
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
    fn red_and_blue_are_the_right_way_round_in_the_png() {
        let shot = Screenshot::of(&image(&[&[RED, BLUE]])).expect("an image");
        let decoded = Pixmap::decode_png(&shot.png().expect("a screenshot always encodes as PNG"))
            .expect("a PNG vaht encoded decodes");
        let colors = [decoded.pixel(0, 0), decoded.pixel(1, 0)].map(|pixel| {
            let pixel = pixel.expect("the point is within the picture");
            (pixel.red(), pixel.green(), pixel.blue())
        });
        assert_eq!(colors, [(255, 0, 0), (0, 0, 255)]);
    }

    #[rstest]
    #[case::the_default(None, None, "/data/Pics/Screenshots")]
    #[case::the_setting(None, Some("~/Shots"), "/home/u/Shots")]
    #[case::home_itself(None, Some("~"), "/home/u")]
    #[case::the_action_over_the_setting(Some("/tmp/a"), Some("~/Shots"), "/tmp/a")]
    #[case::an_empty_setting_says_nothing(None, Some(""), "/data/Pics/Screenshots")]
    fn a_screenshot_goes_where_the_action_else_the_setting_says(
        #[case] asked: Option<&str>,
        #[case] set: Option<&str>,
        #[case] directory: &str,
    ) {
        assert_eq!(
            Screenshot::directory(asked, set, Some("/data/Pics".into()), Path::new("/home/u")),
            PathBuf::from(directory)
        );
    }

    #[test]
    fn an_image_with_no_pixels_cannot_be_saved() {
        let empty = CapturedImage {
            pixels: Vec::new(),
            width: 0,
            height: 0,
        };
        assert!(matches!(
            Screenshot::of(&empty),
            Err(ScreenshotError::BadSize { .. })
        ));
    }

    #[test]
    fn a_turned_outputs_image_is_turned_upright_as_grim_does() {
        // Red left of green, as an output turned 90 scans it out: upright,
        // red is above green.
        let row = image(&[&[RED, GREEN]]);
        let upright =
            Screenshot::of_outputs(&[shot(row, (0, 0), 1.0, Transform::_90)]).expect("an image");
        assert_eq!((upright.pixmap.width(), upright.pixmap.height()), (1, 2));
        assert_eq!(rgb(&upright, 0, 0), (255, 0, 0));
        assert_eq!(rgb(&upright, 0, 1), (0, 255, 0));
        let mirrored = Screenshot::of_outputs(&[shot(
            image(&[&[RED, GREEN]]),
            (0, 0),
            1.0,
            Transform::Flipped,
        )])
        .expect("an image");
        assert_eq!(rgb(&mirrored, 0, 0), (0, 255, 0));
    }

    #[test]
    fn an_outputs_pixels_are_opaque_in_the_screenshot_as_on_the_screen() {
        let see_through = solid(2, 2, [8, 8, 8, 180]);
        let shots = [shot(see_through, (0, 0), 1.0, Transform::Normal)];
        let screenshot = Screenshot::of_outputs(&shots).expect("the test gives outputs to compose");
        let pixel = screenshot
            .pixmap
            .pixel(1, 1)
            .expect("the point is within the picture");
        assert_eq!((pixel.red(), pixel.alpha()), (8, 255));
    }

    #[test]
    fn outputs_side_by_side_are_one_image_as_they_are_laid_out() {
        let both = Screenshot::of_outputs(&[
            shot(solid(4, 3, RED), (0, 0), 1.0, Transform::Normal),
            shot(solid(2, 2, BLUE), (4, 0), 1.0, Transform::Normal),
        ])
        .expect("an image");
        assert_eq!((both.pixmap.width(), both.pixmap.height()), (6, 3));
        assert_eq!(rgb(&both, 3, 2), (255, 0, 0));
        assert_eq!(rgb(&both, 5, 0), (0, 0, 255));
        let uncovered = both
            .pixmap
            .pixel(5, 2)
            .expect("the point is within the picture");
        assert_eq!(uncovered.alpha(), 0, "what no output covers is transparent");
    }

    #[test]
    fn outputs_of_different_scales_are_drawn_at_the_largest() {
        // Two logical pixels square each: one at scale 2, one at scale 1.
        let both = Screenshot::of_outputs(&[
            shot(solid(4, 4, WHITE), (0, 0), 2.0, Transform::Normal),
            shot(solid(2, 2, GREEN), (2, 0), 1.0, Transform::Normal),
        ])
        .expect("an image");
        assert_eq!((both.pixmap.width(), both.pixmap.height()), (8, 4));
        assert_eq!(rgb(&both, 6, 1), (0, 255, 0), "the smaller scale enlarged");
    }

    #[test]
    fn saving_makes_the_directory_and_never_replaces_a_file() {
        let root = std::env::temp_dir().join(format!("vaht-screenshot-{}", std::process::id()));
        let directory = root.join("new").join("Screenshots");
        let shot = Screenshot::of(&solid(1, 1, WHITE)).expect("an image");
        let path = shot
            .save(&directory, "a.png")
            .expect("a test's temporary directory takes files");
        assert!(path.is_file());
        assert!(matches!(
            shot.save(&directory, "a.png"),
            Err(ScreenshotError::Write { .. })
        ));
        std::fs::remove_dir_all(&root).expect("the directory just made");
    }
}
