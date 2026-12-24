use std::cell::RefCell;
use std::collections::VecDeque;
use std::rc::Rc;

use serde_json::json;
use vaht_ipc::{MenuChoice, MenuListing, MenuOpening};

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
            .flat_map(|command| match command {
                Command::Edit(edits) => edits,
                Command::Reload
                | Command::Save
                | Command::Revert
                | Command::Complete(_)
                | Command::PreviewImport { .. } => Vec::new(),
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

/// Returns a window's state that has read the menus, and its line.
fn window() -> (Menus<FakeLink>, FakeLink) {
    let link = FakeLink::default();
    link.tell(reading(false));
    let mut menus = Menus::new(link.clone());
    menus.take_updates();
    (menus, link)
}

/// Returns the items of the one menu the edits set.
fn items_set(link: &FakeLink) -> Vec<serde_json::Value> {
    let edits = link.edits();
    let [MenuEdit::Set { items, .. }] = edits.as_slice() else {
        panic!("not one set: {edits:?}");
    };
    items.clone()
}

/// Returns what the list says of each menu.
fn list(menus: &Menus<FakeLink>) -> Vec<String> {
    menus.model().rows().iter().map(row_words).collect()
}

#[test]
fn the_menus_are_listed_with_where_they_are_from() {
    let (menus, _link) = window();
    assert_eq!(
        list(&menus),
        ["root (built in)", "window (built in)", "games"]
    );
}

#[test]
fn a_built_in_menu_changed_is_set_as_the_files_own() {
    let (mut menus, link) = window();
    menus.open("root");
    assert!(
        menus
            .editing()
            .is_some_and(|editing| editing.draft.is_built_in())
    );
    menus.act(Asked::Apply);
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
    let (mut menus, link) = window();
    menus.open("games");
    menus.of_item(1, OfItem::Pick);
    menus
        .item_mut()
        .expect("an item is picked")
        .label
        .push_str(" games");
    menus.act(Asked::Apply);
    assert_eq!(
        items_set(&link),
        [
            json!({ "label": "steam", "command": "exec steam" }),
            json!({ "label": "lutris games", "command": "exec lutris" }),
        ]
    );
}

#[test]
fn an_item_moves_down_and_is_removed() {
    let (mut menus, link) = window();
    menus.open("games");
    menus.of_item(0, OfItem::Down);
    assert_eq!(menus.editing().and_then(|editing| editing.item), Some(1));
    menus.act(Asked::Apply);
    assert_eq!(items_set(&link)[0]["label"], "lutris");
    menus.of_item(0, OfItem::Remove);
    assert_eq!(menus.editing().and_then(|editing| editing.item), None);
    menus.act(Asked::Apply);
    assert_eq!(items_set(&link).len(), 1);
}

#[test]
fn the_item_picked_moves_up_and_not_past_the_top() {
    let (mut menus, link) = window();
    menus.open("games");
    menus.of_item(1, OfItem::Pick);
    menus.act_on_picked(OfItem::Up);
    menus.act_on_picked(OfItem::Up);
    assert_eq!(menus.editing().and_then(|editing| editing.item), Some(0));
    menus.act(Asked::Apply);
    assert_eq!(items_set(&link)[0]["label"], "lutris");
}

#[test]
fn picking_another_item_or_its_kind_makes_its_fields_anew_and_typing_does_not() {
    let (mut menus, _link) = window();
    menus.open("games");
    let shape = |menus: &Menus<FakeLink>| menus.editing().map(|editing| editing.shape);
    let before = shape(&menus);
    menus.of_item(0, OfItem::Pick);
    let picked = shape(&menus);
    assert_ne!(picked, before);
    menus.of_item(0, OfItem::Pick);
    menus.item_mut().expect("an item is picked").label.push('!');
    menus.act_on_picked(OfItem::Down);
    assert_eq!(shape(&menus), picked, "the item shown is the same");
    menus.of_item(0, OfItem::Down);
    assert_ne!(
        shape(&menus),
        picked,
        "the other item is picked as it moves"
    );
    let picked = shape(&menus);
    menus.set_item_form(ItemForm::Text);
    assert_ne!(shape(&menus), picked);
}

#[test]
fn a_line_between_items_is_added_from_the_kinds() {
    let (mut menus, link) = window();
    menus.open("games");
    menus.add_item(ItemForm::Separator);
    assert_eq!(menus.editing().and_then(|editing| editing.item), Some(2));
    menus.act(Asked::Apply);
    assert_eq!(items_set(&link).last(), Some(&json!({ "separator": true })));
}

#[test]
fn a_new_menu_needs_a_name() {
    let (mut menus, link) = window();
    menus.add_menu();
    menus.act(Asked::Apply);
    assert_eq!(
        menus
            .editing()
            .and_then(|editing| editing.problem.as_deref()),
        Some("give the menu a name")
    );
    assert_eq!(link.edits().len(), 0);
}

#[test]
fn removing_a_menu_of_the_file_asks_vaht_to_and_what_vaht_refuses_stays() {
    let (mut menus, link) = window();
    menus.open("games");
    menus.act(Asked::Remove);
    assert_eq!(
        link.edits(),
        [MenuEdit::Remove {
            menu: "games".to_owned()
        }]
    );
    link.tell(Update::Refused("a binding opens it".to_owned()));
    menus.take_updates();
    let editing = menus.editing().expect("the menu is still edited");
    assert_eq!(editing.problem.as_deref(), Some("a binding opens it"));
    assert_eq!(editing.draft.original.as_deref(), Some("games"));
}

#[test]
fn an_applied_menu_stays_open_with_its_item_picked() {
    let (mut menus, link) = window();
    menus.open("games");
    menus.of_item(1, OfItem::Pick);
    let shape = menus.editing().map(|editing| editing.shape);
    menus.act(Asked::Apply);
    link.edits();
    link.tell(reading(true));
    link.tell(Update::Edited);
    menus.take_updates();
    let editing = menus.editing().expect("the menu is still edited");
    assert_eq!(editing.item, Some(1));
    assert_eq!(
        Some(editing.shape),
        shape,
        "nothing vaht changed is made anew"
    );
}

#[test]
fn putting_back_the_built_in_menus_closes_the_menu_and_save_sends_save() {
    let (mut menus, link) = window();
    assert!(menus.has_own());
    menus.open("games");
    menus.restore();
    assert_eq!(link.edits(), [MenuEdit::RestoreBuiltIn {}]);
    link.tell(reading(true));
    link.tell(Update::Edited);
    menus.take_updates();
    assert!(menus.editing().is_none());
    assert!(menus.is_changed());
    menus.save();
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
    let (mut menus, link) = window();
    menus.open("games");
    assert_eq!(menus.model().actions_opening("games"), []);
    menus.ask_to_open(MenuAction::Root);
    assert_eq!(
        menus.reopening(),
        Some(&Reopening {
            action: MenuAction::Root,
            menu: "games".to_owned(),
        })
    );
    assert_eq!(link.edits().len(), 0, "nothing is sent until it is meant");
    menus.answer_reopening(false);
    assert_eq!(menus.reopening(), None);
    assert_eq!(link.edits().len(), 0);
    menus.ask_to_open(MenuAction::Root);
    menus.answer_reopening(true);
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
    let (mut menus, link) = window();
    link.tell(reading_with_root_opening_games());
    menus.take_updates();
    assert_eq!(list(&menus)[0], "games\nopened by root-menu");
    menus.open("games");
    assert_eq!(menus.model().actions_opening("games"), [MenuAction::Root]);
    menus.put_back(MenuAction::Root);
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
    menus: &mut Menus<FakeLink>,
    link: &FakeLink,
    file: &str,
    preview: Result<MenuImportPreview, String>,
) {
    menus.start_import();
    menus.type_import_file(file);
    menus.preview_import();
    assert!(
        menus
            .importing()
            .is_some_and(|importing| importing.is_reading)
    );
    link.tell(Update::ImportPreview(preview));
    menus.take_updates();
}

#[test]
fn a_fluxbox_menu_file_is_previewed_and_its_menus_added_in_one_edit() {
    let (mut menus, link) = window();
    previewed(&mut menus, &link, "~/menu", Ok(preview()));
    assert!(link.sent.borrow().contains(&Command::PreviewImport {
        file: "~/menu".to_owned(),
        name: "fluxbox".to_owned(),
    }));
    link.sent.borrow_mut().clear();
    menus.add_import();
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
fn typing_another_file_drops_the_preview() {
    let (mut menus, link) = window();
    previewed(&mut menus, &link, "~/menu", Ok(preview()));
    menus.type_import_file("~/menu2");
    assert!(
        menus
            .importing()
            .is_some_and(|importing| importing.preview.is_none())
    );
    menus.add_import();
    assert_eq!(link.edits().len(), 0);
}

#[test]
fn what_cannot_be_read_is_said_and_adds_nothing() {
    let (mut menus, link) = window();
    previewed(
        &mut menus,
        &link,
        "/nope",
        Err("could not read /nope".to_owned()),
    );
    assert!(menus.importing().is_some_and(|importing| matches!(
        &importing.preview,
        Some(Err(why)) if why == "could not read /nope"
    )));
    menus.add_import();
    assert_eq!(link.edits().len(), 0);
}

#[test]
fn root_menu_is_only_asked_to_open_an_import_when_that_is_ticked() {
    let (mut menus, link) = window();
    previewed(&mut menus, &link, "~/menu", Ok(preview()));
    menus.set_import_root(true);
    menus.add_import();
    assert_eq!(
        link.edits().len(),
        2,
        "the menus are added, and nothing else"
    );
    // vaht's link says what the menus are, then that the edit was made.
    link.tell(reading(true));
    link.tell(Update::Edited);
    menus.take_updates();
    assert!(menus.importing().is_none());
    assert_eq!(
        menus.reopening(),
        Some(&Reopening {
            action: MenuAction::Root,
            menu: "fluxbox".to_owned(),
        })
    );
    menus.answer_reopening(false);
    assert_eq!(link.edits().len(), 0, "nothing more is sent");
}

#[test]
fn the_item_picked_is_removed_and_nothing_is_picked_after() {
    let (mut menus, link) = window();
    menus.open("games");
    menus.act_on_picked(OfItem::Remove);
    assert_eq!(
        menus.editing().map(|editing| editing.draft.items.len()),
        Some(2)
    );
    menus.of_item(0, OfItem::Pick);
    menus.act_on_picked(OfItem::Remove);
    assert_eq!(menus.editing().and_then(|editing| editing.item), None);
    menus.act(Asked::Apply);
    assert_eq!(items_set(&link).len(), 1);
}
