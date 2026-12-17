use std::cell::RefCell;
use std::collections::VecDeque;
use std::rc::Rc;

use egui_kittest::Harness;
use egui_kittest::kittest::{NodeT as _, Queryable as _};
use serde_json::json;
use vaht_ipc::{MenuChoice, MenuImportPreview, MenuListing, MenuOpening};

use super::*;

/// A line to a pretend vaht.
#[derive(Debug, Clone, Default)]
struct FakeLink {
    /// What the window sent.
    sent: Rc<RefCell<Vec<Command>>>,
    /// What it is to be told.
    updates: Rc<RefCell<VecDeque<Update>>>,
}

impl FakeLink {
    fn tell(&self, update: Update) {
        self.updates.borrow_mut().push_back(update);
    }

    /// Returns the edits sent, taking everything sent.
    fn edits(&self) -> Vec<MenuEdit> {
        self.sent
            .take()
            .into_iter()
            .flat_map(|command| {
                if let Command::Edit(edits) = command {
                    edits
                } else {
                    Vec::new()
                }
            })
            .collect()
    }
}

impl Link for FakeLink {
    fn send(&self, command: Command) {
        self.sent.borrow_mut().push(command);
    }

    fn receive(&self) -> Option<Update> {
        self.updates.borrow_mut().pop_front()
    }
}

fn listing(name: &str, items: Vec<serde_json::Value>) -> MenuListing {
    MenuListing {
        menu: name.to_owned(),
        title: None,
        items,
    }
}

fn reading(is_changed: bool) -> Update {
    Update::Reading(Box::new(Reading {
        menus: vec![listing(
            "games",
            vec![
                json!({ "label": "steam", "command": "exec steam" }),
                json!({ "label": "lutris", "command": "exec lutris" }),
            ],
        )],
        built_in: vec![
            listing("root", vec![json!({ "generate": "window-list" })]),
            listing("window", vec![]),
        ],
        generators: vec![MenuChoice {
            name: "window-list".to_owned(),
            label: "Windows".to_owned(),
        }],
        toggles: vec![MenuChoice {
            name: "shade".to_owned(),
            label: "Shade".to_owned(),
        }],
        opens: Vec::new(),
        is_changed,
        problems: Vec::new(),
    }))
}

/// Returns a window that has read the menus, and its line.
fn window() -> (MenusApp<FakeLink>, FakeLink) {
    let link = FakeLink::default();
    link.tell(reading(false));
    (MenusApp::new(link.clone()), link)
}

fn harness_of(app: &mut MenusApp<FakeLink>) -> Harness<'_> {
    let mut harness = Harness::builder()
        .with_size(WINDOW_SIZE)
        .build_ui(|ui| app.show(ui));
    harness.run();
    harness
}

fn click(harness: &mut Harness<'_>, label: &str) {
    harness.get_by_label(label).scroll_to_me();
    harness.run();
    harness.get_by_label(label).click();
    harness.run();
}

#[test]
fn the_menus_are_listed_with_where_they_are_from() {
    let (mut app, _link) = window();
    let harness = harness_of(&mut app);
    harness.get_by_label("games");
    harness.get_by_label("root (built in)");
    harness.get_by_label("window (built in)");
}

#[test]
fn a_built_in_menu_changed_is_set_as_the_files_own() {
    let (mut app, link) = window();
    let mut harness = harness_of(&mut app);
    click(&mut harness, "root (built in)");
    harness.get_by_label("Menu root");
    click(&mut harness, "Apply");
    assert_eq!(
        link.edits(),
        [MenuEdit::Set {
            menu: "root".to_owned(),
            title: None,
            items: vec![json!({ "generate": "window-list" })],
        }]
    );
}

#[test]
fn an_item_picked_is_changed_and_the_menu_applied() {
    let (mut app, link) = window();
    let mut harness = harness_of(&mut app);
    click(&mut harness, "games");
    click(&mut harness, "2. lutris: exec lutris");
    harness.get_by_label("Label:").type_text(" games");
    harness.run();
    click(&mut harness, "Apply");
    assert_eq!(
        link.edits(),
        [MenuEdit::Set {
            menu: "games".to_owned(),
            title: None,
            items: vec![
                json!({ "label": "steam", "command": "exec steam" }),
                json!({ "label": "lutris games", "command": "exec lutris" }),
            ],
        }]
    );
}

/// Returns the items of the one menu the edits set.
fn items_set(link: &FakeLink) -> Vec<serde_json::Value> {
    let edits = link.edits();
    let [MenuEdit::Set { items, .. }] = edits.as_slice() else {
        panic!("not one set: {edits:?}");
    };
    items.clone()
}

#[test]
fn an_item_moves_down_and_is_removed() {
    let (mut app, link) = window();
    let mut harness = harness_of(&mut app);
    click(&mut harness, "games");
    harness
        .get_all_by_label("Down")
        .next()
        .expect("a button")
        .click();
    harness.run();
    click(&mut harness, "Apply");
    assert_eq!(items_set(&link)[0]["label"], "lutris");
    harness
        .get_all_by_label("Remove")
        .next()
        .expect("a button")
        .click();
    harness.run();
    click(&mut harness, "Apply");
    assert_eq!(items_set(&link).len(), 1);
}

#[test]
fn a_line_between_items_is_added_from_the_kinds() {
    let (mut app, link) = window();
    let mut harness = harness_of(&mut app);
    click(&mut harness, "games");
    harness.get_by_label("Add an item:").click();
    harness.run();
    click(&mut harness, "A line between items");
    click(&mut harness, "Apply");
    let edits = link.edits();
    let [MenuEdit::Set { items, .. }] = edits.as_slice() else {
        panic!("not one set: {edits:?}");
    };
    assert_eq!(items.last(), Some(&json!({ "separator": true })));
}

#[test]
fn a_new_menu_needs_a_name() {
    let (mut app, link) = window();
    let mut harness = harness_of(&mut app);
    click(&mut harness, "Add menu");
    click(&mut harness, "Apply");
    harness.get_by_label("give the menu a name");
    assert_eq!(link.edits().len(), 0);
}

#[test]
fn removing_a_menu_of_the_file_asks_vaht_to_and_what_vaht_refuses_stays() {
    let (mut app, link) = window();
    let mut harness = harness_of(&mut app);
    click(&mut harness, "games");
    click(&mut harness, "Remove menu");
    assert_eq!(
        link.edits(),
        [MenuEdit::Remove {
            menu: "games".to_owned()
        }]
    );
    link.tell(Update::Refused("a binding opens it".to_owned()));
    harness.run();
    harness.get_by_label("a binding opens it");
    harness.get_by_label("Menu games");
}

#[test]
fn save_waits_for_a_change_and_putting_back_the_built_in_menus_asks() {
    let (mut app, link) = window();
    let mut harness = harness_of(&mut app);
    assert!(harness.get_by_label("Save").accesskit_node().is_disabled());
    click(&mut harness, "Put back every built-in menu…");
    assert_eq!(link.edits().len(), 0);
    click(&mut harness, "Restore");
    assert_eq!(link.edits(), [MenuEdit::RestoreBuiltIn {}]);
    link.tell(reading(true));
    harness.run();
    click(&mut harness, "Save");
    assert!(link.sent.borrow().contains(&Command::Save));
}

/// Returns a reading in which `root-menu` opens `games`, as the file says.
fn reading_with_root_opening_games() -> Update {
    let Update::Reading(mut reading) = reading(false) else {
        unreachable!("a reading")
    };
    reading.opens = vec![
        MenuOpening {
            action: MenuAction::Root,
            menu: "games".to_owned(),
            is_set: true,
        },
        MenuOpening {
            action: MenuAction::Window,
            menu: "window".to_owned(),
            is_set: false,
        },
    ];
    Update::Reading(reading)
}

#[test]
fn an_action_is_given_another_menu_only_once_it_is_meant() {
    let (mut app, link) = window();
    let mut harness = harness_of(&mut app);
    click(&mut harness, "games");
    harness.get_by_label("No menu action opens this menu.");
    click(&mut harness, "Open it with:");
    click(&mut harness, "root-menu");
    harness.get_by_label("Have root-menu open `games`?");
    harness.get_by_label_contains("root-menu will open `games` instead of `root`");
    assert_eq!(link.edits().len(), 0, "nothing is sent until it is meant");
    click(&mut harness, "Keep `root`");
    assert_eq!(link.edits().len(), 0);
    click(&mut harness, "Open it with:");
    click(&mut harness, "root-menu");
    click(&mut harness, "Open `games`");
    assert_eq!(
        link.edits(),
        [MenuEdit::Opens {
            action: MenuAction::Root,
            menu: Some("games".to_owned()),
        }]
    );
}

#[test]
fn what_an_action_opens_is_said_and_put_back() {
    let (mut app, link) = window();
    link.tell(reading_with_root_opening_games());
    let mut harness = harness_of(&mut app);
    harness.get_by_label("games\nopened by root-menu");
    click(&mut harness, "games\nopened by root-menu");
    harness.get_by_label("Opened by root-menu.");
    click(&mut harness, "Put root-menu back to `root`");
    assert_eq!(
        link.edits(),
        [MenuEdit::Opens {
            action: MenuAction::Root,
            menu: None,
        }]
    );
}

/// What importing a menu file with a submenu and a line it cannot convert
/// would add.
fn preview() -> MenuImportPreview {
    MenuImportPreview {
        file: "/home/me/.fluxbox/menu".to_owned(),
        top: "fluxbox".to_owned(),
        menus: vec![
            MenuListing {
                menu: "fluxbox".to_owned(),
                title: Some("Fluxbox".to_owned()),
                items: vec![
                    json!({ "label": "One", "command": "raise" }),
                    json!({ "label": "Games", "submenu": "games-2" }),
                ],
            },
            listing(
                "games-2",
                vec![json!({ "label": "Two", "command": "raise" })],
            ),
        ],
        notes: vec!["/home/me/.fluxbox/menu:5: not in vaht yet: the menu item [nope]".to_owned()],
    }
}

/// Opens the import, asks for a preview of `file`, and has vaht say `preview`.
fn previewed(
    harness: &mut Harness<'_>,
    link: &FakeLink,
    file: &str,
    preview: Result<MenuImportPreview, String>,
) {
    click(harness, "Import from Fluxbox…");
    click(harness, "File:");
    harness.get_by_label("File:").type_text(file);
    harness.run();
    click(harness, "Preview");
    link.tell(Update::ImportPreview(preview));
    harness.run();
}

#[test]
fn a_fluxbox_menu_file_is_previewed_and_its_menus_added_in_one_edit() {
    let (mut app, link) = window();
    let mut harness = harness_of(&mut app);
    previewed(&mut harness, &link, "~/menu", Ok(preview()));
    assert!(link.sent.borrow().contains(&Command::PreviewImport {
        file: "~/menu".to_owned(),
        name: "fluxbox".to_owned(),
    }));
    harness.get_by_label("2 menus from /home/me/.fluxbox/menu");
    harness.get_by_label("fluxbox (the top menu): 2 items");
    harness.get_by_label("games-2: 1 item");
    harness.get_by_label("Not converted (1):");
    link.sent.borrow_mut().clear();
    click(&mut harness, "Add these menus");
    assert_eq!(
        link.edits(),
        [
            MenuEdit::Set {
                menu: "fluxbox".to_owned(),
                title: Some("Fluxbox".to_owned()),
                items: preview().menus[0].items.clone(),
            },
            MenuEdit::Set {
                menu: "games-2".to_owned(),
                title: None,
                items: preview().menus[1].items.clone(),
            },
        ]
    );
}

#[test]
fn what_cannot_be_read_is_said_and_adds_nothing() {
    let (mut app, link) = window();
    let mut harness = harness_of(&mut app);
    previewed(
        &mut harness,
        &link,
        "/nope",
        Err("could not read /nope".to_owned()),
    );
    harness.get_by_label("could not read /nope");
    assert!(harness.query_by_label("Add these menus").is_none());
    assert_eq!(link.edits().len(), 0);
}

#[test]
fn root_menu_is_only_asked_to_open_an_import_when_that_is_ticked() {
    let (mut app, link) = window();
    let mut harness = harness_of(&mut app);
    previewed(&mut harness, &link, "~/menu", Ok(preview()));
    click(
        &mut harness,
        "Then have root-menu open `fluxbox` (it asks first)",
    );
    click(&mut harness, "Add these menus");
    assert_eq!(
        link.edits().len(),
        2,
        "the menus are added, and nothing else"
    );
    link.tell(Update::Edited);
    link.tell(reading(true));
    harness.run();
    harness.get_by_label("Have root-menu open `fluxbox`?");
    harness.get_by_label_contains("root-menu will open `fluxbox` instead of `root`");
    click(&mut harness, "Keep `root`");
    assert_eq!(link.edits().len(), 0, "nothing more is sent");
}
