//! What the windows still drawn with egui are colored by, as vaht says.
//!
//! It is the style shown where the window is, or egui's own dark or light
//! (`dialog_colors`). A window follows it while open. [`crate::appearance`] does
//! the same for the windows GTK draws.

use std::thread;

use eframe::egui::{self, Color32, Stroke, Theme, Visuals};
use vaht_ipc::{Client, ClientError, Color, DialogAppearance, DialogPalette, Event, EventKind};

/// How far from the background towards the text each part of a control is
/// shaded: its fill, then its outline.
struct Shading {
    /// A thing that is only shown.
    still: [f32; 2],
    /// A control at rest.
    resting: [f32; 2],
    /// One under the pointer.
    hovered: [f32; 2],
    /// One being used.
    active: [f32; 2],
    /// One whose list is open.
    open: [f32; 2],
    /// Every other row of a list.
    faint: f32,
}

/// How thick the ring round what has the focus is, in points.
const FOCUS_RING: f32 = 2.0;

/// The shading of every control.
const SHADING: Shading = Shading {
    still: [0.0, 0.2],
    resting: [0.14, 0.0],
    hovered: [0.22, 0.5],
    active: [0.28, 0.7],
    open: [0.1, 0.2],
    faint: 0.05,
};

/// Colors the window of `context` as vaht says, from before its first frame
/// and whenever that changes. Without a vaht that says, it stays dark.
pub(crate) fn follow(context: &egui::Context) {
    apply(context, DialogAppearance::Dark);
    let (mut events, first) = match subscribe() {
        Ok(subscribed) => subscribed,
        Err(error) => {
            tracing::warn!(%error, "vaht does not say what colors the window is to have");
            return;
        }
    };
    apply(context, first);
    let context = context.clone();
    let spawned = thread::Builder::new()
        .name("vaht appearance".to_owned())
        .spawn(move || {
            while let Ok(event) = events.next_event() {
                if let Event::DialogAppearance { appearance } = event {
                    apply(&context, appearance);
                    context.request_repaint();
                }
            }
        });
    if let Err(error) = spawned {
        tracing::warn!(%error, "the window's colors will not follow changes");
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

/// Colors the window of `context` by `appearance`.
fn apply(context: &egui::Context, appearance: DialogAppearance) {
    let (theme, visuals) = match appearance {
        DialogAppearance::Dark => (Theme::Dark, Visuals::dark()),
        DialogAppearance::Light => (Theme::Light, Visuals::light()),
        DialogAppearance::Style { colors } => {
            let theme = if colors.is_dark {
                Theme::Dark
            } else {
                Theme::Light
            };
            (theme, visuals_of(&colors))
        }
    };
    context.set_visuals_of(theme, ringed(visuals));
    context.set_theme(theme);
}

/// Returns `visuals` with what has the focus ringed, clearly.
fn ringed(mut visuals: Visuals) -> Visuals {
    // In the color of text, which reads on any ground; an accent may not.
    visuals.widgets.active.bg_stroke =
        Stroke::new(FOCUS_RING, visuals.widgets.active.fg_stroke.color);
    visuals
}

/// Returns what egui draws a window of the colors `palette` with.
fn visuals_of(palette: &DialogPalette) -> Visuals {
    let color = |color: Color| Color32::from_rgb(color.red, color.green, color.blue);
    let background = color(palette.background);
    let text = color(palette.text);
    let shade = |along: f32| background.lerp_to_gamma(text, along);
    let mut visuals = if palette.is_dark {
        Visuals::dark()
    } else {
        Visuals::light()
    };
    visuals.panel_fill = background;
    visuals.window_fill = background;
    visuals.faint_bg_color = shade(SHADING.faint);
    // Behind what is typed: away from the text.
    let away = if palette.is_dark {
        Color32::BLACK
    } else {
        Color32::WHITE
    };
    visuals.extreme_bg_color = background.lerp_to_gamma(away, 0.5);
    visuals.weak_text_color = Some(color(palette.weak_text));
    visuals.hyperlink_color = color(palette.link);
    visuals.selection.bg_fill = color(palette.accent);
    visuals.selection.stroke = Stroke::new(1.0, color(palette.on_accent));
    let widgets = &mut visuals.widgets;
    // Only labels take the body's text. Headings (`strong`) take the active
    // control's, and every control, at rest or not, has the full text.
    let body = color(palette.body_text);
    for (widget, [fill, outline], ink) in [
        (&mut widgets.noninteractive, SHADING.still, body),
        (&mut widgets.inactive, SHADING.resting, text),
        (&mut widgets.hovered, SHADING.hovered, text),
        (&mut widgets.active, SHADING.active, text),
        (&mut widgets.open, SHADING.open, text),
    ] {
        widget.bg_fill = shade(fill);
        widget.weak_bg_fill = shade(fill);
        widget.bg_stroke.color = shade(outline);
        widget.fg_stroke.color = ink;
    }
    visuals
}

#[cfg(test)]
mod tests {
    use super::*;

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
    fn a_window_takes_each_choice_and_changes_from_one_to_another() {
        let context = egui::Context::default();
        let ground = |context: &egui::Context| context.global_style().visuals.panel_fill;
        let ring = |context: &egui::Context| {
            context
                .global_style()
                .visuals
                .widgets
                .active
                .bg_stroke
                .width
        };
        apply(&context, DialogAppearance::Style { colors: palette() });
        assert_eq!(ground(&context), Color32::from_rgb(10, 20, 30));
        assert!((ring(&context) - FOCUS_RING).abs() < f32::EPSILON);
        apply(&context, DialogAppearance::Light);
        assert_eq!(ground(&context), Visuals::light().panel_fill);
        apply(&context, DialogAppearance::Dark);
        assert_eq!(ground(&context), Visuals::dark().panel_fill);
    }
}
