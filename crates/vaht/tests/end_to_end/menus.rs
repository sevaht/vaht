//! Menu tests: menus opened by bindings and used with the pointer and the
//! keyboard.
//!
//! They are checked by screenshots and what their items run.

use std::path::Path;

use vaht_test_support::{
    BUTTON_LEFT, BUTTON_RIGHT, HeadlessVaht, Screenshot, TestClient, WINDOW_COLOR, keys, solid_png,
    wait_for_file,
};

use crate::common::{EXECUTABLE, interface_variant, run};

/// Where the menu is opened: right-clicked on the desktop.
const OPENED_AT: (u32, u32) = (300, 300);

/// The built-in style's menu sizes: the outline, the title and an item.
const BORDER: u32 = 1;
/// The title's height.
const TITLE_HEIGHT: u32 = 20;
/// An item's height.
const ITEM_HEIGHT: u32 = 20;

/// The built-in style's menu body: graphite's dark gray.
const MENU_BODY: [u8; 3] = [0x1b, 0x1b, 0x1b];

/// Starts vaht with a root menu whose one item touches `marker`.
fn start(marker: &Path) -> (HeadlessVaht, TestClient) {
    let menus = format!(
        "[menu.root]\ntitle = \"test\"\nitems = [\n\
         {{ label = \"Touch\", command = \"exec touch '{}'\" }},\n\
         {{ label = \"Other\", command = \"exec true\" }},\n]\n\
         [menu.window]\nitems = []\n[menu.workspace]\nitems = []\n",
        marker.display()
    );
    let vaht = HeadlessVaht::start_with_config(Path::new(EXECUTABLE), &[("menus.toml", &menus)]);
    let client = TestClient::connect(vaht.socket());
    (vaht, client)
}

/// Returns a point in the left part of the menu's item `index`, clear of
/// its text.
const fn item_point(index: u32) -> (u32, u32) {
    let (x, y) = OPENED_AT;
    (
        x + BORDER + 5,
        y + BORDER + TITLE_HEIGHT + BORDER + index * ITEM_HEIGHT + ITEM_HEIGHT / 2,
    )
}

/// Returns the color at `point`.
fn at(screenshot: &Screenshot, point: (u32, u32)) -> [u8; 3] {
    screenshot.rgb(point.0, point.1)
}

#[test]
fn a_right_click_on_the_desktop_opens_the_root_menu_and_an_item_runs_its_command() {
    let files =
        tempfile::tempdir().expect("the system's temporary directory takes new directories");
    let marker = files.path().join("touched");
    let (_vaht, mut client) = start(&marker);
    let before = client.screenshot();
    assert_ne!(at(&before, item_point(0)), MENU_BODY, "no menu yet");
    client.click(OPENED_AT.0, OPENED_AT.1, BUTTON_RIGHT);
    let opened = client.screenshot();
    assert_eq!(
        at(&opened, item_point(0)),
        MENU_BODY,
        "the menu, at the pointer"
    );
    client.move_pointer_to(item_point(0).0, item_point(0).1);
    let hovered = client.screenshot();
    assert_ne!(
        at(&hovered, item_point(0)),
        MENU_BODY,
        "the item under the pointer is highlighted"
    );
    assert_eq!(at(&hovered, item_point(1)), MENU_BODY, "the other is not");
    client.click(item_point(0).0, item_point(0).1, BUTTON_LEFT);
    wait_for_file(&marker, |_| true);
    let closed = client.screenshot();
    assert_eq!(
        at(&closed, item_point(0)),
        at(&before, item_point(0)),
        "and the menu closed"
    );
}

/// Starts vaht with the test's root menu and the bindings `bindings`.
fn start_with_bindings(bindings: &str) -> (HeadlessVaht, TestClient) {
    let menus = "[menu.root]\ntitle = \"test\"\nitems = [\n\
         { label = \"Touch\", command = \"exec true\" },\n\
         { label = \"Other\", command = \"exec true\" },\n]\n\
         [menu.window]\nitems = []\n[menu.workspace]\nitems = []\n";
    let vaht = HeadlessVaht::start_with_config(
        Path::new(EXECUTABLE),
        &[("menus.toml", menus), ("bindings.toml", bindings)],
    );
    let client = TestClient::connect(vaht.socket());
    (vaht, client)
}

/// Right-clicks at `point` with Super held.
fn super_right_click(client: &mut TestClient, point: (u32, u32)) {
    client.press_key(keys::LEFT_SUPER);
    client.click(point.0, point.1, BUTTON_RIGHT);
    client.release_key(keys::LEFT_SUPER);
}

#[test]
fn super_right_click_opens_the_root_menu_at_the_pointer_on_the_desktop() {
    let (_vaht, mut client) =
        start_with_bindings("[mouse.desktop]\n\"Super+Right\" = \"root-menu\"\n");
    client.click(OPENED_AT.0, OPENED_AT.1, BUTTON_RIGHT);
    assert_ne!(
        at(&client.screenshot(), item_point(0)),
        MENU_BODY,
        "a plain right click is not bound"
    );
    super_right_click(&mut client, OPENED_AT);
    assert_eq!(
        at(&client.screenshot(), item_point(0)),
        MENU_BODY,
        "the menu, at the pointer"
    );
}

#[test]
fn super_right_click_opens_the_root_menu_at_the_pointer_over_a_window() {
    let (_vaht, mut client) =
        start_with_bindings("[mouse.window]\n\"Super+Right\" = \"root-menu\"\n");
    client.open_windows(1);
    let content = client
        .screenshot()
        .bounds_of(WINDOW_COLOR)
        .expect("the window is on screen");
    let inside = (content.left + 40, content.top + 40);
    super_right_click(&mut client, inside);
    let menu_body = (
        inside.0 + BORDER + 5,
        inside.1 + BORDER + TITLE_HEIGHT + BORDER + ITEM_HEIGHT / 2,
    );
    assert_eq!(
        at(&client.screenshot(), menu_body),
        MENU_BODY,
        "the menu opens over the window, at the pointer"
    );
}

#[test]
fn the_pointer_starts_in_the_middle_of_the_screen() {
    let files =
        tempfile::tempdir().expect("the system's temporary directory takes new directories");
    let (vaht, mut client) = start(&files.path().join("touched"));
    // A menu opens at the pointer, so where it opens is where the pointer is.
    run(&vaht, &["root-menu"]);
    let opened = client.screenshot();
    let (x, y) = (960, 540);
    let first_item = (
        x + BORDER + 5,
        y + BORDER + TITLE_HEIGHT + BORDER + ITEM_HEIGHT / 2,
    );
    assert_eq!(
        at(&opened, first_item),
        MENU_BODY,
        "the menu is at the middle of the 1920 by 1080 screen"
    );
    let corner_item = (BORDER + 5, BORDER + TITLE_HEIGHT + BORDER + ITEM_HEIGHT / 2);
    assert_ne!(at(&opened, corner_item), MENU_BODY, "and not in its corner");
}

#[test]
fn the_keyboard_moves_through_a_menu_and_escape_closes_it() {
    let files =
        tempfile::tempdir().expect("the system's temporary directory takes new directories");
    let marker = files.path().join("touched");
    let (_vaht, mut client) = start(&marker);
    let before = client.screenshot();
    client.click(OPENED_AT.0, OPENED_AT.1, BUTTON_RIGHT);
    client.type_chord(&[keys::DOWN]);
    let highlighted = client.screenshot();
    assert_ne!(
        at(&highlighted, item_point(0)),
        MENU_BODY,
        "Down highlights the first item"
    );
    client.type_chord(&[keys::ESCAPE]);
    let closed = client.screenshot();
    assert_eq!(
        at(&closed, item_point(0)),
        at(&before, item_point(0)),
        "Escape closed it"
    );
    assert!(!marker.exists(), "nothing was chosen");
}

#[test]
fn a_click_elsewhere_closes_the_menu() {
    let files =
        tempfile::tempdir().expect("the system's temporary directory takes new directories");
    let marker = files.path().join("touched");
    let (_vaht, mut client) = start(&marker);
    let before = client.screenshot();
    client.click(OPENED_AT.0, OPENED_AT.1, BUTTON_RIGHT);
    client.click(900, 700, BUTTON_LEFT);
    let closed = client.screenshot();
    assert_eq!(at(&closed, item_point(0)), at(&before, item_point(0)));
}

#[test]
fn the_window_menu_toggles_the_window_it_was_opened_on() {
    let vaht = HeadlessVaht::start(Path::new(EXECUTABLE));
    let mut client = TestClient::connect(vaht.socket());
    client.open_windows(1);
    let content = client
        .screenshot()
        .bounds_of(WINDOW_COLOR)
        .expect("the test's window is on the output in its own color");
    let titlebar = (content.left + 30, content.top - BORDER - 10);
    client.click(titlebar.0, titlebar.1, BUTTON_RIGHT);
    // The built-in window menu has no title: its first item, Shade, is
    // first, just inside its outline.
    let shade = (
        titlebar.0 + BORDER + 5,
        titlebar.1 + BORDER + ITEM_HEIGHT / 2,
    );
    client.click(shade.0, shade.1, BUTTON_LEFT);
    assert_eq!(
        client.screenshot().bounds_of(WINDOW_COLOR),
        None,
        "shaded: the content is rolled up"
    );
}

/// Returns whether a window of vaht has the focus, from its window list.
fn has_a_focused_window(vaht: &HeadlessVaht) -> bool {
    let output = std::process::Command::new(EXECUTABLE)
        .args(["--json", "windows"])
        .env(vaht_ipc::SOCKET_VARIABLE, vaht.ipc_socket())
        .output()
        .expect("vaht runs");
    let reply: vaht_ipc::Reply =
        serde_json::from_slice(&output.stdout).expect("vaht prints one JSON reply");
    let vaht_ipc::Reply::Windows { windows } = reply else {
        panic!("not a window list: {reply:?}");
    };
    windows.iter().any(|window| window.is_focused)
}

#[test]
fn opening_a_menu_from_the_desktop_lets_go_of_the_focus_as_a_click_there_does() {
    let vaht = HeadlessVaht::start(Path::new(EXECUTABLE));
    let mut client = TestClient::connect(vaht.socket());
    client.open_windows(1);
    assert!(has_a_focused_window(&vaht), "the window has the focus");
    client.click(1500, 900, BUTTON_RIGHT);
    assert!(
        !has_a_focused_window(&vaht),
        "the menu is up and no window looks active"
    );
}

/// Settings that show a variant of the default style.
const WITH_VARIANT: &str = "style_variant = \"mine\"\n[style_variants.classic.mine]\n";

/// An option of that variant.
const SHADING: &str = "style_variants.classic.mine.style_options.shading";

#[test]
fn a_style_option_changed_from_the_menu_leaves_the_windows_unfocused_while_it_stays_up() {
    let vaht =
        HeadlessVaht::start_with_config(Path::new(EXECUTABLE), &[("settings.toml", WITH_VARIANT)]);
    let mut client = TestClient::connect(vaht.socket());
    client.open_windows(1);
    client.click(1500, 900, BUTTON_RIGHT);
    assert!(!has_a_focused_window(&vaht), "the menu is up");
    run(&vaht, &["set-setting", SHADING, "soft"]);
    assert!(
        !has_a_focused_window(&vaht),
        "the reload did not hand the focus back to a window"
    );
}

#[test]
fn changing_a_style_option_does_not_give_the_focus_to_a_window_when_none_had_it() {
    let vaht =
        HeadlessVaht::start_with_config(Path::new(EXECUTABLE), &[("settings.toml", WITH_VARIANT)]);
    let mut client = TestClient::connect(vaht.socket());
    client.open_windows(1);
    client.click(1500, 900, BUTTON_LEFT);
    assert!(!has_a_focused_window(&vaht), "nothing has the focus");
    run(&vaht, &["set-setting", SHADING, "soft"]);
    assert!(
        !has_a_focused_window(&vaht),
        "the reload left nothing focused"
    );
}

/// Opens a window whose application has a solid icon, then the window-list menu
/// at the pointer, with `settings`.
///
/// Returns the color where the first item's icon goes.
fn window_list_icon_spot(settings: &str) -> [u8; 3] {
    let icon = [0x00, 0xff, 0x00];
    let png = solid_png(32, icon);
    let vaht = HeadlessVaht::start_with_files(
        Path::new(EXECUTABLE),
        &[
            ("settings.toml", settings.as_bytes()),
            ("bindings.toml", b"[keys]\nF1 = \"window-list-menu\"\n"),
        ],
        &[
            (
                "applications/vaht.test.desktop",
                b"[Desktop Entry]\nName=Test\nIcon=vaht-test-icon\n",
            ),
            ("icons/hicolor/32x32/apps/vaht-test-icon.png", &png),
        ],
    );
    let mut client = TestClient::connect(vaht.socket());
    client.open_windows(1);
    client.move_pointer_to(OPENED_AT.0, OPENED_AT.1);
    client.type_chord(&[keys::F1]);
    // The list has no title: the first item is just inside the outline.
    client.screenshot().rgb(
        OPENED_AT.0 + BORDER + 4,
        OPENED_AT.1 + BORDER + ITEM_HEIGHT / 2,
    )
}

#[test]
fn the_window_list_shows_each_window_s_icon() {
    assert_eq!(window_list_icon_spot(""), [0x00, 0xff, 0x00]);
    assert_ne!(
        window_list_icon_spot(&interface_variant("menus.window_icons = false")),
        [0x00, 0xff, 0x00]
    );
}

#[test]
fn a_menu_item_shows_the_icon_it_names_or_the_image_it_points_to() {
    let green = [0x00, 0xff, 0x00];
    let red = [0xff, 0x00, 0x00];
    let menus = "[menu.root]\ntitle = \"test\"\nitems = [\n\
                 { label = \"Named\", command = \"exec true\", icon = \"vaht-test-icon\" },\n\
                 { label = \"File\", command = \"exec true\", icon = \"./red.png\" },\n\
                 { label = \"None\", command = \"exec true\" },\n\
                 { label = \"More\", submenu = \"more\", icon = \"vaht-test-icon\" },\n]\n\
                 [menu.more]\nitems = []\n\
                 [menu.window]\nitems = []\n[menu.workspace]\nitems = []\n";
    let vaht = HeadlessVaht::start_with_files(
        Path::new(EXECUTABLE),
        &[
            ("menus.toml", menus.as_bytes()),
            ("bindings.toml", b"[keys]\nF1 = \"root-menu\"\n"),
            ("red.png", &solid_png(32, red)),
        ],
        &[(
            "icons/hicolor/32x32/apps/vaht-test-icon.png",
            &solid_png(32, green),
        )],
    );
    let mut client = TestClient::connect(vaht.socket());
    client.move_pointer_to(OPENED_AT.0, OPENED_AT.1);
    client.type_chord(&[keys::F1]);
    let screenshot = client.screenshot();
    let icon_spot = |index: u32| {
        screenshot.rgb(
            OPENED_AT.0 + BORDER + 4,
            OPENED_AT.1 + BORDER + TITLE_HEIGHT + BORDER + index * ITEM_HEIGHT + ITEM_HEIGHT / 2,
        )
    };
    assert_eq!(icon_spot(0), green, "the icon theme's");
    assert_eq!(icon_spot(1), red, "the image file");
    assert_eq!(icon_spot(2), MENU_BODY, "no icon");
    assert_eq!(icon_spot(3), green, "a submenu's");
}

#[test]
fn a_pipe_menu_shows_what_its_command_prints() {
    let files =
        tempfile::tempdir().expect("the system's temporary directory takes new directories");
    let marker = files.path().join("chosen");
    let script = files.path().join("recent");
    std::fs::write(
        &script,
        format!(
            "#!/bin/sh\necho 'items = [{{ label = \"Touch\", command = \"exec touch {}\" }}]'\n",
            marker.display()
        ),
    )
    .expect("a test's temporary directory takes files");
    std::fs::set_permissions(&script, std::os::unix::fs::PermissionsExt::from_mode(0o755))
        .expect("the test owns the file it changes");
    let menus = format!(
        "[menu.root]\nitems = [{{ label = \"Recent\", pipe = \"{}\" }}]\n\
         [menu.window]\nitems = []\n[menu.workspace]\nitems = []\n",
        script.display()
    );
    let vaht = HeadlessVaht::start_with_config(
        Path::new(EXECUTABLE),
        &[
            ("menus.toml", &menus),
            ("bindings.toml", "[keys]\nF1 = \"root-menu\"\n"),
        ],
    );
    let mut client = TestClient::connect(vaht.socket());
    client.move_pointer_to(OPENED_AT.0, OPENED_AT.1);
    client.type_chord(&[keys::F1]);
    client.type_chord(&[keys::DOWN]);
    client.type_chord(&[keys::RIGHT]);
    vaht.wait_for_logged("pipe menu filled", 1);
    // The keyboard went in, so what the command printed is highlighted.
    client.type_chord(&[keys::ENTER]);
    wait_for_file(&marker, |_| true);
}

/// The color of the icon of the program the test menu runs.
const PROGRAM_ICON: [u8; 3] = [0xe0, 0x30, 0x30];

/// The color of the icon the test menu names.
const NAMED_ICON: [u8; 3] = [0x30, 0x30, 0xe0];

/// Starts vaht with a root menu of three items with different icons, and
/// `settings` added.
///
/// One runs a program with a desktop entry and icon, one says it has no icon,
/// and one names its own.
fn start_with_icons(settings: &str) -> (HeadlessVaht, TestClient) {
    let menus = "[menu.root]\ntitle = \"test\"\nitems = [\n\
         { label = \"Program\", command = \"exec vaht-test-program --flag\" },\n\
         { label = \"None\", command = \"exec vaht-test-program\", icon = \"\" },\n\
         { label = \"Named\", command = \"exec true\", icon = \"vaht-named-icon\" },\n]\n\
         [menu.window]\nitems = []\n[menu.workspace]\nitems = []\n";
    let (program, named) = (solid_png(32, PROGRAM_ICON), solid_png(32, NAMED_ICON));
    let vaht = HeadlessVaht::start_with_files(
        Path::new(EXECUTABLE),
        &[
            ("menus.toml", menus.as_bytes()),
            ("settings.toml", settings.as_bytes()),
        ],
        &[
            (
                "applications/vaht-test-program.desktop",
                b"[Desktop Entry]\nName=Test\nExec=vaht-test-program %U\nIcon=vaht-program-icon\n",
            ),
            ("icons/hicolor/32x32/apps/vaht-program-icon.png", &program),
            ("icons/hicolor/32x32/apps/vaht-named-icon.png", &named),
        ],
    );
    let client = TestClient::connect(vaht.socket());
    (vaht, client)
}

/// Returns the left edge of the first light pixel of the text in item
/// `index`'s row.
///
/// It looks right of the margin's start.
fn text_left(screenshot: &Screenshot, index: u32) -> u32 {
    let (left, top) = (OPENED_AT.0 + BORDER, item_point(index).1 - ITEM_HEIGHT / 2);
    (left + 19..left + 120)
        .find(|x| {
            (top..top + ITEM_HEIGHT).any(|y| {
                let [red, green, blue] = screenshot.rgb(*x, y);
                red > 200 && green > 200 && blue > 200
            })
        })
        .expect("the label is drawn")
}

#[test]
fn an_item_running_a_program_shows_its_icon_in_the_margin_and_the_text_stays_put() {
    let (_vaht, mut client) = start_with_icons("");
    client.click(OPENED_AT.0, OPENED_AT.1, BUTTON_RIGHT);
    let opened = client.screenshot();
    assert_eq!(at(&opened, item_point(0)), PROGRAM_ICON, "inferred");
    // A little room between the menu's edge and the icon.
    let row = item_point(0).1;
    let edge = OPENED_AT.0 + BORDER;
    assert_eq!(
        at(&opened, (edge + 1, row)),
        MENU_BODY,
        "room before the icon"
    );
    assert_eq!(
        at(&opened, (edge + 2, row)),
        PROGRAM_ICON,
        "the icon, two in"
    );
    assert_eq!(
        at(&opened, item_point(1)),
        MENU_BODY,
        "`icon = \"\"` says none"
    );
    assert_eq!(at(&opened, item_point(2)), NAMED_ICON, "named");
    // The text begins at the margin, as it does for an item with no icon.
    let margin = OPENED_AT.0 + BORDER + 24;
    for index in 0..3 {
        let left = text_left(&opened, index);
        assert!(
            (margin..margin + 8).contains(&left),
            "item {index}'s text starts at the margin, not after the icon: {left}"
        );
    }
}

#[test]
fn inferring_icons_can_be_turned_off() {
    let (_vaht, mut client) = start_with_icons(&interface_variant("menus.infer_icons = false"));
    client.click(OPENED_AT.0, OPENED_AT.1, BUTTON_RIGHT);
    let opened = client.screenshot();
    assert_eq!(at(&opened, item_point(0)), MENU_BODY, "not inferred");
    assert_eq!(at(&opened, item_point(2)), NAMED_ICON, "a named one stays");
}

/// Starts vaht with a root menu of one item running `vaht-late-program`,
/// and the data `files`.
fn start_with_late_program(files: &[(&str, &[u8])]) -> (HeadlessVaht, TestClient) {
    let menus = "[menu.root]\ntitle = \"test\"\nitems = [\n\
         { label = \"Late\", command = \"exec vaht-late-program\" },\n]\n\
         [menu.window]\nitems = []\n[menu.workspace]\nitems = []\n";
    let vaht = HeadlessVaht::start_with_files(
        Path::new(EXECUTABLE),
        &[("menus.toml", menus.as_bytes())],
        files,
    );
    let client = TestClient::connect(vaht.socket());
    (vaht, client)
}

/// Writes the file `name` in `data`, making the directories it needs.
fn install(data: &Path, name: &str, contents: &[u8]) {
    let path = data.join(name);
    std::fs::create_dir_all(path.parent().expect("a file's path has a directory"))
        .expect("a test's temporary directory takes directories");
    std::fs::write(path, contents).expect("a test's temporary directory takes files");
}

/// Opens and closes the root menu until its first item's icon is `color`, or a
/// few seconds pass.
///
/// It returns whether the icon was.
fn shows_icon_in_time(client: &mut TestClient, color: [u8; 3]) -> bool {
    for _ in 0..60 {
        client.click(OPENED_AT.0, OPENED_AT.1, BUTTON_RIGHT);
        let shown = at(&client.screenshot(), item_point(0)) == color;
        client.type_chord(&[keys::ESCAPE]);
        if shown {
            return true;
        }
        // The menu paints what the style says only after it reloads, which
        // sends no event to a client: the menu is opened again to look.
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
    false
}

const ENTRY: &[u8] =
    b"[Desktop Entry]\nName=Late\nExec=vaht-late-program %U\nIcon=vaht-late-icon\n";

#[test]
fn a_desktop_entry_installed_while_vaht_runs_gives_its_program_an_icon() {
    let (vaht, mut client) = start_with_late_program(&[(
        "applications/other.desktop",
        b"[Desktop Entry]\nExec=other\n",
    )]);
    client.click(OPENED_AT.0, OPENED_AT.1, BUTTON_RIGHT);
    assert_eq!(
        at(&client.screenshot(), item_point(0)),
        MENU_BODY,
        "no icon yet"
    );
    client.type_chord(&[keys::ESCAPE]);
    install(
        vaht.data_directory(),
        "icons/hicolor/32x32/apps/vaht-late-icon.png",
        &solid_png(32, PROGRAM_ICON),
    );
    install(vaht.data_directory(), "applications/late.desktop", ENTRY);
    assert!(
        shows_icon_in_time(&mut client, PROGRAM_ICON),
        "found without a reload"
    );
}

#[test]
fn an_edited_desktop_entry_changes_the_icon_and_one_in_a_new_directory_counts() {
    let (vaht, mut client) = start_with_late_program(&[
        ("applications/late.desktop", ENTRY),
        (
            "icons/hicolor/32x32/apps/vaht-late-icon.png",
            &solid_png(32, PROGRAM_ICON),
        ),
        (
            "icons/hicolor/32x32/apps/vaht-other-icon.png",
            &solid_png(32, NAMED_ICON),
        ),
    ]);
    assert!(
        shows_icon_in_time(&mut client, PROGRAM_ICON),
        "the entry's icon"
    );
    // Edited in place: the entry names another icon.
    install(
        vaht.data_directory(),
        "applications/late.desktop",
        b"[Desktop Entry]\nName=Late\nExec=vaht-late-program %U\nIcon=vaht-other-icon\n",
    );
    assert!(
        shows_icon_in_time(&mut client, NAMED_ICON),
        "the edited entry's icon"
    );
    // Removed, and one made in a new subdirectory.
    std::fs::remove_file(vaht.data_directory().join("applications/late.desktop"))
        .expect("the file was made before it is removed");
    install(
        vaht.data_directory(),
        "applications/vendor/late.desktop",
        b"[Desktop Entry]\nName=Late\nExec=vaht-late-program %U\nIcon=vaht-late-icon\n",
    );
    assert!(
        shows_icon_in_time(&mut client, PROGRAM_ICON),
        "the entry in the new directory"
    );
}

#[test]
fn an_applications_directory_made_after_vaht_started_is_watched() {
    let (vaht, mut client) = start_with_late_program(&[(
        "icons/hicolor/32x32/apps/vaht-late-icon.png",
        &solid_png(32, PROGRAM_ICON),
    )]);
    client.click(OPENED_AT.0, OPENED_AT.1, BUTTON_RIGHT);
    assert_eq!(
        at(&client.screenshot(), item_point(0)),
        MENU_BODY,
        "no icon yet"
    );
    client.type_chord(&[keys::ESCAPE]);
    install(vaht.data_directory(), "applications/late.desktop", ENTRY);
    assert!(
        shows_icon_in_time(&mut client, PROGRAM_ICON),
        "found without a reload"
    );
}

#[test]
fn menus_can_show_no_icons_at_all() {
    let (_vaht, mut client) = start_with_icons(&interface_variant("menus.icons = false"));
    client.click(OPENED_AT.0, OPENED_AT.1, BUTTON_RIGHT);
    let opened = client.screenshot();
    for index in 0..3 {
        assert_eq!(
            at(&opened, item_point(index)),
            MENU_BODY,
            "item {index} has no icon, though it names one or runs a program"
        );
    }
}

/// Starts vaht with `menus` as its `menus.toml` and `bindings` as its
/// `bindings.toml`.
fn start_with_files(menus: &str, bindings: &str) -> HeadlessVaht {
    HeadlessVaht::start_with_config(
        Path::new(EXECUTABLE),
        &[("menus.toml", menus), ("bindings.toml", bindings)],
    )
}

#[test]
fn a_menu_made_over_the_socket_is_read_back_and_written_when_saved() {
    use serde_json::json;
    use vaht_ipc::{Client, ConfigState, MenuEdit, Reply, Request};

    let vaht = start_with_files("# Mine.\n", "");
    let path = vaht.config_directory().join("menus.toml");
    let mut ipc =
        Client::connect(&vaht.ipc_socket()).expect("a started test vaht takes IPC connections");
    let mut ask = |request: Request| {
        ipc.request(&request)
            .expect("a started test vaht answers requests")
    };
    let set = |menu: &str, items: Vec<serde_json::Value>| Request::MenusEdit {
        edits: vec![MenuEdit::Set {
            menu: menu.to_owned(),
            title: Some("Games".to_owned()),
            items,
        }],
    };
    let Reply::Error { message, .. } = ask(set("games", vec![json!({ "label": "x", "nope": 1 })]))
    else {
        panic!("an unknown key is no item");
    };
    assert!(message.contains("nope"), "{message}");
    let item = json!({ "label": "steam", "command": "exec steam" });
    assert_eq!(ask(set("games", vec![item.clone()])), Reply::Done {});
    let Reply::Menus {
        menus,
        built_in,
        generators,
        toggles,
        opens,
        has_file,
        state,
    } = ask(Request::MenusRead {})
    else {
        panic!("not the menus");
    };
    assert_eq!(state, ConfigState::Changed);
    assert!(has_file);
    assert_eq!(menus.len(), 1);
    assert_eq!(menus[0].menu, "games");
    assert_eq!(menus[0].title.as_deref(), Some("Games"));
    assert_eq!(menus[0].items, [item]);
    assert!(built_in.iter().any(|menu| menu.menu == "root"));
    assert!(generators.iter().any(|choice| choice.name == "window-list"));
    assert!(toggles.iter().any(|choice| choice.name == "shade"));
    assert!(
        opens.iter().all(|opening| !opening.is_set),
        "no action opens another menu yet"
    );
    assert_eq!(
        std::fs::read_to_string(&path).expect("the file was written before it is read"),
        "# Mine.\n"
    );
    assert_eq!(ask(Request::ConfigSave { file: None }), Reply::Done {});
    assert_eq!(
        std::fs::read_to_string(&path).expect("the file was written before it is read"),
        "# Mine.\n\n[menu.games]\ntitle = \"Games\"\nitems = [\n    \
         { label = \"steam\", command = \"exec steam\" },\n]\n"
    );
}

#[test]
fn root_menu_opens_the_menu_it_is_given_until_put_back_and_saving_writes_it() {
    use vaht_ipc::{Client, MenuAction, MenuEdit, Reply, Request};

    let vaht = HeadlessVaht::start_with_config(
        Path::new(EXECUTABLE),
        &[(
            "menus.toml",
            "[menu.root]\ntitle = \"test\"\nitems = [\n{ label = \"One\", command = \"raise\" },\n\
             { label = \"Two\", command = \"raise\" },\n]\n\
             [menu.short]\ntitle = \"test\"\nitems = [{ label = \"Only\", command = \"raise\" }]\n",
        )],
    );
    let mut client = TestClient::connect(vaht.socket());
    let mut ipc =
        Client::connect(&vaht.ipc_socket()).expect("a started test vaht takes IPC connections");
    let mut opens = |menu: Option<&str>| {
        ipc.request(&Request::MenusEdit {
            edits: vec![MenuEdit::Opens {
                action: MenuAction::Root,
                menu: menu.map(str::to_owned),
            }],
        })
        .expect("a started test vaht answers requests")
    };
    let ipc_save = || {
        Client::connect(&vaht.ipc_socket())
            .expect("a started test vaht takes IPC connections")
            .request(&Request::ConfigSave { file: None })
            .expect("a started test vaht answers requests")
    };
    let second = item_point(1);
    client.click(OPENED_AT.0, OPENED_AT.1, BUTTON_RIGHT);
    assert_eq!(
        at(&client.screenshot(), second),
        MENU_BODY,
        "root has two items"
    );
    client.click(1000, 800, BUTTON_LEFT);
    assert_eq!(opens(Some("short")), Reply::Done {});
    client.click(OPENED_AT.0, OPENED_AT.1, BUTTON_RIGHT);
    assert_ne!(
        at(&client.screenshot(), second),
        MENU_BODY,
        "root-menu opens the short menu, of one item"
    );
    client.click(1000, 800, BUTTON_LEFT);
    let Reply::Error { message, .. } = opens(Some("nope")) else {
        panic!("a menu that is not there is refused");
    };
    assert!(message.contains("root-menu opens `nope`"), "{message}");
    assert_eq!(opens(None), Reply::Done {});
    client.click(OPENED_AT.0, OPENED_AT.1, BUTTON_RIGHT);
    assert_eq!(at(&client.screenshot(), second), MENU_BODY, "root again");
    // Saving is last: the file written is read again, which closes menus.
    assert_eq!(opens(Some("short")), Reply::Done {});
    assert_eq!(ipc_save(), Reply::Done {});
    let written = std::fs::read_to_string(vaht.config_directory().join("menus.toml"))
        .expect("the file was written before it is read");
    assert!(
        written.ends_with("\n[opens]\nroot = \"short\"\n"),
        "{written}"
    );
}

#[test]
fn a_fluxbox_menu_file_is_added_to_the_running_vaht_leaving_the_root_menu_alone() {
    use crate::common::message;

    let directory =
        tempfile::tempdir().expect("the system's temporary directory takes new directories");
    let file = directory.path().join("menu");
    std::fs::write(
        &file,
        "[begin] (Fluxbox)\n[exec] (One) {raise}\n[submenu] (Games)\n[exec] (Two) {raise}\n[end]\n\
         [nope] (Odd) {x}\n[end]\n",
    )
    .expect("a test's temporary directory takes files");
    let file_text = file.display().to_string();
    let vaht = HeadlessVaht::start_with_config(
        Path::new(EXECUTABLE),
        &[(
            "menus.toml",
            "[menu.root]\ntitle = \"test\"\nitems = [{ label = \"Mine\", command = \"raise\" }]\n",
        )],
    );
    let said = |output: std::process::Output| {
        assert!(output.status.success(), "{output:?}");
        String::from_utf8(output.stdout).expect("the output is UTF-8 text")
    };
    let preview = said(message(
        &vaht,
        &["import", "fluxbox-menu", &file_text, "--preview"],
    ));
    let preview: vaht_ipc::MenuImportPreview =
        serde_json::from_str(&preview).expect("the preview is JSON");
    assert_eq!(preview.top, "fluxbox");
    assert_eq!(preview.menus.len(), 2);
    assert_eq!(preview.notes.len(), 1, "{:?}", preview.notes);
    let before = said(message(&vaht, &["menus", "list"]));
    assert!(
        !before.contains("games\t"),
        "a preview adds nothing: {before}"
    );
    let added = said(message(&vaht, &["import", "fluxbox-menu", &file_text]));
    assert!(added.contains("Added 2 menus"), "{added}");
    assert!(added.contains("[nope]"), "what is not converted: {added}");
    let menus = said(message(&vaht, &["menus", "list"]));
    assert!(menus.contains("fluxbox\t"), "{menus}");
    assert!(menus.contains("games\t"), "{menus}");
    assert!(
        menus.contains("opens\troot-menu\troot"),
        "the root menu is left alone: {menus}"
    );
    let again = said(message(&vaht, &["import", "fluxbox-menu", &file_text]));
    assert!(again.contains("the top menu is `fluxbox-2`"), "{again}");
}

#[test]
fn a_menu_a_binding_opens_cannot_be_removed_or_renamed() {
    use vaht_ipc::{Client, MenuEdit, Reply, Request};

    let vaht = start_with_files(
        "[menu.games]\nitems = [{ label = \"steam\", command = \"exec steam\" }]\n",
        "[keys]\n\"Super+g\" = \"custom-menu games\"\n",
    );
    let mut ipc =
        Client::connect(&vaht.ipc_socket()).expect("a started test vaht takes IPC connections");
    let mut ask = |edit: MenuEdit| ipc.request(&Request::MenusEdit { edits: vec![edit] });
    for edit in [
        MenuEdit::Remove {
            menu: "games".to_owned(),
        },
        MenuEdit::Rename {
            from: "games".to_owned(),
            to: "play".to_owned(),
        },
    ] {
        let Ok(Reply::Error { message, .. }) = ask(edit) else {
            panic!("a binding names it");
        };
        assert!(message.contains("games"), "{message}");
    }
}

#[test]
fn reverting_the_menus_drops_what_was_changed_in_place() {
    use vaht_ipc::{Client, ConfigFile, ConfigState, MenuEdit, Reply, Request};

    let vaht = start_with_files("# Mine.\n", "");
    let mut ipc =
        Client::connect(&vaht.ipc_socket()).expect("a started test vaht takes IPC connections");
    let mut ask = |request: Request| {
        ipc.request(&request)
            .expect("a started test vaht answers requests")
    };
    let edit = MenuEdit::Set {
        menu: "games".to_owned(),
        title: None,
        items: vec![],
    };
    assert_eq!(
        ask(Request::MenusEdit { edits: vec![edit] }),
        Reply::Done {}
    );
    assert_eq!(
        ask(Request::ConfigRevert {
            file: Some(ConfigFile::Menus)
        }),
        Reply::Done {}
    );
    let Reply::Menus { menus, state, .. } = ask(Request::MenusRead {}) else {
        panic!("not the menus");
    };
    assert_eq!(menus, Vec::new());
    assert_eq!(state, ConfigState::Clean);
}
