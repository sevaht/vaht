//! A font as Fluxbox styles name it.

use super::{Font, FontWeight, InlineTable, PIXELS_PER_INCH, POINTS_PER_INCH, Value};

/// A font as Fluxbox styles name it: `family-size:option:…`, or
/// `pango:Family Size`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct FluxboxFont {
    /// The family, as written.
    pub(super) family: String,
    /// The size in points.
    pub(super) size: u16,
    /// Whether it is bold.
    pub(super) is_bold: bool,
    /// Whether it is italic.
    pub(super) is_italic: bool,
    /// Whether `:halo` asks for a halo, as fluxland 1.x styles did.
    pub(super) has_halo: bool,
}

impl FluxboxFont {
    /// Fluxbox's size when a font names none.
    pub(super) const DEFAULT_SIZE: u16 = 10;

    /// Parses `spec`, a Fluxbox font: `family-size:options`, a `pango:` name,
    /// or an X11 core font name.
    ///
    /// An X11 name (`-misc-fixed-…`) has its family, weight, slant and size
    /// kept.
    pub(super) fn parse(spec: &str) -> Self {
        let first = spec.split('|').next().unwrap_or_default().trim();
        if first.starts_with('-') {
            return Self::parse_core(first);
        }
        if let Some(pango) = first.strip_prefix("pango:") {
            // `Family [Style…] [Size]`: style words follow the family.
            let mut words: Vec<&str> = pango.split_whitespace().collect();
            let size = words
                .last()
                .and_then(|word| word.parse().ok())
                .inspect(|_| {
                    words.pop();
                })
                .unwrap_or(Self::DEFAULT_SIZE);
            let mut is_bold = false;
            let mut is_italic = false;
            while let Some(word) = words.last().map(|word| word.to_ascii_lowercase()) {
                match word.as_str() {
                    "bold" | "heavy" | "black" => is_bold = true,
                    "italic" | "oblique" => is_italic = true,
                    "normal" | "regular" | "book" | "roman" => {}
                    _ => break,
                }
                words.pop();
            }
            return Self {
                family: words.join(" "),
                size,
                is_bold,
                is_italic,
                has_halo: false,
            };
        }
        let (name, options) = first.split_once(':').unwrap_or((first, ""));
        let (family, size) = match name.rsplit_once('-') {
            Some((family, size)) if !family.is_empty() && size.parse::<f32>().is_ok() => {
                let points = size
                    .parse::<f32>()
                    .unwrap_or(f32::from(Self::DEFAULT_SIZE))
                    .round();
                #[expect(
                    clippy::cast_possible_truncation,
                    clippy::cast_sign_loss,
                    reason = "font sizes are small positive numbers"
                )]
                (family, points as u16)
            }
            _ => (name, Self::DEFAULT_SIZE),
        };
        let options = options.to_ascii_lowercase();
        Self {
            family: if family == "fixed" {
                "sans".to_owned()
            } else {
                family.to_owned()
            },
            size,
            is_bold: options.contains("bold"),
            is_italic: options.contains("italic") || options.contains("oblique"),
            has_halo: options.split(':').any(|option| option == "halo"),
        }
    }

    /// Reads an X11 core font name, `-foundry-family-weight-slant-width-style-
    /// pixels-points-…`, most of whose fields styles leave as `*`. The size is
    /// the pixel size if it is given, as points at 96 dots an inch, else the
    /// size in tenths of a point.
    pub(super) fn parse_core(name: &str) -> Self {
        let fields: Vec<&str> = name.trim_start_matches('-').split('-').collect();
        let field = |index: usize| fields.get(index).copied().filter(|field| *field != "*");
        let number = |index: usize| {
            field(index)
                .and_then(|field| field.parse::<f32>().ok())
                .filter(|number| *number > 0.0)
        };
        let points = number(6)
            .map(|pixels| pixels * POINTS_PER_INCH / PIXELS_PER_INCH)
            .or_else(|| number(7).map(|tenths| tenths / 10.0));
        #[expect(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            reason = "font sizes are small positive numbers"
        )]
        let size = points.map_or(Self::DEFAULT_SIZE, |points| points.round() as u16);
        let weight = field(2).unwrap_or_default().to_ascii_lowercase();
        let slant = field(3).unwrap_or_default().to_ascii_lowercase();
        Self {
            // `fixed` is X's own name for its default font.
            family: field(1)
                .filter(|family| *family != "fixed")
                .map_or_else(|| "sans".to_owned(), str::to_owned),
            size,
            is_bold: weight.contains("bold"),
            is_italic: slant == "i" || slant == "o",
            has_halo: false,
        }
    }

    /// Returns Fluxbox's font for a style that names none.
    pub(super) fn default_font() -> Self {
        Self {
            family: "sans".to_owned(),
            size: Self::DEFAULT_SIZE,
            is_bold: false,
            is_italic: false,
            has_halo: false,
        }
    }

    /// Returns the font as vaht draws text with it.
    pub(super) fn vaht_font(&self) -> Font {
        Font {
            family: self.family.clone(),
            size_points: self.size,
            weight: if self.is_bold {
                FontWeight::Bold
            } else {
                FontWeight::Normal
            },
            is_italic: self.is_italic,
        }
    }

    /// Returns the font as a vaht style's `font` table.
    pub(super) fn table(&self) -> InlineTable {
        let mut table = InlineTable::new();
        table.insert("family", Value::from(self.family.clone()));
        table.insert("size", Value::from(i64::from(self.size)));
        if self.is_bold {
            table.insert("weight", Value::from("bold"));
        }
        if self.is_italic {
            table.insert("style", Value::from("italic"));
        }
        table
    }
}
