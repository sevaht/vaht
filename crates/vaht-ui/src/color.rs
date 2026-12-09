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
