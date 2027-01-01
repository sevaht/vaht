//! Pointer tests.
//!
//! vaht draws the pointer where no host does, and in screenshots that ask for
//! it, from the cursor theme or as its own arrow.

use std::path::Path;

use vaht_test_support::{HeadlessVaht, TestClient, solid_xcursor};

use crate::common::{EXECUTABLE, interface_variant};

/// Where the tests put the pointer.
const POINTER: (u32, u32) = (400, 300);

/// The theme's cursor color.
const CURSOR_COLOR: [u8; 3] = [0xe0, 0x30, 0x30];

#[test]
fn a_screenshot_asking_for_the_pointer_shows_the_themes_cursor() {
    let picture = solid_xcursor(16, CURSOR_COLOR);
    let vaht = HeadlessVaht::start_with_files(
        Path::new(EXECUTABLE),
        &[],
        &[("icons/default/cursors/default", &picture)],
    );
    let mut client = TestClient::connect(vaht.socket());
    client.move_pointer_to(POINTER.0, POINTER.1);
    let shown = client.screenshot_with_pointer();
    // The cursor's hotspot is its middle: it covers 8 pixels each way.
    assert_eq!(shown.rgb(POINTER.0, POINTER.1), CURSOR_COLOR);
    assert_eq!(shown.rgb(POINTER.0 - 8, POINTER.1 - 8), CURSOR_COLOR);
    assert_ne!(shown.rgb(POINTER.0 + 8, POINTER.1 + 8), CURSOR_COLOR);
    let plain = client.screenshot();
    assert_ne!(
        plain.rgb(POINTER.0, POINTER.1),
        CURSOR_COLOR,
        "not asked for"
    );
}

#[test]
fn without_a_cursor_theme_the_pointer_is_vahts_arrow() {
    let vaht = HeadlessVaht::start(Path::new(EXECUTABLE));
    let mut client = TestClient::connect(vaht.socket());
    client.move_pointer_to(POINTER.0, POINTER.1);
    let plain = client.screenshot();
    let shown = client.screenshot_with_pointer();
    // The arrow's tip is at the pointer; its body runs down and right.
    assert_ne!(
        shown.rgb(POINTER.0 + 2, POINTER.1 + 6),
        plain.rgb(POINTER.0 + 2, POINTER.1 + 6),
        "the arrow is drawn"
    );
    assert_eq!(
        shown.rgb(POINTER.0 - 4, POINTER.1 - 4),
        plain.rgb(POINTER.0 - 4, POINTER.1 - 4),
        "nothing above and left of its tip"
    );
}

#[test]
fn the_pointer_shows_resize_arrows_over_the_handle_and_each_grip() {
    const GRIP_COLORS: [(&str, [u8; 3]); 4] = [
        ("default", CURSOR_COLOR),
        ("sw-resize", [0x30, 0xe0, 0x30]),
        ("se-resize", [0x30, 0x30, 0xe0]),
        ("s-resize", [0xe0, 0xe0, 0x30]),
    ];
    let pictures: Vec<(String, Vec<u8>)> = GRIP_COLORS
        .iter()
        .map(|(name, color)| {
            (
                format!("icons/default/cursors/{name}"),
                solid_xcursor(16, *color),
            )
        })
        .collect();
    let files: Vec<(&str, &[u8])> = pictures
        .iter()
        .map(|(path, picture)| (path.as_str(), picture.as_slice()))
        .collect();
    let vaht = HeadlessVaht::start_with_files(
        Path::new(EXECUTABLE),
        &[(
            "settings.toml",
            format!(
                "{}[placement]\nstrategy = \"cascade\"\n",
                interface_variant("windows.frame.handle = true")
            )
            .as_bytes(),
        )],
        &files,
    );
    let mut client = TestClient::connect(vaht.socket());
    client.open_windows(1);
    let content = client
        .screenshot()
        .bounds_of(vaht_test_support::WINDOW_COLOR)
        .expect("the test's window is on the output in its own color");
    // The handle's row, a few pixels inside it.
    let row = content.bottom + 4;
    let middle = u32::midpoint(content.left, content.right);
    for (x, expected, place) in [
        (content.left + 5, "sw-resize", "the left grip"),
        (content.right - 5, "se-resize", "the right grip"),
        (middle, "s-resize", "the handle between"),
        (middle, "default", "the titlebar"),
    ] {
        let y = if expected == "default" {
            content.top - 5
        } else {
            row
        };
        client.move_pointer_to(x, y);
        let shown = client.screenshot_with_pointer();
        let color = GRIP_COLORS
            .iter()
            .find(|(name, _)| *name == expected)
            .map(|(_, color)| *color)
            .expect("GRIP_COLORS has every place's color");
        assert_eq!(shown.rgb(x, y), color, "over {place}");
    }
}
