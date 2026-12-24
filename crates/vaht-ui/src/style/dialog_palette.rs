//! The colors and typeface a window of controls takes from a style.
//!
//! Every style says how its menus and titlebars look, so these can be had of
//! any style. What a style draws there may not read as text on a flat
//! ground, so each color is moved towards white or black until it does.

use vaht_ipc::{DialogAppearance, DialogPalette};

use super::{Style, StyleElement, WidgetState};
use crate::color::Color;
use crate::texture::{Fill, Texture};

/// Behind a style whose menus show what is under them.
const NO_GROUND: Color = Color::rgb(32, 32, 32);

/// The contrast (WCAG) text is to have on the background.
const TEXT_CONTRAST: f32 = 7.0;
/// The contrast text on the accent, links and weaker text are to have.
const LESSER_CONTRAST: f32 = 4.5;
/// How far from the background towards the text weaker text is, before it is
/// made to read.
const WEAK_TEXT: f32 = 0.45;
/// How far from the background towards the text body text is, before it is made
/// to read.
///
/// A step weaker than the text of headings and controls.
const BODY_TEXT: f32 = 0.6;
/// The steps tried between a color and white or black.
const STEPS: u8 = 20;

impl Style {
    /// Returns what a window of controls takes from this style: its colors,
    /// and the typeface of its menu items, the text most like a window's.
    #[must_use]
    pub fn dialog_appearance(&self) -> DialogAppearance {
        let item = self.element_style(StyleElement::MenuItem, WidgetState::Focused);
        DialogAppearance::Style {
            colors: self.dialog_palette(),
            typeface: item.text.font.family.clone(),
        }
    }

    /// Returns the colors a window of controls takes from this style.
    #[must_use]
    pub fn dialog_palette(&self) -> DialogPalette {
        let element = |element| self.element_style(element, WidgetState::Focused);
        let frame = element(StyleElement::MenuFrame);
        let background = average(&frame.texture, NO_GROUND);
        let text = readable(frame.text.color, background, TEXT_CONTRAST);
        let accent = average(&element(StyleElement::Titlebar).texture, background);
        DialogPalette {
            is_dark: contrast(Color::WHITE, background) > contrast(Color::BLACK, background),
            background,
            text,
            body_text: readable(
                mix(background, text, BODY_TEXT),
                background,
                LESSER_CONTRAST,
            ),
            weak_text: readable(
                mix(background, text, WEAK_TEXT),
                background,
                LESSER_CONTRAST,
            ),
            accent,
            on_accent: readable(
                element(StyleElement::Label).text.color,
                accent,
                LESSER_CONTRAST,
            ),
            link: readable(accent, background, LESSER_CONTRAST),
        }
    }
}

/// Returns the one color nearest `texture` over `behind`.
fn average(texture: &Texture, behind: Color) -> Color {
    let over = |color: Color| mix(behind, color, f32::from(color.alpha) / 255.0);
    match &texture.fill {
        Fill::Solid(color) => over(*color),
        Fill::Gradient { from, to, .. } => mix(over(*from), over(*to), 0.5),
        Fill::Image { image, .. } => image.average_color().unwrap_or(behind),
        Fill::Parent => behind,
    }
}

/// Returns the opaque color `along` of the way from `from` to `to`.
fn mix(from: Color, to: Color, along: f32) -> Color {
    let channel = |from: u8, to: u8| {
        let mixed = f32::from(from) + (f32::from(to) - f32::from(from)) * along;
        #[expect(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            reason = "rounded, between two channels"
        )]
        let mixed = mixed.round() as u8;
        mixed
    };
    Color::rgb(
        channel(from.red, to.red),
        channel(from.green, to.green),
        channel(from.blue, to.blue),
    )
}

/// Returns how light `color` looks, from 0 to 1 (WCAG's relative luminance).
fn luminance(color: Color) -> f32 {
    let linear = |channel: u8| {
        let value = f32::from(channel) / 255.0;
        if value <= 0.040_45 {
            value / 12.92
        } else {
            ((value + 0.055) / 1.055).powf(2.4)
        }
    };
    0.2126 * linear(color.red) + 0.7152 * linear(color.green) + 0.0722 * linear(color.blue)
}

/// Returns the WCAG contrast of two colors, from 1 to 21.
fn contrast(one: Color, other: Color) -> f32 {
    let (one, other) = (luminance(one), luminance(other));
    (one.max(other) + 0.05) / (one.min(other) + 0.05)
}

/// Returns `color`, moved towards white or black until it has the contrast
/// `wanted` on it, or is that.
///
/// It moves towards whichever `ground` shows better.
fn readable(color: Color, ground: Color, wanted: f32) -> Color {
    let end = if contrast(Color::WHITE, ground) > contrast(Color::BLACK, ground) {
        Color::WHITE
    } else {
        Color::BLACK
    };
    (0..=STEPS)
        .map(|step| mix(color, end, f32::from(step) / f32::from(STEPS)))
        .find(|candidate| contrast(*candidate, ground) >= wanted)
        .unwrap_or(end)
}

#[cfg(test)]
mod tests {
    use rstest::rstest;

    use super::*;
    use crate::style::StyleLayers;

    /// The palette of a style whose menus and titlebars are these.
    fn palette_of(menu: &str, text: &str, titlebar: &str) -> DialogPalette {
        let style = format!(
            "[menu.frame]\ntexture = {{ solid = \"{menu}\" }}\ntext_color = \"{text}\"\n\
             [window.titlebar]\ntexture = {{ solid = \"{titlebar}\" }}\n\
             [window.label]\ntext_color = \"{text}\"\n"
        );
        Style::resolve(&StyleLayers::from_toml(&style).expect("the test's style is well-formed"))
            .dialog_palette()
    }

    #[rstest]
    #[case::dark("#101010", "#e0e0e0", "#335577", true)]
    #[case::light("#eeeeee", "#111111", "#99bbdd", false)]
    #[case::text_that_would_not_read("#808080", "#808080", "#808080", false)]
    fn every_text_reads_on_what_it_is_drawn_on(
        #[case] menu: &str,
        #[case] text: &str,
        #[case] titlebar: &str,
        #[case] is_dark: bool,
    ) {
        let palette = palette_of(menu, text, titlebar);
        assert_eq!(palette.is_dark, is_dark);
        // A middle gray has no color with a contrast of 7 on it: black is
        // the most there is.
        assert!(
            contrast(palette.text, palette.background) >= TEXT_CONTRAST
                || palette.text == Color::BLACK
        );
        assert!(contrast(palette.weak_text, palette.background) >= LESSER_CONTRAST);
        assert!(contrast(palette.body_text, palette.background) >= LESSER_CONTRAST);
        assert!(
            contrast(palette.body_text, palette.background)
                <= contrast(palette.text, palette.background)
        );
        assert!(contrast(palette.on_accent, palette.accent) >= LESSER_CONTRAST);
        assert!(contrast(palette.link, palette.background) >= LESSER_CONTRAST);
    }

    #[test]
    fn headings_are_stronger_than_body_text_which_is_stronger_than_weak_text() {
        let palette = palette_of("#101010", "#ffffff", "#335577");
        let strength = |color| contrast(color, palette.background);
        assert!(strength(palette.text) > strength(palette.body_text));
        assert!(strength(palette.body_text) > strength(palette.weak_text));
    }

    #[test]
    fn the_typeface_is_the_menu_items() {
        let style = "[menu.title]\nfont = { family = \"DejaVu Serif\", size = 9 }\n\
                     [menu.item]\nfont = { family = \"Noto Sans\", size = 9 }\n";
        let style = Style::resolve(
            &StyleLayers::from_toml(style).expect("the test's style is well-formed"),
        );
        let DialogAppearance::Style { typeface, .. } = style.dialog_appearance() else {
            panic!("a style's look");
        };
        assert_eq!(typeface, "Noto Sans");
    }

    #[test]
    fn colors_that_read_already_are_the_styles_own() {
        let palette = palette_of("#000000", "#ffffff", "#8c8c8c");
        assert_eq!(palette.background, Color::BLACK);
        assert_eq!(palette.text, Color::WHITE);
        assert_eq!(palette.accent, Color::rgb(140, 140, 140));
    }
}
