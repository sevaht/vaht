//! The taskbar buttons of the user's own (02 §3.2), as the Interface tab of the
//! Output settings window edits them.
//!
//! Each a label, an icon or both, and a command for each mouse button and the
//! wheel.
//!
//! A button is defined once for every output (`taskbar.buttons.<name>`); the
//! `button:<name>` item of the taskbar's widgets says where it is shown.

use std::collections::BTreeMap;

use serde_json::{Map, Value, json};
use vaht_ipc::{ConfigEdit, ConfigPath};

use crate::bindings::CommandDraft;

/// A mouse button or wheel direction a click may be given.
#[derive(Debug, Clone, Copy)]
struct ClickKind {
    /// The key the settings name it by.
    key: &'static str,
    /// What the window calls it.
    title: &'static str,
}

/// The mouse buttons and wheel directions a click may be given, in the order
/// the window shows them.
const CLICKS: [ClickKind; 7] = [
    ClickKind {
        key: "Left",
        title: "Left button",
    },
    ClickKind {
        key: "Middle",
        title: "Middle button",
    },
    ClickKind {
        key: "Right",
        title: "Right button",
    },
    ClickKind {
        key: "Back",
        title: "Back button",
    },
    ClickKind {
        key: "Forward",
        title: "Forward button",
    },
    ClickKind {
        key: "ScrollUp",
        title: "Wheel up",
    },
    ClickKind {
        key: "ScrollDown",
        title: "Wheel down",
    },
];

/// The widgets key a button is listed under, as the item `button:<name>`.
const WIDGET_PREFIX: &str = "button:";

/// What one mouse button or wheel direction does.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClickDraft {
    /// The key the settings name it by: `Left`.
    pub key: &'static str,
    /// What it is called: `Left button`.
    pub title: &'static str,
    /// What it does; no command if every line is empty.
    pub command: CommandDraft,
}

impl ClickDraft {
    /// Returns the command if it says one.
    fn command(&self) -> Result<Option<Value>, String> {
        if self.is_unset() {
            return Ok(None);
        }
        self.command.value().map(Some)
    }

    /// Returns whether it does nothing.
    #[must_use]
    pub fn is_unset(&self) -> bool {
        matches!(&self.command, CommandDraft::Steps { steps, .. }
            if steps.iter().all(|step| step.trim().is_empty()))
    }
}

/// What the user has typed and chosen for one button.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ButtonDraft {
    /// The name it has; none for a new one.
    pub original: Option<String>,
    /// The name it is to have.
    pub name: String,
    /// The text on it.
    pub label: String,
    /// The icon on it: an icon theme's name, or an image file.
    pub icon: String,
    /// What each mouse button and the wheel do.
    pub clicks: Vec<ClickDraft>,
    /// Whether it is among the taskbar's widgets in the interface variant
    /// edited.
    pub is_shown: bool,
    /// Whether vaht describes a button of this name itself, which the
    /// settings' own replaces.
    ///
    /// It keeps its name, and is put back rather than removed.
    pub is_built_in: bool,
}

impl Default for ButtonDraft {
    fn default() -> Self {
        Self {
            original: None,
            name: String::new(),
            label: String::new(),
            icon: String::new(),
            clicks: CLICKS
                .map(|kind| ClickDraft {
                    key: kind.key,
                    title: kind.title,
                    command: CommandDraft::default(),
                })
                .to_vec(),
            is_shown: true,
            is_built_in: false,
        }
    }
}

impl ButtonDraft {
    /// Returns the draft of the button `name`, which the settings say as
    /// `value`, as one the widgets do not list.
    #[must_use]
    pub fn of(name: &str, value: &Value) -> Self {
        let text = |key: &str| {
            value
                .get(key)
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_owned()
        };
        let mut draft = Self {
            original: Some(name.to_owned()),
            name: name.to_owned(),
            label: text("label"),
            icon: text("icon"),
            ..Self::default()
        };
        if let Some(clicks) = value.get("clicks").and_then(Value::as_object) {
            for click in &mut draft.clicks {
                if let Some(command) = clicks.get(click.key) {
                    click.command = CommandDraft::of(command);
                }
            }
        }
        draft
    }

    /// Returns what a button of this name is listed as among the widgets.
    #[must_use]
    pub fn widget_of(name: &str) -> String {
        format!("{WIDGET_PREFIX}{name}")
    }

    /// Returns the button as the settings write it.
    ///
    /// # Errors
    ///
    /// Returns what is wrong, for a person.
    pub fn value(&self) -> Result<Value, String> {
        let (label, icon) = (self.label.trim(), self.icon.trim());
        if label.is_empty() && icon.is_empty() {
            return Err("give the button a label or an icon".to_owned());
        }
        let mut button = Map::new();
        if !label.is_empty() {
            button.insert("label".to_owned(), Value::from(label));
        }
        if !icon.is_empty() {
            button.insert("icon".to_owned(), Value::from(icon));
        }
        let mut clicks = Map::new();
        for click in &self.clicks {
            let command = click
                .command()
                .map_err(|message| format!("{}: {message}", click.title))?;
            if let Some(command) = command {
                clicks.insert(click.key.to_owned(), command);
            }
        }
        if clicks.is_empty() {
            return Err("say what at least one mouse button does".to_owned());
        }
        button.insert("clicks".to_owned(), Value::Object(clicks));
        Ok(Value::Object(button))
    }

    /// Returns whether `name` can be a button's.
    ///
    /// It is a word of letters, digits, `-` and `_`, which a settings key and
    /// a widget item can hold.
    #[must_use]
    pub fn is_name(name: &str) -> bool {
        !name.is_empty()
            && name
                .chars()
                .all(|letter| letter.is_alphanumeric() || letter == '-' || letter == '_')
    }

    /// Returns the edits that make the button what the fields say, among the
    /// buttons `existing`.
    ///
    /// `widgets` is what the variant edited lists now, and the answer says what
    /// it is to list, if that is a change.
    ///
    /// # Errors
    ///
    /// Returns what is wrong, for a person.
    pub fn edits(
        &self,
        existing: &BTreeMap<String, Value>,
        widgets: &[String],
    ) -> Result<ButtonEdits, String> {
        let name = self.name.trim();
        if !Self::is_name(name) {
            return Err("name the button with letters, digits, - and _".to_owned());
        }
        let renames = self.original.as_deref().is_some_and(|old| old != name);
        if renames && self.is_built_in {
            return Err("the button vaht describes keeps its name".to_owned());
        }
        if existing.contains_key(name) && (self.original.is_none() || renames) {
            return Err(format!("there is a button called `{name}` already"));
        }
        let value = self.value()?;
        let mut settings = Vec::new();
        if let (true, Some(old)) = (renames, &self.original) {
            settings.push(ConfigEdit::Unset {
                path: Self::path(old)?,
            });
        }
        settings.push(ConfigEdit::Set {
            path: Self::path(name)?,
            value,
        });
        let old_widget = self.original.as_deref().map(Self::widget_of);
        let widget = Self::widget_of(name);
        let is_this = |item: &String| *item == widget || Some(item) == old_widget.as_ref();
        // First unless it has a place: a button put on the taskbar leads it.
        let place = widgets.iter().position(is_this).unwrap_or_default();
        let mut new: Vec<String> = widgets
            .iter()
            .filter(|item| !is_this(item))
            .cloned()
            .collect();
        if self.is_shown {
            new.insert(place.min(new.len()), widget);
        }
        Ok(ButtonEdits {
            settings,
            widgets: (new != widgets).then_some(new),
        })
    }

    /// Returns the edit that puts the button `name` back to how vaht describes
    /// it.
    ///
    /// The settings' own is left out.
    ///
    /// # Errors
    ///
    /// Returns what is wrong, for a person.
    pub fn put_back(name: &str) -> Result<ButtonEdits, String> {
        Ok(ButtonEdits {
            settings: vec![ConfigEdit::Unset {
                path: Self::path(name)?,
            }],
            widgets: None,
        })
    }

    /// Returns the edits that take the button `name` away, and the widgets
    /// list without it if the list changes.
    ///
    /// # Errors
    ///
    /// Returns what is wrong, for a person.
    pub fn removal(name: &str, widgets: &[String]) -> Result<ButtonEdits, String> {
        let widget = Self::widget_of(name);
        let new: Vec<String> = widgets
            .iter()
            .filter(|item| **item != widget)
            .cloned()
            .collect();
        Ok(ButtonEdits {
            settings: vec![ConfigEdit::Unset {
                path: Self::path(name)?,
            }],
            widgets: (new.len() != widgets.len()).then_some(new),
        })
    }

    /// Returns `widgets`, which a variant not edited lists, once the button
    /// `name` is called `renamed`, or is gone; none if they do not list it.
    #[must_use]
    pub fn relisted(widgets: &[String], name: &str, renamed: Option<&str>) -> Option<Vec<String>> {
        let widget = Self::widget_of(name);
        widgets.contains(&widget).then(|| {
            widgets
                .iter()
                .filter_map(|item| {
                    if *item == widget {
                        renamed.map(Self::widget_of)
                    } else {
                        Some(item.clone())
                    }
                })
                .collect()
        })
    }

    /// Returns the path of the button `name`.
    fn path(name: &str) -> Result<ConfigPath, String> {
        ConfigPath::from_parts(vec![
            "taskbar".to_owned(),
            "buttons".to_owned(),
            name.to_owned(),
        ])
        .ok_or_else(|| format!("`{name}` is no name for a button"))
    }
}

/// The title the settings' schema gives the widget that names a button.
const BUTTON_WIDGET_TITLE: &str = "A button of your own";

/// Offers a widget for each of `names` wherever `schema` offers one naming the
/// user's button.
///
/// The one way of writing such a widget is replaced with a way for each name,
/// or with none.
///
/// A widget naming a button that is not described is refused, so only the
/// buttons there are are offered.
pub fn offer_buttons(schema: &mut Value, names: &[&str]) {
    match schema {
        Value::Object(members) => {
            if let Some(Value::Array(ways)) = members.get_mut("oneOf")
                && let Some(at) = ways.iter().position(|way| {
                    way.get("title").and_then(Value::as_str) == Some(BUTTON_WIDGET_TITLE)
                })
            {
                ways.remove(at);
                for (offset, name) in names.iter().enumerate() {
                    ways.insert(
                        at + offset,
                        json!({
                            "const": ButtonDraft::widget_of(name),
                            "title": format!("button {name}"),
                            "description": format!("The button `{name}` of your own."),
                        }),
                    );
                }
            }
            for member in members.values_mut() {
                offer_buttons(member, names);
            }
        }
        Value::Array(members) => {
            for member in members {
                offer_buttons(member, names);
            }
        }
        Value::Null | Value::Bool(_) | Value::Number(_) | Value::String(_) => {}
    }
}

/// The edits that change a button.
#[derive(Debug, Clone, PartialEq)]
pub struct ButtonEdits {
    /// The edits of the buttons, which come first.
    pub settings: Vec<ConfigEdit>,
    /// The taskbar's widgets as they are to be, if they change.
    pub widgets: Option<Vec<String>>,
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn only_the_buttons_there_are_are_offered_as_widgets() {
        let schema = json!({ "type": "object", "properties": { "widgets": {
            "type": "array", "items": { "$ref": "#/$defs/TaskbarWidget" } } },
            "$defs": { "TaskbarWidget": { "oneOf": [
            { "const": "clock" },
            { "type": "string", "title": "A button of your own", "default": "button:menu" },
        ] } } });
        let mut none = schema.clone();
        offer_buttons(&mut none, &[]);
        assert_eq!(
            none["$defs"]["TaskbarWidget"]["oneOf"],
            json!([{ "const": "clock" }])
        );
        let mut two = schema;
        offer_buttons(&mut two, &["menu", "start"]);
        let ways = two["$defs"]["TaskbarWidget"]["oneOf"]
            .as_array()
            .expect("the schema lists the ways");
        assert_eq!(ways.len(), 3);
        assert_eq!(ways[1]["const"], "button:menu");
        assert_eq!(ways[2]["const"], "button:start");
        assert!(crate::Form::from_schema(&two).is_ok());
    }

    fn menu_button() -> Value {
        json!({ "label": "Menu", "clicks": { "Left": "root-menu", "Right": ["raise", "focus"] } })
    }

    fn widgets() -> Vec<String> {
        ["workspace-name", "clock"].map(str::to_owned).to_vec()
    }

    #[test]
    fn a_button_reads_into_fields_and_back() {
        let draft = ButtonDraft::of("menu", &menu_button());
        assert_eq!(draft.label, "Menu");
        assert_eq!(draft.value(), Ok(menu_button()));
    }

    #[test]
    fn a_new_button_is_set_and_put_first_among_the_widgets() {
        let mut draft = ButtonDraft {
            name: "menu".to_owned(),
            label: "Menu".to_owned(),
            ..ButtonDraft::default()
        };
        draft.clicks[0].command = CommandDraft::of(&json!("root-menu"));
        let edits = draft
            .edits(&BTreeMap::new(), &widgets())
            .expect("the test's draft is complete");
        assert_eq!(
            edits.settings,
            [ConfigEdit::Set {
                path: ConfigPath::parse("taskbar.buttons.menu")
                    .expect("the test's key is well-formed"),
                value: json!({ "label": "Menu", "clicks": { "Left": "root-menu" } }),
            }]
        );
        assert_eq!(
            edits.widgets,
            Some(
                ["button:menu", "workspace-name", "clock"]
                    .map(str::to_owned)
                    .to_vec()
            )
        );
    }

    #[test]
    fn a_renamed_button_is_unset_under_the_old_name_and_listed_under_the_new() {
        let mut draft = ButtonDraft::of("menu", &menu_button());
        draft.is_shown = true;
        draft.name = "start".to_owned();
        let existing = BTreeMap::from([("menu".to_owned(), menu_button())]);
        let listed = ["button:menu", "clock"].map(str::to_owned).to_vec();
        let edits = draft
            .edits(&existing, &listed)
            .expect("the test's draft is complete");
        assert_eq!(edits.settings.len(), 2);
        assert!(matches!(&edits.settings[0], ConfigEdit::Unset { .. }));
        assert_eq!(
            edits.widgets,
            Some(["button:start", "clock"].map(str::to_owned).to_vec())
        );
    }

    #[test]
    fn the_button_vaht_describes_keeps_its_name_and_is_put_back_by_one_unset() {
        let mut draft = ButtonDraft::of("menu", &menu_button());
        draft.is_shown = true;
        draft.is_built_in = true;
        draft.name = "start".to_owned();
        let existing = BTreeMap::from([("menu".to_owned(), menu_button())]);
        let error = draft.edits(&existing, &[]).expect_err("a rename");
        assert!(error.contains("keeps its name"), "{error}");
        let edits = ButtonDraft::put_back("menu").expect("the button is one that can be put back");
        assert!(matches!(
            edits.settings.as_slice(),
            [ConfigEdit::Unset { .. }]
        ));
        assert_eq!(edits.widgets, None, "it stays where the taskbar lists it");
    }

    #[test]
    fn a_button_left_as_it_is_keeps_its_place_among_the_widgets() {
        let mut draft = ButtonDraft::of("menu", &menu_button());
        draft.is_shown = true;
        let existing = BTreeMap::from([("menu".to_owned(), menu_button())]);
        let listed = ["clock", "button:menu"].map(str::to_owned).to_vec();
        assert_eq!(
            draft
                .edits(&existing, &listed)
                .expect("the test's draft is complete")
                .widgets,
            None
        );
    }

    #[test]
    fn a_button_taken_away_is_taken_off_the_taskbar() {
        let listed = ["button:menu", "clock"].map(str::to_owned).to_vec();
        let edits =
            ButtonDraft::removal("menu", &listed).expect("the test lists the button it removes");
        assert_eq!(edits.widgets, Some(vec!["clock".to_owned()]));
        assert!(matches!(&edits.settings[..], [ConfigEdit::Unset { .. }]));
    }

    #[test]
    fn other_lists_of_a_button_have_its_new_name_in_its_place_or_lose_it() {
        let listed = ["clock", "button:menu"].map(str::to_owned);
        assert_eq!(
            ButtonDraft::relisted(&listed, "menu", Some("start")),
            Some(["clock", "button:start"].map(str::to_owned).to_vec())
        );
        assert_eq!(
            ButtonDraft::relisted(&listed, "menu", None),
            Some(vec!["clock".to_owned()])
        );
        assert_eq!(ButtonDraft::relisted(&listed, "games", None), None);
    }

    #[test]
    fn a_button_that_cannot_work_is_explained() {
        let named = |name: &str| ButtonDraft {
            name: name.to_owned(),
            label: "x".to_owned(),
            ..ButtonDraft::default()
        };
        let none = BTreeMap::new();
        assert!(
            named("a b")
                .edits(&none, &[])
                .expect_err("a name")
                .contains("letters")
        );
        assert!(
            named("ok")
                .edits(&none, &[])
                .expect_err("no click")
                .contains("mouse button")
        );
        let mut faceless = named("ok");
        faceless.label.clear();
        assert!(
            faceless
                .edits(&none, &[])
                .expect_err("no face")
                .contains("label or an icon")
        );
        let taken = BTreeMap::from([("ok".to_owned(), menu_button())]);
        assert!(
            named("ok")
                .edits(&taken, &[])
                .expect_err("taken")
                .contains("already")
        );
    }
}
