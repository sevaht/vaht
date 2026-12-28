# 01 — Object model

The types vaht is made of: who owns what, and where each feature from
`00-feature-inventory.md` lives. This is a draft for discussion. Type
names follow the glossary in 00 (N6). Rule IDs refer to the coding
standards.

---

## 1. Principles that shape everything below

1. **Ids, not references, across the object graph.** A window is owned in
   exactly one place, the `Windows` arena. Everything else (stacking order,
   focus history, the taskbar's window list, grabs, marks, IPC subscriptions)
   holds a `WindowId`, a `Copy` newtype. Looking up a closed window returns
   `None`; it can never dangle. This removes fluxland's use-after-free class
   (00 §1.5) and makes leaks checkable: holders can be asserted to hold only
   live ids (see 03).
2. **Gateways translate, coordinators decide** (M4, M12).
   - The Smithay handler traits are gateways. They turn protocol events into
     calls on domain types and contain no policy.
   - Policy (placement, focus, rules) lives in plain Rust types with no Smithay
     in their signatures where that's practical, so they can be unit tested
     without a compositor (T4).
3. **One panel system draws everything the compositor draws.** A window frame,
   the taskbar, a menu, a tooltip, a dialog and the snap picker are all
   *content* described in widgets. One `Panel` type lays them out, paints
   them, hit-tests them, and tracks hover, pressed state and tooltips.
   Content types contain **no** drawing and **no** hit-testing code
   (00 §1.1).
4. **Closed sets are enums** (M8, R-M10): placement state, actions, style
   elements, widget kinds, pointer targets, grabs, backends. Matches are
   exhaustive, so a new variant makes the compiler list every place that must
   handle it.
5. **Configuration is parsed once at the boundary** (M3, M6). TOML becomes a
   validated `Config` value. Reloading builds a new one, and the compositor
   applies the difference.

---

## 2. Crates (Cargo workspace, R-T4)

| Crate | Kind | Contents | Depends on |
|---|---|---|---|
| `vaht-ui` | library | Panel toolkit: widgets, layout, `Canvas` (tiny-skia), `Typesetter` (Pango), `Style` model. **Knows nothing about Wayland or windows** (M14) | tiny-skia, pangocairo, image, resvg |
| `vaht-ipc` | library | IPC message types (serde) plus a JSON Schema export (schemars), and a small blocking client | serde, serde_json |
| `vaht-compositor` | library | The compositor | smithay, vaht-ui, vaht-ipc, zbus, toml, toml_edit |
| `vaht-dialog` | library | What the text dialogs do (run, command, set title): their line, completion, history and how they act through IPC; the window is the `vaht-dialog` name of `vaht-settings`'s `vaht-gui` program, in GTK | vaht-ipc |
| `vaht-leftovers` | library | Runs programs in a private directory so that nothing is left of them; finds those that outlive what started them by a directory named in their environment | rustix, nix |
| `vaht-benchmark` | development tool, not installed | Runs vaht and other Wayland compositors under the same load, and reports memory, processor time and frames ([`docs/benchmarks.md`](../benchmarks.md)) | smithay-client-toolkit, gbm, procfs, vaht-leftovers |
| `vaht-import` | library | Converts fluxbox and fluxland setups to vaht TOML | vaht-compositor's `config` types |
| `vaht` | **the one binary** | Subcommands (R-A3): `vaht` (run the compositor); `vaht config check\|schema` (offline) and `vaht config files\|get\|set\|unset\|save\|revert`; the IPC client commands `vaht run\|complete\|windows\|workspaces\|outputs\|subscribe\|log-filter\|stall-render\|pick\|version`; `vaht nested` (a vaht in a window, apart from the user's); `vaht import`; `vaht ipc-schema` | all of the above, clap |

**One binary, several libraries.** There is one thing to install and one
version to match, and the compositor's tools are subcommands (as niri does
with `niri msg`). Its dialogs and settings windows are one GTK 4 program,
`vaht-gui`, installed beside it under the names `vaht-dialog`,
`vaht-settings`, `vaht-outputs` and the others (it is the window its name
says), so the compositor itself links no toolkit. The code stays separated by crate.

**Dialogs are client windows (decided).**
- They are framed and focused, appear in the taskbar, and follow rules like any
  other window.
- They act through IPC; a dialog for a window receives its `WindowId`.
- Each dialog is a `vaht-dialog <name>` process that ends with its window, so
  it always starts with the desktop's present colors.
- The compositor needs no text-field widget, no dialog key handling, and no
  "internal window" backend (fluxland's `view_internal.c`).

Keeping `vaht-ui` separate means panels can be rendered to PNG in ordinary
tests and checked as snapshots (`insta`, R-TEST4), with no compositor running.
The dialogs reuse it, so they look like the rest of the desktop.

---

## 3. The compositor state and its ownership tree

Smithay requires one state type that implements all its handler traits. vaht
accepts that, but the type only **holds** subsystems, routes between them and
carries out decisions. It is not where behavior lives. Window management is a
separate model with no Wayland in it, `WindowManager`, so its rules are
tested on their own (M12; DESIGN.md, "Where behavior lives").

```
Compositor                      (the Smithay state; routes events, carries out decisions)
├── window_manager: WindowManager  windows, workspaces, focus; every rule about them.
│   │                           No protocol objects, no seat, no renderer
│   ├── windows: Windows        arena WindowId → Window, plus Stack (layers)
│   │   └── Window              CommittedState, RequestedState, Frame, Placement,
│   │                           WindowState, workspace, settings
│   ├── workspaces: Workspaces  names, current index, membership queries
│   └── focus: Focus            MRU history, FocusCycle
├── toplevels: Toplevels        WindowId → Toplevel: the xdg-shell (later X11) side
├── frame_textures: FrameTextures  frame pixels as the renderer takes them
├── protocols: ProtocolStates   Smithay's *State globals. Mechanical; no logic
├── backend: Backend            enum { Drm(DrmBackend), Winit(WinitBackend), Headless }
├── outputs: Outputs            Output entities, layout, primary output
│   └── Output                  identity, mode, usable area, FrameClock, VrrPolicy,
│       ├── layers: LayerMap    layer-shell surfaces (other bars, launchers, swaybg)
│       ├── taskbar: Option<Taskbar>
│       └── wallpaper: Option<Wallpaper>
├── profiles: DisplayProfiles   named layouts, automatic choice, hooks
├── input: Input                key filtering, KeyChain, key repeat, double clicks
├── seat: Seat                  Smithay's keyboard and pointer, and the active Grab
├── overlays: Overlays          menus (MenuStack), tooltip, snap picker,
│                               wireframe, position overlay
├── config: Config              the validated configuration, plus runtime overrides
├── style: Style                (vaht-ui) element × state → Style
├── typesetter: Typesetter      (vaht-ui) the one font system, lent to panels while painting
└── services
    ├── ipc: IpcServer          socket listener, IpcConnection per client
    ├── tray: Tray              StatusNotifierWatcher/Host on a zbus thread, bridged by channel
    ├── xwayland: Xwayland      X11Wm, Xresources, RandR primary, InputEmulation (libei)
    ├── launcher: Launcher      spawns children, environment overrides, autostart
    └── session: Session        lock, idle, activation environment export
```

The window manager talks to the rest only in values:
- **In:** a client's commit as a `CommittedState` (title, app id, content
  geometry, size limits); a client's request as a `ClientRequest`; a
  `WindowManagerAction` from a binding, menu or IPC; the output's areas;
  drags and titlebar presses.
- **Out:** `ClientUpdates` (each window's changed `RequestedState`: size,
  placement, activation, resizing; and `Ending`s: close or kill), the
  focused window, and whether a frame is needed.

`Compositor::settle` carries the out-values out, in one place. `Compositor`
methods exist only for what needs the whole state: Smithay's seat calls
(`set_focus`, pointer events, grabs) take `&mut Compositor` and call back
into its handler traits, so they cannot run inside a subsystem's method.

## 4. Windows

### 4.1 `Window` (entity)

```rust
pub struct Window {
    id: WindowId,
    toplevel: Toplevel,          // the client's side: gateway over Xdg or X11
    frame: Frame,                // what vaht draws around it
    placement: Placement,        // where it is and why (one enum, §4.2)
    state: WindowState,          // independent flags: shaded, minimized, urgent, sticky
    layer: Layer,                // Desktop, Below, Normal, Above
    workspace: WorkspaceIndex,   // ignored while sticky
    settings: WindowSettings,    // from rules: alpha, decorations, focus protection,
                                 //   pseudo-transparency, hidden from window list
    home: Option<Home>,          // output (connector), offset and placement to return to
}
```

**`Toplevel`** is the one place that knows about xdg-shell and X11 (rung 2 of
R-M15: an enum of the two). It wraps `smithay::desktop::Window`, which already
unifies the two surface kinds, and adds what fluxland's `wm_view_impl` had:
`request_size`, `set_activated`, `set_tiled_edges`, `close`, `size_hints`,
`title`, `app_id`, `pid`, `parent`, `x11_property`. Nothing outside
`toplevels/toplevel.rs` matches on Xdg versus X11 (fluxland's "never touch
`xdg_toplevel` outside the backends" rule, enforced by module privacy).

### 4.2 `Placement` replaces fluxland's flag pile

```rust
pub enum Placement {
    Floating { geometry: Rectangle },
    Maximized { axes: Axes, restore: Rectangle },        // Axes: Horizontal | Vertical | Both
    Tiled { cell: TileCell, output: OutputId, restore: Rectangle },
    Fullscreen { output: OutputId, underneath: Box<Placement> },
}
```

- `LHalf`, `RHalf`, `TileTo`, the layout picker and `SnapStep` all produce a
  `Tiled` value. A `TileCell` is a fraction of an output's usable area.
- `SnapStep` is a pure function `(Placement, Direction) → Placement`, so it can
  be tested exhaustively.
- Leaving fullscreen restores `underneath` exactly.
- A fullscreen window's edges are fixed: a resize drag does nothing, and
  clients that know xdg-shell 7 are told so (`constrained_*`). A move still
  restores it.
- A window can never be "maximized and half-tiled at once".
- Rules set the initial `Placement` before the window maps. The geometry change
  always follows from the variant, which fixes fluxland's "setting the flag is
  not enough" pitfall.

**A program that stops answering.** vaht pings a window's program when asking
it to close and every 5 s while its window is focused (xdg-shell's ping,
`_NET_WM_PING` for X11). After 3 s without an answer, the titlebar, taskbar and
window list add "(not responding)" in fainter text, and closing the window again asks whether
to kill the program. An answer clears it. vaht never kills without asking.

**A window that wants attention.** Set only by a program that asks: an X11
window's urgency hint or demand for attention, or a Wayland activation that the
focus-stealing rule refuses; a bell does not. It is never set on the focused
window, and focusing clears it. The titlebar, taskbar entry and pagers
(`urgent`) show it, rules match `wants_attention`, and `focus-attention` brings
forward the window that asked last.

### 4.3 `Frame` (content for the panel system)

The frame is **not** one big buffer around the window, which would cost about
8 MB per 1080p window. It is assembled from:

- a **titlebar** panel strip: buttons, label, buttons;
- a **handle** panel strip with its grips (optional, as in my style);
- **borders**, drawn as solid-color render elements with no buffer.

The frame decides only *what* goes in each strip, from window state and
settings. Painting, hover and pressed state, and clicks are handled by `Panel`.
A click on a frame widget yields a `FrameHit` (`Button(TitlebarButton)`,
`Label`, `Handle`, `Grip(Side)`, `Border(Edges)`), which input turns into a
binding context (§7).

### 4.4 `Windows` and `Stack`

- **`Windows`** owns the arena: a slot map keyed by `WindowId`. The id doubles
  as the IPC window id, and ids are never reused.
- **`Stack`** holds the order within each `Layer`. It is the single source of
  stacking order, so raise and lower are methods on it.
- **Rendering and hit-testing** walk the `Stack` top-down. vaht does not use
  Smithay's `Space`: its single z-order and element model duplicate what
  `Stack` and the scene already own (P5).

### 4.5 Rules and matching

- **`WindowMatcher`** is the typed form of Fluxbox client patterns. It matches
  on app id, class, instance, title, role, tag, workspace, layer, state and
  output, with exact or regex values and negation. It is parsed once.
- **`Rules`** is an ordered list of `Rule { matcher, settings, placement }`.
- **`Rules::settings_for(&Window) → WindowSettings`** runs once, at first map.

---

## 5. Outputs, profiles, workspaces

### 5.1 `Output` (entity)

- `identity: OutputIdentity`: make, model and serial, plus the connector name.
  Configuration and profiles match on this (00 decision).
- `smithay: smithay::output::Output`: the global clients see.
- `usable_area`: the output's area minus exclusive zones (taskbar, layer-shell
  panels). Placement and maximize read it.
- `frame_clock: FrameClock`: the redraw state machine
  (`Idle → Queued → AwaitingVblank`). It renders only when something is damaged
  or a client has committed, never on a fixed tick, which VRR requires.
- Frames are *pulled* by the render thread, which asks the control thread
  for a snapshot of what each due output shows when it is due, then draws it
  (`docs/design/05-render-thread.md`); the clock above is the render side's.
- `vrr: VrrPolicy`: `Off`, `On` or `Fullscreen`. It is evaluated each frame
  from what the scene shows (fullscreen with content type game or video) and
  applied with `DrmCompositor::use_vrr`.
- `taskbar: Option<Taskbar>` and `wallpaper: Option<Wallpaper>`. Both are per
  output from day one; the multi-output taskbar feature is a configuration
  question, not a refactor.

**`Outputs`** owns all outputs, the global layout and `primary: Option<OutputId>`.
It has a single `apply(OutputConfiguration)` path. Startup config, display
profiles and the wlr-output-management protocol all go through it, so there is
one place that performs modesets.

### 5.2 `DisplayProfiles` (coordinator)

- It holds `Profile { name, outputs: Vec<(OutputMatch, OutputSettings)>, primary_candidates }`.
- `choose(connected) → Option<&Profile>` picks automatically from the set of
  connected outputs.
- `cycle()` steps to the next valid profile, and `cycle_primary()` to the next
  primary candidate.
- After an apply, it hands a `ProfileApplied` value to the `Launcher`, which
  runs the hook command with JSON on standard input.

### 5.3 `Workspaces`

- It holds the names, `current: WorkspaceIndex` and `previous`.
- Membership is the window's own field, so `Workspaces` answers queries through
  `windows`. It does not keep a second list (P5).
- Workspaces are **global**, shared by all outputs, as in Fluxbox (decided).
  To leave room for per-output workspaces at no cost, callers always ask
  `workspaces.current_on(output)` and never read `current` directly. Today the
  method ignores the output. Making workspaces per output later would then
  change only `Workspaces` and the taskbar's workspace widgets.

---

## 6. The panel system (`vaht-ui`), the heart of the deduplication

### 6.1 Types

| Type | Role | Responsibility |
|---|---|---|
| `Widget` | value | One node of a panel: `kind: WidgetKind`, `element: StyleElement`, `size: SizePolicy`, `hit: Option<HitId>`, `tooltip: Option<String>` |
| `WidgetKind` | enum | `Text(String)`, `Glyph(Glyph)`, `Icon(ImageRef)`, `Fill`, `Row(Vec<Widget>)`, `Column(Vec<Widget>)`, `Grid { rows, children }` |
| `SizePolicy` | enum | `Fixed(px)`, `Fit` (measured), `Fill { weight }` |
| `PanelContent` | trait | Implemented by Frame strips, Taskbar, Menu, Tooltip and SnapPicker: `fn build(&self) -> Widget`, plus an associated `Hit` type that `HitId` maps back to |
| `Panel<C: PanelContent>` | entity | Owns its content, size, laid-out tree, `Canvas`, hover and pressed `HitId`, and a dirty flag. `layout`, `paint_if_dirty`, `hit_at(point) → Option<C::Hit>`, `tooltip_at`, `pointer_motion`, `press`, `release` |
| `Canvas` | entity | A tiny-skia pixmap. Paints textures, text, glyphs and icons for a laid-out tree |
| `Typesetter` | entity | The one Pango context, over fontconfig's fonts. Measures and shapes text, and draws it with Cairo; loading the fonts takes tens of milliseconds, so it is shared |
| `Style` | value | `style(StyleElement, WidgetState) → &Style`, with the cascade resolved at load |
| `Style` | value | `texture: Texture`, `text: TextStyle`, `border: Border`, `padding: Insets` |
| `Texture` | enum | `Solid(Color)`, `Gradient { direction, from, to, bevel, interlaced }`, `Image { path, fit }`, `ParentRelative` |
| `TextStyle` | value | `font: FontSpec`, `color`, `effect: TextEffect` (`None`, `Shadow`, `Halo`), `justify` |

`StyleElement` is one enum covering every themable thing: `TitlebarLabel`,
`TitlebarButton`, `Handle`, `Grip`, `TaskbarBackground`, `WindowListEntry`,
`Clock`, `MenuTitle`, `MenuItem`, `Tooltip`, `DialogField` and so on.
`WidgetState` is `Focused`, `Unfocused`, `Hovered`, `Pressed`, `Active` or
`Disabled`. Together they replace fluxland's roughly 150-field `wm_style` with
one lookup.

### 6.2 Data flow

1. Domain state changes, for example a window title. The owner marks its panel
   content stale: `panel.invalidate()`.
2. Before the next frame of each output it appears on, the panel rebuilds the
   tree (`content.build()`), lays it out (measuring text through the
   `Typesetter`), paints it into the `Canvas`, and uploads it to its
   `MemoryRenderBuffer` with damage limited to the widgets that changed.
3. Each frame, the scene asks the panel for a render element. If nothing
   changed, its commit counter is unchanged and the damage tracker skips it.
   The spike confirmed this.
4. Hover and pressed changes are panel-internal. They repaint without
   rebuilding.

The bridge from `Canvas` to the renderer sits in `vaht-compositor`
(`scene/panel_texture.rs` and `scene/panel_image.rs`), which keeps `vaht-ui`
free of Smithay.

### 6.3 Where the new taskbar features fit

| Feature | Mechanism |
|---|---|
| Several rows | The taskbar builds the window list and tray as a `Column` of `Row`s, entries wrapped row by row, a short row padded so entries keep one width. For `rows = "auto"` it lays itself out with 1, 2, … rows (`Panel::lay_out`) and keeps the first that stays within `row_limit` (entries at least a width wide, in pixels, taskbar heights or a percent of the output's width; or no more than a number of windows in a row, which needs no layout); a change of height makes the compositor work out the output areas again, so maximized windows follow. Nothing else changes |
| Taller clock | `Clock` picks a `ClockFormat` by the height it was given (one line, or time over date). It is a `build()` decision |
| Taskbar on all outputs | `taskbar.outputs = "primary" \| "all" \| [matches]` decides which `Output`s get a `Taskbar` |
| Window list per output | `WindowListScope::{AllOutputs, ThisOutput}` plus a `WindowMatcher` filter |
| Slit later | Taskbar placement is `EdgeDock { edge, alignment, size, auto_hide, layer, reserves_space }`. A slit would be another `PanelContent` in an `EdgeDock` |

### 6.4 Menus: one model, drawn by vaht

A menu's *content* is separate from *how it is drawn*, so the root menu, the
window menu and the tray's menus are one kind of thing.

- **`MenuModel`** (value) is the backend-neutral tree. Each item has an id,
  label, icon, enabled flag, check state, and a submenu that can be loaded
  lazily (dbusmenu's `AboutToShow`). It is built by the root menu config, the
  window menu and `Tray` (from dbusmenu) alike.
- **`MenuStack`** draws it: a stack of `Panel<MenuContent>` in `Overlays`, in
  vaht's style, with keyboard navigation and type-to-search.
- It reports a `MenuOutcome` (`Chosen(ItemId)`, `Dismissed`, or
  `SubmenuOpened(ItemId)` for lazy loading), which the menu's owner turns into
  a `Command` or a dbusmenu event.

vaht draws its menus itself, and does not hand them to a toolkit: see the
decision in §10.

---

## 7. Input

- **`Input`** owns the Smithay `Seat` (keyboard, pointer, touch, tablet),
  `KeyBindings`, `MouseBindings`, `KeyChain` (chain and keymode state), key
  repeat for `Repeat` bindings, and the active `Grab`.
- **`PointerTarget`** is computed once per motion event by walking the scene
  top-down:
  `Window { id, part: WindowPart }` (`Content` or `Frame(FrameHit)`),
  `Panel { kind, hit }`, `LayerSurface`, `Popup`, or `Desktop`.
  Focus, bindings, cursor shape and tooltips all read this value; none of them
  hit-tests on its own.
- **`KeyboardTarget`** is an enum: `Window(WindowId)`, `LayerSurface`,
  `LockSurface`, `Popup` or `Menu`. It is the single record of where keys go.
  Smithay's `KeyboardTarget` trait is implemented on it, so focus can never
  point at something that is not one of these.
- **Popup grabs** (`xdg_popup.grab`) are Smithay's: a program's menu takes
  the keys, and closes on a press outside its program, when focus moves on
  and when a menu of vaht's opens. It is refused to a program the user is
  neither typing in nor pointing at.
- **`BindingContext`** (`Desktop`, `Taskbar`, `Titlebar`, `Window`, `Grip`,
  `Border`, `WindowListEntry`…) derives from `PointerTarget`. This is how the
  Fluxbox mouse contexts are expressed.
- **`Grab`** is an enum: `Move { id, start, snap: SnapTracking }`,
  `Resize { id, edges, start }` and `Menu`. It implements Smithay's
  `PointerGrab` in one place. Opaque versus wireframe is a field, not a
  separate code path.
- **`KeyTable`** (`[keys]` and each `[key_modes.<name>]`) maps a chain of
  `KeyChord`s to a `Command`, and knows each chain's beginnings.
  `KeyChain` holds the chords pressed so far, when the last was pressed,
  and the key mode; fed a chord and the time, it says what runs.
- The taskbar never takes keyboard focus (00 decision). An open menu receives
  keys through `Overlays`. Dialogs are ordinary client windows, so they get
  keys like any other window.

---

## 8. Commands and actions

```rust
pub enum Command {
    Run(Action),
    Sequence(Vec<Command>),                       // MacroCmd
    Toggle { id: ToggleId, commands: Vec<Command> },   // ToggleCmd; position kept in Input
    If { condition: Condition, then: Box<Command>, otherwise: Option<Box<Command>> },
    ForEach { matcher: WindowMatcher, command: Box<Command> },
    Delay { command: Box<Command>, duration: Duration },
    Repeat { command: Box<Command>, rate: Option<RepeatRate> },
}
```

- **`Command` is an immutable value parsed from config.** Runtime state lives
  outside it: a toggle's position is kept by `Input` in
  `toggle_positions: HashMap<ToggleId, usize>`, so reloading config resets it
  cleanly.
- **`Action`** is one enum of typed actions, about 100 after removing aliases
  and tabs: `Close`, `Maximize(Axes)`, `SnapStep(Direction)`,
  `SendToWorkspace(WorkspaceTarget)`, `ActivateWindowListEntry(usize)`,
  `ActivateTrayItem(usize)`, `SetSetting { key, value }`, `SaveSettings`,
  `SetEnvironment { name, value }`, `CycleProfile`, `CyclePrimaryOutput` and
  so on.
- **`Compositor::execute(command, ExecutionContext)`** is the only dispatcher.
  `Action` splits in two: `Action::WindowManager(WindowManagerAction)` goes
  to `WindowManager::run`, whose exhaustive match is the window-management
  dispatcher; the rest (`exec`, `start-moving`, `reload`…) need the seat,
  the launcher or the configuration, and stay with the compositor.
  The context carries the target window, resolved per binding kind: the
  clicked window, the focused one, or each one under `ForEach`.
- Keys, mouse bindings, menu items, panel widgets and IPC all build a
  `Command`; nothing dispatches on strings.
- Each `Action` variant's behavior lives with the subsystem it changes.
  `execute` is a flat match that delegates, for example
  `Action::Maximize(axes) => self.windows.maximize(target, axes, &self.outputs)`,
  so it never becomes fluxland's 1,741-line dispatcher.

---

## 9. Scene composition (per output, per frame)

`scene::compose(&Compositor, OutputId) → Vec<SceneElement>` returns the
elements from top to bottom:

0. **while the session is locked: the lock surface of this output, or a solid
   color, and nothing else** (no window content can leak through)
1. cursor (or the cursor plane)
2. overlays: menus, tooltip, dialogs, snap picker, wireframe, position overlay
3. layer-shell overlay layer
4. **a fullscreen window on this output**, which covers items 5–8 so direct
   scanout is possible
5. layer-shell top layer, then the taskbar
6. windows by `Stack`, top-down; each contributes popups, surface, frame
   strips and borders. A pseudo-transparent window also contributes a
   wallpaper crop for each output it is over, beneath its surface, that hides
   the windows below it: a region of the wallpaper's own texture under an id
   of its own, so moving the window copies no pixels.
7. layer-shell bottom layer
8. wallpaper, then layer-shell background

`SceneElement` is a `render_elements!` enum: `Surface`, `Panel` (vaht's own
pictures, the wallpaper and the pointer's included), `Solid`, `Shaped` (an X
window cut to its shape), `Blur` and `Region` (part of a picture the frame
draws elsewhere, as a pseudo-transparent window's wallpaper). The same walk (without rendering) answers
`PointerTarget` queries, so what is drawn and what is clicked can never
disagree.

---

## 10. Services (gateways to the outside world)

| Type | What it wraps | Notes |
|---|---|---|
| `IpcServer` / `IpcConnection` | Unix socket (calloop source per connection) | Requests become `Command`s or queries; events are sent to subscribed connections. Connections are dropped on error, so nothing is held on a client's behalf |
| `Tray` | zbus on its own thread; `TrayItem` model; dbusmenu → `Menu` content | Communicates only through channels, so there is no shared mutable state (R-O4). Activation tokens for clicks |
| `Xwayland` | Smithay `X11Wm`, `XWayland` process | `.Xresources`, RandR primary from `Outputs::primary`, `InputEmulation` with allow/ask/deny |
| `Launcher` | `std::process` with pidfd reaping in calloop | Environment overrides (`SetEnvironment`), denylist, autostart, profile hooks. Replaces fluxland's five double-fork copies with one |
| `Session` | session lock, idle notify and inhibit, systemd/D-Bus activation environment | |

---

## 11. How a few use cases flow

**A window opens.**
1. `XdgShellHandler::new_toplevel`: `WindowManager::add_window` creates the
   `Window` (with its `Frame`, stacked on top, focused if new windows take
   focus), and `Toplevels::insert` records its `Toplevel`.
2. At the first commit with a size, `WindowManager::commit(id, committed)`
   places it:
   1. `Rules::for_window`
   2. its corner from the rule's position, or `PlacementStrategy::place`
   3. the rule's workspace, sticky, minimized and placement
   4. focus moves on if a rule sent it out of sight
   5. later: IPC event `WindowOpened`
3. `Compositor::settle` sends the size it asked for with the first
   configure, and gives it keyboard focus.

**Click the close button.**
1. Pointer motion computes
   `PointerTarget::Window { id, part: Frame(Button(Close)) }`.
2. The titlebar panel shows the button hovered.
3. A press shows it pressed.
4. A release on the same `HitId` runs `execute(Run(Close), target = id)`.
5. `Toplevel::close`.

**Alt+Tab.**
1. The binding `NextWindow { matcher }` makes `Focus::cycle` freeze the MRU
   order into `FocusCycle`.
2. Each press steps through it.
3. Releasing the modifier makes `Input` call `Focus::commit_cycle`.

**Hotplug an output.**
1. The backend reports a new connector, and `Outputs::connect`.
2. The output comes on as it was last on (else as the profile applied lists
   it, else by default) and the others stay where they are; no profile is
   chosen.
3. The taskbar and wallpaper for that output are created per config.
4. Windows whose `home` is that output go back to it.
5. The profile hook runs.

---

## 12. Where each inventory section lives

| 00 section | Home (in `crates/vaht-compositor/src` unless named) |
|---|---|
| §2 Windows | `window_manager/` (`window.rs` and `window/`: `Window`, `Placement`, its frame, edge snapping, resizing; `windows.rs` and `windows/stack.rs`: `Windows`, the stack; `placement_strategy.rs`, `snap_zones.rs`), `toplevels/toplevel.rs` (Xdg versus X11), `config/rules.rs`, `config/matcher.rs` |
| §3 Focus | `window_manager/focus.rs`, `window_manager/focusing.rs`, `focus_target.rs` |
| §4 Workspaces and outputs | `window_manager/workspaces.rs`, `outputs.rs` and `outputs/`, `config/outputs.rs` and `config/outputs/` (profiles), `scene/backdrop.rs` (wallpapers), `frame_pacing.rs` |
| §5 Taskbar | `taskbar.rs`, `taskbars.rs`, `tray.rs` and `tray/`, `wall_clock.rs` |
| §7 Menus and dialogs | `menu.rs` and `menu/`, `tooltip.rs`, `key_mode_popup.rs`, `scene/snap_overlay.rs`; the dialogs in the `vaht-dialog` crate, the settings windows in `vaht-settings` |
| §8 Input | `input.rs`, `config/bindings.rs` and `config/bindings/`, `key_chain.rs`, `grab.rs`, `gestures.rs`, `touch.rs`, `tablet.rs` |
| §9 Commands | `config/command.rs` and `config/command/` (`Action`, conditions), `compositor.rs` (`run_action`) |
| §10 Config and style | `config.rs` and `config/` (`Config`, `ConfigSource`, `SettingOverrides`), `vaht-ui::style` |
| §11 Session and IPC | `ipc.rs` and `ipc/`, `launcher.rs`, `session_environment.rs`, `xwayland.rs` and `xwayland/`, the `vaht-ipc` crate |
| §12 Media and games | `frame_pacing.rs`, `presentation.rs`, `outputs.rs` (VRR), `backend/drm/` (direct scanout, HDR), `color.rs` and `protocols/color_management.rs`, `protocols.rs` (fifo, commit-timing, syncobj, content-type: Smithay states plus thin handlers) |

---

## 13. Resolved questions

1. **Workspaces are global**, and callers always ask per output (§5.3).
2. **Borders are solid colors.**
3. **Menus are drawn by vaht, from one `MenuModel` (decided).** See §6.4. The
   reasoning for drawing menus ourselves:
   - The StatusNotifierItem specification makes the *host* responsible for
     showing an item's dbusmenu menu and tooltip. waybar draws them with GTK
     and Plasma with Qt, each in its own style. The alternative,
     `ContextMenu(x, y)`, asks the application to show its own menu, which
     cannot be positioned on Wayland, so few applications implement it.
   - Root and window menus drawn by the compositor are standard for stacking
     window managers (Openbox, labwc, KWin's window menu).
   - Being a good citizen here means:
     - menus appear in screenshots and screen sharing (they are part of the
       output);
     - they scale with the output;
     - they close when focus goes elsewhere;
     - every menu has an action, so users can bind a key to an external
       launcher (fuzzel, rofi) instead.
4. **Dialogs are client windows run from the same binary** (§2).
