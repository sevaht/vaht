//! Colors, as styles write them (`vaht_ipc::Color`), and their conversion for
//! drawing.

pub use vaht_ipc::{Color, ParseColorError};

/// Converts a color to what tiny-skia draws with.
pub trait ToSkia {
    /// Returns the color as tiny-skia takes it.
    fn to_skia(self) -> tiny_skia::Color;
}

impl ToSkia for Color {
    fn to_skia(self) -> tiny_skia::Color {
        tiny_skia::Color::from_rgba8(self.red, self.green, self.blue, self.alpha)
    }
}

/// Returns `pixels`, row by row and `width` wide, as tiny-skia draws them:
/// premultiplied.
///
/// None if the size is empty, or `pixels` are fewer than it holds.
#[must_use]
pub fn to_pixmap(width: u32, height: u32, pixels: &[Color]) -> Option<tiny_skia::Pixmap> {
    let mut pixmap = tiny_skia::Pixmap::new(width, height)?;
    if pixels.len() < pixmap.pixels().len() {
        return None;
    }
    for (target, color) in pixmap.pixels_mut().iter_mut().zip(pixels) {
        *target = tiny_skia::ColorU8::from_rgba(color.red, color.green, color.blue, color.alpha)
            .premultiply();
    }
    Some(pixmap)
}
