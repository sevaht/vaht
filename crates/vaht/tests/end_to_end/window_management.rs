//! Window management tests: maximizing, snapping, fullscreen, minimizing,
//! workspaces and window cycling, driven through vaht's built-in bindings
//! and checked by screenshots.
//!
//! Every test uses the built-in `bindings.toml`, so it also checks that the
//! defaults bind what they say; only the placement is set, to cascade.

use std::path::Path;
use std::process::Command;

use vaht_ipc::{Reply, WindowDescription};
use vaht_test_support::{
    BUILT_IN_METRICS, BUTTON_LEFT, BUTTON_RIGHT, Bounds, DragEnd, HeadlessVaht, KeyboardFocus,
    Screenshot, TestClient, TheToplevel, WINDOW_COLOR, WINDOW_SIZE, keys,
};

use crate::common::{EXECUTABLE, message};

/// How far each new window is placed from the one before, in pixels.
const CASCADE_STEP: u32 = 32;

/// A headless vaht with one client and its windows.
struct Desktop {
    /// The compositor.
    _vaht: HeadlessVaht,
    /// The client owning the windows.
    client: TestClient,
}

impl Desktop {
    /// Starts vaht with its built-in bindings and opens `count` windows,
    /// cascaded so that they overlap and their stacking shows.
    fn with_windows(count: usize) -> Self {
        Self::with_settings(count, "")
    }

    /// Starts vaht as [`Self::with_windows`] does, with `settings` (more of
    /// `settings.toml`) too.
    fn with_settings(count: usize, settings: &str) -> Self {
        let settings = format!("[placement]\nstrategy = \"cascade\"\n{settings}");
        let vaht =
            HeadlessVaht::start_with_config(Path::new(EXECUTABLE), &[("settings.toml", &settings)]);
        let mut client = TestClient::connect(vaht.socket());
        client.open_windows(count);
        Self {
            _vaht: vaht,
            client,
        }
    }

    /// Takes a screenshot.
    fn screenshot(&mut self) -> Screenshot {
        self.client.screenshot()
    }

    /// Returns where the windows' content is on screen, if any is.
    fn content(&mut self) -> Option<Bounds> {
        self.screenshot().bounds_of(WINDOW_COLOR)
    }

    /// Types `chord`, such as Super+Up.
    fn type_chord(&mut self, chord: &[u32]) {
        self.client.type_chord(chord);
    }
}

/// Returns the part of `screenshot`'s output windows maximize and tile in:
/// all of it but the taskbar.
const fn usable_output(screenshot: &Screenshot) -> Bounds {
    Bounds {
        bottom: screenshot.height() - 1 - BUILT_IN_METRICS.taskbar_height,
        ..whole_output(screenshot)
    }
}

/// Returns the whole of `screenshot`'s output.
const fn whole_output(screenshot: &Screenshot) -> Bounds {
    Bounds {
        left: 0,
        top: 0,
        right: screenshot.width() - 1,
        bottom: screenshot.height() - 1,
    }
}

#[test]
fn snap_step_up_maximizes_and_down_restores() {
    let mut desktop = Desktop::with_windows(1);
    let floating = desktop.content().expect("the window is shown");

    desktop.type_chord(&[keys::LEFT_SUPER, keys::UP]);
    let maximized = desktop.screenshot();
    assert_eq!(
        maximized.bounds_of(WINDOW_COLOR),
        Some(BUILT_IN_METRICS.content_within_borderless(usable_output(&maximized))),
        "the frame fills the output, but for the taskbar; it has no borders"
    );

    desktop.type_chord(&[keys::LEFT_SUPER, keys::DOWN]);
    assert_eq!(desktop.content(), Some(floating), "back where it was");
}

#[test]
fn dragging_a_maximized_window_by_its_top_pixel_drags_it_rather_than_resizing() {
    let mut desktop = Desktop::with_windows(1);
    let floating = desktop.content().expect("the window is shown");
    desktop.type_chord(&[keys::LEFT_SUPER, keys::UP]);
    let maximized = desktop.content().expect("the window is shown");
    // The frame's top border line, at the output's top edge.
    let top = (maximized.left + (maximized.right - maximized.left) / 2, 0);
    desktop.client.drag(top, (top.0, top.1 + 120), BUTTON_LEFT);
    let dragged = desktop.content().expect("the window is shown");
    let size = |bounds: Bounds| (bounds.right - bounds.left, bounds.bottom - bounds.top);
    assert_eq!(
        size(dragged),
        size(floating),
        "restored to its own size to be moved, not resized"
    );
    assert!(dragged.top > maximized.top, "moved down: {dragged:?}");
}

/// Returns whether `point` is over the frame `content` is in, borders and
/// titlebar included.
fn is_over_frame_of(content: Bounds, point: (u32, u32)) -> bool {
    let metrics = BUILT_IN_METRICS;
    (content.left - metrics.border_width..=content.right + metrics.border_width).contains(&point.0)
        && (content.top - metrics.above_content()..=content.bottom + metrics.below_content())
            .contains(&point.1)
}

#[test]
fn a_border_moves_a_floating_window() {
    let mut desktop = Desktop::with_windows(1);
    let before = desktop.content().expect("the window is shown");
    let left_border = (
        before.left - BUILT_IN_METRICS.border_width,
        u32::midpoint(before.top, before.bottom),
    );
    desktop.client.drag(
        left_border,
        (left_border.0 + 150, left_border.1 + 80),
        BUTTON_LEFT,
    );
    let after = desktop.content().expect("the window is shown");
    assert_eq!(
        (after.left - before.left, after.top - before.top),
        (150, 80),
        "moved by as much as the pointer"
    );
}

#[test]
fn a_border_drag_low_in_a_maximized_window_restores_it_under_the_pointer() {
    // With borders shown while maximized: they are the Fluxbox ones.
    let mut desktop = Desktop::with_settings(
        1,
        "[windows.frame]\nhide_outer_borders_when_maximized = false\n",
    );
    desktop.type_chord(&[keys::LEFT_SUPER, keys::UP]);
    let usable = usable_output(&desktop.screenshot());
    // The left border near the bottom corner: a restored window that kept
    // its top would be shorter than the pointer is low, and be left behind.
    let from = (0, usable.bottom - 15);
    let to = (from.0 + 200, from.1 - 60);
    desktop.client.drag(from, to, BUTTON_LEFT);
    let dragged = desktop.content().expect("the window is shown");
    assert!(
        is_over_frame_of(dragged, to),
        "the pointer at {to:?} is not over the window {dragged:?}"
    );
}

#[test]
fn an_alt_drag_low_in_a_maximized_window_keeps_the_pointer_in_the_window_it_restores() {
    let mut desktop = Desktop::with_windows(1);
    desktop.type_chord(&[keys::LEFT_SUPER, keys::UP]);
    let maximized = desktop.content().expect("the window is shown");
    let usable = usable_output(&desktop.screenshot());
    let from = (maximized.left + 100, usable.bottom - 15);
    let to = (from.0 + 60, from.1 - 40);
    desktop.client.hold_alt();
    desktop.client.drag(from, to, BUTTON_LEFT);
    desktop.client.release_modifiers();
    let dragged = desktop.content().expect("the window is shown");
    assert!(
        dragged.bottom < maximized.bottom,
        "restored to a smaller size: {dragged:?}"
    );
    assert!(
        is_over_frame_of(dragged, to),
        "the pointer at {to:?} is not over the window {dragged:?}"
    );
}

#[test]
fn a_press_on_the_titlebar_keeps_the_window_top_where_it_was_when_restoring() {
    // Grabbed by the titlebar, a window's restored top stays at the top of
    // the area it was maximized in, as it always did.
    let mut desktop = Desktop::with_windows(1);
    desktop.type_chord(&[keys::LEFT_SUPER, keys::UP]);
    let maximized = desktop.content().expect("the window is shown");
    let titlebar = (
        maximized.left + (maximized.right - maximized.left) / 2,
        BUILT_IN_METRICS.titlebar_height / 2,
    );
    desktop
        .client
        .drag(titlebar, (titlebar.0 + 30, titlebar.1), BUTTON_LEFT);
    let dragged = desktop.content().expect("the window is shown");
    assert_eq!(
        dragged.top - BUILT_IN_METRICS.above_content(),
        maximized.top - BUILT_IN_METRICS.titlebar_height - BUILT_IN_METRICS.border_width,
        "the frame has the same top: {dragged:?}"
    );
}

#[test]
fn a_maximized_window_has_no_borders_to_press_and_the_edge_reaches_its_content() {
    let mut desktop = Desktop::with_windows(1);
    desktop.type_chord(&[keys::LEFT_SUPER, keys::UP]);
    let maximized = desktop.content().expect("the window is shown");
    let output = usable_output(&desktop.screenshot());
    assert_eq!(
        (maximized.left, maximized.right, maximized.bottom),
        (0, output.right, output.bottom),
        "the content reaches the sides and the bottom"
    );
    // A drag from the sides or the bottom edge is the content's, not the
    // frame's: the window stays as it is.
    for (x, y) in [
        (0, output.bottom / 2),
        (output.right, output.bottom / 2),
        (output.right / 2, output.bottom),
    ] {
        desktop.client.drag((x, y), (x + 40, y - 120), BUTTON_LEFT);
        assert_eq!(
            desktop.content(),
            Some(maximized),
            "dragged from the edge at {x},{y}"
        );
    }
}

#[test]
fn clicking_the_top_of_a_maximized_window_leaves_it_maximized() {
    let mut desktop = Desktop::with_windows(1);
    desktop.type_chord(&[keys::LEFT_SUPER, keys::UP]);
    let maximized = desktop.content().expect("the window is shown");
    // The topmost pixel is the titlebar's.
    let top = (maximized.left + (maximized.right - maximized.left) / 2, 0);
    desktop.client.move_pointer_to(top.0, top.1);
    desktop.client.press(BUTTON_LEFT);
    desktop.client.release(BUTTON_LEFT);
    assert_eq!(desktop.content(), Some(maximized), "a click restored it");
}

#[test]
fn twitching_the_pointer_a_pixel_or_two_on_the_top_of_a_maximized_window_is_not_a_drag() {
    let mut desktop = Desktop::with_windows(1);
    desktop.type_chord(&[keys::LEFT_SUPER, keys::UP]);
    let maximized = desktop.content().expect("the window is shown");
    let top = (maximized.left + (maximized.right - maximized.left) / 2, 0);
    desktop.client.move_pointer_to(top.0, top.1);
    desktop.client.press(BUTTON_LEFT);
    desktop.client.move_pointer_to(top.0 + 2, top.1);
    desktop.client.release(BUTTON_LEFT);
    assert_eq!(desktop.content(), Some(maximized), "a twitch restored it");
}

#[test]
fn a_window_dragged_along_with_a_drag_follows_the_pointer_and_stays_where_dropped() {
    // A browser's tab dragged out: the new window rides the drag. The
    // dragged window is the lower right of the two, so it sets the
    // windows' bottom right corner.
    let mut desktop = Desktop::with_windows(2);
    let first = desktop.content().expect("the windows show");
    let bottom_right = |desktop: &mut Desktop| {
        let shown = desktop.content().expect("the windows show");
        (shown.right, shown.bottom)
    };
    let (width, height) = WINDOW_SIZE;
    let corner_at = |left: u32, top: u32| (left + width - 1, top + height - 1);
    desktop.client.drag_window_along(
        (0, 1),
        (10, 10),
        (first.left + 5, first.top + 5),
        (400, 350),
    );
    assert_eq!(
        bottom_right(&mut desktop),
        corner_at(390, 340),
        "held at its offset under the pointer"
    );
    desktop.client.move_pointer_to(500, 450);
    assert_eq!(
        bottom_right(&mut desktop),
        corner_at(490, 440),
        "following the pointer"
    );
    desktop.client.release(BUTTON_LEFT);
    desktop.client.move_pointer_to(100, 100);
    assert_eq!(
        bottom_right(&mut desktop),
        corner_at(490, 440),
        "left where it was let go"
    );
}

#[test]
fn a_window_dragged_along_is_dropped_not_canceled_where_no_window_takes_the_drop() {
    // A browser's tab let go over the desktop, or another program: the
    // program that dragged the window out must be told the drop was
    // performed, or it takes the window back as a canceled drag.
    let mut desktop = Desktop::with_windows(2);
    let first = desktop.content().expect("the windows show");
    desktop.client.drag_window_along(
        (0, 1),
        (10, 10),
        (first.left + 5, first.top + 5),
        (700, 500),
    );
    desktop.client.release(BUTTON_LEFT);
    assert_eq!(desktop.client.drag_end(), DragEnd::Dropped);
}

#[test]
fn snap_step_left_fills_the_left_half_and_right_undoes_it() {
    let mut desktop = Desktop::with_windows(1);
    let floating = desktop.content().expect("the window is shown");

    desktop.type_chord(&[keys::LEFT_SUPER, keys::LEFT]);
    let snapped = desktop.screenshot();
    let output = usable_output(&snapped);
    let left_half = Bounds {
        right: snapped.width() / 2 - 1,
        ..output
    };
    assert_eq!(
        snapped.bounds_of(WINDOW_COLOR),
        Some(BUILT_IN_METRICS.content_within(left_half))
    );

    desktop.type_chord(&[keys::LEFT_SUPER, keys::RIGHT]);
    assert_eq!(desktop.content(), Some(floating));
}

#[test]
fn snap_step_down_minimizes_and_up_restores_while_super_is_held() {
    let mut desktop = Desktop::with_windows(1);
    let floating = desktop.content().expect("the window is shown");

    desktop.client.press_key(keys::LEFT_SUPER);
    desktop.type_chord(&[keys::DOWN]);
    assert_eq!(desktop.content(), None, "minimized");
    desktop.type_chord(&[keys::UP]);
    desktop.client.release_key(keys::LEFT_SUPER);
    assert_eq!(desktop.content(), Some(floating), "restored, not maximized");
}

#[test]
fn fullscreen_covers_the_whole_output_without_a_frame() {
    let mut desktop = Desktop::with_windows(1);
    let floating = desktop.content().expect("the window is shown");

    desktop.type_chord(&[keys::LEFT_ALT, keys::F11]);
    let fullscreen = desktop.screenshot();
    assert_eq!(
        fullscreen.bounds_of(WINDOW_COLOR),
        Some(whole_output(&fullscreen)),
        "over the taskbar too"
    );

    desktop.type_chord(&[keys::LEFT_ALT, keys::F11]);
    assert_eq!(desktop.content(), Some(floating));
}

#[test]
fn the_maximize_button_maximizes() {
    let mut desktop = Desktop::with_windows(1);
    let content = desktop.content().expect("the window is shown");
    // The buttons are squares at the titlebar's right end: maximize is the
    // second from the right.
    let titlebar_middle =
        content.top - BUILT_IN_METRICS.border_width - BUILT_IN_METRICS.titlebar_height / 2;
    let maximize =
        content.right + 1 - BUILT_IN_METRICS.titlebar_height - BUILT_IN_METRICS.titlebar_height / 2;
    desktop.client.click(maximize, titlebar_middle, BUTTON_LEFT);
    let maximized = desktop.screenshot();
    assert_eq!(
        maximized.bounds_of(WINDOW_COLOR),
        Some(BUILT_IN_METRICS.content_within_borderless(usable_output(&maximized)))
    );
}

#[test]
fn a_window_that_chose_another_size_than_asked_is_not_asked_for_the_old_one_again() {
    let mut desktop = Desktop::with_windows(1);
    let before = desktop.content().expect("the window is shown");
    let from = (before.right - 20, before.bottom - 20);
    desktop.client.hold_alt();
    desktop
        .client
        .drag(from, (from.0 + 200, from.1 + 100), BUTTON_RIGHT);
    desktop.client.release_modifiers();
    desktop.client.draw_window_at(0, (200, 150));
    let chosen = desktop.content().expect("the window is shown");
    // Another workspace and back: focus is lost and regained, each told the
    // window with a size.
    desktop.type_chord(&[keys::LEFT_SUPER, keys::F2]);
    desktop.type_chord(&[keys::LEFT_SUPER, keys::F1]);
    assert_eq!(desktop.content(), Some(chosen));
}

#[test]
fn a_window_is_told_how_large_it_can_be_on_its_output() {
    let mut desktop = Desktop::with_windows(1);
    let usable = usable_output(&desktop.screenshot());
    let metrics = BUILT_IN_METRICS;
    let room = (
        usable.right + 1 - 2 * metrics.border_width,
        usable.bottom + 1 - metrics.above_content() - metrics.below_content(),
    );
    assert_eq!(desktop.client.told(0).bounds, Some(room));
}

#[test]
fn a_window_is_told_when_it_is_out_of_sight() {
    let mut desktop = Desktop::with_windows(1);
    assert!(!desktop.client.told(0).is_suspended);
    desktop.type_chord(&[keys::LEFT_SUPER, keys::F2]);
    assert!(desktop.client.told(0).is_suspended, "on another workspace");
    desktop.type_chord(&[keys::LEFT_SUPER, keys::F1]);
    assert!(!desktop.client.told(0).is_suspended, "shown again");
}

#[test]
fn a_window_that_asks_for_its_window_menu_gets_it() {
    let mut desktop = Desktop::with_windows(1);
    let content = desktop.content().expect("the window is shown");
    let at = (content.left + 40, content.top + 40);
    desktop.client.ask_for_window_menu(0, at, (40, 40));
    let [red, green, blue] = WINDOW_COLOR;
    assert_ne!(
        desktop.screenshot().rgb(at.0 + 10, at.1 + 30),
        [red, green, blue],
        "the menu covers the window from where it asked"
    );
}

#[test]
fn a_window_goes_fullscreen_on_the_output_it_names() {
    let vaht = HeadlessVaht::start_with_outputs(Path::new(EXECUTABLE), "800x600,640x480", &[]);
    let mut client = TestClient::connect(vaht.socket());
    client.open_windows(1);
    client.make_window_fullscreen_on(0, "HEADLESS-2");
    let shown = client.screenshot_of("HEADLESS-2").bounds_of(WINDOW_COLOR);
    assert_eq!(
        shown,
        Some(Bounds {
            left: 0,
            top: 0,
            right: 639,
            bottom: 479,
        })
    );
}

#[test]
fn a_window_sent_to_another_workspace_shows_only_there() {
    let mut desktop = Desktop::with_windows(1);
    let content = desktop.content().expect("the window is shown");

    desktop.type_chord(&[keys::LEFT_SUPER, keys::LEFT_SHIFT, keys::F2]);
    assert_eq!(desktop.content(), None, "gone from workspace 1");
    desktop.type_chord(&[keys::LEFT_SUPER, keys::F2]);
    assert_eq!(desktop.content(), Some(content), "shown on workspace 2");
    desktop.type_chord(&[keys::LEFT_SUPER, keys::F1]);
    assert_eq!(desktop.content(), None, "and not on workspace 1");
}

#[test]
fn alt_tab_walks_windows_by_recent_focus_and_restarts_after_alt_is_let_go() {
    // Three cascaded windows, the third on top. Each window's titlebar lies
    // across the content of the one before, so a spot on that titlebar
    // shows the window color only while the earlier window is above it.
    let mut desktop = Desktop::with_windows(3);
    let union = desktop.content().expect("the windows are shown");
    let titlebar_of = |window: u32| {
        let top = union.top + CASCADE_STEP * window;
        (
            union.left + CASCADE_STEP * window + WINDOW_SIZE.0 / 4,
            top - BUILT_IN_METRICS.border_width - BUILT_IN_METRICS.titlebar_height / 2,
        )
    };
    // Whether window `lower` (counting from 0) is above window `lower + 1`.
    let is_above_next = |desktop: &mut Desktop, lower: u32| {
        let (x, y) = titlebar_of(lower + 1);
        desktop.screenshot().rgb(x, y) == WINDOW_COLOR
    };
    assert!(!is_above_next(&mut desktop, 0) && !is_above_next(&mut desktop, 1));

    desktop.type_chord(&[keys::LEFT_ALT, keys::TAB]);
    assert!(
        is_above_next(&mut desktop, 1),
        "Alt+Tab raised the second window, the one focused before"
    );

    desktop.type_chord(&[keys::LEFT_ALT, keys::TAB]);
    assert!(
        !is_above_next(&mut desktop, 1),
        "with Alt let go in between, Alt+Tab goes back to the third"
    );
    assert!(
        !is_above_next(&mut desktop, 0),
        "not on to the first, as a cycle still in progress would"
    );
}

#[test]
fn a_window_taking_every_key_gets_super_up_instead_of_vaht() {
    let mut desktop = Desktop::with_windows(1);
    let floating = desktop.content().expect("the window is shown");
    desktop.client.inhibit_shortcuts();
    desktop.type_chord(&[keys::LEFT_SUPER, keys::UP]);
    assert_eq!(desktop.content(), Some(floating), "not maximized");
    assert_eq!(
        desktop.client.received_keys(),
        [keys::LEFT_SUPER, keys::UP],
        "the window got the keys"
    );
}

/// Returns the windows `vaht windows` lists, topmost first.
fn listed_windows(vaht: &HeadlessVaht) -> Vec<WindowDescription> {
    let output = Command::new(EXECUTABLE)
        .args(["--json", "windows"])
        .env(vaht_ipc::SOCKET_VARIABLE, vaht.ipc_socket())
        .output()
        .expect("vaht runs");
    let reply: Reply = serde_json::from_slice(&output.stdout).expect("vaht prints one JSON reply");
    let Reply::Windows { windows } = reply else {
        panic!("not a window list: {reply:?}");
    };
    windows
}

/// Returns the title of the window that has the focus.
fn focused_title(vaht: &HeadlessVaht) -> String {
    listed_windows(vaht)
        .into_iter()
        .find(|window| window.is_focused)
        .map(|window| window.title)
        .expect("a window has the focus")
}

#[test]
fn a_window_that_replaces_its_toplevel_does_not_take_the_focus_it_did_not_have() {
    // Wine destroys and makes a window's toplevel when the window gains a
    // caption, which a game does as it loses the focus: the new window must
    // not take the focus back, or the game could not be left.
    let vaht = HeadlessVaht::start_with_config(
        Path::new(EXECUTABLE),
        &[("settings.toml", "[placement]\nstrategy = \"cascade\"\n")],
    );
    let mut client = TestClient::connect(vaht.socket());
    client.open_windows_without_decoration_negotiation(2);
    assert_eq!(focused_title(&vaht), "test window 2");
    client.recreate_window_role(0);
    assert_eq!(
        listed_windows(&vaht).len(),
        2,
        "one window replaced the other"
    );
    assert_eq!(
        focused_title(&vaht),
        "test window 2",
        "the focus stayed where it was"
    );
}

#[test]
fn a_window_that_replaces_its_toplevel_keeps_the_focus_it_had() {
    let vaht = HeadlessVaht::start_with_config(
        Path::new(EXECUTABLE),
        &[("settings.toml", "[placement]\nstrategy = \"cascade\"\n")],
    );
    let mut client = TestClient::connect(vaht.socket());
    client.open_windows_without_decoration_negotiation(2);
    client.recreate_window_role(1);
    assert_eq!(focused_title(&vaht), "recreated");
}

#[test]
fn a_window_that_replaces_its_toplevel_stays_on_its_output() {
    // The pointer is on the other output when the new toplevel appears: the
    // window is placed where the old one was, not where the pointer is.
    let vaht = HeadlessVaht::start_with_outputs(
        Path::new(EXECUTABLE),
        "800x600,640x480",
        &[("settings.toml", b"[placement]\nstrategy = \"cascade\"\n")],
    );
    let mut client = TestClient::connect(vaht.socket());
    client.move_pointer_to(1000, 300);
    client.open_windows_without_decoration_negotiation(1);
    assert!(
        client
            .screenshot_of("HEADLESS-2")
            .bounds_of(WINDOW_COLOR)
            .is_some(),
        "the window opened on the second output, where the pointer was"
    );
    client.move_pointer_to(400, 300);
    client.recreate_window_role(0);
    assert!(
        client
            .screenshot_of("HEADLESS-2")
            .bounds_of(WINDOW_COLOR)
            .is_some(),
        "the new window is on the second output"
    );
    assert!(
        client
            .screenshot_of("HEADLESS-1")
            .bounds_of(WINDOW_COLOR)
            .is_none(),
        "and not on the one the pointer is on"
    );
}

#[test]
fn a_window_remade_after_vaht_handled_the_old_toplevel_s_destruction_is_the_same_window() {
    // Dark Souls Remastered's toplevel is destroyed about 40 ms before the
    // new one is made, in another batch of requests: no length of time and no
    // batch makes it a different window, only the surface being another.
    let vaht = HeadlessVaht::start_with_config(
        Path::new(EXECUTABLE),
        &[("settings.toml", "[placement]\nstrategy = \"cascade\"\n")],
    );
    let mut client = TestClient::connect(vaht.socket());
    client.open_windows_without_decoration_negotiation(2);
    client.replace_window_after_closing_it(0);
    assert_eq!(listed_windows(&vaht).len(), 2);
    assert_eq!(
        focused_title(&vaht),
        "test window 2",
        "the remade window did not take the focus"
    );
}

#[test]
fn a_window_remade_while_another_has_the_focus_stays_below_it() {
    // Alt+Tab out of a game that remakes its window must not put the game's
    // window back over the one that was chosen.
    let vaht = HeadlessVaht::start_with_config(
        Path::new(EXECUTABLE),
        &[("settings.toml", "[placement]\nstrategy = \"cascade\"\n")],
    );
    let mut client = TestClient::connect(vaht.socket());
    client.open_windows_without_decoration_negotiation(2);
    client.replace_window_after_closing_it(0);
    let listed = listed_windows(&vaht);
    assert_eq!(
        listed.first().map(|window| window.title.as_str()),
        Some("test window 2"),
        "the focused window is still on top: {listed:?}"
    );
}

#[test]
fn alt_tab_goes_back_to_a_window_that_was_remade_after_being_left() {
    // From the terminal to the friends list to the game: Alt+Tab goes to the
    // friends list, the game's window is remade, and Alt+Tab again goes back
    // to the game (as recent as the window it replaced), not on to the
    // terminal.
    let vaht = HeadlessVaht::start_with_config(
        Path::new(EXECUTABLE),
        &[("settings.toml", "[placement]\nstrategy = \"cascade\"\n")],
    );
    let mut client = TestClient::connect(vaht.socket());
    client.open_windows_without_decoration_negotiation(3);
    assert_eq!(focused_title(&vaht), "test window 3");
    client.type_chord(&[keys::LEFT_ALT, keys::TAB]);
    assert_eq!(focused_title(&vaht), "test window 2");
    client.replace_window_after_closing_it(2);
    client.type_chord(&[keys::LEFT_ALT, keys::TAB]);
    assert_eq!(
        focused_title(&vaht),
        "recreated",
        "back to the game, not on to the terminal"
    );
}

/// Starts vaht with `settings`, opens a window and drags it by its titlebar to
/// the top of the screen.
///
/// It snaps there.
///
/// Its frame's top line is the screen's top row. Returns the desktop and the
/// window's content.
fn desktop_with_a_window_at_the_top(settings: &str) -> (Desktop, Bounds) {
    let mut desktop = Desktop::with_settings(1, settings);
    let placed = desktop.content().expect("the window is shown");
    let titlebar = (
        placed.left + 30,
        placed.top - 1 - BUILT_IN_METRICS.titlebar_height / 2,
    );
    let frame_top = placed.top - BUILT_IN_METRICS.above_content();
    desktop
        .client
        .drag(titlebar, (titlebar.0, titlebar.1 - frame_top), BUTTON_LEFT);
    let content = desktop.content().expect("the window is shown");
    assert_eq!(
        content.top,
        BUILT_IN_METRICS.above_content(),
        "the frame's top line is the screen's top row"
    );
    (desktop, content)
}

#[test]
fn the_top_row_of_a_window_at_the_top_of_the_screen_is_its_titlebar() {
    // A double click on the frame's top line, on the screen's top row,
    // maximizes the window like one on the titlebar, and one on the maximized
    // window's top row, its borders kept, restores it.
    let (mut desktop, floating) = desktop_with_a_window_at_the_top(
        "[windows.frame]\nhide_outer_borders_when_maximized = false\n",
    );
    let x = floating.left + 30;
    desktop.client.click(x, 0, BUTTON_LEFT);
    desktop.client.click(x, 0, BUTTON_LEFT);
    let maximized = desktop.content().expect("the window is shown");
    assert_ne!(
        maximized, floating,
        "the double click on the top row maximized it"
    );
    assert_eq!(
        maximized.top,
        BUILT_IN_METRICS.above_content(),
        "with its borders kept, the top line is still on the screen's top row"
    );
    let x = maximized.left + 30;
    desktop.client.click(x, 0, BUTTON_LEFT);
    desktop.client.click(x, 0, BUTTON_LEFT);
    assert_eq!(
        desktop.content(),
        Some(floating),
        "the same double click restored it"
    );
}

#[test]
fn the_line_under_the_titlebar_and_the_sides_beside_it_are_the_titlebar_too() {
    let mut desktop = Desktop::with_windows(1);
    let floating = desktop.content().expect("the window is shown");
    // The line under the titlebar is the row above the content; the side
    // line beside the titlebar is the column left of the content, a row of
    // the titlebar's.
    let under = (floating.left + 30, floating.top - 1);
    let beside = (
        floating.left - 1,
        floating.top - 1 - BUILT_IN_METRICS.titlebar_height / 2,
    );
    for (x, y) in [under, beside] {
        desktop.client.click(x, y, BUTTON_LEFT);
        desktop.client.click(x, y, BUTTON_LEFT);
        assert_ne!(
            desktop.content(),
            Some(floating),
            "a double click at ({x}, {y}) maximized it"
        );
        desktop.type_chord(&[keys::LEFT_SUPER, keys::DOWN]);
        assert_eq!(desktop.content(), Some(floating), "restored for the next");
    }
}

#[test]
fn the_corner_pixel_of_a_window_at_the_top_of_the_screen_presses_its_close_button() {
    // The frame's top right pixel: the line above the titlebar and the line
    // beside it meet there, and the close button is below and left of it.
    let (mut desktop, floating) = desktop_with_a_window_at_the_top("");
    desktop.client.click(floating.right + 1, 0, BUTTON_LEFT);
    assert_eq!(
        desktop.client.close_requests(),
        1,
        "the window was asked to close"
    );
}

#[test]
fn a_client_that_commits_a_buffer_on_a_destroyed_toplevel_is_named_in_the_log() {
    let told = "a client attached a buffer to a surface whose toplevel it destroyed";
    // The protocol violation Smithay logs without a word about who did it.
    let vaht = HeadlessVaht::start(Path::new(EXECUTABLE));
    let mut client = TestClient::connect(vaht.socket());
    assert!(
        client.commit_a_buffer_before_acknowledging(TheToplevel::Destroyed),
        "the client is not disconnected: there is no toplevel to tell"
    );
    drop(client);
    assert_eq!(vaht.stop().log_count(told), 1);
    // With the toplevel there, Smithay ends the connection itself, and
    // vaht has nothing to add.
    let vaht = HeadlessVaht::start(Path::new(EXECUTABLE));
    let mut client = TestClient::connect(vaht.socket());
    assert!(
        !client.commit_a_buffer_before_acknowledging(TheToplevel::Kept),
        "the client is disconnected with the protocol error"
    );
    drop(client);
    assert_eq!(vaht.stop().log_count(told), 0);
}

/// Returns where the test client's window shows.
fn window_bounds(client: &mut TestClient) -> Bounds {
    client
        .screenshot()
        .bounds_of(WINDOW_COLOR)
        .expect("the window shows")
}

/// Clicks the middle of the test client's window.
fn click_middle(client: &mut TestClient) {
    let area = window_bounds(client);
    client.click(
        u32::midpoint(area.left, area.right),
        u32::midpoint(area.top, area.bottom),
        BUTTON_LEFT,
    );
}

/// Opens a window, clicks it, and opens a menu popup on it that grabs.
fn menu_popup(client: &mut TestClient) {
    client.open_windows(1);
    click_middle(client);
    client.open_menu_popup(0);
}

#[test]
fn a_menu_popup_gets_the_keys_and_closes_on_a_press_outside_its_program() {
    let vaht = HeadlessVaht::start(Path::new(EXECUTABLE));
    let mut client = TestClient::connect(vaht.socket());
    menu_popup(&mut client);
    assert_eq!(client.keyboard_focus(), KeyboardFocus::Popup);
    assert_eq!(client.popups_closed(), 0);
    let area = window_bounds(&mut client);
    // A press on its own program leaves it open.
    client.click(area.right - 5, area.bottom - 5, BUTTON_LEFT);
    assert_eq!(client.popups_closed(), 0);
    // One on the desktop closes it, and the keys are the window's again.
    client.click(area.right + 100, area.bottom + 100, BUTTON_LEFT);
    assert_eq!(client.popups_closed(), 1);
    assert_ne!(client.keyboard_focus(), KeyboardFocus::Popup);
}

#[test]
fn a_menu_popup_its_program_closes_gives_the_window_the_keys_back() {
    let vaht = HeadlessVaht::start(Path::new(EXECUTABLE));
    let mut client = TestClient::connect(vaht.socket());
    menu_popup(&mut client);
    client.close_menu_popups();
    assert_eq!(client.keyboard_focus(), KeyboardFocus::Window(0));
}

#[test]
fn a_menu_popup_closes_when_focus_moves_on() {
    let vaht = HeadlessVaht::start(Path::new(EXECUTABLE));
    let mut client = TestClient::connect(vaht.socket());
    menu_popup(&mut client);
    client.open_windows(1);
    assert_eq!(client.popups_closed(), 1);
    assert_eq!(client.keyboard_focus(), KeyboardFocus::Window(1));
}

#[test]
fn a_menu_popup_is_refused_while_a_menu_of_vahts_is_open() {
    let vaht = HeadlessVaht::start(Path::new(EXECUTABLE));
    let mut client = TestClient::connect(vaht.socket());
    client.open_windows(1);
    click_middle(&mut client);
    // The root menu, opened on the desktop.
    client.click(5, 5, BUTTON_RIGHT);
    client.open_menu_popup(0);
    assert_eq!(client.popups_closed(), 1);
}

#[test]
fn a_fullscreen_window_is_told_none_of_its_edges_can_be_resized() {
    /// xdg-shell's `constrained_left`, `right`, `top` and `bottom`.
    const CONSTRAINED: [u32; 4] = [10, 11, 12, 13];
    let vaht = HeadlessVaht::start(Path::new(EXECUTABLE));
    let mut client = TestClient::connect(vaht.socket());
    client.open_window_hearing_every_state();
    let states = client.states_of_newest_window();
    assert!(
        CONSTRAINED.iter().all(|edge| !states.contains(edge)),
        "{states:?}"
    );
    let output = message(&vaht, &["run", "fullscreen"]);
    assert!(output.status.success(), "{output:?}");
    let states = client.states_of_newest_window();
    assert!(
        CONSTRAINED.iter().all(|edge| states.contains(edge)),
        "{states:?}"
    );
}

#[test]
fn a_program_that_stops_answering_is_marked_until_it_answers_again() {
    let vaht = HeadlessVaht::start(Path::new(EXECUTABLE));
    let mut client = TestClient::connect(vaht.socket());
    client.open_windows(1);
    let is_marked = || {
        let output = message(&vaht, &["windows"]);
        // The fifth column is the window's state, `h` for one that is hung.
        String::from_utf8_lossy(&output.stdout)
            .split('\t')
            .nth(4)
            .is_some_and(|state| state.contains('h'))
    };
    // The client reads nothing until it is next called on, so it cannot
    // answer the ping that asking it to close sends.
    let output = message(&vaht, &["run", "close"]);
    assert!(output.status.success(), "{output:?}");
    vaht.wait_for_logged("a window's program is not responding", 1);
    assert!(is_marked());
    client.catch_up();
    assert!(!is_marked());
}

#[test]
fn a_window_refused_the_focus_is_marked_as_wanting_attention() {
    let vaht = HeadlessVaht::start(Path::new(EXECUTABLE));
    let mut background = TestClient::connect(vaht.socket());
    background.open_windows(1);
    let mut focused = TestClient::connect(vaht.socket());
    focused.open_windows(1);
    let wanting = || {
        let output = message(&vaht, &["windows"]);
        String::from_utf8_lossy(&output.stdout)
            .lines()
            .filter(|line| {
                line.split('\t')
                    .nth(4)
                    .is_some_and(|state| state.contains('a'))
            })
            .count()
    };
    assert_eq!(wanting(), 0);
    let token = background.activation_token();
    background.activate_window(0, &token);
    assert_eq!(background.keyboard_focus(), KeyboardFocus::Nothing);
    assert_eq!(wanting(), 1);
}
