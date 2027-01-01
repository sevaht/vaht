//! Taskbar tests: its window list, its buttons, and the room it keeps,
//! checked by screenshots and clicks. A style of solid colors tells its
//! parts apart.

use std::path::Path;

use vaht_test_support::{
    BUTTON_LEFT, BUTTON_RIGHT, Bounds, HeadlessVaht, Screenshot, TestClient, WINDOW_COLOR,
    solid_png,
};

use crate::common::{EXECUTABLE, interface_variant, refused, run};

/// The taskbar's height in the test style, in pixels.
const HEIGHT: u32 = 20;

/// The most an entry is wide where the tests limit it, in pixels; well
/// inside an entry however wide.
const ENTRY_WIDTH: u32 = 128;

/// The focused window's entry.
const FOCUSED: [u8; 3] = [0xff, 0x00, 0x00];

/// Another window's entry.
const UNFOCUSED: [u8; 3] = [0x00, 0x00, 0xff];

/// The taskbar where nothing else is.
const BACKGROUND: [u8; 3] = [0x00, 0xff, 0x00];

/// A style whose taskbar parts are solid colors, text in the color it is
/// on, so it never shows.
const STYLE: &str = "\
[default]
text_effect = \"none\"
[taskbar]
height = 20
texture = { solid = \"#00ff00\" }
[taskbar.window-list.empty]
texture = { solid = \"#00ff00\" }
[taskbar.window-list.entry.focused]
texture = { solid = \"#ff0000\" }
text_color = \"#ff0000\"
[taskbar.window-list.entry.unfocused]
texture = { solid = \"#0000ff\" }
text_color = \"#0000ff\"
";

/// Returns settings with which the taskbar is a window list alone.
fn window_list_taskbar() -> String {
    interface_variant("taskbar.widgets = [\"window-list\"]")
}

/// Starts vaht with the test style and a taskbar of `widgets`, and a
/// client.
fn start(widgets: &str) -> (HeadlessVaht, TestClient) {
    start_with(widgets, "")
}

/// Starts vaht with the test style, a taskbar of `widgets`, and `settings`.
///
/// More of the taskbar's interface settings can follow the widgets, each on a
/// line.
fn start_with(widgets: &str, settings: &str) -> (HeadlessVaht, TestClient) {
    let variant = interface_variant(&format!("taskbar.widgets = {widgets}"));
    let settings = format!("style = \"test\"\n{variant}{settings}");
    let vaht = HeadlessVaht::start_with_config(
        Path::new(EXECUTABLE),
        &[("settings.toml", &settings), ("styles/test.toml", STYLE)],
    );
    let client = TestClient::connect(vaht.socket());
    (vaht, client)
}

/// Returns the runs of color along the taskbar's middle row, left to right.
///
/// Each is a color and how many pixels it covers.
fn taskbar_runs(screenshot: &Screenshot) -> Vec<([u8; 3], u32)> {
    let y = screenshot.height() - HEIGHT / 2;
    let mut runs: Vec<([u8; 3], u32)> = Vec::new();
    for x in 0..screenshot.width() {
        let color = screenshot.rgb(x, y);
        match runs.last_mut() {
            Some((last, length)) if *last == color => *length += 1,
            _ => runs.push((color, 1)),
        }
    }
    runs
}

#[test]
fn each_window_has_an_entry_and_the_focused_ones_stands_out() {
    let (_vaht, mut client) = start("[\"window-list\"]");
    client.open_windows(2);
    let screenshot = client.screenshot();
    let half = screenshot.width() / 2;
    assert_eq!(
        taskbar_runs(&screenshot),
        [(UNFOCUSED, half), (FOCUSED, half)],
        "in the order they opened, the second focused, sharing the whole list"
    );
}

#[test]
fn entries_limited_in_width_leave_the_rest_of_the_list_empty() {
    let (_vaht, mut client) = start_with(
        "[\"window-list\"]",
        &format!("[taskbar.window_list]\nentry_width = {{ max = {ENTRY_WIDTH} }}\n"),
    );
    client.open_windows(2);
    let runs = taskbar_runs(&client.screenshot());
    assert_eq!(
        runs.iter().take(2).copied().collect::<Vec<_>>(),
        [(UNFOCUSED, ENTRY_WIDTH), (FOCUSED, ENTRY_WIDTH)],
    );
    assert_eq!(runs.get(2).map(|(color, _)| *color), Some(BACKGROUND));
}

#[test]
fn activate_window_list_entry_does_what_clicking_the_entry_does() {
    let (vaht, mut client) = start("[\"window-list\"]");
    client.open_windows(2);
    let run = |command: &str| {
        let output = std::process::Command::new(EXECUTABLE)
            .args(["run", command])
            .env(vaht_ipc::SOCKET_VARIABLE, vaht.ipc_socket())
            .output()
            .expect("vaht runs");
        assert!(output.status.success(), "{output:?}");
    };
    let entries = |client: &mut TestClient| {
        taskbar_runs(&client.screenshot())
            .iter()
            .take(2)
            .map(|(color, _)| *color)
            .collect::<Vec<_>>()
    };
    run("activate-window-list-entry 1");
    assert_eq!(
        entries(&mut client),
        [FOCUSED, UNFOCUSED],
        "the first focused"
    );
    run("activate-window-list-entry 1");
    assert_eq!(
        entries(&mut client),
        [UNFOCUSED, FOCUSED],
        "the focused one minimized, focus passing on"
    );
    assert!(
        refused(&vaht, &["run", "activate-window-list-entry 3"]).contains("no entry 3"),
        "there is no third entry"
    );
    assert_eq!(entries(&mut client), [UNFOCUSED, FOCUSED], "as before");
}

#[test]
fn right_clicking_an_entry_opens_its_windows_menu() {
    // A window menu of one item, which touches a file when chosen.
    let files =
        tempfile::tempdir().expect("the system's temporary directory takes new directories");
    let marker = files.path().join("chosen");
    let menus = format!(
        "[menu.root]\nitems = []\n[menu.workspace]\nitems = []\n\
         [menu.window]\nitems = [{{ label = \"Touch\", command = \"exec touch '{}'\" }}]\n",
        marker.display()
    );
    let settings = format!("style = \"test\"\n{}", window_list_taskbar());
    let vaht = HeadlessVaht::start_with_config(
        Path::new(EXECUTABLE),
        &[
            ("settings.toml", &settings),
            ("styles/test.toml", STYLE),
            ("menus.toml", &menus),
        ],
    );
    let mut client = TestClient::connect(vaht.socket());
    client.open_windows(1);
    let height = client.screenshot().height();
    client.click(ENTRY_WIDTH / 2, height - HEIGHT / 2, BUTTON_RIGHT);
    // Opened at the pointer, which is on the taskbar, the menu is moved up
    // to clear it: its one item sits just above the taskbar.
    // A screenshot waits until the menu is drawn.
    client.screenshot();
    let item = (ENTRY_WIDTH / 2 + 5, height - HEIGHT - 1 - 10);
    client.click(item.0, item.1, BUTTON_LEFT);
    vaht_test_support::wait_for_file(&marker, |_| true);
}

#[test]
fn clicking_an_entry_minimizes_its_focused_window_and_again_restores_it() {
    let (_vaht, mut client) = start("[\"window-list\"]");
    client.open_windows(1);
    let screenshot = client.screenshot();
    let y = screenshot.height() - HEIGHT / 2;
    client.click(ENTRY_WIDTH / 2, y, BUTTON_LEFT);
    let minimized = client.screenshot();
    assert_eq!(minimized.bounds_of(WINDOW_COLOR), None, "minimized");
    assert_eq!(
        taskbar_runs(&minimized).first().map(|(color, _)| *color),
        Some(UNFOCUSED),
        "its entry stays, unfocused"
    );
    client.click(ENTRY_WIDTH / 2, y, BUTTON_LEFT);
    let restored = client.screenshot();
    assert!(restored.bounds_of(WINDOW_COLOR).is_some(), "shown again");
    assert_eq!(
        taskbar_runs(&restored).first().map(|(color, _)| *color),
        Some(FOCUSED)
    );
}

#[test]
fn the_next_workspace_button_shows_the_next_workspace() {
    let (_vaht, mut client) = start("[\"workspace-next\", \"window-list\"]");
    client.open_windows(1);
    let screenshot = client.screenshot();
    client.click(HEIGHT / 2, screenshot.height() - HEIGHT / 2, BUTTON_LEFT);
    let next = client.screenshot();
    assert_eq!(
        next.bounds_of(WINDOW_COLOR),
        None,
        "the window stays on workspace 1"
    );
    assert!(
        !taskbar_runs(&next)
            .iter()
            .any(|(color, _)| *color == FOCUSED || *color == UNFOCUSED),
        "and the list shows workspace 2's windows: none"
    );
}

/// Returns which of `count` entries, sharing the whole window list, is
/// the focused one's, counted from the left.
fn focused_entry(screenshot: &Screenshot, count: u32) -> u32 {
    let mut x = 0;
    let (mut list_start, mut list_end, mut focused) = (None, 0, None);
    for (color, length) in taskbar_runs(screenshot) {
        if color == FOCUSED || color == UNFOCUSED {
            list_start.get_or_insert(x);
            list_end = x + length;
        }
        if color == FOCUSED {
            focused = Some(x);
        }
        x += length;
    }
    let start = list_start.expect("the list shows entries");
    let focused = focused.expect("an entry is focused");
    (focused - start) * count / (list_end - start)
}

#[test]
fn the_window_arrows_go_through_the_window_list_in_its_order() {
    let (_vaht, mut client) = start("[\"window-previous\", \"window-next\", \"window-list\"]");
    client.open_windows(3);
    let bottom = client.screenshot().height() - HEIGHT / 2;
    assert_eq!(focused_entry(&client.screenshot(), 3), 2, "the last opened");
    // The arrows are as wide as the taskbar is tall: previous, then next.
    let (previous, next) = (HEIGHT / 2, HEIGHT + HEIGHT / 2);
    client.click(next, bottom, BUTTON_LEFT);
    assert_eq!(
        focused_entry(&client.screenshot(), 3),
        0,
        "next wraps around"
    );
    client.click(next, bottom, BUTTON_LEFT);
    assert_eq!(focused_entry(&client.screenshot(), 3), 1);
    client.click(previous, bottom, BUTTON_LEFT);
    client.click(previous, bottom, BUTTON_LEFT);
    assert_eq!(
        focused_entry(&client.screenshot(), 3),
        2,
        "previous wraps around"
    );
}

/// Returns how tall the taskbar is: how far up from the screen's bottom
/// its colors reach at its left end.
fn taskbar_height(screenshot: &Screenshot) -> u32 {
    let is_taskbar = |y| [FOCUSED, UNFOCUSED, BACKGROUND].contains(&screenshot.rgb(2, y));
    (0..screenshot.height())
        .take_while(|up| is_taskbar(screenshot.height() - 1 - up))
        .count()
        .try_into()
        .expect("a height fits in u32")
}

/// Maximizes the focused window and returns the lowest row any window's
/// content reaches: the maximized one's.
fn maximize_and_find_bottom(client: &mut TestClient) -> u32 {
    client.type_chord(&[
        vaht_test_support::keys::LEFT_SUPER,
        vaht_test_support::keys::UP,
    ]);
    lowest_window_row(client)
}

/// Returns the lowest row any window's content reaches.
fn lowest_window_row(client: &mut TestClient) -> u32 {
    client
        .screenshot()
        .bounds_of(WINDOW_COLOR)
        .expect("a window shows")
        .bottom
}

#[test]
fn a_taskbar_of_two_rows_wraps_its_list_and_keeps_windows_off_both() {
    let (_vaht, mut client) = start_with("[\"window-list\"]\ntaskbar.rows = 2", "");
    client.open_windows(3);
    let screenshot = client.screenshot();
    assert_eq!(taskbar_height(&screenshot), 2 * HEIGHT);
    // Two entries on the top row, the third, focused, below, as wide.
    let half = screenshot.width() / 2;
    let top_row = screenshot.height() - HEIGHT - HEIGHT / 2;
    assert_eq!(screenshot.rgb(half / 2, top_row), UNFOCUSED);
    assert_eq!(screenshot.rgb(half + half / 2, top_row), UNFOCUSED);
    assert_eq!(
        taskbar_runs(&screenshot),
        [(FOCUSED, half), (BACKGROUND, half)]
    );
    let two_rows = maximize_and_find_bottom(&mut client);
    let (_one_row_vaht, mut one_row_client) = start_with("[\"window-list\"]", "");
    one_row_client.open_windows(3);
    let one_row = maximize_and_find_bottom(&mut one_row_client);
    assert_eq!(
        two_rows,
        one_row - HEIGHT,
        "a maximized window stops above both rows"
    );
}

#[test]
fn an_auto_taskbar_takes_a_row_when_entries_get_too_narrow() {
    // 1920 pixels wide: two entries of 960 fit, three of 640 do not.
    let (_vaht, mut client) = start_with(
        "[\"window-list\"]\ntaskbar.rows = \"auto\"",
        "[taskbar]\nrow_limit = 700\n",
    );
    client.open_windows(2);
    assert_eq!(taskbar_height(&client.screenshot()), HEIGHT);
    let one_row = maximize_and_find_bottom(&mut client);
    client.open_windows(1);
    let screenshot = client.screenshot();
    assert_eq!(taskbar_height(&screenshot), 2 * HEIGHT, "a second row");
    assert_eq!(
        lowest_window_row(&mut client),
        one_row - HEIGHT,
        "the maximized window shrinks to keep off it"
    );
    client.close_windows();
}

#[test]
fn an_auto_taskbar_takes_a_row_at_a_share_of_the_outputs_width() {
    // 1920 pixels wide, so 36% is 691 pixels: two entries of 960 fit, three
    // of 640 do not.
    let (_vaht, mut client) = start_with(
        "[\"window-list\"]\ntaskbar.rows = \"auto\"",
        "[taskbar]\nrow_limit = { percent = 36 }\n",
    );
    client.open_windows(2);
    assert_eq!(taskbar_height(&client.screenshot()), HEIGHT);
    let one_row = maximize_and_find_bottom(&mut client);
    client.open_windows(1);
    let screenshot = client.screenshot();
    assert_eq!(taskbar_height(&screenshot), 2 * HEIGHT, "a second row");
    assert_eq!(
        lowest_window_row(&mut client),
        one_row - HEIGHT,
        "the maximized window shrinks to keep off it"
    );
    client.close_windows();
}

#[test]
fn an_auto_taskbar_takes_a_row_for_so_many_windows() {
    let (_vaht, mut client) = start_with(
        "[\"window-list\"]\ntaskbar.rows = \"auto\"",
        "[taskbar]\nrow_limit = { windows = 2 }\n",
    );
    client.open_windows(2);
    assert_eq!(
        taskbar_height(&client.screenshot()),
        HEIGHT,
        "two fit a row"
    );
    client.open_windows(1);
    assert_eq!(
        taskbar_height(&client.screenshot()),
        2 * HEIGHT,
        "a third takes a second row, however wide they are"
    );
    client.close_windows();
}

#[test]
fn a_taskbar_never_takes_a_row_for_its_tray() {
    let (_vaht, mut client) =
        start_with("[\"window-list\", \"tray\"]\ntaskbar.rows = \"auto\"", "");
    client.open_windows(1);
    assert_eq!(taskbar_height(&client.screenshot()), HEIGHT);
}

#[test]
fn without_a_taskbar_windows_maximize_over_the_whole_output() {
    let vaht = HeadlessVaht::start_with_config(
        Path::new(EXECUTABLE),
        &[("settings.toml", "[taskbar]\nenabled = false\n")],
    );
    let mut client = TestClient::connect(vaht.socket());
    client.open_windows(1);
    client.type_chord(&[
        vaht_test_support::keys::LEFT_SUPER,
        vaht_test_support::keys::UP,
    ]);
    let maximized = client.screenshot();
    let content = maximized
        .bounds_of(WINDOW_COLOR)
        .expect("the test's window is on the output in its own color");
    assert_eq!(
        content.bottom,
        maximized.height() - 1,
        "a maximized window has no border below it"
    );
}

#[test]
fn a_clock_showing_seconds_ticks_each_second() {
    let vaht = HeadlessVaht::start_with_config(
        Path::new(EXECUTABLE),
        &[(
            "settings.toml",
            &interface_variant(
                "taskbar = { widgets = [\"clock\"], clock = { format = \"%H:%M:%S\" } }",
            ),
        )],
    );
    let mut client = TestClient::connect(vaht.socket());
    let before = client.screenshot();
    let taskbar = Bounds {
        left: 0,
        top: before.height() - HEIGHT,
        right: before.width() - 1,
        bottom: before.height() - 1,
    };
    let mut ticks = 0;
    let mut last = before;
    // Three ticks: each re-arms the clock from the tick before it.
    for _ in 0..3 {
        // Time passing is what is tested: this waits for a moment, it does
        // not look for a change (General F9).
        std::thread::sleep(std::time::Duration::from_millis(1_100));
        let now = client.screenshot();
        if now.differs_within(&last, taskbar) {
            ticks += 1;
        }
        last = now;
    }
    assert_eq!(ticks, 3, "the clock's text changed every second");
}

/// The test client's icon, as its desktop entry names it.
const ICON: [u8; 3] = [0xff, 0x00, 0xff];

/// The icon a window names itself.
const NAMED_ICON: [u8; 3] = [0x00, 0xff, 0xff];

/// Starts vaht with the test style, a window list, `settings` added, and an
/// icon for the test client's app id.
///
/// It opens a window.
fn start_with_icon(settings: &str) -> (HeadlessVaht, TestClient) {
    let settings = format!("style = \"test\"\n{}{settings}", window_list_taskbar());
    let png = solid_png(32, ICON);
    let named_png = solid_png(32, NAMED_ICON);
    let vaht = HeadlessVaht::start_with_files(
        Path::new(EXECUTABLE),
        &[
            ("settings.toml", settings.as_bytes()),
            ("styles/test.toml", STYLE.as_bytes()),
        ],
        &[
            (
                "applications/vaht.test.desktop",
                b"[Desktop Entry]\nName=Test\nIcon=vaht-test-icon\n",
            ),
            ("icons/hicolor/32x32/apps/vaht-test-icon.png", &png),
            ("icons/hicolor/32x32/apps/vaht-named-icon.png", &named_png),
        ],
    );
    let mut client = TestClient::connect(vaht.socket());
    client.open_windows(1);
    (vaht, client)
}

#[test]
fn an_entry_shows_its_application_s_icon_left_of_its_title() {
    let (_vaht, mut client) = start_with_icon("");
    let screenshot = client.screenshot();
    let middle = screenshot.height() - HEIGHT / 2;
    assert_eq!(screenshot.rgb(0, middle), FOCUSED, "the entry's edge");
    assert_eq!(screenshot.rgb(1, middle), ICON, "the icon, a pixel in");
    assert_eq!(
        screenshot.rgb(HEIGHT - 2, middle),
        ICON,
        "as tall as the bar, less a pixel each side"
    );
    assert_eq!(
        screenshot.rgb(HEIGHT, middle),
        FOCUSED,
        "then the entry again"
    );
    assert_eq!(
        screenshot.rgb(9, screenshot.height() - HEIGHT),
        FOCUSED,
        "a pixel above it"
    );
}

#[test]
fn entries_can_leave_icons_out() {
    let (_vaht, mut client) = start_with_icon("[taskbar.window_list]\nicons = false\n");
    let screenshot = client.screenshot();
    assert_eq!(screenshot.rgb(9, screenshot.height() - HEIGHT / 2), FOCUSED);
}

#[test]
fn the_icon_a_window_names_comes_before_its_application_s() {
    let (_vaht, mut client) = start_with_icon("");
    client.name_window_icons("vaht-named-icon");
    let screenshot = client.screenshot();
    assert_eq!(
        screenshot.rgb(9, screenshot.height() - HEIGHT / 2),
        NAMED_ICON
    );
}

#[test]
fn an_auto_hiding_taskbar_shows_at_its_edge_and_hides_when_left() {
    let (vaht, mut client) = start_with(
        "[\"window-list\"]\ntaskbar.auto_hide = true",
        "[taskbar]\nauto_hide_delay_milliseconds = 50\n",
    );
    let bottom_middle = |screenshot: &Screenshot| {
        screenshot.rgb(screenshot.width() / 2, screenshot.height() - HEIGHT / 2)
    };
    let hidden = client.screenshot();
    assert_ne!(bottom_middle(&hidden), BACKGROUND, "hidden at first");
    let (width, height) = (hidden.width(), hidden.height());
    client.move_pointer_to(width / 2, height - 1);
    assert_eq!(
        bottom_middle(&client.screenshot()),
        BACKGROUND,
        "shown at the edge"
    );
    client.move_pointer_to(width / 2, height / 2);
    vaht.wait_for_logged("taskbar hidden", 1);
    assert_ne!(
        bottom_middle(&client.screenshot()),
        BACKGROUND,
        "hidden again once the pointer left"
    );
}

#[test]
fn a_narrower_taskbar_sits_where_it_is_aligned() {
    let (_vaht, mut client) = start_with(
        "[\"window-list\"]",
        "[taskbar]\nwidth_percent = 50\nalign = \"right\"\n",
    );
    let screenshot = client.screenshot();
    let row = screenshot.height() - HEIGHT / 2;
    let half = screenshot.width() / 2;
    assert_ne!(
        screenshot.rgb(half - 1, row),
        BACKGROUND,
        "the left half is free"
    );
    assert_eq!(
        screenshot.rgb(half, row),
        BACKGROUND,
        "the bar starts halfway"
    );
    assert_eq!(screenshot.rgb(screenshot.width() - 1, row), BACKGROUND);
}

#[test]
fn a_window_s_drawn_icon_is_shown() {
    const DRAWN_ICON: [u8; 3] = [0xff, 0xff, 0x00];
    let (_vaht, mut client) = start_with_icon("");
    client.draw_window_icons(16, DRAWN_ICON);
    let screenshot = client.screenshot();
    assert_eq!(
        screenshot.rgb(9, screenshot.height() - HEIGHT / 2),
        DRAWN_ICON,
        "the picture the window drew, before its application's icon"
    );
}

#[test]
fn a_drawn_icon_with_an_empty_name_is_shown_as_drawn() {
    // Wine's Wayland driver names every icon "" as well as drawing it, which
    // is no name: the picture shows, not the nothing the name finds.
    const DRAWN_ICON: [u8; 3] = [0xff, 0xff, 0x00];
    let (_vaht, mut client) = start_with_icon("");
    client.draw_window_icons_with_empty_name(16, DRAWN_ICON);
    let screenshot = client.screenshot();
    assert_eq!(
        screenshot.rgb(9, screenshot.height() - HEIGHT / 2),
        DRAWN_ICON
    );
}

#[test]
fn a_title_too_long_for_its_entry_shows_in_a_tooltip_until_a_click() {
    let settings = format!(
        "{}[taskbar.tooltips]\ndelay_milliseconds = 10\n\
         [taskbar.window_list]\nentry_width = {{ max = 30 }}\n",
        window_list_taskbar()
    );
    let vaht =
        HeadlessVaht::start_with_config(Path::new(EXECUTABLE), &[("settings.toml", &settings)]);
    let mut client = TestClient::connect(vaht.socket());
    client.open_windows(1);
    let height = client.screenshot().height();
    let pointer = (15, height - HEIGHT / 2);
    // Inside the tooltip's bottom padding: it is above the pointer, and
    // kept on the output at its left edge.
    let spot = (3, pointer.1 - 13);
    let before = client.screenshot().rgb(spot.0, spot.1);
    client.move_pointer_to(pointer.0, pointer.1);
    vaht.wait_for_logged("tooltip shown", 1);
    let shown = client.screenshot().rgb(spot.0, spot.1);
    assert_eq!(shown, [0, 0, 0], "the built-in tooltip is black");
    assert_ne!(before, shown);
    client.press(BUTTON_RIGHT);
    client.release(BUTTON_RIGHT);
    assert_eq!(
        client.screenshot().rgb(spot.0, spot.1),
        before,
        "a click hides it"
    );
}

/// Returns the first window-list entry's color on each of two outputs'
/// taskbars.
///
/// vaht starts on two outputs (800 × 600, then 640 × 480) with the test style,
/// a window list taskbar on every output listing `windows`, and one window open
/// on the first output.
fn every_output_with(windows: &str) -> ([u8; 3], [u8; 3]) {
    let settings = format!(
        "style = \"test\"\n{}[taskbar]\non_every_output = true\nwindows = \"{windows}\"\n",
        window_list_taskbar()
    );
    let vaht = HeadlessVaht::start_with_outputs(
        Path::new(EXECUTABLE),
        "800x600,640x480",
        &[
            ("settings.toml", settings.as_bytes()),
            ("styles/test.toml", STYLE.as_bytes()),
        ],
    );
    let mut client = TestClient::connect(vaht.socket());
    client.open_windows(1);
    let first_entry = |client: &mut TestClient, output: &str| {
        let screenshot = client.screenshot_of(output);
        screenshot.rgb(5, screenshot.height() - HEIGHT / 2)
    };
    (
        first_entry(&mut client, "HEADLESS-1"),
        first_entry(&mut client, "HEADLESS-2"),
    )
}

#[test]
fn a_fullscreen_window_covers_only_its_own_output_s_taskbar() {
    let settings = format!(
        "style = \"test\"\n{}[taskbar]\non_every_output = true\nwindows = \"all\"\n",
        window_list_taskbar()
    );
    let vaht = HeadlessVaht::start_with_outputs(
        Path::new(EXECUTABLE),
        "800x600,640x480",
        &[
            ("settings.toml", settings.as_bytes()),
            ("styles/test.toml", STYLE.as_bytes()),
        ],
    );
    let mut client = TestClient::connect(vaht.socket());
    client.open_windows(1);
    client.make_window_fullscreen(0);
    let spot = |client: &mut TestClient, output: &str| {
        let screenshot = client.screenshot_of(output);
        screenshot.rgb(5, screenshot.height() - HEIGHT / 2)
    };
    assert_eq!(
        spot(&mut client, "HEADLESS-1"),
        WINDOW_COLOR,
        "the window is over its own output's taskbar"
    );
    assert_eq!(
        spot(&mut client, "HEADLESS-2"),
        FOCUSED,
        "the other output's taskbar stays, with the window in its list"
    );
}

#[test]
fn a_window_over_the_fullscreen_one_brings_the_taskbar_back() {
    // Alt+Tab from a fullscreen game to a small window: the taskbar shows,
    // though the small window does not reach it.
    let settings = format!(
        "style = \"test\"\n{}[taskbar]\nwindows = \"all\"\n",
        window_list_taskbar()
    );
    let vaht = HeadlessVaht::start_with_files(
        Path::new(EXECUTABLE),
        &[
            ("settings.toml", settings.as_bytes()),
            ("styles/test.toml", STYLE.as_bytes()),
        ],
        &[],
    );
    let mut client = TestClient::connect(vaht.socket());
    client.open_windows(2);
    client.make_window_fullscreen(0);
    let screenshot = client.screenshot();
    assert_ne!(
        screenshot.rgb(5, screenshot.height() - HEIGHT / 2),
        WINDOW_COLOR,
        "the window over the fullscreen one is on top, so the taskbar shows"
    );
}

#[test]
fn every_output_can_have_a_taskbar_listing_all_windows_or_its_own() {
    assert_eq!(
        every_output_with("all"),
        (FOCUSED, FOCUSED),
        "both list the window"
    );
    assert_eq!(
        every_output_with("own-output"),
        (FOCUSED, BACKGROUND),
        "only the window's own output lists it"
    );
}

/// Starts vaht with the test style, a taskbar of the window list, and its
/// interface variant `raised`, along the top, shown by `scope`: an output or a
/// workspace.
///
/// And a client with a window open.
fn start_with_raised_on(scope: &str) -> (HeadlessVaht, TestClient) {
    let settings = format!(
        "style = \"test\"\n{}[interface.{scope}]\nvariant = \"raised\"\n\
         [interface_variants.raised]\nparent = \"mine\"\ntaskbar.edge = \"top\"\n",
        window_list_taskbar()
    );
    let vaht = HeadlessVaht::start_with_config(
        Path::new(EXECUTABLE),
        &[("settings.toml", &settings), ("styles/test.toml", STYLE)],
    );
    let mut client = TestClient::connect(vaht.socket());
    client.open_windows(1);
    (vaht, client)
}

/// Returns the edges the taskbar shows along, of top and bottom.
fn taskbar_edges(screenshot: &Screenshot) -> (bool, bool) {
    let is_taskbar = |y| [FOCUSED, UNFOCUSED, BACKGROUND].contains(&screenshot.rgb(2, y));
    (
        is_taskbar(HEIGHT / 2),
        is_taskbar(screenshot.height() - HEIGHT / 2),
    )
}

#[test]
fn an_outputs_own_interface_variant_puts_its_taskbar_on_another_edge() {
    let (_vaht, mut client) = start_with_raised_on("outputs.HEADLESS-1");
    assert_eq!(
        taskbar_edges(&client.screenshot()),
        (true, false),
        "the output's own edge"
    );
}

#[test]
fn a_workspaces_own_interface_variant_moves_the_taskbar_while_it_shows() {
    let (vaht, mut client) = start_with_raised_on("workspaces.2");
    assert_eq!(taskbar_edges(&client.screenshot()), (false, true));
    run(&vaht, &["workspace 2"]);
    client.open_windows(1);
    client.type_chord(&[
        vaht_test_support::keys::LEFT_SUPER,
        vaht_test_support::keys::UP,
    ]);
    let screenshot = client.screenshot();
    assert_eq!(taskbar_edges(&screenshot), (true, false), "workspace 2's");
    let maximized = screenshot
        .bounds_of(WINDOW_COLOR)
        .expect("the test's window is on the output in its own color");
    assert!(
        maximized.top >= HEIGHT,
        "kept off the taskbar at the top: {maximized:?}"
    );
    run(&vaht, &["workspace 1"]);
    assert_eq!(
        taskbar_edges(&client.screenshot()),
        (false, true),
        "back at the bottom"
    );
}

/// The face of a button of the user's own.
const BUTTON_FACE: [u8; 3] = [0xff, 0xff, 0x00];

/// The color of the test button while it is pressed.
const BUTTON_PRESSED: [u8; 3] = [0xff, 0x00, 0xff];

/// Starts vaht with a taskbar along `edge` of one button, labeled `Menu`.
///
/// Its left click opens the root menu, its right click touches `marker`, and
/// its wheel turned down moves to the next workspace.
fn start_with_button(edge: &str, marker: &Path) -> (HeadlessVaht, TestClient) {
    let style = format!(
        "{STYLE}[taskbar.text-button]\ntexture = {{ solid = \"#ffff00\" }}\n\
         text_color = \"#ffff00\"\npadding = [0, 20, 0, 20]\n\
         [taskbar.text-button.pressed]\ntexture = {{ solid = \"#ff00ff\" }}\n\
         text_color = \"#ff00ff\"\n"
    );
    let settings = format!(
        "style = \"test\"\n{}[taskbar.buttons.menu]\nlabel = \"Menu\"\n\
         [taskbar.buttons.menu.clicks]\nLeft = \"root-menu\"\n\
         Right = \"exec touch '{}'\"\nScrollDown = \"workspace next\"\n",
        interface_variant(&format!(
            "taskbar = {{ edge = \"{edge}\", widgets = [\"button:menu\", \"window-list\"] }}"
        )),
        marker.display()
    );
    let menus = "[menu.root]\nitems = [{ label = \"Nothing\", command = \"raise\" }]\n\
                 [menu.workspace]\nitems = []\n[menu.window]\nitems = []\n";
    let vaht = HeadlessVaht::start_with_config(
        Path::new(EXECUTABLE),
        &[
            ("settings.toml", &settings),
            ("styles/test.toml", &style),
            ("menus.toml", menus),
        ],
    );
    let client = TestClient::connect(vaht.socket());
    (vaht, client)
}

/// Starts vaht with F1 bound to `click-button root-menu`.
///
/// It shows vaht's own root menu button on the taskbar along the bottom if
/// `is_shown`.
fn start_with_root_menu_key(is_shown: bool) -> (HeadlessVaht, TestClient) {
    start_with_bindings(is_shown, "[keys]\nF1 = \"click-button root-menu\"\n")
}

/// Starts vaht with `bindings`, and vaht's own root menu button on the
/// taskbar along the bottom if `is_shown`.
fn start_with_bindings(is_shown: bool, bindings: &str) -> (HeadlessVaht, TestClient) {
    let style = format!(
        "{STYLE}[taskbar.text-button]\ntexture = {{ solid = \"#ffff00\" }}\n\
         text_color = \"#ffff00\"\npadding = [0, 20, 0, 20]\n\
         [taskbar.text-button.pressed]\ntexture = {{ solid = \"#ff00ff\" }}\n\
         text_color = \"#ff00ff\"\n"
    );
    let widgets = if is_shown {
        "[\"button:root-menu\", \"window-list\"]"
    } else {
        "[\"window-list\"]"
    };
    let settings = format!(
        "style = \"test\"\n{}",
        interface_variant(&format!("taskbar.widgets = {widgets}"))
    );
    let menus = "[menu.root]\nitems = [{ label = \"Nothing\", command = \"raise\" }]\n\
                 [menu.workspace]\nitems = []\n[menu.window]\nitems = []\n";
    let vaht = HeadlessVaht::start_with_config(
        Path::new(EXECUTABLE),
        &[
            ("settings.toml", &settings),
            ("styles/test.toml", &style),
            ("menus.toml", menus),
            ("bindings.toml", bindings),
        ],
    );
    let client = TestClient::connect(vaht.socket());
    (vaht, client)
}

#[test]
fn click_button_opens_the_menu_at_the_button_which_is_drawn_pressed() {
    let (_vaht, mut client) = start_with_root_menu_key(true);
    let closed = client.screenshot();
    let row = closed.height() - HEIGHT / 2;
    assert_eq!(closed.rgb(5, row), BUTTON_FACE, "the button is at the left");
    client.press_key(vaht_test_support::keys::F1);
    client.release_key(vaht_test_support::keys::F1);
    let open = client.screenshot();
    let (left, _, _, bottom) =
        changed_off_the_taskbar(&closed, &open, "bottom").expect("a menu opened");
    assert_eq!(left, 0, "level with the button's left side");
    assert_eq!(bottom, closed.height() - HEIGHT - 1, "against the taskbar");
    assert_eq!(open.rgb(5, row), BUTTON_PRESSED, "the button is pressed");
    client.press_key(vaht_test_support::keys::ESCAPE);
    client.release_key(vaht_test_support::keys::ESCAPE);
    assert_eq!(client.screenshot().rgb(5, row), BUTTON_FACE, "closed again");
}

#[test]
fn click_button_with_the_button_on_no_taskbar_opens_the_menu_at_the_pointer() {
    let (_vaht, mut client) = start_with_root_menu_key(false);
    client.move_pointer_to(300, 200);
    let closed = client.screenshot();
    client.press_key(vaht_test_support::keys::F1);
    client.release_key(vaht_test_support::keys::F1);
    let open = client.screenshot();
    let (left, top, ..) = changed_off_the_taskbar(&closed, &open, "bottom").expect("a menu opened");
    assert_eq!((left, top), (300, 200), "its corner is at the pointer");
}

/// Presses `key` and lets go of it, with nothing between.
fn tap(client: &mut TestClient, key: u32) {
    client.press_key(key);
    client.release_key(key);
}

#[test]
fn tapping_super_opens_the_menu_at_the_button_and_tapping_again_closes_it() {
    let (_vaht, mut client) =
        start_with_bindings(true, "[modifiers]\nSuper = \"click-button root-menu\"\n");
    let closed = client.screenshot();
    let row = closed.height() - HEIGHT / 2;
    tap(&mut client, vaht_test_support::keys::LEFT_SUPER);
    let open = client.screenshot();
    let (left, ..) = changed_off_the_taskbar(&closed, &open, "bottom").expect("a menu opened");
    assert_eq!(left, 0, "level with the button's left side");
    assert_eq!(open.rgb(5, row), BUTTON_PRESSED, "the button is pressed");
    tap(&mut client, vaht_test_support::keys::LEFT_SUPER);
    let again = client.screenshot();
    assert_eq!(changed_off_the_taskbar(&closed, &again, "bottom"), None);
    assert_eq!(again.rgb(5, row), BUTTON_FACE, "and let go");
}

#[test]
fn tapping_super_with_the_root_menu_opens_it_at_the_pointer() {
    let (_vaht, mut client) = start_with_bindings(false, "[modifiers]\nSuper = \"root-menu\"\n");
    client.move_pointer_to(300, 200);
    let closed = client.screenshot();
    tap(&mut client, vaht_test_support::keys::LEFT_SUPER);
    let open = client.screenshot();
    let (left, top, ..) = changed_off_the_taskbar(&closed, &open, "bottom").expect("a menu opened");
    assert_eq!((left, top), (300, 200), "its corner is at the pointer");
}

#[test]
fn super_used_as_a_modifier_or_with_the_mouse_is_no_tap() {
    let (_vaht, mut client) = start_with_bindings(
        false,
        "[keys]\n\"Super+T\" = \"exec true\"\n[modifiers]\nSuper = \"root-menu\"\n",
    );
    client.move_pointer_to(300, 200);
    let closed = client.screenshot();
    client.press_key(vaht_test_support::keys::LEFT_SUPER);
    client.press_key(vaht_test_support::keys::LETTER_T);
    client.release_key(vaht_test_support::keys::LETTER_T);
    client.release_key(vaht_test_support::keys::LEFT_SUPER);
    let after_chord = client.screenshot();
    assert_eq!(
        changed_off_the_taskbar(&closed, &after_chord, "bottom"),
        None
    );
    client.press_key(vaht_test_support::keys::LEFT_SUPER);
    client.scroll(300, 200, 1);
    client.release_key(vaht_test_support::keys::LEFT_SUPER);
    let after_wheel = client.screenshot();
    assert_eq!(
        changed_off_the_taskbar(&closed, &after_wheel, "bottom"),
        None
    );
}

/// Returns the pixels that differ between `before` and `after` anywhere but
/// the taskbar's rows.
///
/// The rows are at `edge` of the output; it is what a menu covers.
fn changed_off_the_taskbar(
    before: &Screenshot,
    after: &Screenshot,
    edge: &str,
) -> Option<(u32, u32, u32, u32)> {
    let rows = match edge {
        "top" => HEIGHT..before.height(),
        _ => 0..before.height() - HEIGHT,
    };
    let mut bounds: Option<(u32, u32, u32, u32)> = None;
    for y in rows {
        for x in 0..before.width() {
            if before.rgb(x, y) != after.rgb(x, y) {
                let (left, top, right, bottom) = bounds.unwrap_or((x, y, x, y));
                bounds = Some((left.min(x), top.min(y), right.max(x), bottom.max(y)));
            }
        }
    }
    bounds
}

#[rstest::rstest]
#[case::below_a_top_taskbar("top")]
#[case::above_a_bottom_taskbar("bottom")]
fn a_button_opens_its_menu_against_the_taskbar_and_again_closes_it(#[case] edge: &str) {
    let files =
        tempfile::tempdir().expect("the system's temporary directory takes new directories");
    let (_vaht, mut client) = start_with_button(edge, &files.path().join("touched"));
    let closed = client.screenshot();
    let row = match edge {
        "top" => HEIGHT / 2,
        _ => closed.height() - HEIGHT / 2,
    };
    assert_eq!(closed.rgb(5, row), BUTTON_FACE, "the button is at the left");
    client.click(10, row, BUTTON_LEFT);
    let open = client.screenshot();
    let (left, top, _, bottom) =
        changed_off_the_taskbar(&closed, &open, edge).expect("a menu opened");
    assert_eq!(left, 0, "level with the button's left side");
    match edge {
        "top" => assert_eq!(top, HEIGHT, "against the taskbar's bottom"),
        _ => assert_eq!(bottom, closed.height() - HEIGHT - 1, "against its top"),
    }
    assert_eq!(
        open.rgb(5, row),
        BUTTON_PRESSED,
        "the button stays pressed while its menu is up"
    );
    client.click(10, row, BUTTON_LEFT);
    let again = client.screenshot();
    assert_eq!(
        again.rgb(5, row),
        BUTTON_FACE,
        "and lets go when the menu closes"
    );
    assert_eq!(
        changed_off_the_taskbar(&closed, &again, edge),
        None,
        "closed"
    );
}

/// A button made as the Output Settings window makes one shows on the taskbar
/// and opens its menu.
///
/// It is made by the edits that window sends.
#[test]
fn a_button_made_by_the_edits_the_window_sends_opens_its_menu() {
    let style = format!(
        "{STYLE}[taskbar.text-button]\ntexture = {{ solid = \"#ffff00\" }}\n\
         text_color = \"#ffff00\"\npadding = [0, 20, 0, 20]\n"
    );
    let menus = "[menu.root]\nitems = [{ label = \"Nothing\", command = \"raise\" }]\n\
                 [menu.workspace]\nitems = []\n[menu.window]\nitems = []\n";
    let vaht = HeadlessVaht::start_with_config(
        Path::new(EXECUTABLE),
        &[
            (
                "settings.toml",
                &format!(
                    "style = \"test\"\n{}",
                    interface_variant("taskbar.edge = \"top\"")
                ),
            ),
            ("styles/test.toml", &style),
            ("menus.toml", menus),
        ],
    );
    let mut client = TestClient::connect(vaht.socket());
    let row = HEIGHT / 2;
    assert_ne!(
        client.screenshot().rgb(5, row),
        BUTTON_FACE,
        "no button yet"
    );
    let edit = |key: &str, value: serde_json::Value| vaht_ipc::ConfigEdit::Set {
        path: vaht_ipc::ConfigPath::parse(key).expect("the test's key is well-formed"),
        value,
    };
    let reply = vaht_ipc::Client::connect(&vaht.ipc_socket())
        .expect("a started test vaht takes IPC connections")
        .request(&vaht_ipc::Request::ConfigEdit {
            file: vaht_ipc::ConfigFile::Settings,
            edits: vec![
                edit(
                    "taskbar.buttons.menu",
                    serde_json::json!({ "label": "Menu", "clicks": { "Left": "root-menu" } }),
                ),
                edit(
                    "interface_variants.mine.taskbar.widgets",
                    serde_json::json!(["button:menu", "window-list"]),
                ),
            ],
        })
        .expect("a started test vaht answers requests");
    assert_eq!(reply, vaht_ipc::Reply::Done {});
    let closed = client.screenshot();
    assert_eq!(closed.rgb(5, row), BUTTON_FACE, "the button is at the left");
    client.click(10, row, BUTTON_LEFT);
    let open = client.screenshot();
    assert!(
        changed_off_the_taskbar(&closed, &open, "top").is_some(),
        "its menu opened"
    );
}

#[test]
fn a_button_runs_what_each_mouse_button_and_the_wheel_are_given() {
    let files =
        tempfile::tempdir().expect("the system's temporary directory takes new directories");
    let marker = files.path().join("touched");
    let (_vaht, mut client) = start_with_button("bottom", &marker);
    client.open_windows(1);
    let screenshot = client.screenshot();
    let row = screenshot.height() - HEIGHT / 2;
    client.click(10, row, BUTTON_RIGHT);
    vaht_test_support::wait_for_file(&marker, |_| true);
    client.scroll(10, row, 1);
    assert_eq!(
        client.screenshot().bounds_of(WINDOW_COLOR),
        None,
        "the wheel moved to the next workspace"
    );
}
