//! Several outputs.
//!
//! Each shows its own part of the layout, which runs from the left in the order
//! the backend finds them, and windows move from one to the next.

use std::collections::BTreeSet;
use std::path::Path;
use std::process::Command;
use std::time::Duration;

use vaht_ipc::{
    OutputChange, OutputDescription, OutputTransform, ProfileDescription, ProfileEdit,
    ProfileFields, ProfileLayout, ProfileOutput, Reply, Request, WantedMode,
};
use vaht_test_support::{
    BUILT_IN_METRICS, BUTTON_LEFT, Bounds, ConfigurationResult, GammaControl, HeadChange,
    HeadlessVaht, OutputConfigurator, OutputPowerControl, Screenshot, TestClient, TestLayer,
    WINDOW_COLOR, WINDOW_SIZE, keys, solid_png, wait_for_file,
};

use crate::common::{EXECUTABLE, interface_variant, request, run};

/// Two outputs of different sizes, side by side.
const OUTPUTS: &str = "800x600,640x480";

/// The first output's width: where the second begins.
const FIRST_WIDTH: u32 = 800;

/// The wallpaper's color.
const SKY: [u8; 3] = [0x30, 0xa0, 0x50];

/// A layer surface's color.
const BACKDROP: [u8; 3] = [0xc0, 0x40, 0x90];

/// Starts vaht on [`OUTPUTS`], with a client.
pub(crate) fn two_outputs() -> (HeadlessVaht, TestClient) {
    with_settings("")
}

/// Starts vaht on [`OUTPUTS`] with a solid wallpaper and `settings`, with
/// a client.
fn with_settings(settings: &str) -> (HeadlessVaht, TestClient) {
    with_files(settings, "")
}

/// Starts vaht on [`OUTPUTS`] with a solid wallpaper, `settings` and
/// `outputs` (`outputs.toml`), with a client.
fn with_files(settings: &str, outputs: &str) -> (HeadlessVaht, TestClient) {
    // These tests are about the main taskbar, the only one unless every
    // output has its own, which is how vaht starts.
    let settings = if settings.contains("[taskbar]\n") {
        settings.replacen("[taskbar]\n", "[taskbar]\non_every_output = false\n", 1)
    } else {
        format!("{settings}[taskbar]\non_every_output = false\n")
    };
    start_with(&settings, outputs)
}

/// Starts vaht on [`OUTPUTS`] with a solid wallpaper, `settings` as they
/// are and `outputs` (`outputs.toml`), with a client.
fn start_with(settings: &str, outputs: &str) -> (HeadlessVaht, TestClient) {
    let picture = solid_png(16, SKY);
    let settings = format!("[wallpaper]\nimage = \"sky.png\"\nfit = \"tile\"\n{settings}");
    let vaht = HeadlessVaht::start_with_outputs(
        Path::new(EXECUTABLE),
        OUTPUTS,
        &[
            ("settings.toml", settings.as_bytes()),
            ("outputs.toml", outputs.as_bytes()),
            ("sky.png", &picture),
        ],
    );
    let client = TestClient::connect(vaht.socket());
    (vaht, client)
}

#[test]
fn a_pseudo_transparent_window_across_outputs_shows_the_wallpaper_on_each() {
    /// How much of the window is left of the second output.
    const ON_FIRST: u32 = 100;
    /// Where the windows' frames begin, from the top.
    const TOP: u32 = 100;
    let rule = format!(
        "[[rule]]\nmatch = {{ app_id = \"vaht.test\" }}\n\
         position = {{ anchor = \"top-left\", offset = [{}, {TOP}] }}\n\
         pseudo_transparent = true\n",
        FIRST_WIDTH - ON_FIRST
    );
    let picture = solid_png(16, SKY);
    let vaht = HeadlessVaht::start_with_outputs(
        Path::new(EXECUTABLE),
        OUTPUTS,
        &[
            (
                "settings.toml",
                b"[wallpaper]\nimage = \"sky.png\"\nfit = \"tile\"\n",
            ),
            ("rules.toml", rule.as_bytes()),
            ("sky.png", &picture),
        ],
    );
    let mut client = TestClient::connect(vaht.socket());
    // Two at the same place: the clear one has the other below it.
    client.open_windows(2);
    client.clear_window(1);
    let y = TOP + 100;
    let first = client.screenshot_of("HEADLESS-1");
    assert_eq!(first.rgb(FIRST_WIDTH - ON_FIRST / 2, y), SKY, "the first");
    let second = client.screenshot_of("HEADLESS-2");
    assert_eq!(second.rgb(ON_FIRST / 2, y), SKY, "the second");
}

#[test]
fn each_output_draws_the_windows_on_it_and_none_that_left() {
    let (vaht, mut client) = start_with("", "");
    client.open_windows(1);
    let shown_on = |client: &mut TestClient, connector: &str| {
        client
            .screenshot_of(connector)
            .bounds_of(WINDOW_COLOR)
            .is_some()
    };
    assert!(shown_on(&mut client, "HEADLESS-1"), "where it opened");
    assert!(!shown_on(&mut client, "HEADLESS-2"));
    run(&vaht, &["send-to-output", "2"]);
    assert!(shown_on(&mut client, "HEADLESS-2"), "where it was sent");
    assert!(!shown_on(&mut client, "HEADLESS-1"), "nothing left behind");
}

#[test]
fn every_output_has_a_taskbar_unless_settings_say_otherwise() {
    let (_vaht, mut client) = start_with("", "");
    for connector in ["HEADLESS-1", "HEADLESS-2"] {
        let screen = client.screenshot_of(connector);
        assert_ne!(
            screen.rgb(5, screen.height() - 2),
            SKY,
            "a taskbar on {connector}"
        );
    }
}

#[test]
fn older_tools_copy_the_screen_or_a_region_of_it() {
    let (_vaht, mut client) = with_files("", "");
    for waits_for_damage in [false, true] {
        let whole = client
            .wlr_screenshot(None, waits_for_damage)
            .expect("the screen copies");
        assert_eq!((whole.width(), whole.height()), (800, 600));
        assert_eq!(whole.rgb(400, 300), SKY, "the wallpaper");
        let part = client
            .wlr_screenshot(Some((100, 50, 20, 10)), waits_for_damage)
            .expect("the region copies");
        assert_eq!((part.width(), part.height()), (20, 10));
        assert_eq!(part.rgb(10, 5), SKY);
    }
}

#[test]
fn a_window_is_told_the_scale_of_the_output_it_is_on() {
    let (_vaht, mut client) = with_files(
        "",
        "[[output]]\nmatch = { connector = \"HEADLESS-1\" }\nscale = 1.5\n",
    );
    client.open_windows(1);
    // Apps that scale themselves (Firefox, GTK 4, Qt 6) draw at the
    // output's scale, not at 1 to be enlarged blurry; others draw at the
    // whole scale above it.
    assert_eq!(client.wait_for_fractional_scale(1.5), Some(1.5));
    assert_eq!(client.wait_for_preferred_scale(2), Some(2));
}

/// Returns the outputs `vaht outputs` lists.
fn listed_outputs(vaht: &HeadlessVaht) -> Vec<OutputDescription> {
    let output = Command::new(EXECUTABLE)
        .args(["--json", "outputs"])
        .env(vaht_ipc::SOCKET_VARIABLE, vaht.ipc_socket())
        .output()
        .expect("vaht runs");
    let reply: Reply = serde_json::from_slice(&output.stdout).expect("vaht prints one JSON reply");
    let Reply::Outputs { outputs, .. } = reply else {
        panic!("not an output list: {reply:?}");
    };
    outputs
}

/// Has vaht take a `screenshot` of `target` and returns it.
fn screenshot(vaht: &HeadlessVaht, target: &str) -> Screenshot {
    let directory =
        tempfile::tempdir().expect("the system's temporary directory takes new directories");
    run(
        vaht,
        &[
            "screenshot",
            target,
            directory
                .path()
                .to_str()
                .expect("the test's paths are UTF-8"),
        ],
    );
    Screenshot::saved_in(directory.path())
}

#[test]
fn a_screenshot_shows_every_output_as_they_are_laid_out() {
    let (vaht, _client) = two_outputs();
    let all = screenshot(&vaht, "all");
    assert_eq!((all.width(), all.height()), (800 + 640, 600));
    assert_eq!(all.rgb(5, 2), SKY, "the first output's wallpaper");
    assert_eq!(all.rgb(FIRST_WIDTH + 5, 2), SKY, "the second's");
    assert_eq!(
        all.alpha(FIRST_WIDTH + 5, 590),
        0,
        "below the shorter output, nothing"
    );
    let one = screenshot(&vaht, "output");
    assert_eq!(
        (one.width(), one.height()),
        (800, 600),
        "the pointer's output"
    );
}

#[test]
fn a_screenshot_of_a_turned_output_is_upright() {
    let (vaht, _client) = with_files(
        "",
        "[[output]]\nmatch = { connector = \"HEADLESS-1\" }\ntransform = \"90\"\n",
    );
    let turned = screenshot(&vaht, "output");
    assert_eq!((turned.width(), turned.height()), (600, 800), "upright");
    assert_ne!(
        turned.rgb(5, turned.height() - 2),
        SKY,
        "the taskbar along its bottom"
    );
    assert_eq!(turned.rgb(5, 2), SKY, "the wallpaper above");
    let all = screenshot(&vaht, "all");
    assert_eq!((all.width(), all.height()), (600 + 640, 800));
}

#[test]
fn a_window_is_shot_alone_or_with_its_frame() {
    let (vaht, mut client) = two_outputs();
    client.open_windows(1);
    let content = screenshot(&vaht, "window");
    assert_eq!((content.width(), content.height()), WINDOW_SIZE);
    assert_eq!(content.rgb(5, 5), WINDOW_COLOR);
    let framed = screenshot(&vaht, "framed-window");
    assert!(
        framed.width() > WINDOW_SIZE.0 && framed.height() > WINDOW_SIZE.1,
        "the frame around it ({}x{})",
        framed.width(),
        framed.height()
    );
    assert_eq!(
        framed.rgb(framed.width() / 2, framed.height() / 2),
        WINDOW_COLOR,
        "the content inside"
    );
    assert_ne!(framed.rgb(1, 1), WINDOW_COLOR, "the frame's corner");
}

/// Returns which outputs `vaht outputs` lists as on, by connector,
/// the primary one marked with `*`.
fn outputs_on(vaht: &HeadlessVaht) -> Vec<String> {
    listed_outputs(vaht)
        .into_iter()
        .filter(|output| output.is_enabled)
        .map(|output| {
            let mark = if output.is_primary { "*" } else { "" };
            format!("{mark}{}", output.connector)
        })
        .collect()
}

/// Rewrites `vaht`'s `outputs.toml` with `outputs` and waits until it
/// reloads.
fn rewrite_outputs(vaht: &HeadlessVaht, outputs: &str) {
    let reloads = vaht.logged_count("configuration reloaded");
    std::fs::write(vaht.config_directory().join("outputs.toml"), outputs)
        .expect("outputs.toml is rewritten");
    vaht.wait_for_logged("configuration reloaded", reloads + 1);
}

#[test]
fn each_output_is_captured_at_its_own_size() {
    let (_vaht, mut client) = two_outputs();
    let first = client.screenshot_of("HEADLESS-1");
    let second = client.screenshot_of("HEADLESS-2");
    assert_eq!((first.width(), first.height()), (800, 600));
    assert_eq!((second.width(), second.height()), (640, 480));
}

#[test]
fn a_window_moved_past_the_first_output_shows_on_the_second() {
    let (_vaht, mut client) = two_outputs();
    client.open_windows(1);
    let content = client
        .screenshot_of("HEADLESS-1")
        .bounds_of(WINDOW_COLOR)
        .expect("the window opens on the first output");
    let middle = (
        u32::midpoint(content.left, content.right),
        u32::midpoint(content.top, content.bottom),
    );
    client.hold_alt();
    client.drag(middle, (middle.0 + FIRST_WIDTH, middle.1), BUTTON_LEFT);
    client.release_modifiers();
    assert_eq!(
        client.screenshot_of("HEADLESS-1").bounds_of(WINDOW_COLOR),
        None,
        "the window left the first output"
    );
    // The second output's left edge is the layout's x = 800, so the window
    // is as far into it as it was into the first.
    assert_eq!(
        client.screenshot_of("HEADLESS-2").bounds_of(WINDOW_COLOR),
        Some(content)
    );
}

#[test]
fn a_window_opens_on_the_output_the_pointer_is_on() {
    let (_vaht, mut client) = two_outputs();
    client.move_pointer_to(FIRST_WIDTH + 100, 100);
    client.open_windows(1);
    assert_eq!(
        client.screenshot_of("HEADLESS-1").bounds_of(WINDOW_COLOR),
        None
    );
    assert!(
        client
            .screenshot_of("HEADLESS-2")
            .bounds_of(WINDOW_COLOR)
            .is_some(),
        "the window opened on the second output"
    );
}

#[test]
fn a_window_maximizes_on_its_own_output() {
    let (_vaht, mut client) = two_outputs();
    client.move_pointer_to(FIRST_WIDTH + 100, 100);
    client.open_windows(1);
    client.type_chord(&[keys::LEFT_SUPER, keys::UP]);
    let second = client.screenshot_of("HEADLESS-2");
    // The taskbar is on the first output, so all of the second is usable.
    let whole = Bounds {
        left: 0,
        top: 0,
        right: second.width() - 1,
        bottom: second.height() - 1,
    };
    assert_eq!(
        second.bounds_of(WINDOW_COLOR),
        Some(BUILT_IN_METRICS.content_within_borderless(whole))
    );
    assert_eq!(
        client.screenshot_of("HEADLESS-1").bounds_of(WINDOW_COLOR),
        None
    );
}

#[test]
fn a_program_opening_maximized_and_drawing_its_own_frame_fills_the_usable_area() {
    // Brave restoring a maximized window: placed maximized before it has a
    // size or has said it draws its own frame, it filled the area a frame
    // would have left, a titlebar's height short of the taskbar.
    let (_vaht, mut client) = two_outputs();
    client.open_self_decorated_window_maximized();
    let first = client.screenshot_of("HEADLESS-1");
    let shown = first.bounds_of(WINDOW_COLOR).expect("the window shows");
    // Its own frame: it covers the whole usable area, above the taskbar.
    assert_eq!(
        shown,
        Bounds {
            left: 0,
            top: 0,
            right: first.width() - 1,
            bottom: first.height() - 1 - BUILT_IN_METRICS.taskbar_height,
        }
    );
}

#[test]
fn a_maximized_window_that_then_draws_its_own_frame_fills_the_area_the_frame_took() {
    let (_vaht, mut client) = two_outputs();
    client.open_windows(1);
    client.type_chord(&[keys::LEFT_SUPER, keys::UP]);
    let with_frame = client.screenshot_of("HEADLESS-1");
    let usable = Bounds {
        left: 0,
        top: 0,
        right: with_frame.width() - 1,
        bottom: with_frame.height() - 1 - BUILT_IN_METRICS.taskbar_height,
    };
    assert_eq!(
        with_frame.bounds_of(WINDOW_COLOR),
        Some(BUILT_IN_METRICS.content_within_borderless(usable)),
        "under vaht's titlebar to begin with"
    );
    client.switch_to_own_frame(0);
    let without = client.screenshot_of("HEADLESS-1");
    assert_eq!(
        without.bounds_of(WINDOW_COLOR),
        Some(usable),
        "no frame of vaht's, so all of the area"
    );
}

#[test]
fn the_wallpaper_covers_every_output() {
    let (_vaht, mut client) = two_outputs();
    assert_eq!(client.screenshot_of("HEADLESS-1").rgb(5, 5), SKY);
    let second = client.screenshot_of("HEADLESS-2");
    assert_eq!(second.rgb(5, 5), SKY);
    assert_eq!(second.rgb(second.width() - 1, second.height() - 1), SKY);
}

#[test]
fn the_taskbar_shows_on_the_output_the_settings_name() {
    let (_vaht, mut client) = with_settings("[taskbar]\noutput = \"HEADLESS-2\"\n");
    let first = client.screenshot_of("HEADLESS-1");
    assert_eq!(first.rgb(5, first.height() - 2), SKY, "no taskbar here");
    let second = client.screenshot_of("HEADLESS-2");
    assert_ne!(
        second.rgb(5, second.height() - 2),
        SKY,
        "the taskbar is here"
    );
}

#[test]
fn taskbar_to_output_moves_the_taskbar_by_head_or_connector() {
    let (vaht, mut client) = two_outputs();
    let has_taskbar = |client: &mut TestClient, connector: &str| {
        let screenshot = client.screenshot_of(connector);
        screenshot.rgb(5, screenshot.height() - 2) != SKY
    };
    assert!(
        has_taskbar(&mut client, "HEADLESS-1"),
        "on the primary output"
    );
    run(&vaht, &["taskbar-to-output", "next"]);
    assert!(!has_taskbar(&mut client, "HEADLESS-1"));
    assert!(
        has_taskbar(&mut client, "HEADLESS-2"),
        "moved to the next head"
    );
    run(&vaht, &["taskbar-to-output", "HEADLESS-1"]);
    assert!(
        has_taskbar(&mut client, "HEADLESS-1"),
        "back by its connector"
    );
    assert!(!has_taskbar(&mut client, "HEADLESS-2"));
}

#[test]
fn a_layer_surface_opens_on_the_output_the_pointer_is_on() {
    let (_vaht, mut client) = two_outputs();
    client.move_pointer_to(FIRST_WIDTH + 100, 100);
    client.open_backdrop(TestLayer::Background, BACKDROP);
    assert_eq!(client.screenshot_of("HEADLESS-1").rgb(5, 5), SKY);
    assert_eq!(client.screenshot_of("HEADLESS-2").rgb(5, 5), BACKDROP);
}

#[test]
fn outputs_go_where_outputs_toml_puts_them() {
    let (vaht, mut client) = with_files(
        "",
        "[[output]]\nmatch = { connector = \"HEADLESS-2\" }\nposition = [0, 0]\n\
         mode = \"1024x768\"\nprimary = true\n",
    );
    let listed = listed_outputs(&vaht);
    let summary: Vec<_> = listed
        .iter()
        .map(|output| {
            (
                output.connector.as_str(),
                output.position,
                output.is_primary,
            )
        })
        .collect();
    assert_eq!(
        summary,
        [
            ("HEADLESS-1", [1024, 0], false),
            ("HEADLESS-2", [0, 0], true)
        ]
    );
    let second = client.screenshot_of("HEADLESS-2");
    assert_eq!((second.width(), second.height()), (1024, 768));
    // The taskbar shows on the primary output by default.
    assert_ne!(
        second.rgb(5, second.height() - 2),
        SKY,
        "the taskbar is here"
    );
    let first = client.screenshot_of("HEADLESS-1");
    assert_eq!(first.rgb(5, first.height() - 2), SKY, "no taskbar here");
}

#[test]
fn turning_an_output_off_brings_its_windows_to_the_primary_one() {
    let first_only = "[[profile]]\nname = \"first\"\n\
                      outputs = [{ match = { connector = \"HEADLESS-1\" } }]\n";
    let (vaht, mut client) = with_files("", first_only);
    client.move_pointer_to(FIRST_WIDTH + 100, 100);
    client.open_windows(1);
    let apply = Request::ApplyProfile {
        name: "first".to_owned(),
        revert_after_seconds: None,
    };
    assert_eq!(request(&vaht, &apply), Reply::Done {});
    let listed = listed_outputs(&vaht);
    assert!(!listed[1].is_enabled, "{listed:?}");
    assert!(
        client
            .screenshot_of("HEADLESS-1")
            .bounds_of(WINDOW_COLOR)
            .is_some(),
        "the window came to the first output"
    );
}

#[test]
fn editing_outputs_toml_applies_nothing_until_the_person_applies_a_profile() {
    let (vaht, _client) = with_files("", "");
    rewrite_outputs(
        &vaht,
        "[[output]]\nmatch = { connector = \"HEADLESS-2\" }\nenabled = false\n",
    );
    let listed = listed_outputs(&vaht);
    assert!(
        listed[1].is_enabled,
        "the edit changed no output: {listed:?}"
    );
}

/// Two profiles, the first applying itself when HEADLESS-2 is there, and
/// hooks writing what they are told into `results`.
fn profiles(results: &Path) -> String {
    let hook = |name: &str| format!("printf '%s\\n' >> {}", results.join(name).display());
    format!(
        "[[profile]]\nname = \"right\"\nwhen_connected = [{{ connector = \"HEADLESS-2\" }}]\n\
         outputs = [{{ match = {{ connector = \"HEADLESS-2\" }}, position = [0, 0] }}]\n\n\
         [[profile]]\nname = \"both\"\n\
         primary = [{{ connector = \"HEADLESS-1\" }}, {{ connector = \"HEADLESS-2\" }}]\n\
         outputs = [\n  {{ match = {{ connector = \"HEADLESS-1\" }} }},\n  \
         {{ match = {{ connector = \"HEADLESS-2\" }} }},\n]\n\n\
         [hooks]\nprofile_applied = \"{}\"\nprimary_output_changed = \"{}\"\n",
        hook("profile"),
        hook("primary")
    )
}

#[test]
fn a_profile_applies_itself_and_cycling_moves_through_profiles_and_primaries() {
    let results = tempfile::tempdir().expect("a directory for the hooks");
    let (vaht, _client) = with_files("", &profiles(results.path()));
    let profile_file = results.path().join("profile");
    let primary_file = results.path().join("primary");
    assert_eq!(
        outputs_on(&vaht),
        ["*HEADLESS-2"],
        "the right profile applied itself"
    );
    // At start, the hooks hear of the profile and the primary output.
    wait_for_file(&profile_file, |text| text == "right\n");
    wait_for_file(&primary_file, |text| text == "HEADLESS-2\n");

    run(&vaht, &["cycle-profile"]);
    assert_eq!(outputs_on(&vaht), ["*HEADLESS-1", "HEADLESS-2"]);
    wait_for_file(&profile_file, |text| text == "right\nboth\n");
    wait_for_file(&primary_file, |text| text == "HEADLESS-2\nHEADLESS-1\n");

    run(&vaht, &["cycle-primary-output"]);
    assert_eq!(outputs_on(&vaht), ["HEADLESS-1", "*HEADLESS-2"]);
    wait_for_file(&primary_file, |text| {
        text == "HEADLESS-2\nHEADLESS-1\nHEADLESS-2\n"
    });

    run(&vaht, &["apply-profile", "right"]);
    assert_eq!(outputs_on(&vaht), ["*HEADLESS-2"]);
}

/// A desk of two outputs whose outputs file is rewritten to plug and
/// unplug them, with a client.
struct Desk {
    /// The compositor.
    vaht: HeadlessVaht,
    /// The client whose windows the desk's outputs show.
    client: TestClient,
    /// Holds the outputs file.
    directory: tempfile::TempDir,
}

impl Desk {
    /// Starts vaht with LEFT (800×600) and RIGHT (640×480) plugged in.
    fn new() -> Self {
        Self::with_files(&[])
    }

    /// Starts vaht as [`Self::new`] does, with the configuration `files`.
    fn with_files(files: &[(&str, &[u8])]) -> Self {
        let directory = tempfile::tempdir().expect("a directory for the outputs file");
        let file = directory.path().join("outputs");
        std::fs::write(&file, "LEFT 800x600\nRIGHT 640x480\n").expect("the file is written");
        let vaht = HeadlessVaht::start_with_output_file(Path::new(EXECUTABLE), &file, files);
        let client = TestClient::connect(vaht.socket());
        Self {
            vaht,
            client,
            directory,
        }
    }

    /// Makes the outputs plugged in the ones `outputs` lists, and waits
    /// until vaht has followed: `event` logged once more.
    fn plug(&self, outputs: &str, event: &str) {
        let seen = self.vaht.logged_count(event);
        let file = self.directory.path().join("outputs");
        let temporary = self.directory.path().join("outputs.new");
        std::fs::write(&temporary, outputs).expect("the file is written");
        std::fs::rename(&temporary, &file).expect("the file is replaced");
        self.vaht.wait_for_logged(event, seen + 1);
    }
}

/// `outputs.toml` with RIGHT off: LEFT alone is lit, as a television is
/// beside a laptop's screen left off.
const RIGHT_OFF: &[u8] = b"[[output]]\nmatch = { connector = \"RIGHT\" }\nenabled = false\n";

/// The color a test's locker fills its surfaces with.
const LOCKER_COLOR: [u8; 3] = [0x30, 0x30, 0x90];

#[test]
fn while_locked_an_output_going_lights_no_other_until_the_first_input() {
    let mut desk = Desk::with_files(&[("outputs.toml", RIGHT_OFF)]);
    assert_eq!(outputs_on(&desk.vaht), ["*LEFT"]);
    assert!(desk.client.lock_session(LOCKER_COLOR));
    // Switched off at its button: to vaht, unplugged.
    desk.plug("RIGHT 640x480\n", "output disconnected");
    assert_eq!(
        outputs_on(&desk.vaht),
        [] as [&str; 0],
        "nothing lights while locked"
    );
    let set_up = desk.vaht.logged_count("outputs set up again");
    desk.client.move_pointer_to(10, 10);
    desk.vaht
        .wait_for_logged("outputs set up again", set_up + 1);
    assert_eq!(
        outputs_on(&desk.vaht),
        ["*RIGHT"],
        "at the first input, one is on, to unlock on"
    );
}

#[test]
fn while_locked_an_output_going_lights_another_at_once_if_the_settings_say() {
    let mut desk = Desk::with_files(&[
        ("outputs.toml", RIGHT_OFF),
        ("settings.toml", b"[lock]\nhold_outputs = false\n"),
    ]);
    assert!(desk.client.lock_session(LOCKER_COLOR));
    desk.plug("RIGHT 640x480\n", "output disconnected");
    assert_eq!(outputs_on(&desk.vaht), ["*RIGHT"]);
}

#[test]
fn an_output_plugged_in_joins_the_layout_on_the_right() {
    let mut desk = Desk::new();
    desk.plug(
        "LEFT 800x600\nRIGHT 640x480\nTHIRD 320x240\n",
        "output connected",
    );
    let listed = listed_outputs(&desk.vaht);
    let third = listed
        .iter()
        .find(|output| output.connector == "THIRD")
        .expect("the test's setup lists it");
    assert_eq!(third.position, [1440, 0]);
    let screenshot = desk.client.screenshot_of("THIRD");
    assert_eq!((screenshot.width(), screenshot.height()), (320, 240));
}

#[test]
fn a_display_has_what_it_is_given_on_any_connector_which_wins_where_it_has_its_own() {
    const BY_DISPLAY: [u8; 3] = [0x20, 0x40, 0xc0];
    const BY_CONNECTOR: [u8; 3] = [0xc0, 0x20, 0x40];
    let settings = "[wallpaper]\nbackground = { solid = \"#102030\" }\n\
                    [wallpaper.outputs.\"vaht headless\"]\n\
                    background = { solid = \"#2040c0\" }\n\
                    [wallpaper.outputs.LEFT]\nbackground = { solid = \"#c02040\" }\n";
    let mut desk = Desk::with_files(&[("settings.toml", settings.as_bytes())]);
    let mut color = |output| desk.client.screenshot_of(output).rgb(5, 200);
    assert_eq!(color("LEFT"), BY_CONNECTOR);
    assert_eq!(color("RIGHT"), BY_DISPLAY);
    desk.plug(
        "LEFT 800x600\nRIGHT 640x480\nNEW 640x480\n",
        "output connected",
    );
    let new = desk.client.screenshot_of("NEW").rgb(5, 200);
    assert_eq!(new, BY_DISPLAY, "on a connector it was not on before");
}

#[test]
fn a_style_for_an_output_is_saved_for_its_display_unless_another_is_the_same() {
    let desk = Desk::new();
    let style_saved = |style: &str| {
        run(&desk.vaht, &["set-style", "--output", "LEFT", style]);
        run(&desk.vaht, &["save-settings"]);
        std::fs::read_to_string(desk.vaht.config_directory().join("settings.toml"))
            .expect("the settings were saved")
    };
    let of_two = style_saved("classic");
    assert!(of_two.contains("[outputs.LEFT]"), "{of_two}");
    run(
        &desk.vaht,
        &["set-style", "--output", "LEFT", "--match-wider"],
    );
    desk.plug("LEFT 800x600\n", "output disconnected");
    let of_one = style_saved("classic");
    assert!(of_one.contains("[outputs.\"vaht headless\"]"), "{of_one}");
    assert!(!of_one.contains("LEFT"), "{of_one}");
}

#[test]
fn unplugging_an_output_brings_its_windows_to_the_others() {
    let mut desk = Desk::new();
    desk.client.move_pointer_to(900, 100);
    desk.client.open_windows(1);
    assert!(
        desk.client
            .screenshot_of("RIGHT")
            .bounds_of(WINDOW_COLOR)
            .is_some(),
        "the window opened on the right"
    );
    desk.plug("LEFT 800x600\n", "output disconnected");
    assert_eq!(
        outputs_on(&desk.vaht),
        ["*LEFT"],
        "only the left output is left"
    );
    assert!(
        desk.client
            .screenshot_of("LEFT")
            .bounds_of(WINDOW_COLOR)
            .is_some(),
        "the window came to the left output"
    );
}

#[test]
fn a_window_goes_back_to_its_output_when_it_is_plugged_in_again() {
    let mut desk = Desk::new();
    desk.client.move_pointer_to(900, 100);
    desk.client.open_windows(1);
    let on_right = desk
        .client
        .screenshot_of("RIGHT")
        .bounds_of(WINDOW_COLOR)
        .expect("the window opened on the right");
    desk.plug("LEFT 800x600\n", "output disconnected");
    desk.plug("LEFT 800x600\nRIGHT 640x480\n", "output connected");
    let back = desk
        .client
        .screenshot_of("RIGHT")
        .bounds_of(WINDOW_COLOR)
        .expect("the window is back on the right");
    assert_eq!(
        (back.left, back.top),
        (on_right.left, on_right.top),
        "where it was"
    );
    assert!(
        desk.client
            .screenshot_of("LEFT")
            .bounds_of(WINDOW_COLOR)
            .is_none(),
        "and gone from the left"
    );
}

#[test]
fn a_window_moved_while_its_output_was_away_stays_put() {
    let mut desk = Desk::new();
    desk.client.move_pointer_to(900, 100);
    desk.client.open_windows(1);
    desk.plug("LEFT 800x600\n", "output disconnected");
    run(&desk.vaht, &["move", "-100", "10"]);
    desk.plug("LEFT 800x600\nRIGHT 640x480\n", "output connected");
    assert!(
        desk.client
            .screenshot_of("RIGHT")
            .bounds_of(WINDOW_COLOR)
            .is_none(),
        "the user put it on the left"
    );
}

#[test]
fn unplugging_the_primary_output_moves_the_taskbar() {
    let mut desk = Desk::new();
    desk.plug("RIGHT 640x480\n", "output disconnected");
    assert_eq!(outputs_on(&desk.vaht), ["*RIGHT"]);
    let right = desk.client.screenshot_of("RIGHT");
    assert_ne!(
        right.rgb(5, right.height() - BUILT_IN_METRICS.taskbar_height / 2),
        right.rgb(5, 5),
        "the taskbar is on the right output now"
    );
}

#[test]
fn an_output_whose_mode_changes_is_laid_out_again() {
    let desk = Desk::new();
    desk.plug("LEFT 1024x768\nRIGHT 640x480\n", "output changed");
    let listed = listed_outputs(&desk.vaht);
    let right = listed
        .iter()
        .find(|output| output.connector == "RIGHT")
        .expect("the test's setup lists it");
    assert_eq!(right.position, [1024, 0], "moved over for the wider left");
}

#[test]
fn a_panel_on_an_output_unplugged_is_closed() {
    let mut desk = Desk::new();
    desk.client.move_pointer_to(900, 100);
    desk.client.open_backdrop(TestLayer::Background, BACKDROP);
    assert_eq!(desk.client.closed_layers(), 0);
    desk.plug("LEFT 800x600\n", "output disconnected");
    assert_eq!(
        desk.client.closed_layers(),
        1,
        "told, so it can open again elsewhere"
    );
}

#[test]
fn an_output_turned_off_comes_on_again_when_asked_or_at_any_input() {
    let (vaht, mut client) = two_outputs();
    let mut control = OutputPowerControl::connect(vaht.socket());
    let mut watcher = OutputPowerControl::connect(vaht.socket());
    assert!(control.wait_for(true), "on to begin with");
    control.set(false);
    assert!(watcher.wait_for(false), "every control is told");
    control.set(true);
    assert!(watcher.wait_for(true));
    control.set(false);
    assert!(watcher.wait_for(false));
    client.move_pointer_to(10, 10);
    assert!(control.wait_for(true), "input wakes it");
}

#[test]
fn a_window_is_told_to_draw_only_when_its_output_is_drawn() {
    // A window told it may draw whenever vaht draws anything, rather than
    // when its own output does, draws as fast as vaht goes: a game on
    // native Wayland drew 154 frames a second on a 60 Hz output.
    let (vaht, mut client) = two_outputs();
    client.open_windows(1);
    // Counted from vaht's first frame on, which alone takes a third of a
    // second in a debug build.
    client.wait_for_frame_callback(0);
    let while_on = client.count_frame_callbacks(0, Duration::from_millis(500));
    // A 60 Hz output gives about 30 in that time; a loaded machine gives
    // fewer, and a window told to draw at all gives several.
    assert!(while_on >= 5, "a shown window is told to draw ({while_on})");
    assert!(
        while_on <= 40,
        "no more than its output's refreshes ({while_on})"
    );
    let mut control = OutputPowerControl::connect(vaht.socket());
    assert!(control.wait_for(true), "on to begin with");
    control.set(false);
    assert!(control.wait_for(false));
    let while_off = client.count_frame_callbacks(0, Duration::from_millis(500));
    assert_eq!(
        while_off, 0,
        "a window on an output asleep is not told to draw"
    );
    control.set(true);
    assert!(control.wait_for(true));
    let again = client.count_frame_callbacks(0, Duration::from_millis(500));
    assert!(again >= 5, "told again once its output wakes ({again})");
}

#[test]
fn one_night_light_at_a_time_changes_an_outputs_colors() {
    let (vaht, _client) = two_outputs();
    let mut first = GammaControl::connect(vaht.socket());
    let size = first.size().expect("told the ramps' size");
    let second = GammaControl::connect(vaht.socket());
    assert_eq!(second.size(), None, "another program controls the output");

    let ramps: Vec<u16> = (0..size * 3)
        .map(|level| u16::try_from(level).unwrap_or(0))
        .collect();
    first.send_ramps(&ramps);
    vaht.wait_for_logged("gamma set output=\"HEADLESS-1\" is_normal=false", 1);
    first.release();
    vaht.wait_for_logged("gamma set output=\"HEADLESS-1\" is_normal=true", 1);

    let mut third = GammaControl::connect(vaht.socket());
    assert!(third.size().is_some(), "free again");
    third.send_ramps(&ramps[..3]);
    assert!(third.has_failed(), "too few values");
}

#[test]
fn ramps_never_written_fail_without_holding_vaht_up() {
    let (vaht, _client) = two_outputs();
    let mut control = GammaControl::connect(vaht.socket());
    control.send_unwritten_pipe();
    assert!(control.has_failed());
}

#[test]
fn a_program_arranging_outputs_sees_them_and_moves_them() {
    let (vaht, _client) = two_outputs();
    let mut randr = OutputConfigurator::connect(vaht.socket());
    let heads = randr.wait_for(|heads| heads.len() == 2);
    let summary: Vec<_> = heads
        .iter()
        .map(|head| {
            (
                head.name.as_str(),
                head.is_enabled,
                head.position,
                head.size,
            )
        })
        .collect();
    assert_eq!(
        summary,
        [
            ("HEADLESS-1", true, (0, 0), Some((800, 600))),
            ("HEADLESS-2", true, (800, 0), Some((640, 480))),
        ]
    );
    let stale = randr.serial().map(|serial| serial.wrapping_sub(1));

    assert_eq!(
        randr.apply(
            &[
                ("HEADLESS-2", HeadChange::At(0, 0)),
                ("HEADLESS-1", HeadChange::At(640, 0))
            ],
            None
        ),
        Some(ConfigurationResult::Succeeded)
    );
    let heads = randr.wait_for(|heads| heads.iter().any(|head| head.position == (640, 0)));
    assert_eq!(heads[0].position, (640, 0), "told of the change");
    let listed: Vec<_> = listed_outputs(&vaht)
        .iter()
        .map(|output| (output.connector.clone(), output.position))
        .collect();
    assert_eq!(
        listed,
        [
            ("HEADLESS-1".to_owned(), [640, 0]),
            ("HEADLESS-2".to_owned(), [0, 0])
        ]
    );

    assert_eq!(
        randr.apply(&[("HEADLESS-1", HeadChange::At(0, 0))], stale),
        Some(ConfigurationResult::Canceled),
        "made for outputs since changed"
    );
    assert_eq!(
        randr.apply(
            &[
                ("HEADLESS-1", HeadChange::Off),
                ("HEADLESS-2", HeadChange::Off)
            ],
            None
        ),
        Some(ConfigurationResult::Failed),
        "every output off"
    );
    assert_eq!(
        randr.apply(&[("HEADLESS-2", HeadChange::Off)], None),
        Some(ConfigurationResult::Succeeded)
    );
    assert_eq!(outputs_on(&vaht), ["*HEADLESS-1"]);
}

#[test]
fn a_turned_output_is_captured_as_it_shows() {
    let (_vaht, mut client) = with_files(
        "",
        "[[output]]\nmatch = { connector = \"HEADLESS-1\" }\ntransform = \"90\"\n",
    );
    let turned = client.screenshot_of("HEADLESS-1");
    assert_eq!((turned.width(), turned.height()), (600, 800), "upright");
    assert_ne!(
        turned.rgb(5, turned.height() - 2),
        SKY,
        "the taskbar along its bottom"
    );
    assert_eq!(turned.rgb(5, 2), SKY, "the wallpaper above");
}

#[test]
fn a_window_dragged_along_with_a_drag_stays_where_it_is_dropped_on_another_output() {
    let (_vaht, mut client) = two_outputs();
    client.open_windows(2);
    let first = client
        .screenshot_of("HEADLESS-1")
        .bounds_of(WINDOW_COLOR)
        .expect("the windows show");
    // A tab dragged out of the first window, onto the second output.
    let drop = (FIRST_WIDTH + 200, 200);
    client.drag_window_along((0, 1), (10, 10), (first.left + 5, first.top + 5), drop);
    let on_second =
        |client: &mut TestClient| client.screenshot_of("HEADLESS-2").bounds_of(WINDOW_COLOR);
    assert!(
        on_second(&mut client).is_some(),
        "carried onto the second output"
    );
    client.release(BUTTON_LEFT);
    client.move_pointer_to(drop.0 + 50, drop.1 + 50);
    let dropped = on_second(&mut client).expect("left on the second output");
    assert!(
        dropped.left <= 200 && dropped.top <= 200,
        "left where it was dropped: {dropped:?}"
    );
}

/// Returns the output profile `vaht outputs` says is applied.
fn applied_profile(vaht: &HeadlessVaht) -> Option<String> {
    let output = Command::new(EXECUTABLE)
        .args(["--json", "outputs"])
        .env(vaht_ipc::SOCKET_VARIABLE, vaht.ipc_socket())
        .output()
        .expect("vaht runs");
    let reply: Reply = serde_json::from_slice(&output.stdout).expect("vaht prints one JSON reply");
    let Reply::Outputs { profile, .. } = reply else {
        panic!("not an output list: {reply:?}");
    };
    profile
}

#[test]
fn the_outputs_as_they_are_can_be_saved_as_a_profile_that_applies_itself() {
    let (vaht, _client) = with_files(
        "",
        "[[output]]\nmatch = { connector = \"HEADLESS-2\" }\nscale = 1.5\n\
         # Mine, to keep.\n",
    );
    assert_eq!(applied_profile(&vaht), None, "no profile yet");
    let reloads = 0;
    run(&vaht, &["save-profile", "desk"]);
    let path = vaht.config_directory().join("outputs.toml");
    let text = wait_for_file(&path, |text| text.contains("name = \"desk\""));
    assert!(text.contains("# Mine, to keep."), "{text}");
    // Two displays that are the same: the connector tells them apart.
    for connector in ["HEADLESS-1", "HEADLESS-2"] {
        let written = format!(
            "match = {{ connector = \"{connector}\", make = \"vaht\", model = \"headless\" }}"
        );
        assert!(text.contains(&written), "{text}");
    }
    assert!(
        text.contains("scale = 1.5"),
        "the other output's scale: {text}"
    );
    // Written, read again, and applied: its outputs are the ones connected.
    vaht.wait_for_logged("configuration reloaded", reloads + 1);
    assert_eq!(applied_profile(&vaht).as_deref(), Some("desk"));
    // Saved again under the same name, it replaces itself.
    run(&vaht, &["save-profile", "desk"]);
    vaht.wait_for_logged("configuration reloaded", reloads + 2);
    let again = std::fs::read_to_string(&path).expect("the file was written before it is read");
    assert_eq!(again.matches("name = \"desk\"").count(), 1, "{again}");
}

#[test]
fn a_screen_copied_again_while_nothing_changed_is_the_picture_taken_before() {
    let (vaht, mut client) = with_files("", "");
    let first = client
        .wlr_screenshot(None, false)
        .expect("the screen copies");
    let again = client
        .wlr_screenshot(None, false)
        .expect("the screen copies");
    vaht.wait_for_logged("a screen copy is the last one again", 1);
    assert_eq!(first.rgb(400, 300), again.rgb(400, 300));
    // Something shows that did not: a new picture, with it in.
    client.open_windows(1);
    let changed = client
        .wlr_screenshot(None, false)
        .expect("the screen copies");
    assert_ne!(
        (0..600).map(|y| changed.rgb(100, y)).collect::<Vec<_>>(),
        (0..600).map(|y| first.rgb(100, y)).collect::<Vec<_>>(),
        "the window is in the new picture"
    );
}

/// Returns the profiles `vaht` describes.
fn described_profiles(vaht: &HeadlessVaht) -> Vec<ProfileDescription> {
    let reply = request(vaht, &Request::Profiles {});
    let Reply::Profiles { profiles, .. } = reply else {
        panic!("not profiles: {reply:?}");
    };
    profiles
}

/// Returns the arrangement that turns HEADLESS-2 off, to be gone back from
/// after `revert_after_seconds`.
fn turn_second_off(revert_after_seconds: Option<u32>) -> Request {
    Request::ArrangeOutputs {
        outputs: vec![OutputChange {
            is_enabled: Some(false),
            ..OutputChange::to("HEADLESS-2".to_owned())
        }],
        revert_after_seconds,
    }
}

#[test]
fn an_arrangement_not_kept_in_time_goes_back_and_a_kept_one_stays() {
    let (vaht, _client) = start_with("", "");
    let both = outputs_on(&vaht);
    assert_eq!(request(&vaht, &turn_second_off(Some(1))), Reply::Done {});
    assert_eq!(outputs_on(&vaht), ["*HEADLESS-1"]);
    vaht.wait_for_logged("the outputs go back to what they were", 1);
    assert_eq!(outputs_on(&vaht), both);

    assert_eq!(request(&vaht, &turn_second_off(Some(600))), Reply::Done {});
    assert_eq!(request(&vaht, &Request::KeepOutputs {}), Reply::Done {});
    assert_eq!(request(&vaht, &Request::RevertOutputs {}), Reply::Done {});
    assert_eq!(outputs_on(&vaht), ["*HEADLESS-1"], "nothing to go back to");
}

#[test]
fn a_profile_stays_in_use_while_its_outputs_are_arranged_otherwise() {
    let results = tempfile::tempdir().expect("a directory for the hooks");
    let (vaht, _client) = start_with("", &profiles(results.path()));
    let apply = Request::ApplyProfile {
        name: "both".to_owned(),
        revert_after_seconds: None,
    };
    assert_eq!(request(&vaht, &apply), Reply::Done {});
    assert_eq!(request(&vaht, &turn_second_off(None)), Reply::Done {});
    assert_eq!(outputs_on(&vaht), ["*HEADLESS-1"]);
    assert_eq!(applied_profile(&vaht).as_deref(), Some("both"));

    // Going back from a later try keeps what was kept, not what the profile
    // says.
    let Request::ArrangeOutputs { mut outputs, .. } = turn_second_off(None) else {
        panic!("an arrangement");
    };
    outputs[0].is_enabled = Some(true);
    outputs[0].position = Some([1920, 0]);
    let turn_on = Request::ArrangeOutputs {
        outputs,
        revert_after_seconds: Some(600),
    };
    assert_eq!(request(&vaht, &turn_on), Reply::Done {});
    assert_eq!(request(&vaht, &Request::RevertOutputs {}), Reply::Done {});
    assert_eq!(outputs_on(&vaht), ["*HEADLESS-1"]);
    assert_eq!(applied_profile(&vaht).as_deref(), Some("both"));
}

#[test]
fn an_arrangement_that_cannot_be_made_is_refused_with_why() {
    let (vaht, _client) = start_with("", "");
    let Request::ArrangeOutputs { mut outputs, .. } = turn_second_off(None) else {
        panic!("an arrangement");
    };
    outputs[0].connector = "DP-9".to_owned();
    let reply = request(
        &vaht,
        &Request::ArrangeOutputs {
            outputs,
            revert_after_seconds: None,
        },
    );
    assert!(
        matches!(&reply, Reply::Error { message, .. } if message.contains("DP-9 is not connected")),
        "{reply:?}"
    );
}

#[test]
fn profiles_are_described_applied_and_changed_in_place_over_ipc() {
    let results = tempfile::tempdir().expect("a directory for the hooks");
    let (vaht, _client) = start_with("", &format!("# Mine.\n\n{}", profiles(results.path())));
    let described = described_profiles(&vaht);
    assert_eq!(
        described
            .iter()
            .map(|profile| (profile.name.as_str(), profile.is_applied))
            .collect::<Vec<_>>(),
        [("right", true), ("both", false)]
    );
    assert_eq!(described[0].fields.when_connected, ["HEADLESS-2"]);
    assert!(
        described[1].fields.when_connected.is_empty(),
        "applied only when asked"
    );
    assert_eq!(described[1].missing, Vec::<String>::new());

    let apply = Request::ApplyProfile {
        name: "both".to_owned(),
        revert_after_seconds: None,
    };
    assert_eq!(request(&vaht, &apply), Reply::Done {});
    assert_eq!(outputs_on(&vaht), ["*HEADLESS-1", "HEADLESS-2"]);

    let fields = ProfileFields {
        computers: None,
        is_cycled: false,
        when_connected: Vec::new(),
        by_connector: BTreeSet::new(),
        audio: vec!["hdmi".to_owned()],
        look: None,
        wallpaper: None,
        interface: None,
    };
    let edit = |edit: ProfileEdit| {
        let reloads = vaht.logged_count("configuration reloaded");
        assert_eq!(
            request(&vaht, &Request::EditProfiles { edit }),
            Reply::Done {}
        );
        vaht.wait_for_logged("configuration reloaded", reloads + 1);
    };
    edit(ProfileEdit::Rename {
        from: "both".to_owned(),
        to: "desk".to_owned(),
    });
    edit(ProfileEdit::Save {
        name: "desk".to_owned(),
        fields: Box::new(fields.clone()),
        layout: ProfileLayout::Unchanged,
    });
    edit(ProfileEdit::Move {
        name: "desk".to_owned(),
        index: 0,
    });
    let described = described_profiles(&vaht);
    assert_eq!(described[0].name, "desk");
    assert_eq!(described[0].fields, fields);
    assert!(
        described[0].is_applied,
        "renamed, it is still the one applied"
    );
    let text = std::fs::read_to_string(vaht.config_directory().join("outputs.toml"))
        .expect("outputs.toml is there");
    assert!(
        text.starts_with("# Mine.\n\n[[profile]]\nname = \"desk\""),
        "{text}"
    );

    // An arrangement saved as a profile counts as that profile applied.
    assert_eq!(request(&vaht, &turn_second_off(None)), Reply::Done {});
    edit(ProfileEdit::Save {
        name: "left".to_owned(),
        fields: Box::new(ProfileFields {
            computers: None,
            is_cycled: true,
            when_connected: Vec::new(),
            by_connector: BTreeSet::new(),
            audio: Vec::new(),
            look: None,
            wallpaper: None,
            interface: None,
        }),
        layout: ProfileLayout::AsTheOutputsAre,
    });
    assert_eq!(outputs_on(&vaht), ["*HEADLESS-1"]);
    assert!(
        described_profiles(&vaht)
            .iter()
            .any(|profile| profile.name == "left" && profile.is_applied)
    );
    edit(ProfileEdit::Delete {
        name: "desk".to_owned(),
    });
    assert!(
        !described_profiles(&vaht)
            .iter()
            .any(|profile| profile.name == "desk")
    );
}

#[test]
fn applying_a_profile_with_audio_sets_it_and_one_without_does_not() {
    // A pattern no sink has, so nothing on this machine changes.
    let outputs = "[[profile]]\nname = \"quiet\"\n\
                   outputs = [{ match = { connector = \"HEADLESS-1\" } }]\n\n\
                   [[profile]]\nname = \"loud\"\naudio = [\"vaht-test-no-such-sink\"]\n\
                   outputs = [{ match = { connector = \"HEADLESS-2\" } }]\n";
    let (vaht, _client) = start_with("", outputs);
    run(&vaht, &["apply-profile", "quiet"]);
    run(&vaht, &["apply-profile", "loud"]);
    vaht.wait_for_logged("setting the profile's audio", 1);
}

#[test]
fn an_arrangement_made_by_hand_and_saved_keeps_what_the_profile_asked_of_the_output() {
    let outputs = "[[profile]]\nname = \"desk\"\n\
                   when_connected = [{ connector = \"HEADLESS-1\" }]\n\
                   outputs = [\n  { match = { connector = \"HEADLESS-1\" }, vrr = \"off\" },\n  \
                   { match = { connector = \"HEADLESS-2\" } },\n]\n";
    let (vaht, _client) = start_with("", outputs);
    // Twice: the second starts from an arrangement no file says.
    for _ in 0..2 {
        assert_eq!(request(&vaht, &turn_second_off(None)), Reply::Done {});
    }
    let edit = ProfileEdit::Save {
        name: "desk".to_owned(),
        fields: Box::new(ProfileFields {
            computers: None,
            is_cycled: true,
            when_connected: vec!["HEADLESS-1".to_owned()],
            by_connector: BTreeSet::from(["HEADLESS-1".to_owned()]),
            audio: Vec::new(),
            look: None,
            wallpaper: None,
            interface: None,
        }),
        layout: ProfileLayout::AsTheOutputsAre,
    };
    assert_eq!(
        request(&vaht, &Request::EditProfiles { edit }),
        Reply::Done {}
    );
    let text = std::fs::read_to_string(vaht.config_directory().join("outputs.toml"))
        .expect("outputs.toml is there");
    assert!(text.contains("vrr = \"off\""), "{text}");
    assert!(
        text.contains("when_connected = [\n    { connector = \"HEADLESS-1\" },\n]"),
        "only the output on is needed for it to apply itself: {text}"
    );
}

#[test]
fn a_window_maximizes_to_the_size_an_output_has_after_it_changes() {
    // Smithay keeps an output's free area from when its layer surfaces were
    // last laid out: an output given 4K kept its 1080p corner for snapping
    // and maximizing. Turning it changes its size as a new mode does.
    let (vaht, mut client) = two_outputs();
    let turned = Request::ArrangeOutputs {
        outputs: vec![OutputChange {
            transform: Some(OutputTransform::Turned90),
            ..OutputChange::to("HEADLESS-2".to_owned())
        }],
        revert_after_seconds: None,
    };
    assert_eq!(request(&vaht, &turned), Reply::Done {});
    client.move_pointer_to(FIRST_WIDTH + 100, 100);
    client.open_windows(1);
    client.type_chord(&[keys::LEFT_SUPER, keys::UP]);
    let second = client.screenshot_of("HEADLESS-2");
    assert!(second.height() > second.width(), "upright and turned");
    let whole = Bounds {
        left: 0,
        top: 0,
        right: second.width() - 1,
        bottom: second.height() - 1,
    };
    assert_eq!(
        second.bounds_of(WINDOW_COLOR),
        Some(BUILT_IN_METRICS.content_within_borderless(whole))
    );
}

/// Returns the style the outputs of `vaht` have now.
fn current_style(vaht: &HeadlessVaht) -> Option<String> {
    let reply = request(vaht, &Request::Profiles {});
    let Reply::Profiles { current_look, .. } = reply else {
        panic!("not profiles: {reply:?}");
    };
    current_look.style
}

#[test]
fn going_back_from_a_tried_profile_takes_its_style_back_too() {
    let profile = "[[profile]]\nname = \"styled\"\n\
                   outputs = [{ match = { connector = \"HEADLESS-1\" } }]\n\
                   look = { style = \"classic\" }\n";
    let (vaht, _client) = start_with("", profile);
    assert_eq!(current_style(&vaht), None);
    let apply = Request::ApplyProfile {
        name: "styled".to_owned(),
        revert_after_seconds: Some(600),
    };
    assert_eq!(request(&vaht, &apply), Reply::Done {});
    assert_eq!(current_style(&vaht).as_deref(), Some("classic"));
    assert_eq!(request(&vaht, &Request::RevertOutputs {}), Reply::Done {});
    assert_eq!(current_style(&vaht), None);
}

#[test]
fn the_outputs_window_is_told_the_settings_own_look_beneath_the_profile_in_uses() {
    let profile = "[[profile]]\nname = \"styled\"\n\
                   outputs = [{ match = { connector = \"HEADLESS-1\" } }]\n\
                   look = { style = \"classic\" }\n";
    let (vaht, _client) = start_with("[style_variants.classic.night]\n", profile);
    let apply = Request::ApplyProfile {
        name: "styled".to_owned(),
        revert_after_seconds: Some(600),
    };
    assert_eq!(request(&vaht, &apply), Reply::Done {});
    run(&vaht, &["set-style", "--style-variant", "night", "classic"]);
    let reply = request(&vaht, &Request::Profiles {});
    let Reply::Profiles {
        current_look,
        general_look,
        ..
    } = reply
    else {
        panic!("not profiles: {reply:?}");
    };
    assert_eq!(
        current_look.style_variant.as_deref(),
        Some("night"),
        "the change went into the profile's"
    );
    assert_eq!(
        (general_look.style, general_look.style_variant),
        (None, None),
        "the settings' own, untouched beneath it"
    );
}

#[test]
fn a_profiles_wallpapers_replace_the_settings_while_it_is_in_use_and_are_never_saved() {
    let profile = "[[profile]]\nname = \"tv\"\n\
                   outputs = [{ match = { connector = \"HEADLESS-1\" } }]\n\
                   wallpaper = { background = { solid = \"#2040c0\" } }\n";
    let (vaht, mut client) = start_with("", profile);
    let color = |client: &mut TestClient| client.screenshot().rgb(5, 300);
    assert_eq!(color(&mut client), SKY, "the settings' image");
    let apply = Request::ApplyProfile {
        name: "tv".to_owned(),
        revert_after_seconds: Some(600),
    };
    assert_eq!(request(&vaht, &apply), Reply::Done {});
    assert_eq!(
        color(&mut client),
        [0x20, 0x40, 0xc0],
        "the profile's, with no image"
    );
    run(
        &vaht,
        &[
            "set-setting",
            "wallpaper.background",
            "{ solid = \"#ff0000\" }",
        ],
    );
    assert_eq!(color(&mut client), [0xff, 0x00, 0x00], "changed meanwhile");
    let reply = request(&vaht, &Request::Profiles {});
    let Reply::Profiles {
        current_wallpaper,
        general_wallpaper,
        ..
    } = reply
    else {
        panic!("not profiles: {reply:?}");
    };
    assert_eq!(
        (
            current_wallpaper.image.as_deref(),
            general_wallpaper.image.as_deref()
        ),
        (None, Some("sky.png")),
        "the profile's in use, the settings' own beneath it"
    );
    run(&vaht, &["save-settings"]);
    let saved = std::fs::read_to_string(vaht.config_directory().join("settings.toml"))
        .expect("settings.toml is there");
    assert!(
        !saved.contains("#ff0000") && !saved.contains("#2040c0"),
        "{saved}"
    );
    assert_eq!(request(&vaht, &Request::RevertOutputs {}), Reply::Done {});
    assert_eq!(
        color(&mut client),
        SKY,
        "the settings' again, the change gone with the profile"
    );
}

#[test]
fn wallpapers_saved_into_a_profile_are_what_it_sets_the_next_time_it_is_used() {
    let profile = "[[profile]]\nname = \"tv\"\n\
                   outputs = [{ match = { connector = \"HEADLESS-1\" } }]\n\
                   wallpaper = { background = { solid = \"#2040c0\" } }\n";
    let (vaht, mut client) = start_with("", profile);
    let color = |client: &mut TestClient| client.screenshot().rgb(5, 300);
    let apply = Request::ApplyProfile {
        name: "tv".to_owned(),
        revert_after_seconds: Some(600),
    };
    assert_eq!(request(&vaht, &apply), Reply::Done {});
    let red: vaht_ipc::Wallpapers =
        serde_json::from_value(serde_json::json!({ "background": { "solid": "#ff0000" } }))
            .expect("the test's JSON has the type's shape");
    let mut fields = described_profiles(&vaht)[0].fields.clone();
    fields.wallpaper = Some(Box::new(red));
    let save = Request::EditProfiles {
        edit: ProfileEdit::Save {
            name: "tv".to_owned(),
            fields: Box::new(fields),
            layout: ProfileLayout::Unchanged,
        },
    };
    assert_eq!(request(&vaht, &save), Reply::Done {});
    assert_eq!(color(&mut client), [0xff, 0x00, 0x00], "at once");
    let written = std::fs::read_to_string(vaht.config_directory().join("outputs.toml"))
        .expect("outputs.toml is there");
    assert!(
        written.contains("#ff0000") && !written.contains("#2040c0"),
        "{written}"
    );
    assert_eq!(request(&vaht, &Request::RevertOutputs {}), Reply::Done {});
    assert_eq!(request(&vaht, &apply), Reply::Done {});
    assert_eq!(color(&mut client), [0xff, 0x00, 0x00], "used again");
    let settings = std::fs::read_to_string(vaht.config_directory().join("settings.toml"))
        .expect("settings.toml is there");
    assert!(!settings.contains("#ff0000"), "{settings}");
}

/// Returns settings with which every output shows an interface variant that says
/// `said`, beside one called `raised`, whose taskbar is along the top.
fn with_raised_and(said: &str) -> String {
    format!(
        "{}[interface_variants.raised]\ntaskbar.edge = \"top\"\n",
        interface_variant(said)
    )
}

/// Returns which interface variants `vaht` shows now, and the settings' own
/// beneath the profile in use's.
fn interfaces(vaht: &HeadlessVaht) -> (serde_json::Value, serde_json::Value) {
    let reply = request(vaht, &Request::Profiles {});
    let Reply::Profiles {
        current_interface,
        general_interface,
        ..
    } = reply
    else {
        panic!("not profiles: {reply:?}");
    };
    let [current, general] = [current_interface, general_interface]
        .map(|interface| serde_json::to_value(interface).expect("the interface is plain data"));
    (current, general)
}

#[test]
fn a_profiles_interface_variants_replace_the_settings_while_it_is_in_use_and_are_never_saved() {
    let profile = "[[profile]]\nname = \"tv\"\n\
                   outputs = [{ match = { connector = \"HEADLESS-1\" } }]\n\
                   interface = { variant = \"raised\" }\n";
    let (vaht, _client) = start_with(&with_raised_and("taskbar.rows = 2"), profile);
    let own = serde_json::json!({ "variant": "mine" });
    assert_eq!(interfaces(&vaht), (own.clone(), own.clone()));
    let apply = Request::ApplyProfile {
        name: "tv".to_owned(),
        revert_after_seconds: Some(600),
    };
    assert_eq!(request(&vaht, &apply), Reply::Done {});
    let on_output = "interface.outputs.HEADLESS-1.variant";
    run(&vaht, &["set-setting", on_output, "built-in"]);
    assert_eq!(
        interfaces(&vaht),
        (
            serde_json::json!({
                "variant": "raised",
                "outputs": { "HEADLESS-1": { "variant": "built-in" } },
            }),
            own.clone()
        ),
        "the profile's with the change, the settings' own beneath"
    );
    run(&vaht, &["save-settings"]);
    let saved = std::fs::read_to_string(vaht.config_directory().join("settings.toml"))
        .expect("settings.toml is there");
    assert!(
        saved.contains("variant = \"mine\"") && !saved.contains("built-in"),
        "{saved}"
    );
    assert_eq!(request(&vaht, &Request::RevertOutputs {}), Reply::Done {});
    assert_eq!(
        interfaces(&vaht),
        (own.clone(), own),
        "gone with the profile"
    );
}

#[test]
fn a_change_back_to_what_the_profile_in_use_says_leaves_its_interface_as_saved() {
    let profile = "[[profile]]\nname = \"tv\"\n\
                   outputs = [{ match = { connector = \"HEADLESS-1\" } }]\n\
                   interface = { variant = \"raised\" }\n";
    let (vaht, _client) = start_with(&with_raised_and("taskbar.rows = 2"), profile);
    let apply = Request::ApplyProfile {
        name: "tv".to_owned(),
        revert_after_seconds: Some(600),
    };
    assert_eq!(request(&vaht, &apply), Reply::Done {});
    let carried = serde_json::json!({ "variant": "raised" });
    for changed in ["mine", "built-in"] {
        run(&vaht, &["set-setting", "interface.variant", changed]);
        assert_ne!(interfaces(&vaht).0, carried, "changed to {changed}");
        run(&vaht, &["set-setting", "interface.variant", "raised"]);
        assert_eq!(interfaces(&vaht).0, carried, "as the profile says again");
    }
}

#[test]
fn interface_variants_saved_into_a_profile_are_written_to_it() {
    let profile = "[[profile]]\nname = \"tv\"\n\
                   outputs = [{ match = { connector = \"HEADLESS-1\" } }]\n";
    let (vaht, _client) = start_with(&with_raised_and("taskbar.rows = 2"), profile);
    let mut fields = described_profiles(&vaht)[0].fields.clone();
    assert_eq!(fields.interface, None);
    fields.interface = Some(Box::new(
        serde_json::from_value(serde_json::json!({ "variant": "raised" }))
            .expect("the test's JSON has the type's shape"),
    ));
    let save = Request::EditProfiles {
        edit: ProfileEdit::Save {
            name: "tv".to_owned(),
            fields: Box::new(fields.clone()),
            layout: ProfileLayout::Unchanged,
        },
    };
    assert_eq!(request(&vaht, &save), Reply::Done {});
    assert_eq!(described_profiles(&vaht)[0].fields, fields, "read again");
    let written = std::fs::read_to_string(vaht.config_directory().join("outputs.toml"))
        .expect("outputs.toml is there");
    assert!(written.contains("interface"), "{written}");
}

#[test]
fn a_profile_not_in_use_is_described_and_given_a_layout_without_the_outputs_changing() {
    let outputs = "[[profile]]\nname = \"tv\"\ncycle = false\n\
                   outputs = [\n  { match = { connector = \"HEADLESS-2\" }, mode = \"1280x720\", \
                   vrr = \"off\" },\n]\n";
    let (vaht, _client) = start_with("", outputs);
    let before = outputs_on(&vaht);
    let described = described_profiles(&vaht);
    let tv = &described[0];
    assert!(!tv.is_applied);
    assert_eq!(
        tv.layout,
        [
            ProfileOutput {
                entry: Some(0),
                label: "HEADLESS-2".to_owned(),
                table: "HEADLESS-2".to_owned(),
                connector: Some("HEADLESS-2".to_owned()),
                is_enabled: true,
                mode: Some(WantedMode {
                    width: 1280,
                    height: 720,
                    refresh_millihertz: None,
                }),
                position: None,
                scale: 1.0,
                transform: OutputTransform::Normal,
                is_primary: false,
            },
            ProfileOutput {
                entry: None,
                label: "vaht headless on HEADLESS-1".to_owned(),
                table: "HEADLESS-1".to_owned(),
                connector: Some("HEADLESS-1".to_owned()),
                is_enabled: false,
                mode: None,
                position: None,
                scale: 1.0,
                transform: OutputTransform::Normal,
                is_primary: false,
            },
        ]
    );
    let added = "{ connector = \"HEADLESS-1\", make = \"vaht\", model = \"headless\" }";
    // Both on, HEADLESS-1 primary on the left, HEADLESS-2 turned beside it.
    let mut layout = tv.layout.clone();
    layout[0].position = Some([1280, 0]);
    layout[0].transform = OutputTransform::Turned90;
    layout[1].is_enabled = true;
    layout[1].position = Some([0, 0]);
    layout[1].is_primary = true;
    let reloads = vaht.logged_count("configuration reloaded");
    let edit = ProfileEdit::Save {
        name: "tv".to_owned(),
        fields: Box::new(tv.fields.clone()),
        layout: ProfileLayout::Given {
            outputs: layout,
            copied_from: None,
        },
    };
    assert_eq!(
        request(&vaht, &Request::EditProfiles { edit }),
        Reply::Done {}
    );
    vaht.wait_for_logged("configuration reloaded", reloads + 1);
    assert_eq!(outputs_on(&vaht), before, "the outputs as they were");
    let text = std::fs::read_to_string(vaht.config_directory().join("outputs.toml"))
        .expect("outputs.toml is there");
    assert!(
        text.contains(
            "{ match = { connector = \"HEADLESS-2\" }, mode = \"1280x720\", vrr = \
             \"off\", position = [1280, 0], transform = \"90\" }"
        ) && text.contains(&format!("{{ match = {added}, position = [0, 0] }}"))
            && text.contains(&format!("primary = [\n    {added},\n]")),
        "{text}"
    );
    let tv = &described_profiles(&vaht)[0];
    assert!(
        tv.layout.iter().all(|output| output.is_enabled)
            && tv.layout[1].is_primary
            && tv.layout[0].transform == OutputTransform::Turned90,
        "{:?}",
        tv.layout
    );
    run(&vaht, &["apply-profile", "tv"]);
    assert_eq!(outputs_on(&vaht), ["*HEADLESS-1", "HEADLESS-2"]);
}

#[test]
fn a_copy_of_a_profile_finds_its_outputs_as_it_does_those_not_connected_too() {
    let outputs = "[[profile]]\nname = \"couch\"\ncomputers = [\"attic\"]\n\
                   outputs = [{ match = { make = \"Acme\", model = \"TV\" }, vrr = \"off\" }]\n";
    let (vaht, _client) = start_with("", outputs);
    let couch = described_profiles(&vaht).remove(0);
    assert_eq!(couch.missing, ["Acme TV"]);
    let edit = ProfileEdit::Save {
        name: "mine".to_owned(),
        fields: Box::new(ProfileFields {
            computers: None,
            ..couch.fields.clone()
        }),
        layout: ProfileLayout::Given {
            outputs: couch.layout.clone(),
            copied_from: Some("couch".to_owned()),
        },
    };
    let reloads = vaht.logged_count("configuration reloaded");
    let save = Request::EditProfiles { edit };
    assert_eq!(request(&vaht, &save), Reply::Done {});
    vaht.wait_for_logged("configuration reloaded", reloads + 1);
    let mine = described_profiles(&vaht).remove(1);
    assert_eq!((mine.fields.computers, mine.missing), (None, couch.missing));
    assert_eq!(mine.layout, couch.layout);
    let text = std::fs::read_to_string(vaht.config_directory().join("outputs.toml"))
        .expect("outputs.toml is there");
    assert_eq!(text.matches("vrr = \"off\"").count(), 2, "{text}");
    assert!(
        matches!(request(&vaht, &save), Reply::Error { .. }),
        "the name is taken"
    );
}

#[test]
fn a_display_tool_sets_and_sees_variable_refresh() {
    let vaht = HeadlessVaht::start(Path::new(EXECUTABLE));
    let mut tool = OutputConfigurator::connect(vaht.socket());
    let output = tool.wait_for(|heads| !heads.is_empty()).remove(0).name;
    // The default follows fullscreen windows, so it is on from the start.
    for is_adaptive in [true, false, true] {
        let change = [(output.as_str(), HeadChange::Adaptive(is_adaptive))];
        assert_eq!(
            tool.apply(&change, None),
            Some(ConfigurationResult::Succeeded)
        );
        let heads = tool.wait_for(|heads| heads[0].is_adaptive == is_adaptive);
        assert_eq!(heads[0].is_adaptive, is_adaptive);
    }
}

#[test]
fn two_displays_that_are_the_same_follow_an_entry_each() {
    let entry = "match = { make = \"vaht\", model = \"headless\" }";
    let outputs = format!(
        "[[profile]]\nname = \"row\"\nwhen_connected = [{{ make = \"vaht\" }}, {{ make = \"vaht\" }}]\n\
         outputs = [\n  {{ {entry}, position = [0, 0] }},\n  {{ {entry}, position = [3000, 0] }},\n]\n\n\
         [[profile]]\nname = \"one\"\noutputs = [{{ {entry}, position = [0, 0] }}]\n"
    );
    let (vaht, _client) = start_with("", &outputs);
    assert_eq!(applied_profile(&vaht).as_deref(), Some("row"));
    assert_eq!(outputs_on(&vaht), ["*HEADLESS-1", "HEADLESS-2"]);
    let Reply::Outputs { outputs, .. } = request(&vaht, &Request::Outputs {}) else {
        panic!("an output list");
    };
    let places: Vec<_> = outputs.iter().map(|output| output.position).collect();
    assert_eq!(places, [[0, 0], [3000, 0]], "none over the other");
    run(&vaht, &["apply-profile", "one"]);
    assert_eq!(outputs_on(&vaht), ["*HEADLESS-1"], "one entry, one output");
}

#[test]
fn an_output_entry_for_any_of_a_kind_places_only_the_first() {
    let (vaht, _client) = start_with(
        "",
        "[[output]]\nmatch = { make = \"vaht\" }\nposition = [100, 0]\nscale = 2\n",
    );
    let Reply::Outputs { outputs, .. } = request(&vaht, &Request::Outputs {}) else {
        panic!("an output list");
    };
    assert!(
        outputs
            .iter()
            .all(|output| (output.scale - 2.0).abs() < f64::EPSILON),
        "the rest of it is for each: {outputs:?}"
    );
    assert_eq!(outputs[0].position, [100, 0]);
    assert!(outputs[1].position[0] > 100, "beside it: {outputs:?}");
}
