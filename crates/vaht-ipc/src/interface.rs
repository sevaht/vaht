//! The interface settings: those a person sets once to suit themselves and
//! keeps whatever the style (02 §10.3). They are ordinary settings of
//! `settings.toml`, by these keys; the root menu's Interface list and the
//! Outputs window's Interface tab change them, and an output profile may
//! carry its own.

/// A setting's key, its parts.
pub type InterfaceKey = &'static [&'static str];

/// The titlebar's buttons.
pub const TITLEBAR_BUTTONS: InterfaceKey = &["windows", "frame", "titlebar_buttons"];
/// Whether frames have a handle.
pub const HANDLE: InterfaceKey = &["windows", "frame", "handle"];
/// Whether the titlebar shows the window's icon.
pub const TITLEBAR_ICON: InterfaceKey = &["windows", "frame", "icon"];
/// How opaque a focused window is.
pub const FOCUSED_ALPHA: InterfaceKey = &["windows", "focused_alpha"];
/// How opaque an unfocused window is.
pub const UNFOCUSED_ALPHA: InterfaceKey = &["windows", "unfocused_alpha"];
/// Whether dragging to the top edge shows the picker of layouts.
pub const LAYOUT_PICKER: InterfaceKey = &["windows", "snapping", "layout_picker"];
/// The edge the taskbar is on.
pub const TASKBAR_EDGE: InterfaceKey = &["taskbar", "edge"];
/// How many rows the taskbar is.
pub const TASKBAR_ROWS: InterfaceKey = &["taskbar", "rows"];
/// Whether the taskbar hides until the pointer touches its edge.
pub const TASKBAR_AUTO_HIDE: InterfaceKey = &["taskbar", "auto_hide"];
/// What the taskbar shows.
pub const TASKBAR_WIDGETS: InterfaceKey = &["taskbar", "widgets"];
/// How the taskbar's clock writes the time.
pub const CLOCK_FORMAT: InterfaceKey = &["taskbar", "clock", "format"];
/// Whether menus show icons.
pub const MENU_ICONS: InterfaceKey = &["menus", "icons"];
/// Whether lists of windows show each window's icon.
pub const WINDOW_ICONS: InterfaceKey = &["menus", "window_icons"];
/// Whether items that run a program show the program's icon.
pub const INFERRED_ICONS: InterfaceKey = &["menus", "infer_icons"];
/// Whether programs that ask have what is behind them blurred.
pub const BLUR: InterfaceKey = &["blur", "enabled"];

/// Every interface setting, grouped by the table each is in.
pub const KEYS: [InterfaceKey; 15] = [
    TITLEBAR_BUTTONS,
    HANDLE,
    TITLEBAR_ICON,
    FOCUSED_ALPHA,
    UNFOCUSED_ALPHA,
    LAYOUT_PICKER,
    TASKBAR_EDGE,
    TASKBAR_ROWS,
    TASKBAR_AUTO_HIDE,
    TASKBAR_WIDGETS,
    CLOCK_FORMAT,
    MENU_ICONS,
    WINDOW_ICONS,
    INFERRED_ICONS,
    BLUR,
];

/// Returns whether `key` is an interface setting's, or inside one (a
/// titlebar side, `windows.frame.titlebar_buttons.left`).
#[must_use]
pub fn is_interface<Part: AsRef<str>>(key: &[Part]) -> bool {
    KEYS.iter().any(|interface| {
        key.len() >= interface.len()
            && interface
                .iter()
                .zip(key)
                .all(|(wanted, part)| *wanted == part.as_ref())
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_key_is_of_the_interface_if_it_is_one_or_is_inside_one() {
        assert!(is_interface(&["taskbar", "edge"]));
        assert!(is_interface(&[
            "windows",
            "frame",
            "titlebar_buttons",
            "left"
        ]));
        assert!(!is_interface(&["taskbar"]), "the table holds more");
        assert!(!is_interface(&["taskbar", "height"]));
    }
}
