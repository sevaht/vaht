//! The sizes of frames and the taskbar as vaht's built-in configuration
//! draws them, which tests measure windows by.
//!
//! [`BUILT_IN_METRICS`] states them once for every test; a unit test checks
//! them against the built-in style itself, so a style change that moves
//! them fails here first, with the new values.

use crate::Bounds;

/// Sizes, in pixels, that window frames and the taskbar take.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StyleMetrics {
    /// A titlebar's height.
    pub titlebar_height: u32,
    /// A frame line's width.
    pub border_width: u32,
    /// The handle's height, along a window's bottom; 0 for none.
    pub handle_height: u32,
    /// The taskbar's height; it runs along the bottom.
    pub taskbar_height: u32,
}

/// The built-in configuration's sizes: frames have no handle, as the
/// built-in settings leave it out.
pub const BUILT_IN_METRICS: StyleMetrics = StyleMetrics {
    titlebar_height: 20,
    border_width: 1,
    handle_height: 0,
    taskbar_height: 20,
};

impl StyleMetrics {
    /// Returns how much frame is above a window's content: a line, the
    /// titlebar and the line under it.
    #[must_use]
    pub const fn above_content(&self) -> u32 {
        2 * self.border_width + self.titlebar_height
    }

    /// Returns how much frame is below a window's content.
    ///
    /// It is a line, and with a handle, the handle and the line under it.
    #[must_use]
    pub const fn below_content(&self) -> u32 {
        if self.handle_height > 0 {
            2 * self.border_width + self.handle_height
        } else {
            self.border_width
        }
    }

    /// Returns the content of a window maximized along both axes, and fills
    /// `outer`.
    ///
    /// Its frame has no lines along its outer edges.
    ///
    /// The setting is `hide_outer_borders_when_maximized`. The titlebar and
    /// the line under it remain, and with a handle, it and the line over it.
    #[must_use]
    pub const fn content_within_borderless(&self, outer: Bounds) -> Bounds {
        let handle_span = if self.handle_height > 0 {
            self.border_width + self.handle_height
        } else {
            0
        };
        Bounds {
            left: outer.left,
            top: outer.top + self.titlebar_height + self.border_width,
            right: outer.right,
            bottom: outer.bottom - handle_span,
        }
    }

    /// Returns the content of a window whose frame fills `outer`.
    #[must_use]
    pub const fn content_within(&self, outer: Bounds) -> Bounds {
        Bounds {
            left: outer.left + self.border_width,
            top: outer.top + self.above_content(),
            right: outer.right - self.border_width,
            bottom: outer.bottom - self.below_content(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_built_in_metrics_are_the_built_in_style_s() {
        let style = vaht_ui::Style::built_in().metrics();
        assert_eq!(
            BUILT_IN_METRICS,
            StyleMetrics {
                titlebar_height: style.titlebar_height,
                border_width: style.border_width,
                // The built-in settings show no handle, whatever its height.
                handle_height: 0,
                taskbar_height: style.taskbar_height,
            }
        );
    }
}
