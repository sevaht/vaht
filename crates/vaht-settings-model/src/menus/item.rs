//! An item of a menu being added or changed.

use serde_json::{Map, Value};

use crate::bindings::CommandDraft;

/// The keys that say what an item is, apart from its label, icon and
/// `inline`.
const FORM_KEYS: [&str; 6] = [
    "command", "submenu", "toggle", "generate", "pipe", "builtin",
];

/// Puts `text` in `item` under `key`.
fn put(item: &mut Map<String, Value>, key: &str, text: &str) {
    item.insert(key.to_owned(), Value::from(text.trim()));
}

/// What an item is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ItemForm {
    /// Runs a command.
    Command,
    /// Opens another menu.
    Submenu,
    /// Toggles a state of the window the menu is for.
    Toggle,
    /// A list vaht makes.
    Generate,
    /// A menu a program prints each time it opens.
    Pipe,
    /// The items of a built-in menu, in place.
    Builtin,
    /// A line between items.
    Separator,
    /// Text that does nothing.
    Text,
    /// Any other form, as the file writes it.
    Other,
}

impl ItemForm {
    /// The forms to choose from for a new item.
    pub const CHOICES: [Self; 8] = [
        Self::Command,
        Self::Submenu,
        Self::Toggle,
        Self::Generate,
        Self::Pipe,
        Self::Builtin,
        Self::Separator,
        Self::Text,
    ];

    /// Returns what the form is called.
    #[must_use]
    pub const fn title(self) -> &'static str {
        match self {
            Self::Command => "Runs a command",
            Self::Submenu => "Opens a menu",
            Self::Toggle => "Toggles a window state",
            Self::Generate => "A list vaht makes",
            Self::Pipe => "A menu a program prints",
            Self::Builtin => "The items of a built-in menu",
            Self::Separator => "A line between items",
            Self::Text => "Text that does nothing",
            Self::Other => "Another form, as written",
        }
    }
}

/// What the user has typed and chosen for one item.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ItemDraft {
    /// What the item is.
    pub form: ItemForm,
    /// What the item says; empty where the form has a default.
    pub label: String,
    /// The icon beside it: an icon theme's name, or an image file; empty for
    /// the one its program has.
    pub icon: String,
    /// What it runs, for a command.
    pub command: CommandDraft,
    /// The name of the menu, state, list or built-in menu it names.
    pub name: String,
    /// The command line a pipe menu runs.
    pub pipe: String,
    /// Whether a list stands in the menu rather than in a submenu.
    pub is_inline: bool,
    /// The item as the file writes it, for another form.
    pub written: String,
}

impl ItemDraft {
    /// Returns a new item of `form`.
    #[must_use]
    pub fn new(form: ItemForm) -> Self {
        Self {
            form,
            label: String::new(),
            icon: String::new(),
            command: CommandDraft::default(),
            name: String::new(),
            pipe: String::new(),
            is_inline: false,
            written: String::new(),
        }
    }

    /// Returns this item as another form, keeping what the forms share.
    #[must_use]
    pub fn as_form(&self, form: ItemForm) -> Self {
        Self {
            label: self.label.clone(),
            icon: self.icon.clone(),
            command: self.command.clone(),
            name: self.name.clone(),
            pipe: self.pipe.clone(),
            ..Self::new(form)
        }
    }

    /// Returns the draft of the item `value`.
    #[must_use]
    pub fn of(value: &Value) -> Self {
        Self::read(value).unwrap_or_else(|| Self {
            written: Self::written(value),
            ..Self::new(ItemForm::Other)
        })
    }

    /// Returns the item `value` as fields, if it has a form that has them.
    fn read(value: &Value) -> Option<Self> {
        let item = value.as_object()?;
        let text = |key: &str| match item.get(key) {
            None => Some(String::new()),
            Some(Value::String(text)) => Some(text.clone()),
            Some(_) => None,
        };
        let known = item.keys().all(|key| {
            matches!(key.as_str(), "label" | "icon" | "inline" | "separator")
                || FORM_KEYS.contains(&key.as_str())
        });
        let forms: Vec<&str> = FORM_KEYS
            .into_iter()
            .filter(|key| item.contains_key(*key))
            .collect();
        let is_separator = item.get("separator") == Some(&Value::Bool(true));
        let is_inline = match item.get("inline") {
            None => false,
            Some(Value::Bool(flag)) => *flag,
            Some(_) => return None,
        };
        if !known || forms.len() > 1 || (is_separator && !forms.is_empty()) {
            return None;
        }
        let mut draft = Self::new(ItemForm::Text);
        draft.label = text("label")?;
        draft.icon = text("icon")?;
        draft.is_inline = is_inline;
        match forms.first().copied() {
            None if is_separator => draft.form = ItemForm::Separator,
            None if item.contains_key("separator") => return None,
            None => draft.form = ItemForm::Text,
            Some("command") => {
                draft.form = ItemForm::Command;
                draft.command = CommandDraft::of(item.get("command")?);
            }
            Some("submenu") => {
                draft.form = ItemForm::Submenu;
                draft.name = text("submenu")?;
            }
            Some("toggle") => {
                draft.form = ItemForm::Toggle;
                draft.name = text("toggle")?;
            }
            Some("generate") => {
                draft.form = ItemForm::Generate;
                draft.name = text("generate")?;
            }
            Some("pipe") => {
                draft.form = ItemForm::Pipe;
                draft.pipe = text("pipe")?;
            }
            Some("builtin") => {
                draft.form = ItemForm::Builtin;
                draft.name = text("builtin")?;
            }
            Some(_) => return None,
        }
        Some(draft)
    }

    /// Returns `value` as the file writes it, to be edited as text.
    fn written(value: &Value) -> String {
        toml::Value::try_from(value).map_or_else(
            |_unwritable| value.to_string(),
            |written| written.to_string(),
        )
    }

    /// Returns the item the fields say, as the file writes it.
    ///
    /// # Errors
    ///
    /// Returns what is wrong, for a person.
    pub fn value(&self) -> Result<Value, String> {
        let mut item = Map::new();
        let label = self.label.trim();
        match self.form {
            ItemForm::Other => return self.value_written(),
            ItemForm::Separator => {
                item.insert("separator".to_owned(), Value::Bool(true));
                return Ok(Value::Object(item));
            }
            ItemForm::Text => {
                if label.is_empty() {
                    return Err("say what the text is".to_owned());
                }
                put(&mut item, "label", label);
                return Ok(Value::Object(item));
            }
            ItemForm::Builtin => {
                put(
                    &mut item,
                    "builtin",
                    &Self::named(&self.name, "built-in menu")?,
                );
                return Ok(Value::Object(item));
            }
            ItemForm::Command | ItemForm::Submenu | ItemForm::Pipe => {
                if label.is_empty() {
                    return Err("give the item a label".to_owned());
                }
            }
            ItemForm::Toggle | ItemForm::Generate => {}
        }
        if !label.is_empty() {
            put(&mut item, "label", label);
        }
        match self.form {
            ItemForm::Command => {
                item.insert("command".to_owned(), self.command.value()?);
            }
            ItemForm::Submenu => put(&mut item, "submenu", &Self::named(&self.name, "menu")?),
            ItemForm::Toggle => put(&mut item, "toggle", &Self::named(&self.name, "state")?),
            ItemForm::Generate => {
                put(&mut item, "generate", &Self::named(&self.name, "list")?);
                if self.is_inline {
                    item.insert("inline".to_owned(), Value::Bool(true));
                }
            }
            ItemForm::Pipe => {
                let line = self.pipe.trim();
                if line.is_empty() {
                    return Err("say what program prints the menu".to_owned());
                }
                put(&mut item, "pipe", line);
            }
            ItemForm::Builtin | ItemForm::Separator | ItemForm::Text | ItemForm::Other => {}
        }
        let icon = self.icon.trim();
        if self.has_icon() && !icon.is_empty() {
            put(&mut item, "icon", icon);
        }
        Ok(Value::Object(item))
    }

    /// Returns `name` if it names something, else what to choose.
    fn named(name: &str, what: &str) -> Result<String, String> {
        let name = name.trim();
        if name.is_empty() {
            Err(format!("choose the {what}"))
        } else {
            Ok(name.to_owned())
        }
    }

    /// Returns the item the text says, for another form.
    fn value_written(&self) -> Result<Value, String> {
        let table: toml::Table = format!("item = {}", self.written)
            .parse()
            .map_err(|error: toml::de::Error| error.message().to_owned())?;
        let value = table
            .get("item")
            .ok_or_else(|| "say what the item is".to_owned())?;
        serde_json::to_value(value).map_err(|error| error.to_string())
    }

    /// Returns whether an item of this form may show an icon.
    #[must_use]
    pub const fn has_icon(&self) -> bool {
        matches!(
            self.form,
            ItemForm::Command | ItemForm::Submenu | ItemForm::Pipe | ItemForm::Generate
        )
    }

    /// Returns the item in a line, for a list.
    #[must_use]
    pub fn summary(&self) -> String {
        let label = self.label.trim();
        let called = |what: String| {
            if label.is_empty() {
                what
            } else {
                format!("{label}: {what}")
            }
        };
        match self.form {
            ItemForm::Command => called(self.command.summary()),
            ItemForm::Submenu => called(format!("opens the menu {}", self.name)),
            ItemForm::Toggle => called(format!("toggles {}", self.name)),
            ItemForm::Generate => called(format!(
                "the list {}{}",
                self.name,
                if self.is_inline { ", in place" } else { "" }
            )),
            ItemForm::Pipe => called(format!("the menu {} prints", self.pipe)),
            ItemForm::Builtin => format!("the items of the built-in menu {}", self.name),
            ItemForm::Separator => "(a line)".to_owned(),
            ItemForm::Text => format!("{label} (text)"),
            ItemForm::Other => self.written.lines().next().unwrap_or_default().to_owned(),
        }
    }
}

#[cfg(test)]
mod tests {
    use rstest::rstest;
    use serde_json::json;

    use super::*;

    #[rstest]
    #[case::command(json!({ "label": "kitty", "command": "exec kitty" }), ItemForm::Command)]
    #[case::command_with_icon(
        json!({ "label": "kitty", "command": "exec kitty", "icon": "kitty" }),
        ItemForm::Command
    )]
    #[case::steps(json!({ "label": "x", "command": ["raise", "focus"] }), ItemForm::Command)]
    #[case::submenu(json!({ "label": "Misc", "submenu": "misc" }), ItemForm::Submenu)]
    #[case::toggle(json!({ "toggle": "shade" }), ItemForm::Toggle)]
    #[case::toggle_labeled(json!({ "label": "Roll up", "toggle": "shade" }), ItemForm::Toggle)]
    #[case::generate(json!({ "generate": "window-list" }), ItemForm::Generate)]
    #[case::inline(
        json!({ "generate": "workspaces", "inline": true }),
        ItemForm::Generate
    )]
    #[case::pipe(json!({ "label": "Recent", "pipe": "~/bin/recent" }), ItemForm::Pipe)]
    #[case::builtin(json!({ "builtin": "window" }), ItemForm::Builtin)]
    #[case::separator(json!({ "separator": true }), ItemForm::Separator)]
    #[case::text(json!({ "label": "Heading" }), ItemForm::Text)]
    fn an_item_reads_into_fields_and_back(#[case] value: Value, #[case] form: ItemForm) {
        let draft = ItemDraft::of(&value);
        assert_eq!(draft.form, form);
        assert_eq!(draft.value(), Ok(value));
    }

    #[test]
    fn an_item_with_two_forms_is_edited_as_its_text() {
        let value = json!({ "label": "x", "command": "close", "submenu": "y" });
        let draft = ItemDraft::of(&value);
        assert_eq!(draft.form, ItemForm::Other);
        assert_eq!(draft.value(), Ok(value));
    }

    #[test]
    fn changing_the_form_keeps_the_label_and_icon() {
        let mut draft = ItemDraft::of(&json!({ "label": "Misc", "submenu": "misc", "icon": "x" }));
        draft.name.clear();
        let changed = draft.as_form(ItemForm::Pipe);
        assert_eq!(
            (changed.label.as_str(), changed.icon.as_str()),
            ("Misc", "x")
        );
        assert_eq!(changed.form, ItemForm::Pipe);
    }

    #[rstest]
    #[case::no_command(ItemDraft::new(ItemForm::Command), "label")]
    #[case::no_submenu(
        ItemDraft { label: "x".to_owned(), ..ItemDraft::new(ItemForm::Submenu) },
        "choose the menu"
    )]
    #[case::no_state(ItemDraft::new(ItemForm::Toggle), "choose the state")]
    #[case::no_list(ItemDraft::new(ItemForm::Generate), "choose the list")]
    #[case::no_pipe(
        ItemDraft { label: "x".to_owned(), ..ItemDraft::new(ItemForm::Pipe) },
        "program"
    )]
    #[case::no_text(ItemDraft::new(ItemForm::Text), "say what the text is")]
    #[case::bad_written(
        ItemDraft { written: "{".to_owned(), ..ItemDraft::new(ItemForm::Other) },
        ""
    )]
    fn fields_that_say_no_item_are_explained(#[case] draft: ItemDraft, #[case] expected: &str) {
        let error = draft.value().expect_err("no item");
        assert!(error.contains(expected), "{error}");
    }

    #[test]
    fn an_item_that_shows_no_icon_leaves_it_out() {
        let draft = ItemDraft {
            icon: "x".to_owned(),
            ..ItemDraft::new(ItemForm::Separator)
        };
        assert_eq!(draft.value(), Ok(json!({ "separator": true })));
    }
}
