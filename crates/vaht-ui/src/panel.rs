//! A rectangle vaht draws itself: one type for frames, taskbars and menus.
//!
//! A [`Panel`] owns its [`PanelContent`] and does everything else: it lays
//! the content's widgets out, paints them with the style, finds the widget
//! under a point, and tracks which one the pointer holds down. Content types
//! only describe what they show (01 §6). The panel repaints only when
//! something changed; [`Panel::generation`] tells a compositor when the
//! pixels are new. A panel's corners can be rounded ([`Panel::set_corners`]):
//! what lies outside them is clear.

use tiny_skia::Pixmap;

use crate::canvas::Canvas;
use crate::corner::CornerRadii;
use crate::geometry::{Point, Rect, Size};
use crate::layout::{Layout, Space};
use crate::style::{Style, WidgetState};
use crate::text::Typesetter;
use crate::widget::Widget;

/// What a panel shows; implemented by window frames, the taskbar, menus.
pub trait PanelContent {
    /// What clicking one of the content's widgets reports.
    type Hit: Copy + Eq + std::fmt::Debug;

    /// Builds the widget tree for the content's current state.
    fn build(&self) -> Widget<Self::Hit>;

    /// Returns the state every widget is drawn in unless it is pressed.
    fn state(&self) -> WidgetState;
}

/// A panel: content, its layout, its pixels, and the pointer's grip on it.
#[derive(Debug)]
pub struct Panel<Content: PanelContent> {
    /// What it shows.
    content: Content,
    /// Its size in logical pixels, which its widgets are laid out in.
    size: Size,
    /// How many of its own pixels (what it paints) make a logical one.
    ///
    /// A panel on a screen of a larger scale is painted larger, so it is sharp.
    scale: f64,
    /// How round its corners are.
    corners: CornerRadii,
    /// Where each widget is; `None` until the next paint lays it out.
    layout: Option<Layout<Content::Hit>>,
    /// The painted pixels; `None` while the panel has no area.
    pixels: Option<Pixmap>,
    /// The widget the pointer is holding down.
    pressed: Option<Content::Hit>,
    /// The widget drawn pressed with no pointer holding it, as a button is
    /// while the menu it opened is up.
    held: Option<Content::Hit>,
    /// The button the pointer is on.
    hovered: Option<Content::Hit>,
    /// Whether the pixels are out of date.
    is_dirty: bool,
    /// Counts repaints, so a compositor knows when to upload again.
    generation: u64,
}

impl<Content: PanelContent> Panel<Content> {
    /// Creates a panel of `size` showing `content`.
    pub const fn new(content: Content, size: Size) -> Self {
        Self {
            content,
            size,
            scale: 1.0,
            corners: CornerRadii::SQUARE,
            layout: None,
            pixels: None,
            pressed: None,
            held: None,
            hovered: None,
            is_dirty: true,
            generation: 0,
        }
    }

    /// Returns what the panel shows.
    pub const fn content(&self) -> &Content {
        &self.content
    }

    /// Returns the panel's size.
    pub const fn size(&self) -> Size {
        self.size
    }

    /// Returns how many pixels of the painted image make a logical one.
    pub const fn scale(&self) -> f64 {
        self.scale
    }

    /// Paints the panel with `scale` pixels to a logical one from now on.
    ///
    /// That is a screen's scale for a panel shown on it: what is laid out, hit
    /// and sized stays in logical pixels, and only the image is larger.
    pub fn set_scale(&mut self, scale: f64) {
        #[expect(
            clippy::float_cmp,
            reason = "a scale that is what it was, exactly, changes nothing"
        )]
        if scale != self.scale {
            self.scale = scale;
            self.invalidate();
        }
    }

    /// Returns the size of the painted image: the panel's size times its
    /// scale, each rounded to a pixel.
    #[must_use]
    pub fn pixel_size(&self) -> Size {
        #[expect(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            reason = "a panel's size is far below u32::MAX"
        )]
        let scaled = |logical: u32| {
            if logical == 0 {
                0
            } else {
                ((f64::from(logical) * self.scale).round() as u32).max(1)
            }
        };
        Size::new(scaled(self.size.width), scaled(self.size.height))
    }

    /// Returns the painted pixels, if the panel has been painted and has an
    /// area: [`Panel::pixel_size`] large.
    pub const fn pixels(&self) -> Option<&Pixmap> {
        self.pixels.as_ref()
    }

    /// Returns a number that changes whenever the pixels change.
    pub const fn generation(&self) -> u64 {
        self.generation
    }

    /// Returns what clicking at `point` would report, as of the last paint.
    pub fn hit_at(&self, point: Point) -> Option<Content::Hit> {
        self.layout.as_ref()?.hit_at(point)
    }

    /// Returns where the widget reporting `hit` is, in the panel's pixels,
    /// as last laid out.
    pub fn area_of(&self, hit: Content::Hit) -> Option<Rect>
    where
        Content::Hit: PartialEq,
    {
        self.layout
            .as_ref()?
            .placed()
            .iter()
            .find(|placed| placed.hit == Some(hit))
            .map(|placed| placed.rect)
    }

    /// Returns the widget the pointer is holding down.
    pub const fn pressed(&self) -> Option<Content::Hit> {
        self.pressed
    }

    /// Changes the content; the panel is laid out and painted again.
    pub fn update(&mut self, change: impl FnOnce(&mut Content)) {
        change(&mut self.content);
        self.invalidate();
    }

    /// Changes the content with `change`, which returns whether it changed
    /// anything.
    ///
    /// Only then is the panel laid out and painted again. It returns what
    /// `change` did.
    pub fn update_if(&mut self, change: impl FnOnce(&mut Content) -> bool) -> bool {
        let changed = change(&mut self.content);
        if changed {
            self.invalidate();
        }
        changed
    }

    /// Resizes the panel.
    pub fn resize(&mut self, size: Size) {
        if size != self.size {
            self.size = size;
            self.invalidate();
        }
    }

    /// Rounds the panel's corners by `corners`.
    pub fn set_corners(&mut self, corners: CornerRadii) {
        if corners != self.corners {
            self.corners = corners;
            self.invalidate();
        }
    }

    /// Holds down the widget at `point`, if it can be clicked; returns it.
    pub fn press(&mut self, point: Point) -> Option<Content::Hit> {
        let hit = self.hit_at(point);
        self.set_pressed(hit);
        hit
    }

    /// Lets go: returns the widget that was held, if the pointer is still on
    /// it. That is a click; letting go elsewhere cancels it.
    pub fn release(&mut self, point: Point) -> Option<Content::Hit> {
        let pressed = self.pressed;
        self.set_pressed(None);
        pressed.filter(|held| self.hit_at(point) == Some(*held))
    }

    /// Notes where the pointer is, at `point` in the panel (none: not on it).
    ///
    /// Returns whether the button it is on changed, which needs painting again.
    pub fn hover(&mut self, point: Option<Point>) -> bool {
        let hit = point.and_then(|point| self.button_hit_at(point));
        if hit == self.hovered {
            return false;
        }
        self.hovered = hit;
        self.invalidate();
        true
    }

    /// Returns what clicking at `point` would report, if it is a button.
    fn button_hit_at(&self, point: Point) -> Option<Content::Hit> {
        let layout = self.layout.as_ref()?;
        let hit = layout.hit_at(point)?;
        layout
            .placed()
            .iter()
            .any(|placed| placed.is_button && placed.hit == Some(hit))
            .then_some(hit)
    }

    /// Draws the button `hit` pressed until it is given none, whatever the
    /// pointer does.
    ///
    /// It returns whether that changed what is drawn.
    pub fn hold(&mut self, hit: Option<Content::Hit>) -> bool {
        if hit == self.held {
            return false;
        }
        self.held = hit;
        self.invalidate();
        true
    }

    /// Lays out and paints the panel if anything changed; returns whether it
    /// did.
    pub fn paint(&mut self, style: &Style, typesetter: &mut Typesetter) -> bool {
        // A panel is painted at the scale of the screen it is shown on, which
        // the typesetter it is painted with says.
        self.set_scale(typesetter.scale());
        if !self.is_dirty {
            return false;
        }
        self.is_dirty = false;
        let layout = Self::lay_out(&self.content, self.size, style, typesetter);
        let image = self.pixel_size();
        // The last paint's pixels are reused when the size is the same, as it
        // is for most repaints (hover, a new title), cleared to how a new
        // pixmap starts.
        self.pixels = match self.pixels.take() {
            Some(mut pixels)
                if (pixels.width(), pixels.height()) == (image.width, image.height) =>
            {
                pixels.fill(tiny_skia::Color::TRANSPARENT);
                Some(pixels)
            }
            Some(_) | None => Pixmap::new(image.width, image.height),
        };
        if let Some(pixels) = &mut self.pixels {
            let base = self.content.state();
            let (pressed, held, hovered) = (self.pressed, self.held, self.hovered);
            #[expect(
                clippy::cast_possible_truncation,
                reason = "a scale is a small number of pixels to one"
            )]
            let scale = self.scale as f32;
            Canvas::new(pixels, scale).paint(&layout, style, typesetter, |placed| {
                let is_button = placed.is_button && placed.hit.is_some();
                if is_button && (placed.hit == pressed || placed.hit == held) {
                    (WidgetState::Pressed, false)
                } else {
                    (
                        placed.state.unwrap_or(base),
                        is_button && placed.hit == hovered,
                    )
                }
            });
            self.corners.scaled(self.scale).cut(pixels);
        }
        self.layout = Some(layout);
        self.generation += 1;
        true
    }

    /// Returns where each widget of `content` goes in a panel of `size`, as `style` styles it.
    ///
    /// It is what painting lays out, and what content can try before settling
    /// on its shape.
    pub fn lay_out(
        content: &Content,
        size: Size,
        style: &Style,
        typesetter: &mut Typesetter,
    ) -> Layout<Content::Hit> {
        let root = content.build();
        let mut fit_width = |text: &str, element| {
            // The fitted width is the text's, plus the element's padding in
            // the content's normal state.
            let style = style.element_style(element, content.state());
            typesetter.text_width(text, &style.text.font) + style.padding.horizontal()
        };
        // A row or column keeps its element's padding free around its parts
        // and its spacing between them.
        let mut space = |element: crate::style::StyleElement| {
            if !element.is_bar_of_parts() {
                return Space::default();
            }
            let style = style.element_style(element, content.state());
            Space {
                inset: style.padding,
                gap: style.spacing,
            }
        };
        Layout::with_space(&root, Rect::from_size(size), &mut fit_width, &mut space)
    }

    /// Marks the panel for laying out and painting again.
    pub fn invalidate(&mut self) {
        self.is_dirty = true;
    }

    /// Holds `hit` down (or nothing), repainting if that changes anything.
    fn set_pressed(&mut self, hit: Option<Content::Hit>) {
        if hit != self.pressed {
            self.pressed = hit;
            self.invalidate();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::style::StyleElement;
    use crate::widget::Glyph;

    /// What clicking the test titlebar can report.
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    enum TitlebarHit {
        Label,
        Close,
    }

    /// A titlebar with a title and a close button.
    struct Titlebar {
        title: String,
        is_focused: bool,
    }

    impl PanelContent for Titlebar {
        type Hit = TitlebarHit;

        fn build(&self) -> Widget<TitlebarHit> {
            Widget::row(
                StyleElement::Titlebar,
                vec![
                    Widget::text(StyleElement::Label, self.title.clone())
                        .with_size(crate::widget::SizePolicy::Fill { weight: 1 })
                        .with_hit(TitlebarHit::Label),
                    Widget::glyph(StyleElement::Button, Glyph::Close)
                        .with_button(TitlebarHit::Close),
                ],
            )
        }

        fn state(&self) -> WidgetState {
            if self.is_focused {
                WidgetState::Focused
            } else {
                WidgetState::Unfocused
            }
        }
    }

    /// A painted 200 by 20 titlebar panel.
    fn painted_titlebar(typesetter: &mut Typesetter) -> Panel<Titlebar> {
        let mut panel = Panel::new(
            Titlebar {
                title: "kitty: ~/scm".to_owned(),
                is_focused: true,
            },
            Size::new(200, 20),
        );
        assert!(panel.paint(&Style::built_in(), typesetter));
        panel
    }

    /// The test titlebar, painted in `style`.
    fn painted_titlebar_in(style: &Style, typesetter: &mut Typesetter) -> Panel<Titlebar> {
        let mut panel = Panel::new(
            Titlebar {
                title: "kitty: ~/scm".to_owned(),
                is_focused: true,
            },
            Size::new(200, 20),
        );
        assert!(panel.paint(style, typesetter));
        panel
    }

    /// The color of the pixel at `x`, `y`.
    fn pixel(panel: &Panel<Titlebar>, x: u32, y: u32) -> (u8, u8, u8) {
        let pixel = panel
            .pixels()
            .and_then(|pixels| pixels.pixel(x, y))
            .expect("the panel is painted and the pixel inside it");
        (pixel.red(), pixel.green(), pixel.blue())
    }

    /// A panel of one line of text, drawn dimmed or not.
    struct Line(bool);

    impl PanelContent for Line {
        type Hit = ();

        fn build(&self) -> Widget<()> {
            let text = Widget::text(StyleElement::Label, "not responding");
            Widget::row(
                StyleElement::Titlebar,
                vec![if self.0 { text.with_dimmed() } else { text }],
            )
        }

        fn state(&self) -> WidgetState {
            WidgetState::Focused
        }
    }

    #[test]
    fn dimmed_text_is_fainter_than_plain_text() {
        let mut typesetter = Typesetter::new(Typesetter::DEFAULT_DOTS_PER_INCH);
        let style = Style::built_in();
        let mut brightness = |is_dimmed: bool| {
            let mut panel = Panel::new(Line(is_dimmed), Size::new(200, 20));
            assert!(panel.paint(&style, &mut typesetter));
            (0..200)
                .flat_map(|x| (0..20).map(move |y| (x, y)))
                .map(|(x, y)| {
                    let pixel = panel.pixels().and_then(|pixels| pixels.pixel(x, y));
                    pixel.map_or(0, |pixel| u64::from(pixel.red()) + u64::from(pixel.green()))
                })
                .max()
                .unwrap_or(0)
        };
        // The brightest pixel is the text's own, fainter when dimmed.
        let dimmed = brightness(true);
        let plain = brightness(false);
        assert!(dimmed < plain, "{dimmed} {plain}");
    }

    #[test]
    fn a_click_reports_the_widget_pressed_and_released_on() {
        let mut typesetter = Typesetter::new(Typesetter::DEFAULT_DOTS_PER_INCH);
        let mut panel = painted_titlebar(&mut typesetter);
        assert_eq!(panel.press(Point::new(190, 10)), Some(TitlebarHit::Close));
        assert_eq!(panel.release(Point::new(191, 11)), Some(TitlebarHit::Close));
    }

    #[test]
    fn releasing_elsewhere_cancels_the_click() {
        let mut typesetter = Typesetter::new(Typesetter::DEFAULT_DOTS_PER_INCH);
        let mut panel = painted_titlebar(&mut typesetter);
        panel.press(Point::new(190, 10));
        assert_eq!(panel.release(Point::new(20, 10)), None);
        assert_eq!(panel.pressed(), None);
    }

    #[test]
    fn painting_happens_only_after_a_change() {
        let mut typesetter = Typesetter::new(Typesetter::DEFAULT_DOTS_PER_INCH);
        let style = Style::built_in();
        let mut panel = painted_titlebar(&mut typesetter);
        let generation = panel.generation();
        assert!(!panel.paint(&style, &mut typesetter), "nothing changed");
        assert_eq!(panel.generation(), generation);
        panel.update(|titlebar| titlebar.is_focused = false);
        assert!(panel.paint(&style, &mut typesetter));
        assert_eq!(panel.generation(), generation + 1);
    }

    #[test]
    fn pressing_a_button_repaints_it_in_the_pressed_style() {
        let mut typesetter = Typesetter::new(Typesetter::DEFAULT_DOTS_PER_INCH);
        let style = Style::built_in();
        let mut panel = painted_titlebar(&mut typesetter);
        // A corner of the button, away from its picture.
        let before = pixel(&panel, 181, 18);
        panel.press(Point::new(190, 10));
        assert!(panel.paint(&style, &mut typesetter));
        assert_ne!(pixel(&panel, 181, 18), before);
    }

    #[test]
    fn a_held_button_is_drawn_pressed_until_let_go_whatever_the_pointer_does() {
        let mut typesetter = Typesetter::new(Typesetter::DEFAULT_DOTS_PER_INCH);
        let style = Style::built_in();
        let mut panel = painted_titlebar(&mut typesetter);
        let before = pixel(&panel, 181, 18);
        let hit = panel.hit_at(Point::new(190, 10));
        assert!(panel.hold(hit));
        assert!(!panel.hold(hit), "nothing changed");
        assert!(panel.paint(&style, &mut typesetter));
        let held = pixel(&panel, 181, 18);
        assert_ne!(held, before);
        panel.press(Point::new(190, 10));
        panel.release(Point::new(300, 10));
        panel.paint(&style, &mut typesetter);
        assert_eq!(
            pixel(&panel, 181, 18),
            held,
            "the pointer does not let it go"
        );
        assert!(panel.hold(None));
        assert!(panel.paint(&style, &mut typesetter));
        assert_eq!(pixel(&panel, 181, 18), before);
    }

    #[test]
    fn a_button_under_the_pointer_takes_what_its_hovered_section_sets() {
        let layers = crate::style::StyleLayers::from_toml(
            "[window.button]\ntexture = { solid = \"black\" }\n\
             [window.button.hovered]\ntexture = { solid = \"red\" }\n",
        )
        .expect("the test's style is well-formed");
        let style = Style::resolve(&layers);
        let mut typesetter = Typesetter::new(Typesetter::DEFAULT_DOTS_PER_INCH);
        let mut panel = painted_titlebar_in(&style, &mut typesetter);
        assert_eq!(pixel(&panel, 185, 3), (0, 0, 0));
        assert!(panel.hover(Some(Point::new(190, 10))), "the button changed");
        assert!(panel.paint(&style, &mut typesetter));
        assert_eq!(pixel(&panel, 185, 3), (255, 0, 0), "hovered");
        assert!(
            !panel.hover(Some(Point::new(191, 11))),
            "still the same button"
        );
        assert!(panel.hover(None));
        panel.paint(&style, &mut typesetter);
        assert_eq!(pixel(&panel, 185, 3), (0, 0, 0), "and back");
    }

    #[test]
    fn a_style_without_a_hovered_section_looks_the_same_hovered_or_not() {
        let mut typesetter = Typesetter::new(Typesetter::DEFAULT_DOTS_PER_INCH);
        let style = Style::built_in();
        let mut panel = painted_titlebar(&mut typesetter);
        let before = panel
            .pixels()
            .expect("the panel was painted just before")
            .clone();
        panel.hover(Some(Point::new(190, 10)));
        panel.paint(&style, &mut typesetter);
        assert_eq!(
            panel.pixels().expect("the panel was painted just before"),
            &before
        );
    }

    #[test]
    fn hovering_a_plain_hit_region_is_not_hovering_a_button() {
        let mut typesetter = Typesetter::new(Typesetter::DEFAULT_DOTS_PER_INCH);
        let mut panel = painted_titlebar(&mut typesetter);
        assert!(
            !panel.hover(Some(Point::new(20, 10))),
            "the label is no button"
        );
    }

    #[test]
    fn a_titlebars_padding_keeps_its_buttons_off_the_edge_but_a_texts_does_not_move_its_row() {
        let mut typesetter = Typesetter::new(Typesetter::DEFAULT_DOTS_PER_INCH);
        let plain = Style::built_in();
        let panel = painted_titlebar_in(&plain, &mut typesetter);
        assert_eq!(panel.hit_at(Point::new(199, 10)), Some(TitlebarHit::Close));
        let layers = crate::style::StyleLayers::from_toml(
            "[window.titlebar]\npadding = [0, 6, 0, 0]\nspacing = 3\n",
        )
        .expect("the test's style is well-formed");
        let padded = painted_titlebar_in(&Style::resolve(&layers), &mut typesetter);
        assert_eq!(
            padded.hit_at(Point::new(199, 10)),
            None,
            "the right six pixels are kept free"
        );
        assert_eq!(padded.hit_at(Point::new(190, 10)), Some(TitlebarHit::Close));
    }

    #[test]
    fn pressing_a_plain_hit_region_does_not_change_its_look() {
        let mut typesetter = Typesetter::new(Typesetter::DEFAULT_DOTS_PER_INCH);
        let style = Style::built_in();
        let mut panel = painted_titlebar(&mut typesetter);
        let before = panel
            .pixels()
            .expect("the panel was painted just before")
            .clone();
        assert_eq!(panel.press(Point::new(20, 10)), Some(TitlebarHit::Label));
        panel.paint(&style, &mut typesetter);
        assert!(
            panel
                .pixels()
                .expect("the panel was painted just before")
                .data()
                == before.data(),
            "the title looks the same while held"
        );
    }

    #[test]
    fn the_focused_titlebar_is_lighter_at_the_top_than_the_bottom() {
        let mut typesetter = Typesetter::new(Typesetter::DEFAULT_DOTS_PER_INCH);
        let panel = painted_titlebar(&mut typesetter);
        let (top, _, _) = pixel(&panel, 2, 1);
        let (bottom, _, _) = pixel(&panel, 2, 18);
        assert!(
            top > bottom,
            "the gradient runs light to dark: {top} vs {bottom}"
        );
    }

    #[test]
    fn the_title_is_drawn_white_with_a_dark_halo() {
        let mut typesetter = Typesetter::new(Typesetter::DEFAULT_DOTS_PER_INCH);
        let panel = painted_titlebar(&mut typesetter);
        let pixels = panel.pixels().expect("the panel was painted just before");
        let label_pixels = (40..140).flat_map(|x| (4..16).map(move |y| (x, y)));
        let colors: Vec<_> = label_pixels
            .filter_map(|(x, y)| pixels.pixel(x, y))
            .map(|pixel| (pixel.red(), pixel.green(), pixel.blue()))
            .collect();
        assert!(colors.contains(&(255, 255, 255)), "white letters");
        assert!(colors.iter().any(|&(red, _, _)| red < 20), "a black halo");
    }

    /// Two fills side by side, the right one drawn unfocused in a focused
    /// panel.
    struct Entries;

    impl PanelContent for Entries {
        type Hit = ();

        fn build(&self) -> Widget<()> {
            Widget::row(
                StyleElement::Taskbar,
                vec![
                    Widget::fill(StyleElement::WindowListEntry),
                    Widget::fill(StyleElement::WindowListEntry).with_state(WidgetState::Unfocused),
                ],
            )
        }

        fn state(&self) -> WidgetState {
            WidgetState::Focused
        }
    }

    #[test]
    fn a_widget_may_be_drawn_in_a_state_of_its_own() {
        let layers = crate::style::StyleLayers::from_toml(
            "[state.focused]\ntexture = { solid = \"red\" }\n\
             [state.unfocused]\ntexture = { solid = \"blue\" }\n",
        )
        .expect("the test's style is well-formed");
        let mut typesetter = Typesetter::new(Typesetter::DEFAULT_DOTS_PER_INCH);
        let mut panel = Panel::new(Entries, Size::new(100, 10));
        assert!(panel.paint(&Style::resolve(&layers), &mut typesetter));
        let color = |x| {
            let pixel = panel
                .pixels()
                .and_then(|pixels| pixels.pixel(x, 5))
                .expect("inside the panel");
            (pixel.red(), pixel.green(), pixel.blue())
        };
        assert_eq!(color(25), (255, 0, 0));
        assert_eq!(color(75), (0, 0, 255));
    }

    /// One item-high row with a check on the left.
    struct Checked;

    impl PanelContent for Checked {
        type Hit = ();

        fn build(&self) -> Widget<()> {
            Widget::text(StyleElement::MenuItem, "x")
                .with_mark_on(Glyph::Check, crate::widget::MarkSide::Left)
        }

        fn state(&self) -> WidgetState {
            WidgetState::Focused
        }
    }

    #[test]
    fn a_mark_goes_on_its_side_in_the_glyph_color() {
        let layers = crate::style::StyleLayers::from_toml(
            "[default]\ntexture = { solid = \"black\" }\nglyph_color = \"red\"\n",
        )
        .expect("the test's style is well-formed");
        let mut typesetter = Typesetter::new(Typesetter::DEFAULT_DOTS_PER_INCH);
        let mut panel = Panel::new(Checked, Size::new(100, 20));
        assert!(panel.paint(&Style::resolve(&layers), &mut typesetter));
        let red_at = |x| {
            let pixel = panel
                .pixels()
                .and_then(|pixels| pixels.pixel(x, 10))
                .expect("inside the panel");
            pixel.red() == 255 && pixel.green() == 0
        };
        assert!(red_at(10), "the check, in the left square");
        assert!(!red_at(90), "nothing at the right end");
    }

    /// A taskbar arrow button, 20 pixels square.
    struct Arrow;

    impl PanelContent for Arrow {
        type Hit = ();

        fn build(&self) -> Widget<()> {
            Widget::glyph(StyleElement::TaskbarButton, Glyph::ArrowLeft)
        }

        fn state(&self) -> WidgetState {
            WidgetState::Unfocused
        }
    }

    #[test]
    fn a_taskbar_arrow_is_two_fifths_of_its_button_as_fluxbox_draws_it() {
        let layers = crate::style::StyleLayers::from_toml(
            "[default]\ntexture = { solid = \"black\" }\nglyph_color = \"white\"\n",
        )
        .expect("the test's style is well-formed");
        let mut typesetter = Typesetter::new(Typesetter::DEFAULT_DOTS_PER_INCH);
        let mut panel = Panel::new(Arrow, Size::new(20, 20));
        assert!(panel.paint(&Style::resolve(&layers), &mut typesetter));
        let pixels = panel.pixels().expect("the panel was painted just before");
        // Any coverage at all: the arrow is smoothed at its edges.
        let lit = |x, y| pixels.pixel(x, y).is_some_and(|pixel| pixel.red() > 0);
        let columns: Vec<u32> = (0..20).filter(|&x| (0..20).any(|y| lit(x, y))).collect();
        let rows: Vec<u32> = (0..20).filter(|&y| (0..20).any(|x| lit(x, y))).collect();
        // Measured on Fluxbox: columns 6 to 13, eight rows, tip at the left.
        assert_eq!(
            columns,
            (6..14).collect::<Vec<_>>(),
            "eight wide from the tip"
        );
        assert_eq!(rows.len(), 8, "eight tall: {rows:?}");
    }

    /// A close button, 20 pixels square, drawn in whatever state is asked.
    struct CloseButton(WidgetState);

    impl PanelContent for CloseButton {
        type Hit = ();

        fn build(&self) -> Widget<()> {
            Widget::glyph(StyleElement::Button, Glyph::Close)
        }

        fn state(&self) -> WidgetState {
            self.0
        }
    }

    #[test]
    fn a_button_picture_from_the_style_replaces_the_glyph_by_state() {
        let directory =
            tempfile::tempdir().expect("the system's temporary directory takes new directories");
        for (name, color) in [("up.xpm", "#ff0000"), ("down.xpm", "#0000ff")] {
            let xpm = format!("\"1 1 1 1\",\n\"a\tc {color}\",\n\"a\"");
            std::fs::write(directory.path().join(name), xpm)
                .expect("a test's temporary directory takes files");
        }
        let layers = crate::style::StyleLayers::from_toml_in(
            "[window.button]\ntexture = { solid = \"black\" }\n\
             glyph_images = { close = \"up.xpm\" }\n\
             [window.button.pressed]\nglyph_images = { close = \"down.xpm\" }\n",
            Some(directory.path()),
        )
        .expect("the test's style is well-formed");
        let style = Style::resolve(&layers);
        let mut typesetter = Typesetter::new(Typesetter::DEFAULT_DOTS_PER_INCH);
        let mut center = |state| {
            let mut panel = Panel::new(CloseButton(state), Size::new(20, 20));
            assert!(panel.paint(&style, &mut typesetter));
            let pixel = panel
                .pixels()
                .and_then(|pixels| pixels.pixel(10, 10))
                .expect("inside the panel");
            (pixel.red(), pixel.blue())
        };
        assert_eq!(
            center(WidgetState::Focused),
            (255, 0),
            "the picture, not an X"
        );
        assert_eq!(
            center(WidgetState::Pressed),
            (0, 255),
            "a state has its own"
        );
    }

    /// A pair of pixels, one black and one white, to tile.
    const TWO_PIXELS: &str = "\"2 1 2 1\",\n\"a\tc #000000\",\n\"b\tc #ffffff\",\n\"ab\"";

    /// An element of the titlebar button's texture alone.
    struct Plain;

    impl PanelContent for Plain {
        type Hit = ();

        fn build(&self) -> Widget<()> {
            Widget::glyph(StyleElement::Button, Glyph::Minimize)
        }

        fn state(&self) -> WidgetState {
            WidgetState::Focused
        }
    }

    #[test]
    fn a_tiled_image_repeats_at_its_own_size_and_a_stretched_one_scales() {
        let directory =
            tempfile::tempdir().expect("the system's temporary directory takes new directories");
        std::fs::write(directory.path().join("two.xpm"), TWO_PIXELS)
            .expect("a test's temporary directory takes files");
        let paint = |fit: &str| {
            let layers = crate::style::StyleLayers::from_toml_in(
                &format!(
                    "[window.button]\ntexture = {{ image = \"two.xpm\", fit = \"{fit}\" }}\n\
                     glyph_color = \"#00000000\"\n"
                ),
                Some(directory.path()),
            )
            .expect("the test's style is well-formed");
            let mut typesetter = Typesetter::new(Typesetter::DEFAULT_DOTS_PER_INCH);
            let mut panel = Panel::new(Plain, Size::new(8, 2));
            assert!(panel.paint(&Style::resolve(&layers), &mut typesetter));
            let pixels = panel.pixels().expect("the panel was painted just before");
            (0..8)
                .map(|x| {
                    pixels
                        .pixel(x, 0)
                        .expect("the point is within the picture")
                        .red()
                })
                .collect::<Vec<_>>()
        };
        assert_eq!(paint("tile"), [0, 255, 0, 255, 0, 255, 0, 255], "repeated");
        let stretched = paint("stretch");
        assert!(
            stretched[0] < 64 && stretched[7] > 192,
            "scaled across: {stretched:?}"
        );
    }

    /// Paints `glyph` in the style `text`, which may name images in `directory`.
    fn painted_glyph(
        glyph: Glyph,
        text: &str,
        directory: Option<&std::path::Path>,
    ) -> Panel<OneGlyph> {
        let layers = crate::style::StyleLayers::from_toml_in(text, directory)
            .expect("the test's style is well-formed");
        let mut typesetter = Typesetter::new(Typesetter::DEFAULT_DOTS_PER_INCH);
        let mut panel = Panel::new(OneGlyph(glyph), Size::new(20, 20));
        assert!(panel.paint(&Style::resolve(&layers), &mut typesetter));
        panel
    }

    #[test]
    fn restore_is_drawn_unless_the_style_keeps_the_maximize_button() {
        let shown = "[window.button]\ntexture = { solid = \"black\" }\n";
        let kept = "[window.button]\ntexture = { solid = \"black\" }\nrestore_glyph = false\n";
        let pixels = |glyph, text| painted_glyph(glyph, text, None).pixels().cloned();
        assert_ne!(
            pixels(Glyph::Restore, shown),
            pixels(Glyph::Maximize, shown),
            "by default, restore looks like restore"
        );
        assert_eq!(
            pixels(Glyph::Restore, kept),
            pixels(Glyph::Maximize, kept),
            "kept, it is the maximize button"
        );
    }

    #[test]
    fn a_style_of_images_without_a_restore_image_keeps_the_maximize_one() {
        let directory =
            tempfile::tempdir().expect("the system's temporary directory takes new directories");
        std::fs::write(
            directory.path().join("max.xpm"),
            "\"1 1 1 1\",\n\"a\tc #00ff00\",\n\"a\"",
        )
        .expect("a test's temporary directory takes files");
        let text = "[window.button]\ntexture = { solid = \"black\" }\n\
                    glyph_images = { maximize = \"max.xpm\" }\n";
        let panel = painted_glyph(Glyph::Restore, text, Some(directory.path()));
        let pixel = panel
            .pixels()
            .and_then(|pixels| pixels.pixel(10, 10))
            .expect("the point is within the picture");
        assert_eq!((pixel.red(), pixel.green()), (0, 255), "the maximize image");
    }

    /// A menu item with a check mark on its right and a submenu's mark.
    struct Marked(Glyph);

    impl PanelContent for Marked {
        type Hit = ();

        fn build(&self) -> Widget<()> {
            Widget::text(StyleElement::MenuItem, "item".to_owned())
                .with_mark_on(self.0, crate::widget::MarkSide::Right)
        }

        fn state(&self) -> WidgetState {
            WidgetState::Focused
        }
    }

    #[test]
    fn a_menu_marks_image_replaces_its_drawing_and_shows_even_with_no_bullet() {
        let directory =
            tempfile::tempdir().expect("the system's temporary directory takes new directories");
        std::fs::write(
            directory.path().join("mark.xpm"),
            "\"2 2 1 1\",\n\"a\tc #00ff00\",\n\"aa\",\n\"aa\"",
        )
        .expect("a test's temporary directory takes files");
        let layers = crate::style::StyleLayers::from_toml_in(
            "[menu.item]\ntexture = { solid = \"black\" }\nbullet = \"empty\"\n\
             glyph_images = { submenu = \"mark.xpm\", check = \"mark.xpm\" }\n",
            Some(directory.path()),
        )
        .expect("the test's style is well-formed");
        let mut typesetter = Typesetter::new(Typesetter::DEFAULT_DOTS_PER_INCH);
        for glyph in [Glyph::Check, Glyph::Submenu] {
            let mut panel = Panel::new(Marked(glyph), Size::new(100, 20));
            assert!(panel.paint(&Style::resolve(&layers), &mut typesetter));
            // The mark's square is the item's height, at its right end, a
            // little in: its middle is the 20 pixels' and the gap less.
            let pixel = panel
                .pixels()
                .and_then(|pixels| pixels.pixel(88, 10))
                .expect("the point is within the picture");
            assert_eq!(
                (pixel.red(), pixel.green()),
                (0, 255),
                "{glyph:?} is the image"
            );
        }
    }

    /// A menu item with a mark on its right, in `state`.
    struct MarkedIn(Glyph, WidgetState);

    impl PanelContent for MarkedIn {
        type Hit = ();

        fn build(&self) -> Widget<()> {
            Widget::text(StyleElement::MenuItem, String::new())
                .with_mark_on(self.0, crate::widget::MarkSide::Right)
        }

        fn state(&self) -> WidgetState {
            self.1
        }
    }

    /// Returns which pixels of the mark's square are lit, painting `glyph` as
    /// `style` has it.
    ///
    /// The square is the right 20 of a 100 by 20 panel, and the glyph is
    /// painted in `state`.
    fn lit_mark(style: &str, glyph: Glyph, state: WidgetState) -> Vec<bool> {
        let layers =
            crate::style::StyleLayers::from_toml(style).expect("the test's style is well-formed");
        let mut typesetter = Typesetter::new(Typesetter::DEFAULT_DOTS_PER_INCH);
        let mut panel = Panel::new(MarkedIn(glyph, state), Size::new(100, 20));
        assert!(panel.paint(&Style::resolve(&layers), &mut typesetter));
        let pixels = panel.pixels().expect("the panel was painted just before");
        (0..20)
            .flat_map(|y| (80..100).map(move |x| (x, y)))
            .map(|(x, y)| {
                pixels
                    .pixel(x, y)
                    .expect("the point is within the picture")
                    .red()
                    > 128
            })
            .collect()
    }

    const MARKS: &str = "[menu.item]\ntexture = { solid = \"black\" }\n\
                         text_color = \"white\"\nglyph_color = \"white\"\n";

    #[test]
    fn a_mark_keeps_a_little_room_from_the_edge_it_is_at() {
        let style = format!("{MARKS}bullet = \"chevron\"\ncheck = \"tick\"\n");
        for glyph in [Glyph::BulletRight, Glyph::Check] {
            let lit = lit_mark(&style, glyph, WidgetState::Focused);
            assert!(lit.iter().any(|lit| *lit), "{glyph:?} is drawn");
            // The square is the right 20 columns of 20 rows; the last two
            // columns are the room at the edge.
            let at_the_edge = lit
                .iter()
                .enumerate()
                .any(|(index, lit)| *lit && index % 20 >= 18);
            assert!(!at_the_edge, "{glyph:?} touches the edge");
        }
    }

    #[test]
    fn an_item_shows_the_bullet_its_state_has() {
        let style = |bullet: &str, hovered: &str| {
            format!("{MARKS}bullet = \"{bullet}\"\n[menu.item.hovered]\nbullet = \"{hovered}\"\n")
        };
        let marks = |style: &str, state| lit_mark(style, Glyph::BulletRight, state);
        let chevron = marks(&style("chevron", "chevron"), WidgetState::Focused);
        let double = marks(&style("chevron", "double-chevron"), WidgetState::Hovered);
        let none = marks(&style("chevron", "empty"), WidgetState::Hovered);
        assert!(chevron.iter().any(|lit| *lit), "a chevron is drawn");
        assert_ne!(chevron, double, "the hovered item has the other bullet");
        assert!(
            double.iter().filter(|lit| **lit).count() > chevron.iter().filter(|lit| **lit).count(),
            "two chevrons light more than one"
        );
        assert!(none.iter().all(|lit| !lit), "an empty bullet draws nothing");
        assert_eq!(
            chevron,
            marks(&style("chevron", "double-chevron"), WidgetState::Focused),
            "an item not hovered keeps its own"
        );
    }

    #[test]
    fn a_chosen_item_has_the_check_the_style_gives() {
        let boxed = lit_mark(MARKS, Glyph::Check, WidgetState::Focused);
        let ticked = lit_mark(
            &format!("{MARKS}check = \"tick\"\n"),
            Glyph::Check,
            WidgetState::Focused,
        );
        assert!(boxed.iter().any(|lit| *lit) && ticked.iter().any(|lit| *lit));
        assert_ne!(boxed, ticked, "a tick is not the box");
    }

    /// A window-list entry filling its panel.
    struct Entry;

    impl PanelContent for Entry {
        type Hit = ();

        fn build(&self) -> Widget<()> {
            Widget::text(StyleElement::WindowListEntry, String::new())
        }

        fn state(&self) -> WidgetState {
            WidgetState::Focused
        }
    }

    #[test]
    fn a_taskbar_part_with_a_border_has_its_line_inside_its_edges() {
        let layers = crate::style::StyleLayers::from_toml(
            "[taskbar.window-list.entry]\ntexture = { solid = \"black\" }\n\
             border = { width = 2, color = \"#ff0000\" }\n",
        )
        .expect("the test's style is well-formed");
        let mut typesetter = Typesetter::new(Typesetter::DEFAULT_DOTS_PER_INCH);
        let mut panel = Panel::new(Entry, Size::new(20, 10));
        assert!(panel.paint(&Style::resolve(&layers), &mut typesetter));
        let red = |x, y| {
            let pixel = panel
                .pixels()
                .and_then(|pixels| pixels.pixel(x, y))
                .expect("the point is within the picture");
            (pixel.red(), pixel.green())
        };
        assert_eq!(red(0, 5), (255, 0), "the left line");
        assert_eq!(red(1, 5), (255, 0), "two thick");
        assert_eq!(red(10, 0), (255, 0), "the top line");
        assert_eq!(red(19, 9), (255, 0), "the far corner");
        assert_eq!(red(10, 5), (0, 0), "black inside");
    }

    #[test]
    fn a_style_with_an_image_for_shade_or_stick_keeps_it_when_shaded_or_stuck() {
        let directory =
            tempfile::tempdir().expect("the system's temporary directory takes new directories");
        std::fs::write(
            directory.path().join("one.xpm"),
            "\"1 1 1 1\",\n\"a\tc #00ff00\",\n\"a\"",
        )
        .expect("a test's temporary directory takes files");
        let text = "[window.button]\ntexture = { solid = \"black\" }\n\
                    glyph_images = { shade = \"one.xpm\", stick = \"one.xpm\" }\n";
        for glyph in [Glyph::Unshade, Glyph::Stuck] {
            let panel = painted_glyph(glyph, text, Some(directory.path()));
            let pixel = panel
                .pixels()
                .and_then(|pixels| pixels.pixel(10, 10))
                .expect("the point is within the picture");
            assert_eq!((pixel.red(), pixel.green()), (0, 255), "{glyph:?}");
        }
    }

    /// The titlebar test panel painted at `scale`.
    fn painted_titlebar_at(scale: f64, typesetter: &mut Typesetter) -> Panel<Titlebar> {
        let mut panel = Panel::new(
            Titlebar {
                title: "kitty: ~/scm".to_owned(),
                is_focused: true,
            },
            Size::new(200, 20),
        );
        typesetter.set_scale(scale);
        assert!(panel.paint(&Style::built_in(), typesetter));
        panel
    }

    #[test]
    fn a_panel_at_a_larger_scale_is_painted_larger_and_hit_where_it_always_was() {
        let mut typesetter = Typesetter::new(Typesetter::DEFAULT_DOTS_PER_INCH);
        let panel = painted_titlebar_at(2.0, &mut typesetter);
        assert_eq!(
            panel.size(),
            Size::new(200, 20),
            "laid out in logical pixels"
        );
        assert_eq!(panel.pixel_size(), Size::new(400, 40));
        let pixels = panel.pixels().expect("the panel was painted just before");
        assert_eq!((pixels.width(), pixels.height()), (400, 40));
        // Hit-testing takes logical points, as at scale 1.
        assert_eq!(panel.hit_at(Point::new(190, 10)), Some(TitlebarHit::Close));
        assert_eq!(panel.hit_at(Point::new(20, 10)), Some(TitlebarHit::Label));
        let at_one = painted_titlebar_at(1.0, &mut typesetter);
        assert_eq!(
            panel.area_of(TitlebarHit::Close),
            at_one.area_of(TitlebarHit::Close),
            "the same place in logical pixels"
        );
    }

    #[test]
    fn a_fractional_scale_rounds_the_image_to_pixels() {
        let mut typesetter = Typesetter::new(Typesetter::DEFAULT_DOTS_PER_INCH);
        let panel = painted_titlebar_at(1.5, &mut typesetter);
        assert_eq!(panel.pixel_size(), Size::new(300, 30));
        let odd = Panel::new(
            Titlebar {
                title: String::new(),
                is_focused: true,
            },
            Size::new(101, 21),
        );
        let mut odd = odd;
        odd.set_scale(1.5);
        assert_eq!(
            odd.pixel_size(),
            Size::new(152, 32),
            "151.5 and 31.5 round up"
        );
    }

    #[test]
    fn lines_and_text_are_as_many_times_larger_as_the_scale() {
        let layers = crate::style::StyleLayers::from_toml(
            "[taskbar.window-list.entry]\ntexture = { solid = \"black\" }\n\
             border = { width = 1, color = \"#ff0000\" }\ntext_color = \"white\"\n\
             font = { family = \"sans\", size = 8 }\n",
        )
        .expect("the test's style is well-formed");
        let style = Style::resolve(&layers);
        let mut typesetter = Typesetter::new(Typesetter::DEFAULT_DOTS_PER_INCH);
        let lit_rows = |scale: f64, typesetter: &mut Typesetter| {
            let mut panel = Panel::new(EntryOf("Hg".to_owned()), Size::new(60, 20));
            typesetter.set_scale(scale);
            assert!(panel.paint(&style, typesetter));
            let pixels = panel.pixels().expect("the panel was painted just before");
            let is_red = |x, y| {
                let pixel = pixels.pixel(x, y).expect("the point is within the picture");
                (pixel.red(), pixel.green()) == (255, 0)
            };
            // The border: one logical pixel is `scale` pixels wide.
            let thickness = (0..8)
                .take_while(|x| is_red(*x, pixels.height() / 2))
                .count();
            // The text: the rows with any near-white pixel inside the border.
            let rows = (0..pixels.height())
                .filter(|y| {
                    (4..pixels.width() - 4)
                        .any(|x| pixels.pixel(x, *y).is_some_and(|pixel| pixel.green() > 128))
                })
                .count();
            (thickness, rows)
        };
        let (line_one, text_one) = lit_rows(1.0, &mut typesetter);
        let (line_two, text_two) = lit_rows(2.0, &mut typesetter);
        assert_eq!(
            (line_one, line_two),
            (1, 2),
            "a one pixel line is two at twice the scale"
        );
        assert!(
            text_two.abs_diff(2 * text_one) <= text_one / 4,
            "the text is twice as tall: {text_one} rows, then {text_two}"
        );
    }

    /// A window-list entry showing a title.
    struct EntryOf(String);

    impl PanelContent for EntryOf {
        type Hit = ();

        fn build(&self) -> Widget<()> {
            Widget::text(StyleElement::WindowListEntry, self.0.clone())
        }

        fn state(&self) -> WidgetState {
            WidgetState::Focused
        }
    }

    #[test]
    fn neighbors_still_meet_at_a_fractional_scale() {
        // Two halves of a panel, painted in two colors, leave no gap or
        // overlap between them whatever the scale rounds to.
        struct Halves;

        impl PanelContent for Halves {
            type Hit = ();

            fn build(&self) -> Widget<()> {
                Widget::row(
                    StyleElement::Titlebar,
                    vec![
                        Widget::fill(StyleElement::Label)
                            .with_size(crate::widget::SizePolicy::Fixed(7)),
                        Widget::fill(StyleElement::Handle),
                    ],
                )
            }

            fn state(&self) -> WidgetState {
                WidgetState::Focused
            }
        }

        let layers = crate::style::StyleLayers::from_toml(
            "[window.label]\ntexture = { solid = \"#ff0000\" }\n\
             [window.handle]\ntexture = { solid = \"#0000ff\" }\n",
        )
        .expect("the test's style is well-formed");
        let style = Style::resolve(&layers);
        let mut typesetter = Typesetter::new(Typesetter::DEFAULT_DOTS_PER_INCH);
        let mut panel = Panel::new(Halves, Size::new(21, 5));
        typesetter.set_scale(1.5);
        assert!(panel.paint(&style, &mut typesetter));
        let pixels = panel.pixels().expect("the panel was painted just before");
        let row: Vec<(u8, u8)> = (0..pixels.width())
            .map(|x| {
                let pixel = pixels.pixel(x, 2).expect("the point is within the picture");
                (pixel.red(), pixel.blue())
            })
            .collect();
        // 7 logical pixels are 10.5: the edge rounds to 11, and every pixel
        // is one color or the other, none blank and none both.
        let reds = row.iter().filter(|pixel| **pixel == (255, 0)).count();
        let blues = row.iter().filter(|pixel| **pixel == (0, 255)).count();
        assert_eq!(reds + blues, row.len(), "no gap: {row:?}");
        assert!(
            (10..=11).contains(&reds),
            "the 7 pixel part is about 10.5 wide: {reds}"
        );
    }

    #[test]
    fn the_stuck_and_menu_glyphs_are_drawn() {
        let layers = crate::style::StyleLayers::from_toml(
            "[default]\ntexture = { solid = \"black\" }\nglyph_color = \"white\"\n",
        )
        .expect("the test's style is well-formed");
        let mut typesetter = Typesetter::new(Typesetter::DEFAULT_DOTS_PER_INCH);
        for glyph in [Glyph::Stuck, Glyph::Menu] {
            struct One(Glyph);
            impl PanelContent for One {
                type Hit = ();
                fn build(&self) -> Widget<()> {
                    Widget::glyph(StyleElement::Button, self.0)
                }
                fn state(&self) -> WidgetState {
                    WidgetState::Focused
                }
            }
            let mut panel = Panel::new(One(glyph), Size::new(20, 20));
            assert!(panel.paint(&Style::resolve(&layers), &mut typesetter));
            let pixels = panel.pixels().expect("the panel was painted just before");
            let lit = (0..20)
                .flat_map(|y| (0..20).map(move |x| (x, y)))
                .any(|(x, y)| pixels.pixel(x, y).is_some_and(|pixel| pixel.red() > 128));
            assert!(lit, "{glyph:?} draws something");
        }
    }

    /// Two stacked rows on a gradient background, each with or without a background
    /// of its own.
    struct Stacked {
        rows_have_background: bool,
    }

    impl PanelContent for Stacked {
        type Hit = TitlebarHit;

        fn build(&self) -> Widget<TitlebarHit> {
            let row = || {
                let row = Widget::row(StyleElement::WindowListEntry, Vec::new());
                if self.rows_have_background {
                    row
                } else {
                    row.without_background()
                }
            };
            Widget::column(StyleElement::Taskbar, vec![row(), row()])
        }

        fn state(&self) -> WidgetState {
            WidgetState::Focused
        }
    }

    /// Returns the colors at the top of a stack's first and second rows
    /// (each 20 pixels tall).
    fn tops_of_two_rows(rows_have_background: bool) -> ((u8, u8, u8), (u8, u8, u8)) {
        let mut typesetter = Typesetter::new(Typesetter::DEFAULT_DOTS_PER_INCH);
        let mut panel = Panel::new(
            Stacked {
                rows_have_background,
            },
            Size::new(40, 40),
        );
        assert!(panel.paint(&Style::built_in(), &mut typesetter));
        let top = |y| {
            let pixel = panel
                .pixels()
                .and_then(|pixels| pixels.pixel(20, y))
                .expect("a pixel inside the panel");
            (pixel.red(), pixel.green(), pixel.blue())
        };
        (top(1), top(21))
    }

    #[test]
    fn a_widget_with_a_background_starts_the_gradient_again() {
        let (first, second) = tops_of_two_rows(true);
        assert_eq!(first, second, "each row has a gradient of its own");
    }

    #[test]
    fn a_widget_without_a_background_shows_its_parents_unbroken() {
        let (first, second) = tops_of_two_rows(false);
        assert_ne!(first, second, "one gradient runs behind both rows");
    }

    /// A panel that is one glyph.
    struct OneGlyph(Glyph);

    impl PanelContent for OneGlyph {
        type Hit = ();

        fn build(&self) -> Widget<()> {
            Widget::glyph(StyleElement::Button, self.0)
        }

        fn state(&self) -> WidgetState {
            WidgetState::Focused
        }
    }

    /// Returns which pixels of a 40 by 40 panel `glyph` marks, as rows of
    /// text: `#` where it shows.
    fn drawing_of(glyph: Glyph) -> Vec<String> {
        let mut typesetter = Typesetter::new(Typesetter::DEFAULT_DOTS_PER_INCH);
        let mut panel = Panel::new(OneGlyph(glyph), Size::new(40, 40));
        assert!(panel.paint(&Style::built_in(), &mut typesetter));
        let pixels = panel.pixels().expect("a painted panel");
        // The glyph is white on the style's gray gradient.
        (0..40)
            .map(|y| {
                (0..40)
                    .map(|x| {
                        let pixel = pixels.pixel(x, y).expect("the point is within the picture");
                        if pixel.red() > 200 { '#' } else { '.' }
                    })
                    .collect()
            })
            .collect()
    }

    /// Returns whether the three by three pixels at each of the four corners of
    /// `drawing`'s footprint have a mark.
    ///
    /// The footprint is its marked pixels' bounds; the corners are top left,
    /// top right, bottom left, bottom right.
    fn corners_marked(drawing: &[String]) -> [bool; 4] {
        let marks: Vec<(usize, usize)> = drawing
            .iter()
            .enumerate()
            .flat_map(|(y, row)| {
                row.chars()
                    .enumerate()
                    .filter(|(_, mark)| *mark == '#')
                    .map(move |(x, _)| (x, y))
            })
            .collect();
        let (left, right) = (
            marks
                .iter()
                .map(|&(column, _)| column)
                .min()
                .expect("the test's panel shows marks"),
            marks
                .iter()
                .map(|&(column, _)| column)
                .max()
                .expect("the test's panel shows marks"),
        );
        let (top, bottom) = (
            marks
                .iter()
                .map(|&(_, row)| row)
                .min()
                .expect("the test's panel shows marks"),
            marks
                .iter()
                .map(|&(_, row)| row)
                .max()
                .expect("the test's panel shows marks"),
        );
        let near = |corner_x: usize, corner_y: usize| {
            marks
                .iter()
                .any(|(x, y)| x.abs_diff(corner_x) < 3 && y.abs_diff(corner_y) < 3)
        };
        [
            near(left, top),
            near(right, top),
            near(left, bottom),
            near(right, bottom),
        ]
    }

    #[test]
    fn the_restore_glyph_is_two_offset_boxes_unlike_the_maximize_box() {
        // One box has all four corners; two boxes, the back one up and to the
        // right, leave the top left and the bottom right of the footprint
        // empty.
        assert_eq!(corners_marked(&drawing_of(Glyph::Maximize)), [true; 4]);
        assert_eq!(
            corners_marked(&drawing_of(Glyph::Restore)),
            [false, true, true, false]
        );
    }

    /// Returns how many pixels of the mark's square are the green of an outline.
    fn outline_pixels(style: &str, glyph: Glyph) -> usize {
        let layers =
            crate::style::StyleLayers::from_toml(style).expect("the test's style is well-formed");
        let mut typesetter = Typesetter::new(Typesetter::DEFAULT_DOTS_PER_INCH);
        let mut panel = Panel::new(MarkedIn(glyph, WidgetState::Focused), Size::new(100, 20));
        assert!(panel.paint(&Style::resolve(&layers), &mut typesetter));
        let pixels = panel.pixels().expect("the panel was painted just before");
        (0..20)
            .flat_map(|y| (80..100).map(move |x| (x, y)))
            .filter(|(x, y)| {
                let pixel = pixels
                    .pixel(*x, *y)
                    .expect("the point is within the picture");
                pixel.green() > 150 && pixel.red() < 100
            })
            .count()
    }

    #[test]
    fn a_menu_mark_has_the_outline_of_the_text_round_it() {
        let plain = format!("{MARKS}bullet = \"chevron\"\n");
        let outlined = format!("{plain}text_effect = {{ halo = \"#00ff00\" }}\n");
        for glyph in [Glyph::BulletRight, Glyph::Check] {
            assert_eq!(outline_pixels(&plain, glyph), 0, "{glyph:?} has none");
            assert!(
                outline_pixels(&outlined, glyph) > 0,
                "{glyph:?} is outlined"
            );
        }
        let ticked = format!("{outlined}check = \"tick\"\n");
        assert!(
            outline_pixels(&ticked, Glyph::Check) > 0,
            "a stroked mark is outlined too"
        );
    }

    /// An item with an icon in `placement`, and a check mark at its left if
    /// `has_mark`.
    struct IconItem {
        placement: crate::icon::IconPlacement,
        has_mark: bool,
    }

    impl PanelContent for IconItem {
        type Hit = ();

        fn build(&self) -> Widget<()> {
            let pixmap = Pixmap::new(18, 18).map(|mut pixmap| {
                pixmap.fill(tiny_skia::Color::from_rgba8(255, 0, 0, 255));
                pixmap
            });
            let icon = crate::icon::Icon::fitted(&pixmap.expect("a pixmap"), 18).expect("an icon");
            let mut widget = crate::icon::WidgetIcon::new(icon, crate::IconEmphasis::Full);
            widget.placement = self.placement;
            let item = Widget::text(StyleElement::MenuItem, "Hello".to_owned()).with_icon(widget);
            if self.has_mark {
                item.with_mark_on(Glyph::Check, crate::widget::MarkSide::Left)
            } else {
                item
            }
        }

        fn state(&self) -> WidgetState {
            WidgetState::Focused
        }
    }

    /// Returns where the icon's red starts and ends, and where the text's
    /// white starts.
    ///
    /// It measures across a 100 by 20 item with a 21 pixel margin.
    fn icon_and_text_columns(placement: crate::icon::IconPlacement, has_mark: bool) -> [u32; 3] {
        let style = "[menu.item]\ntexture = { solid = \"black\" }\ntext_color = \"white\"\n\
                     glyph_color = \"white\"\npadding = [0, 0, 0, 21]\njustify = \"left\"\n";
        let layers =
            crate::style::StyleLayers::from_toml(style).expect("the test's style is well-formed");
        let mut typesetter = Typesetter::new(Typesetter::DEFAULT_DOTS_PER_INCH);
        let mut panel = Panel::new(
            IconItem {
                placement,
                has_mark,
            },
            Size::new(100, 20),
        );
        assert!(panel.paint(&Style::resolve(&layers), &mut typesetter));
        let pixels = panel.pixels().expect("the panel was painted just before");
        let column = |is_wanted: &dyn Fn(u8, u8, u8) -> bool, from_the_end: bool| {
            let mut columns = (0..100).filter(|x| {
                (0..20).any(|y| {
                    let pixel = pixels
                        .pixel(*x, y)
                        .expect("the point is within the picture");
                    is_wanted(pixel.red(), pixel.green(), pixel.blue())
                })
            });
            if from_the_end {
                columns.next_back()
            } else {
                columns.next()
            }
            .expect("the test's panel draws columns")
        };
        let is_red = |red: u8, green: u8, _: u8| red > 200 && green < 60;
        let is_white = |red: u8, green: u8, blue: u8| red > 200 && green > 200 && blue > 200;
        let (start, end) = (column(&is_red, false), column(&is_red, true));
        // The text is the first white after the icon (a check mark's white
        // may come before it).
        let text = (end + 1..100)
            .find(|x| {
                (0..20).any(|y| {
                    let pixel = pixels
                        .pixel(*x, y)
                        .expect("the point is within the picture");
                    is_white(pixel.red(), pixel.green(), pixel.blue())
                })
            })
            .expect("text is drawn");
        [start, end, text]
    }

    #[test]
    fn an_icon_in_the_margin_leaves_the_text_where_it_is() {
        use crate::icon::IconPlacement;
        let [start, end, text] = icon_and_text_columns(IconPlacement::InMargin, false);
        assert!(
            start <= 2 && end < 21,
            "the icon is in the margin: {start}..{end}"
        );
        assert!(
            (21..30).contains(&text),
            "the text starts at the margin, not after the icon: {text}"
        );
        let [_, _, before] = icon_and_text_columns(IconPlacement::BeforeText, false);
        assert!(
            before >= 41,
            "an icon before the text pushes it on: {before}"
        );
    }

    #[test]
    fn an_icon_and_a_check_mark_do_not_share_the_margin() {
        use crate::icon::IconPlacement;
        let [start, _, text] = icon_and_text_columns(IconPlacement::InMargin, true);
        assert!(start >= 21, "the icon is after the margin: {start}");
        assert!(text >= 41, "and the text after the icon: {text}");
    }
}
