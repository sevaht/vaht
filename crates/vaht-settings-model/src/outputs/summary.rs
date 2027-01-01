//! What a profile carries, in words and colors.
//!
//! One line for each choice of style, wallpaper or interface variant, its scope
//! first, as the Profile tab lists them.

use serde_json::Value;
use vaht_ipc::{
    Background, Color, GradientDirection, Interface, Look, Scope, Scoped, ScopedChoice,
    StyleVariantTitles, WallpaperChoice, WallpaperFit, Wallpapers,
};

/// A part of a line: words, or a color to paint.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Piece {
    /// Words.
    Text(String),
    /// A color, painted as a small square and named.
    Swatch(Color),
}

/// One choice: what it is of, and what it is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SummaryLine {
    /// The scope it is of: `Default`, `DP-2 on workspace 2`.
    pub title: String,
    /// What is chosen there.
    pub pieces: Vec<Piece>,
}

/// Returns a line for each style variant `look` assigns, called as `titles`
/// says, the Default's first, each scope called what `title` says.
#[must_use]
pub fn look_lines(
    look: &Look,
    titles: StyleVariantTitles,
    title: impl Fn(&Scope) -> String,
) -> Vec<SummaryLine> {
    look.choices()
        .into_iter()
        .map(|ScopedChoice { scope, choice }| SummaryLine {
            title: title(&scope),
            pieces: vec![Piece::Text(titles.of(&choice.variant()))],
        })
        .collect()
}

/// Returns a line for each wallpaper chosen in `wallpapers`, the Default's
/// first, each scope called what `title` says.
#[must_use]
pub fn wallpaper_lines(
    wallpapers: &Wallpapers,
    title: impl Fn(&Scope) -> String,
) -> Vec<SummaryLine> {
    wallpapers
        .choices()
        .into_iter()
        .map(|ScopedChoice { scope, choice }| SummaryLine {
            title: title(&scope),
            pieces: wallpaper_pieces(&choice),
        })
        .collect()
}

/// Returns a line for each interface variant `interface` assigns, the Default's
/// first, each scope called what `title` says.
#[must_use]
pub fn interface_lines(
    interface: &Interface,
    title: impl Fn(&Scope) -> String,
) -> Vec<SummaryLine> {
    interface
        .choices()
        .into_iter()
        .map(|ScopedChoice { scope, choice }| SummaryLine {
            title: title(&scope),
            pieces: vec![Piece::Text(
                choice.variant.unwrap_or_default().title().to_owned(),
            )],
        })
        .collect()
}

/// Returns an interface setting's value in words.
///
/// It is `on` or `off`, a list joined by commas, or a table as each key and
/// its value.
#[must_use]
pub fn value_words(value: &Value) -> String {
    match value {
        Value::String(text) => text.clone(),
        Value::Bool(true) => "on".to_owned(),
        Value::Bool(false) => "off".to_owned(),
        Value::Array(items) if items.is_empty() => "none".to_owned(),
        Value::Array(items) => items.iter().map(value_words).collect::<Vec<_>>().join(", "),
        Value::Object(table) => table
            .iter()
            .map(|(key, inner)| format!("{key} {}", value_words(inner)))
            .collect::<Vec<_>>()
            .join("; "),
        Value::Number(_) | Value::Null => value.to_string(),
    }
}

/// Returns a wallpaper as words and colors, as `sky.png, fill, on ■ #1a1a1a`.
///
/// That is its image and fit, if it has an image, then its background.
fn wallpaper_pieces(choice: &WallpaperChoice) -> Vec<Piece> {
    let mut pieces = Vec::new();
    let mut text = String::new();
    if let Some(image) = &choice.image {
        text = format!("{image}, {}, on ", fit_name(choice.fit));
    }
    match choice.background {
        Background::Solid(color) => {
            pieces.push(Piece::Text(text));
            pieces.push(Piece::Swatch(color));
        }
        Background::Gradient {
            direction,
            from,
            to,
        } => {
            text.push_str(direction_name(direction));
            text.push(' ');
            pieces.push(Piece::Text(text));
            pieces.push(Piece::Swatch(from));
            pieces.push(Piece::Text(" to ".to_owned()));
            pieces.push(Piece::Swatch(to));
        }
    }
    pieces.retain(|piece| *piece != Piece::Text(String::new()));
    pieces
}

/// Returns how an image fills an output, in words.
const fn fit_name(fit: WallpaperFit) -> &'static str {
    match fit {
        WallpaperFit::Fill => "fill",
        WallpaperFit::Fit => "fit",
        WallpaperFit::Center => "center",
        WallpaperFit::Tile => "tile",
        WallpaperFit::Stretch => "stretch",
    }
}

/// Returns which way a gradient runs, in words.
const fn direction_name(direction: GradientDirection) -> &'static str {
    match direction {
        GradientDirection::Vertical => "gradient top to bottom",
        GradientDirection::Horizontal => "gradient left to right",
        GradientDirection::Diagonal => "gradient top left to bottom right",
        GradientDirection::CrossDiagonal => "gradient top right to bottom left",
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::outputs::scoped::scope_name;

    /// Returns `text` as a piece.
    fn text(text: &str) -> Piece {
        Piece::Text(text.to_owned())
    }

    #[test]
    fn each_wallpaper_is_a_line_naming_its_image_fit_and_background_colors() {
        let wallpapers: Wallpapers = serde_json::from_value(serde_json::json!({
            "image": "sky.png",
            "workspaces": { "2": { "image": "beach.png", "fit": "tile" } },
            "outputs": { "DP-2": { "background": {
                "gradient": "diagonal", "from": "#402060", "to": "#101830",
            } } },
        }))
        .expect("the test's JSON has the type's shape");
        let gray = Color::rgb(0x1a, 0x1a, 0x1a);
        assert_eq!(
            wallpaper_lines(&wallpapers, scope_name),
            [
                SummaryLine {
                    title: "Default".to_owned(),
                    pieces: vec![text("sky.png, fill, on "), Piece::Swatch(gray)],
                },
                SummaryLine {
                    title: "Default on workspace 2".to_owned(),
                    pieces: vec![text("beach.png, tile, on "), Piece::Swatch(gray)],
                },
                SummaryLine {
                    title: "DP-2".to_owned(),
                    pieces: vec![
                        text("gradient top left to bottom right "),
                        Piece::Swatch(Color::rgb(0x40, 0x20, 0x60)),
                        text(" to "),
                        Piece::Swatch(Color::rgb(0x10, 0x18, 0x30)),
                    ],
                },
            ]
        );
    }

    #[test]
    fn each_style_variant_is_a_line_and_none_named_is_the_default_style() {
        let look: Look = serde_json::from_value(serde_json::json!({
            "outputs": { "DP-2": { "style": "light", "style_variant": "night" } },
        }))
        .expect("the test's JSON has the type's shape");
        assert_eq!(
            look_lines(&look, StyleVariantTitles::OfSeveralStyles, scope_name),
            [("Default", "Classic"), ("DP-2", "night (light)")].map(|(title, words)| SummaryLine {
                title: title.to_owned(),
                pieces: vec![text(words)],
            })
        );
    }

    #[test]
    fn a_value_is_said_in_words() {
        let words = |value| value_words(&value);
        assert_eq!(words(serde_json::json!(false)), "off");
        assert_eq!(words(serde_json::json!(["clock", "tray"])), "clock, tray");
        assert_eq!(
            words(serde_json::json!({ "left": [], "right": ["close"] })),
            "left none; right close"
        );
    }

    #[test]
    fn each_interface_variant_shown_is_a_line_and_none_named_is_the_built_in_one() {
        let interface: Interface = serde_json::from_value(serde_json::json!({
            "outputs": { "DP-2": { "variant": "compact" } },
        }))
        .expect("the test's JSON has the type's shape");
        assert_eq!(
            interface_lines(&interface, scope_name),
            [("Default", "Built-in"), ("DP-2", "compact")].map(|(title, words)| SummaryLine {
                title: title.to_owned(),
                pieces: vec![text(words)],
            })
        );
    }
}
