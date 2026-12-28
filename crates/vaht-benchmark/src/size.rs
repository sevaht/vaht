//! How large a window is.

/// A width and a height, in pixels.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Size {
    /// The width.
    pub(crate) width: u32,
    /// The height.
    pub(crate) height: u32,
}
