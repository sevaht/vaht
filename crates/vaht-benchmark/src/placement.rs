//! Where the client's windows are: at the same places in every compositor.
//!
//! A client cannot place its windows, and each compositor would place them
//! differently: some one over the other, where they are not drawn. So each is
//! told where to put every window, by its title.

use crate::compositor::Compositor;

/// Where a window goes: its top left corner, in an output's pixels.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct WindowPlace {
    /// The window's number, from 1.
    number: usize,
    /// How far from the left edge.
    x: usize,
    /// How far from the top edge.
    y: usize,
}

impl WindowPlace {
    /// How many windows there are places for.
    pub(crate) const COUNT: usize = 24;

    /// How many are beside each other.
    const COLUMNS: usize = 6;

    /// From one window's corner to the next one's: the size of a window
    /// ([`crate::client::Client::WINDOW_SIZE`]) and room for its frame.
    const STEP_RIGHT: usize = 210;

    /// As [`Self::STEP_RIGHT`], downward.
    const STEP_DOWN: usize = 160;

    /// How far the first window is from the left edge.
    const FIRST_X: usize = 6;

    /// How far the first window is from the top edge: room for a titlebar,
    /// where the corner is that of the window without its frame.
    const FIRST_Y: usize = 36;

    /// Returns every place, in rows from the top left. All fit the window that
    /// a compositor has on a desktop.
    pub(crate) fn all() -> impl Iterator<Item = Self> {
        (0..Self::COUNT).map(|index| Self {
            number: index + 1,
            x: Self::FIRST_X + index % Self::COLUMNS * Self::STEP_RIGHT,
            y: Self::FIRST_Y + index / Self::COLUMNS * Self::STEP_DOWN,
        })
    }

    /// Returns the title of window `number`.
    pub(crate) fn title(number: usize) -> String {
        format!("Benchmark {number}")
    }

    /// Returns what has `compositor` put the window here, as its configuration
    /// says it.
    pub(crate) fn rule(self, compositor: Compositor) -> String {
        let Self { number, x, y } = self;
        let title = Self::title(number);
        match compositor {
            Compositor::Vaht => format!(
                "[[rule]]\nmatch = {{ title = \"{title}\" }}\n\
                 position = {{ anchor = \"top-left\", offset = [{x}, {y}] }}\n"
            ),
            Compositor::Labwc => format!(
                "    <windowRule title=\"{title}\"><action name=\"MoveTo\" x=\"{x}\" y=\"{y}\"/>\
                 </windowRule>\n"
            ),
            Compositor::Sway => {
                format!("for_window [title=\"^{title}$\"] move absolute position {x} {y}\n")
            }
            Compositor::Hyprland => format!(
                "hl.window_rule({{ name = \"place-{number}\", match = {{ title = \"^{title}$\" }}, \
                 float = true, move = \"{x} {y}\" }})\n"
            ),
            Compositor::Niri => format!(
                "window-rule {{\n    match title=\"^{title}$\"\n    \
                 default-floating-position x={x} y={y} relative-to=\"top-left\"\n}}\n"
            ),
            // The numbers are KWin's: an exact title, and to apply it once.
            Compositor::KWin => format!(
                "[{number}]\nDescription={title}\ntitle={title}\ntitlematch=1\n\
                 position={x},{y}\npositionrule=3\n\n"
            ),
        }
    }
}

#[cfg(test)]
mod tests {
    use strum::VariantArray as _;

    use super::*;
    use crate::client::Client;
    use crate::load::Load;
    use crate::stage::Stage;

    #[test]
    fn every_load_fits_the_smallest_output_and_no_window_covers_another() {
        let (window, output) = (Client::WINDOW_SIZE, Stage::WINDOW_SIZE);
        for place in WindowPlace::all() {
            assert!(
                place.x + window.width as usize <= output.width as usize,
                "{place:?}"
            );
            assert!(
                place.y + window.height as usize <= output.height as usize,
                "{place:?}"
            );
        }
        assert!(WindowPlace::STEP_RIGHT > window.width as usize);
        assert!(WindowPlace::STEP_DOWN > window.height as usize);
        let most = Load::VARIANTS.iter().map(|load| load.window_count()).max();
        assert!(most <= Some(WindowPlace::COUNT));
    }

    #[test]
    fn a_place_is_told_as_the_compositor_reads_it() {
        let second = WindowPlace::all().nth(1).expect("there are several");
        assert_eq!(
            second.rule(Compositor::Sway),
            "for_window [title=\"^Benchmark 2$\"] move absolute position 216 36\n"
        );
        assert!(
            second
                .rule(Compositor::KWin)
                .contains("position=216,36\npositionrule=3\n")
        );
    }
}
