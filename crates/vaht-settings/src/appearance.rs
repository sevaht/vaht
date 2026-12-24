//! What vaht's own windows are colored by, and in what typeface, as vaht
//! says (`dialog_colors`).
//!
//! GTK draws them, at a size of vaht's in every case (tighter than GTK's own
//! theme). vaht's dark or light is the user's GTK theme in its dark or
//! light variant; a style's colors are a stylesheet laid over that theme. Both
//! belong to this process alone: the stylesheet is added to this program's
//! display, and the dark preference is set on its settings, so the user's own
//! GTK settings and other programs never change. A window follows changes while
//! it is open.

use std::fmt::Write as _;
use std::thread;

use futures_channel::mpsc::UnboundedSender;
use gtk::gdk;
use vaht_ipc::{Client, ClientError, Color, DialogAppearance, DialogPalette, Event, EventKind};

use crate::toolkit::MainLoopQueue;

/// The room between controls, and round a window's edge, in pixels: as tight
/// as the controls' sizes.
pub(crate) const SPACING_PIXELS: i32 = 4;

/// The colors of a window of vaht's, and the stylesheet that gives them.
///
/// A clone is the same stylesheet and settings: GTK's objects are shared.
#[derive(Debug, Clone)]
pub(crate) struct Appearance {
    /// This program's stylesheet: empty, or a style's colors.
    stylesheet: gtk::CssProvider,
    /// This program's GTK settings, where dark or light is preferred.
    settings: gtk::Settings,
}

impl Appearance {
    /// Where the stylesheet stands: above the user's own `gtk.css`, which a
    /// style's colors must win over.
    const PRIORITY: u32 = gtk::STYLE_PROVIDER_PRIORITY_USER + 1;

    /// Where the sizes stand: above the GTK theme's, below the user's own
    /// `gtk.css`, which may size them otherwise.
    const SIZES_PRIORITY: u32 = gtk::STYLE_PROVIDER_PRIORITY_APPLICATION;

    /// How large controls are, whatever colors they have: tighter than GTK's
    /// own theme, whose controls are made for touch, so a window of many
    /// settings fits.
    const SIZES: &str = "
button { min-height: 20px; min-width: 20px; padding: 1px 8px; }
entry { min-height: 22px; padding-left: 8px; padding-right: 8px; }
spinbutton { min-height: 22px; padding: 0; }
spinbutton > text { padding-left: 8px; padding-right: 8px; }
spinbutton:not(.vertical) > button { min-height: 18px; min-width: 18px; padding: 0 4px; }
dropdown > button { padding: 1px 6px; }
dropdown > button row { min-height: 0; padding: 0; }
checkbutton { min-height: 0; padding: 1px 0; }
check, radio { min-width: 14px; min-height: 14px; margin: 0 6px 0 0; }
switch > slider { min-width: 18px; min-height: 18px; margin: 1px; }
notebook > header > tabs > tab { min-height: 20px; padding: 2px 10px; }
row { min-height: 20px; padding: 1px 6px; }
label.heading { margin-top: 4px; margin-bottom: 4px; }
";

    /// Colors the windows of `display` as vaht says, from now on, and follows
    /// what vaht says later.
    ///
    /// Without a vaht that says, the windows are the GTK theme's dark.
    pub(crate) fn follow(display: &gdk::Display) -> Self {
        let sizes = gtk::CssProvider::new();
        sizes.load_from_string(Self::SIZES);
        gtk::style_context_add_provider_for_display(display, &sizes, Self::SIZES_PRIORITY);
        let stylesheet = gtk::CssProvider::new();
        gtk::style_context_add_provider_for_display(display, &stylesheet, Self::PRIORITY);
        let appearance = Self {
            stylesheet,
            settings: gtk::Settings::for_display(display),
        };
        appearance.apply(DialogAppearance::Dark);
        match Self::subscribe() {
            Ok((events, first)) => {
                appearance.apply(first);
                appearance.hear(events);
            }
            Err(error) => {
                tracing::warn!(
                    error = &error as &dyn std::error::Error,
                    "vaht does not say what colors the window is to have"
                );
            }
        }
        appearance
    }

    /// Colors the windows by `appearance`.
    fn apply(&self, appearance: DialogAppearance) {
        let (is_dark, stylesheet) = match appearance {
            DialogAppearance::Dark => (true, None),
            DialogAppearance::Light => (false, None),
            DialogAppearance::Style { colors, typeface } => {
                (colors.is_dark, Some(Stylesheet::of(&colors, &typeface)))
            }
        };
        self.settings.set_gtk_interface_color_scheme(if is_dark {
            gtk::InterfaceColorScheme::Dark
        } else {
            gtk::InterfaceColorScheme::Light
        });
        self.stylesheet
            .load_from_string(stylesheet.as_ref().map_or("", Stylesheet::text));
    }

    /// Applies each appearance `events` brings, on the main loop, while the
    /// program runs.
    fn hear(&self, mut events: Client) {
        let applied = self.clone();
        let sender: UnboundedSender<DialogAppearance> =
            MainLoopQueue::new(move |appearance| applied.apply(appearance)).sender();
        let spawned = thread::Builder::new()
            .name("vaht appearance".to_owned())
            .spawn(move || {
                while let Ok(event) = events.next_event() {
                    if let Event::DialogAppearance { appearance } = event
                        && sender.unbounded_send(appearance).is_err()
                    {
                        return;
                    }
                }
            });
        if let Err(error) = spawned {
            tracing::warn!(
                error = &error as &dyn std::error::Error,
                "the window's colors will not follow changes"
            );
        }
    }

    /// Asks vaht to be told the colors, and returns the line it tells them on
    /// and what they are now.
    fn subscribe() -> Result<(Client, DialogAppearance), ClientError> {
        let mut events = Client::connect_from_environment()?;
        events.subscribe(vec![EventKind::DialogAppearance])?;
        loop {
            if let Event::DialogAppearance { appearance } = events.next_event()? {
                return Ok((events, appearance));
            }
        }
    }
}

/// A GTK stylesheet that colors a window by a style's palette, in the style's
/// typeface.
///
/// Each kind of control is shaded from the background toward the text, more as
/// it is used, as the style's own menus are; what has the focus is ringed in
/// the text's color, which reads on any ground.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Stylesheet {
    /// The CSS.
    text: String,
}

/// How far from the background toward the text a control's fill and outline
/// are shaded, in one state.
#[derive(Debug, Clone, Copy)]
struct Shade {
    /// The fill, as a fraction of the way.
    fill: f32,
    /// The outline, as a fraction of the way.
    outline: f32,
}

impl Stylesheet {
    /// A control at rest.
    const RESTING: Shade = Shade {
        fill: 0.14,
        outline: 0.3,
    };
    /// One under the pointer.
    const HOVERED: Shade = Shade {
        fill: 0.22,
        outline: 0.5,
    };
    /// One being pressed, or switched on.
    const ACTIVE: Shade = Shade {
        fill: 0.28,
        outline: 0.7,
    };
    /// Every other row of a list, and the ground of a tab strip.
    const FAINT: f32 = 0.05;
    /// How far toward black (dark) or white (light) a field to type in is
    /// from the background.
    const FIELD: f32 = 0.5;
    /// How thick the ring round what has the focus is, in pixels.
    const FOCUS_RING_PIXELS: u8 = 2;

    /// What each kind of widget is colored with, by the names `of` defines.
    const RULES: &str = "
window, window.background, dialog, .background, popover > contents, popover > arrow,
headerbar, tooltip > contents, list, listview, columnview, .view, row {
  background-color: @vaht_background; color: @vaht_text; background-image: none; }
row:nth-child(even) { background-color: @vaht_faint; }
dropdown > button row, dropdown > button row:nth-child(even) {
  background-color: transparent; }
label { color: @vaht_body_text; }
.dim-label, label.dim-label, .caption, .subtitle { color: @vaht_weak_text; }
.heading, .title, .title-1, .title-2, .title-3, .title-4, label.heading, label.title {
  color: @vaht_text; }
button, dropdown > button, menubutton > button, spinbutton > button, combobox button,
notebook > header > tabs > tab {
  background-color: @vaht_resting; background-image: none; color: @vaht_text;
  border-color: @vaht_resting_outline; box-shadow: none; text-shadow: none; }
button:hover, dropdown > button:hover, menubutton > button:hover, spinbutton > button:hover,
notebook > header > tabs > tab:hover {
  background-color: @vaht_hovered; border-color: @vaht_hovered_outline; }
button:active, button:checked, dropdown > button:checked, menubutton > button:checked,
notebook > header > tabs > tab:checked {
  background-color: @vaht_active; border-color: @vaht_active_outline; }
button label, tab label { color: @vaht_text; }
button:disabled, button:disabled label { color: @vaht_weak_text; }
modelbutton label { color: @vaht_text; }
modelbutton:hover, modelbutton:focus { background-color: @vaht_hovered; }
modelbutton:disabled label, checkbutton:disabled label { color: @vaht_weak_text; }
notebook > header { background-color: @vaht_faint; border-color: @vaht_resting_outline; }
notebook > stack { background-color: @vaht_background; }
entry, spinbutton, searchentry, passwordentry, textview > text, text {
  background-color: @vaht_field; color: @vaht_text; caret-color: @vaht_text;
  border-color: @vaht_resting_outline; box-shadow: none; }
entry > text, spinbutton > text, searchentry > text, passwordentry > text {
  background-color: transparent; }
entry:focus-within, spinbutton:focus-within { border-color: @vaht_active_outline; }
entry:disabled, entry:disabled text, spinbutton:disabled { color: @vaht_weak_text; }
selection, *:selected, row:selected, row:selected label {
  background-color: @vaht_accent; color: @vaht_on_accent; }
row:selected button { background-color: @vaht_resting; color: @vaht_text; }
row:selected button:hover { background-color: @vaht_hovered; }
row:selected button:active { background-color: @vaht_active; }
row:selected button label { background-color: transparent; color: @vaht_text; }
row:selected button:disabled label { color: @vaht_weak_text; }
check, radio {
  background-color: @vaht_field; background-image: none; color: @vaht_on_accent;
  border-color: @vaht_active_outline; box-shadow: none; }
check:checked, radio:checked { background-color: @vaht_accent; border-color: @vaht_accent; }
switch { background-color: @vaht_resting; background-image: none; border-color: @vaht_resting_outline; }
switch:checked { background-color: @vaht_accent; background-image: none; }
switch > slider { background-color: @vaht_text; background-image: none; border-color: @vaht_active_outline; }
scale > trough, progressbar > trough, levelbar > trough {
  background-color: @vaht_resting; border-color: @vaht_resting_outline; }
scale > trough > highlight, progressbar > trough > progress {
  background-color: @vaht_accent; border-color: @vaht_accent; }
scale > trough > slider { background-color: @vaht_text; border-color: @vaht_active_outline; }
separator { background-color: @vaht_resting_outline; }
paned > separator {
  background-color: transparent; background-image: image(@vaht_resting_outline); }
link, button.link, label link { color: @vaht_link; }
.error, label.error { color: @error_color; }
";

    /// Returns the stylesheet of `palette` and `typeface`.
    #[must_use]
    pub(crate) fn of(palette: &DialogPalette, typeface: &str) -> Self {
        let background = palette.background;
        let shade = |fraction: f32| background.mixed_toward(palette.text, fraction);
        let away = if palette.is_dark {
            Color::BLACK
        } else {
            Color::WHITE
        };
        let colors = [
            ("vaht_background", background),
            ("vaht_text", palette.text),
            ("vaht_body_text", palette.body_text),
            ("vaht_weak_text", palette.weak_text),
            ("vaht_accent", palette.accent),
            ("vaht_on_accent", palette.on_accent),
            ("vaht_link", palette.link),
            ("vaht_field", background.mixed_toward(away, Self::FIELD)),
            ("vaht_faint", shade(Self::FAINT)),
            ("vaht_resting", shade(Self::RESTING.fill)),
            ("vaht_resting_outline", shade(Self::RESTING.outline)),
            ("vaht_hovered", shade(Self::HOVERED.fill)),
            ("vaht_hovered_outline", shade(Self::HOVERED.outline)),
            ("vaht_active", shade(Self::ACTIVE.fill)),
            ("vaht_active_outline", shade(Self::ACTIVE.outline)),
        ];
        let mut text = String::new();
        for (name, color) in colors {
            writeln!(text, "@define-color {name} {color};")
                .expect("writing to a String cannot fail");
        }
        writeln!(text, "window {{ font-family: {}; }}", css_string(typeface))
            .expect("writing to a String cannot fail");
        // GTK marks every widget of a window used by the keyboard
        // focus-visible; the one with the focus is also focused.
        let ring = format!(
            "outline: {}px solid @vaht_text; outline-offset: -{}px;",
            Self::FOCUS_RING_PIXELS,
            Self::FOCUS_RING_PIXELS
        );
        writeln!(text, "*:focus:focus-visible {{ {ring} }}")
            .expect("writing to a String cannot fail");
        // In a field, what has the focus is the text inside it: the field is
        // ringed in its place, once, where the theme would ring it in its own
        // color.
        writeln!(
            text,
            "entry > text:focus:focus-visible, spinbutton > text:focus:focus-visible \
             {{ outline: none; }}\n\
             entry:focus-within, spinbutton:focus-within {{ {ring} }}"
        )
        .expect("writing to a String cannot fail");
        text.push_str(Self::RULES);
        Self { text }
    }

    /// Returns the CSS.
    #[must_use]
    pub(crate) fn text(&self) -> &str {
        &self.text
    }
}

/// Returns `text` as a CSS string: quoted, with what would end it or break
/// its line escaped, so a style's typeface cannot write rules of its own.
fn css_string(text: &str) -> String {
    let mut quoted = String::with_capacity(text.len() + 2);
    quoted.push('"');
    for character in text.chars() {
        match character {
            '"' | '\\' => {
                quoted.push('\\');
                quoted.push(character);
            }
            // A code point in hexadecimal, ended by a space.
            control if control.is_control() => {
                write!(quoted, "\\{:x} ", u32::from(control))
                    .expect("writing to a String cannot fail");
            }
            other => quoted.push(other),
        }
    }
    quoted.push('"');
    quoted
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A typeface a style may name.
    const TYPEFACE: &str = "DejaVu Sans";

    /// A palette of light text on a dark ground.
    fn palette() -> DialogPalette {
        DialogPalette {
            is_dark: true,
            background: Color::rgb(10, 20, 30),
            text: Color::rgb(240, 240, 240),
            body_text: Color::rgb(200, 200, 200),
            weak_text: Color::rgb(150, 150, 150),
            accent: Color::rgb(40, 80, 120),
            on_accent: Color::WHITE,
            link: Color::rgb(90, 160, 220),
        }
    }

    #[test]
    fn a_styles_colors_are_named_in_the_stylesheet() {
        let stylesheet = Stylesheet::of(&palette(), TYPEFACE);
        for line in [
            "@define-color vaht_background #0a141e;",
            "@define-color vaht_accent #285078;",
            "@define-color vaht_link #5aa0dc;",
            // Half way from the ground to black.
            "@define-color vaht_field #050a0f;",
        ] {
            assert!(stylesheet.text().contains(line), "{line} in {stylesheet:?}");
        }
    }

    #[test]
    fn only_the_widget_with_the_focus_is_ringed() {
        let text = Stylesheet::of(&palette(), TYPEFACE).text;
        // GTK marks every widget of a window used by the keyboard
        // focus-visible, so a ring on that alone rings whole panes.
        assert!(text.contains("*:focus:focus-visible {"), "{text}");
        assert!(!text.contains("*:focus-visible {"), "{text}");
    }

    #[test]
    fn a_field_is_ringed_once_not_round_its_text_too() {
        let text = Stylesheet::of(&palette(), TYPEFACE).text;
        assert!(text.contains("entry > text:focus:focus-visible"), "{text}");
        assert!(
            text.contains("entry:focus-within, spinbutton:focus-within { outline: 2px"),
            "{text}"
        );
    }

    #[test]
    fn a_light_palettes_fields_are_lighter_than_its_ground() {
        let light = DialogPalette {
            is_dark: false,
            background: Color::rgb(200, 200, 200),
            ..palette()
        };
        assert!(
            Stylesheet::of(&light, TYPEFACE)
                .text()
                .contains("@define-color vaht_field #e4e4e4;")
        );
    }

    #[test]
    fn text_is_in_the_styles_typeface() {
        let text = Stylesheet::of(&palette(), "Noto Sans").text;
        assert!(
            text.contains("window { font-family: \"Noto Sans\"; }"),
            "{text}"
        );
    }

    #[test]
    fn a_typeface_cannot_end_its_string() {
        assert_eq!(
            css_string("A\" } * { color: red; \\\nB"),
            r#""A\" } * { color: red; \\\a B""#
        );
    }
}
