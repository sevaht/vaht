//! Wallpaper tests: the image the settings name under everything, and
//! pseudo-transparent windows showing only it through.

use std::path::Path;

use vaht_ipc::{Client, Reply, Request};
use vaht_test_support::{
    HeadlessVaht, TestClient, WINDOW_COLOR, WINDOW_SIZE, halves_png, keys, solid_png,
};

use crate::common::{EXECUTABLE, interface_variant, run};

/// The wallpaper's color.
const SKY: [u8; 3] = [0x30, 0xa0, 0x50];

/// The middle of the headless output, where the test windows overlap.
const MIDDLE: (u32, u32) = (960, 540);

/// Starts vaht with a solid wallpaper, tiled, and `rules`.
fn start(rules: &str) -> (HeadlessVaht, TestClient) {
    start_with_bindings(rules, "")
}

/// Starts vaht with a solid wallpaper, tiled, `rules` and `bindings`.
fn start_with_bindings(rules: &str, bindings: &str) -> (HeadlessVaht, TestClient) {
    let picture = solid_png(16, SKY);
    let settings = "[wallpaper]\nimage = \"sky.png\"\nfit = \"tile\"\n";
    let vaht = HeadlessVaht::start_with_files(
        Path::new(EXECUTABLE),
        &[
            ("settings.toml", settings.as_bytes()),
            ("rules.toml", rules.as_bytes()),
            ("bindings.toml", bindings.as_bytes()),
            ("sky.png", &picture),
        ],
        &[],
    );
    let client = TestClient::connect(vaht.socket());
    (vaht, client)
}

/// Rules that put every test window in the middle, so they overlap, and
/// `extra` keys.
fn centered(extra: &str) -> String {
    format!(
        "[[rule]]\nmatch = {{ app_id = \"vaht.test\" }}\nposition = {{ anchor = \"center\" }}\n\
         {extra}"
    )
}

#[test]
fn the_wallpaper_covers_the_desktop() {
    let (_vaht, mut client) = start("");
    let screenshot = client.screenshot();
    assert_eq!(screenshot.rgb(5, 300), SKY);
    assert_eq!(screenshot.rgb(1900, 1000), SKY);
}

#[test]
fn a_clear_window_shows_the_window_below_it() {
    let (_vaht, mut client) = start(&centered(""));
    client.open_windows(2);
    client.clear_window(1);
    assert_eq!(client.screenshot().rgb(MIDDLE.0, MIDDLE.1), WINDOW_COLOR);
}

#[test]
fn a_pseudo_transparent_window_shows_only_the_wallpaper() {
    let (vaht, mut client) = start(&centered("pseudo_transparent = true\n"));
    client.open_windows(2);
    client.clear_window(1);
    assert_eq!(client.screenshot().rgb(MIDDLE.0, MIDDLE.1), SKY);
    client.close_windows();
    drop(client);
    vaht.wait_for_disconnections(1);
    vaht.stop().assert_nothing_left_behind();
}

#[test]
fn a_moved_pseudo_transparent_window_shows_the_wallpaper_under_where_it_is_now() {
    /// The wallpaper's right half.
    const BEACH: [u8; 3] = [0xe0, 0xc0, 0x80];
    /// Where the windows' frames begin.
    const CORNER: (u32, u32) = (100, 100);
    // Beside an output of a higher scale, which the first's wallpaper is not
    // painted at.
    let outputs = "[[output]]\nmatch = { connector = \"HEADLESS-2\" }\nscale = 2\n";
    let rules = format!(
        "[[rule]]\nmatch = {{ app_id = \"vaht.test\" }}\n\
         position = {{ anchor = \"top-left\", offset = [{}, {}] }}\n\
         pseudo_transparent = true\n",
        CORNER.0, CORNER.1
    );
    let picture = halves_png(1920, 1080, SKY, BEACH);
    let vaht = HeadlessVaht::start_with_outputs(
        Path::new(EXECUTABLE),
        "1920x1080,1920x1080",
        &[
            (
                "settings.toml",
                b"[wallpaper]\nimage = \"halves.png\"\nfit = \"fill\"\n",
            ),
            ("outputs.toml", outputs.as_bytes()),
            ("rules.toml", rules.as_bytes()),
            ("halves.png", &picture),
        ],
    );
    let mut client = TestClient::connect(vaht.socket());
    // Two at the same place: the clear one has the other below it.
    client.open_windows(2);
    client.clear_window(1);
    let middle = (CORNER.0 + WINDOW_SIZE.0 / 2, CORNER.1 + WINDOW_SIZE.1);
    let shown = client.screenshot_of("HEADLESS-1");
    assert_eq!(shown.rgb(middle.0, middle.1), SKY, "over the left half");
    run(&vaht, &["move", "960", "0"]);
    let shown = client.screenshot_of("HEADLESS-1");
    assert_eq!(
        shown.rgb(middle.0 + 960, middle.1),
        BEACH,
        "over the right half"
    );
}

#[test]
fn the_pseudo_transparent_action_switches_a_window_between_the_two_looks() {
    let (_vaht, mut client) =
        start_with_bindings(&centered(""), "[keys]\nF1 = \"pseudo-transparent\"\n");
    client.open_windows(2);
    client.clear_window(1);
    assert_eq!(client.screenshot().rgb(MIDDLE.0, MIDDLE.1), WINDOW_COLOR);
    client.type_chord(&[keys::F1]);
    assert_eq!(client.screenshot().rgb(MIDDLE.0, MIDDLE.1), SKY, "on");
    client.type_chord(&[keys::F1]);
    assert_eq!(
        client.screenshot().rgb(MIDDLE.0, MIDDLE.1),
        WINDOW_COLOR,
        "off"
    );
}

#[test]
fn set_alpha_makes_a_window_translucent_and_nothing_restores_it() {
    let (_vaht, mut client) = start_with_bindings(
        &centered(""),
        "[keys]\nF1 = \"set-alpha 0\"\nF2 = \"set-alpha\"\n",
    );
    client.open_windows(1);
    client.type_chord(&[keys::F1]);
    assert_eq!(client.screenshot().rgb(MIDDLE.0, MIDDLE.1), SKY);
    client.type_chord(&[keys::F2]);
    assert_eq!(client.screenshot().rgb(MIDDLE.0, MIDDLE.1), WINDOW_COLOR);
}

#[test]
fn a_workspace_with_its_own_image_shows_it_while_shown() {
    const BEACH: [u8; 3] = [0xe0, 0xc0, 0x80];
    let settings = "[wallpaper]\nimage = \"sky.png\"\nfit = \"tile\"\n\
                    [wallpaper.workspaces.2]\nimage = \"beach.png\"\nfit = \"tile\"\n";
    let vaht = HeadlessVaht::start_with_files(
        Path::new(EXECUTABLE),
        &[
            ("settings.toml", settings.as_bytes()),
            ("sky.png", &solid_png(16, SKY)),
            ("beach.png", &solid_png(16, BEACH)),
        ],
        &[],
    );
    let mut client = TestClient::connect(vaht.socket());
    assert_eq!(client.screenshot().rgb(5, 300), SKY);
    run(&vaht, &["workspace 2"]);
    assert_eq!(client.screenshot().rgb(5, 300), BEACH, "its own image");
    run(&vaht, &["workspace 3"]);
    assert_eq!(client.screenshot().rgb(5, 300), SKY, "the settings' image");
}

#[test]
fn a_translucent_taskbar_shows_the_wallpaper_through() {
    let taskbar_at = |alpha: u8| -> [u8; 3] {
        let style = format!("[taskbar]\ntexture = {{ solid = \"#000000\" }}\nalpha = {alpha}\n");
        let settings = format!(
            "style = \"see-through\"\n[wallpaper]\nimage = \"sky.png\"\nfit = \"tile\"\n{}",
            interface_variant("taskbar.widgets = []")
        );
        let vaht = HeadlessVaht::start_with_files(
            Path::new(EXECUTABLE),
            &[
                ("settings.toml", settings.as_bytes()),
                ("styles/see-through.toml", style.as_bytes()),
                ("sky.png", &solid_png(16, SKY)),
            ],
            &[],
        );
        let mut client = TestClient::connect(vaht.socket());
        let screenshot = client.screenshot();
        screenshot.rgb(100, screenshot.height() - 2)
    };
    assert_eq!(taskbar_at(255), [0, 0, 0], "opaque");
    assert_eq!(taskbar_at(0), SKY, "clear");
    let half = taskbar_at(128);
    for (blended, sky) in half.iter().zip(SKY) {
        assert!(
            (i32::from(*blended) - i32::from(sky) / 2).abs() <= 2,
            "half of the wallpaper: {half:?}"
        );
    }
}

#[test]
fn a_background_of_a_color_or_a_gradient_shows_where_there_is_no_image() {
    let settings = "[wallpaper]\nbackground = { solid = \"#102030\" }\n\
                    [wallpaper.workspaces.2]\n\
                    background = { gradient = \"horizontal\", from = \"#000000\", to = \"#ff0000\" \
                    }\n";
    let vaht = HeadlessVaht::start_with_files(
        Path::new(EXECUTABLE),
        &[("settings.toml", settings.as_bytes())],
        &[],
    );
    let mut client = TestClient::connect(vaht.socket());
    let screenshot = client.screenshot();
    assert_eq!(screenshot.rgb(5, 300), [0x10, 0x20, 0x30]);
    assert_eq!(screenshot.rgb(1900, 300), [0x10, 0x20, 0x30]);
    run(&vaht, &["workspace 2"]);
    let screenshot = client.screenshot();
    assert!(
        screenshot.rgb(5, 300)[0] < 8,
        "{:?}",
        screenshot.rgb(5, 300)
    );
    assert!(
        screenshot.rgb(1900, 300)[0] > 240,
        "{:?}",
        screenshot.rgb(1900, 300)
    );
}

#[test]
fn an_output_with_a_wallpaper_of_its_own_shows_it_before_every_outputs_and_before_a_workspaces() {
    const OWN: [u8; 3] = [0x20, 0x40, 0xc0];
    const OWN_THIRD: [u8; 3] = [0xc0, 0x20, 0x40];
    let settings = "[wallpaper]\nbackground = { solid = \"#102030\" }\n\
                    [wallpaper.workspaces.2]\nbackground = { solid = \"#304050\" }\n\
                    [wallpaper.outputs.HEADLESS-2]\nbackground = { solid = \"#2040c0\" }\n\
                    [wallpaper.outputs.HEADLESS-2.workspaces.3]\n\
                    background = { solid = \"#c02040\" }\n";
    let vaht = HeadlessVaht::start_with_outputs(
        Path::new(EXECUTABLE),
        "800x600,800x600",
        &[("settings.toml", settings.as_bytes())],
    );
    let mut client = TestClient::connect(vaht.socket());
    let colors = |client: &mut TestClient| {
        [
            client.screenshot_of("HEADLESS-1").rgb(5, 300),
            client.screenshot_of("HEADLESS-2").rgb(5, 300),
        ]
    };
    assert_eq!(colors(&mut client), [[0x10, 0x20, 0x30], OWN]);
    run(&vaht, &["workspace 2"]);
    assert_eq!(
        colors(&mut client),
        [[0x30, 0x40, 0x50], OWN],
        "the workspace's for the one without its own, the output's usual for the other"
    );
    run(&vaht, &["workspace 3"]);
    assert_eq!(colors(&mut client), [[0x10, 0x20, 0x30], OWN_THIRD]);
}

#[test]
fn a_painted_wallpaper_is_offered_small_in_a_file() {
    let settings = "[wallpaper]\nbackground = { solid = \"#102030\" }\n";
    let vaht =
        HeadlessVaht::start_with_config(Path::new(EXECUTABLE), &[("settings.toml", settings)]);
    let mut client = TestClient::connect(vaht.socket());
    // A screenshot is answered once the wallpaper is painted.
    let _painted = client.screenshot();
    let mut ipc =
        Client::connect(&vaht.ipc_socket()).expect("a started test vaht takes IPC connections");
    let reply = ipc
        .request(&Request::WallpaperPreviews {})
        .expect("a started test vaht answers requests");
    let Reply::WallpaperPreviews { previews } = reply else {
        panic!("{reply:?}");
    };
    let [preview] = previews.as_slice() else {
        panic!("{previews:?}");
    };
    assert_eq!(preview.output_pixels, [1920, 1080]);
    assert_eq!(preview.preview_pixels, [480, 270]);
    let pixels = std::fs::read(&preview.path).expect("the file was written before it is read");
    assert_eq!(pixels.len(), 480 * 270 * 4);
    assert_eq!(pixels[..4], [0x10, 0x20, 0x30, 0xff]);
}
