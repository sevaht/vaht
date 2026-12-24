//! `menus.toml` as a document to change, keeping its comments and layout.
//!
//! A menu is changed by putting its `items` in place: an item the new list
//! has as it was keeps its text, so what is written beside it stays.

use std::path::Path;

use toml_edit::{Array, DocumentMut, InlineTable, Item, Table, Value};
use vaht_ipc::{MenuEdit, MenuListing, MenuOpening};

use super::Menus;
use crate::config::file_changes::EditedFile;

/// The key the menus are under: `[menu.<name>]`.
const MENUS: &str = "menu";

/// The key the menus the actions open are under: `[opens]`.
const OPENS: &str = "opens";

/// The keys of an item, in the order they are written.
const ITEM_KEYS: [&str; 10] = [
    "label",
    "command",
    "submenu",
    "toggle",
    "generate",
    "pipe",
    "builtin",
    "separator",
    "inline",
    "icon",
];

/// What each item is indented by.
const INDENT: &str = "    ";

/// An item of a menu in the file: what it says, and how it is written.
struct Element {
    /// What the item says.
    value: toml::Value,
    /// The item as written, with what is written beside it.
    written: Value,
}

/// A menus file's text, parsed to be changed.
#[derive(Debug, Clone)]
pub(crate) struct MenusDocument(DocumentMut);

impl EditedFile for MenusDocument {
    const FILE: vaht_ipc::ConfigFile = vaht_ipc::ConfigFile::Menus;
    type Edit = MenuEdit;
    /// The menus the document makes, with vaht's built-in ones.
    type Read = Menus;
    type Said = (Vec<MenuListing>, Vec<MenuOpening>);

    /// Returns the file in `directory`, empty if there is none.
    ///
    /// The menus vaht has built in are not the file's to say.
    fn text(directory: &Path) -> Result<String, String> {
        match std::fs::read_to_string(Self::file().path(directory)) {
            Ok(text) => Ok(text),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(String::new()),
            Err(error) => Err(format!("menus.toml: {error}")),
        }
    }

    fn of(document: DocumentMut) -> Self {
        Self(document)
    }

    fn document(&self) -> &DocumentMut {
        &self.0
    }

    fn apply(&mut self, edit: &MenuEdit) -> Result<(), String> {
        Self::apply(self, edit)
    }

    fn says(&self) -> Result<Self::Said, String> {
        Ok((self.listings()?, self.read()?.openings()))
    }
}

impl MenusDocument {
    /// Returns each menu the document defines, in the order it writes them.
    pub(super) fn listings(&self) -> Result<Vec<MenuListing>, String> {
        let file: toml::Table = toml::from_str(&self.0.to_string())
            .map_err(|error: toml::de::Error| error.message().to_owned())?;
        let mut menus = match file.get(MENUS) {
            None => toml::Table::new(),
            Some(toml::Value::Table(menus)) => menus.clone(),
            Some(other) => return Err(format!("the menus are tables, not {other}")),
        };
        let names: Vec<String> = self
            .0
            .get(MENUS)
            .and_then(Item::as_table_like)
            .map(|table| table.iter().map(|(name, _)| name.to_owned()).collect())
            .unwrap_or_default();
        names
            .into_iter()
            .filter_map(|name| menus.remove(&name).map(|menu| (name, menu)))
            .map(|(name, menu)| Self::listing(name, &menu))
            .collect()
    }

    /// Returns `menu`, which the file writes under `name`, as a listing.
    fn listing(name: String, menu: &toml::Value) -> Result<MenuListing, String> {
        let toml::Value::Table(menu) = menu else {
            return Err(format!("[menu.{name}] is a table, not {menu}"));
        };
        let title = match menu.get("title") {
            None => None,
            Some(toml::Value::String(title)) => Some(title.clone()),
            Some(other) => return Err(format!("[menu.{name}]: the title is text, not {other}")),
        };
        let items = match menu.get("items") {
            None => Vec::new(),
            Some(toml::Value::Array(items)) => items
                .iter()
                .map(|item| serde_json::to_value(item).map_err(|error| error.to_string()))
                .collect::<Result<_, _>>()?,
            Some(other) => return Err(format!("[menu.{name}]: the items are a list, not {other}")),
        };
        Ok(MenuListing {
            menu: name,
            title,
            items,
        })
    }

    /// Makes `edit`.
    pub(super) fn apply(&mut self, edit: &MenuEdit) -> Result<(), String> {
        match edit {
            MenuEdit::Set { menu, title, items } => self.set(menu, title.as_deref(), items),
            MenuEdit::Remove { menu } => self.remove(menu),
            MenuEdit::Rename { from, to } => self.rename(from, to),
            MenuEdit::Opens { action, menu } => self.opens(action.name(), menu.as_deref()),
            MenuEdit::RestoreBuiltIn {} => {
                *self = Self::parse("")?;
                Ok(())
            }
        }
    }

    /// Returns the table the menus are in, made if there is none.
    fn menus_table(&mut self) -> Result<&mut Table, String> {
        let item = self.0.entry(MENUS).or_insert_with(|| {
            let mut table = Table::new();
            // Written as `[menu.<name>]` alone, with no `[menu]` line.
            table.set_implicit(true);
            Item::Table(table)
        });
        item.as_table_mut()
            .ok_or_else(|| "write each menu under a [menu.<name>] line".to_owned())
    }

    /// Returns whether the file defines a menu `name`.
    fn defines(&self, name: &str) -> bool {
        self.0
            .get(MENUS)
            .and_then(Item::as_table_like)
            .is_some_and(|menus| menus.contains_key(name))
    }

    /// Puts the menu `name` with `title` and `items`, a new one at the end.
    fn set(
        &mut self,
        name: &str,
        title: Option<&str>,
        items: &[serde_json::Value],
    ) -> Result<(), String> {
        if name.trim().is_empty() {
            return Err("a menu needs a name".to_owned());
        }
        let new = items
            .iter()
            .map(|item| {
                if !item.is_object() {
                    return Err(format!("an item is a table of keys, not {item}"));
                }
                toml::Value::try_from(item).map_err(|error| format!("not an item: {error}"))
            })
            .collect::<Result<Vec<_>, _>>()?;
        let header = self.take_header();
        let menus = self.menus_table()?;
        if !menus.contains_key(name) {
            let mut table = Table::new();
            table.decor_mut().set_prefix(Self::prefix_after(header));
            menus.insert(name, Item::Table(table));
        }
        let table = menus
            .get_mut(name)
            .and_then(Item::as_table_mut)
            .ok_or_else(|| format!("[menu.{name}] is a table"))?;
        let old_items = table.remove_entry("items");
        Self::put_title(table, title);
        let old = old_items
            .as_ref()
            .and_then(|(_, item)| item.as_array())
            .map(Self::elements);
        let unchanged = old.as_ref().is_some_and(|old| {
            old.len() == new.len()
                && old
                    .iter()
                    .zip(&new)
                    .all(|(element, item)| element.value == *item)
        });
        match (old_items, unchanged) {
            (Some((key, item)), true) => {
                table.insert_formatted(&key, item);
            }
            (old_items, _) => {
                let mut written = Value::Array(Self::array_of(&new, old.unwrap_or_default()));
                let key = old_items.map(|(key, item)| {
                    if let Item::Value(old) = &item {
                        *written.decor_mut() = old.decor().clone();
                    }
                    key
                });
                match key {
                    Some(key) => table.insert_formatted(&key, Item::Value(written)),
                    None => table.insert("items", Item::Value(written)),
                };
            }
        }
        Ok(())
    }

    /// Returns what goes above a table added.
    ///
    /// A file of comments alone has them stay above it, and they are taken from
    /// the end of the file; otherwise a blank line.
    fn take_header(&mut self) -> String {
        if self.0.as_table().is_empty() {
            let comments = self.0.trailing().as_str().unwrap_or_default().to_owned();
            self.0.set_trailing("");
            comments
        } else {
            "\n".to_owned()
        }
    }

    /// Returns what goes before a table added, given the `header`
    /// [`Self::take_header`] returned.
    ///
    /// It is a blank line between it and what is above.
    fn prefix_after(header: String) -> String {
        if header.is_empty() || header.ends_with("\n\n") || header == "\n" {
            header
        } else {
            format!("{header}\n")
        }
    }

    /// Makes the action `action` open `menu`, or its own menu if none.
    fn opens(&mut self, action: &str, menu: Option<&str>) -> Result<(), String> {
        let Some(menu) = menu else {
            if let Some(opens) = self.0.get_mut(OPENS).and_then(Item::as_table_mut) {
                opens.remove(action);
                if opens.is_empty() {
                    self.0.remove(OPENS);
                }
            }
            return Ok(());
        };
        if menu.trim().is_empty() {
            return Err("name the menu it is to open".to_owned());
        }
        let header = if self.0.contains_key(OPENS) {
            String::new()
        } else {
            self.take_header()
        };
        let opens = self
            .0
            .entry(OPENS)
            .or_insert_with(|| {
                let mut table = Table::new();
                table.decor_mut().set_prefix(Self::prefix_after(header));
                Item::Table(table)
            })
            .as_table_mut()
            .ok_or_else(|| "write [opens] as a table".to_owned())?;
        let mut written = Value::from(menu);
        if let Some(old) = opens.get(action).and_then(Item::as_value) {
            *written.decor_mut() = old.decor().clone();
        }
        opens.insert(action, Item::Value(written));
        Ok(())
    }

    /// Makes `table`'s title `title`, or takes it away.
    fn put_title(table: &mut Table, title: Option<&str>) {
        let Some(title) = title else {
            table.remove("title");
            return;
        };
        if table.get("title").and_then(Item::as_str) == Some(title) {
            return;
        }
        let mut written = Value::from(title);
        if let Some(old) = table.get("title").and_then(Item::as_value) {
            *written.decor_mut() = old.decor().clone();
        }
        table.insert("title", Item::Value(written));
    }

    /// Returns the elements of `array` with the values they are.
    fn elements(array: &Array) -> Vec<Element> {
        array
            .iter()
            .filter_map(|written| {
                Some(Element {
                    value: Self::value_of(written)?,
                    written: written.clone(),
                })
            })
            .collect()
    }

    /// Returns the value `element` writes.
    fn value_of(element: &Value) -> Option<toml::Value> {
        let mut bare = element.clone();
        bare.decor_mut().clear();
        let table: toml::Table = toml::from_str(&format!("v = {bare}")).ok()?;
        table.get("v").cloned()
    }

    /// Returns the items `new` as a list written a line each.
    ///
    /// An item of `old` that is among them is kept as it was written.
    fn array_of(new: &[toml::Value], mut old: Vec<Element>) -> Array {
        let mut array = Array::new();
        for item in new {
            let mut written = match old.iter().position(|element| element.value == *item) {
                Some(at) => old.remove(at).written,
                None => Self::written(item),
            };
            let has_line = written
                .decor()
                .prefix()
                .and_then(|prefix| prefix.as_str())
                .is_some_and(|prefix| prefix.contains('\n'));
            if !has_line {
                written.decor_mut().set_prefix(format!("\n{INDENT}"));
            }
            array.push_formatted(written);
        }
        if !new.is_empty() {
            array.set_trailing("\n");
            array.set_trailing_comma(true);
        }
        array
    }

    /// Returns `value` written inline, an item's keys in the order they are
    /// written.
    fn written(value: &toml::Value) -> Value {
        match value {
            toml::Value::String(text) => Value::from(text.as_str()),
            toml::Value::Integer(number) => Value::from(*number),
            toml::Value::Float(number) => Value::from(*number),
            toml::Value::Boolean(flag) => Value::from(*flag),
            toml::Value::Datetime(when) => Value::from(when.to_string()),
            toml::Value::Array(values) => Value::Array(values.iter().map(Self::written).collect()),
            toml::Value::Table(table) => {
                let known = ITEM_KEYS.iter().filter_map(|key| table.get_key_value(*key));
                let others = table
                    .iter()
                    .filter(|(key, _)| !ITEM_KEYS.contains(&key.as_str()));
                let mut inline = InlineTable::new();
                for (key, value) in known.chain(others) {
                    inline.insert(key, Self::written(value));
                }
                Value::InlineTable(inline)
            }
        }
    }

    /// Returns why the menu `name`, which the file does not define, cannot be
    /// removed or renamed.
    fn not_in_file(name: &str) -> String {
        if Menus::built_in().contains_key(name) {
            format!("`{name}` is a built-in menu and the file does not change it")
        } else {
            format!("there is no menu `{name}`")
        }
    }

    /// Takes the menu `name` out of the file.
    fn remove(&mut self, name: &str) -> Result<(), String> {
        if !self.defines(name) {
            return Err(Self::not_in_file(name));
        }
        let menus = self.menus_table()?;
        let above = menus
            .remove(name)
            .and_then(|item| {
                item.as_table().and_then(|table| {
                    table
                        .decor()
                        .prefix()
                        .and_then(|prefix| prefix.as_str())
                        .map(str::to_owned)
                })
            })
            .unwrap_or_default();
        if menus.is_empty() {
            self.0.remove(MENUS);
            // The file's own comments are what is left of it.
            self.0.set_trailing(above.trim_start_matches('\n'));
        }
        Ok(())
    }

    /// Gives the menu `from` the name `to`, in each item that opens it.
    fn rename(&mut self, from: &str, to: &str) -> Result<(), String> {
        if to.trim().is_empty() {
            return Err("a menu needs a name".to_owned());
        }
        if !self.defines(from) {
            return Err(Self::not_in_file(from));
        }
        if self.defines(to) || Menus::built_in().contains_key(to) {
            return Err(format!("there is a menu `{to}` already"));
        }
        if let Some(opens) = self.0.get_mut(OPENS).and_then(Item::as_table_mut) {
            for (_, opened) in opens.iter_mut() {
                Self::retarget(opened.as_value_mut(), from, to);
            }
        }
        let menus = self.menus_table()?;
        if let Some(menu) = menus.remove(from) {
            menus.insert(to, menu);
        }
        for (_, menu) in menus.iter_mut() {
            let Some(items) = menu
                .as_table_like_mut()
                .and_then(|menu| menu.get_mut("items"))
            else {
                continue;
            };
            match items {
                Item::Value(Value::Array(array)) => {
                    for element in array.iter_mut() {
                        if let Value::InlineTable(item) = element {
                            Self::retarget(item.get_mut("submenu"), from, to);
                        }
                    }
                }
                Item::ArrayOfTables(tables) => {
                    for item in tables.iter_mut() {
                        Self::retarget(
                            item.get_mut("submenu").and_then(Item::as_value_mut),
                            from,
                            to,
                        );
                    }
                }
                Item::None | Item::Value(_) | Item::Table(_) => {}
            }
        }
        Ok(())
    }

    /// Makes `submenu`, if it names `from`, name `to`, keeping what is
    /// written beside it.
    fn retarget(submenu: Option<&mut Value>, from: &str, to: &str) {
        let Some(submenu) = submenu.filter(|value| value.as_str() == Some(from)) else {
            return;
        };
        let decor = submenu.decor().clone();
        *submenu = Value::from(to);
        *submenu.decor_mut() = decor;
    }
}

#[cfg(test)]
mod tests {
    use rstest::rstest;
    use serde_json::json;

    use super::*;

    /// A small file with comments.
    const FILE: &str = "# Mine.\n\n# The launcher.\n[menu.root]\ntitle = \"vaht\"\nitems = [\n    \
                        { label = \"kitty\", command = \"exec kitty\" }, # terminal\n    \
                        { label = \"More\", submenu = \"more\" },\n]\n\n[menu.more]\n\
                        items = [{ label = \"xterm\", command = \"exec xterm\" }]\n";

    /// Returns `file` with `edits` made.
    fn edited(file: &str, edits: &[MenuEdit]) -> Result<String, String> {
        let mut document = MenusDocument::parse(file).expect("the test's TOML is well-formed");
        for edit in edits {
            document.apply(edit)?;
        }
        Ok(document.document().to_string())
    }

    fn set(menu: &str, title: Option<&str>, items: Vec<serde_json::Value>) -> MenuEdit {
        MenuEdit::Set {
            menu: menu.to_owned(),
            title: title.map(str::to_owned),
            items,
        }
    }

    #[test]
    fn an_item_that_stays_keeps_what_is_written_beside_it() {
        let items = vec![
            json!({ "label": "kitty", "command": "exec kitty" }),
            json!({ "label": "More", "submenu": "more" }),
            json!({ "separator": true }),
        ];
        let written = edited(FILE, &[set("root", Some("vaht"), items)])
            .expect("the test's edits suit the document");
        assert_eq!(
            written,
            FILE.replace(
                "{ label = \"More\", submenu = \"more\" },\n]",
                "{ label = \"More\", submenu = \"more\" },\n    { separator = true },\n]"
            )
        );
    }

    #[test]
    fn a_new_menu_goes_at_the_end_a_line_to_an_item() {
        let items = vec![json!({ "command": "exec foot", "label": "foot", "icon": "foot" })];
        let written = edited("# None yet.\n", &[set("games", None, items)])
            .expect("the test's edits suit the document");
        assert_eq!(
            written,
            "# None yet.\n\n[menu.games]\n\
             items = [\n    { label = \"foot\", command = \"exec foot\", icon = \"foot\" },\n]\n"
        );
        let removed = edited(
            &written,
            &[MenuEdit::Remove {
                menu: "games".to_owned(),
            }],
        )
        .expect("the test's edits suit the document");
        assert_eq!(removed, "# None yet.\n\n");
    }

    #[test]
    fn a_title_is_added_changed_and_taken_away() {
        let titled = edited(FILE, &[set("more", Some("More"), vec![])])
            .expect("the test's edits suit the document");
        assert!(
            titled.contains("[menu.more]\ntitle = \"More\"\nitems = []\n"),
            "{titled}"
        );
        let bare = edited(&titled, &[set("more", None, vec![])])
            .expect("the test's edits suit the document");
        assert!(!bare.contains("title = \"More\""), "{bare}");
    }

    #[test]
    fn a_renamed_menu_is_named_so_by_every_item_that_opens_it() {
        let written = edited(
            FILE,
            &[MenuEdit::Rename {
                from: "more".to_owned(),
                to: "extras".to_owned(),
            }],
        )
        .expect("the test's edits suit the document");
        assert_eq!(written, FILE.replace("more", "extras"));
        assert!(
            MenusDocument::parse(&written)
                .expect("the test's TOML is well-formed")
                .read()
                .is_ok()
        );
    }

    #[test]
    fn what_an_action_opens_is_written_changed_and_taken_away_keeping_the_comments() {
        let opens = |menu: Option<&str>| MenuEdit::Opens {
            action: vaht_ipc::MenuAction::Root,
            menu: menu.map(str::to_owned),
        };
        let written =
            edited(FILE, &[opens(Some("more"))]).expect("the test's edits suit the document");
        assert_eq!(written, format!("{FILE}\n[opens]\nroot = \"more\"\n"));
        let changed =
            edited(&written, &[opens(Some("root"))]).expect("the test's edits suit the document");
        assert_eq!(
            changed,
            written.replace("root = \"more\"", "root = \"root\"")
        );
        let gone = edited(&written, &[opens(None)]).expect("the test's edits suit the document");
        assert_eq!(gone, FILE);
        let alone = edited("# None yet.\n", &[opens(Some("more"))])
            .expect("the test's edits suit the document");
        assert_eq!(alone, "# None yet.\n\n[opens]\nroot = \"more\"\n");
    }

    #[test]
    fn renaming_a_menu_an_action_opens_follows_it() {
        let written = edited(
            FILE,
            &[
                MenuEdit::Opens {
                    action: vaht_ipc::MenuAction::Window,
                    menu: Some("more".to_owned()),
                },
                MenuEdit::Rename {
                    from: "more".to_owned(),
                    to: "extras".to_owned(),
                },
            ],
        )
        .expect("the test's edits suit the document");
        assert!(written.contains("window = \"extras\""), "{written}");
        assert!(
            MenusDocument::parse(&written)
                .expect("the test's TOML is well-formed")
                .read()
                .is_ok()
        );
    }

    #[test]
    fn restoring_the_built_in_menus_leaves_no_menu_in_the_file() {
        let written = edited(FILE, &[MenuEdit::RestoreBuiltIn {}])
            .expect("the test's edits suit the document");
        assert_eq!(written, "");
    }

    #[test]
    fn the_listings_are_in_the_order_the_file_writes_them() {
        let listings = MenusDocument::parse(FILE)
            .expect("the test's TOML is well-formed")
            .listings()
            .expect("the document the test edited is well-formed");
        let names: Vec<&str> = listings
            .iter()
            .map(|listing| listing.menu.as_str())
            .collect();
        assert_eq!(names, ["root", "more"]);
        assert_eq!(listings[0].title.as_deref(), Some("vaht"));
        assert_eq!(
            listings[0].items[1],
            json!({ "label": "More", "submenu": "more" })
        );
    }

    #[rstest]
    #[case::built_in(MenuEdit::Remove { menu: "window".to_owned() }, "built-in menu")]
    #[case::no_such_menu(MenuEdit::Remove { menu: "nope".to_owned() }, "no menu `nope`")]
    #[case::taken(
        MenuEdit::Rename { from: "more".to_owned(), to: "root".to_owned() },
        "`root` already"
    )]
    #[case::built_in_taken(
        MenuEdit::Rename { from: "more".to_owned(), to: "window".to_owned() },
        "`window` already"
    )]
    #[case::no_name(
        MenuEdit::Rename { from: "more".to_owned(), to: " ".to_owned() },
        "needs a name"
    )]
    #[case::not_an_item(set("root", None, vec![json!(3)]), "table of keys")]
    fn an_edit_that_cannot_be_made_says_why(#[case] edit: MenuEdit, #[case] expected: &str) {
        let error = edited(FILE, &[edit]).expect_err(expected);
        assert!(error.contains(expected), "{error}");
    }
}
