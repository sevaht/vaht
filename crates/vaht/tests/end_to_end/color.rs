//! Color management tests (`wp_color_manager_v1`).
//!
//! They cover what vaht says it can do and what outputs show, and HDR content
//! converted for the screen.
//!
//! The headless renderer has no shaders, so converting pixels is checked
//! only by [`hdr10_reference_white_is_captured_as_white`] and
//! [`hdr10_in_a_window_clipped_to_its_geometry_is_converted_too`], run by
//! hand against a vaht on a GPU.

use std::path::Path;

use rstest::rstest;
use vaht_test_support::{HeadlessVaht, Primaries, TestClient, TransferFunction, WINDOW_COLOR};

use crate::common::EXECUTABLE;

/// Starts vaht, and a client.
fn start() -> (HeadlessVaht, TestClient) {
    let vaht = HeadlessVaht::start_with_config(Path::new(EXECUTABLE), &[]);
    let client = TestClient::connect(vaht.socket());
    (vaht, client)
}

// `srgb` is deprecated from version 2 on, for `compound_power_2_4`.
#[rstest]
#[case::first(1, TransferFunction::Srgb)]
#[case::newest(3, TransferFunction::CompoundPower24)]
fn vaht_converts_hdr10_and_srgb(#[case] version: u32, #[case] srgb: TransferFunction) {
    let (_vaht, mut client) = start();
    client.speak_color_version(version);
    let converted = client.converted_transfer_functions();
    assert!(
        converted.contains(&TransferFunction::St2084Pq),
        "{converted:?}"
    );
    assert!(converted.contains(&srgb), "{converted:?}");
}

#[rstest]
#[case::first(1, TransferFunction::Srgb)]
#[case::newest(3, TransferFunction::CompoundPower24)]
fn an_output_not_in_hdr_shows_srgb(#[case] version: u32, #[case] srgb: TransferFunction) {
    let (_vaht, mut client) = start();
    client.speak_color_version(version);
    assert_eq!(client.output_colors(), (Some(srgb), Some(Primaries::Srgb)));
}

#[test]
fn a_program_may_describe_pixels_as_windows_bt2100() {
    let (_vaht, mut client) = start();
    assert!(client.describe_as_windows_bt2100());
}

// Each version is told that a description is ready by an event of its own.
#[rstest]
#[case::first(1)]
#[case::newest(3)]
fn a_window_saying_it_is_hdr10_still_shows(#[case] version: u32) {
    let (_vaht, mut client) = start();
    client.speak_color_version(version);
    client.open_windows(1);
    let before = client.screenshot().bounds_of(WINDOW_COLOR);
    client.describe_window_as_hdr10(0);
    assert_eq!(client.screenshot().bounds_of(WINDOW_COLOR), before);
}

/// HDR10's reference white, 203 cd/m², as an 8-bit PQ value.
const PQ_REFERENCE_WHITE: u8 = 148;

#[test]
#[ignore = "needs a vaht on a GPU: run it nested, and set VAHT_GPU_SOCKET to its socket"]
fn hdr10_reference_white_is_captured_as_white() {
    let mut client = gpu_client();
    client.open_windows(1);
    shows_reference_white_as_white(&mut client);
}

#[test]
#[ignore = "needs a vaht on a GPU: run it nested, and set VAHT_GPU_SOCKET to its socket"]
fn hdr10_in_a_window_clipped_to_its_geometry_is_converted_too() {
    let mut client = gpu_client();
    // Drawn past its geometry, as a GTK window's shadow is, so it is clipped.
    client.open_window_drawing_outside_its_geometry(10);
    shows_reference_white_as_white(&mut client);
}

/// Connects to the vaht on a GPU that `VAHT_GPU_SOCKET` names.
fn gpu_client() -> TestClient {
    let socket = std::env::var("VAHT_GPU_SOCKET").expect("VAHT_GPU_SOCKET names a vaht's socket");
    TestClient::connect(Path::new(&socket))
}

/// Checks that the client's first window, drawn in HDR10's reference white,
/// shows white once it says it is HDR10, and that gray before.
fn shows_reference_white_as_white(client: &mut TestClient) {
    // Found by its own color, which nothing else on screen has.
    let window = client
        .screenshot()
        .bounds_of(WINDOW_COLOR)
        .expect("the window shows");
    let (x, y) = (
        u32::midpoint(window.left, window.right),
        u32::midpoint(window.top, window.bottom),
    );
    let gray = [PQ_REFERENCE_WHITE; 3];
    client.redraw_reported(0, gray);
    assert_eq!(
        client.screenshot().rgb(x, y),
        gray,
        "unconverted while sRGB"
    );
    client.describe_window_as_hdr10(0);
    let shown = client.screenshot().rgb(x, y);
    // Captures are sRGB: reference white is white, rolled off a little
    // (to 70 of sRGB's 80 cd/m²: 240).
    assert!(
        shown.iter().all(|channel| channel.abs_diff(240) <= 3),
        "{shown:?}"
    );
}

#[test]
fn a_matrix_icc_profile_describes_a_surface() {
    let (_vaht, mut client) = start();
    let profile = vaht_test_support::matrix_profile(vaht_test_support::SRGB_COLORANTS, 2.2);
    assert!(client.describe_by_icc_profile(&profile));
}

#[test]
fn a_profile_vaht_cannot_read_fails_without_closing_the_connection() {
    let (_vaht, mut client) = start();
    assert!(!client.describe_by_icc_profile(&[0x55; 300]));
    // The connection lives: the next profile is read.
    let profile = vaht_test_support::matrix_profile(vaht_test_support::SRGB_COLORANTS, 2.2);
    assert!(client.describe_by_icc_profile(&profile));
}
