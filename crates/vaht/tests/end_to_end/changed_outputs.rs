//! Which outputs are drawn again as a client draws in its window.
//!
//! The outputs of these tests are side by side, and a rule places the windows.

use std::path::Path;

use vaht_test_support::{BUTTON_LEFT, HeadlessVaht, Presentation, TestClient, WINDOW_SIZE};

use crate::common::{EXECUTABLE, catch_up_log, run};

/// Two outputs, side by side.
const OUTPUTS: &str = "800x600,800x600";

/// Where the second output begins.
const FIRST_WIDTH: u32 = 800;

/// Starts vaht on [`OUTPUTS`] with a client whose window begins `x` from the
/// left, and settles.
fn window_at(x: u32) -> (HeadlessVaht, TestClient) {
    let rule = format!(
        "[[rule]]\nmatch = {{ app_id = \"vaht.test\" }}\n\
         position = {{ anchor = \"top-left\", offset = [{x}, 100] }}\n"
    );
    let vaht = HeadlessVaht::start_with_outputs(
        Path::new(EXECUTABLE),
        OUTPUTS,
        &[("rules.toml", rule.as_bytes())],
    );
    let mut client = TestClient::connect(vaht.socket());
    client.open_windows(1);
    client.wait_for_background_work();
    // The first commits answer what vaht asked, which is news for all.
    client.redraw_reported(0, [0x10, 0x10, 0x10]);
    client.redraw_reported(0, [0x20, 0x20, 0x20]);
    (vaht, client)
}

/// Returns how many frames were drawn so far.
///
/// vaht tells a client of a frame before it logs it: once it answers the
/// client again, it has, and [`catch_up_log`] waits for the line.
fn frames_drawn(vaht: &HeadlessVaht, client: &mut TestClient) -> usize {
    client.catch_up();
    catch_up_log(vaht);
    vaht.logged_count("frame drawn")
}

/// Returns the outputs drawn in each frame since the first `before`.
fn drawn_since(
    vaht: &HeadlessVaht,
    client: &mut TestClient,
    before: usize,
) -> Vec<Vec<&'static str>> {
    client.catch_up();
    catch_up_log(vaht);
    vaht.logged_lines("frame drawn")
        .iter()
        .skip(before)
        .map(|line| {
            ["HEADLESS-1", "HEADLESS-2"]
                .into_iter()
                .filter(|name| line.contains(name))
                .collect()
        })
        .collect()
}

/// Draws the window of `client` again a few times; returns the outputs drawn
/// for each frame.
fn outputs_drawn_for_its_frames(
    vaht: &HeadlessVaht,
    client: &mut TestClient,
) -> Vec<Vec<&'static str>> {
    let before = frames_drawn(vaht, client);
    for shade in 0..5 {
        let shown = client.redraw_reported(0, [shade, 0x40, 0x80]);
        assert!(matches!(shown, Presentation::Shown { .. }), "{shown:?}");
    }
    let drawn = drawn_since(vaht, client, before);
    assert!(drawn.len() >= 5, "each frame was drawn: {drawn:?}");
    drawn
}

#[test]
fn a_window_drawing_again_has_only_its_output_drawn() {
    let (vaht, mut client) = window_at(100);
    for drawn in outputs_drawn_for_its_frames(&vaht, &mut client) {
        assert_eq!(drawn, ["HEADLESS-1"]);
    }
}

#[test]
fn a_window_across_two_outputs_drawing_again_has_both_drawn() {
    let (vaht, mut client) = window_at(FIRST_WIDTH - WINDOW_SIZE.0 / 2);
    for drawn in outputs_drawn_for_its_frames(&vaht, &mut client) {
        assert_eq!(drawn, ["HEADLESS-1", "HEADLESS-2"]);
    }
}

#[test]
fn a_window_moved_to_another_output_is_paced_by_that_one() {
    let (vaht, mut client) = window_at(100);
    run(&vaht, &["send-to-output", "2"]);
    // The output it left lets go of it as it draws without it.
    client.redraw_reported(0, [0x30, 0x30, 0x30]);
    client.redraw_reported(0, [0x40, 0x40, 0x40]);
    for drawn in outputs_drawn_for_its_frames(&vaht, &mut client) {
        assert_eq!(drawn, ["HEADLESS-2"]);
    }
}

#[test]
fn a_surface_within_a_window_has_the_output_it_reaches_drawn() {
    let (vaht, mut client) = window_at(FIRST_WIDTH - WINDOW_SIZE.0 - 50);
    let reaching = i32::try_from(WINDOW_SIZE.0).expect("a window's width fits");
    let within = client.open_surface_within(0, (reaching, 0), [0x50, 0x50, 0x50]);
    client.redraw_reported(0, [0x30, 0x30, 0x30]);
    let before = frames_drawn(&vaht, &mut client);
    client.redraw_surface_within(&within, [0x60, 0x60, 0x60]);
    vaht.wait_for_logged("frame drawn", before + 1);
    for drawn in drawn_since(&vaht, &mut client, before) {
        assert_eq!(drawn, ["HEADLESS-1", "HEADLESS-2"]);
    }
}

#[test]
fn a_new_title_has_every_output_drawn() {
    let (vaht, mut client) = window_at(100);
    let before = frames_drawn(&vaht, &mut client);
    client.retitle_window(0, "Another title");
    vaht.wait_for_logged("frame drawn", before + 1);
    assert_eq!(
        drawn_since(&vaht, &mut client, before)[0],
        ["HEADLESS-1", "HEADLESS-2"],
        "a taskbar on either may show it"
    );
}

#[test]
fn a_popup_opening_has_every_output_drawn() {
    let (vaht, mut client) = window_at(100);
    client.click(200, 200, BUTTON_LEFT);
    client.redraw_reported(0, [0x30, 0x30, 0x30]);
    let before = frames_drawn(&vaht, &mut client);
    client.open_menu_popup(0);
    vaht.wait_for_logged("frame drawn", before + 1);
    assert_eq!(
        drawn_since(&vaht, &mut client, before)[0],
        ["HEADLESS-1", "HEADLESS-2"],
        "it may reach further than its window"
    );
}

#[test]
fn a_popup_taken_down_is_drawn_away() {
    let (vaht, mut client) = window_at(100);
    client.click(200, 200, BUTTON_LEFT);
    client.open_menu_popup(0);
    client.redraw_reported(0, [0x30, 0x30, 0x30]);
    let before = frames_drawn(&vaht, &mut client);
    client.take_popups_down();
    // This has the window's own output drawn, whatever else is.
    client.redraw_reported(0, [0x40, 0x40, 0x40]);
    let drawn = drawn_since(&vaht, &mut client, before);
    assert!(
        drawn.contains(&vec!["HEADLESS-1", "HEADLESS-2"]),
        "the popup may have reached further than its window: {drawn:?}"
    );
}
