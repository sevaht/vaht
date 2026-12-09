//! Wallpapers in words, as the line for a profile's wallpaper says them.

use std::fmt;
use std::path::Path;

use vaht_ipc::{Background, WallpaperChoice, WallpaperFit, Wallpapers};

/// Wallpapers as words: the background and image of every output's, then of
/// each workspace, output and output's workspace with one of its own.
#[derive(Debug, Clone, Copy)]
pub(super) struct WallpaperSummary<'wallpapers>(pub(super) &'wallpapers Wallpapers);

impl WallpaperSummary<'_> {
    /// Writes one wallpaper: its background, and its image and how that
    /// fits if it has one.
    fn write_choice(formatter: &mut fmt::Formatter<'_>, choice: &WallpaperChoice) -> fmt::Result {
        match choice.background {
            Background::Solid(color) => write!(formatter, "{color}")?,
            Background::Gradient { from, to, .. } => write!(formatter, "gradient {from} to {to}")?,
        }
        if let Some(image) = &choice.image {
            let name = Path::new(image)
                .file_name()
                .map_or(image.as_str(), |name| name.to_str().unwrap_or(image));
            write!(formatter, ", {name}")?;
            if choice.fit != WallpaperFit::default() {
                let fit = serde_json::to_value(choice.fit)
                    .ok()
                    .and_then(|value| value.as_str().map(str::to_owned))
                    .unwrap_or_default();
                write!(formatter, " ({fit})")?;
            }
        }
        Ok(())
    }
}

impl fmt::Display for WallpaperSummary<'_> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        for (index, (scope, choice)) in self.0.choices().enumerate() {
            if index > 0 {
                formatter.write_str("; ")?;
            }
            match (&scope.output, scope.workspace) {
                (Some(connector), Some(number)) => {
                    write!(formatter, "{connector} on workspace {number}: ")?;
                }
                (Some(connector), None) => write!(formatter, "{connector}: ")?,
                (None, Some(number)) => write!(formatter, "workspace {number}: ")?,
                (None, None) => {}
            }
            Self::write_choice(formatter, &choice)?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wallpapers_name_each_background_image_and_fit() {
        let wallpapers: Wallpapers = serde_json::from_value(serde_json::json!({
            "image": "~/Pictures/sky.png",
            "fit": "tile",
            "workspaces": { "2": {
                "background": { "gradient": "vertical", "from": "black", "to": "#ffffff" },
            } },
            "outputs": { "DP-2": { "background": { "solid": "#102030" } } },
        }))
        .expect("valid");
        assert_eq!(
            WallpaperSummary(&wallpapers).to_string(),
            "#1a1a1a, sky.png (tile); workspace 2: gradient #000000 to #ffffff; DP-2: #102030"
        );
    }
}
