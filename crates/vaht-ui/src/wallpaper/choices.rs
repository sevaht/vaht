//! What the settings say of wallpapers: `[wallpaper]`, a choice for every
//! output and those particular workspaces, outputs and workspaces of an
//! output have in its place, each of them a [`Scope`].

use std::collections::BTreeMap;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use vaht_ipc::{Scope, WorkspaceNumber};

use super::WallpaperFit;
use crate::Pixmap;
use crate::color::Color;
use crate::geometry::Size;
use crate::texture::render::GradientImage;
use crate::texture::{Bevel, GradientDirection};

/// What lies behind a wallpaper's image, and shows without one: `{ solid =
/// color }` or `{ gradient = direction, from = color, to = color }`, written
/// as a style's textures are.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(try_from = "BackgroundTable", into = "BackgroundTable")]
pub enum Background {
    /// One color.
    Solid(Color),
    /// A blend between two colors.
    Gradient {
        /// Which way the blend runs.
        direction: GradientDirection,
        /// The starting color.
        from: Color,
        /// The ending color.
        to: Color,
    },
}

impl Default for Background {
    /// A dark gray.
    fn default() -> Self {
        Self::Solid(Color::rgb(0x1a, 0x1a, 0x1a))
    }
}

impl Background {
    /// Returns the background painted at `size`; none for an empty size.
    #[must_use]
    pub fn paint(self, size: Size) -> Option<Pixmap> {
        let mut target = Pixmap::new(size.width, size.height)?;
        match self {
            Self::Solid(color) => target.fill(color.to_skia()),
            Self::Gradient {
                direction,
                from,
                to,
            } => {
                let image = GradientImage::render(
                    direction,
                    (from, to),
                    Bevel::Flat,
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
}

/// A background as written.
#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct BackgroundTable {
    /// One color.
    #[serde(skip_serializing_if = "Option::is_none")]
    solid: Option<Color>,
    /// The direction of a gradient.
    #[serde(skip_serializing_if = "Option::is_none")]
    gradient: Option<GradientDirection>,
    /// A gradient's first color.
    #[serde(skip_serializing_if = "Option::is_none")]
    from: Option<Color>,
    /// A gradient's last color.
    #[serde(skip_serializing_if = "Option::is_none")]
    to: Option<Color>,
}

impl TryFrom<BackgroundTable> for Background {
    type Error = &'static str;

    fn try_from(table: BackgroundTable) -> Result<Self, Self::Error> {
        match (table.solid, table.gradient, table.from, table.to) {
            (Some(color), None, None, None) => Ok(Self::Solid(color)),
            (None, Some(direction), Some(from), Some(to)) => Ok(Self::Gradient {
                direction,
                from,
                to,
            }),
            _ => Err("a background is { solid = color } or \
                      { gradient = direction, from = color, to = color }"),
        }
    }
}

impl From<Background> for BackgroundTable {
    fn from(background: Background) -> Self {
        match background {
            Background::Solid(color) => Self {
                solid: Some(color),
                ..Self::default()
            },
            Background::Gradient {
                direction,
                from,
                to,
            } => Self {
                solid: None,
                gradient: Some(direction),
                from: Some(from),
                to: Some(to),
            },
        }
    }
}

/// One wallpaper.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Default, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct WallpaperChoice {
    /// What lies behind the image, and shows without one.
    pub background: Background,
    /// The image (any common format), as written: `~/` is the home
    /// directory, and a relative path is from the configuration directory.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub image: Option<String>,
    /// How the image fills the output.
    pub fit: WallpaperFit,
}

/// An output's own wallpapers.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct OutputWallpaper {
    /// What lies behind the output's usual image.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub background: Option<Background>,
    /// The output's usual image.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub image: Option<String>,
    /// How that image fills it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub fit: Option<WallpaperFit>,
    /// The workspaces on which the output has a wallpaper of its own.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub workspaces: BTreeMap<WorkspaceNumber, WallpaperChoice>,
}

impl OutputWallpaper {
    /// Returns the output's usual wallpaper; none for one saying nothing of
    /// it, which where it names no workspace shows every output's.
    #[must_use]
    pub fn usual(&self) -> Option<WallpaperChoice> {
        let has_one = self.background.is_some() || self.image.is_some() || self.fit.is_some();
        has_one.then(|| WallpaperChoice {
            background: self.background.unwrap_or_default(),
            image: self.image.clone(),
            fit: self.fit.unwrap_or_default(),
        })
    }
}

/// The wallpapers.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct Wallpapers {
    /// What lies behind the image, and shows without one.
    pub background: Background,
    /// The image (any common format), as written: `~/` is the home
    /// directory, and a relative path is from the configuration directory.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub image: Option<String>,
    /// How the image fills the output.
    pub fit: WallpaperFit,
    /// The workspaces, by number from 1, on which every output without a
    /// wallpaper of its own has another.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub workspaces: BTreeMap<WorkspaceNumber, WallpaperChoice>,
    /// The outputs, by connector, with wallpapers of their own.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub outputs: BTreeMap<String, OutputWallpaper>,
}

impl Wallpapers {
    /// Returns the wallpaper of every output on every workspace.
    #[must_use]
    pub fn common(&self) -> WallpaperChoice {
        WallpaperChoice {
            background: self.background,
            image: self.image.clone(),
            fit: self.fit,
        }
    }

    /// Returns what the output `connector` shows on `workspace`, and the scope
    /// that says so.
    #[must_use]
    pub fn shown_on(
        &self,
        connector: &str,
        workspace: Option<WorkspaceNumber>,
    ) -> (Scope, WallpaperChoice) {
        let own = self
            .outputs
            .get(connector)
            .map(|own| (own.usual(), &own.workspaces));
        Scope::shown(connector, workspace, own, (self.common(), &self.workspaces))
    }

    /// Returns every wallpaper there is and its scope, the common one first.
    pub fn choices(&self) -> impl Iterator<Item = (Scope, WallpaperChoice)> + '_ {
        let common = Scope::choices(None, Some(self.common()), &self.workspaces);
        let outputs = self.outputs.iter().flat_map(|(connector, own)| {
            Scope::choices(Some(connector), own.usual(), &own.workspaces)
        });
        common.chain(outputs)
    }
}

#[cfg(test)]
mod tests {
    use std::num::NonZeroUsize;

    use rstest::rstest;

    use super::*;

    /// Wallpapers naming an image for each kind of scope.
    fn wallpapers() -> Wallpapers {
        toml::from_str(
            "image = \"common.png\"\n\
             [workspaces.2]\nimage = \"second.png\"\n\
             [outputs.DP-1]\nimage = \"own.png\"\n\
             [outputs.DP-1.workspaces.3]\nimage = \"own-third.png\"\n\
             [outputs.DP-2.workspaces.3]\nimage = \"other-third.png\"\n",
        )
        .expect("valid")
    }

    #[rstest]
    #[case::the_common_one("HDMI-1", 1, "common.png")]
    #[case::a_workspaces("HDMI-1", 2, "second.png")]
    #[case::an_outputs_before_a_workspaces("DP-1", 2, "own.png")]
    #[case::an_outputs_for_a_workspace("DP-1", 3, "own-third.png")]
    #[case::only_for_a_workspace("DP-2", 3, "other-third.png")]
    #[case::only_for_another_workspace("DP-2", 2, "second.png")]
    fn an_output_shows_its_own_wallpaper_before_every_outputs(
        #[case] connector: &str,
        #[case] workspace: usize,
        #[case] image: &str,
    ) {
        let number = WorkspaceNumber::new(NonZeroUsize::new(workspace).expect("from 1"));
        let (_, shown) = wallpapers().shown_on(connector, Some(number));
        assert_eq!(shown.image.as_deref(), Some(image));
    }

    #[test]
    fn a_background_is_a_color_or_a_gradient_and_reads_back_as_written() {
        let written = "background = { gradient = \"horizontal\", from = \"black\", \
                       to = \"#ffffff\" }\n";
        let read: Wallpapers = toml::from_str(written).expect("valid");
        let again = toml::to_string(&read).expect("tables of strings");
        assert_eq!(toml::from_str::<Wallpapers>(&again), Ok(read));
        let half = "background = { gradient = \"vertical\", from = \"red\" }\n";
        assert!(toml::from_str::<Wallpapers>(half).is_err());
    }

    #[test]
    fn a_gradient_runs_from_one_color_to_the_other() {
        let background = Background::Gradient {
            direction: GradientDirection::Horizontal,
            from: Color::BLACK,
            to: Color::rgb(0xff, 0xff, 0xff),
        };
        let pixels = background.paint(Size::new(64, 2)).expect("a size");
        let red = |x| pixels.pixel(x, 1).expect("inside").red();
        assert_eq!(red(0), 0);
        assert!(red(63) > 240, "{}", red(63));
    }
}
