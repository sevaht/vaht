//! X11 programs through Xwayland.
//!
//! Their windows are managed like any other's, know where they are, close when
//! vaht asks, and their menus show over every window.

use std::os::unix::process::ExitStatusExt as _;
use std::path::Path;
use std::process::Command;
use std::time::{Duration, Instant};

use rstest::rstest;
use vaht_ipc::{Reply, WindowDescription};
use vaht_test_support::{
    BUTTON_LEFT, BUTTON_RIGHT, Bounds, ClipboardManager, HeadlessVaht, Selection, StateChange,
    TestClient, WINDOW_COLOR, X11Client, XSetting, keys,
};

use crate::common::EXECUTABLE;

/// The X window's color.
const X_COLOR: [u8; 3] = [0x40, 0xb0, 0x60];

/// The X menu's color.
const MENU_COLOR: [u8; 3] = [0xd0, 0x80, 0x20];

/// The X window's size.
const X_SIZE: (u16, u16) = (200, 120);

/// A headless vaht with Xwayland, an X11 program, and a Wayland client
/// for screenshots.
struct XDesktop {
    /// The compositor.
    vaht: HeadlessVaht,
    /// The X11 program.
    x11: X11Client,
    /// Takes screenshots.
    wayland: TestClient,
}

impl XDesktop {
    /// Starts vaht with Xwayland, windows cascading from the top left.
    fn new() -> Self {
        Self::with_files(&[("settings.toml", b"[placement]\nstrategy = \"cascade\"\n")])
    }

    /// Starts vaht with Xwayland and the configuration `files`.
    fn with_files(files: &[(&str, &[u8])]) -> Self {
        let vaht = HeadlessVaht::start_with_xwayland(Path::new(EXECUTABLE), files);
        let x11 = X11Client::connect(&vaht.x_display());
        let wayland = TestClient::connect(vaht.socket());
        Self { vaht, x11, wayland }
    }

    /// Returns the windows `vaht windows` lists.
    fn windows(&self) -> Vec<WindowDescription> {
        let output = Command::new(EXECUTABLE)
            .args(["--json", "windows"])
            .env(vaht_ipc::SOCKET_VARIABLE, self.vaht.ipc_socket())
            .output()
            .expect("vaht runs");
        let reply: Reply =
            serde_json::from_slice(&output.stdout).expect("vaht prints one JSON reply");
        let Reply::Windows { windows } = reply else {
            panic!("not a window list: {reply:?}");
        };
        windows
    }

    /// Runs `command` on the focused window, as `vaht run` does.
    fn run(&self, command: &[&str]) {
        let output = Command::new(EXECUTABLE)
            .args(["run"])
            .args(command)
            .env(vaht_ipc::SOCKET_VARIABLE, self.vaht.ipc_socket())
            .output()
            .expect("vaht runs");
        assert!(output.status.success(), "{output:?}");
    }

    /// Waits until the screen shows `color`, and returns where.
    ///
    /// It waits for vaht to draw between looks, since Xwayland draws a moment
    /// after a window maps.
    fn wait_for_color(&mut self, color: [u8; 3]) -> Bounds {
        for _ in 0..50 {
            let drawn = self.vaht.logged_count("frame drawn");
            if let Some(bounds) = self.wayland.screenshot().bounds_of(color) {
                return bounds;
            }
            self.vaht.wait_for_logged("frame drawn", drawn + 1);
        }
        panic!("{color:?} never showed");
    }

    /// Waits until the screen shows `color` at `point`, waiting for vaht to
    /// draw between looks; returns whether it did.
    fn wait_for_color_at(&mut self, point: (u32, u32), color: [u8; 3]) -> bool {
        self.wait_for_color_like(point, |shown| shown == color)
    }

    /// Waits until `is_wanted` says yes to the color at `point`, as
    /// [`Self::wait_for_color_at`] does.
    fn wait_for_color_like(
        &mut self,
        point: (u32, u32),
        is_wanted: impl Fn([u8; 3]) -> bool,
    ) -> bool {
        for _ in 0..50 {
            let drawn = self.vaht.logged_count("frame drawn");
            if is_wanted(self.wayland.screenshot().rgb(point.0, point.1)) {
                return true;
            }
            self.vaht.wait_for_logged("frame drawn", drawn + 1);
        }
        false
    }

    /// Opens the X window and waits until vaht shows it; returns it.
    fn open_window(&mut self) -> u32 {
        let window = self
            .x11
            .open_window(X_SIZE, X_COLOR, "an X program", "xprogram");
        self.vaht.wait_for_logged("placed first", 1);
        window
    }
}

#[test]
fn xwayland_does_not_inherit_the_signals_vaht_blocks() {
    let desktop = XDesktop::new();
    let status = desktop
        .vaht
        .child_status("Xwayland")
        .expect("vaht's Xwayland is running");
    assert_eq!(
        status.field("SigBlk:"),
        Some("0000000000000000"),
        "programs must not inherit the signals vaht blocks"
    );
}

#[test]
fn an_x11_window_is_listed_with_its_title_and_class() {
    let mut desktop = XDesktop::new();
    let _window = desktop.open_window();
    let windows = desktop.windows();
    assert_eq!(windows.len(), 1, "{windows:?}");
    assert_eq!(windows[0].title, "an X program");
    assert_eq!(windows[0].app_id, "xprogram");
}

#[test]
fn an_x11_window_shows_framed_where_it_believes_it_is() {
    let mut desktop = XDesktop::new();
    let window = desktop.open_window();
    let shown = desktop.wait_for_color(X_COLOR);
    // Its content is where the X server says the window is, so an X
    // program's menus open where they should.
    let expected = (
        i16::try_from(shown.left).expect("the test's numbers fit the type"),
        i16::try_from(shown.top).expect("the test's numbers fit the type"),
    );
    assert_eq!(desktop.x11.wait_for_position(window, expected), expected);
    assert_eq!(
        (shown.right - shown.left + 1, shown.bottom - shown.top + 1),
        (u32::from(X_SIZE.0), u32::from(X_SIZE.1))
    );
    assert!(shown.top > 0, "a titlebar is above it");
}

#[test]
fn closing_an_x11_window_asks_its_program() {
    let mut desktop = XDesktop::new();
    let window = desktop.open_window();
    desktop.run(&["close"]);
    assert!(
        desktop.x11.wait_for_close_request(window),
        "the program was asked through WM_DELETE_WINDOW"
    );
}

#[test]
fn an_x11_menu_shows_over_the_windows() {
    let mut desktop = XDesktop::new();
    let _window = desktop.open_window();
    let shown = desktop.wait_for_color(X_COLOR);
    let corner = (
        i16::try_from(shown.left + 10).expect("the test's numbers fit the type"),
        i16::try_from(shown.top + 10).expect("the test's numbers fit the type"),
    );
    let _menu = desktop.x11.open_menu((corner, (60, 40)), MENU_COLOR);
    let menu = desktop.wait_for_color(MENU_COLOR);
    assert_eq!((menu.left, menu.top), (shown.left + 10, shown.top + 10));
}

#[test]
fn an_x11_menu_shows_what_it_draws_after_it_appears() {
    const REDRAWN: [u8; 3] = [0x30, 0x60, 0xd0];
    const REDRAWN_AGAIN: [u8; 3] = [0xd0, 0x30, 0x90];
    let mut desktop = XDesktop::new();
    let menu = desktop.x11.open_menu(((50, 50), (60, 40)), MENU_COLOR);
    desktop.wait_for_color(MENU_COLOR);
    // Xwayland sends a window's next picture only once told its last one
    // showed (a frame callback): Steam's menus showed their first, black.
    desktop.x11.repaint(menu, REDRAWN);
    desktop.wait_for_color(REDRAWN);
    desktop.x11.repaint(menu, REDRAWN_AGAIN);
    desktop.wait_for_color(REDRAWN_AGAIN);
}

#[test]
fn a_transparent_x11_menu_shows_what_is_under_it() {
    let mut desktop = XDesktop::new();
    let _window = desktop.open_window();
    let shown = desktop.wait_for_color(X_COLOR);
    let corner = (
        i16::try_from(shown.left + 10).expect("the test's numbers fit the type"),
        i16::try_from(shown.top + 10).expect("the test's numbers fit the type"),
    );
    // Chromium's menus start out transparent: no black square.
    let _menu = desktop
        .x11
        .open_translucent_menu((corner, (60, 40)), [0xff, 0xff, 0xff, 0]);
    desktop.vaht.wait_for_logged("an X11 menu mapped", 1);
    let middle = (shown.left + 40, shown.top + 30);
    assert!(
        desktop.wait_for_color_at(middle, X_COLOR),
        "the window shows through the menu"
    );
}

#[test]
fn keys_typed_reach_the_focused_x11_window() {
    let mut desktop = XDesktop::new();
    let window = desktop.open_window();
    let _ = desktop.wait_for_color(X_COLOR);
    desktop.wayland.type_text("a");
    assert!(
        desktop.x11.wait_for_key_press(window),
        "the X program has the keyboard, through X's input focus"
    );
}

/// The X window's size as rectangles: a ring 20 pixels wide around a hole.
const RING: [(i16, i16, u16, u16); 4] = [
    (0, 0, 200, 20),
    (0, 100, 200, 20),
    (0, 20, 20, 80),
    (180, 20, 20, 80),
];

#[test]
fn a_shaped_x11_window_shows_only_its_shape() {
    let mut desktop = XDesktop::new();
    let window = desktop.open_window();
    let shown = desktop.wait_for_color(X_COLOR);
    let middle = (shown.left + 100, shown.top + 60);
    let band = (shown.left + 5, shown.top + 60);
    desktop.x11.shape(window, &RING);
    assert!(
        desktop.wait_for_color_at(band, X_COLOR),
        "the band shows the window"
    );
    let screenshot = desktop.wayland.screenshot();
    assert_ne!(
        screenshot.rgb(middle.0, middle.1),
        X_COLOR,
        "the hole shows what is below"
    );
}

#[test]
fn a_shape_of_many_rectangles_is_clipped_exactly() {
    let mut desktop = XDesktop::new();
    let window = desktop.open_window();
    let shown = desktop.wait_for_color(X_COLOR);
    // A hundred one-pixel rows, every other row of the window: far more
    // rectangles than fluxland drew before giving up.
    let rows: Vec<(i16, i16, u16, u16)> = (0..100).map(|row| (0, row * 2, 200, 1)).collect();
    desktop.x11.shape(window, &rows);
    let shape_row = (shown.left + 50, shown.top + 40);
    let gap_row = (shown.left + 50, shown.top + 41);
    assert!(desktop.wait_for_color_at(shape_row, X_COLOR));
    let screenshot = desktop.wayland.screenshot();
    assert_ne!(
        screenshot.rgb(gap_row.0, gap_row.1),
        X_COLOR,
        "the rows between show through"
    );
    // Deep in the list, the 60th row shows and the gap above it does not.
    assert_eq!(screenshot.rgb(shown.left + 50, shown.top + 118), X_COLOR);
    assert_ne!(screenshot.rgb(shown.left + 50, shown.top + 117), X_COLOR);
}

#[test]
fn a_click_goes_to_the_x11_window_vaht_shows_on_top() {
    let mut desktop = XDesktop::new();
    let lower = desktop
        .x11
        .open_window(X_SIZE, X_COLOR, "the lower", "lower");
    desktop.vaht.wait_for_logged("placed first", 1);
    let upper = desktop
        .x11
        .open_window(X_SIZE, MENU_COLOR, "the upper", "upper");
    desktop.vaht.wait_for_logged("placed first", 2);
    desktop.wait_for_color(MENU_COLOR);
    let lower_at = desktop.x11.position_of(lower);
    let upper_at = desktop.x11.position_of(upper);
    let width = i16::try_from(X_SIZE.0).expect("a small width");
    let height = i16::try_from(X_SIZE.1).expect("a small height");
    // Where both show their contents: the upper over the lower's corner.
    let overlap = (upper_at.0 + 10, upper_at.1 + 10);
    assert!(
        overlap.0 < lower_at.0 + width && overlap.1 < lower_at.1 + height,
        "the windows overlap: {lower_at:?} {upper_at:?}"
    );
    // Where only the lower shows: the lower's bottom left corner.
    let clear = (lower_at.0 + 5, lower_at.1 + height - 5);
    assert!(
        clear.0 < upper_at.0 - 8 || clear.1 > upper_at.1 + height,
        "the lower has a part the upper leaves clear: {lower_at:?} {upper_at:?}"
    );
    // A click on the lower's clear part raises it over the upper, in vaht's
    // stacking.
    let point = |(x, y): (i16, i16)| (u32::try_from(x).unwrap(), u32::try_from(y).unwrap());
    let (x, y) = point(clear);
    desktop.wayland.click(x, y, BUTTON_LEFT);
    assert!(desktop.x11.wait_for_button_presses(lower, 1));
    assert!(
        desktop.wait_for_color_at(point((upper_at.0 + 10, upper_at.1 + 10)), X_COLOR),
        "the lower window shows over the upper"
    );
    // A click where both are goes to the one on top, which is now the lower.
    let (x, y) = point(overlap);
    desktop.wayland.click(x, y, BUTTON_LEFT);
    assert!(
        desktop.x11.wait_for_button_presses(lower, 2),
        "the window shown on top took the click"
    );
    assert_eq!(
        desktop.x11.button_presses_of(upper),
        0,
        "the window shown beneath took none"
    );
}

#[test]
fn a_click_in_a_hole_goes_to_the_window_below() {
    let mut desktop = XDesktop::new();
    desktop.wayland.open_windows(1);
    let below = desktop.wait_for_color(WINDOW_COLOR);
    let window = desktop.open_window();
    let shown = desktop.wait_for_color(X_COLOR);
    desktop.x11.shape(window, &RING);
    assert!(desktop.wait_for_color_at((shown.left + 5, shown.top + 60), X_COLOR));
    // The hole's middle, over the window below.
    let hole = (shown.left + 100, shown.top + 60);
    assert!(
        hole.0 <= below.right && hole.1 <= below.bottom,
        "the windows overlap at the hole: {below:?} {shown:?}"
    );
    desktop.wayland.click(hole.0, hole.1, BUTTON_LEFT);
    let focused: Vec<_> = desktop
        .windows()
        .into_iter()
        .filter(|window| window.is_focused)
        .map(|window| window.app_id)
        .collect();
    assert_eq!(
        focused,
        ["vaht.test"],
        "the Wayland window below took the click"
    );
}

#[test]
fn an_x11_window_that_draws_its_own_frame_gets_none() {
    let mut desktop = XDesktop::new();
    let _window = desktop
        .x11
        .open_self_decorated_window(X_SIZE, X_COLOR, "frameless");
    desktop.vaht.wait_for_logged("placed first", 1);
    let shown = desktop.wait_for_color(X_COLOR);
    let screenshot = desktop.wayland.screenshot();
    let desktop_color = screenshot.rgb(2, 2);
    assert_eq!(
        screenshot.rgb(shown.left - 1, shown.top - 1),
        desktop_color,
        "no border at its corner"
    );
    assert_eq!(
        screenshot.rgb(shown.left + 50, shown.top - 5),
        desktop_color,
        "no titlebar above it"
    );
}

#[test]
fn an_x11_window_moving_itself_sees_the_pointer_where_it_is() {
    let mut desktop = XDesktop::new();
    let window = desktop.open_window();
    let shown = desktop.wait_for_color(X_COLOR);
    let grip = (shown.left + 20, shown.top + 20);
    let to_x = |value: u32| i16::try_from(value).expect("the test's numbers fit the type");
    desktop.wayland.move_pointer_to(grip.0, grip.1);
    desktop.wayland.press(BUTTON_LEFT);
    // Its own title bar dragged: the program asks vaht to move it.
    let started = desktop.vaht.logged_count("drag started");
    desktop
        .x11
        .request_move(window, (to_x(grip.0), to_x(grip.1)));
    desktop.vaht.wait_for_logged("drag started", started + 1);
    let moved_to = (grip.0 + 150, grip.1 + 40);
    desktop.wayland.move_pointer_to(moved_to.0, moved_to.1);
    let corner = (to_x(shown.left + 150), to_x(shown.top + 40));
    assert_eq!(desktop.x11.wait_for_position(window, corner), corner);
    // Once the X server has the window where it went, it has the pointer
    // where it is too, so nothing that slid under the drag's start seems
    // hovered (fluxland's ROTK launcher issue). Without the fix it stays
    // at the drag's start; Xwayland takes vaht's motion a moment after
    // vaht sends it, so the test waits for it.
    let expected = (to_x(moved_to.0), to_x(moved_to.1));
    assert_eq!(
        desktop.x11.wait_for_pointer(expected),
        expected,
        "during the drag"
    );
    desktop.wayland.release(BUTTON_LEFT);
    assert_eq!(desktop.x11.wait_for_pointer(expected), expected, "after it");
}

#[test]
fn an_x11_window_asking_twice_to_be_moved_is_still_moved() {
    let mut desktop = XDesktop::new();
    let window = desktop.open_window();
    let shown = desktop.wait_for_color(X_COLOR);
    let grip = (shown.left + 20, shown.top + 20);
    let to_x = |value: u32| i16::try_from(value).expect("the test's numbers fit the type");
    desktop.wayland.move_pointer_to(grip.0, grip.1);
    desktop.wayland.press(BUTTON_LEFT);
    // Steam asks twice for each drag of its title bar.
    let started = desktop.vaht.logged_count("drag started");
    for _ in 0..2 {
        desktop
            .x11
            .request_move(window, (to_x(grip.0), to_x(grip.1)));
    }
    desktop.vaht.wait_for_logged("drag started", started + 2);
    desktop.wayland.move_pointer_to(grip.0 + 150, grip.1 + 40);
    let corner = (to_x(shown.left + 150), to_x(shown.top + 40));
    assert_eq!(desktop.x11.wait_for_position(window, corner), corner);
    desktop.wayland.release(BUTTON_LEFT);
}

#[test]
fn an_x11_window_resized_by_vaht_keeps_the_new_size() {
    let mut desktop = XDesktop::new();
    let window = desktop.open_window();
    desktop.wait_for_color(X_COLOR);
    desktop.run(&["resize-to", "300", "200"]);
    assert_eq!(desktop.x11.wait_for_size(window, (300, 200)), (300, 200));
    // Focus moving to another window settles every window again: this
    // one keeps its size rather than flickering back to the old one.
    desktop.wayland.open_windows(1);
    desktop.vaht.wait_for_logged("placed first", 2);
    assert_eq!(desktop.x11.wait_for_size(window, (300, 200)), (300, 200));
}

#[test]
fn an_x11_window_shows_the_icon_it_sets_on_its_titlebar() {
    const ICON: [u8; 3] = [0xff, 0xff, 0x00];
    let mut desktop = XDesktop::new();
    let window = desktop.open_window();
    let content = desktop.wait_for_color(X_COLOR);
    desktop.x11.set_icon(window, 32, ICON);
    let metrics = vaht_test_support::BUILT_IN_METRICS;
    let point = (
        content.left + metrics.titlebar_height / 2,
        content.top - metrics.border_width - metrics.titlebar_height / 2,
    );
    assert!(
        desktop.wait_for_color_at(point, ICON),
        "the icon shows left of the title"
    );
}

#[test]
fn autostart_programs_find_xwayland_in_display() {
    let files =
        tempfile::tempdir().expect("the system's temporary directory takes new directories");
    let seen = files.path().join("display");
    let script = format!(
        "#!/bin/sh\nprintf %s \"$DISPLAY\" > '{0}.part'; mv '{0}.part' '{0}'\n",
        seen.display()
    );
    let vaht = HeadlessVaht::start_with_xwayland(
        Path::new(EXECUTABLE),
        &[("autostart", script.as_bytes())],
    );
    let display = vaht_test_support::wait_for_file(&seen, |_| true);
    assert_eq!(
        display,
        vaht.x_display(),
        "an X program in the startup script finds X"
    );
}

#[test]
fn x_resources_named_in_the_settings_are_loaded_for_x_programs() {
    let vaht = HeadlessVaht::start_with_xwayland(
        Path::new(EXECUTABLE),
        &[
            ("settings.toml", b"[xwayland]\nresources = \"Xresources\"\n"),
            (
                "Xresources",
                b"XTerm*faceName: DejaVu Sans Mono\nXft.dpi: 96\n",
            ),
        ],
    );
    let x11 = X11Client::connect(&vaht.x_display());
    let resources = x11.resources();
    assert!(
        resources.contains("XTerm*faceName: DejaVu Sans Mono"),
        "{resources}"
    );
    assert!(resources.contains("Xft.dpi: 96"), "{resources}");
}

#[test]
fn x_programs_are_told_the_xft_resources_over_xsettings() {
    let vaht = HeadlessVaht::start_with_xwayland(
        Path::new(EXECUTABLE),
        &[
            ("settings.toml", b"[xwayland]\nresources = \"Xresources\"\n"),
            (
                "Xresources",
                b"! GTK ignores these lines but not the XSETTINGS made of them\n\
                  Xft.dpi: 120\nXft.antialias: 1\nXft.hinting: 0\n\
                  Xft.hintstyle: hintslight\nXft.rgba: bgr\nXft.lcdfilter: lcdlight\n\
                  XTerm*faceName: DejaVu Sans Mono\n",
            ),
        ],
    );
    let settings = X11Client::connect(&vaht.x_display())
        .xsettings()
        .expect("vaht publishes settings");
    let text = |value: &str| XSetting::Text(value.to_owned());
    assert_eq!(settings["Xft/DPI"], XSetting::Integer(122_880));
    assert_eq!(settings["Xft/Antialias"], XSetting::Integer(1));
    assert_eq!(settings["Xft/Hinting"], XSetting::Integer(0));
    assert_eq!(settings["Xft/HintStyle"], text("hintslight"));
    assert_eq!(settings["Xft/RGBA"], text("bgr"));
    assert_eq!(settings["Xft/lcdfilter"], text("lcdlight"));
    assert!(
        !settings.contains_key("XTerm*faceName"),
        "only Xft lines are published: {settings:?}"
    );
}

#[test]
fn x_programs_are_told_only_the_cursor_without_resources_or_desktop_settings() {
    let vaht = HeadlessVaht::start_with_xwayland(
        Path::new(EXECUTABLE),
        &[("settings.toml", b"[xwayland]\nresources = false\n")],
    );
    let settings = X11Client::connect(&vaht.x_display())
        .xsettings()
        .expect("vaht publishes settings");
    let names: Vec<&str> = settings.keys().map(String::as_str).collect();
    assert_eq!(names, ["Gtk/CursorThemeName", "Gtk/CursorThemeSize"]);
    assert!(matches!(
        settings["Gtk/CursorThemeName"],
        XSetting::Text(ref name) if !name.is_empty()
    ));
    assert!(matches!(
        settings["Gtk/CursorThemeSize"],
        XSetting::Integer(size) if size > 0
    ));
}

#[test]
fn x_programs_are_told_the_desktops_settings_and_hear_them_change() {
    let vaht = HeadlessVaht::start_with_desktop_settings(
        Path::new(EXECUTABLE),
        &[("settings.toml", b"[xwayland]\nresources = false\n")],
        "[org/gnome/desktop/interface]\n\
         gtk-theme='Raleigh'\nicon-theme='Papirus'\nfont-name='Sans 10'\n\
         font-antialiasing='rgba'\nfont-rgba-order='bgr'\nfont-hinting='slight'\n\
         cursor-theme='TestCursors'\ncursor-size=32\n",
    );
    let x11 = X11Client::connect(&vaht.x_display());
    let text = |value: &str| XSetting::Text(value.to_owned());
    let settings = x11.xsettings().expect("vaht publishes settings");
    assert_eq!(settings["Net/ThemeName"], text("Raleigh"));
    assert_eq!(settings["Net/IconThemeName"], text("Papirus"));
    assert_eq!(settings["Gtk/FontName"], text("Sans 10"));
    assert_eq!(settings["Xft/Antialias"], XSetting::Integer(1));
    assert_eq!(settings["Xft/RGBA"], text("bgr"));
    assert_eq!(settings["Xft/HintStyle"], text("hintslight"));
    assert_eq!(settings["Gtk/CursorThemeName"], text("TestCursors"));
    assert_eq!(settings["Gtk/CursorThemeSize"], XSetting::Integer(32));
    vaht.change_desktop_settings(
        "[org/gnome/desktop/interface]\nicon-theme='Adwaita'\ncursor-theme='Other'\n",
    );
    vaht.wait_for_logged("the desktop's settings are followed", 1);
    let settings = x11.xsettings().expect("vaht publishes settings");
    assert_eq!(settings["Net/IconThemeName"], text("Adwaita"));
    assert_eq!(settings["Gtk/CursorThemeName"], text("Other"));
}

#[test]
fn the_x_resources_override_the_desktops_settings_and_load_again_when_edited() {
    let vaht = HeadlessVaht::start_with_desktop_settings(
        Path::new(EXECUTABLE),
        &[
            ("settings.toml", b"[xwayland]\nresources = \"Xresources\"\n"),
            ("Xresources", b"Xft.hintstyle: hintfull\n"),
        ],
        "[org/gnome/desktop/interface]\n\
         gtk-theme='Raleigh'\nfont-hinting='slight'\nfont-antialiasing='grayscale'\n",
    );
    let mut x11 = X11Client::connect(&vaht.x_display());
    let text = |value: &str| XSetting::Text(value.to_owned());
    // The resources win, once both have been read.
    let settings =
        x11.wait_for_xsettings(|settings| settings.get("Xft/HintStyle") == Some(&text("hintfull")));
    assert_eq!(settings["Net/ThemeName"], text("Raleigh"));
    assert_eq!(settings["Xft/RGBA"], text("none"));

    // Saved as an editor saves: a new file renamed over the old.
    let path = vaht.config_directory().join("Xresources");
    std::fs::write(
        path.with_extension("new"),
        "Xft.rgba: bgr\nProgram*setting: edited\n",
    )
    .expect("the resources are written");
    std::fs::rename(path.with_extension("new"), &path).expect("the resources are saved");
    // Waits for the edit to be told.
    let settings =
        x11.wait_for_xsettings(|settings| settings.get("Xft/RGBA") == Some(&text("bgr")));
    assert_eq!(
        settings["Xft/HintStyle"],
        text("hintslight"),
        "a line taken out leaves the desktop's setting"
    );
    let resources = x11.resources();
    assert!(resources.contains("Program*setting: edited"), "{resources}");
}

#[test]
fn an_x11_program_pastes_what_a_wayland_program_copied() {
    let mut desktop = XDesktop::new();
    let window = desktop.open_window();
    let _ = desktop.wait_for_color(X_COLOR);
    let mut manager = ClipboardManager::connect(desktop.vaht.socket());
    manager.copy(Selection::Clipboard, "from Wayland");
    manager.copy(Selection::Primary, "selected in Wayland");
    let x11 = &mut desktop.x11;
    let (clipboard, primary) = manager.answer_while(|| {
        (
            x11.paste(window, Selection::Clipboard),
            x11.paste(window, Selection::Primary),
        )
    });
    assert_eq!(clipboard.as_deref(), Some("from Wayland"));
    assert_eq!(primary.as_deref(), Some("selected in Wayland"));
}

#[test]
fn a_wayland_program_pastes_what_an_x11_program_copied() {
    let mut desktop = XDesktop::new();
    let window = desktop.open_window();
    let _ = desktop.wait_for_color(X_COLOR);
    let mut manager = ClipboardManager::connect(desktop.vaht.socket());
    desktop.x11.copy(window, Selection::Clipboard, "from X");
    let pasted = desktop
        .x11
        .answer_while(|| manager.wait_for_text(Selection::Clipboard, "from X"));
    assert!(pasted, "the X program's copy reached Wayland");
}

/// Starts vaht with Xwayland and input emulation `policy` (a TOML table body),
/// with an X window open and shown.
///
/// It returns the desktop and the window.
fn emulating_desktop(policy: &str) -> (XDesktop, u32) {
    let settings =
        format!("[placement]\nstrategy = \"cascade\"\n[xwayland.input_emulation]\n{policy}\n");
    let vaht = HeadlessVaht::start_with_xwayland(
        Path::new(EXECUTABLE),
        &[("settings.toml", settings.as_bytes())],
    );
    let x11 = X11Client::connect(&vaht.x_display());
    let wayland = TestClient::connect(vaht.socket());
    let mut desktop = XDesktop { vaht, x11, wayland };
    let window = desktop.open_window();
    let _ = desktop.wait_for_color(X_COLOR);
    (desktop, window)
}

#[test]
fn an_x11_program_allowed_to_emulate_input_types_and_moves_the_pointer() {
    let (mut desktop, window) = emulating_desktop("default = \"allow\"");
    // 38 is "a".
    desktop.x11.emulate_key(38);
    assert!(
        desktop.x11.wait_for_key_press(window),
        "the key went through vaht to the focused window"
    );
    desktop.x11.emulate_motion(150, 90);
    assert_eq!(desktop.x11.wait_for_pointer((150, 90)), (150, 90));
}

#[test]
fn an_x11_program_refused_input_emulation_cannot_type() {
    let (mut desktop, window) = emulating_desktop("default = \"deny\"");
    desktop.x11.emulate_key(38);
    desktop.vaht.wait_for_logged("input emulation refused", 1);
    // A key typed for real comes after the refused one would have.
    desktop.wayland.type_text("b");
    assert!(desktop.x11.wait_for_key_press(window));
    assert_eq!(
        desktop.x11.key_codes_pressed(window),
        [56],
        "only the real \"b\", not the emulated \"a\""
    );
}

#[test]
fn allowing_input_emulation_from_now_on_is_a_setting_save_settings_keeps() {
    let (mut desktop, window) = emulating_desktop("default = \"ask\"");
    desktop.x11.emulate_key(38);
    desktop
        .vaht
        .wait_for_logged("asking whether a program may emulate input", 1);
    // Allow, Allow from now on, Deny, Deny from now on.
    desktop.wayland.type_chord(&[keys::DOWN]);
    desktop.wayland.type_chord(&[keys::DOWN]);
    desktop.wayland.type_chord(&[keys::ENTER]);
    desktop.vaht.wait_for_logged("is_allowed=true", 1);
    desktop.x11.emulate_key(38);
    assert!(desktop.x11.wait_for_key_press(window), "allowed now");

    let output = Command::new(EXECUTABLE)
        .args(["run", "save-settings"])
        .env(vaht_ipc::SOCKET_VARIABLE, desktop.vaht.ipc_socket())
        .output()
        .expect("vaht runs");
    assert!(output.status.success(), "{output:?}");
    let settings = std::fs::read_to_string(desktop.vaht.config_directory().join("settings.toml"))
        .expect("the settings are there");
    assert!(
        settings.contains("[xwayland.input_emulation]\ndefault = \"ask\"\nallow = ["),
        "{settings}"
    );
}

/// Rewrites `settings.toml` of `desktop`'s vaht with `text`, and waits
/// until vaht has read it.
fn rewrite_settings(desktop: &XDesktop, text: &str) {
    let reloads = desktop.vaht.logged_count("configuration reloaded");
    std::fs::write(desktop.vaht.config_directory().join("settings.toml"), text)
        .expect("the settings are written");
    desktop
        .vaht
        .wait_for_logged("configuration reloaded", reloads + 1);
}

#[test]
fn xwayland_turns_off_and_on_again_while_vaht_runs() {
    let mut desktop = XDesktop::new();
    let _window = desktop.open_window();
    assert_eq!(desktop.windows().len(), 1);
    rewrite_settings(
        &desktop,
        "[placement]\nstrategy = \"cascade\"\n[xwayland]\nenabled = false\n",
    );
    assert!(
        desktop.windows().is_empty(),
        "the X11 window goes with Xwayland"
    );
    rewrite_settings(
        &desktop,
        "[placement]\nstrategy = \"cascade\"\n[xwayland]\nenabled = true\n",
    );
    let mut x11 = X11Client::connect(&desktop.vaht.x_display_of_start(2));
    let _again = x11.open_window(X_SIZE, X_COLOR, "an X program again", "xprogram");
    desktop.vaht.wait_for_logged("placed first", 2);
    let windows = desktop.windows();
    assert_eq!(windows.len(), 1, "{windows:?}");
    assert_eq!(windows[0].title, "an X program again");
}

#[test]
fn x_resources_load_again_when_the_setting_changes() {
    let desktop = XDesktop::with_files(&[
        ("settings.toml", b"[xwayland]\nresources = \"First\"\n"),
        ("First", b"Program*setting: first\n"),
        ("Second", b"Program*setting: second\n"),
    ]);
    assert!(desktop.x11.resources().contains("Program*setting: first"));
    rewrite_settings(&desktop, "[xwayland]\nresources = \"Second\"\n");
    let resources = desktop.x11.resources();
    assert!(resources.contains("Program*setting: second"), "{resources}");
    assert!(!resources.contains("first"), "{resources}");
}

#[rstest]
#[case::shaded("_NET_WM_STATE_SHADED")]
#[case::on_every_workspace("_NET_WM_STATE_STICKY")]
#[case::above("_NET_WM_STATE_ABOVE")]
#[case::below("_NET_WM_STATE_BELOW")]
#[case::modal("_NET_WM_STATE_MODAL")]
fn an_x_program_changes_how_its_window_stands(#[case] state: &str) {
    let mut desktop = XDesktop::new();
    let window = desktop.x11.open_window((300, 200), X_COLOR, "x", "x");
    assert_eq!(desktop.windows().len(), 1);
    for change in [StateChange::Add, StateChange::Remove] {
        desktop.x11.request_state(window, state, change);
        assert!(
            desktop.x11.wait_for_state(window, state, change),
            "{change:?} {state}"
        );
    }
}

#[test]
fn an_x_program_shows_the_desktop_and_its_windows_again() {
    let mut desktop = XDesktop::new();
    let window = desktop.x11.open_window((300, 200), X_COLOR, "x", "x");
    for change in [StateChange::Add, StateChange::Remove] {
        desktop.x11.request_showing_desktop(change);
        // Minimized with the desktop shown, and no longer without it.
        assert!(
            desktop
                .x11
                .wait_for_state(window, "_NET_WM_STATE_HIDDEN", change),
            "{change:?}"
        );
    }
}

#[test]
fn an_x_program_brings_its_minimized_window_back() {
    let mut desktop = XDesktop::new();
    let window = desktop.x11.open_window((300, 200), X_COLOR, "x", "x");
    assert_eq!(desktop.windows().len(), 1);
    desktop.run(&["minimize"]);
    let hidden = "_NET_WM_STATE_HIDDEN";
    assert!(desktop.x11.wait_for_state(window, hidden, StateChange::Add));
    desktop.x11.request_unminimize(window);
    assert!(
        desktop
            .x11
            .wait_for_state(window, hidden, StateChange::Remove)
    );
}

#[rstest]
#[case::fullscreen("_NET_WM_STATE_FULLSCREEN")]
#[case::shaded("_NET_WM_STATE_SHADED")]
#[case::on_every_workspace("_NET_WM_STATE_STICKY")]
#[case::above("_NET_WM_STATE_ABOVE")]
fn an_x_program_opens_in_the_state_it_starts_with(#[case] state: &str) {
    let mut desktop = XDesktop::new();
    let window = desktop.x11.open_window_in_state((300, 200), X_COLOR, state);
    // Listed, so placed and told how it stands.
    assert_eq!(desktop.windows().len(), 1);
    assert!(desktop.x11.wait_for_state(window, state, StateChange::Add));
}

#[rstest]
#[case::splash("_NET_WM_WINDOW_TYPE_SPLASH", true)]
#[case::notification("_NET_WM_WINDOW_TYPE_NOTIFICATION", false)]
#[case::dock("_NET_WM_WINDOW_TYPE_DOCK", false)]
#[case::desktop("_NET_WM_WINDOW_TYPE_DESKTOP", false)]
fn an_x_window_of_a_special_type_has_no_frame(#[case] kind: &str, #[case] takes_focus: bool) {
    let mut desktop = XDesktop::new();
    // An ordinary window, which has the focus.
    desktop
        .x11
        .open_window((200, 100), [0x90, 0x30, 0x90], "first", "first");
    assert_eq!(desktop.windows().len(), 1);
    desktop.x11.open_window_of_type((300, 200), X_COLOR, kind);
    let area = desktop.wait_for_color(X_COLOR);
    let around = desktop.wayland.screenshot();
    assert_eq!(
        around.rgb(area.left, area.top.saturating_sub(5)),
        around.rgb(area.left.saturating_sub(5), area.top.saturating_sub(5)),
        "no titlebar over {area:?}"
    );
    let windows = desktop.windows();
    let first = windows.iter().find(|window| window.title == "first");
    assert_eq!(
        first.map(|window| window.is_focused),
        Some(!takes_focus),
        "{windows:?}"
    );
}

#[test]
fn an_x_splash_screen_opens_in_the_middle_of_its_output() {
    let mut desktop = XDesktop::new();
    desktop
        .x11
        .open_window_of_type((300, 200), X_COLOR, "_NET_WM_WINDOW_TYPE_SPLASH");
    let area = desktop.wait_for_color(X_COLOR);
    let screen = desktop.wayland.screenshot();
    let (width, height) = (screen.width(), screen.height());
    assert!(
        u32::midpoint(area.left, area.right).abs_diff(width / 2) <= 1,
        "{area:?} in {width}x{height}"
    );
    // The taskbar takes a strip of the height.
    assert!(
        u32::midpoint(area.top, area.bottom).abs_diff(height / 2) <= 20,
        "{area:?} in {width}x{height}"
    );
}

#[test]
fn x_programs_are_told_which_output_is_primary() {
    let desktop = XDesktop::new();
    assert_eq!(desktop.x11.primary_output().as_deref(), Some("HEADLESS-1"));
}

#[test]
fn a_live_resize_waits_for_an_x_program_to_draw_each_size() {
    let mut desktop =
        XDesktop::with_files(&[("settings.toml", b"[windows]\nopaque_resize = true\n")]);
    let window = desktop
        .x11
        .open_window_counting_repaints((300, 200), X_COLOR);
    let area = desktop.wait_for_color(X_COLOR);
    let start = (area.right - 10, area.bottom - 10);
    desktop.wayland.move_pointer_to(start.0, start.1);
    desktop.wayland.hold_alt();
    desktop.wayland.press(BUTTON_RIGHT);
    let asked = Instant::now();
    desktop.wayland.move_pointer_to(start.0 + 40, start.1 + 30);
    assert_eq!(desktop.x11.wait_for_repaint_requests(window, 1), 1);
    assert_eq!(desktop.x11.wait_for_size(window, (340, 230)), (340, 230));
    // Until it has drawn that, it is not given the next.
    desktop.wayland.move_pointer_to(start.0 + 80, start.1 + 60);
    let held = desktop.x11.size_of(window);
    // Smithay gives a program a second to draw before going on without it,
    // which a loaded machine can take to get this far.
    assert!(
        held == (340, 230) || asked.elapsed() >= Duration::from_secs(1),
        "{held:?}"
    );
    desktop.x11.finish_repaint(window);
    assert_eq!(desktop.x11.wait_for_size(window, (380, 260)), (380, 260));
    desktop.wayland.release(BUTTON_RIGHT);
    desktop.wayland.release_modifiers();
}

#[test]
fn closing_a_hung_x_program_again_offers_to_kill_it() {
    let mut desktop = XDesktop::new();
    // The process the window says it belongs to; it ends by itself if the
    // test fails.
    let mut program = Command::new("sleep").arg("60").spawn().expect("sleep runs");
    desktop
        .x11
        .open_window_ignoring_pings(X_COLOR, program.id());
    desktop.wait_for_color(X_COLOR);
    desktop.run(&["close"]);
    desktop
        .vaht
        .wait_for_logged("a window's program is not responding", 1);
    let windows = desktop.windows();
    assert!(windows[0].is_unresponsive, "{windows:?}");
    desktop.run(&["close"]);
    desktop.wayland.type_chord(&[keys::DOWN]);
    desktop.wayland.type_chord(&[keys::ENTER]);
    let status = program.wait().expect("the program ends");
    assert_eq!(status.signal(), Some(9), "killed: {status:?}");
}

#[test]
fn an_x_program_that_wants_attention_is_marked_until_its_window_is_focused() {
    const DEMANDS: &str = "_NET_WM_STATE_DEMANDS_ATTENTION";
    let mut desktop = XDesktop::new();
    let first = desktop
        .x11
        .open_window((200, 100), [0x90, 0x30, 0x90], "first", "first");
    desktop.x11.open_window((300, 200), X_COLOR, "x", "x");
    desktop.wait_for_color(X_COLOR);
    let wanting = |desktop: &XDesktop| {
        desktop
            .windows()
            .into_iter()
            .filter(|window| window.wants_attention)
            .map(|window| window.title)
            .collect::<Vec<_>>()
    };
    desktop.x11.request_state(first, DEMANDS, StateChange::Add);
    assert!(desktop.x11.wait_for_state(first, DEMANDS, StateChange::Add));
    assert_eq!(wanting(&desktop), ["first"]);
    desktop.run(&["focus-attention"]);
    assert!(
        desktop
            .x11
            .wait_for_state(first, DEMANDS, StateChange::Remove)
    );
    assert_eq!(wanting(&desktop), [""; 0]);
}

#[test]
fn an_x_windows_urgency_hint_marks_it_until_the_program_takes_it_back() {
    const DEMANDS: &str = "_NET_WM_STATE_DEMANDS_ATTENTION";
    let mut desktop = XDesktop::new();
    let first = desktop
        .x11
        .open_window((200, 100), [0x90, 0x30, 0x90], "first", "first");
    desktop.x11.open_window((300, 200), X_COLOR, "x", "x");
    desktop.wait_for_color(X_COLOR);
    desktop.x11.raise_urgency_hint(first);
    assert!(desktop.x11.wait_for_state(first, DEMANDS, StateChange::Add));
    desktop.x11.drop_urgency_hint(first);
    assert!(
        desktop
            .x11
            .wait_for_state(first, DEMANDS, StateChange::Remove)
    );
}

#[test]
fn a_window_wanting_attention_is_amber_in_its_titlebar_buttons_and_taskbar_entry() {
    const DEMANDS: &str = "_NET_WM_STATE_DEMANDS_ATTENTION";
    let mut desktop = XDesktop::new();
    let first = desktop
        .x11
        .open_window((320, 120), [0x30, 0x30, 0x40], "mail", "mail");
    desktop
        .x11
        .open_window((320, 120), X_COLOR, "terminal", "terminal");
    desktop.wait_for_color(X_COLOR);
    let is_amber = |[red, _, blue]: [u8; 3]| red > 0xa0 && blue < 0x50 && red > blue + 0x60;
    // Cascaded from the top left: the first window's titlebar is the top
    // strip, its buttons at the right end, and the taskbar is at the bottom.
    let (label, button, entry) = ((100, 35), (343, 35), (200, 1070));
    let before = desktop.wayland.screenshot();
    for (x, y) in [label, button, entry] {
        assert!(!is_amber(before.rgb(x, y)), "{x},{y} before");
    }
    desktop.x11.request_state(first, DEMANDS, StateChange::Add);
    assert!(desktop.x11.wait_for_state(first, DEMANDS, StateChange::Add));
    for (x, y) in [label, button, entry] {
        assert!(
            desktop.wait_for_color_like((x, y), is_amber),
            "{x},{y} after"
        );
    }
}
