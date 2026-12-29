//! Painting a laid-out panel: backgrounds, bevels, text and button pictures.
//!
//! This is the only code that turns styles into pixels; every panel goes
//! through it.

use tiny_skia::{
    FilterQuality, Paint, PathBuilder, Pattern, Pixmap, PixmapPaint, Rect as SkiaRect, SpreadMode,
    Stroke, Transform,
};

use crate::color::ToSkia;
use crate::color::{self, Color};
use crate::geometry::{Insets, Rect};
use crate::icon::{IconPlacement, WidgetIcon};
use crate::image::Image;
use crate::layout::{Content, Layout, Placed};
use crate::style::{BorderStyle, Style, WidgetState};
use crate::text::{Justify, TextEffect, TextStyle, Typesetter};
use crate::texture::render::{self, GradientImage};
use crate::texture::{Bevel, Fill, ImageFit, Texture};
use crate::widget::{Glyph, MarkSide, WidgetLook};

/// How tall the darker edge under a key's cap is, in logical pixels.
const KEYCAP_EDGE: f32 = 2.0;

/// How round the corners of a key's box are, in logical pixels.
const KEYCAP_RADIUS: f32 = 5.0;

/// A button picture's stroke width relative to its box: thin enough to stay
/// crisp at titlebar sizes.
const GLYPH_STROKE_WIDTH: f32 = 1.5;

/// A pixmap being painted: the one place styles become pixels.
///
/// What is laid out, and every length in a style, is in logical pixels; the
/// pixmap's own pixels are `scale` times as many, so that a panel on a
/// screen of a larger scale is painted at the resolution it is shown at.
/// Each drawing method takes logical rectangles and converts them.
#[derive(Debug)]
pub(crate) struct Canvas<'pixmap> {
    /// The pixels painted into.
    pixmap: &'pixmap mut Pixmap,
    /// How many of the pixmap's pixels make a logical one.
    scale: f32,
}

impl<'pixmap> Canvas<'pixmap> {
    /// Paints into `pixmap`, whose pixels are `scale` times as many as the
    /// logical pixels that are laid out.
    pub(crate) const fn new(pixmap: &'pixmap mut Pixmap, scale: f32) -> Self {
        Self { pixmap, scale }
    }

    /// Returns where `rect`, in logical pixels, is in the pixmap.
    ///
    /// Each edge is rounded to a pixel, so rectangles that met still do.
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_precision_loss,
        reason = "panel coordinates are far below 2^24"
    )]
    fn physical(&self, rect: Rect) -> Rect {
        let edge = |logical: i32| (logical as f32 * self.scale).round() as i32;
        let (left, top) = (edge(rect.x), edge(rect.y));
        let right = edge(rect.x.saturating_add_unsigned(rect.width));
        let bottom = edge(rect.y.saturating_add_unsigned(rect.height));
        Rect::new(
            left,
            top,
            u32::try_from(right - left).unwrap_or(0),
            u32::try_from(bottom - top).unwrap_or(0),
        )
    }

    /// Returns a length of `logical` pixels in the pixmap's pixels: a line
    /// that is there is never rounded away.
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        clippy::cast_precision_loss,
        reason = "lengths are a few pixels"
    )]
    fn pixels(&self, logical: u32) -> u32 {
        if logical == 0 {
            return 0;
        }
        ((logical as f32 * self.scale).round() as u32).max(1)
    }

    /// Paints every widget of `layout`, styled by `style`.
    ///
    /// `state_of` gives each placed widget's state, and whether the pointer is
    /// on it.
    pub(crate) fn paint<Hit: Copy>(
        &mut self,
        layout: &Layout<Hit>,
        style: &Style,
        typesetter: &mut Typesetter,
        state_of: impl Fn(&Placed<Hit>) -> (WidgetState, bool),
    ) {
        for placed in layout.placed() {
            let (state, is_hovered) = state_of(placed);
            let style = style.element_style_under_pointer(placed.element, state, is_hovered);
            if placed.has_background {
                self.fill_texture(&style.texture, placed.rect);
            }
            let mut inner = placed.rect.inset(style.padding);
            if placed.has_background
                && placed.element.has_border_of_its_own()
                && style.border.width > 0
            {
                self.draw_border(style.border, placed.rect);
                inner = inner.inset(Insets::uniform(style.border.width));
            }
            if let Some(icon) = &placed.icon {
                // An icon in the margin shares it with a mark there, so with
                // one the icon goes after the margin and the text after it.
                let has_mark_at_left = placed.mark.is_some() && placed.mark_side == MarkSide::Left;
                let (square, offset) = match icon.placement {
                    IconPlacement::InMargin if has_mark_at_left => (
                        WidgetIcon::square_in(placed.rect.without_left(style.padding.left)),
                        WidgetIcon::span(placed.rect.height),
                    ),
                    IconPlacement::InMargin => (
                        WidgetIcon::square_in_margin(placed.rect),
                        icon.text_offset(placed.rect.height, style.padding.left),
                    ),
                    IconPlacement::BeforeText => (
                        WidgetIcon::square_in(placed.rect),
                        icon.text_offset(placed.rect.height, style.padding.left),
                    ),
                };
                self.draw_icon(icon, square);
                inner = inner.without_left(offset);
            }
            if let Some(mark) = placed.mark {
                let side = placed.rect.height.min(placed.rect.width);
                // A little in from the edge, as an icon is.
                let gap = WidgetIcon::EDGE_GAP.min(placed.rect.width.saturating_sub(side));
                let offset = match placed.mark_side {
                    MarkSide::Left => i32::try_from(gap).expect("a small gap fits in i32"),
                    MarkSide::Right => i32::try_from(placed.rect.width - side - gap)
                        .expect("panel widths fit in i32"),
                };
                let square = Rect::new(placed.rect.x + offset, placed.rect.y, side, side);
                // A chosen item's check is the glyph color; a bullet is the
                // text's, as Fluxbox draws them.
                // The mark a submenu item or a chosen item has is the style's
                // in the item's state, so a hovered item may show another.
                let mark = if mark.is_submenu_mark() {
                    style
                        .bullet
                        .glyph(placed.mark_side)
                        .unwrap_or(Glyph::Submenu)
                } else if matches!(mark, Glyph::Check | Glyph::Tick) {
                    style.check.glyph()
                } else {
                    mark
                };
                let color = if matches!(mark, Glyph::Check | Glyph::Tick) {
                    style.glyph_color
                } else {
                    style.text.color
                };
                match style.glyph_images.get(mark) {
                    // The style's own picture, at its own size.
                    Some(image) => self.draw_centered(image, square),
                    None => self.draw_glyph(mark, color, square, style.text.effect),
                }
            }
            match &placed.content {
                Content::Background if placed.look == WidgetLook::Rule => {
                    self.fill_rect(placed.rect, style.separator());
                }
                Content::Text(text) if placed.look == WidgetLook::Keycap => {
                    self.draw_keycap_label(placed.rect, text, &style.text, typesetter);
                }
                Content::Text(text) if placed.look == WidgetLook::Dimmed => {
                    self.draw_dimmed_text(text, &style.text, inner, typesetter);
                }
                Content::Text(text) => {
                    let area = self.physical(inner);
                    typesetter.draw((self.pixmap, self.scale), text, &style.text, area);
                }
                Content::Glyph(glyph) => {
                    // A style may keep the maximize button as it is while the
                    // window is maximized.
                    let glyph = if *glyph == Glyph::Restore && !style.restore_glyph {
                        Glyph::Maximize
                    } else {
                        *glyph
                    };
                    // A style of images that has none for a button's other
                    // look (restore, unshade, stuck) keeps the one it has.
                    let image = style.glyph_images.get(glyph).or_else(|| {
                        glyph
                            .other_look_of()
                            .and_then(|usual| style.glyph_images.get(usual))
                    });
                    match image {
                        // A picture of the style's own is the whole button.
                        Some(image) => self.draw_stretched(image, placed.rect),
                        None => self.draw_glyph(glyph, style.glyph_color, inner, TextEffect::None),
                    }
                }
                Content::Background => {}
            }
        }
    }

    /// Draws `text` in `inner`, fainter than `style` says, with no outline.
    ///
    /// It is halfway to mid gray, so it is fainter whether it is light or
    /// dark.
    fn draw_dimmed_text(
        &mut self,
        text: &str,
        style: &TextStyle,
        inner: Rect,
        typesetter: &mut Typesetter,
    ) {
        let mut faint = style.clone();
        let halfway = |channel: u8| u8::midpoint(channel, 128);
        faint.color.red = halfway(faint.color.red);
        faint.color.green = halfway(faint.color.green);
        faint.color.blue = halfway(faint.color.blue);
        faint.effect = TextEffect::None;
        let area = self.physical(inner);
        typesetter.draw((self.pixmap, self.scale), text, &faint, area);
    }

    /// Fills `rect` with the solid `color`.
    fn fill_rect(&mut self, rect: Rect, color: Color) {
        if let Some(area) = self.physical(rect).to_skia() {
            let mut paint = Paint::default();
            paint.set_color(color.to_skia());
            self.pixmap
                .fill_rect(area, &paint, Transform::identity(), None);
        }
    }

    /// Draws `label` on a key's cap in `rect`, the cap in `text`'s color.
    ///
    /// Bold, centered, dark letters on a light cap and light on a dark one.
    fn draw_keycap_label(
        &mut self,
        rect: Rect,
        label: &str,
        text: &TextStyle,
        typesetter: &mut Typesetter,
    ) {
        let cap = text.color;
        self.draw_keycap(rect, cap);
        let is_light = u16::from(cap.red) + u16::from(cap.green) + u16::from(cap.blue) > 384;
        let mut letters = text.clone();
        letters.color = if is_light {
            Color::rgb(16, 16, 16)
        } else {
            Color::rgb(245, 245, 245)
        };
        letters.font.weight = crate::text::FontWeight::Bold;
        letters.justify = Justify::Center;
        letters.effect = TextEffect::None;
        let area = self.physical(rect);
        typesetter.draw((self.pixmap, self.scale), label, &letters, area);
    }

    /// Draws the cap of a key in `rect`: rounded, in `color`.
    ///
    /// A darker edge is under it, as a key has.
    fn draw_keycap(&mut self, rect: Rect, color: Color) {
        let rect = self.physical(rect);
        if rect.width == 0 || rect.height == 0 {
            return;
        }
        let edge = self.scale * KEYCAP_EDGE;
        #[expect(
            clippy::cast_precision_loss,
            reason = "panel coordinates are far below 2^24"
        )]
        let (left, top, width, height) = (
            rect.x as f32,
            rect.y as f32,
            rect.width as f32,
            rect.height as f32 - edge,
        );
        let radius = (self.scale * KEYCAP_RADIUS)
            .min(width / 2.0)
            .min(height / 2.0);
        let darker = |part: u8| part / 2;
        for (shift, shade) in [(edge, true), (0.0, false)] {
            let Some(path) = Self::rounded(left, top + shift, (width, height), radius) else {
                continue;
            };
            let mut paint = Paint::default();
            let (red, green, blue) = if shade {
                (darker(color.red), darker(color.green), darker(color.blue))
            } else {
                (color.red, color.green, color.blue)
            };
            paint.set_color_rgba8(red, green, blue, 255);
            paint.anti_alias = true;
            self.pixmap.fill_path(
                &path,
                &paint,
                tiny_skia::FillRule::Winding,
                Transform::identity(),
                None,
            );
        }
    }

    /// Returns the path of a rectangle with corners `radius` round, whose
    /// top left is at (`left`, `top`).
    fn rounded(
        left: f32,
        top: f32,
        (width, height): (f32, f32),
        radius: f32,
    ) -> Option<tiny_skia::Path> {
        // How far along each side a corner's curve starts, as a share of the
        // radius, for a cubic curve to be a quarter circle.
        const ARC: f32 = 0.552_284_8;
        let (right, bottom) = (left + width, top + height);
        let reach = radius * (1.0 - ARC);
        let mut path = PathBuilder::new();
        path.move_to(left + radius, top);
        path.line_to(right - radius, top);
        path.cubic_to(right - reach, top, right, top + reach, right, top + radius);
        path.line_to(right, bottom - radius);
        path.cubic_to(
            right,
            bottom - reach,
            right - reach,
            bottom,
            right - radius,
            bottom,
        );
        path.line_to(left + radius, bottom);
        path.cubic_to(
            left + reach,
            bottom,
            left,
            bottom - reach,
            left,
            bottom - radius,
        );
        path.line_to(left, top + radius);
        path.cubic_to(left, top + reach, left + reach, top, left + radius, top);
        path.close();
        path.finish()
    }

    /// Draws `icon` into `square`, resized to it beforehand
    /// ([`crate::Icon::pixels_at`]) rather than scaled as it is drawn.
    fn draw_icon(&mut self, icon: &WidgetIcon, square: Rect) {
        let square = self.physical(square);
        let Some(pixels) = icon.icon.pixels_at(square.width) else {
            return;
        };
        let paint = PixmapPaint {
            opacity: icon.emphasis.opacity(),
            ..PixmapPaint::default()
        };
        self.pixmap.draw_pixmap(
            square.x,
            square.y,
            pixels.as_ref().as_ref(),
            &paint,
            Transform::identity(),
            None,
        );
    }

    /// Fills `rect` with `texture`'s fill and bevel, as Fluxbox renders
    /// textures ([`crate::texture::render`]).
    fn fill_texture(&mut self, texture: &Texture, rect: Rect) {
        match &texture.fill {
            Fill::Parent => {}
            Fill::Image {
                image,
                fit: ImageFit::Stretch,
            } => self.draw_stretched(image, rect),
            Fill::Image {
                image,
                fit: ImageFit::Tile,
            } => self.draw_tiled(image, rect),
            &Fill::Solid(color) => {
                self.fill_rect(rect, color);
                self.draw_solid_bevel(texture.bevel, color, rect);
            }
            &Fill::Gradient {
                direction,
                from,
                to,
            } => {
                if rect.width == 0 || rect.height == 0 {
                    return;
                }
                // Rendered at the logical size, so its bevel is the pixel
                // Fluxbox's is, and stretched: a bevel line is a logical
                // pixel wide at any scale.
                let image = GradientImage::render(
                    direction,
                    (from, to),
                    texture.bevel,
                    (rect.width, rect.height),
                );
                self.draw_image(&image, self.physical(rect));
            }
        }
    }

    /// Draws `border`'s line along the inside of `rect`'s edges.
    fn draw_border(&mut self, border: BorderStyle, rect: Rect) {
        let rect = self.physical(rect);
        let width = self
            .pixels(border.width)
            .min(rect.width / 2)
            .min(rect.height / 2);
        if width == 0 {
            return;
        }
        let across = rect.width;
        let down = rect.height.saturating_sub(2 * width);
        let right = rect.x + i32::try_from(rect.width - width).unwrap_or(0);
        let bottom = rect.y + i32::try_from(rect.height - width).unwrap_or(0);
        let mut paint = Paint::default();
        paint.set_color(border.color.to_skia());
        for edge in [
            Rect::new(rect.x, rect.y, across, width),
            Rect::new(rect.x, bottom, across, width),
            Rect::new(
                rect.x,
                rect.y + i32::try_from(width).unwrap_or(0),
                width,
                down,
            ),
            Rect::new(
                right,
                rect.y + i32::try_from(width).unwrap_or(0),
                width,
                down,
            ),
        ] {
            if let Some(area) = edge.to_skia() {
                self.pixmap
                    .fill_rect(area, &paint, Transform::identity(), None);
            }
        }
    }

    /// Draws `picture` stretched to fill `rect`, smoothly.
    fn draw_stretched(&mut self, picture: &Image, rect: Rect) {
        let rect = self.physical(rect);
        self.stretch_into(picture, rect);
    }

    /// Draws `picture` stretched to fill `rect`, in the pixmap's pixels.
    #[expect(
        clippy::cast_precision_loss,
        reason = "pictures are at most a few thousand pixels across, and so are panels"
    )]
    fn stretch_into(&mut self, picture: &Image, rect: Rect) {
        let Some(area) = rect.to_skia() else {
            return;
        };
        let scale_x = rect.width as f32 / picture.width() as f32;
        let scale_y = rect.height as f32 / picture.height() as f32;
        let paint = Paint {
            shader: Pattern::new(
                picture.as_pixmap(),
                SpreadMode::Pad,
                FilterQuality::Bilinear,
                1.0,
                Transform::from_scale(scale_x, scale_y)
                    .post_translate(rect.x as f32, rect.y as f32),
            ),
            ..Paint::default()
        };
        self.pixmap
            .fill_rect(area, &paint, Transform::identity(), None);
    }

    /// Draws `picture` at its own size, in the middle of `rect`.
    fn draw_centered(&mut self, picture: &Image, rect: Rect) {
        let rect = self.physical(rect);
        // Its own size is in logical pixels, so it is larger at a larger scale.
        let (width, height) = (self.pixels(picture.width()), self.pixels(picture.height()));
        let offset = |space: u32, own: u32| {
            i32::try_from(space).unwrap_or(0) / 2 - i32::try_from(own).unwrap_or(0) / 2
        };
        let placed = Rect::new(
            rect.x + offset(rect.width, width),
            rect.y + offset(rect.height, height),
            width,
            height,
        );
        self.stretch_into(picture, placed);
    }

    /// Draws `picture` at its own size, repeated across `rect` from its top
    /// left corner.
    #[expect(
        clippy::cast_precision_loss,
        reason = "panel coordinates are far below 2^24"
    )]
    fn draw_tiled(&mut self, picture: &Image, rect: Rect) {
        let rect = self.physical(rect);
        let Some(area) = rect.to_skia() else {
            return;
        };
        let paint = Paint {
            shader: Pattern::new(
                picture.as_pixmap(),
                SpreadMode::Repeat,
                self.scaling_filter(),
                1.0,
                Transform::from_scale(self.scale, self.scale)
                    .post_translate(rect.x as f32, rect.y as f32),
            ),
            ..Paint::default()
        };
        self.pixmap
            .fill_rect(area, &paint, Transform::identity(), None);
    }

    /// Draws `image` over `rect`, in the pixmap's pixels.
    fn draw_image(&mut self, image: &GradientImage, rect: Rect) {
        if self.copy_image(image, rect).is_none() {
            self.stretch_image(image, rect);
        }
    }

    /// Copies `image` over `rect`: what [`Self::stretch_image`] draws, many
    /// times faster.
    ///
    /// None, with nothing drawn, unless the image is solid, each of its pixels
    /// covers a whole number of the pixmap's, and `rect` is inside the pixmap.
    fn copy_image(&mut self, image: &GradientImage, rect: Rect) -> Option<()> {
        let to_index = |value: u32| usize::try_from(value).ok();
        let (left, top) = (usize::try_from(rect.x).ok()?, usize::try_from(rect.y).ok()?);
        let (width, height) = (to_index(rect.width)?, to_index(rect.height)?);
        let (columns, rows) = (to_index(image.width)?, to_index(image.height)?);
        let stride = to_index(self.pixmap.width())?;
        let is_whole = width.is_multiple_of(columns) && height.is_multiple_of(rows);
        let is_inside = left + width <= stride && top + height <= to_index(self.pixmap.height())?;
        let is_solid = image.pixels.iter().all(|color| color.alpha == u8::MAX);
        if width == 0 || height == 0 || !is_whole || !is_inside || !is_solid {
            return None;
        }
        let (across, down) = (width / columns, height / rows);
        let targets = self.pixmap.pixels_mut();
        for (row, colors) in image.pixels.chunks_exact(columns).enumerate() {
            let start = (top + row * down) * stride + left;
            let line = start..start + width;
            for (target, color) in targets[line.clone()].chunks_exact_mut(across).zip(colors) {
                target.fill(
                    tiny_skia::ColorU8::from_rgba(color.red, color.green, color.blue, color.alpha)
                        .premultiply(),
                );
            }
            for again in 1..down {
                targets.copy_within(line.clone(), start + again * stride);
            }
        }
        Some(())
    }

    /// Draws `image` stretched to `rect`, in the pixmap's pixels.
    fn stretch_image(&mut self, image: &GradientImage, rect: Rect) {
        let Some(pixmap) = color::to_pixmap(image.width, image.height, &image.pixels) else {
            return;
        };
        // Stretched to `rect`, which is the size of the image at scale 1.
        let (Some(area), true) = (rect.to_skia(), image.width > 0 && image.height > 0) else {
            return;
        };
        #[expect(
            clippy::cast_precision_loss,
            reason = "panel coordinates are far below 2^24"
        )]
        let paint = Paint {
            shader: Pattern::new(
                pixmap.as_ref(),
                SpreadMode::Pad,
                self.scaling_filter(),
                1.0,
                Transform::from_scale(
                    rect.width as f32 / image.width as f32,
                    rect.height as f32 / image.height as f32,
                )
                .post_translate(rect.x as f32, rect.y as f32),
            ),
            ..Paint::default()
        };
        self.pixmap
            .fill_rect(area, &paint, Transform::identity(), None);
    }

    /// Returns how pictures are scaled to the pixmap.
    ///
    /// They go pixel for pixel at a whole scale, which keeps a bevel's lines
    /// crisp, and smoothly between.
    fn scaling_filter(&self) -> FilterQuality {
        if (self.scale - self.scale.round()).abs() < f32::EPSILON {
            FilterQuality::Nearest
        } else {
            FilterQuality::Bilinear
        }
    }

    /// Draws a solid area's bevel: its edges in `color` made lighter and darker.
    ///
    /// It is as Fluxbox's `drawBevelRectangle` draws them, the bottom and
    /// right first, then the top and left over their corners.
    fn draw_solid_bevel(&mut self, bevel: Bevel, color: Color, rect: Rect) {
        let rect = self.physical(rect);
        let line = self.pixels(1);
        let (light, dark) = (render::lightened(color), render::darkened(color));
        let (top_left, bottom_right) = match bevel {
            Bevel::Flat => return,
            Bevel::Raised => (light, dark),
            Bevel::Sunken => (dark, light),
        };
        if rect.width < 2 * line || rect.height < 2 * line {
            return;
        }
        let thick = i32::try_from(line).expect("a line is a few pixels");
        let right = rect.x + i32::try_from(rect.width).expect("panel widths fit in i32") - thick;
        let bottom = rect.y + i32::try_from(rect.height).expect("panel heights fit in i32") - thick;
        let edges = [
            (Rect::new(rect.x, bottom, rect.width, line), bottom_right),
            (Rect::new(right, rect.y, line, rect.height), bottom_right),
            (Rect::new(rect.x, rect.y, rect.width, line), top_left),
            (Rect::new(rect.x, rect.y, line, rect.height), top_left),
        ];
        for (edge, color) in edges {
            if let Some(edge) = edge.to_skia() {
                let mut paint = Paint::default();
                paint.set_color(color.to_skia());
                self.pixmap
                    .fill_rect(edge, &paint, Transform::identity(), None);
            }
        }
    }

    /// Returns the filled shape of `glyph` in the square of `side` at `left`, `top`.
    ///
    /// An arrow's is a triangle, half as wide as tall, pointing its way, and a
    /// check's a square, half as wide as the square, as Fluxbox marks a chosen
    /// menu item. `None` for a glyph that is stroked.
    fn filled(glyph: Glyph, left: f32, top: f32, side: f32) -> Option<tiny_skia::Path> {
        // Fluxbox's bullet triangle is a third of the square, centered.
        let third = side / 3.0;
        let (middle_x, middle_y) = (left + side / 2.0, top + side / 2.0);
        // Fluxbox's toolbar arrow (FbDrawable::drawTriangle at its default
        // toolbar.button.scale, 250): as wide as tall, two fifths of the
        // button, cut to an even number of pixels, centered; 8 in 20, as
        // measured on Fluxbox itself.
        let arrow = (side * 100.0 / 250.0 / 2.0).floor() * 2.0;
        let (tip, base, half_height) = match glyph {
            Glyph::ArrowLeft => (middle_x - arrow / 2.0, middle_x + arrow / 2.0, arrow / 2.0),
            Glyph::ArrowRight => (middle_x + arrow / 2.0, middle_x - arrow / 2.0, arrow / 2.0),
            Glyph::BulletRight => (middle_x + third / 2.0, middle_x - third / 2.0, third / 2.0),
            Glyph::BulletLeft => (middle_x - third / 2.0, middle_x + third / 2.0, third / 2.0),
            Glyph::BulletDiamond => {
                let mut path = PathBuilder::new();
                path.move_to(middle_x - 3.0, middle_y);
                path.line_to(middle_x, middle_y - 3.0);
                path.line_to(middle_x + 3.0, middle_y);
                path.line_to(middle_x, middle_y + 3.0);
                path.close();
                return path.finish();
            }
            Glyph::Check => {
                let quarter = side / 4.0;
                return Some(PathBuilder::from_rect(SkiaRect::from_xywh(
                    left + quarter,
                    top + quarter,
                    side / 2.0,
                    side / 2.0,
                )?));
            }
            Glyph::Close
            | Glyph::Maximize
            | Glyph::Restore
            | Glyph::Minimize
            | Glyph::Shade
            | Glyph::Unshade
            | Glyph::Stick
            | Glyph::Stuck
            | Glyph::Menu
            | Glyph::Submenu
            | Glyph::BulletSquare
            | Glyph::BulletChevron
            | Glyph::BulletDoubleChevron
            | Glyph::Tick => {
                return None;
            }
        };
        let mut path = PathBuilder::new();
        path.move_to(tip, middle_y);
        path.line_to(base, middle_y - half_height);
        path.line_to(base, middle_y + half_height);
        path.close();
        path.finish()
    }

    /// Returns the lines that stroke `glyph` in the square of `side` at `left`, `top`.
    ///
    /// A logical pixel is `unit` of the pixmap's. Empty for a glyph that is
    /// filled instead.
    fn strokes(glyph: Glyph, left: f32, top: f32, side: f32, unit: f32) -> PathBuilder {
        let (right, bottom) = (left + side, top + side);
        let mut path = PathBuilder::new();
        match glyph {
            Glyph::Close => {
                path.move_to(left, top);
                path.line_to(right, bottom);
                path.move_to(right, top);
                path.line_to(left, bottom);
            }
            Glyph::Maximize => {
                path.push_rect(
                    SkiaRect::from_ltrb(left, top, right, bottom)
                        .expect("a square of positive side"),
                );
                // Fluxbox's maximize box has a heavier top edge, like a titlebar.
                path.move_to(left, top + unit);
                path.line_to(right, top + unit);
            }
            Glyph::Restore => {
                // Two boxes of the same size and the same lines, the one
                // behind up and to the right: the front box whole, the back one
                // only where it shows. Their top edges are plain (no heavier
                // second line, as the maximize box has), so the first row of
                // each box's inside stays clean pixels, not a blend of its
                // borders.
                let offset = (side * 0.3).round().max(2.0 * unit);
                path.push_rect(
                    SkiaRect::from_ltrb(left, top + offset, right - offset, bottom)
                        .expect("a box of positive size"),
                );
                path.move_to(left + offset, top + offset);
                path.line_to(left + offset, top);
                path.line_to(right, top);
                path.line_to(right, bottom - offset);
                path.line_to(right - offset, bottom - offset);
            }
            Glyph::Minimize => {
                path.move_to(left, bottom);
                path.line_to(right, bottom);
            }
            Glyph::Shade => {
                path.move_to(left, top);
                path.line_to(right, top);
            }
            Glyph::Unshade => {
                // The bar, and the window's body let down under it.
                path.move_to(left, top);
                path.line_to(right, top);
                path.move_to(left, top + side * 0.5);
                path.line_to(right - side * 0.25, top + side * 0.5);
            }
            Glyph::Stick => {
                let middle = side / 4.0;
                path.push_rect(
                    SkiaRect::from_xywh(left + middle, top + middle, side / 2.0, side / 2.0)
                        .expect("a square of positive side"),
                );
            }
            Glyph::Stuck => {
                // The square of the stick button, crossed: it is pinned.
                let middle = side / 4.0;
                let (near, far) = (middle, side - middle);
                path.push_rect(
                    SkiaRect::from_xywh(left + middle, top + middle, side / 2.0, side / 2.0)
                        .expect("a square of positive side"),
                );
                path.move_to(left + near, top + near);
                path.line_to(left + far, top + far);
                path.move_to(left + far, top + near);
                path.line_to(left + near, top + far);
            }
            Glyph::Menu => {
                for row in [0.0, 0.5, 1.0] {
                    path.move_to(left, top + side * row);
                    path.line_to(right, top + side * row);
                }
            }
            Glyph::BulletSquare => {
                // A one-pixel outline, half the square, as Fluxbox's.
                let quarter = (side / 4.0).floor() + 0.5;
                if let Some(square) =
                    SkiaRect::from_xywh(left + quarter, top + quarter, side / 2.0, side / 2.0)
                {
                    path.push_rect(square);
                }
            }
            Glyph::BulletChevron => Self::chevron(&mut path, left, top, side, 0.0),
            Glyph::BulletDoubleChevron => {
                Self::chevron(&mut path, left, top, side, -0.14);
                Self::chevron(&mut path, left, top, side, 0.14);
            }
            Glyph::Tick => {
                path.move_to(left + side * 0.28, top + side * 0.56);
                path.line_to(left + side * 0.42, top + side * 0.7);
                path.line_to(left + side * 0.75, top + side * 0.3);
            }
            Glyph::Submenu
            | Glyph::ArrowLeft
            | Glyph::ArrowRight
            | Glyph::Check
            | Glyph::BulletRight
            | Glyph::BulletLeft
            | Glyph::BulletDiamond => {}
        }
        path
    }

    /// Adds a chevron (`>`) to `path`, `shift` of the square to the right of
    /// the middle.
    fn chevron(path: &mut PathBuilder, left: f32, top: f32, side: f32, shift: f32) {
        let x = left + side * (0.46 + shift);
        path.move_to(x - side * 0.12, top + side * 0.3);
        path.line_to(x + side * 0.1, top + side * 0.5);
        path.line_to(x - side * 0.12, top + side * 0.7);
    }

    /// Draws `glyph` in `color`, centered in the largest square inside `rect`,
    /// with the text `effect` of the style behind it.
    ///
    /// An outline round it, or a shadow beside it.
    fn draw_glyph(&mut self, glyph: Glyph, color: Color, rect: Rect, effect: TextEffect) {
        let rect = self.physical(rect);
        let side = rect.width.min(rect.height);
        if side == 0 {
            return;
        }
        #[expect(
            clippy::cast_precision_loss,
            reason = "panel coordinates are far below 2^24"
        )]
        let (left, top, side) = (
            rect.x as f32 + (rect.width - side) as f32 / 2.0,
            rect.y as f32 + (rect.height - side) as f32 / 2.0,
            side as f32,
        );
        let filled = Self::filled(glyph, left, top, side);
        let strokes = if filled.is_none() {
            Self::strokes(glyph, left, top, side, self.scale).finish()
        } else {
            None
        };
        // A chevron and a tick are bolder: they are marks to read.
        let width = self.scale
            * if matches!(
                glyph,
                Glyph::BulletChevron | Glyph::BulletDoubleChevron | Glyph::Tick
            ) {
                2.0
            } else {
                GLYPH_STROKE_WIDTH
            };
        match effect {
            TextEffect::None => {}
            TextEffect::Halo(halo) => {
                self.paint_glyph(
                    (filled.as_ref(), strokes.as_ref()),
                    halo,
                    (
                        if filled.is_some() {
                            2.0 * self.scale
                        } else {
                            width + 2.0 * self.scale
                        },
                        true,
                    ),
                    (0.0, 0.0),
                );
            }
            TextEffect::Shadow {
                color: shadow,
                offset_x,
                offset_y,
            } => {
                self.paint_glyph(
                    (filled.as_ref(), strokes.as_ref()),
                    shadow,
                    (width, false),
                    (
                        f32::from(offset_x) * self.scale,
                        f32::from(offset_y) * self.scale,
                    ),
                );
            }
        }
        self.paint_glyph(
            (filled.as_ref(), strokes.as_ref()),
            color,
            (width, false),
            (0.0, 0.0),
        );
    }

    /// Paints a glyph's path, `filled` or `strokes`, in `color`, moved by `offset`.
    ///
    /// A filled one is filled, and with `is_outline` also stroked to `width`,
    /// which makes the halo; a stroked one is stroked to `width`.
    fn paint_glyph(
        &mut self,
        (filled, strokes): (Option<&tiny_skia::Path>, Option<&tiny_skia::Path>),
        color: Color,
        (width, is_outline): (f32, bool),
        offset: (f32, f32),
    ) {
        let mut paint = Paint::default();
        paint.set_color(color.to_skia());
        paint.anti_alias = true;
        let transform = Transform::from_translate(offset.0, offset.1);
        let stroke = Stroke {
            width,
            line_cap: tiny_skia::LineCap::Round,
            line_join: tiny_skia::LineJoin::Round,
            ..Stroke::default()
        };
        if let Some(arrow) = filled {
            if is_outline {
                self.pixmap
                    .stroke_path(arrow, &paint, &stroke, transform, None);
            } else {
                self.pixmap
                    .fill_path(arrow, &paint, tiny_skia::FillRule::Winding, transform, None);
            }
        }
        if let Some(path) = strokes {
            self.pixmap
                .stroke_path(path, &paint, &stroke, transform, None);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::texture::GradientDirection;

    #[test]
    fn a_copied_gradient_is_the_one_stretching_draws() {
        let colors = (Color::rgb(12, 90, 201), Color::rgb(240, 7, 33));
        for direction in [
            GradientDirection::Horizontal,
            GradientDirection::Vertical,
            GradientDirection::Diagonal,
            GradientDirection::CrossDiagonal,
        ] {
            for bevel in [Bevel::Flat, Bevel::Raised, Bevel::Sunken] {
                for scale in [1_u8, 2, 3] {
                    let image = GradientImage::render(direction, colors, bevel, (23, 9));
                    let rect = Rect::new(4, 2, 23 * u32::from(scale), 9 * u32::from(scale));
                    let [mut copied, mut stretched] = [(); 2].map(|()| {
                        let mut pixmap = Pixmap::new(80, 40).expect("a pixmap");
                        pixmap.fill(tiny_skia::Color::from_rgba8(1, 200, 3, 90));
                        pixmap
                    });
                    Canvas::new(&mut copied, f32::from(scale))
                        .copy_image(&image, rect)
                        .expect("a solid image at a whole scale is copied");
                    Canvas::new(&mut stretched, f32::from(scale)).stretch_image(&image, rect);
                    assert!(
                        copied == stretched,
                        "{direction:?} {bevel:?} at scale {scale}"
                    );
                }
            }
        }
    }

    #[test]
    fn what_cannot_be_copied_is_left_to_stretching() {
        let solid = (Color::BLACK, Color::WHITE);
        let clear = (Color::rgba(0, 0, 0, 100), Color::WHITE);
        let render = |colors| {
            GradientImage::render(GradientDirection::Vertical, colors, Bevel::Flat, (8, 8))
        };
        let mut pixmap = Pixmap::new(20, 20).expect("a pixmap");
        let mut canvas = Canvas::new(&mut pixmap, 1.0);
        let refused = [
            (render(solid), Rect::new(0, 0, 10, 10), "a part of a pixel"),
            (render(solid), Rect::new(-1, 0, 8, 8), "off the left"),
            (render(solid), Rect::new(16, 0, 8, 8), "off the right"),
            (render(solid), Rect::new(0, 16, 8, 8), "off the bottom"),
            (render(clear), Rect::new(0, 0, 8, 8), "see-through"),
        ];
        for (image, rect, why) in refused {
            assert!(canvas.copy_image(&image, rect).is_none(), "{why}");
        }
        assert!(pixmap.pixels().iter().all(|pixel| pixel.alpha() == 0));
    }
}
