//! Shaping, measuring and drawing text, with Fluxbox's halo and shadow.
//!
//! A [`Typesetter`] lays text out with Pango and draws it with cairo, as GTK
//! programs do, so it takes the fonts, hinting and antialiasing fontconfig
//! says. Loading the system's fonts takes tens of milliseconds, so there is
//! one typesetter, lent to whatever is being drawn. Text is drawn into a
//! layer the size of its area, which clips it there, and the layer is then
//! composited.

use std::fmt;

use pangocairo::pango::prelude::FontMapExt as _;
use pangocairo::{cairo, pango};
use tiny_skia::{Pixmap, PixmapPaint, Transform};

use crate::color::Color;
use crate::geometry::Rect;

/// A typeface at a size.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Font {
    /// The family name, as fontconfig knows it (`DejaVu Sans`).
    pub family: String,
    /// The size in points; pixels depend on the typesetter's resolution.
    pub size_points: u16,
    /// How heavy the strokes are.
    pub weight: FontWeight,
    /// Whether the letters slant.
    pub is_italic: bool,
}

/// How heavy a font's strokes are.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum FontWeight {
    /// Regular text.
    #[default]
    Normal,
    /// Heavier strokes.
    Bold,
}

/// An effect drawn under text to make it readable on any background.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum TextEffect {
    /// Nothing.
    #[default]
    None,
    /// An outline of `color` around every glyph.
    Halo(Color),
    /// A copy of the text in `color`, offset down and right.
    Shadow {
        /// The shadow's color.
        color: Color,
        /// How far right the shadow lies, in pixels.
        offset_x: i8,
        /// How far down the shadow lies, in pixels.
        offset_y: i8,
    },
}

/// Where text sits horizontally in its area.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum Justify {
    /// Against the left edge.
    #[default]
    Left,
    /// Centered.
    Center,
    /// Against the right edge.
    Right,
}

impl TextEffect {
    /// Returns how far the effect reaches beyond the letters, in pixels.
    #[must_use]
    pub fn reach(self) -> u8 {
        match self {
            Self::None => 0,
            Self::Halo(_) => 1,
            Self::Shadow {
                offset_x, offset_y, ..
            } => offset_x.unsigned_abs().max(offset_y.unsigned_abs()),
        }
    }
}

impl Justify {
    /// Returns how far from the left a line of `line_width` starts in an area
    /// `area_width` wide.
    ///
    /// Never negative, so long text stays readable from its start.
    fn offset(self, line_width: f32, area_width: u32) -> f32 {
        #[expect(
            clippy::cast_precision_loss,
            reason = "panel widths are far below 2^24"
        )]
        let free = (area_width as f32 - line_width).max(0.0);
        match self {
            Self::Left => 0.0,
            Self::Center => (free / 2.0).round(),
            Self::Right => free,
        }
    }
}

/// How a piece of text looks.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct TextStyle {
    /// The typeface.
    pub font: Font,
    /// The color of the letters.
    pub color: Color,
    /// What is drawn under them.
    pub effect: TextEffect,
    /// Where they sit horizontally.
    pub justify: Justify,
}

/// Shapes, measures and draws text; there is one, lent where text is drawn.
pub struct Typesetter {
    /// Pango's view of the system's fonts and how they are drawn.
    context: pango::Context,
    /// The screen resolution that turns points into pixels.
    dots_per_inch: u16,
    /// How many pixels of what is painted make a logical one.
    ///
    /// It is the scale of the screen the panels are shown on. Layout and
    /// measuring stay in logical pixels, so only what is drawn is larger.
    scale: f64,
}

impl Font {
    /// Returns an em of this font, its size, in pixels at the default
    /// resolution.
    ///
    /// It is what a length in `em` is in a style.
    #[must_use]
    pub fn em_pixels(&self) -> f32 {
        f32::from(self.size_points) * f32::from(Typesetter::DEFAULT_DOTS_PER_INCH)
            / Typesetter::POINTS_PER_INCH
    }
}

impl Typesetter {
    /// The resolution assumed when none is configured; also Fluxbox's.
    pub const DEFAULT_DOTS_PER_INCH: u16 = 96;

    /// How many pixels above and below its area text may reach.
    ///
    /// The underscore and descenders of a line reach its very bottom, and
    /// rounding the baseline can push them a pixel or two past it.
    const VERTICAL_SLACK: u32 = 2;

    /// Points in an inch: a point is 1/72 inch.
    const POINTS_PER_INCH: f32 = 72.0;

    /// Where a halo's copies of the letters go.
    ///
    /// They are one pixel away in every direction, the 1-pixel outline Fluxbox
    /// and fluxland draw.
    const HALO_DIRECTIONS: [(f32, f32); 8] = [
        (-1.0, -1.0),
        (0.0, -1.0),
        (1.0, -1.0),
        (-1.0, 0.0),
        (1.0, 0.0),
        (-1.0, 1.0),
        (0.0, 1.0),
        (1.0, 1.0),
    ];

    /// Readies the system's fonts, for a screen of `dots_per_inch`.
    #[must_use]
    pub fn new(dots_per_inch: u16) -> Self {
        let context = pangocairo::FontMap::new().create_context();
        // Glyphs are placed on whole pixels and measured as drawn, as GTK
        // draws them on a screen, so a width measured is the width drawn.
        // cairo fails to make options only when out of memory, and then the
        // text is measured unhinted.
        if let Ok(mut options) = cairo::FontOptions::new() {
            options.set_hint_metrics(cairo::HintMetrics::On);
            pangocairo::functions::context_set_font_options(&context, Some(&options));
        }
        Self {
            context,
            dots_per_inch,
            scale: 1.0,
        }
    }

    /// Returns the scale panels are painted at, the pixels of what they
    /// paint to a logical one.
    #[must_use]
    pub const fn scale(&self) -> f64 {
        self.scale
    }

    /// Sets the scale panels painted with this typesetter are painted at:
    /// the scale of the screen they are shown on.
    pub const fn set_scale(&mut self, scale: f64) {
        self.scale = scale;
    }

    /// Lays text out in each of `fonts` once.
    ///
    /// What a font costs the first time (finding its files, reading and
    /// shaping with them) is paid now, before anything waits on it, and not
    /// when the first tooltip or menu shows.
    pub fn warm<'font>(&mut self, fonts: impl IntoIterator<Item = &'font Font>) {
        for font in fonts {
            // The width is not wanted; measuring it loads the font's glyphs.
            let _ = self.text_width("Mg0123456789:/-_. aeiouTAV", font);
        }
    }

    /// Returns how wide `text` is in `font`, in whole pixels, rounded up.
    pub fn text_width(&mut self, text: &str, font: &Font) -> u32 {
        let layout = self.lay_out(text, font, 1.0);
        u32::try_from(whole_pixels_up(layout.size().0)).unwrap_or(0)
    }

    /// Returns the height of a line of `font`, in whole pixels, rounded up.
    #[must_use]
    pub fn line_height(&self, font: &Font) -> u32 {
        #[expect(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            reason = "font sizes are small and positive"
        )]
        let pixels = self.pixel_size(font).ceil() as u32;
        pixels
    }

    /// Returns how tall `font` is: its ascent and its descent in whole pixels.
    ///
    /// Each is rounded up as `FreeType` rounds a font's metrics, so the height
    /// of a line of it leaves nothing out, the way a toolbar or titlebar is
    /// sized to hold text.
    #[must_use]
    pub fn font_height(&mut self, font: &Font) -> u32 {
        let (ascent, descent) = self.ascent_and_descent(font, 1.0);
        u32::try_from(ascent + descent).unwrap_or(0)
    }

    /// Draws `text` in `style` into `area` of `target`, vertically centered
    /// and clipped to the area. `target` is the pixmap and how many of its
    /// pixels make a logical one (what a style's lengths are in), and `area`
    /// is in its pixels: the font, and what is drawn round the letters, are
    /// that many times as large.
    pub fn draw(
        &mut self,
        (target, scale): (&mut Pixmap, f32),
        text: &str,
        style: &TextStyle,
        area: Rect,
    ) {
        let line = Line {
            text,
            style,
            area,
            scale,
        };
        self.draw_line(target, &line);
    }

    /// Draws `line` into `target`, vertically centered and clipped to its
    /// area.
    fn draw_line(&mut self, target: &mut Pixmap, line: &Line<'_>) {
        let Line {
            text,
            style,
            area,
            scale,
        } = *line;
        if text.is_empty() {
            return;
        }
        // The layer extends past the area by the effect's reach (which is
        // logical pixels, so `scale` times that), so a halo or shadow around
        // the outermost letters is never clipped.
        #[expect(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            reason = "an effect's reach is a few pixels"
        )]
        let margin = (f32::from(style.effect.reach()) * scale).ceil() as u16;
        let extra = 2 * u32::from(margin);
        // It also extends past it above and below, which text may use: the
        // underscore and descenders touch the bottom of a line, and where
        // the line is the whole area, rounding the baseline would cut them
        // off. Only text wider than its area is clipped.
        #[expect(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            reason = "the slack is a few pixels"
        )]
        let slack = (f64::from(Self::VERTICAL_SLACK) * f64::from(scale)).ceil() as u32;
        let (Ok(width), Ok(height)) = (
            i32::try_from(area.width + extra),
            i32::try_from(area.height + extra + 2 * slack),
        ) else {
            return;
        };
        let Ok(mut surface) = cairo::ImageSurface::create(cairo::Format::ARgb32, width, height)
        else {
            return;
        };
        let layout = self.lay_out(text, &style.font, scale);
        #[expect(
            clippy::cast_precision_loss,
            reason = "a line's width in Pango units is far below 2^24"
        )]
        let line_width = layout.size().0 as f32 / pango::SCALE as f32;
        let across = style.justify.offset(line_width, area.width);
        // Fluxbox's placement: the font's height centered in the area, the
        // baseline its ascent below the top of that, on a whole pixel. Where
        // half a pixel is left over the text goes below it, as digits and
        // capitals, which have no descent, then sit in the middle.
        let (ascent, descent) = self.ascent_and_descent(&style.font, scale);
        let area_height = i32::try_from(area.height).unwrap_or(0);
        let baseline = (area_height - ascent - descent + 1).div_euclid(2) + ascent;
        let top = f64::from(baseline) - f64::from(layout.baseline()) / f64::from(pango::SCALE);
        let origin = (
            f64::from(across) + f64::from(margin),
            f64::from(margin) + f64::from(slack) + top,
        );
        {
            let Ok(cairo) = cairo::Context::new(&surface) else {
                return;
            };
            let at = |shift_x: f32, shift_y: f32| {
                (
                    origin.0 + f64::from((shift_x * scale).round()),
                    origin.1 + f64::from((shift_y * scale).round()),
                )
            };
            match style.effect {
                TextEffect::None => {}
                // The letters' own coverage, drawn one pixel away in each of
                // the eight directions: an outline exactly aligned with the
                // letters.
                TextEffect::Halo(color) => {
                    for (shift_x, shift_y) in Self::HALO_DIRECTIONS {
                        show(&cairo, &layout, at(shift_x, shift_y), color);
                    }
                }
                TextEffect::Shadow {
                    color,
                    offset_x,
                    offset_y,
                } => show(
                    &cairo,
                    &layout,
                    at(f32::from(offset_x), f32::from(offset_y)),
                    color,
                ),
            }
            show(&cairo, &layout, origin, style.color);
        }
        let Some(layer) = to_pixmap(&mut surface) else {
            return;
        };
        let margin_offset = i32::from(margin);
        target.draw_pixmap(
            area.x - margin_offset,
            area.y - margin_offset - i32::try_from(slack).unwrap_or(0),
            layer.as_ref(),
            &PixmapPaint::default(),
            Transform::identity(),
            None,
        );
    }

    /// Returns `font`'s size in pixels at this resolution.
    fn pixel_size(&self, font: &Font) -> f32 {
        f32::from(font.size_points) * f32::from(self.dots_per_inch) / Self::POINTS_PER_INCH
    }

    /// Returns Pango's description of `font`, `scale` times as large as its
    /// size says.
    ///
    /// fontconfig matches the family in any letter case: Fluxbox styles
    /// write `dejavu sans` for `DejaVu Sans`.
    fn description(&self, font: &Font, scale: f32) -> pango::FontDescription {
        let mut description = pango::FontDescription::new();
        description.set_family(&font.family);
        description.set_weight(match font.weight {
            FontWeight::Normal => pango::Weight::Normal,
            FontWeight::Bold => pango::Weight::Bold,
        });
        description.set_style(if font.is_italic {
            pango::Style::Italic
        } else {
            pango::Style::Normal
        });
        description
            .set_absolute_size(f64::from(self.pixel_size(font) * scale) * f64::from(pango::SCALE));
        description
    }

    /// Returns `font`'s ascent and descent, `scale` times as large as its
    /// size says, each rounded up to a whole pixel.
    fn ascent_and_descent(&self, font: &Font, scale: f32) -> (i32, i32) {
        let metrics = self
            .context
            .metrics(Some(&self.description(font, scale)), None);
        (
            whole_pixels_up(metrics.ascent()),
            whole_pixels_up(metrics.descent()),
        )
    }

    /// Shapes `text` as one unwrapped line in `font`, `scale` times as large
    /// as its size says.
    fn lay_out(&self, text: &str, font: &Font, scale: f32) -> pango::Layout {
        let layout = pango::Layout::new(&self.context);
        layout.set_single_paragraph_mode(true);
        layout.set_font_description(Some(&self.description(font, scale)));
        layout.set_text(text);
        layout
    }
}

/// Returns `units`, a length in Pango's units, in whole pixels rounded up.
const fn whole_pixels_up(units: i32) -> i32 {
    (units + pango::SCALE - 1).div_euclid(pango::SCALE)
}

/// Draws `layout` with its top left at `at`, in `color`.
fn show(cairo: &cairo::Context, layout: &pango::Layout, at: (f64, f64), color: Color) {
    cairo.set_source_rgba(
        f64::from(color.red) / 255.0,
        f64::from(color.green) / 255.0,
        f64::from(color.blue) / 255.0,
        f64::from(color.alpha) / 255.0,
    );
    cairo.move_to(at.0, at.1);
    pangocairo::functions::show_layout(cairo, layout);
}

/// Returns what was drawn on `surface` as a pixmap.
///
/// Both hold premultiplied colors; cairo's pixels are 32-bit words with blue
/// in their lowest byte, and tiny-skia's are red, green, blue and alpha
/// bytes.
fn to_pixmap(surface: &mut cairo::ImageSurface) -> Option<Pixmap> {
    surface.flush();
    let width = u32::try_from(surface.width()).ok()?;
    let height = u32::try_from(surface.height()).ok()?;
    let stride = usize::try_from(surface.stride()).ok()?;
    let mut pixmap = Pixmap::new(width, height)?;
    let data = surface.data().ok()?;
    let row_bytes = usize::try_from(width).ok()? * 4;
    for (row, source) in pixmap
        .data_mut()
        .chunks_exact_mut(row_bytes)
        .zip(data.chunks(stride))
    {
        let words = source.as_chunks::<4>().0;
        for (pixel, word) in row.as_chunks_mut::<4>().0.iter_mut().zip(words) {
            let [blue, green, red, alpha] = u32::from_ne_bytes(*word).to_le_bytes();
            *pixel = [red, green, blue, alpha];
        }
    }
    Some(pixmap)
}

/// A line of text to draw, and where.
#[derive(Debug, Clone, Copy)]
struct Line<'text> {
    /// The line's characters, without the newline.
    text: &'text str,
    /// How it looks.
    style: &'text TextStyle,
    /// Where it goes; it is clipped to this.
    area: Rect,
    /// How many times larger than logical pixels its pixels are.
    scale: f32,
}

impl fmt::Debug for Typesetter {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("Typesetter")
            .field("dots_per_inch", &self.dots_per_inch)
            .finish_non_exhaustive()
    }
}

#[cfg(test)]
mod tests {
    use tiny_skia::PremultipliedColorU8;

    use super::*;

    #[test]
    fn justification_places_a_line_in_its_area() {
        assert!((Justify::Left.offset(40.0, 100) - 0.0).abs() < f32::EPSILON);
        assert!((Justify::Center.offset(40.0, 100) - 30.0).abs() < f32::EPSILON);
        assert!((Justify::Right.offset(40.0, 100) - 60.0).abs() < f32::EPSILON);
        assert!(
            (Justify::Center.offset(140.0, 100) - 0.0).abs() < f32::EPSILON,
            "text wider than its area starts at the left edge"
        );
    }

    /// A pixel rectangle's left, top, right and bottom columns and rows.
    type Bounds = (u32, u32, u32, u32);

    /// The bounds of the pixels `matches` selects.
    fn bounds(pixmap: &Pixmap, matches: impl Fn(PremultipliedColorU8) -> bool) -> Bounds {
        let mut found = (u32::MAX, u32::MAX, 0, 0);
        for y in 0..pixmap.height() {
            for x in 0..pixmap.width() {
                if pixmap.pixel(x, y).is_some_and(&matches) {
                    found = (
                        found.0.min(x),
                        found.1.min(y),
                        found.2.max(x),
                        found.3.max(y),
                    );
                }
            }
        }
        found
    }

    /// The test text's style: white bold letters with a black halo.
    fn haloed_style() -> TextStyle {
        TextStyle {
            font: Font {
                family: "DejaVu Sans".to_owned(),
                size_points: 12,
                weight: FontWeight::Bold,
                is_italic: false,
            },
            color: Color::WHITE,
            effect: TextEffect::Halo(Color::BLACK),
            justify: Justify::Left,
        }
    }

    /// Draws "I" in `area` of a gray canvas.
    ///
    /// It returns the bounds of the letter (nearly white pixels) and of its
    /// halo (nearly black ones).
    fn draw_haloed_letter(typesetter: &mut Typesetter, area: Rect) -> (Bounds, Bounds) {
        let mut target = Pixmap::new(60, 30).expect("the size is not empty");
        target.fill(tiny_skia::Color::from_rgba8(128, 128, 128, 255));
        typesetter.draw((&mut target, 1.0), "I", &haloed_style(), area);
        (
            bounds(&target, |pixel| pixel.red() >= 200),
            bounds(&target, |pixel| pixel.red() < 40),
        )
    }

    #[test]
    fn a_halo_surrounds_the_letters_evenly() {
        let mut typesetter = Typesetter::new(Typesetter::DEFAULT_DOTS_PER_INCH);
        let (letter, halo) = draw_haloed_letter(&mut typesetter, Rect::new(20, 5, 30, 20));
        let (left, top) = (letter.0 - halo.0, letter.1 - halo.1);
        let (right, bottom) = (halo.2 - letter.2, halo.3 - letter.3);
        assert!(left >= 1 && top >= 1, "the halo lies outside the letter");
        assert_eq!(left, right, "as much halo left as right");
        assert_eq!(top, bottom, "as much halo above as below");
    }

    #[test]
    fn an_effect_reaching_past_its_area_is_not_clipped() {
        let mut typesetter = Typesetter::new(Typesetter::DEFAULT_DOTS_PER_INCH);
        let mut target = Pixmap::new(60, 30).expect("the size is not empty");
        target.fill(tiny_skia::Color::from_rgba8(128, 128, 128, 255));
        // A shadow four pixels left of left-justified text lies partly left
        // of the area, which is where clipping would cut it off.
        let style = TextStyle {
            effect: TextEffect::Shadow {
                color: Color::BLACK,
                offset_x: -4,
                offset_y: 0,
            },
            ..haloed_style()
        };
        let area = Rect::new(20, 5, 30, 20);
        typesetter.draw((&mut target, 1.0), "I", &style, area);
        let shadow = bounds(&target, |pixel| pixel.red() < 40);
        assert!(
            i32::try_from(shadow.0).expect("the test's numbers fit the type") < area.x,
            "the shadow extends left of the area instead of being cut off"
        );
    }

    #[test]
    fn a_family_is_found_in_any_letter_case() {
        // Fluxbox styles write `dejavu sans` for `DejaVu Sans`; a family not
        // found would fall back to another, of other widths.
        let mut typesetter = Typesetter::new(Typesetter::DEFAULT_DOTS_PER_INCH);
        let font = |family: &str| Font {
            family: family.to_owned(),
            size_points: 12,
            weight: FontWeight::Normal,
            is_italic: false,
        };
        let text = "Workspace 1 iiiiWWWW";
        let mono = typesetter.text_width(text, &font("DejaVu Sans Mono"));
        let proportional = typesetter.text_width(text, &font("DejaVu Sans"));
        assert_ne!(mono, proportional, "the two families differ");
        assert_eq!(typesetter.text_width(text, &font("dejavu sans mono")), mono);
    }

    #[test]
    fn digits_sit_in_the_middle_of_a_taskbar_row() {
        // A clock: 8 point bold digits in a 20 pixel row, as the default
        // taskbar has them.
        let mut typesetter = Typesetter::new(Typesetter::DEFAULT_DOTS_PER_INCH);
        let style = TextStyle {
            font: Font {
                family: "DejaVu Sans".to_owned(),
                size_points: 8,
                weight: FontWeight::Bold,
                is_italic: false,
            },
            color: Color::WHITE,
            effect: TextEffect::None,
            justify: Justify::Left,
        };
        let mut pixmap = Pixmap::new(60, 20).expect("the size is not empty");
        typesetter.draw((&mut pixmap, 1.0), "23:15", &style, Rect::new(0, 0, 60, 20));
        let (_, top, _, bottom) = bounds(&pixmap, |pixel| pixel.alpha() > 128);
        let gap_above = top;
        let gap_below = 19 - bottom;
        assert!(
            gap_above.abs_diff(gap_below) <= 1,
            "{gap_above} rows above the digits and {gap_below} below"
        );
    }

    /// Returns how many pixels of `text` show when it is drawn into an area
    /// `padding` pixels taller than its line.
    ///
    /// The pixmap has room for all of it.
    fn inked_pixels(text: &str, padding: u32) -> usize {
        let mut typesetter = Typesetter::new(Typesetter::DEFAULT_DOTS_PER_INCH);
        let style = TextStyle {
            font: Font {
                family: "DejaVu Sans".to_owned(),
                size_points: 11,
                weight: FontWeight::Bold,
                is_italic: false,
            },
            color: Color::WHITE,
            effect: TextEffect::None,
            justify: Justify::Left,
        };
        let height = typesetter.line_height(&style.font) + padding;
        let mut pixmap = Pixmap::new(200, height + 8).expect("the size is not empty");
        typesetter.draw(
            (&mut pixmap, 1.0),
            text,
            &style,
            Rect::new(0, 4, 200, height),
        );
        (0..pixmap.height())
            .flat_map(|y| (0..pixmap.width()).map(move |x| (x, y)))
            .filter(|(x, y)| pixmap.pixel(*x, *y).is_some_and(|pixel| pixel.alpha() > 0))
            .count()
    }

    #[test]
    fn text_in_an_area_as_tall_as_its_line_is_not_cut_off() {
        // The underscore and the descenders reach the bottom of the line.
        let text = "window_list gpqy_";
        assert_eq!(
            inked_pixels(text, 0),
            inked_pixels(text, 10),
            "the same letters show with no room to spare as with plenty"
        );
    }

    #[test]
    fn a_fonts_height_holds_its_ascent_and_descent_and_grows_with_its_size() {
        let mut typesetter = Typesetter::new(Typesetter::DEFAULT_DOTS_PER_INCH);
        let font = |points| Font {
            family: "sans".to_owned(),
            size_points: points,
            weight: FontWeight::Normal,
            is_italic: false,
        };
        let (small, large) = (font(8), font(16));
        // The pixel size is the least a line needs; the ascent and descent
        // of any real font add up to more of it.
        assert!(typesetter.font_height(&small) >= typesetter.line_height(&small));
        assert!(typesetter.font_height(&large) > typesetter.font_height(&small));
    }
}
