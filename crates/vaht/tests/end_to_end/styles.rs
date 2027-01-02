//! Style tests: `styles/<name>.toml` named in `settings.toml` changes how
//! frames look.
//!
//! It is read at start and again when the file changes, and checked by
//! screenshots.

use std::os::unix::fs::PermissionsExt as _;
use std::path::Path;

use rstest::rstest;
use vaht_ipc::{FramePreviewRequest, Reply, Request};
use vaht_test_support::{BUTTON_LEFT, HeadlessVaht, Screenshot, TestClient, WINDOW_COLOR, keys};

use crate::common::{EXECUTABLE, done, interface_variant, message, refused, request, run};

/// Settings that choose the style `mine`.
const SETTINGS: &str = "style = \"mine\"\n";

/// The built-in style's border color, the focused accent (`grey55`).
const BUILT_IN_BORDER: [u8; 3] = [140, 140, 140];

/// A style whose focused titlebar is solid `color`, `height` pixels tall.
///
/// Its titles are centered, under a black border `border` pixels wide.
fn style(color: &str, height: u32, border: u32) -> String {
    format!(
        "[default]\njustify = \"center\"\n\
         [state.focused]\ntexture = {{ solid = \"{color}\" }}\n\
         [window.titlebar]\nheight = {height}\n\
         [window.border]\nborder = {{ width = {border}, color = \"black\" }}\n"
    )
}

/// Returns the color of the titlebar just above the window's content, and its
/// height.
///
/// The color is at its left end, where no title is.
///
/// The rows between the border line under it and the one over it, both of
/// `border_color`.
fn titlebar_above_content(screenshot: &Screenshot, border_color: [u8; 3]) -> ([u8; 3], u32) {
    let content = screenshot
        .bounds_of(WINDOW_COLOR)
        .expect("the window is shown");
    let x = content.left + 1;
    let below_titlebar = (0..content.top)
        .rev()
        .find(|&y| screenshot.rgb(x, y) != border_color)
        .expect("a titlebar above the content");
    let height = (0..=below_titlebar)
        .rev()
        .take_while(|&y| screenshot.rgb(x, y) != border_color)
        .count();
    (
        screenshot.rgb(x, below_titlebar),
        u32::try_from(height).expect("a titlebar is short"),
    )
}

#[test]
fn the_style_the_settings_name_styles_the_frames() {
    let vaht = HeadlessVaht::start_with_config(
        Path::new(EXECUTABLE),
        &[
            ("settings.toml", SETTINGS),
            ("styles/mine.toml", &style("#ff00ff", 30, 2)),
        ],
    );
    let mut client = TestClient::connect(vaht.socket());
    client.open_windows(1);
    let (color, height) = titlebar_above_content(&client.screenshot(), [0, 0, 0]);
    assert_eq!(color, [0xff, 0x00, 0xff]);
    assert_eq!(height, 30);
}

#[test]
fn editing_the_style_restyles_the_open_windows() {
    let vaht = HeadlessVaht::start_with_config(
        Path::new(EXECUTABLE),
        &[
            ("settings.toml", SETTINGS),
            ("styles/mine.toml", &style("#ff00ff", 30, 1)),
        ],
    );
    let mut client = TestClient::connect(vaht.socket());
    client.open_windows(1);
    let reloads = vaht.logged_count("configuration reloaded");
    std::fs::write(
        vaht.config_directory().join("styles/mine.toml"),
        style("#00ffff", 24, 1),
    )
    .expect("the style is rewritten");
    vaht.wait_for_logged("configuration reloaded", reloads + 1);
    let (color, height) = titlebar_above_content(&client.screenshot(), [0, 0, 0]);
    assert_eq!(color, [0x00, 0xff, 0xff]);
    assert_eq!(height, 24);
}

#[test]
fn without_a_style_named_the_built_in_one_applies() {
    let vaht = HeadlessVaht::start(Path::new(EXECUTABLE));
    let mut client = TestClient::connect(vaht.socket());
    client.open_windows(1);
    let (_, height) = titlebar_above_content(&client.screenshot(), BUILT_IN_BORDER);
    // Its top row is the accent, which is the border's color too, so the
    // count of the rows between ends one short: the titlebar is 20 tall.
    assert_eq!(height, 19, "the built-in titlebar is 20 pixels tall");
}

#[test]
fn set_style_and_set_setting_apply_in_place_and_save_settings_writes_them() {
    let settings = "# My settings.\n[focus]\nmodel = \"click\"\n";
    let vaht = HeadlessVaht::start_with_config(
        Path::new(EXECUTABLE),
        &[
            ("settings.toml", settings),
            ("styles/mine.toml", &style("#ff00ff", 30, 2)),
        ],
    );
    let mut client = TestClient::connect(vaht.socket());
    client.open_windows(1);
    let run = |command: &str| {
        let output = std::process::Command::new(EXECUTABLE)
            .args(["run", command])
            .env(vaht_ipc::SOCKET_VARIABLE, vaht.ipc_socket())
            .output()
            .expect("vaht runs");
        assert!(output.status.success(), "{output:?}");
    };
    run("set-style mine");
    let (color, _) = titlebar_above_content(&client.screenshot(), [0, 0, 0]);
    assert_eq!(color, [255, 0, 255], "the style is in use at once");
    run("set-setting focus.model sloppy");
    run("set-setting taskbar.auto_hide_delay_milliseconds 250");
    let file = vaht.config_directory().join("settings.toml");
    let read = || std::fs::read_to_string(&file).expect("the settings are there");
    assert_eq!(read(), settings, "nothing is written yet");
    run("save-settings");
    vaht.wait_for_logged("configuration reloaded", 1);
    let written = read();
    assert!(written.starts_with("# My settings.\n"), "{written}");
    assert!(written.contains("style = \"mine\"\n"), "{written}");
    assert!(written.contains("model = \"sloppy\""), "{written}");
    assert!(
        written.contains("[taskbar]\nauto_hide_delay_milliseconds = 250\n"),
        "{written}"
    );
    let (color, _) = titlebar_above_content(&client.screenshot(), [0, 0, 0]);
    assert_eq!(color, [255, 0, 255], "and still after the reload");
}

/// A style with a color-scheme option: the focused titlebar is `$face`, a
/// choice of `scheme`.
const OPTIONAL: &str = "\
[options.scheme]\ndefault = \"magenta\"\n\
[options.scheme.magenta]\nface = \"#ff00ff\"\n\
[options.scheme.cyan]\nface = \"#00ffff\"\n\
[default]\njustify = \"center\"\n\
[state.focused]\ntexture = { solid = \"$face\" }\n\
[window.titlebar]\nheight = 30\n\
[window.border]\nborder = { width = 2, color = \"black\" }\n";

/// Runs `vaht <arguments>` against `vaht`, which must succeed; returns what
/// it printed.
fn print(vaht: &HeadlessVaht, arguments: &[&str]) -> String {
    let output = std::process::Command::new(EXECUTABLE)
        .args(arguments)
        .env(vaht_ipc::SOCKET_VARIABLE, vaht.ipc_socket())
        .output()
        .expect("vaht runs");
    assert!(output.status.success(), "{output:?}");
    String::from_utf8(output.stdout).expect("the output is UTF-8 text")
}

/// Settings that show the variant `tried` of the style `mine`, up to its
/// choices.
const TRIED: &str = "style = \"mine\"\nstyle_variant = \"tried\"\n\
                     [style_variants.mine.tried.style_options]\n";

#[test]
fn a_choice_of_a_styles_option_is_made_in_settings_toml_or_in_place() {
    let settings = format!("{TRIED}scheme = \"cyan\"\n");
    let vaht = HeadlessVaht::start_with_config(
        Path::new(EXECUTABLE),
        &[("settings.toml", &settings), ("styles/mine.toml", OPTIONAL)],
    );
    let mut client = TestClient::connect(vaht.socket());
    client.open_windows(1);
    let (color, _) = titlebar_above_content(&client.screenshot(), [0, 0, 0]);
    assert_eq!(color, [0, 255, 255], "the settings' choice");
    let files = print(&vaht, &["config", "files"]);
    assert!(
        files.contains("style option scheme: magenta, *cyan"),
        "{files}"
    );
    // A choice made in place applies at once and leaves the file alone.
    print(
        &vaht,
        &[
            "run",
            "set-setting style_variants.mine.tried.style_options.scheme magenta",
        ],
    );
    let (color, _) = titlebar_above_content(&client.screenshot(), [0, 0, 0]);
    assert_eq!(color, [255, 0, 255], "the choice in place");
    let file = vaht.config_directory().join("settings.toml");
    assert_eq!(
        std::fs::read_to_string(file).expect("the settings are there"),
        settings,
        "nothing is written until save-settings"
    );
}

#[test]
fn every_option_is_put_back_to_its_default_at_once_in_place() {
    let settings = format!("{TRIED}scheme = \"cyan\"\n");
    let vaht = HeadlessVaht::start_with_config(
        Path::new(EXECUTABLE),
        &[("settings.toml", &settings), ("styles/mine.toml", OPTIONAL)],
    );
    let mut client = TestClient::connect(vaht.socket());
    client.open_windows(1);
    let (color, _) = titlebar_above_content(&client.screenshot(), [0, 0, 0]);
    assert_eq!(color, [0, 255, 255], "the settings' choice");
    print(
        &vaht,
        &[
            "run",
            "unset-setting style_variants.mine.tried.style_options",
        ],
    );
    let (color, _) = titlebar_above_content(&client.screenshot(), [0, 0, 0]);
    assert_eq!(color, [255, 0, 255], "the style's default, magenta");
    let file = vaht.config_directory().join("settings.toml");
    assert_eq!(
        std::fs::read_to_string(file).expect("the settings are there"),
        settings,
        "nothing is written until save-settings"
    );
}

#[test]
fn a_choice_in_the_shared_library_can_be_made_and_wins_over_the_styles_own() {
    let vaht = HeadlessVaht::start_with_config(
        Path::new(EXECUTABLE),
        &[
            ("settings.toml", TRIED),
            ("styles/mine.toml", OPTIONAL),
            ("options/scheme/lime.toml", "face = \"#00ff00\"\n"),
            ("options/scheme/cyan.toml", "face = \"#0000ff\"\n"),
        ],
    );
    let mut client = TestClient::connect(vaht.socket());
    client.open_windows(1);
    let files = print(&vaht, &["config", "files"]);
    assert!(
        files.contains("style option scheme: *magenta, cyan, lime"),
        "{files}"
    );
    print(
        &vaht,
        &[
            "run",
            "set-setting style_variants.mine.tried.style_options.scheme lime",
        ],
    );
    let (color, _) = titlebar_above_content(&client.screenshot(), [0, 0, 0]);
    assert_eq!(color, [0, 255, 0], "a choice only the library has");
    print(
        &vaht,
        &[
            "run",
            "set-setting style_variants.mine.tried.style_options.scheme cyan",
        ],
    );
    let (color, _) = titlebar_above_content(&client.screenshot(), [0, 0, 0]);
    assert_eq!(
        color,
        [0, 0, 255],
        "the library's wins over the style's own"
    );
}

#[test]
fn a_choice_nothing_has_is_reported_and_the_default_used() {
    let vaht = HeadlessVaht::start_with_config(
        Path::new(EXECUTABLE),
        &[
            ("settings.toml", &format!("{TRIED}scheme = \"nowhere\"\n")),
            ("styles/mine.toml", OPTIONAL),
        ],
    );
    let mut client = TestClient::connect(vaht.socket());
    client.open_windows(1);
    let (color, _) = titlebar_above_content(&client.screenshot(), [0, 0, 0]);
    assert_eq!(color, [255, 0, 255], "the default choice");
    let files = print(&vaht, &["config", "files"]);
    assert!(files.contains("nowhere"), "named as a problem: {files}");
}

#[test]
fn editing_a_choice_file_in_the_library_restyles_the_open_windows() {
    let vaht = HeadlessVaht::start_with_config(
        Path::new(EXECUTABLE),
        &[
            ("settings.toml", &format!("{TRIED}scheme = \"lime\"\n")),
            ("styles/mine.toml", OPTIONAL),
            ("options/scheme/lime.toml", "face = \"#00ff00\"\n"),
        ],
    );
    let mut client = TestClient::connect(vaht.socket());
    client.open_windows(1);
    let (color, _) = titlebar_above_content(&client.screenshot(), [0, 0, 0]);
    assert_eq!(color, [0, 255, 0]);
    let reloads = vaht.logged_count("configuration reloaded");
    std::fs::write(
        vaht.config_directory().join("options/scheme/lime.toml"),
        "face = \"#ffff00\"\n",
    )
    .expect("the choice is rewritten");
    vaht.wait_for_logged("configuration reloaded", reloads + 1);
    let (color, _) = titlebar_above_content(&client.screenshot(), [0, 0, 0]);
    assert_eq!(color, [255, 255, 0]);
}

#[test]
fn an_output_with_a_style_of_its_own_gives_it_to_the_windows_on_it() {
    let settings = "style = \"mine\"\n[outputs.HEADLESS-2]\nstyle = \"other\"\n";
    let vaht = HeadlessVaht::start_with_outputs(
        Path::new(EXECUTABLE),
        "800x600,800x600",
        &[
            ("settings.toml", settings.as_bytes()),
            ("styles/mine.toml", style("#ff00ff", 30, 1).as_bytes()),
            ("styles/other.toml", style("#00ffff", 18, 1).as_bytes()),
        ],
    );
    let mut client = TestClient::connect(vaht.socket());
    client.open_windows(1);
    let titlebar = |client: &mut TestClient, output: &str| {
        titlebar_above_content(&client.screenshot_of(output), [0, 0, 0])
    };
    assert_eq!(
        titlebar(&mut client, "HEADLESS-1"),
        ([0xff, 0x00, 0xff], 30)
    );
    run(&vaht, &["send-to-output", "2"]);
    assert_eq!(
        titlebar(&mut client, "HEADLESS-2"),
        ([0x00, 0xff, 0xff], 18)
    );
    run(&vaht, &["send-to-output", "1"]);
    assert_eq!(
        titlebar(&mut client, "HEADLESS-1"),
        ([0xff, 0x00, 0xff], 30),
        "and back"
    );
}

#[test]
fn an_output_can_be_given_a_look_of_its_own_in_place_and_it_can_be_saved() {
    let vaht = HeadlessVaht::start_with_outputs(
        Path::new(EXECUTABLE),
        "800x600,800x600",
        &[
            ("settings.toml", SETTINGS.as_bytes()),
            ("styles/mine.toml", style("#ff00ff", 30, 1).as_bytes()),
            ("styles/other.toml", style("#00ffff", 18, 1).as_bytes()),
        ],
    );
    let mut client = TestClient::connect(vaht.socket());
    client.open_windows(1);
    run(
        &vaht,
        &["set-setting", "outputs.HEADLESS-1.style", "\"other\""],
    );
    assert_eq!(
        titlebar_above_content(&client.screenshot_of("HEADLESS-1"), [0, 0, 0]),
        ([0x00, 0xff, 0xff], 18)
    );
    run(&vaht, &["save-settings"]);
    let saved = std::fs::read_to_string(vaht.config_directory().join("settings.toml"))
        .expect("the settings");
    assert!(
        saved.contains("[outputs.HEADLESS-1]") && saved.contains("style = \"other\""),
        "{saved}"
    );
    run(&vaht, &["unset-setting", "outputs.HEADLESS-1"]);
    assert_eq!(
        titlebar_above_content(&client.screenshot_of("HEADLESS-1"), [0, 0, 0]),
        ([0xff, 0x00, 0xff], 30),
        "the common look again"
    );
}

#[test]
fn a_font_chosen_in_a_variant_shows_in_its_child_until_that_has_its_own() {
    let vaht = HeadlessVaht::start_with_outputs(
        Path::new(EXECUTABLE),
        "800x600,800x600",
        &[(
            "settings.toml",
            b"style_variant = \"main\"\n[outputs.HEADLESS-2]\nstyle_variant = \"soft\"\n\
              [style_variants.classic.main]\n\
              [style_variants.classic.soft]\nparent = \"main\"\n\
              style_options = { shading = \"soft\" }\n",
        )],
    );
    let font_of = |arguments: &[&str]| {
        let shown = print(&vaht, &[&["style", "show"], arguments].concat());
        shown
            .lines()
            .find_map(|line| line.strip_prefix("elements.window.titlebar.font.family = "))
            .expect("the titlebar's font")
            .to_owned()
    };
    let own = ["--output", "HEADLESS-2"];
    let main = "style_variants.classic.main.style_options.font";
    run(&vaht, &["set-setting", main, "\"Serif\""]);
    assert_eq!(font_of(&[]), "\"Serif\"");
    assert_eq!(font_of(&own), "\"Serif\"");
    let key = "style_variants.classic.soft.style_options.font";
    run(&vaht, &["set-setting", key, "\"Monospace\""]);
    assert_eq!(font_of(&own), "\"Monospace\"", "its own");
    assert_eq!(font_of(&[]), "\"Serif\"");
    run(&vaht, &["unset-setting", key]);
    assert_eq!(font_of(&own), "\"Serif\"", "that of main again");
}

#[test]
fn the_styles_menu_gives_the_output_it_is_on_a_look_of_its_own() {
    let vaht = HeadlessVaht::start_with_outputs(
        Path::new(EXECUTABLE),
        "800x600,800x600",
        &[
            ("settings.toml", SETTINGS.as_bytes()),
            ("styles/mine.toml", style("#ff00ff", 30, 1).as_bytes()),
            (
                "menus.toml",
                b"[menu.looks]\nitems = [{ generate = \"styles\" }]\n",
            ),
        ],
    );
    let mut client = TestClient::connect(vaht.socket());
    run(&vaht, &["custom-menu", "looks"]);
    // Into the Styles submenu, whose first item is this output's own list:
    // to match the default, this workspace's, vaht's own style, and mine.
    for key in [
        keys::DOWN,
        keys::RIGHT,
        keys::RIGHT,
        keys::DOWN,
        keys::DOWN,
        keys::DOWN,
        keys::ENTER,
    ] {
        client.type_chord(&[key]);
    }
    run(&vaht, &["save-settings"]);
    let saved = std::fs::read_to_string(vaht.config_directory().join("settings.toml"))
        .expect("the settings");
    assert!(
        saved.contains("[outputs.HEADLESS-1]\nstyle = \"mine\""),
        "{saved}"
    );
}

#[test]
fn a_workspaces_style_goes_to_its_windows_and_taskbar() {
    // Workspace 2's titlebars are shorter and its taskbar taller.
    let with_taskbar = |color: &str, titlebar: u32, taskbar: u32| {
        format!(
            "{}[taskbar]\nheight = {taskbar}\n",
            style(color, titlebar, 1)
        )
    };
    let vaht = HeadlessVaht::start_with_config(
        Path::new(EXECUTABLE),
        &[
            (
                "settings.toml",
                "style = \"mine\"\n[workspace_styles.2]\nstyle = \"other\"\n",
            ),
            ("styles/mine.toml", &with_taskbar("#ff00ff", 30, 24)),
            ("styles/other.toml", &with_taskbar("#00ffff", 18, 60)),
        ],
    );
    let mut client = TestClient::connect(vaht.socket());
    let titlebar =
        |client: &mut TestClient| titlebar_above_content(&client.screenshot(), [0, 0, 0]);
    // How far down a maximized window's content reaches.
    let bottom = |client: &mut TestClient| {
        client
            .screenshot()
            .bounds_of(WINDOW_COLOR)
            .expect("the window is shown")
            .bottom
    };
    client.open_windows(1);
    run(&vaht, &["maximize"]);
    assert_eq!(titlebar(&mut client), ([0xff, 0x00, 0xff], 30));
    let on_the_first = bottom(&mut client);

    run(&vaht, &["send-to-workspace", "2"]);
    run(&vaht, &["workspace", "2"]);
    assert_eq!(titlebar(&mut client), ([0x00, 0xff, 0xff], 18));
    assert_eq!(
        bottom(&mut client),
        on_the_first - 36,
        "it leaves room for the taller taskbar"
    );

    run(&vaht, &["send-to-workspace", "1"]);
    run(&vaht, &["workspace", "1"]);
    assert_eq!(titlebar(&mut client), ([0xff, 0x00, 0xff], 30), "and back");
    assert_eq!(bottom(&mut client), on_the_first);

    run(&vaht, &["set-style", "--workspace", "1", "other"]);
    assert_eq!(titlebar(&mut client), ([0x00, 0xff, 0xff], 18));
}

#[test]
fn a_menu_dragged_to_another_output_takes_its_look_and_is_about_it() {
    let menu_title =
        |color: &str| format!("[menu.title]\nheight = 20\ntexture = {{ solid = \"{color}\" }}\n");
    let vaht = HeadlessVaht::start_with_outputs(
        Path::new(EXECUTABLE),
        "800x600,800x600",
        &[
            (
                "settings.toml",
                b"style = \"mine\"\n[outputs.HEADLESS-2]\nstyle = \"other\"\n",
            ),
            ("styles/mine.toml", menu_title("#ff00ff").as_bytes()),
            ("styles/other.toml", menu_title("#00ffff").as_bytes()),
            (
                "menus.toml",
                b"[menu.looks]\ntitle = \"looks\"\nitems = [{ generate = \"styles\" }]\n",
            ),
        ],
    );
    let mut client = TestClient::connect(vaht.socket());
    client.move_pointer_to(300, 100);
    run(&vaht, &["custom-menu", "looks"]);
    // Just inside the left end of the title, clear of its text.
    assert_eq!(
        client.screenshot_of("HEADLESS-1").rgb(303, 105),
        [0xff, 0x00, 0xff]
    );
    // Held by the title and carried one output to the right.
    client.drag((310, 108), (1110, 108), BUTTON_LEFT);
    assert_eq!(
        client.screenshot_of("HEADLESS-2").rgb(303, 105),
        [0x00, 0xff, 0xff],
        "restyled without the pointer visiting an item"
    );
    // The list in Styles for this output alone is now that output's, and the
    // first in it is to match the default, which takes its own look away.
    for key in [keys::DOWN, keys::RIGHT, keys::RIGHT, keys::ENTER] {
        client.type_chord(&[key]);
    }
    run(&vaht, &["save-settings"]);
    let saved = std::fs::read_to_string(vaht.config_directory().join("settings.toml"))
        .expect("the settings");
    assert!(!saved.contains("HEADLESS"), "{saved}");
}

#[test]
fn a_profiles_style_lasts_while_it_is_in_use_and_is_never_saved_into_the_settings() {
    let outputs = "\
        [[profile]]\nname = \"plain\"\noutputs = [{ match = { connector = \"HEADLESS-1\" } }]\n\n\
        [[profile]]\nname = \"styled\"\noutputs = [{ match = { connector = \"HEADLESS-1\" } }]\n\
        look = { style = \"theirs\" }\n";
    let vaht = HeadlessVaht::start_with_config(
        Path::new(EXECUTABLE),
        &[
            ("settings.toml", SETTINGS),
            ("outputs.toml", outputs),
            ("styles/mine.toml", &style("#ff00ff", 30, 2)),
            ("styles/theirs.toml", &style("#00ffff", 20, 2)),
        ],
    );
    let mut client = TestClient::connect(vaht.socket());
    client.open_windows(1);
    let titlebar =
        |client: &mut TestClient| titlebar_above_content(&client.screenshot(), [0, 0, 0]);
    run(&vaht, &["apply-profile", "styled"]);
    assert_eq!(titlebar(&mut client), ([0, 255, 255], 20));
    run(&vaht, &["set-style", "classic"]);
    run(&vaht, &["save-settings"]);
    let settings = std::fs::read_to_string(vaht.config_directory().join("settings.toml"))
        .expect("the settings");
    assert_eq!(
        settings, SETTINGS,
        "the profile's styles are not the user's"
    );
    run(&vaht, &["apply-profile", "plain"]);
    assert_eq!(titlebar(&mut client), ([255, 0, 255], 30));
    run(&vaht, &["apply-profile", "styled"]);
    assert_eq!(
        titlebar(&mut client),
        ([0, 255, 255], 20),
        "what was changed while it was in use is gone"
    );
}

#[test]
fn set_style_can_name_the_output_it_is_for() {
    let vaht = HeadlessVaht::start_with_config(
        Path::new(EXECUTABLE),
        &[("styles/mine.toml", &style("#ff00ff", 20, 2))],
    );
    let mut client = TestClient::connect(vaht.socket());
    client.open_windows(1);
    run(&vaht, &["set-style", "--output", "HEADLESS-1", "mine"]);
    let (color, _) = titlebar_above_content(&client.screenshot(), [0, 0, 0]);
    assert_eq!(color, [255, 0, 255], "the output has the style");
    run(&vaht, &["save-settings"]);
    let saved = std::fs::read_to_string(vaht.config_directory().join("settings.toml"))
        .expect("the settings are there");
    assert!(saved.contains("[outputs.\"vaht headless\"]"), "{saved}");
    assert!(!saved.starts_with("style ="), "not every output's: {saved}");
}

/// Asserts that the output `connector` in `vaht` shows the default style with
/// `options`, each as `shading=soft`, and no other choice.
#[track_caller]
fn assert_shows(vaht: &HeadlessVaht, connector: &str, options: &[&str]) {
    let options = options.iter().flat_map(|&option| ["--option", option]);
    let wanted: Vec<&str> = ["style", "show", "classic"]
        .into_iter()
        .chain(options)
        .collect();
    assert_eq!(
        print(vaht, &["style", "show", "--output", connector]),
        print(vaht, &wanted),
        "{connector}"
    );
}

/// Two variants of the default style, `night` and `red tint`.
const VARIANTS: &str = "\
    [style_variants.classic.\"night\"]\nstyle_options = { shading = \"soft\" }\n\
    [style_variants.classic.\"red tint\"]\nstyle_options = { font = \"Serif\" }\n";

/// A third, `tall`, whose parent is `red tint`.
const CHILD_OF_RED: &str = "[style_variants.classic.tall]\nparent = \"red tint\"\n\
                            style_options = { menu_size = \"large\" }\n";

#[test]
fn outputs_show_the_variants_assigned_and_follow_a_change_of_their_parents() {
    let settings = format!(
        "style_variant = \"red tint\"\n\
         [outputs.HEADLESS-2]\nstyle_variant = \"night\"\n\
         [outputs.HEADLESS-3]\nstyle_variant = \"late\"\n\
         [outputs.UNPLUGGED-1]\nstyle_variant = \"night\"\n{VARIANTS}\
         [style_variants.classic.late]\nparent = \"night\"\n\
         style_options = {{ menu_size = \"large\" }}\n"
    );
    let vaht = HeadlessVaht::start_with_outputs(
        Path::new(EXECUTABLE),
        "800x600,800x600,800x600,800x600",
        &[("settings.toml", settings.as_bytes())],
    );
    for red in ["HEADLESS-1", "HEADLESS-4"] {
        assert_shows(&vaht, red, &["font=Serif"]);
    }
    assert_shows(&vaht, "HEADLESS-2", &["shading=soft"]);
    assert_shows(&vaht, "HEADLESS-3", &["shading=soft", "menu_size=large"]);
    let outline = "style_variants.classic.night.style_options.outline";
    run(&vaht, &["set-setting", outline, "\"off\""]);
    let night = ["shading=soft", "outline=off"];
    assert_shows(&vaht, "HEADLESS-1", &["font=Serif"]);
    assert_shows(&vaht, "HEADLESS-2", &night);
    assert_shows(
        &vaht,
        "HEADLESS-3",
        &[&night[..], &["menu_size=large"]].concat(),
    );
}

#[test]
fn a_variant_that_is_not_there_shows_the_style_as_it_comes_and_is_said() {
    let vaht = HeadlessVaht::start_with_config(
        Path::new(EXECUTABLE),
        &[("settings.toml", "style_variant = \"gone\"\n")],
    );
    assert_shows(&vaht, "HEADLESS-1", &[]);
    let files = print(&vaht, &["config", "files"]);
    assert!(files.contains("gone"), "{files}");
}

#[test]
fn set_style_assigns_an_output_a_variant_and_matches_the_default_again() {
    let vaht =
        HeadlessVaht::start_with_config(Path::new(EXECUTABLE), &[("settings.toml", VARIANTS)]);
    let on_output = ["set-style", "--output", "HEADLESS-1"];
    run(
        &vaht,
        &[&on_output[..], &["--style-variant", "red tint", "classic"]].concat(),
    );
    assert_shows(&vaht, "HEADLESS-1", &["font=Serif"]);
    run(&vaht, &[&on_output[..], &["--match-wider"]].concat());
    assert_shows(&vaht, "HEADLESS-1", &[]);
}

/// A profile that shows the variant `red tint`.
const PROFILE_WITH_VARIANT: &str = "\
    [[profile]]\nname = \"tv\"\noutputs = [{ match = { connector = \"HEADLESS-1\" } }]\n\
    look = { style_variant = \"red tint\" }\n";

#[test]
fn a_renamed_variant_is_renamed_wherever_it_is_named() {
    let vaht = HeadlessVaht::start_with_config(
        Path::new(EXECUTABLE),
        &[
            (
                "settings.toml",
                &format!("style_variant = \"red tint\"\n{VARIANTS}{CHILD_OF_RED}"),
            ),
            ("outputs.toml", PROFILE_WITH_VARIANT),
        ],
    );
    run(&vaht, &["apply-profile", "tv"]);
    let rename = ["style", "rename-variant", "classic", "red tint", "serif"];
    done(&vaht, &rename);
    assert_shows(&vaht, "HEADLESS-1", &["font=Serif"]);
    for file in ["settings.toml", "outputs.toml"] {
        let written =
            std::fs::read_to_string(vaht.config_directory().join(file)).expect("the file is there");
        assert!(!written.contains("red tint"), "{file}: {written}");
        assert!(
            written.contains("style_variant = \"serif\""),
            "{file}: {written}"
        );
    }
    let settings = std::fs::read_to_string(vaht.config_directory().join("settings.toml"))
        .expect("the file is there");
    assert!(settings.contains("parent = \"serif\""), "{settings}");
    let on_output = ["set-style", "--output", "HEADLESS-1"];
    run(
        &vaht,
        &[&on_output[..], &["--style-variant", "tall", "classic"]].concat(),
    );
    assert_shows(&vaht, "HEADLESS-1", &["font=Serif", "menu_size=large"]);
}

#[test]
fn a_rename_cut_short_leaves_every_name_that_of_a_variant_there_is() {
    // The profiles are a link into a directory nothing can be written in, so
    // the rename stops between the settings and them.
    let locked = tempfile::tempdir().expect("the system's temporary directory takes directories");
    let profiles = locked.path().join("outputs.toml");
    std::fs::write(&profiles, PROFILE_WITH_VARIANT).expect("a new directory takes files");
    let vaht = HeadlessVaht::start_with_config(
        Path::new(EXECUTABLE),
        &[(
            "settings.toml",
            &format!("style_variant = \"red tint\"\n{VARIANTS}"),
        )],
    );
    std::os::unix::fs::symlink(&profiles, vaht.config_directory().join("outputs.toml"))
        .expect("the configuration directory takes links");
    run(&vaht, &["reload"]);
    let set_mode = |mode| {
        std::fs::set_permissions(locked.path(), std::fs::Permissions::from_mode(mode))
            .expect("the test's own directory");
    };
    set_mode(0o500);
    let why = refused(
        &vaht,
        &["style", "rename-variant", "classic", "red tint", "serif"],
    );
    set_mode(0o700);
    assert!(why.contains("outputs.toml"), "{why}");
    run(&vaht, &["reload"]);
    assert_shows(&vaht, "HEADLESS-1", &["font=Serif"]);
    run(&vaht, &["apply-profile", "tv"]);
    assert_shows(&vaht, "HEADLESS-1", &["font=Serif"]);
    let files = print(&vaht, &["config", "files"]);
    assert!(
        files.contains("classic (red tint)") && files.contains("classic (serif)"),
        "{files}"
    );
}

#[test]
fn a_variant_is_removed_only_once_nothing_uses_it() {
    let vaht = HeadlessVaht::start_with_config(
        Path::new(EXECUTABLE),
        &[
            ("settings.toml", VARIANTS),
            ("outputs.toml", PROFILE_WITH_VARIANT),
        ],
    );
    let why = refused(&vaht, &["style", "remove-variant", "classic", "red tint"]);
    assert!(why.contains("the profile \"tv\""), "{why}");
    done(&vaht, &["style", "remove-variant", "classic", "night"]);
    let settings = std::fs::read_to_string(vaht.config_directory().join("settings.toml"))
        .expect("the settings");
    assert!(
        settings.contains("red tint") && !settings.contains("night"),
        "{settings}"
    );
}

#[test]
fn what_uses_a_variant_removed_uses_its_parent_if_asked() {
    // HEADLESS-2 says no style, so must be told the one its variant is of to go
    // on showing it, and not every output's.
    let settings = format!(
        "style_variant = \"night\"\n[outputs.HEADLESS-2]\nstyle_variant = \"red tint\"\n\
         {VARIANTS}{CHILD_OF_RED}"
    );
    let vaht = HeadlessVaht::start_with_outputs(
        Path::new(EXECUTABLE),
        "800x600,800x600",
        &[
            ("settings.toml", settings.as_bytes()),
            ("outputs.toml", PROFILE_WITH_VARIANT.as_bytes()),
        ],
    );
    let remove = |name| ["style", "remove-variant", "--use-parent", "classic", name];
    done(&vaht, &remove("red tint"));
    assert_shows(&vaht, "HEADLESS-1", &["shading=soft"]);
    assert_shows(&vaht, "HEADLESS-2", &[]);
    let read = |file| {
        std::fs::read_to_string(vaht.config_directory().join(file)).expect("the file is there")
    };
    for file in ["settings.toml", "outputs.toml"] {
        let written = read(file);
        assert!(!written.contains("red tint"), "{file}: {written}");
    }
    let files = print(&vaht, &["config", "files"]);
    assert!(!files.contains("no such style variant"), "{files}");
    // `tall` has as its own what it had from its parent.
    let on_output = ["set-style", "--output", "HEADLESS-2"];
    run(
        &vaht,
        &[&on_output[..], &["--style-variant", "tall", "classic"]].concat(),
    );
    assert_shows(&vaht, "HEADLESS-2", &["font=Serif", "menu_size=large"]);
}

#[test]
fn a_style_variant_absorbs_its_parent_which_stays_as_it_is() {
    let vaht = HeadlessVaht::start_with_config(
        Path::new(EXECUTABLE),
        &[("settings.toml", &format!("{VARIANTS}{CHILD_OF_RED}"))],
    );
    done(&vaht, &["style", "absorb-parent", "classic", "tall"]);
    let why = refused(&vaht, &["style", "absorb-parent", "classic", "tall"]);
    assert!(why.contains("built-in"), "{why}");
    // The parent can change or go without `tall` changing.
    done(&vaht, &["style", "remove-variant", "classic", "red tint"]);
    run(&vaht, &["set-style", "--style-variant", "tall", "classic"]);
    assert_shows(&vaht, "HEADLESS-1", &["font=Serif", "menu_size=large"]);
}

#[test]
fn a_parent_is_not_removed_nor_given_its_child_as_its_parent() {
    let vaht = HeadlessVaht::start_with_config(
        Path::new(EXECUTABLE),
        &[("settings.toml", &format!("{VARIANTS}{CHILD_OF_RED}"))],
    );
    let why = refused(&vaht, &["style", "remove-variant", "classic", "red tint"]);
    assert!(why.contains("classic (tall)"), "{why}");
    let parent = "style_variants.classic.\"red tint\".parent";
    let why = refused(&vaht, &["config", "set", parent, "tall"]);
    assert!(why.contains("its own parent"), "{why}");
}

#[test]
fn an_option_chosen_in_the_menu_of_a_style_as_it_comes_makes_a_variant() {
    let vaht = HeadlessVaht::start_with_outputs(
        Path::new(EXECUTABLE),
        "800x600,800x600",
        &[
            ("settings.toml", SETTINGS.as_bytes()),
            ("styles/mine.toml", OPTIONAL.as_bytes()),
            (
                "menus.toml",
                b"[menu.looks]\nitems = [{ generate = \"style-options\" }]\n",
            ),
        ],
    );
    let mut client = TestClient::connect(vaht.socket());
    run(&vaht, &["custom-menu", "looks"]);
    // Into the list, and its one option's: magenta, the default, then cyan.
    for key in [
        keys::DOWN,
        keys::RIGHT,
        keys::RIGHT,
        keys::DOWN,
        keys::ENTER,
    ] {
        client.type_chord(&[key]);
    }
    run(&vaht, &["save-settings"]);
    let saved = std::fs::read_to_string(vaht.config_directory().join("settings.toml"))
        .expect("the settings");
    let saved: toml::Table = saved.parse().expect("vaht writes TOML");
    assert_eq!(saved["style_variant"].as_str(), Some("custom"), "{saved}");
    assert_eq!(
        saved["style_variants"]["mine"]["custom"]["style_options"]["scheme"].as_str(),
        Some("cyan"),
        "{saved}"
    );
    assert!(!saved.contains_key("outputs"), "every output's: {saved}");
}

#[test]
fn the_options_of_a_style_not_in_use_are_told_with_the_choices_asked_about() {
    let vaht =
        HeadlessVaht::start_with_config(Path::new(EXECUTABLE), &[("styles/mine.toml", OPTIONAL)]);
    let ask = |request: &Request| {
        vaht_ipc::Client::connect(&vaht.ipc_socket())
            .expect("a started test vaht takes IPC connections")
            .request(request)
            .expect("a started test vaht answers requests")
    };
    let reply = ask(&Request::StyleOptions {
        style: Some("mine".to_owned()),
        style_options: [("scheme".to_owned(), "cyan".to_owned())].into(),
    });
    let Reply::StyleOptions { style_options } = reply else {
        panic!("not style options: {reply:?}");
    };
    let told: Vec<(&str, &str, &str)> = style_options
        .iter()
        .map(|option| {
            (
                option.name.as_str(),
                option.default.as_str(),
                option.chosen.as_str(),
            )
        })
        .collect();
    assert_eq!(told, [("scheme", "magenta", "cyan")]);
    let missing = ask(&Request::StyleOptions {
        style: Some("nowhere".to_owned()),
        style_options: [].into(),
    });
    assert!(matches!(missing, Reply::Error { .. }), "{missing:?}");
}

/// A style with rounded corners all around, and a handle to have the bottom
/// ones on.
const ROUND_STYLE: &str = "[window.titlebar]\nheight = 26\n\
                           [window.border]\nborder = { width = 3, color = \"#204060\" }\n\
                           corner_radius = 12\n\
                           [window.handle]\nheight = 9\ntexture = { solid = \"#806040\" }\n\
                           [window.grip]\ntexture = { solid = \"#a0c0e0\" }\n";

#[rstest]
#[case::the_default("classic", false, true)]
#[case::unfocused("classic", false, false)]
#[case::square("square", false, true)]
#[case::rounded_with_a_handle("round", true, true)]
fn a_frames_preview_is_what_a_window_of_its_size_has(
    #[case] style_name: &str,
    #[case] has_handle: bool,
    #[case] is_focused: bool,
) {
    let settings = format!(
        "style = \"{style_name}\"\n{}",
        interface_variant(&format!(
            "windows.frame = {{ icon = false, handle = {has_handle} }}"
        ))
    );
    let vaht = HeadlessVaht::start_with_config(
        Path::new(EXECUTABLE),
        &[
            ("settings.toml", &settings),
            ("styles/square.toml", &style("#ff00ff", 30, 2)),
            ("styles/round.toml", ROUND_STYLE),
        ],
    );
    let mut client = TestClient::connect(vaht.socket());
    client.open_windows(1);
    if !is_focused {
        // The window opened next takes the focus.
        client.open_windows(1);
    }
    let Reply::Windows { windows } = request(&vaht, &Request::Windows { matching: None }) else {
        panic!("not a window list");
    };
    let window = windows
        .iter()
        .find(|window| window.is_focused == is_focused)
        .expect("a window with, or without, the focus");
    let area = window.area;
    let reply = request(
        &vaht,
        &Request::FramePreview(FramePreviewRequest {
            style: None,
            style_options: [].into(),
            output: None,
            title: window.title.clone(),
            size: [area.width, area.height].map(i32::cast_unsigned),
            scale: 1.0,
            is_focused,
        }),
    );
    let Reply::FramePreview { path, content, .. } = reply else {
        panic!("not a frame: {reply:?}");
    };
    assert_eq!(
        (content.x, content.y, content.width, content.height),
        (
            window.content_area.x - area.x,
            window.content_area.y - area.y,
            window.content_area.width,
            window.content_area.height
        ),
    );
    let frame = std::fs::read(&path).expect("the file was written before it is told of");
    let frame = vaht_ui::raster::decode(&frame, Path::new(&path)).expect("it is a PNG");
    let screenshot = client.screenshot();
    let mut compared = 0;
    for (at, pixel) in (0_u32..).zip(frame.pixels()) {
        let (x, y) = (at % frame.width(), at / frame.width());
        // A rounded corner's edge lets some of what is under it through.
        if pixel.is_opaque() {
            let shown = screenshot.rgb(x + area.x.cast_unsigned(), y + area.y.cast_unsigned());
            assert_eq!([pixel.red(), pixel.green(), pixel.blue()], shown, "{x},{y}");
            compared += 1;
        }
    }
    let clear = content.width * content.height;
    let around = area.width * area.height - clear;
    assert!(compared > around * 9 / 10, "{compared} pixels of {around}");
    let middle = [
        content.x + content.width / 2,
        content.y + content.height / 2,
    ];
    let [x, y] = middle.map(i32::cast_unsigned);
    let middle = frame.pixel(x, y).expect("the content is in the frame");
    assert_eq!(middle.alpha(), 0, "clear where the content goes");
}

#[test]
fn a_frame_too_narrow_for_its_buttons_has_none() {
    let vaht = HeadlessVaht::start_with_config(
        Path::new(EXECUTABLE),
        &[(
            "styles/marked.toml",
            "[window.button]\nglyph_color = \"#00ff00\"\ntext_effect = \"none\"\n",
        )],
    );
    let directory = tempfile::tempdir().expect("a temporary directory");
    let has_buttons = |size: &str| {
        let to = directory.path().join(format!("{size}.png"));
        let to = to.to_str().expect("a temporary path is UTF-8");
        let saved = message(&vaht, &["style", "preview", to, "marked", "--size", size]);
        assert!(saved.status.success(), "{saved:?}");
        let png = std::fs::read(to).expect("the picture was saved");
        let frame = vaht_ui::raster::decode(&png, Path::new(to)).expect("it is a PNG");
        frame
            .pixels()
            .iter()
            .any(|pixel| (pixel.red(), pixel.green(), pixel.blue()) == (0, 255, 0))
    };
    assert!(has_buttons("300x100"));
    assert!(!has_buttons("70x100"));
}

#[rstest]
#[case::shown(true, 300, true)]
#[case::not_shown(false, 300, false)]
#[case::no_room(true, 30, false)]
fn a_previewed_frame_has_a_stand_in_icon_where_windows_show_theirs(
    #[case] icon: bool,
    #[case] width: u32,
    #[case] has_icon: bool,
) {
    // Nothing else of this frame has a color: an icon is what is not gray.
    const GRAY: &str = "[window.titlebar]\nheight = 26\ntexture = { solid = \"#808080\" }\n\
                        [window.label]\ntexture = { solid = \"#808080\" }\n\
                        [window.button]\ntexture = { solid = \"#808080\" }\n\
                        glyph_color = \"#000000\"\n\
                        [window.border]\nborder = { width = 1, color = \"#000000\" }\n";
    let vaht = HeadlessVaht::start_with_config(
        Path::new(EXECUTABLE),
        &[
            (
                "settings.toml",
                &format!(
                    "style = \"gray\"\n{}",
                    interface_variant(&format!("windows.frame.icon = {icon}"))
                ),
            ),
            ("styles/gray.toml", GRAY),
        ],
    );
    let reply = request(
        &vaht,
        &Request::FramePreview(FramePreviewRequest {
            style: None,
            style_options: [].into(),
            output: None,
            title: String::new(),
            size: [width, 100],
            scale: 2.0,
            is_focused: true,
        }),
    );
    let Reply::FramePreview { path, .. } = reply else {
        panic!("not a frame: {reply:?}");
    };
    let png = std::fs::read(&path).expect("the file was written before it is told of");
    let frame = vaht_ui::raster::decode(&png, Path::new(&path)).expect("it is a PNG");
    let is_colored = frame.pixels().iter().any(|pixel| {
        let darkest = pixel.red().min(pixel.green()).min(pixel.blue());
        let lightest = pixel.red().max(pixel.green()).max(pixel.blue());
        lightest - darkest > 32
    });
    assert_eq!(is_colored, has_icon);
}

#[test]
fn a_frame_as_large_as_it_says_it_has_to_be_has_everything() {
    const MARKED: &str = "[window.titlebar]\nheight = 20\n\
                          [window.label]\ntext_color = \"#ff0000\"\n\
                          [window.button]\nglyph_color = \"#00ff00\"\n\
                          [window.handle]\nheight = 6\n";
    let vaht = HeadlessVaht::start_with_config(
        Path::new(EXECUTABLE),
        &[
            (
                "settings.toml",
                &format!(
                    "style = \"marked\"\n{}",
                    interface_variant("windows.frame = { icon = true, handle = true }")
                ),
            ),
            ("styles/marked.toml", MARKED),
        ],
    );
    let painted = |size: [u32; 2]| {
        let reply = request(
            &vaht,
            &Request::FramePreview(FramePreviewRequest {
                style: None,
                style_options: [].into(),
                output: None,
                title: "HDMI-A-1".to_owned(),
                size,
                scale: 1.0,
                is_focused: true,
            }),
        );
        let Reply::FramePreview {
            path,
            content,
            complete_size,
        } = reply
        else {
            panic!("not a frame: {reply:?}");
        };
        let png = std::fs::read(&path).expect("the file was written before it is told of");
        let frame = vaht_ui::raster::decode(&png, Path::new(&path)).expect("it is a PNG");
        let count = |is_it: fn([u8; 3]) -> bool| {
            frame
                .pixels()
                .iter()
                .filter(|pixel| is_it([pixel.red(), pixel.green(), pixel.blue()]))
                .count()
        };
        let title = count(|[red, green, blue]| red > 128 && green < 64 && blue < 64);
        let buttons = count(|[red, green, blue]| green > 128 && red < 64 && blue < 64);
        let below = size[1].cast_signed() - content.y - content.height;
        (complete_size, title, buttons, below)
    };
    let large = painted([400, 300]);
    let (complete_size, title, buttons, _) = large;
    assert!(title > 0 && buttons > 0, "{large:?}");
    assert_eq!(painted(complete_size), large, "as in a large one");
    let [width, height] = complete_size;
    let (_, narrower, ..) = painted([width - 4, height]);
    assert!(narrower < title, "the title is cut");
    let (.., lower) = painted([width, height - 2]);
    assert!(lower < large.3, "the handle is left out");
}

#[rstest]
#[case::room_for_the_handle(94, 47)]
#[case::none_for_the_handle(93, 58)]
fn a_frame_too_short_for_its_handle_keeps_its_titlebar(
    #[case] height: u32,
    #[case] content_height: i32,
) {
    const BORDER: i32 = 3;
    const TITLEBAR: i32 = 26;
    let vaht = HeadlessVaht::start_with_config(
        Path::new(EXECUTABLE),
        &[
            (
                "settings.toml",
                &format!(
                    "style = \"round\"\n{}",
                    interface_variant("windows.frame.handle = true")
                ),
            ),
            ("styles/round.toml", ROUND_STYLE),
        ],
    );
    let reply = request(
        &vaht,
        &Request::FramePreview(FramePreviewRequest {
            style: None,
            style_options: [].into(),
            output: None,
            title: String::new(),
            size: [200, height],
            scale: 1.0,
            is_focused: true,
        }),
    );
    let Reply::FramePreview { content, .. } = reply else {
        panic!("not a frame: {reply:?}");
    };
    assert_eq!(content.y, BORDER + TITLEBAR + BORDER);
    assert_eq!(content.height, content_height);
}

#[test]
fn a_frame_that_cannot_be_painted_is_refused() {
    let vaht = HeadlessVaht::start(Path::new(EXECUTABLE));
    for refused in [
        &["no-such-style"][..],
        &["--option", "palette=no-such-palette"],
        &["--size", "100x10"],
        &["--size", "5000x100"],
        &["--scale", "0"],
        &["--scale", "nan"],
    ] {
        let arguments = [&["style", "preview", "/dev/null"], refused].concat();
        assert!(!message(&vaht, &arguments).status.success(), "{refused:?}");
    }
}
