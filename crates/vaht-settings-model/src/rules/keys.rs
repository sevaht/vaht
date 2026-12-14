//! The keys a rule can set, and the fields each is edited in.

use serde_json::{Map, Value, json};

/// Which part of the editor a key is under.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KeyGroup {
    /// Where the window opens.
    Placement,
    /// What state it opens in.
    State,
    /// How it looks.
    Look,
    /// How vaht treats it.
    Behavior,
}

impl KeyGroup {
    /// Every group, in the order shown.
    pub const ALL: [Self; 4] = [Self::Placement, Self::State, Self::Look, Self::Behavior];

    /// Returns the group's heading.
    #[must_use]
    pub const fn title(self) -> &'static str {
        match self {
            Self::Placement => "Placement",
            Self::State => "State",
            Self::Look => "Frame and look",
            Self::Behavior => "Behavior",
        }
    }
}

/// What a key's value is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FieldKind {
    /// Yes or no.
    Flag,
    /// One of these words.
    Choice(&'static [&'static str]),
    /// A workspace's number.
    Number,
    /// An output's number or connector name.
    Output,
    /// Maximized, fullscreen or a tile.
    Placement,
    /// An anchor and an offset.
    Position,
    /// A width and a height.
    Size,
    /// Opacity focused and unfocused.
    Alpha,
}

/// One key of a rule.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct KeySpec {
    /// Its name in `rules.toml`.
    pub key: &'static str,
    /// Its name in the window.
    pub title: &'static str,
    /// What setting it does.
    pub explanation: &'static str,
    /// Where the editor has it.
    pub group: KeyGroup,
    /// What its value is.
    pub kind: FieldKind,
}

/// Returns a [`KeySpec`].
const fn key(
    group: KeyGroup,
    key: &'static str,
    title: &'static str,
    kind: FieldKind,
    explanation: &'static str,
) -> KeySpec {
    KeySpec {
        key,
        title,
        explanation,
        group,
        kind,
    }
}

/// The layers, top first.
const LAYERS: &[&str] = &["above-dock", "dock", "top", "normal", "bottom", "desktop"];

/// Every key, in the order the editor shows them.
pub const KEYS: &[KeySpec] = {
    use FieldKind::{Alpha, Choice, Flag, Number, Output, Placement, Position, Size};
    use KeyGroup::{Behavior, Look, State};
    const PLACE: KeyGroup = KeyGroup::Placement;
    &[
        key(
            PLACE,
            "workspace",
            "Workspace",
            Number,
            "The workspace it opens on.",
        ),
        key(
            PLACE,
            "output",
            "Output",
            Output,
            "A number, from 1 left to right, or a name such as DP-1.",
        ),
        key(
            PLACE,
            "layer",
            "Layer",
            Choice(LAYERS),
            "What it stays above and below.",
        ),
        key(
            PLACE,
            "placement",
            "Placement",
            Placement,
            "Maximized, fullscreen or tiled.",
        ),
        key(
            PLACE,
            "position",
            "Position",
            Position,
            "Where its frame goes.",
        ),
        key(PLACE, "size", "Size", Size, "Its frame's size, in pixels."),
        key(
            State,
            "minimized",
            "Minimized",
            Flag,
            "Whether it opens minimized.",
        ),
        key(
            State,
            "sticky",
            "Sticky",
            Flag,
            "Whether it shows on every workspace.",
        ),
        key(
            State,
            "shaded",
            "Shaded",
            Flag,
            "Whether it opens rolled up into its titlebar.",
        ),
        key(
            Look,
            "frame",
            "Frame",
            Choice(&["full", "none"]),
            "Whether vaht frames it.",
        ),
        key(
            Look,
            "alpha",
            "Opacity",
            Alpha,
            "0 to 255, focused and unfocused.",
        ),
        key(
            Look,
            "pseudo_transparent",
            "Pseudo-transparent",
            Flag,
            "Only the wallpaper shows through it, not the windows below.",
        ),
        key(
            Look,
            "blur",
            "Blur",
            Flag,
            "Whether what is behind it is blurred where it asks.",
        ),
        key(
            Behavior,
            "focus_stealing",
            "Focus stealing",
            Choice(&["allow", "deny", "default"]),
            "Whether it may come forward when its program asks.",
        ),
        key(
            Behavior,
            "hidden_from_window_list",
            "Off the taskbar",
            Flag,
            "The taskbar leaves it out.",
        ),
        key(
            Behavior,
            "hidden_from_cycling",
            "Skipped when cycling",
            Flag,
            "Window cycling skips it.",
        ),
        key(
            Behavior,
            "ignore_size_hints",
            "Ignore size limits",
            Flag,
            "Resizing by hand ignores the sizes its program accepts.",
        ),
        key(
            Behavior,
            "refuse_maximize",
            "Refuse maximizing",
            Flag,
            "Its program's asking to maximize is refused.",
        ),
        key(
            Behavior,
            "refuse_fullscreen",
            "Refuse fullscreen",
            Flag,
            "Its program's asking to be fullscreen is refused.",
        ),
    ]
};

/// A key's value, as its fields hold it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Field {
    /// Yes or no.
    Flag(bool),
    /// A word of the key's choices.
    Choice(String),
    /// A number or a name, as typed.
    Text(String),
    /// How it is placed: one of [`Field::PLACEMENTS`], and a tile's four
    /// numbers.
    Placement {
        /// Which way.
        way: String,
        /// `x y width height`, in thousandths; used for `tile`.
        cell: String,
    },
    /// Where the frame goes.
    Position {
        /// One of [`Field::ANCHORS`].
        anchor: String,
        /// How far right or left of it.
        x: String,
        /// How far down or up.
        y: String,
    },
    /// Two numbers: a width and a height, or the opacities.
    Pair(String, String),
}

impl Field {
    /// The ways a window can be placed.
    pub const PLACEMENTS: [&str; 5] = [
        "maximized",
        "maximized horizontal",
        "maximized vertical",
        "fullscreen",
        Self::TILE,
    ];

    /// The points a position is measured from.
    pub const ANCHORS: [&str; 9] = [
        "top-left",
        "top",
        "top-right",
        "left",
        "center",
        "right",
        "bottom-left",
        "bottom",
        "bottom-right",
    ];

    /// The placement that takes a cell.
    pub const TILE: &str = "tile";

    /// Returns what a key of `kind` starts as when it is first set.
    #[must_use]
    pub fn new(kind: FieldKind) -> Self {
        let text = |text: &str| text.to_owned();
        match kind {
            FieldKind::Flag => Self::Flag(true),
            FieldKind::Choice(choices) => {
                Self::Choice(text(choices.first().copied().unwrap_or_default()))
            }
            FieldKind::Number | FieldKind::Output => Self::Text(text("1")),
            FieldKind::Placement => Self::Placement {
                way: text(Self::PLACEMENTS[0]),
                cell: text("0 0 500 1000"),
            },
            FieldKind::Position => Self::Position {
                anchor: text("center"),
                x: text("0"),
                y: text("0"),
            },
            FieldKind::Size => Self::Pair(text("800"), text("600")),
            FieldKind::Alpha => Self::Pair(text("255"), text("255")),
        }
    }

    /// Returns the fields for `value`, a key of `kind`.
    #[must_use]
    pub fn of(kind: FieldKind, value: &Value) -> Self {
        let text = |value: &Value| {
            value
                .as_str()
                .map_or_else(|| value.to_string(), str::to_owned)
        };
        let item = |value: &Value, at: usize| value.get(at).map_or_else(String::new, text);
        match kind {
            FieldKind::Flag => Self::Flag(value.as_bool().unwrap_or_default()),
            FieldKind::Choice(_) => Self::Choice(text(value)),
            FieldKind::Number | FieldKind::Output => Self::Text(text(value)),
            FieldKind::Placement => {
                let written = text(value);
                match written.strip_prefix(Self::TILE) {
                    Some(cell) => Self::Placement {
                        way: Self::TILE.to_owned(),
                        cell: cell.trim().to_owned(),
                    },
                    None => Self::Placement {
                        way: written,
                        cell: "0 0 500 1000".to_owned(),
                    },
                }
            }
            FieldKind::Position => {
                let offset = value
                    .get("offset")
                    .cloned()
                    .unwrap_or_else(|| json!([0, 0]));
                Self::Position {
                    anchor: value.get("anchor").map_or_else(String::new, text),
                    x: item(&offset, 0),
                    y: item(&offset, 1),
                }
            }
            FieldKind::Size => Self::Pair(item(value, 0), item(value, 1)),
            FieldKind::Alpha => {
                if value.is_array() {
                    Self::Pair(item(value, 0), item(value, 1))
                } else {
                    Self::Pair(text(value), text(value))
                }
            }
        }
    }

    /// Returns the value of a key of `kind` the fields say.
    ///
    /// # Errors
    ///
    /// Returns what is not a number where one is needed. What the number may
    /// be is vaht's to check.
    pub fn value(&self, kind: FieldKind) -> Result<Value, String> {
        let number = |text: &str| {
            text.trim()
                .parse::<i64>()
                .map_err(|_not_a_number| format!("`{text}` is not a whole number"))
        };
        Ok(match self {
            Self::Flag(is_set) => Value::Bool(*is_set),
            Self::Choice(word) => Value::from(word.as_str()),
            Self::Text(text) => match (kind, number(text)) {
                (FieldKind::Output, Err(_)) => Value::from(text.trim()),
                (_, number) => Value::from(number?),
            },
            Self::Placement { way, cell } => {
                if way == Self::TILE {
                    Value::from(format!("{way} {}", cell.trim()))
                } else {
                    Value::from(way.as_str())
                }
            }
            Self::Position { anchor, x, y } => Value::Object(Map::from_iter([
                ("anchor".to_owned(), Value::from(anchor.as_str())),
                ("offset".to_owned(), json!([number(x)?, number(y)?])),
            ])),
            Self::Pair(first, second) => {
                let (first, second) = (number(first)?, number(second)?);
                if kind == FieldKind::Alpha && first == second {
                    Value::from(first)
                } else {
                    json!([first, second])
                }
            }
        })
    }

    /// Returns the value in a few words, for a list.
    #[must_use]
    pub fn summary(&self) -> String {
        match self {
            Self::Flag(true) => "yes".to_owned(),
            Self::Flag(false) => "no".to_owned(),
            Self::Choice(word) | Self::Text(word) => word.clone(),
            Self::Placement { way, cell } => {
                if way == Self::TILE {
                    format!("{way} {cell}")
                } else {
                    way.clone()
                }
            }
            Self::Position { anchor, x, y } => format!("{anchor} {x},{y}"),
            Self::Pair(first, second) => format!("{first}×{second}"),
        }
    }
}

#[cfg(test)]
mod tests {
    use rstest::rstest;

    use super::*;

    #[rstest]
    #[case::flag(FieldKind::Flag, json!(false))]
    #[case::number(FieldKind::Number, json!(2))]
    #[case::output_number(FieldKind::Output, json!(1))]
    #[case::output_name(FieldKind::Output, json!("DP-1"))]
    #[case::tile(FieldKind::Placement, json!("tile 0 0 500 1000"))]
    #[case::maximized(FieldKind::Placement, json!("maximized vertical"))]
    #[case::position(FieldKind::Position, json!({ "anchor": "top", "offset": [4, -2] }))]
    #[case::size(FieldKind::Size, json!([640, 480]))]
    #[case::alpha_both(FieldKind::Alpha, json!(200))]
    #[case::alpha_each(FieldKind::Alpha, json!([255, 128]))]
    fn a_value_reads_into_fields_and_back(#[case] kind: FieldKind, #[case] value: Value) {
        assert_eq!(Field::of(kind, &value).value(kind), Ok(value));
    }

    #[test]
    fn a_word_where_a_number_belongs_is_explained() {
        let error = Field::Text("two".to_owned())
            .value(FieldKind::Number)
            .expect_err("no number");
        assert!(error.contains("`two`"), "{error}");
    }
}
