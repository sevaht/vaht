//! What a profile carries, in words and colors: one line for each choice of
//! style or wallpaper, its scope first, as the Profile tab lists them.

use vaht_ipc::{
    Background, Color, GradientDirection, Look, LookChoice, WallpaperChoice, WallpaperFit,
    Wallpapers,
};

use super::scoped::scope_name;

/// A part of a line: words, or a color to paint.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Piece {
    /// Words.
    Text(String),
    /// A color, painted as a small square and named.
    Swatch(Color),
}

/// One choice: where it applies, and what it is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SummaryLine {
    /// What the scope is called: `Default`, `DP-2 on workspace 2`.
    pub scope: String,
    /// What is chosen there.
    pub pieces: Vec<Piece>,
}

/// Returns a line for each style chosen in `look`, the Default's first.
#[must_use]
pub fn look_lines(look: &Look) -> Vec<SummaryLine> {
    look.choices()
        .map(|(scope, choice)| SummaryLine {
            scope: scope_name(&scope),
            pieces: vec![Piece::Text(look_words(&choice))],
        })
        .collect()
}

/// Returns a line for each wallpaper chosen in `wallpapers`, the Default's
/// first.
#[must_use]
pub fn wallpaper_lines(wallpapers: &Wallpapers) -> Vec<SummaryLine> {
    wallpapers
        .choices()
        .map(|(scope, choice)| SummaryLine {
            scope: scope_name(&scope),
            pieces: wallpaper_pieces(&choice),
        })
        .collect()
}

/// Returns a style in words: its name, and the choice of each option it has
/// one for, as `dark (accent blue, size large)`.
fn look_words(choice: &LookChoice) -> String {
    let style = choice.style.as_deref().unwrap_or(LookChoice::DEFAULT_STYLE);
    if choice.style_options.is_empty() {
        return style.to_owned();
    }
    let options: Vec<String> = choice
        .style_options
        .iter()
        .map(|(option, chosen)| format!("{option} {chosen}"))
        .collect();
    format!("{style} ({})", options.join(", "))
}

/// Returns a wallpaper as words and colors: its image and fit, if it has an
/// image, then its background, as `sky.png, fill, on ■ #1a1a1a`.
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
        .expect("valid");
        let gray = Color::rgb(0x1a, 0x1a, 0x1a);
        assert_eq!(
            wallpaper_lines(&wallpapers),
            [
                SummaryLine {
                    scope: "Default".to_owned(),
                    pieces: vec![text("sky.png, fill, on "), Piece::Swatch(gray)],
                },
                SummaryLine {
                    scope: "Default on workspace 2".to_owned(),
                    pieces: vec![text("beach.png, tile, on "), Piece::Swatch(gray)],
                },
                SummaryLine {
                    scope: "DP-2".to_owned(),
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
    fn each_style_is_a_line_naming_it_and_its_options_and_none_named_is_the_default() {
        let look: Look = serde_json::from_value(serde_json::json!({
            "style_options": { "accent": "blue", "size": "large" },
            "outputs": { "DP-2": { "style": "light" } },
        }))
        .expect("valid");
        assert_eq!(
            look_lines(&look),
            [
                SummaryLine {
                    scope: "Default".to_owned(),
                    pieces: vec![text("default (accent blue, size large)")],
                },
                SummaryLine {
                    scope: "DP-2".to_owned(),
                    pieces: vec![text("light")],
                },
            ]
        );
    }
}
