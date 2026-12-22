//! What every themable thing looks like in every state.
//!
//! A [`Style`] answers one question: the [`ElementStyle`] of a [`StyleElement`] in
//! a [`WidgetState`]. It is resolved once from [`StyleLayers`], the four
//! layers a style file writes (02 §10.1), each overriding the one before:
//!
//! 1. the default, for everything;
//! 2. one state, for every element;
//! 3. one element, in every state;
//! 4. one element in one state.
//!
//! These replace Fluxbox's wildcard resource matching. Drawing never cascades:
//! it looks the resolved style up. Style files are TOML (`style/file.rs`
//! reads them); the default style is one too, `data/styles/default.toml`, built
//! in and installed, after the `nacitar_fbstyle` Fluxbox style.

mod dialog_palette;
mod file;
pub mod options;
mod values;

use std::borrow::Cow;
use std::collections::HashMap;
use std::sync::Arc;
use std::sync::LazyLock;

use crate::color::Color;
use crate::corner::{CornerRadii, CornerSet};
use crate::geometry::Insets;
use crate::image::Image;
use crate::length::Length;
use crate::text::{Font, FontWeight, Justify, TextEffect, TextStyle, Typesetter};
use crate::texture::Texture;
use crate::widget::{Glyph, MarkSide};

/// Something a style describes the look of.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, strum::EnumIter)]
pub enum StyleElement {
    /// The background of a window's titlebar.
    Titlebar,
    /// The area showing a window's title.
    Label,
    /// A titlebar button (close, maximize…).
    Button,
    /// The strip along a window's bottom edge.
    Handle,
    /// The resize grips at the handle's ends.
    Grip,
    /// The line around a window.
    Border,
    /// The taskbar's background.
    Taskbar,
    /// A taskbar button, such as the next-workspace arrow.
    TaskbarButton,
    /// A button of the user's own on the taskbar: text, an icon or both.
    TaskbarTextButton,
    /// The name of the workspace shown, on the taskbar.
    TaskbarWorkspace,
    /// The clock on the taskbar.
    TaskbarClock,
    /// One window's entry in the taskbar's window list.
    WindowListEntry,
    /// The window list when it lists no window.
    WindowListEmpty,
    /// A menu's title.
    MenuTitle,
    /// A menu's body, behind its items, and its outline.
    MenuFrame,
    /// A menu's item; its `hovered` state is the highlighted one.
    MenuItem,
    /// The outline a resize shows while the window keeps its size: its
    /// `border` is the lines' width and color.
    Wireframe,
    /// A tooltip: a title too long for its place, or a tray item's text.
    Tooltip,
    /// vaht's warning about its own configuration.
    ///
    /// vaht draws it with the built-in style whatever the user's says, so a
    /// broken style cannot hide what is broken.
    Warning,
}

impl StyleElement {
    /// Returns the element's name in style files, a dotted path.
    #[must_use]
    pub const fn path(self) -> &'static str {
        match self {
            Self::Titlebar => "window.titlebar",
            Self::Label => "window.label",
            Self::Button => "window.button",
            Self::Handle => "window.handle",
            Self::Grip => "window.grip",
            Self::Border => "window.border",
            Self::Taskbar => "taskbar",
            Self::TaskbarButton => "taskbar.button",
            Self::TaskbarTextButton => "taskbar.text-button",
            Self::TaskbarWorkspace => "taskbar.workspace",
            Self::TaskbarClock => "taskbar.clock",
            Self::WindowListEntry => "taskbar.window-list.entry",
            Self::WindowListEmpty => "taskbar.window-list.empty",
            Self::MenuTitle => "menu.title",
            Self::MenuFrame => "menu.frame",
            Self::MenuItem => "menu.item",
            Self::Wireframe => "wireframe",
            Self::Tooltip => "tooltip",
            Self::Warning => "warning",
        }
    }

    /// Returns whether the element is a bar that holds parts side by side.
    ///
    /// Its `padding` is the room kept around them and its `spacing` the room
    /// between. (For any other element, `padding` is the room inside the
    /// element round its own text or picture.)
    #[must_use]
    pub const fn is_bar_of_parts(self) -> bool {
        matches!(self, Self::Titlebar | Self::Taskbar)
    }

    /// Returns whether the element is a part drawn with its own `border`
    /// line around it: the parts of the taskbar. (A window's, a menu's and
    /// the taskbar's own borders are drawn as outlines around the whole.)
    #[must_use]
    pub const fn has_border_of_its_own(self) -> bool {
        matches!(
            self,
            Self::TaskbarButton
                | Self::TaskbarTextButton
                | Self::TaskbarWorkspace
                | Self::TaskbarClock
                | Self::WindowListEntry
                | Self::WindowListEmpty
        )
    }

    /// Returns the element named `path` in style files.
    #[must_use]
    pub fn at_path(path: &str) -> Option<Self> {
        <Self as strum::IntoEnumIterator>::iter().find(|element| element.path() == path)
    }
}

/// The state a widget is drawn in.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, strum::EnumIter)]
pub enum WidgetState {
    /// Part of the focused window, or otherwise active.
    Focused,
    /// Part of an unfocused window.
    Unfocused,
    /// Part of an unfocused window that wants attention.
    Urgent,
    /// Held down by the pointer.
    Pressed,
    /// Under the pointer, or chosen with the keyboard: a menu's highlighted
    /// item.
    Hovered,
    /// Not usable now: a menu item that does nothing.
    Disabled,
}

impl WidgetState {
    /// Returns the state's name in style files.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Focused => "focused",
            Self::Unfocused => "unfocused",
            Self::Urgent => "urgent",
            Self::Pressed => "pressed",
            Self::Hovered => "hovered",
            Self::Disabled => "disabled",
        }
    }

    /// Returns the state named `name` in style files.
    #[must_use]
    pub fn named(name: &str) -> Option<Self> {
        <Self as strum::IntoEnumIterator>::iter().find(|state| state.name() == name)
    }
}

/// A line drawn around an element.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct BorderStyle {
    /// How thick, in pixels; 0 for none.
    pub width: u32,
    /// The color of the border lines.
    pub color: Color,
}

/// The pictures drawn in place of a button's own.
///
/// It is an image for each glyph that has one (Fluxbox's `window.close.pixmap`
/// and the like).
#[derive(Debug, Clone, PartialEq, Eq, Hash, Default)]
pub struct GlyphImages(Vec<(Glyph, Arc<Image>)>);

impl GlyphImages {
    /// Returns the image for `glyph`, if it has one.
    #[must_use]
    pub fn get(&self, glyph: Glyph) -> Option<&Arc<Image>> {
        self.0
            .iter()
            .find(|(known, _)| *known == glyph)
            .map(|(_, image)| image)
    }

    /// Returns these with `glyph` drawn as `image`.
    #[must_use]
    pub fn with(mut self, glyph: Glyph, image: Arc<Image>) -> Self {
        self.0.retain(|(known, _)| *known != glyph);
        self.0.push((glyph, image));
        self
    }

    /// Returns whether no glyph has an image.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
}

/// How one element looks in one state, every property decided.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct ElementStyle {
    /// The background.
    pub texture: Texture,
    /// How text is drawn.
    pub text: TextStyle,
    /// The color of a button's picture.
    pub glyph_color: Color,
    /// The images that take the place of a button's pictures.
    pub glyph_images: GlyphImages,
    /// Whether a maximized window's maximize button is drawn as a restore
    /// button; if not, it stays the maximize button.
    pub restore_glyph: bool,
    /// Space between the edges and the content.
    pub padding: Insets,
    /// Space between one part of the content and the next.
    ///
    /// It is for an element that holds a row or column of them (a titlebar,
    /// the taskbar).
    pub spacing: u32,
    /// The line around it.
    pub border: BorderStyle,
    /// The height of a bar, in pixels.
    ///
    /// It is `None` where the element is not a bar, or the bar takes the
    /// default.
    pub height: Option<u32>,
    /// How round its rounded corners are, in pixels; 0 for square.
    pub corner_radius: u32,
    /// Which corners are rounded.
    pub rounded_corners: CornerSet,
    /// A menu item's submenu bullet.
    pub bullet: Bullet,
    /// Which side of a menu item its bullet, and a toggle's check, are on.
    pub bullet_side: MarkSide,
    /// The mark of a chosen menu item.
    pub check: CheckMark,
    /// How opaque the whole of it is drawn, 0 (clear) to 255 (opaque).
    ///
    /// It is the taskbar's, a menu's (its `menu.frame`) or a tooltip's.
    pub alpha: u8,
    /// The color of a menu's separators, where the style gives its
    /// `menu.frame` one; [`ElementStyle::separator`] decides.
    pub separator_color: Option<Color>,
}

/// A menu's submenu bullet (Fluxbox's `menu.bullet`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum Bullet {
    /// None.
    Empty,
    /// A triangle pointing outward.
    #[default]
    Triangle,
    /// A square's outline.
    Square,
    /// A small diamond.
    Diamond,
    /// A chevron: `>`.
    Chevron,
    /// Two chevrons: `>>`.
    DoubleChevron,
}

/// The mark of a chosen menu item.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum CheckMark {
    /// A filled square (Fluxbox's).
    #[default]
    Box,
    /// A tick.
    Tick,
}

impl CheckMark {
    /// Returns the picture of this mark.
    #[must_use]
    pub const fn glyph(self) -> Glyph {
        match self {
            Self::Box => Glyph::Check,
            Self::Tick => Glyph::Tick,
        }
    }
}

impl Bullet {
    /// Returns the picture of this bullet on `side`; none for no bullet.
    #[must_use]
    pub const fn glyph(self, side: MarkSide) -> Option<Glyph> {
        match (self, side) {
            (Self::Empty, _) => None,
            (Self::Triangle, MarkSide::Right) => Some(Glyph::BulletRight),
            (Self::Triangle, MarkSide::Left) => Some(Glyph::BulletLeft),
            (Self::Square, _) => Some(Glyph::BulletSquare),
            (Self::Diamond, _) => Some(Glyph::BulletDiamond),
            (Self::Chevron, _) => Some(Glyph::BulletChevron),
            (Self::DoubleChevron, _) => Some(Glyph::BulletDoubleChevron),
        }
    }
}

impl ElementStyle {
    /// Returns the color of a menu's separators: the text's, as Fluxbox
    /// draws them, unless the style says.
    #[must_use]
    pub fn separator(&self) -> Color {
        self.separator_color.unwrap_or(self.text.color)
    }

    /// Returns how opaque the whole of it is drawn, 0.0 to 1.0.
    #[must_use]
    pub fn opacity(&self) -> f32 {
        f32::from(self.alpha) / 255.0
    }

    /// Returns how round each corner is.
    #[must_use]
    pub fn corner_radii(&self) -> CornerRadii {
        CornerRadii::of(self.corner_radius, self.rounded_corners.iter())
    }

    /// The style of an element nothing in the style mentions.
    fn fallback() -> Self {
        Self {
            texture: Texture::solid(Color::rgb(64, 64, 64)),
            text: TextStyle {
                font: Font {
                    family: "DejaVu Sans".to_owned(),
                    size_points: 9,
                    weight: FontWeight::Normal,
                    is_italic: false,
                },
                color: Color::WHITE,
                effect: TextEffect::None,
                justify: Justify::Left,
            },
            glyph_color: Color::WHITE,
            glyph_images: GlyphImages::default(),
            restore_glyph: true,
            padding: Insets::default(),
            spacing: 0,
            border: BorderStyle::default(),
            height: None,
            corner_radius: 0,
            rounded_corners: CornerSet::ALL,
            bullet: Bullet::Triangle,
            bullet_side: MarkSide::Right,
            check: CheckMark::Box,
            alpha: u8::MAX,
            separator_color: None,
        }
    }
}

/// Part of a style: the properties one layer of a style sets.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ElementStylePatch {
    /// The background, if this layer sets it.
    pub texture: Option<Texture>,
    /// The typeface, if this layer sets it.
    pub font: Option<Font>,
    /// The text color, if this layer sets it.
    pub text_color: Option<Color>,
    /// The text effect, if this layer sets it.
    pub text_effect: Option<TextEffect>,
    /// The text's justification, if this layer sets it.
    pub justify: Option<Justify>,
    /// The button picture color, if this layer sets it.
    pub glyph_color: Option<Color>,
    /// The images for button pictures, which this layer adds to the ones
    /// before it.
    pub glyph_images: GlyphImages,
    /// Whether the maximize button shows restore while maximized, if this
    /// layer says.
    pub restore_glyph: Option<bool>,
    /// The padding (top, right, bottom, left), if this layer sets it.
    pub padding: Option<[Length; 4]>,
    /// The spacing between contents, if this layer sets it.
    pub spacing: Option<Length>,
    /// The border, if this layer sets it.
    pub border: Option<BorderPatch>,
    /// The bar height, if this layer sets it.
    pub height: Option<Length>,
    /// The corner radius, if this layer sets it.
    pub corner_radius: Option<Length>,
    /// Which corners are rounded, if this layer says.
    pub rounded_corners: Option<CornerSet>,
    /// The submenu bullet, if this layer sets it.
    pub bullet: Option<Bullet>,
    /// The bullet's side, if this layer sets it.
    pub bullet_side: Option<MarkSide>,
    /// The mark of a chosen item, if this layer sets it.
    pub check: Option<CheckMark>,
    /// How opaque the whole element is, if this layer sets it.
    pub alpha: Option<u8>,
    /// The color of a menu's separators, if this layer sets it.
    pub separator_color: Option<Color>,
}

/// A border as a layer writes it: its width may be relative to the font.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BorderPatch {
    /// How thick.
    pub width: Length,
    /// The color of the border lines, if the patch sets it.
    pub color: Color,
}

impl ElementStylePatch {
    /// Returns whether any length this patch sets is a number of lines of
    /// the font, which has to be measured.
    fn uses_line(&self) -> bool {
        self.padding
            .is_some_and(|padding| padding.iter().any(|side| side.uses_line()))
            || [self.spacing, self.height, self.corner_radius]
                .into_iter()
                .flatten()
                .any(Length::uses_line)
            || self.border.is_some_and(|border| border.width.uses_line())
    }

    /// Overrides in `style` every property this patch sets.
    ///
    /// A length in `em` is `em` pixels (the size of the element's final font)
    /// and one in `lh` is `line` pixels (its height).
    fn apply_to(&self, style: &mut ElementStyle, em: f32, line: f32) {
        if let Some(texture) = &self.texture {
            style.texture = texture.clone();
        }
        if let Some(font) = &self.font {
            style.text.font = font.clone();
        }
        if let Some(color) = self.text_color {
            style.text.color = color;
        }
        if let Some(effect) = self.text_effect {
            style.text.effect = effect;
        }
        if let Some(justify) = self.justify {
            style.text.justify = justify;
        }
        if let Some(color) = self.glyph_color {
            style.glyph_color = color;
        }
        if let Some(color) = self.separator_color {
            style.separator_color = Some(color);
        }
        if let Some(shows_restore) = self.restore_glyph {
            style.restore_glyph = shows_restore;
        }
        for (glyph, image) in &self.glyph_images.0 {
            style.glyph_images =
                std::mem::take(&mut style.glyph_images).with(*glyph, Arc::clone(image));
        }
        if let Some([top, right, bottom, left]) = self.padding {
            style.padding = Insets {
                top: top.to_pixels(em, line),
                right: right.to_pixels(em, line),
                bottom: bottom.to_pixels(em, line),
                left: left.to_pixels(em, line),
            };
        }
        if let Some(spacing) = self.spacing {
            style.spacing = spacing.to_pixels(em, line);
        }
        if let Some(border) = self.border {
            style.border = BorderStyle {
                width: border.width.to_pixels(em, line),
                color: border.color,
            };
        }
        if let Some(height) = self.height {
            style.height = Some(height.to_pixels(em, line));
        }
        if let Some(radius) = self.corner_radius {
            style.corner_radius = radius.to_pixels(em, line);
        }
        if let Some(bullet) = self.bullet {
            style.bullet = bullet;
        }
        if let Some(side) = self.bullet_side {
            style.bullet_side = side;
        }
        if let Some(check) = self.check {
            style.check = check;
        }
        if let Some(corners) = self.rounded_corners {
            style.rounded_corners = corners;
        }
        if let Some(alpha) = self.alpha {
            style.alpha = alpha;
        }
    }
}

/// Sizes the compositor lays windows and bars out by, from the style.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Metrics {
    /// The height of a window's titlebar.
    pub titlebar_height: u32,
    /// The width of the line around a window.
    pub border_width: u32,
    /// The height of the strip along a window's bottom edge.
    pub handle_height: u32,
    /// The taskbar's height in pixels, with its border.
    pub taskbar_height: u32,
    /// How round a window frame's corners are.
    pub frame_corners: CornerRadii,
    /// How menus are laid out.
    pub menu: MenuMetrics,
}

/// Sizes menus are laid out by, from the style.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct MenuMetrics {
    /// The height of a menu's title.
    pub title_height: u32,
    /// The height of each item.
    pub item_height: u32,
    /// The width of the outline around a menu, and under its title.
    pub border_width: u32,
    /// How round a menu's corners are.
    pub corners: CornerRadii,
    /// A submenu item's bullet.
    pub bullet: Bullet,
    /// Which side bullets and checks are on.
    pub bullet_side: MarkSide,
}

/// A style as written: four layers of patches, not yet resolved.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct StyleLayers {
    /// Applies to everything.
    pub default: ElementStylePatch,
    /// Applies to every element in one state.
    pub by_state: HashMap<WidgetState, ElementStylePatch>,
    /// Applies to one element in every state.
    pub by_element: HashMap<StyleElement, ElementStylePatch>,
    /// Applies to one element in one state.
    pub by_element_state: HashMap<(StyleElement, WidgetState), ElementStylePatch>,
    /// The options the style declares, and the choices in effect.
    pub options: options::StyleOptions,
    /// What was wrong with a choice made, a sentence each; the option's
    /// default was used in its place.
    pub problems: Vec<String>,
}

/// A resolved style: a complete style for every element in every state.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Style {
    /// The style of each element in each state.
    styles: HashMap<(StyleElement, WidgetState), ElementStyle>,
    /// How an element looks with the pointer on it, in each state.
    ///
    /// Its look in that state has what its `hovered` section sets laid over
    /// it, for an element that has such a section (a style that has none looks
    /// the same hovered or not).
    hovered: HashMap<(StyleElement, WidgetState), ElementStyle>,
    /// The options the style declares, and the choices in effect.
    options: options::StyleOptions,
    /// What was wrong with a choice made, a sentence each.
    option_problems: Vec<String>,
    /// The sizes laid out by, worked out once when the style is resolved:
    /// they change only with the style.
    metrics: Metrics,
}

impl Style {
    /// The height of a bar whose style sets none, in pixels.
    pub const DEFAULT_BAR_HEIGHT: u32 = 20;

    /// The name of the default style: `styles/default.toml`, which vaht has a copy
    /// of built in, so it needs no file.
    pub const DEFAULT_NAME: &str = vaht_ipc::LookChoice::DEFAULT_STYLE;

    /// The default style, as a style file: `data/styles/default.toml`.
    ///
    /// It is the one file that is both built in and installed for people to
    /// read and copy.
    pub const BUILT_IN: &str = include_str!("../../../data/styles/default.toml");

    /// Resolves `layers`, applying them in cascade order. A length that is a
    /// number of lines of text is measured with the system's fonts, which are
    /// loaded only if there is one.
    #[must_use]
    pub fn resolve(layers: &StyleLayers) -> Self {
        let mut typesetter: Option<Typesetter> = None;
        let mut known: HashMap<Font, f32> = HashMap::new();
        Self::resolve_with(layers, &mut |font| {
            *known.entry(font.clone()).or_insert_with(|| {
                let typesetter = typesetter
                    .get_or_insert_with(|| Typesetter::new(Typesetter::DEFAULT_DOTS_PER_INCH));
                #[expect(
                    clippy::cast_precision_loss,
                    reason = "a font's height is a few dozen pixels"
                )]
                let height = typesetter.font_height(font) as f32;
                height
            })
        })
    }

    /// Resolves `layers` as [`Style::resolve`] does.
    ///
    /// `line_height` gives the height of a line of a font, in pixels, for a
    /// length that needs one.
    #[must_use]
    pub fn resolve_with(layers: &StyleLayers, line_height: &mut dyn FnMut(&Font) -> f32) -> Self {
        let mut styles = HashMap::new();
        for element in <StyleElement as strum::IntoEnumIterator>::iter() {
            for state in <WidgetState as strum::IntoEnumIterator>::iter() {
                let patches = Self::cascade(layers, element, state);
                // An em and a line are the size and the height of the
                // element's font, which the last layer to set one decides, so
                // the font is found before the lengths that may be in terms
                // of it.
                let font = patches
                    .iter()
                    .rev()
                    .find_map(|patch| patch.font.as_ref())
                    .cloned()
                    .unwrap_or_else(|| ElementStyle::fallback().text.font);
                let (em, line) = Self::font_units(
                    &font,
                    patches.iter().any(|patch| patch.uses_line()),
                    line_height,
                );
                let mut style = ElementStyle::fallback();
                for patch in patches {
                    patch.apply_to(&mut style, em, line);
                }
                styles.insert((element, state), style);
            }
        }
        let mut hovered = HashMap::new();
        for ((element, state), patch) in &layers.by_element_state {
            if *state != WidgetState::Hovered {
                continue;
            }
            for base in <WidgetState as strum::IntoEnumIterator>::iter() {
                let Some(style) = styles.get(&(*element, base)) else {
                    continue;
                };
                let mut over = style.clone();
                let font = patch.font.as_ref().unwrap_or(&style.text.font);
                let (em, line) = Self::font_units(font, patch.uses_line(), line_height);
                patch.apply_to(&mut over, em, line);
                hovered.insert((*element, base), over);
            }
        }
        Self {
            metrics: Self::measure(&styles),
            styles,
            hovered,
            options: layers.options.clone(),
            option_problems: layers.problems.clone(),
        }
    }

    /// Returns the patches of `layers` that make `element` in `state`, in order.
    ///
    /// A window wanting attention looks as an unfocused one does, under the
    /// attention colors, so that a style that says nothing of it still shows it.
    fn cascade(
        layers: &StyleLayers,
        element: StyleElement,
        state: WidgetState,
    ) -> Vec<&ElementStylePatch> {
        // The built-in style's own look, which a style with none of its own
        // takes.
        static ATTENTION: LazyLock<StyleLayers> = LazyLock::new(|| {
            StyleLayers::from_toml(Style::BUILT_IN).expect("the built-in style is valid (tested)")
        });
        let of_state = |state| {
            [
                layers.by_state.get(&state),
                layers.by_element_state.get(&(element, state)),
            ]
        };
        let by_element = layers.by_element.get(&element);
        if state == WidgetState::Urgent {
            let [all_unfocused, unfocused] = of_state(WidgetState::Unfocused);
            let [all_urgent, urgent] = of_state(state);
            let attention = ATTENTION.by_element_state.get(&(element, state));
            [
                Some(&layers.default),
                all_unfocused,
                by_element,
                unfocused,
                attention,
                all_urgent,
                urgent,
            ]
            .into_iter()
            .flatten()
            .collect()
        } else {
            let [all, own] = of_state(state);
            [Some(&layers.default), all, by_element, own]
                .into_iter()
                .flatten()
                .collect()
        }
    }

    /// Returns what an em and a line of `font` are, in pixels; a line is
    /// measured only if `needs_line`.
    fn font_units(
        font: &Font,
        needs_line: bool,
        line_height: &mut dyn FnMut(&Font) -> f32,
    ) -> (f32, f32) {
        let line = if needs_line { line_height(font) } else { 0.0 };
        (font.em_pixels(), line)
    }

    /// Returns the built-in style: dark gray gradients with white, haloed
    /// text, after the `nacitar_fbstyle` Fluxbox style.
    ///
    /// # Panics
    ///
    /// Panics if the built-in style file is invalid; a unit test makes sure
    /// it is not.
    #[must_use]
    pub fn built_in() -> Self {
        Self::resolve(
            &StyleLayers::from_toml(Self::BUILT_IN).expect("the built-in style is valid (tested)"),
        )
    }

    /// Returns the built-in style with the choices `selection` makes of its
    /// options.
    ///
    /// # Panics
    ///
    /// Panics if the built-in style file is invalid; a unit test makes sure
    /// it is not.
    #[must_use]
    pub fn built_in_selecting(selection: &options::Selection<'_>) -> Self {
        Self::resolve(
            &StyleLayers::from_toml_selecting(Self::BUILT_IN, selection)
                .expect("the built-in style is valid (tested)"),
        )
    }

    /// Returns the options the style declares, with the choice in effect.
    #[must_use]
    pub const fn options(&self) -> &options::StyleOptions {
        &self.options
    }

    /// Returns what was wrong with a choice made of the style's options, a
    /// sentence each.
    ///
    /// The option's default is in effect for each.
    #[must_use]
    pub fn option_problems(&self) -> &[String] {
        &self.option_problems
    }

    /// Returns how `element` looks in `state`.
    ///
    /// # Panics
    ///
    /// Never: resolution gives every element a style in every state.
    #[must_use]
    pub fn element_style(&self, element: StyleElement, state: WidgetState) -> &ElementStyle {
        self.styles
            .get(&(element, state))
            .expect("resolution styles every element in every state")
    }

    /// Returns each typeface the style draws text in, once: what a
    /// typesetter is [warmed](crate::Typesetter::warm) with.
    #[must_use]
    pub fn fonts(&self) -> Vec<Font> {
        let mut fonts: Vec<Font> = Vec::new();
        for style in self.styles.values().chain(self.hovered.values()) {
            if !fonts.contains(&style.text.font) {
                fonts.push(style.text.font.clone());
            }
        }
        fonts
    }

    /// Returns how `element` looks in `state`, with the pointer on it if
    /// `is_hovered`.
    ///
    /// It is its own look, with what its `hovered` section sets laid over it.
    #[must_use]
    pub fn element_style_under_pointer(
        &self,
        element: StyleElement,
        state: WidgetState,
        is_hovered: bool,
    ) -> Cow<'_, ElementStyle> {
        let style = self.element_style(element, state);
        match self.hovered.get(&(element, state)).filter(|_| is_hovered) {
            Some(hovered) => Cow::Borrowed(hovered),
            None => Cow::Borrowed(style),
        }
    }

    /// Returns the sizes the compositor lays windows and bars out by: the
    /// focused styles' heights and border width. Worked out when the style
    /// was resolved, not each time.
    #[must_use]
    pub const fn metrics(&self) -> Metrics {
        self.metrics
    }

    /// Works out the sizes laid out by from the resolved `styles`.
    fn measure(styles: &HashMap<(StyleElement, WidgetState), ElementStyle>) -> Metrics {
        let focused = |element| {
            styles
                .get(&(element, WidgetState::Focused))
                .expect("resolution styles every element in every state")
        };
        let bar = |element| focused(element).height.unwrap_or(Self::DEFAULT_BAR_HEIGHT);
        Metrics {
            titlebar_height: bar(StyleElement::Titlebar),
            border_width: focused(StyleElement::Border).border.width,
            handle_height: focused(StyleElement::Handle).height.unwrap_or(0),
            taskbar_height: bar(StyleElement::Taskbar),
            frame_corners: focused(StyleElement::Border).corner_radii(),
            menu: MenuMetrics {
                title_height: bar(StyleElement::MenuTitle),
                item_height: bar(StyleElement::MenuItem),
                border_width: focused(StyleElement::MenuFrame).border.width,
                corners: focused(StyleElement::MenuFrame).corner_radii(),
                bullet: focused(StyleElement::MenuItem).bullet,
                bullet_side: focused(StyleElement::MenuItem).bullet_side,
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_style_that_says_nothing_of_attention_still_shows_it() {
        let style = Style::resolve(&StyleLayers::from_toml("").expect("an empty style"));
        for element in [StyleElement::Label, StyleElement::WindowListEntry] {
            assert_ne!(
                style.element_style(element, WidgetState::Urgent),
                style.element_style(element, WidgetState::Unfocused),
                "{element:?}"
            );
        }
    }

    #[test]
    fn a_style_lists_each_typeface_it_draws_in_once() {
        let style = Style::built_in();
        let fonts = style.fonts();
        assert!(!fonts.is_empty(), "the built-in style draws text");
        for (index, font) in fonts.iter().enumerate() {
            assert!(!fonts[..index].contains(font), "{font:?} is listed twice");
        }
        let tooltip = &style
            .element_style(StyleElement::Tooltip, WidgetState::Focused)
            .text
            .font;
        assert!(fonts.contains(tooltip), "the tooltip's typeface is listed");
    }

    /// Layers whose only setting is the default text color, to build on.
    fn layers_with_default_red_text() -> StyleLayers {
        StyleLayers {
            default: ElementStylePatch {
                text_color: Some(Color::rgb(255, 0, 0)),
                ..ElementStylePatch::default()
            },
            by_state: HashMap::new(),
            by_element: HashMap::new(),
            by_element_state: HashMap::new(),
            ..StyleLayers::default()
        }
    }

    /// A patch setting only the text color.
    fn text_color(color: Color) -> ElementStylePatch {
        ElementStylePatch {
            text_color: Some(color),
            ..ElementStylePatch::default()
        }
    }

    #[test]
    fn each_layer_overrides_the_ones_before_it() {
        let (green, blue, white) = (Color::rgb(0, 255, 0), Color::rgb(0, 0, 255), Color::WHITE);
        let mut layers = layers_with_default_red_text();
        layers
            .by_state
            .insert(WidgetState::Unfocused, text_color(green));
        layers
            .by_element
            .insert(StyleElement::Label, text_color(blue));
        layers.by_element_state.insert(
            (StyleElement::Label, WidgetState::Pressed),
            text_color(white),
        );
        let style = Style::resolve(&layers);
        let color = |element, state| style.element_style(element, state).text.color;

        assert_eq!(
            color(StyleElement::Button, WidgetState::Focused),
            Color::rgb(255, 0, 0)
        );
        assert_eq!(
            color(StyleElement::Button, WidgetState::Unfocused),
            green,
            "state beats default"
        );
        assert_eq!(
            color(StyleElement::Label, WidgetState::Unfocused),
            blue,
            "element beats state"
        );
        assert_eq!(
            color(StyleElement::Label, WidgetState::Pressed),
            white,
            "element and state beat all"
        );
    }

    #[test]
    fn a_patch_changes_only_what_it_sets() {
        let mut layers = layers_with_default_red_text();
        layers.by_element.insert(
            StyleElement::Button,
            ElementStylePatch {
                glyph_color: Some(Color::BLACK),
                ..ElementStylePatch::default()
            },
        );
        let style = Style::resolve(&layers)
            .element_style(StyleElement::Button, WidgetState::Focused)
            .clone();
        assert_eq!(style.glyph_color, Color::BLACK);
        assert_eq!(
            style.text.color,
            Color::rgb(255, 0, 0),
            "the default's text color survives"
        );
    }

    #[test]
    fn the_built_in_style_styles_focus_and_pressing_differently() {
        let style = Style::built_in();
        let texture = |state| {
            style
                .element_style(StyleElement::Button, state)
                .texture
                .clone()
        };
        // A button has no face of its own: it is drawn on the titlebar, in
        // another color of picture when the window is not focused.
        assert_eq!(
            texture(WidgetState::Focused),
            texture(WidgetState::Unfocused)
        );
        let glyph = |state| style.element_style(StyleElement::Button, state).glyph_color;
        assert_ne!(glyph(WidgetState::Focused), glyph(WidgetState::Unfocused));
        assert_eq!(
            texture(WidgetState::Pressed).bevel,
            crate::texture::Bevel::Sunken
        );
    }

    #[test]
    fn the_built_in_styles_grips_stand_out_from_its_handle() {
        let style = Style::built_in();
        for state in [WidgetState::Focused, WidgetState::Unfocused] {
            let texture = |element| style.element_style(element, state).texture.clone();
            assert_eq!(
                texture(StyleElement::Grip).bevel,
                crate::texture::Bevel::Raised,
                "{state:?}: a grip is raised"
            );
            assert_eq!(
                texture(StyleElement::Handle).bevel,
                crate::texture::Bevel::Flat,
                "{state:?}: the strip between them is flat"
            );
        }
    }

    #[test]
    fn the_metrics_come_from_the_bars_and_the_border() {
        let metrics = Style::built_in().metrics();
        assert_eq!(
            metrics,
            Metrics {
                titlebar_height: 20,
                border_width: 1,
                handle_height: 6,
                taskbar_height: 20,
                frame_corners: CornerRadii::SQUARE,
                menu: MenuMetrics {
                    title_height: 20,
                    item_height: 20,
                    border_width: 1,
                    corners: CornerRadii::of(8, <crate::Corner as strum::IntoEnumIterator>::iter()),
                    bullet: Bullet::Chevron,
                    bullet_side: MarkSide::Right,
                },
            }
        );
    }

    #[test]
    fn every_element_and_state_has_a_name_that_finds_it() {
        for element in <StyleElement as strum::IntoEnumIterator>::iter() {
            assert_eq!(StyleElement::at_path(element.path()), Some(element));
        }
        for state in <WidgetState as strum::IntoEnumIterator>::iter() {
            assert_eq!(WidgetState::named(state.name()), Some(state));
        }
    }
}
