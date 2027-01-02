//! The Output settings window.

use serde_json::{Value, json};
use vaht_ipc::{ConfigEdit, ConfigFile, ConfigPath, Reply, Request, ThisComputer};
use vaht_test_support::keys;

use crate::{Changes, Desktop};

/// What the window logs once it shows the Layout tab, as it opens.
const OPENED: &str = "the Layout tab is shown";

/// Returns the names of the profiles `desktop`'s vaht has.
fn profile_names(desktop: &Desktop) -> Vec<String> {
    let reply = desktop
        .ipc()
        .request(&Request::Profiles {})
        .expect("vaht says its profiles");
    let Reply::Profiles { profiles, .. } = reply else {
        panic!("vaht answered {reply:?}");
    };
    profiles.into_iter().map(|profile| profile.name).collect()
}

#[test]
fn the_tabs_go_round_with_control_and_tab_or_page_keys_and_control_w_closes() {
    let desktop = Desktop::start();
    let mut window = desktop.open("vaht-outputs", &[]);
    desktop.wait_for_first_window();
    window.wait_for_said(OPENED);
    let mut keyboard = desktop.keyboard();
    keyboard.type_chord(&[keys::LEFT_CONTROL, keys::TAB]);
    window.wait_for_said("the Wallpaper tab is shown");
    keyboard.type_chord(&[keys::LEFT_CONTROL, keys::PAGE_UP]);
    keyboard.type_chord(&[keys::LEFT_CONTROL, keys::PAGE_UP]);
    window.wait_for_said("the Profile tab is shown");
    keyboard.type_chord(&[keys::LEFT_CONTROL, keys::PAGE_DOWN]);
    keyboard.type_chord(&[keys::LEFT_CONTROL, keys::PAGE_DOWN]);
    keyboard.type_chord(&[keys::LEFT_CONTROL, keys::PAGE_DOWN]);
    window.wait_for_said("the Style tab is shown");
    keyboard.type_chord(&[keys::LEFT_CONTROL, keys::LETTER_W]);
    assert!(window.wait_for_exit().success(), "nothing to save");
}

#[test]
fn closing_with_settings_not_saved_asks_and_saves_them_before_it_closes() {
    let desktop = Desktop::start();
    desktop
        .ipc()
        .request(&Request::ConfigEdit {
            file: ConfigFile::Settings,
            edits: vec![ConfigEdit::Set {
                path: ConfigPath::parse("outputs_picture.outline_selected")
                    .expect("the test's key is well-formed"),
                value: json!(true),
            }],
        })
        .expect("vaht takes the edit");
    let mut window = desktop.open("vaht-outputs", &[]);
    desktop.wait_for_first_window();
    window.wait_for_said(OPENED);
    let mut keyboard = desktop.keyboard();
    keyboard.type_chord(&[keys::LEFT_CONTROL, keys::LETTER_W]);
    window.wait_for_said("closing asks what to do with the changes");
    // Cancel has the focus, against a press too many; the next is Save,
    // round from the last.
    keyboard.type_chord(&[keys::TAB]);
    keyboard.type_chord(&[keys::ENTER]);
    assert!(window.wait_for_exit().success());
    let file = desktop.vaht.config_directory().join("settings.toml");
    let saved = std::fs::read_to_string(&file).expect("settings.toml was written");
    assert!(saved.contains("outline_selected = true"), "{saved}");
}

#[test]
fn a_styles_font_opens_the_window_of_fonts_and_canceling_it_chooses_nothing() {
    let desktop = Desktop::start_with_config(&[
        ("settings.toml", "style = \"lettered\"\n"),
        (
            "styles/lettered.toml",
            "[options.font]\nkind = \"font\"\ndefault = \"the style's own\"\n\
             [default]\nfont = { family = \"$font\", size = 8 }\n",
        ),
    ]);
    let mut window = desktop.open("vaht-outputs", &[]);
    desktop.wait_for_first_window();
    window.wait_for_said(OPENED);
    let mut keyboard = desktop.keyboard();
    keyboard.type_chord(&[keys::LEFT_CONTROL, keys::TAB]);
    keyboard.type_chord(&[keys::LEFT_CONTROL, keys::TAB]);
    window.wait_for_said("the Style tab is shown");
    window.wait_for_said("the options of a style can be set");
    window.tab_to(&mut keyboard, "vaht-style-option-font");
    keyboard.type_chord(&[keys::SPACE]);
    desktop.vaht.wait_for_logged("focused window=", 2);
    keyboard.type_chord(&[keys::ESCAPE]);
    desktop.vaht.wait_for_logged("focused window=", 3);
    // With nothing chosen there is nothing to ask before it closes.
    keyboard.type_chord(&[keys::LEFT_CONTROL, keys::LETTER_W]);
    assert!(window.wait_for_exit().success());
}

#[test]
fn the_box_over_the_picture_has_the_selected_output_outlined() {
    let desktop = Desktop::start();
    let mut changes = Changes::follow(&desktop);
    let window = desktop.open("vaht-outputs", &[]);
    desktop.wait_for_first_window();
    window.wait_for_said(OPENED);
    let mut keyboard = desktop.keyboard();
    // Past the Profiles menu.
    keyboard.type_chord(&[keys::TAB]);
    keyboard.type_chord(&[keys::TAB]);
    keyboard.type_chord(&[keys::SPACE]);
    changes.wait_until("the selected output is to be outlined", || {
        let reply = desktop
            .ipc()
            .request(&Request::ConfigRead {
                file: ConfigFile::Settings,
                path: Some(
                    ConfigPath::parse("outputs_picture.outline_selected")
                        .expect("the test's key is well-formed"),
                ),
            })
            .expect("vaht reads its settings");
        matches!(reply, Reply::ConfigRead { value, .. } if value == json!(true))
    });
}

#[test]
fn a_new_profile_is_named_from_the_profiles_menu_by_the_keyboard() {
    let desktop = Desktop::start();
    let mut changes = Changes::follow(&desktop);
    let mut window = desktop.open("vaht-outputs", &[]);
    desktop.wait_for_first_window();
    window.wait_for_said(OPENED);
    let mut keyboard = desktop.keyboard();
    // From the list of profiles, which has the focus, to the menu, which
    // opens on its first item, New profile….
    keyboard.type_chord(&[keys::TAB]);
    keyboard.type_chord(&[keys::ENTER]);
    window.wait_for_said("the Profiles menu is open");
    keyboard.type_chord(&[keys::ENTER]);
    // The field the name is typed in has the focus once it shows.
    window.wait_for_said("a name is asked for");
    keyboard.type_text("desk");
    keyboard.type_chord(&[keys::ENTER]);
    changes.wait_until("the profile desk was saved", || {
        profile_names(&desktop).contains(&"desk".to_owned())
    });
    keyboard.type_chord(&[keys::LEFT_CONTROL, keys::LETTER_W]);
    assert!(window.wait_for_exit().success());
}

#[test]
fn a_switch_turned_on_the_interface_tab_stays_as_turned() {
    let desktop = Desktop::start_with_config(&[(
        "settings.toml",
        "interface.variant = \"mine\"\n[interface_variants.mine]\n",
    )]);
    let mut changes = Changes::follow(&desktop);
    let window = desktop.open("vaht-outputs", &[]);
    desktop.wait_for_first_window();
    window.wait_for_said(OPENED);
    let mut keyboard = desktop.keyboard();
    for _ in 0..3 {
        keyboard.type_chord(&[keys::LEFT_CONTROL, keys::TAB]);
    }
    window.wait_for_said("the Interface tab is shown");
    for (setting, built_in) in [
        ("windows.frame.handle", false),
        ("windows.frame.icon", true),
    ] {
        window.tab_to(&mut keyboard, &format!("vaht-interface-{setting}"));
        // Turned to what the built-in variant has, it is left to that.
        for turned in [Some(!built_in), None, Some(!built_in)] {
            keyboard.type_chord(&[keys::SPACE]);
            changes.wait_until(&format!("{setting} was turned"), || {
                said_by_mine(&desktop, setting) == turned
            });
        }
    }
}

/// Returns what the interface variant `mine` of `desktop`'s vaht says itself of
/// `setting`, a switch; none where it leaves it to the built-in one.
fn said_by_mine(desktop: &Desktop, setting: &str) -> Option<bool> {
    let reply = desktop
        .ipc()
        .request(&Request::ConfigRead {
            file: ConfigFile::Settings,
            path: Some(
                ConfigPath::parse("interface_variants.mine")
                    .expect("the test's key is well-formed"),
            ),
        })
        .expect("vaht says its settings");
    let Reply::ConfigRead { value, .. } = reply else {
        panic!("vaht answered {reply:?}");
    };
    value
        .pointer(&format!("/{}", setting.replace('.', "/")))
        .and_then(Value::as_bool)
}

#[test]
fn this_computer_is_given_an_alias_in_the_list_of_computers() {
    let desktop = Desktop::start();
    let mut changes = Changes::follow(&desktop);
    let window = desktop.open("vaht-outputs", &[]);
    desktop.wait_for_first_window();
    window.wait_for_said(OPENED);
    let mut keyboard = desktop.keyboard();
    keyboard.type_chord(&[keys::TAB]);
    keyboard.type_chord(&[keys::ENTER]);
    window.wait_for_said("the Profiles menu is open");
    // Round from the first item to the last, Computers….
    keyboard.type_chord(&[keys::UP]);
    keyboard.type_chord(&[keys::ENTER]);
    window.wait_for_said("the computers are listed");
    // The field of its name has the focus, all of it selected.
    keyboard.type_text("desk");
    keyboard.type_chord(&[keys::ENTER]);
    changes.wait_until("this computer is called desk", || {
        let reply = desktop
            .ipc()
            .request(&Request::Profiles {})
            .expect("vaht says its profiles");
        matches!(
            reply,
            Reply::Profiles { computer: ThisComputer::Alias { name }, .. } if name.as_str() == "desk"
        )
    });
}
