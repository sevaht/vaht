//! Menus: the root menu, the window menu and the others, shown by vaht
//! (01 §6.4).
//!
//! What a menu shows is a [`MenuModel`] ([`model`]), built from
//! `menus.toml` as it opens. How it is shown is [`MenuStack`]'s: the menus
//! open now, each a panel drawn with the style ([`content`]). The first is
//! opened by an action; each further one is a submenu of the item highlighted
//! in the one before.
//!
//! The pointer highlights the item under it, and resting on a submenu's
//! item for a moment opens the submenu (a one-shot timer, `submenu_delay_milliseconds`).
//! Releasing a button on an item chooses it; a press outside every menu
//! closes them, and goes on to what is under it, as in Fluxbox. While menus
//! are open, keys are theirs: Up and Down move the highlight, Right or Enter
//! open a submenu or choose, Left closes the last menu, Escape closes all.

mod content;
mod interface;
mod model;
mod pipe;
mod styles;

use std::collections::BTreeMap;
use std::time::Duration;

use smithay::input::keyboard::xkb::Keysym;
use smithay::utils::{Logical, Point, Scale, Size};
use vaht_ui::{Panel, Style, Typesetter};

pub(crate) use self::content::{MenuContent, MenuGeometry};
pub(crate) use self::model::{MenuBuilder, MenuChoice, MenuItem, MenuModel, OutputChoices};
pub(crate) use self::pipe::{PipeRead, parse_printed};
pub(crate) use self::styles::StyleChoices;
use crate::Compositor;
use crate::config::{Looks, MenuRequest, MenuSearch};
use crate::event_loop_handles::EventLoopHandles;
use crate::event_source::Timer;
use crate::scene::{MenuTexture, SceneItem};
use crate::typesetting::Typesetting;
use crate::window_manager::{Area, WindowId};

/// What happens to the menus once an item is chosen.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum AfterChoice {
    /// They close, unless the item keeps them open, as a toggle does.
    Close,
    /// They stay, so that another item can be tried after it.
    StayOpen,
}

/// A key a menu acts on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum MenuKey {
    /// Highlights the item above.
    Up,
    /// Highlights the item below.
    Down,
    /// Closes the last menu.
    Back,
    /// Opens the highlighted submenu.
    Forward,
    /// Typed a letter: the search goes on with it.
    Type(char),
    /// Backspace: the search goes back a letter.
    Erase,
    /// Opens the highlighted submenu, or chooses the highlighted item.
    Choose,
    /// Closes every menu.
    Close,
    /// Any other key, which menus take and ignore.
    Other,
}

impl MenuKey {
    /// Returns what the key `keysym` means to a menu.
    pub(crate) fn of(keysym: Keysym) -> Self {
        match keysym {
            Keysym::Up | Keysym::KP_Up => Self::Up,
            Keysym::Down | Keysym::KP_Down => Self::Down,
            Keysym::Left | Keysym::KP_Left => Self::Back,
            Keysym::Right | Keysym::KP_Right => Self::Forward,
            Keysym::Return | Keysym::KP_Enter | Keysym::space => Self::Choose,
            Keysym::Escape => Self::Close,
            Keysym::BackSpace => Self::Erase,
            _ => keysym
                .key_char()
                .filter(|character| !character.is_control())
                .map_or(Self::Other, Self::Type),
        }
    }
}

/// The menus open now.
///
/// The first was opened by an action and each further one is a submenu of the
/// item highlighted in the one before.
#[derive(Debug, Default)]
pub(crate) struct MenuStack {
    /// The open menus, first to last.
    menus: Vec<OpenMenu>,
    /// Opens the highlighted submenu, once the pointer has rested on it.
    submenu_timer: Option<Timer<Compositor>>,
    /// The menu and item a button was pressed on, which its release
    /// chooses.
    pressed: Option<(usize, usize)>,
    /// The action that opened the menus, if one did.
    opened_by: Option<MenuRequest>,
    /// Where the first menu was asked to open, to open it again there.
    anchor: Point<i32, Logical>,
    /// A pipe menu waiting for its command's output.
    ///
    /// Its number, its level, and its item in the menu before; and the command,
    /// until the compositor takes it to run.
    pipe: Option<PipeWait>,
    /// Numbers pipe menus as they open.
    pipe_count: u64,
    /// The output of the pipe menu's command, as it is read.
    pipe_read: Option<PipeRead>,
    /// The window the menus are about, if any.
    opened_for: Option<WindowId>,
    /// How typing finds an item.
    search_mode: MenuSearch,
    /// What was typed in the last menu, to find an item by.
    search: String,
    /// A menu's title held by the pointer, to move the menu by.
    dragging: Option<Drag>,
}

/// The output a menu is on, which styles it and which it keeps within.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct MenuOutput {
    /// Its connector, which names its look.
    pub(crate) connector: String,
    /// The part of it menus may cover.
    pub(crate) usable: Area,
}

/// A menu being moved by its title.
#[derive(Debug, Clone, Copy)]
struct Drag {
    /// The menu's level in the stack.
    level: usize,
    /// Where in the menu it was taken, from its top-left corner.
    grab: Point<i32, Logical>,
}

/// A pipe menu open, waiting for what its command prints.
#[derive(Debug, Clone, PartialEq, Eq)]
struct PipeWait {
    /// Which opening it is: a later one replaces it.
    number: u64,
    /// The menu's level in the stack.
    level: usize,
    /// Its item in the menu before.
    item: usize,
    /// The command line, until the compositor takes it to run.
    command: Option<String>,
    /// Whether the keyboard went into it, which highlights an item once
    /// there is one.
    is_entered: bool,
}

/// How the menus were open: enough to open them again.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct MenuSnapshot {
    /// What opened them.
    pub(crate) request: MenuRequest,
    /// The window they are about, if any.
    pub(crate) window: Option<WindowId>,
    /// Where the first one opened.
    pub(crate) at: Point<i32, Logical>,
    /// Each menu, first to last.
    pub(crate) levels: Vec<LevelSnapshot>,
}

/// How one of the open menus was.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct LevelSnapshot {
    /// The item highlighted.
    pub(crate) hovered: Option<usize>,
    /// Where it stays, if it or a menu it opened from was moved by its title.
    pub(crate) moved: Option<Point<i32, Logical>>,
    /// The output it is on.
    pub(crate) output: MenuOutput,
}

/// One open menu.
#[derive(Debug)]
struct OpenMenu {
    /// What it shows, laid out and painted.
    panel: Panel<MenuContent>,
    /// Where its parts go.
    geometry: MenuGeometry,
    /// Its buffers.
    texture: MenuTexture,
    /// Where it was moved to by its title, if it was.
    moved: Option<Point<i32, Logical>>,
    /// The output it is on.
    output: MenuOutput,
}

impl OpenMenu {
    /// Returns a menu of `content`, `size` large with its corner at `origin`
    /// on `output`.
    ///
    /// It is painted in `style`, the style of menus there.
    fn new(
        content: MenuContent,
        size: vaht_ui::Size,
        origin: Point<i32, Logical>,
        output: MenuOutput,
        style: Typesetting<'_, Style>,
    ) -> Self {
        let geometry = MenuGeometry::at(origin, size, &content);
        // Where the items are is found as the panel is painted: painted
        // now, a click that comes before the next frame finds them.
        let mut panel = Panel::new(content, size);
        panel.set_corners(geometry.panel_corners());
        let Typesetting { look, typesetter } = style;
        panel.paint(look, typesetter);
        Self {
            panel,
            geometry,
            texture: MenuTexture::new(),
            moved: None,
            output,
        }
    }
}

impl MenuStack {
    /// Returns whether any menu is open.
    pub(crate) const fn is_open(&self) -> bool {
        !self.menus.is_empty()
    }

    /// Returns whether a menu covers global `point`.
    pub(crate) fn covers(&self, point: Point<f64, Logical>) -> bool {
        self.menus.iter().any(|menu| menu.geometry.covers(point))
    }

    /// Opens `model`, closing any menu open, as `style` styles menus on
    /// `output`.
    ///
    /// Its top-left corner is at `at` unless that would put it off `output`.
    pub(crate) fn open(
        &mut self,
        model: MenuModel,
        at: Point<i32, Logical>,
        output: MenuOutput,
        style: Typesetting<'_, Looks>,
    ) {
        self.close();
        self.anchor = at;
        let mut style = style.on(&output.connector);
        let (content, size) = MenuContent::measured(model, style.again());
        let outer = MenuGeometry::at(Point::default(), size, &content)
            .outer
            .size;
        let origin = Self::fitted(at, outer, output.usable);
        self.menus
            .push(OpenMenu::new(content, size, origin, output, style));
    }

    /// Returns no menus, typing finding items as `mode` says.
    pub(crate) fn with_search(mode: MenuSearch) -> Self {
        Self {
            search_mode: mode,
            ..Self::default()
        }
    }

    /// Makes typing find items as `mode` says.
    pub(crate) const fn set_search(&mut self, mode: MenuSearch) {
        self.search_mode = mode;
    }

    /// Notes that `request` opened the menus.
    pub(crate) fn mark_opened_by(&mut self, request: MenuRequest, window: Option<WindowId>) {
        self.opened_by = Some(request);
        self.opened_for = window;
    }

    /// Returns the window the menus are about, if any.
    pub(crate) const fn opened_for(&self) -> Option<WindowId> {
        self.opened_for
    }

    /// Reads the pipe menu's command's output through `read`.
    pub(crate) fn read_pipe(&mut self, read: PipeRead) {
        self.pipe_read = Some(read);
    }

    /// Keeps `bytes`, more of pipe menu `number`'s output; returns whether
    /// to read on.
    pub(crate) fn pipe_output(&mut self, number: u64, bytes: &[u8]) -> bool {
        self.pipe_read
            .as_mut()
            .is_some_and(|read| read.take_in(number, bytes))
    }

    /// Returns what pipe menu `number`'s command printed, once it ended.
    pub(crate) fn take_pipe_output(&mut self, number: u64) -> Option<Result<Vec<u8>, String>> {
        self.pipe_read.as_mut()?.take_output(number)
    }

    /// Returns whether the menus open now were opened by `request`.
    pub(crate) fn is_opened_by(&self, request: &MenuRequest) -> bool {
        self.is_open() && self.opened_by.as_ref() == Some(request)
    }

    /// Closes every menu.
    pub(crate) fn close(&mut self) {
        self.pipe = None;
        self.pipe_read = None;
        self.opened_by = None;
        self.search.clear();
        self.menus.clear();
        self.submenu_timer = None;
        self.pressed = None;
    }

    /// Highlights the item under global `point`, and closes submenus the
    /// pointer left behind.
    ///
    /// It also starts the wait before a highlighted submenu opens.
    ///
    /// Returns whether anything shown changed.
    pub(crate) fn follow_pointer(
        &mut self,
        point: Point<f64, Logical>,
        delay: Duration,
        event_loop: EventLoopHandles<'_>,
    ) -> bool {
        if self.dragging.is_some() {
            return false;
        }
        let Some((level, Some(item))) = self.item_at(point) else {
            return false;
        };
        let menu = &mut self.menus[level];
        if menu.panel.content().hovered() == Some(item) {
            return false;
        }
        let changed = menu
            .panel
            .update_if(|content| content.set_hovered(Some(item)));
        // A submenu of another item closes once the pointer rests here.
        self.menus.truncate(level + 1);
        self.submenu_timer = None;
        let is_submenu = matches!(
            self.menus[level].panel.content().model().items.get(item),
            Some(MenuItem::Submenu { .. })
        );
        if is_submenu {
            let EventLoopHandles { handle, ledger } = event_loop;
            match Timer::once(handle, ledger, delay, Compositor::open_highlighted_submenu) {
                Ok(timer) => self.submenu_timer = Some(timer),
                Err(error) => tracing::warn!(
                    error = &error as &dyn std::error::Error,
                    "a submenu cannot wait to open"
                ),
            }
        }
        changed
    }

    /// Notes a button pressed at global `point`, on a menu; returns
    /// whether a menu was there. A press elsewhere closes every menu.
    pub(crate) fn press(&mut self, point: Point<f64, Logical>) -> bool {
        if !self.covers(point) {
            self.close();
            return false;
        }
        // A title is held to move its menu by, as in Fluxbox.
        if let Some(level) = self.title_at(point) {
            let corner = self.menus[level].geometry.outer.loc;
            self.dragging = Some(Drag {
                level,
                grab: point.to_i32_floor() - corner,
            });
            self.pressed = None;
            return true;
        }
        self.pressed = self
            .item_at(point)
            .and_then(|(level, item)| Some((level, item?)));
        true
    }

    /// Lets go of the button with the pointer at global `point`.
    ///
    /// An item there opens its submenu, or is chosen, which closes every menu
    /// and returns the choice; `after` says whether the menus stay.
    pub(crate) fn release(
        &mut self,
        point: Point<f64, Logical>,
        style: Typesetting<'_, Looks>,
        after: AfterChoice,
    ) -> Option<MenuChoice> {
        self.pressed = None;
        // Letting go of a title ends the move and chooses nothing.
        if self.dragging.take().is_some() {
            return None;
        }
        let (level, item) = self.item_at(point)?;
        let item = item?;
        self.menus[level]
            .panel
            .update_if(|content| content.set_hovered(Some(item)));
        self.menus.truncate(level + 1);
        self.choose_highlighted(style, after)
    }

    /// Returns how the menus are open now, to open them again as they were
    /// (after what a choice changed).
    ///
    /// That is what opened them, for which window, where, and the item
    /// highlighted in each menu.
    pub(crate) fn snapshot(&self) -> Option<MenuSnapshot> {
        Some(MenuSnapshot {
            request: self.opened_by.clone()?,
            window: self.opened_for,
            at: self.anchor,
            levels: self
                .menus
                .iter()
                .scan(false, |is_moved, menu| {
                    // A submenu left where it was when its menu was carried
                    // off stays there too.
                    *is_moved |= menu.moved.is_some();
                    Some(LevelSnapshot {
                        hovered: menu.panel.content().hovered(),
                        moved: is_moved.then_some(menu.geometry.outer.loc),
                        output: menu.output.clone(),
                    })
                })
                .collect(),
        })
    }

    /// Returns whether a menu's title is held to move it.
    pub(crate) const fn is_dragging(&self) -> bool {
        self.dragging.is_some()
    }

    /// Returns the level of the menu whose title is at global `point`.
    fn title_at(&self, point: Point<f64, Logical>) -> Option<usize> {
        let (level, menu) = self
            .menus
            .iter()
            .enumerate()
            .rev()
            .find(|(_, menu)| menu.geometry.covers(point))?;
        let line = menu.geometry.lines[4];
        let is_titled = line.size.w > 0;
        let pixel: Point<i32, Logical> = point.to_i32_floor();
        (is_titled && pixel.y < line.loc.y).then_some(level)
    }

    /// Returns the output of the menu held by its title, if one is.
    pub(crate) fn held_output(&self) -> Option<&MenuOutput> {
        let drag = self.dragging?;
        self.menus.get(drag.level).map(|menu| &menu.output)
    }

    /// Moves the menu being dragged by its title; returns whether it moved.
    ///
    /// The pointer, at global `point`, keeps its place in the menu, within
    /// `usable`, the part menus may cover of the output the pointer is on.
    pub(crate) fn drag_to(&mut self, point: Point<f64, Logical>, usable: Area) -> bool {
        let Some(drag) = self.dragging else {
            return false;
        };
        let Some(menu) = self.menus.get_mut(drag.level) else {
            return false;
        };
        menu.output.usable = usable;
        let point: Point<i32, Logical> = point.to_i32_floor();
        let origin = Self::fitted(point - drag.grab, menu.geometry.outer.size, usable);
        self.move_menu(drag.level, origin)
    }

    /// Makes the menu held by its title anew for `output`, which it is
    /// carried to. The other menus stay as their own outputs have them.
    ///
    /// `first` is the first menu as built for that output; see `remake`.
    pub(crate) fn carry(
        &mut self,
        output: MenuOutput,
        first: Option<MenuModel>,
        style: Typesetting<'_, Looks>,
    ) {
        if let Some(drag) = self.dragging {
            self.remake(drag.level, output, first, style);
        }
    }

    /// Makes the menu of `level` anew, where it is, for `output`, laid out as
    /// `style` styles menus there.
    ///
    /// It lists what its item of the menu before lists in `first`, the first
    /// menu as built for that output. With no such list (a menu no request
    /// builds again, or a pipe menu), it lists what it did.
    fn remake(
        &mut self,
        level: usize,
        output: MenuOutput,
        first: Option<MenuModel>,
        style: Typesetting<'_, Looks>,
    ) {
        let Some(menu) = self.menus.get(level) else {
            return;
        };
        let built = first.and_then(|first| {
            self.menus[..level].iter().try_fold(first, |model, parent| {
                let index = parent.panel.content().hovered()?;
                match model.items.get(index)? {
                    MenuItem::Submenu {
                        menu, pipe: None, ..
                    } => Some(menu.clone()),
                    MenuItem::Choice { .. }
                    | MenuItem::Submenu { .. }
                    | MenuItem::Inert { .. }
                    | MenuItem::Separator => None,
                }
            })
        });
        let model = built.unwrap_or_else(|| menu.panel.content().model().clone());
        let mut style = style.on(&output.connector);
        let (mut content, size) = MenuContent::measured(model, style.again());
        content.set_hovered(menu.panel.content().hovered());
        let (origin, moved) = (menu.geometry.outer.loc, menu.moved);
        let mut remade = OpenMenu::new(content, size, origin, output, style);
        remade.moved = moved;
        self.menus[level] = remade;
    }

    /// Puts the corner of the menu of `level` at `origin`; returns whether
    /// it moved.
    fn move_menu(&mut self, level: usize, origin: Point<i32, Logical>) -> bool {
        let Some(menu) = self.menus.get_mut(level) else {
            return false;
        };
        if origin == menu.geometry.outer.loc {
            return false;
        }
        let panel = menu.geometry.panel.size;
        let size = vaht_ui::Size::new(
            u32::try_from(panel.w).unwrap_or(0),
            u32::try_from(panel.h).unwrap_or(0),
        );
        menu.geometry = MenuGeometry::at(origin, size, menu.panel.content());
        menu.moved = Some(origin);
        true
    }

    /// Makes the menus as `snapshot` found them in `levels`, opening the
    /// submenu of each highlighted item but the last.
    ///
    /// `connector_to_first` gives the first menu as built for each output,
    /// from which a menu on another than the first one's is made.
    pub(crate) fn restore(
        &mut self,
        levels: &[LevelSnapshot],
        connector_to_first: &BTreeMap<String, MenuModel>,
        mut style: Typesetting<'_, Looks>,
    ) {
        for (position, level) in levels.iter().enumerate() {
            let Some(menu) = self.menus.get_mut(position) else {
                return;
            };
            if menu.output.connector == level.output.connector {
                menu.output.usable = level.output.usable;
            } else {
                let first = connector_to_first.get(&level.output.connector).cloned();
                self.remake(position, level.output.clone(), first, style.again());
            }
            self.menus[position]
                .panel
                .update_if(|content| content.set_hovered(level.hovered));
            // A menu moved by its title stays where it was put, and its
            // submenu opens beside it there.
            if let Some(origin) = level.moved {
                self.move_menu(position, origin);
            }
            if position + 1 < levels.len() {
                self.open_highlighted_submenu(style.again());
            }
        }
    }

    /// Acts on `key`; returns the choice it made, if it chose an item.
    pub(crate) fn key(
        &mut self,
        key: MenuKey,
        style: Typesetting<'_, Looks>,
    ) -> Option<MenuChoice> {
        if !matches!(key, MenuKey::Type(_) | MenuKey::Erase) {
            self.search.clear();
        }
        match key {
            MenuKey::Type(character) => {
                self.search_for(character);
                None
            }
            MenuKey::Erase => {
                self.search.pop();
                self.highlight_found();
                None
            }
            MenuKey::Up | MenuKey::Down => {
                let step = if key == MenuKey::Up { -1 } else { 1 };
                if let Some(menu) = self.menus.last_mut() {
                    let next = Self::next_selectable(menu.panel.content(), step);
                    menu.panel.update_if(|content| content.set_hovered(next));
                }
                None
            }
            MenuKey::Back => {
                if self.menus.len() > 1 {
                    self.menus.pop();
                }
                None
            }
            MenuKey::Forward => {
                self.open_highlighted_submenu(style);
                self.enter_submenu();
                None
            }
            MenuKey::Choose => {
                let choice = self.choose_highlighted(style, AfterChoice::Close);
                self.enter_submenu();
                choice
            }
            MenuKey::Close => {
                self.close();
                None
            }
            MenuKey::Other => None,
        }
    }

    /// Takes the keyboard into the submenu that is last, if one is.
    ///
    /// Its first item that can be is highlighted, unless one already is.
    fn enter_submenu(&mut self) {
        let level = self.menus.len().saturating_sub(1);
        if level == 0 {
            return;
        }
        if let Some(pipe) = self.pipe.as_mut().filter(|pipe| pipe.level == level) {
            pipe.is_entered = true;
        }
        self.highlight_first();
    }

    /// Highlights the first item of the last menu that can be, if none is
    /// highlighted.
    fn highlight_first(&mut self) {
        if let Some(menu) = self.menus.last_mut()
            && menu.panel.content().hovered().is_none()
        {
            let first = Self::next_selectable(menu.panel.content(), 1);
            menu.panel.update_if(|content| content.set_hovered(first));
        }
    }

    /// Opens the submenu of the item highlighted in the last menu, if it is
    /// a submenu's.
    pub(crate) fn open_highlighted_submenu(&mut self, style: Typesetting<'_, Looks>) {
        self.submenu_timer = None;
        let Some(last) = self.menus.last() else {
            return;
        };
        let Some(index) = last.panel.content().hovered() else {
            return;
        };
        let Some(MenuItem::Submenu { menu, pipe, .. }) =
            last.panel.content().model().items.get(index)
        else {
            return;
        };
        let (model, pipe) = (menu.clone(), pipe.clone());
        let level = self.menus.len() - 1;
        self.pipe = None;
        self.push(model, level, index, style);
        if let Some(command) = pipe {
            self.pipe_count += 1;
            self.pipe = Some(PipeWait {
                number: self.pipe_count,
                level: level + 1,
                item: index,
                command: Some(command),
                is_entered: false,
            });
        }
    }

    /// Takes the command of the pipe menu just opened, to run, with the
    /// number to fill the menu by.
    pub(crate) fn take_pipe_command(&mut self) -> Option<(u64, String)> {
        let pipe = self.pipe.as_mut()?;
        Some((pipe.number, pipe.command.take()?))
    }

    /// Fills the pipe menu `number` with `model`, what its command
    /// printed, if it is still open; returns whether it was.
    pub(crate) fn fill_pipe(
        &mut self,
        number: u64,
        model: MenuModel,
        style: Typesetting<'_, Looks>,
    ) -> bool {
        let Some(pipe) = self.pipe.take_if(|pipe| pipe.number == number) else {
            return false;
        };
        let is_still_open = self.menus.len() > pipe.level
            && self.menus[pipe.level - 1].panel.content().hovered() == Some(pipe.item)
            && matches!(
                self.menus[pipe.level - 1]
                    .panel
                    .content()
                    .model()
                    .items
                    .get(pipe.item),
                Some(MenuItem::Submenu { pipe: Some(_), .. })
            );
        if !is_still_open {
            return false;
        }
        self.menus.truncate(pipe.level);
        self.push(model, pipe.level - 1, pipe.item, style);
        if pipe.is_entered {
            self.highlight_first();
        }
        true
    }

    /// Returns the output of the last menu, which a pipe menu opens on.
    pub(crate) fn last_output(&self) -> Option<&MenuOutput> {
        self.menus.last().map(|menu| &menu.output)
    }

    /// Paints every menu that changed, as `looks` styles menus on its output.
    ///
    /// It uses the scale `scale_of` gives the output by name.
    pub(crate) fn prepare(
        &mut self,
        looks: &Looks,
        typesetter: &mut Typesetter,
        scale_of: impl Fn(&str) -> f64,
    ) {
        for menu in &mut self.menus {
            let style = looks.on(&menu.output.connector);
            menu.panel.set_corners(menu.geometry.panel_corners());
            typesetter.set_scale(scale_of(&menu.output.connector));
            menu.panel.paint(style, typesetter);
            menu.texture.update(&menu.panel, &menu.geometry, style);
        }
    }

    /// Returns the elements that draw the menus, topmost first.
    pub(crate) fn render_elements(&self, scale: Scale<f64>) -> Vec<SceneItem> {
        self.menus
            .iter()
            .rev()
            .flat_map(|menu| menu.texture.render_elements(&menu.geometry, scale))
            .collect()
    }

    /// Opens `model` as the submenu of item `index` of menu `level`, beside
    /// it and on its output.
    fn push(
        &mut self,
        model: MenuModel,
        level: usize,
        index: usize,
        style: Typesetting<'_, Looks>,
    ) {
        let parent = &self.menus[level];
        let output = parent.output.clone();
        let mut style = style.on(&output.connector);
        let (content, size) = MenuContent::measured(model, style.again());
        let outer = MenuGeometry::at(Point::default(), size, &content)
            .outer
            .size;
        let border = to_i32(style.look.metrics().menu.border_width);
        // The submenu's first item lines up with its item in the parent,
        // their outlines overlapping.
        let row = parent.geometry.panel.loc.y + to_i32(parent.panel.content().row_top(index));
        let first_row = border + to_i32(content.row_top(0));
        let right = parent.geometry.outer.loc.x + parent.geometry.outer.size.w - border;
        let x = if right + outer.w <= output.usable.loc.x + output.usable.size.w {
            right
        } else {
            parent.geometry.outer.loc.x - outer.w + border
        };
        let origin = Self::fitted((x, row - first_row).into(), outer, output.usable);
        self.menus
            .push(OpenMenu::new(content, size, origin, output, style));
    }

    /// Returns `wanted` moved as little as keeps a menu of `size` on
    /// `bounds`.
    fn fitted(
        wanted: Point<i32, Logical>,
        size: Size<i32, Logical>,
        bounds: Area,
    ) -> Point<i32, Logical> {
        let (width, height) = (size.w, size.h);
        let fit = |position: i32, length: i32, start: i32, span: i32| {
            position.min(start + span - length).max(start)
        };
        (
            fit(wanted.x, width, bounds.loc.x, bounds.size.w),
            fit(wanted.y, height, bounds.loc.y, bounds.size.h),
        )
            .into()
    }

    /// Opens the highlighted item's submenu, or chooses it, closing every
    /// menu as `after` says and returning the choice.
    fn choose_highlighted(
        &mut self,
        style: Typesetting<'_, Looks>,
        after: AfterChoice,
    ) -> Option<MenuChoice> {
        let last = self.menus.last()?;
        let index = last.panel.content().hovered()?;
        match last.panel.content().model().items.get(index)? {
            MenuItem::Submenu { .. } => {
                self.open_highlighted_submenu(style);
                None
            }
            MenuItem::Choice { choice, .. } => {
                let choice = choice.clone();
                if after == AfterChoice::Close && !choice.keeps_menus_open() {
                    self.close();
                }
                Some(choice)
            }
            MenuItem::Inert { .. } | MenuItem::Separator => None,
        }
    }

    /// Returns the menu at global `point` (the last one there), with the
    /// item there, if any.
    fn item_at(&self, point: Point<f64, Logical>) -> Option<(usize, Option<usize>)> {
        self.menus
            .iter()
            .enumerate()
            .rev()
            .find(|(_, menu)| menu.geometry.covers(point))
            .map(|(level, menu)| (level, menu.panel.hit_at(menu.geometry.panel_point(point))))
    }

    /// Goes on with the search with `character`, if an item of the last menu is
    /// found by it.
    ///
    /// As in Fluxbox, a letter finding nothing is not kept.
    fn search_for(&mut self, character: char) {
        self.search.push(character);
        if !self.highlight_found() {
            self.search.pop();
        }
    }

    /// Highlights the first selectable item of the last menu the search
    /// finds; returns whether one was found. An empty search finds nothing
    /// and changes nothing.
    fn highlight_found(&mut self) -> bool {
        let (mode, typed) = (self.search_mode, self.search.as_str());
        let Some(menu) = self.menus.last_mut() else {
            return false;
        };
        if typed.is_empty() {
            return false;
        }
        let found = menu.panel.content().model().items.iter().position(|item| {
            item.is_selectable() && item.label().is_some_and(|label| mode.finds(label, typed))
        });
        if found.is_some() {
            menu.panel.update_if(|content| content.set_hovered(found));
        }
        found.is_some()
    }

    /// Returns the selectable item `step` (1 down, -1 up) from the highlighted
    /// one in `content`.
    ///
    /// It wraps around; with none highlighted it is the first or last.
    fn next_selectable(content: &MenuContent, step: isize) -> Option<usize> {
        let items = &content.model().items;
        let count = items.len();
        if count == 0 {
            return None;
        }
        let start = content
            .hovered()
            .unwrap_or(if step > 0 { count - 1 } else { 0 });
        (1..=count)
            .map(|offset| {
                let offset = isize::try_from(offset).unwrap_or(0) * step;
                let count = isize::try_from(count).unwrap_or(1);
                let index = (isize::try_from(start).unwrap_or(0) + offset).rem_euclid(count);
                usize::try_from(index).unwrap_or(0)
            })
            .find(|index| items[*index].is_selectable())
    }
}

/// Converts a style's pixel extent to a coordinate.
fn to_i32(extent: u32) -> i32 {
    i32::try_from(extent).expect("menu sizes are far below i32::MAX")
}

#[cfg(test)]
mod tests {
    use crate::config::StyleAssignment;
    use smithay::utils::Rectangle;
    use vaht_ipc::Scope;

    use super::*;

    use crate::config::options::ListedOption;
    use crate::config::{Action, Command, Config, InferredIcon, MenuDefinition};
    use crate::window_manager::{OutputArea, OutputAreas, WindowManager};
    use vaht_ipc::MenuAction;
    use vaht_ipc::{Look, LookChoice};
    use vaht_ui::style::StyleLayers;

    /// A 1920 × 1080 output.
    fn bounds() -> Area {
        Rectangle::from_size((1920, 1080).into())
    }

    /// An item choosing to run `action`.
    fn choice(label: &str, action: Action) -> MenuItem {
        MenuItem::Choice {
            label: label.to_owned(),
            choice: MenuChoice::Run {
                command: Command::Run(action),
                window: None,
            },
            mark: None,
            icon: None,
        }
    }

    /// A menu: reload, a separator, a submenu holding exit, and inert text.
    /// The output the tests' menus are on.
    fn output() -> MenuOutput {
        MenuOutput {
            connector: "HEADLESS-1".to_owned(),
            usable: bounds(),
        }
    }

    fn model() -> MenuModel {
        MenuModel {
            title: Some("vaht".to_owned()),
            items: vec![
                choice("Reload", Action::Reload),
                MenuItem::Separator,
                MenuItem::Submenu {
                    label: "More".to_owned(),
                    menu: MenuModel {
                        title: None,
                        items: vec![choice("Exit", Action::Exit)],
                    },
                    icon: None,
                    pipe: None,
                },
                MenuItem::Inert {
                    label: "words".to_owned(),
                },
            ],
        }
    }

    /// A style and a typesetter to lay menus out with.
    fn style() -> (Looks, Typesetter) {
        (
            Looks::of_one(Style::built_in()),
            Typesetter::new(Typesetter::DEFAULT_DOTS_PER_INCH),
        )
    }

    /// Returns the item highlighted in each menu of `snapshot`.
    fn highlighted(snapshot: &MenuSnapshot) -> Vec<Option<usize>> {
        snapshot.levels.iter().map(|level| level.hovered).collect()
    }

    /// Returns the item highlighted in menu `level`.
    fn hovered(stack: &MenuStack, level: usize) -> Option<usize> {
        stack.menus[level].panel.content().hovered()
    }

    #[test]
    fn typing_highlights_the_item_found_and_keeps_only_letters_that_find_one() {
        let (style, mut typesetter) = style();
        let mut stack = MenuStack::with_search(MenuSearch::ItemStart);
        stack.open(
            model(),
            (100, 100).into(),
            output(),
            Typesetting::new(&style, &mut typesetter),
        );
        let mut key =
            |stack: &mut MenuStack, key| stack.key(key, Typesetting::new(&style, &mut typesetter));
        key(&mut stack, MenuKey::Type('M'));
        assert_eq!(hovered(&stack, 0), Some(2), "More, in any letter case");
        key(&mut stack, MenuKey::Type('x'));
        assert_eq!(stack.search, "M", "x finds nothing, so it is not kept");
        key(&mut stack, MenuKey::Erase);
        key(&mut stack, MenuKey::Type('r'));
        assert_eq!(hovered(&stack, 0), Some(0), "Reload");
        key(&mut stack, MenuKey::Type('w'));
        assert_eq!(hovered(&stack, 0), Some(0), "inert words are never found");
        let mut anywhere = MenuStack::with_search(MenuSearch::Anywhere);
        anywhere.open(
            model(),
            (100, 100).into(),
            output(),
            Typesetting::new(&style, &mut typesetter),
        );
        anywhere.key(
            MenuKey::Type('o'),
            Typesetting::new(&style, &mut typesetter),
        );
        assert_eq!(hovered(&anywhere, 0), Some(0), "Reload has an o");
    }

    #[test]
    fn keys_move_past_what_cannot_be_chosen_open_submenus_and_choose() {
        let (style, mut typesetter) = style();
        let mut stack = MenuStack::default();
        stack.open(
            model(),
            (100, 100).into(),
            output(),
            Typesetting::new(&style, &mut typesetter),
        );
        assert!(stack.is_open());
        let mut key =
            |stack: &mut MenuStack, key| stack.key(key, Typesetting::new(&style, &mut typesetter));
        assert_eq!(key(&mut stack, MenuKey::Down), None);
        assert_eq!(hovered(&stack, 0), Some(0), "the first item");
        key(&mut stack, MenuKey::Down);
        assert_eq!(hovered(&stack, 0), Some(2), "past the separator");
        key(&mut stack, MenuKey::Down);
        assert_eq!(hovered(&stack, 0), Some(0), "past the inert text, around");
        key(&mut stack, MenuKey::Up);
        assert_eq!(hovered(&stack, 0), Some(2));
        key(&mut stack, MenuKey::Forward);
        assert_eq!(stack.menus.len(), 2, "the submenu opened");
        assert_eq!(hovered(&stack, 1), Some(0), "on its first item");
        key(&mut stack, MenuKey::Back);
        assert_eq!(stack.menus.len(), 1, "and closed");
        key(&mut stack, MenuKey::Choose);
        assert_eq!(hovered(&stack, 1), Some(0), "so it is by Return");
        let chosen = key(&mut stack, MenuKey::Choose);
        assert_eq!(
            chosen,
            Some(MenuChoice::Run {
                command: Command::Run(Action::Exit),
                window: None
            })
        );
        assert!(!stack.is_open(), "choosing closes every menu");
    }

    #[test]
    fn the_keyboard_goes_into_a_submenu_the_pointer_opened() {
        let (style, mut typesetter) = style();
        let mut stack = MenuStack::default();
        stack.open(
            model(),
            (100, 100).into(),
            output(),
            Typesetting::new(&style, &mut typesetter),
        );
        stack.menus[0]
            .panel
            .update_if(|content| content.set_hovered(Some(2)));
        stack.open_highlighted_submenu(Typesetting::new(&style, &mut typesetter));
        assert_eq!(hovered(&stack, 1), None, "the pointer highlights nothing");

        stack.key(MenuKey::Forward, Typesetting::new(&style, &mut typesetter));

        assert_eq!(stack.menus.len(), 2);
        assert_eq!(hovered(&stack, 1), Some(0));
    }

    #[test]
    fn menus_stay_on_the_output_and_submenus_open_beside_their_item() {
        let (style, mut typesetter) = style();
        let mut stack = MenuStack::default();
        stack.open(
            model(),
            (1915, 1075).into(),
            output(),
            Typesetting::new(&style, &mut typesetter),
        );
        let outer = stack.menus[0].geometry.outer;
        assert!(
            bounds().contains_rect(outer),
            "{outer:?} is moved onto the output"
        );
        stack.key(MenuKey::Down, Typesetting::new(&style, &mut typesetter));
        stack.key(MenuKey::Down, Typesetting::new(&style, &mut typesetter));
        stack.key(MenuKey::Forward, Typesetting::new(&style, &mut typesetter));
        let submenu = stack.menus[1].geometry.outer;
        assert!(
            submenu.loc.x + submenu.size.w <= outer.loc.x + 1,
            "no room on the right: it opens on the left: {submenu:?} of {outer:?}"
        );
        let parent_row = stack.menus[0].geometry.panel.loc.y
            + i32::try_from(stack.menus[0].panel.content().row_top(2)).expect("small");
        assert_eq!(
            stack.menus[1].geometry.panel.loc.y, parent_row,
            "its first item beside its item"
        );
    }

    #[test]
    fn a_press_outside_closes_every_menu_and_one_inside_is_the_menus() {
        let (style, mut typesetter) = style();
        let mut stack = MenuStack::default();
        stack.open(
            model(),
            (100, 100).into(),
            output(),
            Typesetting::new(&style, &mut typesetter),
        );
        let corner = stack.menus[0].geometry.panel.loc.to_f64();
        let inside: Point<f64, Logical> = (corner.x + 5.0, corner.y + 5.0).into();
        assert!(stack.press(inside));
        assert!(stack.is_open());
        assert!(!stack.press((1000.0, 1000.0).into()));
        assert!(!stack.is_open());
    }

    #[test]
    fn releasing_on_an_item_chooses_it_even_before_a_frame_was_drawn() {
        let (style, mut typesetter) = style();
        let mut stack = MenuStack::default();
        stack.open(
            model(),
            (100, 100).into(),
            output(),
            Typesetting::new(&style, &mut typesetter),
        );
        let menu = &stack.menus[0];
        let corner = menu.geometry.panel.loc.to_f64();
        let first_row: Point<f64, Logical> = (
            corner.x + 10.0,
            corner.y + f64::from(menu.panel.content().row_top(0)) + 5.0,
        )
            .into();
        // No frame was drawn since the menu opened, as when a click comes
        // in the same moment as the press that opened it: the items are
        // found already.
        let chosen = stack.release(
            first_row,
            Typesetting::new(&style, &mut typesetter),
            AfterChoice::Close,
        );
        assert_eq!(
            chosen,
            Some(MenuChoice::Run {
                command: Command::Run(Action::Reload),
                window: None
            })
        );
    }

    #[test]
    fn choosing_a_style_leaves_the_menus_open_and_anything_else_closes_them() {
        let (style, mut typesetter) = style();
        for (action, stays_open) in [
            (
                Action::SetStyle(StyleAssignment::new(Scope::default(), "a".to_owned())),
                true,
            ),
            (Action::Reload, false),
        ] {
            let mut stack = MenuStack::default();
            let menu = MenuModel {
                title: None,
                items: vec![choice("Item", action.clone())],
            };
            stack.open(
                menu,
                (100, 100).into(),
                output(),
                Typesetting::new(&style, &mut typesetter),
            );
            stack.key(MenuKey::Down, Typesetting::new(&style, &mut typesetter));
            let chosen = stack.key(MenuKey::Choose, Typesetting::new(&style, &mut typesetter));
            assert!(chosen.is_some(), "{action:?} is chosen");
            assert_eq!(stack.is_open(), stays_open, "{action:?}");
        }
    }

    #[test]
    fn choosing_with_keep_open_leaves_the_menus_as_they_were() {
        let (style, mut typesetter) = style();
        let mut stack = MenuStack::default();
        let at = (100, 100).into();
        stack.open(
            model(),
            at,
            output(),
            Typesetting::new(&style, &mut typesetter),
        );
        stack.mark_opened_by(MenuRequest::Root, None);
        stack.prepare(&style, &mut typesetter, |_| 1.0);
        let menu = &stack.menus[0];
        let corner = menu.geometry.panel.loc.to_f64();
        let first_row: Point<f64, Logical> = (
            corner.x + 10.0,
            corner.y + f64::from(menu.panel.content().row_top(0)) + 5.0,
        )
            .into();
        let chosen = stack.release(
            first_row,
            Typesetting::new(&style, &mut typesetter),
            AfterChoice::StayOpen,
        );
        assert!(chosen.is_some(), "the item is chosen");
        assert!(stack.is_open(), "and the menus stay");
        let snapshot = stack.snapshot().expect("opened by a request");
        assert_eq!(snapshot.at, at);
        assert_eq!(
            highlighted(&snapshot),
            [Some(0)],
            "the chosen item stays highlighted"
        );
    }

    #[test]
    fn restoring_a_snapshot_reopens_the_submenus_it_had_open() {
        let (style, mut typesetter) = style();
        let mut stack = MenuStack::default();
        stack.open(
            model(),
            (100, 100).into(),
            output(),
            Typesetting::new(&style, &mut typesetter),
        );
        stack.mark_opened_by(MenuRequest::Root, None);
        let levels = [Some(2), Some(0)].map(|hovered| LevelSnapshot {
            hovered,
            moved: None,
            output: output(),
        });
        stack.restore(
            &levels,
            &BTreeMap::new(),
            Typesetting::new(&style, &mut typesetter),
        );
        assert_eq!(stack.menus.len(), 2, "the submenu is open");
        let snapshot = stack.snapshot().expect("a request");
        assert_eq!(highlighted(&snapshot), [Some(2), Some(0)]);
    }

    #[test]
    fn a_list_in_a_submenu_is_titled_with_its_items_label() {
        let config = Config::built_in();
        let output = OutputArea {
            whole: bounds(),
            usable: bounds(),
            look: crate::window_manager::FrameLook::test(),
        };
        let manager = WindowManager::new(&config.settings, OutputAreas::new(output, Vec::new()));
        let root = MenuBuilder::new(&config.menus, &config.settings, &manager, None)
            .build_opened_by(MenuAction::Root)
            .expect("built in");
        let titled: Vec<(&str, Option<&str>)> = root
            .items
            .iter()
            .filter_map(|item| match item {
                MenuItem::Submenu { label, menu, .. } => {
                    Some((label.as_str(), menu.title.as_deref()))
                }
                MenuItem::Choice { .. } | MenuItem::Inert { .. } | MenuItem::Separator => None,
            })
            .collect();
        assert!(!titled.is_empty(), "the root menu has lists in submenus");
        for (label, title) in titled {
            assert_eq!(title, Some(label), "the submenu {label} shows its name");
        }
    }

    #[test]
    fn the_built_in_menus_build_with_the_workspaces_listed() {
        let config = Config::built_in();
        let output = OutputArea {
            whole: bounds(),
            usable: bounds(),
            look: crate::window_manager::FrameLook::test(),
        };
        let manager = WindowManager::new(&config.settings, OutputAreas::new(output, Vec::new()));
        let builder = MenuBuilder::new(&config.menus, &config.settings, &manager, None);
        let workspace = builder
            .build_opened_by(MenuAction::Workspace)
            .expect("built in");
        let marks: Vec<Option<bool>> = workspace
            .items
            .iter()
            .take(4)
            .map(|item| match item {
                MenuItem::Choice { mark, .. } => *mark,
                MenuItem::Submenu { .. } | MenuItem::Inert { .. } | MenuItem::Separator => None,
            })
            .collect();
        assert_eq!(
            marks,
            [Some(true), Some(false), Some(false), Some(false)],
            "the four workspaces in place, the first shown"
        );
        assert!(
            builder
                .build_opened_by(MenuAction::Window)
                .is_some_and(|menu| menu
                    .items
                    .iter()
                    .all(|item| !matches!(item, MenuItem::Choice { mark: Some(_), .. }))),
            "without a window, the window menu has no toggles"
        );
    }

    /// Returns the items of the root menu's `vaht` submenu, with `choices` of outputs, as text.
    ///
    /// Each is a label, or `-` for a line, and for a submenu its items in
    /// brackets, a check mark `*` before one chosen.
    fn vaht_menu_as_text(choices: OutputChoices) -> Vec<String> {
        vaht_menu_with_gtk_settings_as_text(choices, false)
    }

    /// Returns the items of the root menu's `vaht` submenu as
    /// [`vaht_menu_as_text`] does, GTK's settings program installed if
    /// `has_gtk_settings`.
    fn vaht_menu_with_gtk_settings_as_text(
        choices: OutputChoices,
        has_gtk_settings: bool,
    ) -> Vec<String> {
        fn describe(item: &MenuItem) -> String {
            match item {
                MenuItem::Choice { label, mark, .. } => {
                    format!("{}{label}", if *mark == Some(true) { "*" } else { "" })
                }
                MenuItem::Submenu { label, menu, .. } => {
                    let inside: Vec<String> = menu.items.iter().map(describe).collect();
                    format!("{label}[{}]", inside.join(","))
                }
                MenuItem::Inert { label } => format!("({label})"),
                MenuItem::Separator => "-".to_owned(),
            }
        }
        let config = Config::built_in();
        let output = OutputArea {
            whole: bounds(),
            usable: bounds(),
            look: crate::window_manager::FrameLook::test(),
        };
        let manager = WindowManager::new(&config.settings, OutputAreas::new(output, Vec::new()));
        let builder = MenuBuilder::new(&config.menus, &config.settings, &manager, None)
            .with_outputs(choices)
            .with_gtk_settings(has_gtk_settings);
        let root = builder.build_opened_by(MenuAction::Root).expect("built in");
        let Some(MenuItem::Submenu { label, menu, .. }) = root.items.last() else {
            panic!("the last item opens vaht's menu");
        };
        assert_eq!(label, "vaht");
        menu.items.iter().map(describe).collect()
    }

    #[test]
    fn the_items_opening_vahts_windows_show_their_icons() {
        let config = Config::built_in();
        let output = OutputArea {
            whole: bounds(),
            usable: bounds(),
            look: crate::window_manager::FrameLook::test(),
        };
        let manager = WindowManager::new(&config.settings, OutputAreas::new(output, Vec::new()));
        let icon = vaht_ui::Icon::from_argb_bytes(1, 1, &[0; 4]).expect("one pixel");
        let icons = InferredIcon::of_vaht_menu()
            .into_iter()
            .map(|inferred| (inferred.key(), icon.clone()))
            .collect();
        let builder = MenuBuilder::new(&config.menus, &config.settings, &manager, None)
            .with_named_icons(icons)
            .with_gtk_settings(true);
        let root = builder.build_opened_by(MenuAction::Root).expect("built in");
        let Some(MenuItem::Submenu { menu, .. }) = root.items.last() else {
            panic!("the last item opens vaht's menu");
        };
        let with_icons: Vec<&str> = menu
            .items
            .iter()
            .filter_map(|item| {
                if let MenuItem::Choice {
                    label,
                    icon: Some(_),
                    ..
                } = item
                {
                    Some(label.as_str())
                } else {
                    None
                }
            })
            .collect();
        assert_eq!(
            with_icons,
            [
                "Output Settings...",
                "Global Settings...",
                "Bindings...",
                "Menus...",
                "Window Rules...",
                "Run...",
                "vaht Command...",
                "GTK Settings (nwg-look)..."
            ]
        );
    }

    #[test]
    fn gtk_settings_are_offered_below_vaht_command_only_when_installed() {
        let without = vaht_menu_with_gtk_settings_as_text(OutputChoices::default(), false);
        assert!(!without.iter().any(|item| item.starts_with("GTK Settings")));
        let with = vaht_menu_with_gtk_settings_as_text(OutputChoices::default(), true);
        let below = with
            .iter()
            .position(|item| item == "vaht Command...")
            .map(|at| with[at + 1].as_str());
        assert_eq!(below, Some("GTK Settings (nwg-look)..."));
    }

    /// Returns the `styles` list for `dark` and `light`, `current` in use,
    /// its options `options`, as text.
    fn styles_as_text(current: &str, options: Vec<ListedOption>) -> Vec<String> {
        let config = Config::built_in();
        let output = OutputArea {
            whole: bounds(),
            usable: bounds(),
            look: crate::window_manager::FrameLook::test(),
        };
        let manager = WindowManager::new(&config.settings, OutputAreas::new(output, Vec::new()));
        let builder = MenuBuilder::new(&config.menus, &config.settings, &manager, None)
            .with_styles(StyleChoices {
                names: vec!["dark".to_owned(), "light".to_owned()],
                look: LookChoice {
                    style: Some(current.to_owned()),
                    ..LookChoice::default()
                },
                options,
                ..StyleChoices::default()
            });
        let definition: MenuDefinition =
            toml::from_str("items = [{ generate = \"styles\" }]").expect("a menu");
        let model = builder.build_printed(&definition);
        let Some(MenuItem::Submenu { menu: styles, .. }) = model.items.first() else {
            panic!("the list is a submenu: {model:?}");
        };
        styles
            .items
            .iter()
            .map(|item| match item {
                MenuItem::Choice { label, mark, .. } => {
                    format!("{}{label}", if *mark == Some(true) { "*" } else { "" })
                }
                MenuItem::Submenu { label, .. } => format!("{label}>"),
                MenuItem::Inert { label } => format!("({label})"),
                MenuItem::Separator => "-".to_owned(),
            })
            .collect()
    }

    #[test]
    fn the_style_in_use_opens_its_options_in_place_of_a_check_if_it_has_any() {
        assert_eq!(styles_as_text("dark", Vec::new()), ["*dark", "light"]);
        let palette = ListedOption {
            name: "palette".to_owned(),
            label: None,
            checkbox: None,
            checked: None,
            group: None,
            default: "blue".to_owned(),
            chosen: "blue".to_owned(),
            choices: vec!["blue".to_owned(), "green".to_owned()],
            groups: BTreeMap::new(),
        };
        assert_eq!(styles_as_text("light", vec![palette]), ["dark", "light>"]);
    }

    #[test]
    fn the_root_menus_vaht_submenu_is_generated() {
        let text = vaht_menu_as_text(OutputChoices::default());
        // The windows vaht opens come first, side by side, then the look in
        // lists of its own, then the configuration, and at the end exit.
        let labels: Vec<&str> = text.iter().map(String::as_str).collect();
        assert_eq!(
            labels[..8],
            [
                "Output Settings...",
                "Global Settings...",
                "Bindings...",
                "Menus...",
                "Window Rules...",
                "Run...",
                "vaht Command...",
                "-"
            ]
        );
        assert!(labels[8].starts_with("Styles["), "{labels:?}");
        assert!(labels[9].starts_with("Interface["), "{labels:?}");
        assert_eq!(
            labels[10..],
            ["-", "Reload Config", "Save Config", "-", "Exit"],
            "no line for displays without profiles or a backlight"
        );
    }

    #[test]
    fn the_brightness_list_shows_only_with_a_backlight_and_checks_the_nearest_step() {
        let without = vaht_menu_as_text(OutputChoices::default());
        assert!(!without.iter().any(|item| item.starts_with("Brightness")));
        let with = vaht_menu_as_text(OutputChoices {
            brightness: Some(73),
            ..OutputChoices::default()
        });
        let brightness = with
            .iter()
            .find(|item| item.starts_with("Brightness"))
            .expect("listed with a backlight");
        assert_eq!(
            brightness,
            "Brightness[10%,20%,30%,40%,50%,60%,*70%,80%,90%,100%]"
        );
    }

    #[test]
    fn the_output_profiles_that_can_be_applied_are_listed_and_the_others_are_kept_apart() {
        let text = vaht_menu_as_text(OutputChoices {
            profiles: vec!["desk".to_owned(), "office".to_owned()],
            unavailable: vec!["tv".to_owned(), "lone".to_owned()],
            profile: Some("office".to_owned()),
            outputs: Vec::new(),
            brightness: None,
        });
        // Below the look, in a group of their own.
        assert_eq!(
            text[10..13],
            [
                "-",
                "Output Profiles[desk,*office,-,Unavailable[(tv),(lone)]]",
                "-"
            ]
        );
        // With every one applicable, there is no line and no submenu of the
        // rest.
        let all = vaht_menu_as_text(OutputChoices {
            profiles: vec!["desk".to_owned()],
            ..OutputChoices::default()
        });
        assert!(all.contains(&"Output Profiles[desk]".to_owned()), "{all:?}");
        // With none applicable, only the others, with nothing above them.
        let none = vaht_menu_as_text(OutputChoices {
            unavailable: vec!["tv".to_owned()],
            ..OutputChoices::default()
        });
        assert!(
            none.contains(&"Output Profiles[Unavailable[(tv)]]".to_owned()),
            "{none:?}"
        );
    }

    /// A point on the title of the menu opened at (100, 100) by `model()`.
    fn on_the_title() -> Point<f64, Logical> {
        (130.0, 108.0).into()
    }

    #[test]
    fn a_menu_is_moved_by_holding_its_title_and_chooses_nothing_when_let_go() {
        let (style, mut typesetter) = style();
        let mut stack = MenuStack::default();
        stack.open(
            model(),
            (100, 100).into(),
            output(),
            Typesetting::new(&style, &mut typesetter),
        );
        let before = stack.menus[0].geometry.outer.loc;
        assert!(stack.press(on_the_title()), "the title is on the menu");
        assert!(stack.drag_to((330.0, 308.0).into(), bounds()));
        let after = stack.menus[0].geometry.outer.loc;
        assert_eq!(
            (after.x - before.x, after.y - before.y),
            (200, 200),
            "the menu goes where the pointer does"
        );
        assert!(
            stack.menus[0].geometry.covers((330.0, 308.0).into()),
            "its parts moved with it"
        );
        assert_eq!(
            stack.release(
                (330.0, 308.0).into(),
                Typesetting::new(&style, &mut typesetter),
                AfterChoice::Close
            ),
            None,
            "letting go of a title chooses nothing"
        );
        assert!(stack.is_open(), "and the menu stays");
        assert!(
            !stack.drag_to((600.0, 600.0).into(), bounds()),
            "the move is over"
        );
    }

    #[test]
    fn a_menu_moved_stays_on_the_output_and_an_item_is_not_a_handle() {
        let (style, mut typesetter) = style();
        let mut stack = MenuStack::default();
        stack.open(
            model(),
            (100, 100).into(),
            output(),
            Typesetting::new(&style, &mut typesetter),
        );
        assert!(stack.press(on_the_title()));
        stack.drag_to((-500.0, -500.0).into(), bounds());
        let corner = stack.menus[0].geometry.outer.loc;
        assert_eq!((corner.x, corner.y), (0, 0), "no further than the output");
        stack.release(
            (0.0, 0.0).into(),
            Typesetting::new(&style, &mut typesetter),
            AfterChoice::Close,
        );
        // A press on an item does not start a move.
        let item = {
            let outer = stack.menus[0].geometry.outer;
            Point::<f64, Logical>::from((
                f64::from(outer.loc.x) + 20.0,
                f64::from(outer.loc.y) + 40.0,
            ))
        };
        assert!(stack.press(item));
        assert!(!stack.drag_to((500.0, 500.0).into(), bounds()));
    }

    #[test]
    fn a_moved_menu_is_put_back_where_it_was_moved_when_the_menus_open_again() {
        let (style, mut typesetter) = style();
        let mut stack = MenuStack::default();
        stack.open(
            model(),
            (100, 100).into(),
            output(),
            Typesetting::new(&style, &mut typesetter),
        );
        stack.mark_opened_by(MenuRequest::Root, None);
        stack.press(on_the_title());
        stack.drag_to((430.0, 408.0).into(), bounds());
        stack.release(
            (430.0, 408.0).into(),
            Typesetting::new(&style, &mut typesetter),
            AfterChoice::Close,
        );
        let moved_to = stack.menus[0].geometry.outer.loc;
        let snapshot = stack.snapshot().expect("opened by a request");
        // The menus are made again where they first opened, then restored.
        stack.open(
            model(),
            snapshot.at,
            output(),
            Typesetting::new(&style, &mut typesetter),
        );
        assert_ne!(stack.menus[0].geometry.outer.loc, moved_to);
        stack.restore(
            &snapshot.levels,
            &BTreeMap::new(),
            Typesetting::new(&style, &mut typesetter),
        );
        assert_eq!(stack.menus[0].geometry.outer.loc, moved_to);
    }

    /// A second output, to the right of the first.
    fn next_output() -> MenuOutput {
        MenuOutput {
            connector: "HEADLESS-2".to_owned(),
            usable: Rectangle::new((1920, 0).into(), (1920, 1080).into()),
        }
    }

    /// The built-in look, with menu items 40 pixels tall on the second output.
    fn looks_taller_on_the_second_output() -> Looks {
        let own = LookChoice {
            style: Some("taller".to_owned()),
            ..LookChoice::default()
        };
        let look = Look {
            outputs: BTreeMap::from([(next_output().connector, own.into())]),
            ..Look::default()
        };
        Looks::read(look, |scope, _| {
            Ok::<_, std::convert::Infallible>(match scope.output {
                None => Style::built_in(),
                Some(_) => Style::resolve(
                    &StyleLayers::from_toml("[menu.item]\nheight = 40\n").expect("a valid style"),
                ),
            })
        })
        .expect("the looks are read")
    }

    /// Returns how tall an item of menu `level` is.
    fn item_height(stack: &MenuStack, level: usize) -> u32 {
        let content = stack.menus[level].panel.content();
        content.row_top(1) - content.row_top(0)
    }

    /// Returns `model` as another output would have it: an item and the
    /// submenu's item differ.
    fn model_elsewhere() -> MenuModel {
        let mut elsewhere = model();
        elsewhere.items[0] = choice("Restart", Action::Reload);
        let MenuItem::Submenu { menu, .. } = &mut elsewhere.items[2] else {
            panic!("the third item opens a submenu");
        };
        menu.items = vec![choice("Leave", Action::Exit), MenuItem::Separator];
        elsewhere
    }

    #[test]
    fn a_menu_carried_to_another_output_is_made_for_it_and_stays_so_opened_again() {
        let (_, mut typesetter) = style();
        let looks = looks_taller_on_the_second_output();
        let mut stack = MenuStack::default();
        let at = (100, 100).into();
        stack.open(
            model(),
            at,
            output(),
            Typesetting::new(&looks, &mut typesetter),
        );
        stack.mark_opened_by(MenuRequest::Root, None);
        assert!(stack.press(on_the_title()));

        stack.carry(
            next_output(),
            Some(model_elsewhere()),
            Typesetting::new(&looks, &mut typesetter),
        );
        assert!(stack.drag_to((2400.0, 300.0).into(), next_output().usable));

        let moved_to = stack.menus[0].geometry.outer.loc;
        assert_eq!(
            (moved_to.x, moved_to.y),
            (2400 - 30, 300 - 8),
            "the menu is where the pointer is, on the other output"
        );
        assert_eq!(stack.menus[0].panel.content().model(), &model_elsewhere());
        assert_eq!(item_height(&stack, 0), 40);
        stack.release(
            (2400.0, 300.0).into(),
            Typesetting::new(&looks, &mut typesetter),
            AfterChoice::Close,
        );
        // Opened again after a choice, built where it was first opened.
        let snapshot = stack.snapshot().expect("opened by a request");
        stack.open(
            model(),
            snapshot.at,
            output(),
            Typesetting::new(&looks, &mut typesetter),
        );
        let connector_to_first = BTreeMap::from([(next_output().connector, model_elsewhere())]);
        stack.restore(
            &snapshot.levels,
            &connector_to_first,
            Typesetting::new(&looks, &mut typesetter),
        );
        assert_eq!(stack.menus[0].geometry.outer.loc, moved_to);
        assert_eq!(stack.menus[0].output, next_output());
        assert_eq!(stack.menus[0].panel.content().model(), &model_elsewhere());
        assert_eq!(item_height(&stack, 0), 40);
    }

    /// Returns `model` with its submenu titled, to be held by.
    fn with_titled_submenu(mut model: MenuModel) -> MenuModel {
        let MenuItem::Submenu { menu, .. } = &mut model.items[2] else {
            panic!("the third item opens a submenu");
        };
        menu.title = Some("More".to_owned());
        menu.items.push(MenuItem::Separator);
        model
    }

    #[test]
    fn a_submenu_carried_off_has_its_outputs_look_and_the_menu_left_keeps_its_own() {
        let (_, mut typesetter) = style();
        let looks = looks_taller_on_the_second_output();
        let mut stack = MenuStack::default();
        stack.open(
            with_titled_submenu(model()),
            (100, 100).into(),
            output(),
            Typesetting::new(&looks, &mut typesetter),
        );
        stack.mark_opened_by(MenuRequest::Root, None);
        stack.menus[0]
            .panel
            .update_if(|content| content.set_hovered(Some(2)));
        stack.open_highlighted_submenu(Typesetting::new(&looks, &mut typesetter));
        let first_height = item_height(&stack, 0);
        let title = stack.menus[1].geometry.outer.loc.to_f64() + Point::from((20.0, 8.0));
        assert!(stack.press(title));

        let elsewhere = with_titled_submenu(model_elsewhere());
        stack.carry(
            next_output(),
            Some(elsewhere.clone()),
            Typesetting::new(&looks, &mut typesetter),
        );
        stack.drag_to((2400.0, 300.0).into(), next_output().usable);
        stack.prepare(&looks, &mut typesetter, |_| 1.0);

        assert_eq!(item_height(&stack, 0), first_height, "left as it was");
        assert_eq!(stack.menus[0].output, output());
        assert_eq!(item_height(&stack, 1), 40);
        let items = &stack.menus[1].panel.content().model().items;
        assert_eq!(items[0].label(), Some("Leave"), "listed for its output");
        let places: Vec<_> = stack
            .menus
            .iter()
            .map(|menu| menu.geometry.outer.loc)
            .collect();
        stack.release(
            (2400.0, 300.0).into(),
            Typesetting::new(&looks, &mut typesetter),
            AfterChoice::Close,
        );
        let snapshot = stack.snapshot().expect("opened by a request");
        stack.open(
            with_titled_submenu(model()),
            snapshot.at,
            output(),
            Typesetting::new(&looks, &mut typesetter),
        );
        stack.restore(
            &snapshot.levels,
            &BTreeMap::from([(next_output().connector, elsewhere)]),
            Typesetting::new(&looks, &mut typesetter),
        );
        assert_eq!(item_height(&stack, 0), first_height);
        assert_eq!(item_height(&stack, 1), 40);
        let reopened: Vec<_> = stack
            .menus
            .iter()
            .map(|menu| menu.geometry.outer.loc)
            .collect();
        assert_eq!(reopened, places);
    }
}
