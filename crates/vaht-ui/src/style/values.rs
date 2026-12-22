//! A resolved style as plain values, keyed as a style file writes it, for
//! programs and people to read.

use serde_json::{Map, Value, json};

use super::{ElementStyle, Style, StyleElement, WidgetState};
use crate::text::TextEffect;
use crate::texture::Fill;

impl Style {
    /// Returns how every element looks, by element.
    ///
    /// It is what it is when focused, and under the name of each other state
    /// what differs then.
    ///
    /// Images are not named, only said to be images.
    #[must_use]
    pub fn element_values(&self) -> Value {
        let elements = <StyleElement as strum::IntoEnumIterator>::iter().map(|element| {
            let of = |state| values(self.element_style(element, state));
            let base = of(WidgetState::Focused);
            let mut shown = base.clone();
            for state in <WidgetState as strum::IntoEnumIterator>::iter() {
                let other: Map<String, Value> = of(state)
                    .into_iter()
                    .filter(|(key, value)| base.get(key) != Some(value))
                    .collect();
                if !other.is_empty() {
                    shown.insert(state.name().to_owned(), Value::Object(other));
                }
            }
            (element.path().to_owned(), Value::Object(shown))
        });
        Value::Object(elements.collect())
    }
}

/// Returns the values of one element in one state.
fn values(style: &ElementStyle) -> Map<String, Value> {
    let texture = match &style.texture.fill {
        Fill::Solid(color) => json!({ "solid": color }),
        Fill::Gradient {
            direction,
            from,
            to,
        } => json!({ "gradient": direction, "from": from, "to": to }),
        Fill::Image { fit, .. } => json!({ "image": lowercase(fit) }),
        Fill::Parent => Value::from("parent"),
    };
    let text_effect = match style.text.effect {
        TextEffect::None => Value::from("none"),
        TextEffect::Halo(color) => json!({ "halo": color }),
        TextEffect::Shadow {
            color,
            offset_x,
            offset_y,
        } => json!({ "shadow": color, "offset": [offset_x, offset_y] }),
    };
    let font = &style.text.font;
    let padding = style.padding;
    [
        ("texture", texture),
        ("bevel", Value::from(lowercase(&style.texture.bevel))),
        ("text_color", json!(style.text.color)),
        ("text_effect", text_effect),
        (
            "font",
            json!({
                "family": font.family,
                "size": font.size_points,
                "weight": lowercase(&font.weight),
                "italic": font.is_italic,
            }),
        ),
        ("justify", Value::from(lowercase(&style.text.justify))),
        ("glyph_color", json!(style.glyph_color)),
        ("separator_color", json!(style.separator_color)),
        (
            "padding",
            json!([padding.top, padding.right, padding.bottom, padding.left]),
        ),
        ("spacing", json!(style.spacing)),
        (
            "border",
            json!({ "width": style.border.width, "color": style.border.color }),
        ),
        ("height", json!(style.height)),
        ("corner_radius", json!(style.corner_radius)),
        ("bullet", Value::from(lowercase(&style.bullet))),
        (
            "bullet_position",
            Value::from(lowercase(&style.bullet_side)),
        ),
        ("check", Value::from(lowercase(&style.check))),
        ("alpha", json!(style.alpha)),
    ]
    .into_iter()
    .map(|(key, value)| (key.to_owned(), value))
    .collect()
}

/// Returns the name of a variant as a style file writes it.
///
/// It is its words in lower case, a `-` between them.
fn lowercase(variant: &impl std::fmt::Debug) -> String {
    let mut name = String::new();
    for letter in format!("{variant:?}").chars() {
        if letter.is_ascii_uppercase() && !name.is_empty() {
            name.push('-');
        }
        name.push(letter.to_ascii_lowercase());
    }
    name
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_element_says_what_it_is_and_what_differs_in_other_states() {
        let elements = Style::built_in().element_values();
        let titlebar = &elements["window.titlebar"];
        assert_eq!(titlebar["texture"]["gradient"], "vertical");
        assert_eq!(titlebar["height"], 20);
        assert!(titlebar["unfocused"]["texture"].is_object());
        assert!(titlebar["unfocused"].get("height").is_none(), "the same");
        assert_eq!(elements["menu.item"]["bullet"], "chevron");
        assert_eq!(elements["menu.item"]["hovered"]["bullet"], "double-chevron");
    }
}
