//! The Wallpaper tab.
//!
//! It has where a change goes, the workspace chosen, and side by side the
//! Default wallpaper and the selected output's. Each shows what can be set of
//! it, or what it shows without its own.

use std::rc::{Rc, Weak};

use gtk::gio;
use gtk::prelude::*;
use vaht_ipc::Scoped as _;
use vaht_ipc::{Background, Color, GradientDirection, WallpaperFit};
use vaht_settings_model::outputs::Part;
use vaht_settings_model::outputs::scoped::ColumnState;

use super::OutputsWindow;
use super::scoped::{
    AlsoSet, ColumnHead, Side, TargetNote, WorkspaceRow, changed_in, columns_grid,
};
use crate::outputs::link::VahtLink;
use crate::outputs::state::Outputs;
use crate::widgets::{self, Choice, ChoiceList, column, labeled, labeled_by, row};

/// The ways an image fills an output, with what the tab calls each.
const FITS: [(WallpaperFit, &str); 5] = [
    (WallpaperFit::Fill, "Fill"),
    (WallpaperFit::Fit, "Fit"),
    (WallpaperFit::Center, "Center"),
    (WallpaperFit::Tile, "Tile"),
    (WallpaperFit::Stretch, "Stretch"),
];

/// The ways a gradient runs, with what the tab calls each.
const DIRECTIONS: [(GradientDirection, &str); 4] = [
    (GradientDirection::Vertical, "Top to bottom"),
    (GradientDirection::Horizontal, "Left to right"),
    (GradientDirection::Diagonal, "Top left to bottom right"),
    (GradientDirection::CrossDiagonal, "Top right to bottom left"),
];

/// How wide the field a color is typed in is, in characters.
const COLOR_CHARACTERS: i32 = 8;

/// How wide the field an image's path is typed in is, in characters.
const PATH_CHARACTERS: i32 = 30;

/// The kinds of file offered to choose an image from.
const IMAGE_TYPES: [&str; 13] = [
    "png", "jpg", "jpeg", "gif", "webp", "bmp", "tif", "tiff", "tga", "qoi", "ico", "pnm", "ppm",
];

/// The Wallpaper tab.
#[derive(Debug)]
pub(super) struct WallpaperTab {
    /// What holds it.
    root: gtk::Box,
    /// Where a change goes.
    target: TargetNote,
    /// The workspace the columns are for.
    workspace: WorkspaceRow,
    /// The Default's column, and the selected output's.
    columns: [WallpaperColumn; 2],
    /// The other scopes with their own.
    also_set: AlsoSet,
}

/// One scope's wallpaper.
#[derive(Debug)]
struct WallpaperColumn {
    /// Which column.
    side: Side,
    /// Its head.
    head: ColumnHead,
    /// What can be changed of its own wallpaper.
    controls: gtk::Box,
    /// Whether the background is one color.
    solid: gtk::CheckButton,
    /// Whether it is a gradient.
    gradient: gtk::CheckButton,
    /// The background's color, or a gradient's first.
    first: ColorField,
    /// A gradient's last color.
    last: ColorField,
    /// Which way a gradient runs.
    direction: ChoiceList<GradientDirection>,
    /// What holds the direction and its name.
    direction_row: gtk::Box,
    /// The image's path.
    image: gtk::Entry,
    /// Takes the image away.
    clear: gtk::Button,
    /// Says there is no file where the image's path says.
    missing: gtk::Label,
    /// How the image fills its output.
    fit: ChoiceList<WallpaperFit>,
}

/// A color: a button to choose it with the pointer, and a field to type it.
#[derive(Debug)]
struct ColorField {
    /// What holds them.
    root: gtk::Box,
    /// What names them.
    name: gtk::Label,
    /// The button.
    button: gtk::ColorDialogButton,
    /// The field.
    field: gtk::Entry,
}

impl WallpaperTab {
    /// Returns the tab of `window`.
    pub(super) fn new(window: &Weak<OutputsWindow>) -> Self {
        let root = column();
        let target = TargetNote::new(window, Part::Wallpaper);
        let workspace = WorkspaceRow::new(window);
        let grid = columns_grid();
        let columns = Side::BOTH.map(|side| WallpaperColumn::new(window, side, &grid));
        let also_set = AlsoSet::new(window);
        root.append(target.widget());
        root.append(workspace.widget());
        root.append(&grid);
        root.append(also_set.widget());
        Self {
            root,
            target,
            workspace,
            columns,
            also_set,
        }
    }

    /// Returns what holds it, to place in a window.
    pub(super) const fn widget(&self) -> &gtk::Box {
        &self.root
    }

    /// Shows what `state` says.
    pub(super) fn show(&self, state: &Outputs<VahtLink>) {
        self.target.show(state);
        let wallpapers = state.model().shown_wallpapers();
        self.workspace
            .show(state, &wallpapers.workspaces_with_own());
        for column in &self.columns {
            column.show(state);
        }
        self.also_set.show(state.columns().also_set(&wallpapers));
    }
}

impl WallpaperColumn {
    /// Returns the column on `side` of `window`, placed in `grid`.
    fn new(window: &Weak<OutputsWindow>, side: Side, grid: &gtk::Grid) -> Self {
        let weak = Weak::clone(window);
        let head = ColumnHead::new("Own wallpaper", move |is_own| {
            changed_in(&weak, side, |state, scope| {
                state.set_wallpaper_own(scope, is_own);
            });
        });
        head.place(grid, side.column());
        let controls = column();
        let kinds = row();
        let kind = widgets::label("Background:");
        let solid = gtk::CheckButton::with_label("Solid");
        let gradient = gtk::CheckButton::with_label("Gradient");
        gradient.set_group(Some(&solid));
        let weak = Weak::clone(window);
        gradient.connect_toggled(move |gradient| {
            let is_gradient = gradient.is_active();
            changed_in(&weak, side, |state, scope| {
                state.set_gradient(scope, is_gradient);
            });
        });
        kinds.append(&kind);
        kinds.append(&solid);
        kinds.append(&gradient);
        controls.append(&kinds);
        let first = ColorField::new(window, side, End::First);
        let last = ColorField::new(window, side, End::Last);
        controls.append(&first.root);
        controls.append(&last.root);
        let weak = Weak::clone(window);
        let direction = ChoiceList::new(move |direction| {
            changed_in(&weak, side, |state, scope| {
                if let Background::Gradient { from, to, .. } =
                    state.wallpaper_column(scope).1.background
                {
                    state.set_background(
                        scope,
                        Background::Gradient {
                            direction,
                            from,
                            to,
                        },
                    );
                }
            });
        });
        let direction_row = labeled("Direction", direction.widget());
        controls.append(&direction_row);
        let (image, clear) = Self::image_rows(window, side, &controls);
        let missing = widgets::problem("There is no such file.");
        controls.append(&missing);
        let weak = Weak::clone(window);
        let fit = ChoiceList::new(move |fit| {
            changed_in(&weak, side, |state, scope| state.set_fit(scope, fit));
        });
        controls.append(&labeled("Fit:", fit.widget()));
        grid.attach(&controls, side.column(), 3, 1, 1);
        Self {
            side,
            head,
            controls,
            solid,
            gradient,
            first,
            last,
            direction,
            direction_row,
            image,
            clear,
            missing,
            fit,
        }
    }

    /// Adds to `controls` the field of the image's path, and the buttons that
    /// browse for one and take it away; returns the field and Clear.
    fn image_rows(
        window: &Weak<OutputsWindow>,
        side: Side,
        controls: &gtk::Box,
    ) -> (gtk::Entry, gtk::Button) {
        let name = widgets::label("Image:");
        let image = widgets::entry("", PATH_CHARACTERS);
        image.set_hexpand(true);
        labeled_by(&image, &name);
        widgets::name(&image, &format!("wallpaper-image-{}", side.column()));
        let weak = Weak::clone(window);
        widgets::on_entered(&image, move |typed| {
            changed_in(&weak, side, |state, scope| state.type_image(scope, &typed));
        });
        controls.append(&name);
        controls.append(&image);
        let buttons = row();
        let browse = gtk::Button::with_label("Browse…");
        let weak = Weak::clone(window);
        browse.connect_clicked(move |_| {
            if let Some(window) = weak.upgrade() {
                browse_for(&window, side);
            }
        });
        let clear = gtk::Button::with_label("Clear");
        let weak = Weak::clone(window);
        clear.connect_clicked(move |_| {
            changed_in(&weak, side, Outputs::clear_image);
        });
        buttons.append(&browse);
        buttons.append(&clear);
        controls.append(&buttons);
        (image, clear)
    }

    /// Shows the wallpaper of the column's scope in `state`; nothing while
    /// it has none.
    fn show(&self, state: &Outputs<VahtLink>) {
        let Some(scope) = self.side.scope(state) else {
            self.head.name.set_visible(false);
            self.controls.set_visible(false);
            return;
        };
        self.head.name.set_visible(true);
        self.controls.set_visible(true);
        let (column_state, shown) = state.wallpaper_column(&scope);
        self.head.show(&scope, &column_state);
        self.controls
            .set_sensitive(column_state == ColumnState::Own);
        let (first, last, direction) = match shown.background {
            Background::Solid(color) => (color, None, None),
            Background::Gradient {
                direction,
                from,
                to,
            } => (from, Some(to), Some(direction)),
        };
        let is_gradient = last.is_some();
        let radio = if is_gradient {
            &self.gradient
        } else {
            &self.solid
        };
        if !radio.is_active() {
            radio.set_active(true);
        }
        self.first
            .show(if is_gradient { "From" } else { "Color" }, first);
        self.last.root.set_visible(is_gradient);
        if let Some(last) = last {
            self.last.show("To", last);
        }
        self.direction_row.set_visible(is_gradient);
        let directions = DIRECTIONS
            .into_iter()
            .map(|(direction, title)| Choice::of(direction, title))
            .collect();
        self.direction.show(
            directions,
            &direction.unwrap_or(GradientDirection::Vertical),
        );
        widgets::show_text(&self.image, shown.image.as_deref().unwrap_or_default());
        self.clear.set_sensitive(shown.image.is_some());
        self.missing.set_visible(state.is_image_missing(&shown));
        let fits = FITS
            .into_iter()
            .map(|(fit, title)| Choice::of(fit, title))
            .collect();
        self.fit.show(fits, &shown.fit);
        self.fit.widget().set_sensitive(shown.image.is_some());
    }
}

/// Which end of a background's colors a field is for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum End {
    /// The color, or a gradient's first.
    First,
    /// A gradient's last.
    Last,
}

impl End {
    /// Returns `background` with this end `color`.
    const fn recolored(self, background: Background, color: Color) -> Background {
        match (self, background) {
            (Self::First, Background::Solid(_)) => Background::Solid(color),
            (Self::First, Background::Gradient { direction, to, .. }) => Background::Gradient {
                direction,
                from: color,
                to,
            },
            (
                Self::Last,
                Background::Gradient {
                    direction, from, ..
                },
            ) => Background::Gradient {
                direction,
                from,
                to: color,
            },
            (Self::Last, Background::Solid(_)) => background,
        }
    }
}

impl ColorField {
    /// Returns the field of the `end` color of `side`'s background, in
    /// `window`.
    fn new(window: &Weak<OutputsWindow>, side: Side, end: End) -> Self {
        let root = row();
        let name = widgets::label("");
        let button = gtk::ColorDialogButton::new(Some(
            gtk::ColorDialog::builder().with_alpha(false).build(),
        ));
        labeled_by(&button, &name);
        let weak = Weak::clone(window);
        button.connect_rgba_notify(move |button| {
            recolor(&weak, side, end, widgets::opaque_color_of(&button.rgba()));
        });
        let field = widgets::entry("", COLOR_CHARACTERS);
        labeled_by(&field, &name);
        widgets::name(
            &field,
            &format!("wallpaper-color-{}-{end:?}", side.column()),
        );
        let weak = Weak::clone(window);
        widgets::on_entered(&field, move |typed| {
            if let Ok(color) = typed.trim().parse::<Color>() {
                recolor(&weak, side, end, color);
            }
        });
        root.append(&name);
        root.append(&button);
        root.append(&field);
        Self {
            root,
            name,
            button,
            field,
        }
    }

    /// Shows `color`, named `name`.
    fn show(&self, name: &str, color: Color) {
        self.name.set_label(name);
        let rgba = widgets::rgba(color);
        if self.button.rgba() != rgba {
            self.button.set_rgba(&rgba);
        }
        widgets::show_text(&self.field, &color.to_string());
    }
}

/// Makes the `end` color of the background of `side`'s scope `color`, in
/// `window`.
fn recolor(window: &Weak<OutputsWindow>, side: Side, end: End, color: Color) {
    changed_in(window, side, |state, scope| {
        let background = state.wallpaper_column(scope).1.background;
        state.set_background(scope, end.recolored(background, color));
    });
}

/// Opens a file dialog over `window` to choose the image of `side`'s
/// wallpaper.
fn browse_for(window: &Rc<OutputsWindow>, side: Side) {
    let images = gtk::FileFilter::new();
    images.set_name(Some("Images"));
    for kind in IMAGE_TYPES {
        images.add_suffix(kind);
    }
    let filters = gio::ListStore::new::<gtk::FileFilter>();
    filters.append(&images);
    let dialog = gtk::FileDialog::builder()
        .title("Choose a wallpaper image")
        .modal(true)
        .filters(&filters)
        .default_filter(&images)
        .build();
    let weak = Rc::downgrade(window);
    dialog.open(
        Some(window.gtk_window()),
        None::<&gio::Cancellable>,
        move |picked| {
            let Some(path) = picked.ok().and_then(|file| file.path()) else {
                return;
            };
            changed_in(&weak, side, |state, scope| state.pick_image(scope, &path));
        },
    );
}
