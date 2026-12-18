//! The popup that says a key mode is on and what its keys do (02 §6).
//!
//! It is drawn low on the output the pointer is on, in the style's menu
//! look: a `menu.title` bar over a `menu.frame` body. Each key has a row of
//! light caps and what it does; the four arrow keys bound alike are an
//! inverted T of caps. A rule, then the key that ends the mode ("Esc to
//! leave"), closes it. A mode that passes every key on says so instead, and
//! shows it only for a moment on entry, and again when a key that `[keys]`
//! binds is pressed in it.

use smithay::utils::{Logical, Point, Rectangle, Scale};
use vaht_ui::{
    Panel, PanelContent, SizePolicy, Style, StyleElement, Typesetter, Widget, WidgetState,
};

use crate::Compositor;
use crate::config::PopupView;
use crate::event_source::Timer;
use crate::scene::{Outline, PanelTexture, SceneItem};
use crate::typesetting::Typesetting;

/// What vaht logs, at debug level, when the popup is shown; tests wait for it.
pub const KEY_MODE_POPUP_SHOWN: &str = "the key mode popup is shown";
/// What vaht logs, at debug level, when the popup is hidden.
pub const KEY_MODE_POPUP_HIDDEN: &str = "the key mode popup is hidden";

/// How far above the bottom of the output the popup's bottom is.
const RISE: i32 = 120;
/// What is kept free at the popup's sides.
const MARGIN: u32 = 16;
/// What is kept free below the title, and under the last line.
const EDGE: u32 = 10;
/// Room between a row's keys and what they do.
const COLUMN_GAP: u32 = 8;
/// Room between one cap and the next.
const CAP_GAP: u32 = 4;
/// Room kept at each side of a cap's label.
const CAP_SIDE: u32 = 8;
/// Room above and below a row's caps.
const ROW_LIFT: u32 = 2;
/// Room above and below the rule.
const RULE_GAP: u32 = 7;
/// The label of the joint of a chord's caps.
const JOIN: &str = "+";
/// The arrows of a cluster, in the order of its caps: the one on top, then
/// the three below.
const CLUSTER: [&str; 4] = ["Up", "Left", "Down", "Right"];

/// The popup: which mode it is of, and what is shown.
#[derive(Debug, Default)]
pub(crate) struct ModePopup {
    /// The key mode the popup follows, `None` for `[keys]`.
    pub(crate) mode: Option<String>,
    /// What is drawn, if anything.
    pub(crate) shown: Option<Shown>,
    /// Hides what is drawn when it runs out; held so another replaces it.
    pub(crate) hide_timer: Option<Timer<Compositor>>,
}

/// A popup drawn.
#[derive(Debug)]
pub(crate) struct Shown {
    /// Where it is, its border included.
    area: Rectangle<i32, Logical>,
    /// How wide its border is.
    border: i32,
    /// Its pixels.
    texture: PanelTexture,
    /// Its border.
    outline: Outline,
    /// How opaque it is drawn.
    opacity: f32,
}

/// One piece of a line: a cap, or the plus between a chord's caps.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Piece {
    /// What is written on it.
    label: String,
    /// How wide it is.
    width: u32,
    /// Whether it is the plus, not a cap.
    is_join: bool,
}

/// A run of caps, measured.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
struct Caps(Vec<Piece>);

impl Caps {
    /// Returns how wide the pieces are together.
    fn width(&self) -> u32 {
        let gaps = u32::try_from(self.0.len().saturating_sub(1)).unwrap_or(0) * CAP_GAP;
        self.0.iter().map(|piece| piece.width).sum::<u32>() + gaps
    }
}

/// One thing in the body of the popup.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Item {
    /// Keys at the left and what they do beside them.
    Row {
        /// The keys.
        caps: Caps,
        /// What they do.
        phrase: String,
        /// How wide that is, with its padding.
        phrase_width: u32,
    },
    /// The four arrows, as an inverted T in the middle.
    Cluster(Caps),
    /// Words in the middle: a note, or what the keys at its left do.
    Centered {
        /// The caps before the words, if any.
        caps: Caps,
        /// The words.
        text: String,
        /// How wide they are, with their padding.
        text_width: u32,
        /// Whether they are the weaker kind.
        is_weak: bool,
    },
    /// A line across.
    Rule,
}

/// What the popup's panel shows.
#[derive(Debug, Clone, PartialEq, Eq)]
struct PopupContent {
    /// The title.
    title: String,
    /// How tall the title bar is.
    title_height: u32,
    /// What is under it, top to bottom.
    items: Vec<Item>,
    /// How tall a row is.
    row_height: u32,
    /// How wide the caps column of the rows is.
    caps_column: u32,
}

impl PopupContent {
    /// Returns an empty spacer `length` long along its parent's axis.
    fn spacer(length: u32) -> Widget<()> {
        Widget::fill(StyleElement::MenuFrame)
            .with_size(SizePolicy::Fixed(length))
            .without_background()
    }

    /// Returns a spacer that takes the room left over, to center what is
    /// beside it.
    fn springy() -> Widget<()> {
        Widget::fill(StyleElement::MenuFrame)
            .with_size(SizePolicy::Fill { weight: 1 })
            .without_background()
    }

    /// Returns the widgets of `caps`, caps with the room between them.
    fn caps(&self, caps: &Caps) -> Vec<Widget<()>> {
        let mut parts = Vec::new();
        for (index, piece) in caps.0.iter().enumerate() {
            if index > 0 {
                parts.push(Self::spacer(CAP_GAP));
            }
            let widget = if piece.is_join {
                Widget::text(StyleElement::MenuItem, piece.label.clone())
                    .with_state(WidgetState::Disabled)
                    .with_size(SizePolicy::Fixed(piece.width))
                    .without_background()
            } else {
                let cap = Widget::text(StyleElement::MenuItem, piece.label.clone())
                    .with_keycap()
                    .with_size(SizePolicy::Fixed(self.row_height - 2 * ROW_LIFT))
                    .without_background();
                Widget::column(
                    StyleElement::MenuFrame,
                    vec![Self::spacer(ROW_LIFT), cap, Self::spacer(ROW_LIFT)],
                )
                .with_size(SizePolicy::Fixed(piece.width))
                .without_background()
            };
            parts.push(widget);
        }
        parts
    }

    /// Returns a row of `parts`, `height` tall.
    fn row(parts: Vec<Widget<()>>, height: u32) -> Widget<()> {
        Widget::row(StyleElement::MenuFrame, parts)
            .with_size(SizePolicy::Fixed(height))
            .without_background()
    }

    /// Returns the widgets of `item`, each with its height.
    fn item(&self, item: &Item) -> Vec<Widget<()>> {
        match item {
            Item::Row {
                caps,
                phrase,
                phrase_width,
            } => {
                let mut parts = vec![Self::spacer(MARGIN)];
                parts.extend(self.caps(caps));
                parts.push(Self::spacer(self.caps_column - caps.width() + COLUMN_GAP));
                parts.push(
                    Widget::text(StyleElement::MenuItem, phrase.clone())
                        .with_size(SizePolicy::Fixed(*phrase_width))
                        .without_background(),
                );
                vec![Self::row(parts, self.row_height)]
            }
            Item::Cluster(caps) => {
                // The caps are in `CLUSTER`'s order: up, then left, down and
                // right under it.
                let [up, below @ ..] = caps.0.as_slice() else {
                    return Vec::new();
                };
                let top = Caps(vec![up.clone()]);
                let bottom = Caps(below.to_vec());
                [top, bottom]
                    .iter()
                    .map(|line| {
                        let mut parts = vec![Self::springy()];
                        parts.extend(self.caps(line));
                        parts.push(Self::springy());
                        Self::row(parts, self.row_height)
                    })
                    .collect()
            }
            Item::Centered {
                caps,
                text,
                text_width,
                is_weak,
            } => {
                let mut parts = vec![Self::springy()];
                parts.extend(self.caps(caps));
                let mut words = Widget::text(StyleElement::MenuItem, text.clone())
                    .with_size(SizePolicy::Fixed(*text_width))
                    .without_background();
                if *is_weak {
                    words = words.with_state(WidgetState::Disabled);
                }
                parts.push(words);
                parts.push(Self::springy());
                vec![Self::row(parts, self.row_height)]
            }
            Item::Rule => {
                let line = Self::row(
                    vec![
                        Self::spacer(MARGIN),
                        Widget::rule(StyleElement::MenuFrame)
                            .with_size(SizePolicy::Fill { weight: 1 }),
                        Self::spacer(MARGIN),
                    ],
                    1,
                );
                vec![Self::spacer(RULE_GAP), line, Self::spacer(RULE_GAP)]
            }
        }
    }
}

impl PanelContent for PopupContent {
    type Hit = ();

    fn build(&self) -> Widget<()> {
        let mut parts = vec![
            Widget::text(StyleElement::MenuTitle, self.title.clone())
                .with_size(SizePolicy::Fixed(self.title_height)),
            Self::spacer(EDGE),
        ];
        for item in &self.items {
            parts.extend(self.item(item));
        }
        parts.push(Self::spacer(EDGE));
        Widget::column(StyleElement::MenuFrame, parts)
    }

    fn state(&self) -> WidgetState {
        WidgetState::Focused
    }
}

/// Returns what a key's cap says: "Left" is an arrow, "space" is "Space".
fn cap_label(key: &str) -> String {
    match key {
        "Left" => "←".to_owned(),
        "Right" => "→".to_owned(),
        "Up" => "↑".to_owned(),
        "Down" => "↓".to_owned(),
        "Return" => "Enter".to_owned(),
        "Escape" => "Esc".to_owned(),
        "space" => "Space".to_owned(),
        other => {
            let mut letters = other.chars();
            match (letters.next(), letters.next()) {
                (Some(only), None) => only.to_uppercase().collect(),
                _ => other.to_owned(),
            }
        }
    }
}

/// How tall a cap is and how wide its smallest is: a square.
struct Measure<'a> {
    /// The style.
    style: &'a Style,
    /// What measures text.
    typesetter: &'a mut Typesetter,
    /// How tall a cap is.
    cap_height: u32,
}

impl Measure<'_> {
    /// Returns the width of `text` in menu items, with their padding.
    fn words(&mut self, text: &str) -> u32 {
        if text.is_empty() {
            return 0;
        }
        let item = self
            .style
            .element_style(StyleElement::MenuItem, WidgetState::Focused);
        self.typesetter.text_width(text, &item.text.font) + item.padding.horizontal()
    }

    /// Returns the pieces for `keys`, the keys of one chord or chain.
    fn caps(&mut self, keys: &[String]) -> Caps {
        let item = self
            .style
            .element_style(StyleElement::MenuItem, WidgetState::Focused);
        Caps(
            keys.iter()
                .map(|key| {
                    let is_join = key == JOIN;
                    let label = if is_join {
                        JOIN.to_owned()
                    } else {
                        cap_label(key)
                    };
                    let text = self.typesetter.text_width(&label, &item.text.font);
                    let width = if is_join {
                        text + item.padding.horizontal()
                    } else {
                        (text + 2 * CAP_SIDE).max(self.cap_height)
                    };
                    Piece {
                        label,
                        width,
                        is_join,
                    }
                })
                .collect(),
        )
    }

    /// Returns what the body of the popup for `view` is made of.
    fn items(&mut self, view: &PopupView) -> Vec<Item> {
        let mut items = Vec::new();
        for row in &view.rows {
            let is_cluster = CLUSTER
                .iter()
                .all(|arrow| row.keys.iter().any(|key| key == arrow));
            if is_cluster {
                let ordered: Vec<String> =
                    CLUSTER.iter().map(|arrow| (*arrow).to_owned()).collect();
                items.push(Item::Cluster(self.caps(&ordered)));
                continue;
            }
            let phrase_width = self.words(&row.phrase);
            items.push(Item::Row {
                caps: self.caps(&row.keys),
                phrase: row.phrase.clone(),
                phrase_width,
            });
        }
        if let Some(note) = &view.note {
            let text_width = self.words(note);
            items.push(Item::Centered {
                caps: Caps::default(),
                text: note.clone(),
                text_width,
                is_weak: true,
            });
        }
        if !view.end_keys.is_empty() {
            if !items.is_empty() {
                items.push(Item::Rule);
            }
            let text_width = self.words(&view.end_phrase);
            items.push(Item::Centered {
                caps: self.caps(&view.end_keys),
                text: view.end_phrase.clone(),
                text_width,
                is_weak: true,
            });
        }
        items
    }
}

impl ModePopup {
    /// Returns the elements that draw the popup, topmost first; none while
    /// none shows.
    pub(crate) fn render_elements(&self, scale: Scale<f64>) -> Vec<SceneItem> {
        let Some(shown) = &self.shown else {
            return Vec::new();
        };
        let mut elements = shown.outline.render_elements(scale, shown.opacity);
        let inside = shown.area.loc + Point::from((shown.border, shown.border));
        elements.extend(shown.texture.item(inside, scale, shown.opacity));
        elements
    }

    /// Draws `view` low on the output covering `bounds`, as `style` styles
    /// menus.
    pub(crate) fn draw(
        &mut self,
        view: &PopupView,
        bounds: Rectangle<i32, Logical>,
        Typesetting {
            look: style,
            typesetter,
        }: Typesetting<'_, Style>,
    ) {
        let item = style.element_style(StyleElement::MenuItem, WidgetState::Focused);
        let frame = style.element_style(StyleElement::MenuFrame, WidgetState::Focused);
        let title_style = style.element_style(StyleElement::MenuTitle, WidgetState::Focused);
        let line_height = typesetter.line_height(&item.text.font);
        let row_height = line_height + 14;
        let cap_height = row_height - 2 * ROW_LIFT;
        let mut measure = Measure {
            style,
            typesetter,
            cap_height,
        };
        let items = measure.items(view);
        let caps_column = items
            .iter()
            .filter_map(|item| match item {
                Item::Row { caps, .. } => Some(caps.width()),
                Item::Cluster(_) | Item::Centered { .. } | Item::Rule => None,
            })
            .max()
            .unwrap_or(0);
        let natural = |item: &Item| match item {
            Item::Row { phrase_width, .. } => caps_column + COLUMN_GAP + phrase_width,
            Item::Cluster(caps) => caps.width(),
            Item::Centered {
                caps, text_width, ..
            } => caps.width() + text_width,
            Item::Rule => 0,
        };
        let content_width = items.iter().map(natural).max().unwrap_or(0);
        let title_height = title_style.height.unwrap_or_else(|| {
            measure.typesetter.line_height(&title_style.text.font) + title_style.padding.vertical()
        });
        let title_width = measure
            .typesetter
            .text_width(&view.title, &title_style.text.font)
            + title_style.padding.horizontal();
        let width = (2 * MARGIN + content_width).max(title_width + 2 * MARGIN);
        let items_height: u32 = items
            .iter()
            .map(|item| match item {
                Item::Row { .. } | Item::Centered { .. } => row_height,
                Item::Cluster(_) => 2 * row_height,
                Item::Rule => 2 * RULE_GAP + 1,
            })
            .sum();
        let height = title_height + 2 * EDGE + items_height;
        let content = PopupContent {
            title: view.title.clone(),
            title_height,
            items,
            row_height,
            caps_column,
        };
        let border = i32::try_from(frame.border.width).unwrap_or(0);
        let outer_width = i32::try_from(width).unwrap_or(i32::MAX) + 2 * border;
        let outer_height = i32::try_from(height).unwrap_or(i32::MAX) + 2 * border;
        let x = (bounds.loc.x + (bounds.size.w - outer_width) / 2).max(bounds.loc.x);
        let y = (bounds.loc.y + bounds.size.h - RISE - outer_height).max(bounds.loc.y);
        let area = Rectangle::new((x, y).into(), (outer_width, outer_height).into());
        let corners = frame.corner_radii();
        let mut panel = Panel::new(content, vaht_ui::Size::new(width, height));
        panel.set_corners(corners.inset(frame.border.width));
        panel.paint(style, measure.typesetter);
        let mut texture = PanelTexture::new();
        texture.upload(&panel);
        let mut outline = Outline::default();
        outline.update_as(
            Some(area),
            style,
            StyleElement::MenuFrame,
            (corners, panel.scale()),
        );
        self.shown = Some(Shown {
            area,
            border,
            texture,
            outline,
            opacity: frame.opacity(),
        });
    }
}
