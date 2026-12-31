//! What a profile carries, in words and colors.
//!
//! One line for each choice of style or wallpaper, its scope first, and for
//! each interface setting, as the Profile tab lists them.

use serde_json::Value;
use vaht_ipc::interface::{self, InterfaceKey};
use vaht_ipc::{
    Background, Color, GradientDirection, InterfaceSettings, Look, LookChoice, LookWithVariants,
    Scope, Scoped, ScopedChoice, WallpaperChoice, WallpaperFit, Wallpapers,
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

/// One choice: what it is of, and what it is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SummaryLine {
    /// What it is of: a scope (`Default`, `DP-2 on workspace 2`), or an
    /// interface setting (`Taskbar: Edge`).
    pub title: String,
    /// What is chosen there.
    pub pieces: Vec<Piece>,
}

/// Returns a line for each style chosen in `look`, the Default's first.
///
/// It names what the scope starts from, then what it says beside that.
#[must_use]
pub fn look_lines(look: &Look) -> Vec<SummaryLine> {
    // Names are all that is said, so the variants themselves are not needed.
    let look = LookWithVariants {
        look: look.clone(),
        ..LookWithVariants::default()
    };
    look.look
        .choices()
        .into_iter()
        .map(|ScopedChoice { scope, choice }| {
            let start = match look.next_wider(&scope) {
                Some(wider) if !choice.names_base() => format!("as {}", scope_name(&wider)),
                Some(_) | None => look.base_of(&scope).to_string(),
            };
            SummaryLine {
                title: scope_name(&scope),
                pieces: vec![Piece::Text(look_words(&start, &choice))],
            }
        })
        .collect()
}

/// Returns a line for each wallpaper chosen in `wallpapers`, the Default's
/// first.
#[must_use]
pub fn wallpaper_lines(wallpapers: &Wallpapers) -> Vec<SummaryLine> {
    wallpapers
        .choices()
        .into_iter()
        .map(|ScopedChoice { scope, choice }| SummaryLine {
            title: scope_name(&scope),
            pieces: wallpaper_pieces(&choice),
        })
        .collect()
}

/// Returns a line for each interface setting `settings` says.
///
/// Every output's come first, then each narrower scope's, each in the order of
/// [`interface::KEYS`]. Each is titled as `title` calls its key, after its
/// scope's name for a narrower scope ("DP-2: Taskbar: Edge").
#[must_use]
pub fn interface_lines(
    settings: &InterfaceSettings,
    title: impl Fn(InterfaceKey) -> String,
) -> Vec<SummaryLine> {
    std::iter::once(Scope::default())
        .chain(settings.scopes())
        .flat_map(|scope| {
            let own = settings.own(&scope);
            let title = &title;
            interface::KEYS
                .iter()
                .filter_map(move |&key| {
                    let value = own.get(key)?;
                    let title = if scope.is_everywhere() {
                        title(key)
                    } else {
                        format!("{}: {}", scope_name(&scope), title(key))
                    };
                    Some(SummaryLine {
                        title,
                        pieces: vec![Piece::Text(value_words(value))],
                    })
                })
                .collect::<Vec<_>>()
        })
        .collect()
}

/// Returns a setting's value in words.
///
/// It is `on` or `off`, a list joined by commas, or a table as each key and
/// its value.
fn value_words(value: &Value) -> String {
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

/// Returns a look in words, as `dark, with accent blue, size large`.
///
/// That is `start`, what it starts from, and the choices `choice` itself makes.
fn look_words(start: &str, choice: &LookChoice) -> String {
    let theme = choice
        .dialog_theme
        .as_ref()
        .map(|theme| format!("window theme {}", theme.title()));
    let options: Vec<String> = choice
        .style_options
        .iter()
        .map(|(option, chosen)| format!("{option} {chosen}"))
        .chain(theme)
        .collect();
    if options.is_empty() {
        return start.to_owned();
    }
    format!("{start}, with {}", options.join(", "))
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
            wallpaper_lines(&wallpapers),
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
    fn each_style_is_a_line_naming_it_and_its_options_and_none_named_is_the_default() {
        let look: Look = serde_json::from_value(serde_json::json!({
            "style_options": { "accent": "blue", "size": "large" },
            "outputs": {
                "DP-1": { "style_options": { "accent": "red" } },
                "DP-2": { "style": "light", "style_variant": "night" },
            },
        }))
        .expect("the test's JSON has the type's shape");
        assert_eq!(
            look_lines(&look),
            [
                SummaryLine {
                    title: "Default".to_owned(),
                    pieces: vec![text("default, with accent blue, size large")],
                },
                SummaryLine {
                    title: "DP-1".to_owned(),
                    pieces: vec![text("as Default, with accent red")],
                },
                SummaryLine {
                    title: "DP-2".to_owned(),
                    pieces: vec![text("light (night)")],
                },
            ]
        );
    }

    #[test]
    fn each_interface_setting_said_is_a_line_titled_by_its_key_in_words() {
        let settings = InterfaceSettings::of(&serde_json::json!({
            "blur": { "enabled": false },
            "taskbar": { "edge": "top", "widgets": ["clock", "tray"] },
            "windows": { "frame": { "titlebar_buttons": { "left": [], "right": ["close"] } } },
            "interface": { "outputs": { "DP-2": { "taskbar": { "edge": "bottom" } } } },
        }));
        let lines = interface_lines(&settings, |key| key.join("."));
        assert_eq!(
            lines,
            [
                ("windows.frame.titlebar_buttons", "left none; right close"),
                ("taskbar.edge", "top"),
                ("taskbar.widgets", "clock, tray"),
                ("blur.enabled", "off"),
                ("DP-2: taskbar.edge", "bottom"),
            ]
            .map(|(title, words)| SummaryLine {
                title: title.to_owned(),
                pieces: vec![text(words)],
            })
        );
    }
}
