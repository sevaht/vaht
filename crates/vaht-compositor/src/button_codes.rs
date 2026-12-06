//! The codes the kernel gives pointer buttons (`BTN_*` in
//! `linux/input-event-codes.h`), which Wayland sends as they are.

/// The left button (`BTN_LEFT`).
pub(crate) const LEFT: u32 = 0x110;
/// The right button (`BTN_RIGHT`).
pub(crate) const RIGHT: u32 = 0x111;
/// The middle button (`BTN_MIDDLE`).
pub(crate) const MIDDLE: u32 = 0x112;
/// The side button (`BTN_SIDE`), which bindings call "Back".
pub(crate) const SIDE: u32 = 0x113;
/// The extra button (`BTN_EXTRA`), which bindings call "Forward".
pub(crate) const EXTRA: u32 = 0x114;
