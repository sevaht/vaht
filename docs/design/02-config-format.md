# 02 — Configuration format

How vaht is configured, shown with my current fluxland setup converted. This
is a draft for discussion. Names follow the glossary in 00. Types are those of
01.

---

## 1. Principles

1. **TOML, parsed once into typed values** (M6). Every file deserializes with
   serde into `Config`, and unknown keys are errors (`deny_unknown_fields`).
   An error names the file, line and column (from `toml`'s spans) and says
   what was expected (E3).
2. **One concept per file**, split by what changes together, not by Fluxbox's
   historical split.
3. **Defaults live in code, documented in one place.** Every file and every key
   is optional; an empty config directory gives a working desktop.
   `vaht config check --print-defaults` prints the complete effective config, so the
   defaults can be read without opening the source (K3: they are written down
   only once).
4. **No paths to other config files.** File names are fixed (K3). Fluxbox's
   `session.keyFile`, `session.menuFile` and the rest are gone.
5. **A bad config is used as far as it can be, and loudly.** What cannot be
   used is left out, never the rest: see *Partly valid* under §2. `vaht config check`
   validates without running and lists every problem.
6. **vaht writes config only on SaveSettings**, through `toml_edit`, which
   keeps comments and layout (00 decision).
7. **Spelling.** Keys are `snake_case`, as is usual in TOML. Values that name
   things (actions, edges, modes) are `kebab-case` strings.

## 2. Files

Everything lives under `$XDG_CONFIG_HOME/vaht/` (normally `~/.config/vaht/`):

| File | Contains | Replaces (fluxland) |
|---|---|---|
| `settings.toml` | Behavior: focus, placement, workspaces, taskbar, menus, windows, Xwayland, session, style choice, wallpaper | `init` |
| `bindings.toml` | Key and mouse bindings, key modes | `keys` |
| `rules.toml` | Per-window rules | `apps` |
| `menus.toml` | Root menu, window menu, custom menus | `menu`, `windowmenu` |
| `outputs.toml` | Per-output settings, output profiles, profile hooks | `session.output.*` in `init`; av-output-switcher's `profiles.json` (video part), converted by hand |
| `styles/<name>.toml` | Styles; also read from `/usr/share/vaht/styles/` | `styles/*`, `overlay` |

- **The installed copies** (styles and option choices) are in
  `/usr/share/vaht/`, or in the directory the environment variable
  `VAHT_SYSTEM_DIRECTORY` names (the repository's `.cargo/config.toml` points
  it at a directory with none, so builds and tests made there do not depend on
  what is installed on the machine).
- **`overlay` disappears.** My overlay existed only to stop styles from
  setting the background. In vaht styles cannot set the wallpaper at all; it
  belongs to `settings.toml`.
- **`startup` becomes `autostart`.** It is not a setting: vaht runs the
  executable script named `autostart` in the configuration directory, once
  at start, if there is one, found as `settings.toml` is. My existing script
  is just renamed. Before it, in the session vaht runs (as the activation
  environment is), vaht runs the helpers installed that its defaults need
  (`playerctld daemon`, for the media keys; polkit-gnome's agent, which asks
  for the passwords programs need through polkit, found where Arch, Debian or
  Fedora put it, and refused, so exiting, when the session has an agent) and the notification daemon
  `[programs] notifications` names: `"auto"` (the default) is mako, if it is
  installed (when it is not, vaht logs that and goes on), `"none"` starts
  none, and a command line starts that. mako exits at once when a daemon
  owns the bus name, so it never replaces one; a person whose script starts
  another daemon sets `"none"`. The bus starts an installed daemon when the
  first notification comes whichever is chosen.
- **vaht runs from `$HOME`,** wherever it was started: it runs itself again
  there, `$PWD` naming it, so programs it starts open in the home directory
  and a relative path it is given is from there.
- **Reloading** happens automatically when a file changes (decided), and also
  on the `reload` action and on SIGHUP. Rules apply to windows opened after the
  change.
  - **No polling.** One inotify watch on the config directory and one on
    `styles/` are registered as a calloop source. vaht watches directories,
    not files, because editors save by writing a temporary file and renaming
    it, which a watch on the file would lose.
  - **Debounced.** An editor's burst of events (write, rename, chmod) settles
    into one reload after 200 ms of quiet.
  - **Partly valid.** At the start and on every reload vaht uses all of the
    configuration that is valid and says what it could not use. Each file is
    taken on its own: one that is not TOML or not valid stays what it was (the
    built-in one, at the start). `settings.toml` is taken a setting at a time:
    a setting that is not valid, a misspelled key or a value out of range, is
    left out, so it is the default, and every other setting, and every other
    file, is in effect. A style that cannot be read is the built-in style;
    `bindings.toml` and `menus.toml` that name each other's menus or key modes
    wrongly are both put back. Each thing left out is a problem. It is logged as
    an error and drawn as a red banner along the top of every output, naming the
    file, the setting, what is wrong and what vaht used instead, until the files
    are fixed; a click hides it (until the problems change). The banner is drawn
    from the built-in style, whatever style is in use, so a broken style cannot
    hide it. `vaht config files` and the Global settings window list the problems
    too. Fixing the files triggers the next load by itself. A change made from
    the Global settings window or `vaht config set` is still refused if it is
    itself what is not valid; problems the files already had do not stop it.

---

## 3. `settings.toml`

### 3.1 My `init`, converted

Only keys that differ from the default would be written. They are all shown
here so the mapping can be checked.

```toml
style = "nacitar"
dpi = 96

[focus]
model = "click"                 # click | sloppy | strict-sloppy
raise_on_click = true
auto_raise = true               # applies to sloppy focus only, as in Fluxbox
auto_raise_delay_milliseconds = 250
focus_new_windows = true
stay_on_output = false          # focusSameHead
typing_grace_milliseconds = 0             # noFocusWhileTypingDelay

[placement]
strategy = "row"                # row | column | cascade | under-pointer | center
row_direction = "left-to-right"
column_direction = "top-to-bottom"

[windows]
move = "opaque"                 # opaque | wireframe
resize = "wireframe"
resize_redraw_delay_milliseconds = 50     # opaqueResizeDelay
show_position = false
edge_snap_distance = 10         # edgeSnapThreshold
edge_resize_snap_distance = 0
snap_zones = true               # enableWindowSnapping
double_click_milliseconds = 250
tooltip_delay_milliseconds = 500

[windows.frame]
hide_outer_borders_when_maximized = true   # new: no outer lines (and square corners) while maximized

[windows.maximize]
ignore_size_increments = true   # maxIgnoreIncrement
cover_taskbar = false           # fullMaximization
allow_move = true               # maxDisableMove = false
allow_resize = true

[workspaces]
names = ["Workspace 1", "Workspace 2", "Workspace 3", "Workspace 4"]
wrap_at_edges = false           # workspacewarping (its offsets/axes keep their defaults)

[taskbar]
outputs = "primary"             # primary | all | [output matches]   (onhead 1)
alignment = "center"            # placement BottomCenter
width_percent = 100
height = "style"                # or pixels (height 0 = from the style)
reserve_space = true            # maxOver = false
layer = "dock"

[taskbar.window_list]
show = { workspace = "current" }    # a window matcher (§5); iconbar.mode (workspace)
scope = "all-outputs"               # new: all-outputs | this-output
order = "stable"                    # {static}: opening order, not focus order
entry_width = "fill"                # alignment Relative; Left: { max = iconWidth }; a length is
                                    # pixels, { percent = 20 } or { heights = 8 }
icons = true                        # usePixmap
text_padding = 10                   # iconTextPadding

[interface]
variant = "fluxbox"             # what every output shows (§10.3)

[interface_variants.fluxbox.windows]
snapping = { layout_picker = true }
[interface_variants.fluxbox.windows.frame]
handle = false                  # defaultDeco 0x3fd = everything except the handle
icon = true                     # tabs.intitlebar and tabs.usePixmap
[interface_variants.fluxbox.windows.frame.titlebar_buttons]
left = []                       # titlebar.left
right = ["shade", "minimize", "maximize", "close"]   # titlebar.right
[interface_variants.fluxbox.taskbar]
edge = "bottom"                 # placement BottomCenter
rows = "auto"                   # new: a number, or "auto" up to max_rows (00 §5)
auto_hide = false
widgets = ["workspace-previous", "workspace-name", "workspace-next", "window-list", "tray", "clock"]
clock = { format = "%k:%M" }

[taskbar.tray]
pin_left = []
pin_right = []
activation_grace_milliseconds = 500

[menus]
submenu_delay_milliseconds = 200
search = "item-start"           # off | item-start | anywhere

[wallpaper]                     # new: native (00 §4)
background = { solid = "#1a1a1a" }   # or { gradient = "vertical", from = "#203040", to = "black" }
image = "~/Pictures/wallpaper/gucken/Starry_Night_by_gucken_1920x1080.png"
fit = "fill"                    # fill | fit | center | tile | stretch
# [wallpaper.workspaces.2]      # optional: a workspace's own, complete
# image = "~/Pictures/beach.png"
# [wallpaper.outputs.DP-2]      # optional: an output's own, and
# background = { solid = "black" }
# [wallpaper.outputs.DP-2.workspaces.3]   # its own on a workspace
# image = "~/Pictures/city.png"

[xwayland]
resources = "~/.Xresources"
input_emulation = { default = "ask", allow = ["steam"], deny = [] }

[ipc]
allow_commands = true           # allowRemoteActions

[logging]
file_size_megabytes = 10               # new: vaht.log starts anew past this
files = 5                       # new: files kept, vaht.log included
# delete_after_days = 14        # new: older files unwritten that long go

```

### 3.2 What is built

`settings.toml` accepts the sections whose features exist, and refuses the
rest by name, so a setting never silently does nothing:

- A click focuses (and, with `raise_on_click`, raises) what it lands on,
  except a press with modifiers held that runs a binding: that does only what
  the binding says (`raise`, `focus`), so `Super+Right` for a menu leaves the
  window under the pointer where it is.
- `[focus]`: `model` (`click`, `sloppy`, or `strict-sloppy`: as sloppy,
  but a window takes focus only when the pointer moves into it from
  elsewhere, never one raised or moved under it, however the pointer
  moves within it after; Fluxbox's `StrictMouseFocus`, which `vaht import`
  converts), `raise_on_click`, `auto_raise`, `auto_raise_delay_milliseconds`,
  `focus_new_windows`.
- `[placement]`: every strategy and both directions. `row` and `column`
  are Fluxbox's smart and min-overlap placements, which `vaht import`
  maps to them: vaht tries only corners flush against edges, so each pair
  places alike.
- `[windows.snapping]` (fluxland's snap zones, from `enableWindowSnapping`
  and its kin): `enabled` (on by default), `zone_distance`; a window let go within it of
  the left, right or bottom edge takes that half, of a corner that quarter,
  of the top edge the whole usable area, restoring to where the move began;
  a blue preview just under the window shows where. `picker_size`, `picker_columns` and `layouts` (cells in thousandths, as
  `tile` takes them; fluxland's eight by default): dragging to the middle of
  the top edge, above where it is drawn, shows a panel of layouts
  (an interface variant's `layout_picker`, on by default, §10.3), and letting go on a cell puts the window
  there. The rest of the top edge only maximizes.
- `[windows]`: `edge_snap_distance`, `double_click_milliseconds`,
  `opaque_resize` (off by default: less work for the GPU)
  (false shows an outline of the new frame, in the style's `wireframe`,
  while resizing, and the
  window takes the size when the drag ends; from Fluxbox's
  `opaqueResize`). An interface variant (§10.3) has `focused_alpha` and
  `unfocused_alpha` (0 to 255; `set-alpha` changes one window's), and
  `windows.frame` with `titlebar_buttons` (a table of `left` and `right`, buttons `shade`, `stick`,
  `minimize`, `maximize`, `close`, `menu`; the `maximize` button is a box, and
  while its window is maximized, two boxes: a restore button, as that is what
  clicking it does; `stick` is a pinned square while the window is on every
  workspace; `menu` opens the window menu) and `handle` (the strip along the
  bottom with a grip at each end, 20 pixels wide as Fluxbox's; dragging
  it resizes the bottom edge, and a grip its corner, unless the `handle`
  and `grip-*` mouse contexts bind something). `vaht import` reads it from
  `defaultDeco`'s preset or mask. `icon` shows the window's icon left of
  its title (the one the taskbar shows); Fluxbox showed it where tabs were
  in the titlebar and showed icons (`tabs.intitlebar`, `tabs.usePixmap`).
- `[workspaces]`: `names`, at least one.
- `[session]`: `update_activation_environment` (from
  fluxland's `session.updateActivationEnvironment`): `auto` (when vaht
  runs the session from a terminal, not nested or headless), `always` or
  `never` (a change is followed while vaht runs: turned on, vaht tells the
  environment of the session at once; turned off, it forgets it). vaht then
  runs `dbus-update-activation-environment --systemd`
  with `WAYLAND_DISPLAY`, `DISPLAY` (once Xwayland is ready),
  `XDG_CURRENT_DESKTOP`, `XDG_SESSION_DESKTOP`, `XDG_SESSION_TYPE` and
  `VAHT_SOCKET`, so portals
  and other D-Bus-activated services find the session (the autostart
  programs run once it is done), and empties them when it exits. With the
  export the autostart programs wait for, it also starts
  `vaht-session.target` afresh (stopped first, in case a crashed vaht left it
  running, along with any portal started since the last session ended, whose
  failures are forgotten), and stops it before emptying:
  that target binds `graphical-session.target`, so services `PartOf` it,
  the desktop portals among them, live as long as the session instead of
  outliving the vaht they were started for (a dead screen-cast portal
  left OBS and browsers no capture sources). The target also wants the
  portal and its GTK and wlroots backends, so they run before the
  `autostart` script does and the first file chooser or screen share does
  not wait for them to start (one not installed is skipped). `install.sh`
  installs it;
  without it, vaht says so on stderr and carries on. Programs vaht starts are also told
  `QT_QPA_PLATFORM=wayland;xcb`, `SDL_VIDEODRIVER=wayland,x11` and
  `_JAVA_AWT_WM_NONREPARENTING=1`, unless vaht's own environment sets
  them.
- `[wallpaper]`: `background` (`{ solid = color }`, or `{ gradient =
  direction, from = color, to = color }`, written as a style's textures
  are; a dark gray, `#1a1a1a`, if not said), `image` (PNG, JPEG, GIF, WebP,
  BMP, TIFF, TGA, PNM, QOI or ICO, known by its contents; `~/` is the home
  directory, a relative path is from the configuration directory) and `fit`
  (`fill`, `fit`, `center`, `tile`, `stretch`). The background is painted
  for each output at its size, the image over it; it is drawn beneath
  everything, so with no image the background is the desktop, and where an
  image does not reach it shows. A wallpaper is painted once and kept,
  and the decoded image let go, so switching workspaces paints nothing again.
  Each of `[wallpaper.workspaces.N]` (a workspace's number from 1),
  `[wallpaper.outputs.CONNECTOR]` and `[wallpaper.outputs.CONNECTOR.workspaces.N]`
  has the same three keys and is complete: what it leaves out is the
  default, not the setting above it. An output may be named by its display's
  make and model instead (§10.4). The first two for an output may leave
  all three out, for an output with wallpapers only for workspaces. An output
  with wallpapers of its own shows its own, that of the workspace shown if
  it has one, else its usual one; only without either does it show those
  of every output, again the workspace's first (§10.4 says the same of
  styles). `vaht import` converts fluxland's
  `session.screen0.workspaceN.wallpaper` (N + 1 being the number) to
  `[wallpaper.workspaces.N]` with an `image`.
- `[xwayland]` `enabled` (on by default; follows a change while vaht runs):
  vaht starts Xwayland and is its window manager, and programs it starts
  find it in `DISPLAY`. Turning it off closes the X11 windows' programs'
  connections (their windows go), stops Xwayland and takes `DISPLAY` out
  of the environment and the activation environment; turning it on starts
  it again. X11 windows are windows like any other (rules match their
  class as `app_id`, `close` sends `WM_DELETE_WINDOW`, `kill` ends the
  process their `_NET_WM_PID` names); their menus and tooltips
  (override-redirect windows) show over every window. The clipboard and
  primary selection pass both ways. `vaht --no-xwayland` overrides the
  setting (tests use it). `resources` is the X resources file
  loaded into Xwayland when it starts, as xrdb does in an X session (as it
  is, without xrdb's C preprocessor), and again whenever it is edited (a
  link to a file kept elsewhere is followed):
  `~/.Xresources` by default (it need not exist), another file's path (a
  relative path is from the configuration directory), or `false` for none;
  from fluxland's `session.xwayland.resources`. X programs are told over
  XSETTINGS, where GTK takes its font settings (from the resources only those
  XSETTINGS leaves out), the desktop's settings that GTK programs on Wayland
  follow (GSettings' `org.gnome.desktop.interface`, which `gsettings` writes), as
  GNOME's settings daemon tells them, and again whenever they change:
  `gtk-theme` as `Net/ThemeName`, `icon-theme` as `Net/IconThemeName`,
  `font-name` as `Gtk/FontName`, and `font-antialiasing`, `font-rgba-order`
  and `font-hinting` as `Xft/Antialias`, `Xft/RGBA`, `Xft/Hinting` and
  `Xft/HintStyle`, defaults included, so a GTK program looks alike on X and
  on Wayland. The resources' `Xft.*` lines (`dpi`, `antialias`, `hinting`,
  `hintstyle`, `rgba`, `lcdfilter`) are told as `Xft/DPI` and the like over
  those: the resources are X programs' own, and override the desktop's
  settings for them alone. The cursor theme and size are told as
  `Gtk/CursorThemeName` and `Gtk/CursorThemeSize`. `[xwayland.input_emulation]` (fluxland's
  `session.xwayland.inputEmulation` and its `.allow` and `.deny`, which
  `vaht import` converts): X programs' XTest input (Steam Input's desktop
  controls, xdotool) reaches the session through an EIS server Xwayland
  is pointed at (`LIBEI_SOCKET`); only vaht's own Xwayland may connect.
  Each program, by the name Xwayland gives it (its command, such as
  `steam`), is let in if `allow` names it, refused if `deny` does, and
  otherwise as `default` says: `ask` (a menu asks; closing it refuses;
  "Allow" and "Deny" last until vaht exits, "Allow from now on" and "Deny
  from now on" add the program to `allow` or `deny` as `set-setting`
  does, which `save-settings` writes), `allow` or `deny`. Emulated input is
  dropped while the session is locked, and what a program holds is let go
  when it stops, leaves or the session locks. X Shape clipping is exact
  (04 §8.1), the pointer an X11 window sees stays in step while it moves
  (04 §8.2), and a window whose Motif hints ask for no decorations gets no
  frame.
- `[blur]` (new; an interface variant says whether it is `enabled`, on by default): `passes` (1 to 6, 3) and
  `spread` (1 to 10 pixels, 3). A program asking for what is behind part
  of a surface to be blurred (`ext-background-effect-v1`: foot's
  `blur=yes`, panels) has it drawn as frosted glass, with a dual Kawase
  blur: the background halved `passes` times and grown back, each step
  averaging samples `spread` pixels apart (more passes blur wider, a
  larger spread softer). Off, vaht tells programs it cannot blur, so they
  draw something else; one that bound before it was turned off learns it
  only when it binds again. Blurred again only when what is behind
  changes. On the GPU only: the headless (software) backend blurs nothing.
- `[programs]` (new): the terminal, web browser and screen locker that the
  `terminal`, `browser` and `lock` actions start, so the default keys work on
  any machine. Each is `"auto"` (the default) or a command line, run with
  `sh -c` like `exec`.
  - `terminal`: the command line `$TERMINAL` names if its program is
    installed, else `xdg-terminal-exec`, else the first installed of kitty,
    foot, alacritty and xterm.
  - `browser`: the first installed of the programs `$BROWSER` lists (colon
    separated, `%s` dropped), else the desktop's default web browser, found
    as the desktop entry `mimeapps.list` names for `x-scheme-handler/https`,
    `http` or `text/html` (the desktop is `vaht`, so `vaht-mimeapps.list`
    comes first), run as its `Exec` line says without the field codes
    (`%u`), else the first installed of brave, google-chrome-stable,
    chromium and firefox. An entry that needs a terminal is skipped.
  - `screen_locker`: the first installed of swaylock, gtklock, hyprlock and
    waylock.
  - `notifications`: the notification daemon vaht starts with the session
    (see `autostart`): `"auto"`, `"none"` or a command line. `vaht doctor`
    reports it, and notes another daemon installed beside mako.
  - With none found, the action logs a warning, and a notification says
    which key of `[programs]` to set. Each start is logged with how the
    program was found, and `vaht doctor` reports, for the terminal, the
    browser and the screen locker, what each finds and how, and how to name
    another. A program started this way is given an activation token, as
    `exec` gives one, so a running instance may bring its window forward.
- `[lock]` (new): what happens while the session is locked, with any
  locker (they all use `ext-session-lock`).
  - `screens_off` (on) and `screens_off_after_seconds` (1 to 3600, 60):
    the screens go to sleep once nobody has used the locked session for
    the wait, counted from the last input, as `wlopm --off` puts them. The
    outputs stay connected, so no profile changes and nothing is
    rearranged; any input wakes them and the wait starts again. Programs on
    a sleeping screen are not told to draw. A program blocking idle (a video
    playing) does not keep locked screens awake: nobody sees it. An
    unlocked session never sleeps by itself (`swayidle` can add that).
  - `swallow_waking_input` (on): the key press or click that wakes the
    screens, and its release, do only that; the lock screen does not get
    them, so no stray character lands in the password. Off, they reach it.
  - `hold_outputs` (on): an output switched off at its button looks to vaht
    the same as one unplugged, and would make vaht light another (a laptop's
    screen beside a television switched off for the night). While locked,
    such a change is held: an output gone is dropped, one connected stays
    off, and nothing else lights. At the first input, or the unlock, the
    outputs are set up as usual, at least one on, to unlock on. Off, they
    are set up at once.
- `[logging]`: `file_size_megabytes` (1 to 1024) and `files` (1 to 100), the
  log file's limits (03 §4.3): `vaht.log` starts anew at each start and
  once it passes the size, the files before it kept as `vaht.log.1` (the
  newest), `.2`, …, so the logs take at most the size times the count.
  Read before anything is logged, so the first file obeys them, and
  followed as they change (a reload, `set-setting`); a lowered count
  clears the extra files at the next rotation. `delete_after_days` (1 to
  3650; unset, files are kept until rotation drops them) deletes older
  files not written for that many days, at start, at each rotation and
  hourly; `vaht.log` itself is never deleted. There is no rotation by
  time: a session's log stays one file, which is what is wanted after a
  crash.
- `[keyboard]`: `repeat_delay_milliseconds` (default 600) and `repeat_rate` (default 25 a
  second), how a held key repeats. Clients repeat a held key by their own
  clocks until they see it released, so a delay shorter than a moment vaht or
  the client is held up (a game exiting holds the GPU driver's lock for a
  third of a second) repeats keys that were only tapped; the delay is also
  the one repeating key bindings wait. Applied as settings reload.
- `[input]` (fluxland's `session.input.*`, which `vaht import` converts):
  libinput settings for pointing devices, in four scopes, the more specific
  winning: `[input.all]`, `[input.touchpad]` or `[input.pointer]` (mice,
  trackballs), and `[input.device."<name>"]` (by libinput's name for the
  device, or fluxland's form of it with each character but letters and
  digits made `_`). Settings: `tap`, `tap_drag`, `tap_drag_lock`,
  `tap_button_map` (`lrm`, `lmr`), `natural_scroll`, `left_handed`,
  `disable_while_typing`, `middle_emulation`, `accel_profile` (`flat`,
  `adaptive`), `accel_speed` (-1 to 1), `scroll_method` (`none`,
  `two-finger`, `edge`, `button`), `scroll_button`, `click_method`
  (`button-areas`, `click-finger`) and `send_events` (`enabled`,
  `disabled`, `disabled-on-external-mouse`). A setting set nowhere keeps
  libinput's default, and one taken out is undone on reload. They apply
  on the DRM backend; a nested vaht's input is the host's.
- `style`: the name of a style in `styles/` (§10); without it, the built-in
  style.
- `[taskbar]`: `enabled`, `output` (the name of the output it shows on,
  such as `HDMI-A-1`; the primary output without one, or while that one
  is not there), `on_every_output` (on by default: every output has a
  taskbar, the one on `output` being the main one, the only one with the
  tray, as a desktop has one; each keeps its own output's room and
  auto-hides at its own edge), `windows` (`own-output`, the default:
  each taskbar lists only the windows whose middle is on its output; or
  `all`), `edge` (`top` or `bottom`), `width_percent`
  (1 to 100), `rows` (new: a number of rows, each as tall as the style's
  taskbar; or `"auto"`, the default: one, and another whenever the window
  list reaches its `row_limit`, up to `max_rows` (2 by default). `row_limit` is one of
  four ways to say when: entries narrower than a percent of the output's
  width (`{ percent = 9 }`, the default, so it suits a laptop's screen and
  a television alike), entries narrower than a number of pixels
  (`row_limit = 100`), entries narrower than a number of taskbar heights
  (`{ heights = 6 }`, following the style's size), or more windows in a row
  than a number (`{ windows = 8 }`); the taskbar uses the fewest rows that
  stay within it.
  The window list's entries fill the rows in order, each as wide as the rest; the tray wraps
  across the rows but never adds one; the arrows stay a row wide; the clock
  and workspace name span the rows. Windows keep off every row, and
  maximized ones resize as an `"auto"` taskbar grows or shrinks) and
  `align` (`left`, `center`, `right`; from `placement`'s
  second half), `auto_hide_delay_milliseconds` (with an interface variant's
  `auto_hide` it is hidden until the
  pointer touches the edge, and hidden again that long after it leaves; it then
  reserves nothing, and its clock rests while hidden),
  `reserve_space`, `[taskbar.tray] activation_grace_milliseconds` (from fluxland's
  `systray.activationGrace`: for that long after a click on a tray item,
  its program may bring its windows forward without a token, as its menu
  often cannot pass one; known by the process the bus reports),
  `[notifications] activation_grace_milliseconds` (500; the same after a click
  on a notification, for one window, as not every daemon passes a token; a
  token the daemon makes from the click is honored without it),
  `[outputs_picture] outline_selected` (whether the Output settings window's
  picture has a line around the selected output),
  `[taskbar.tooltips]` `enabled` and `delay_milliseconds` (from
  `tooltipDelay`;
  resting the pointer on an entry whose title does not fit shows the whole
  title, and on a tray item its tooltip, in the style's `tooltip`),
  `widgets` (`workspace-previous`, `workspace-name`, `workspace-next`,
  `window-previous`, `window-list`, `window-next`, `tray`, `clock`; the
  window arrows, Fluxbox's `prevwindow` and `nextwindow`, focus the window
  before or after in the window list's order, among the windows it shows;
  Fluxbox puts them where `toolbar.tools` lists them, and the interface menu
  puts them either side of the window list; and `button:<name>`, a button of
  your own, Fluxbox's `button.<name>` tool),
  `[taskbar.buttons.<name>]` with `label`, `icon` (as a menu item's) or both,
  an icon before the label, and `clicks`, what each mouse button (`Left`,
  `Middle`, `Right`, `Back`, `Forward`, `ScrollUp`, `ScrollDown`) runs: an
  action or a list of them. A menu a click opens starts at the button, against
  the taskbar, and a second click closes it; the button is drawn pressed
  for as long as its menu is up (Fluxbox lets go as soon as the click ends).
  A listed button that is not
  described, or shows nothing, is left out and reported. The Output Settings
  window's Interface tab has a Taskbar buttons block under the taskbar's
  settings that adds, changes and removes them: a name, label, icon, a command
  for each click (a menu picked from those vaht has, or any other command, as
  the Bindings window takes it) and whether the variant being edited lists it; one
  edit makes them all or none, and renaming or removing a button does so in
  the list of every variant that has it. A button is the same on every output:
  `taskbar.buttons` is no part of an interface variant. Which widgets there are,
  the `edge`, `rows` and the `clock`'s `format` are an interface variant's (§10.3),
  `[taskbar.window_list]` with `show` (a matcher),
  `entry_width` (`"fill"`, sharing the whole list, or `{ max = <length> }`, from
  `iconbar.alignment` and `iconWidth`; a length is a number of pixels, which
  is what an import writes, `{ percent = 20 }` of the output's width, or
  `{ heights = 8 }` taskbar heights, so a size need not be tied to one
  screen) and `icons` (each entry's icon: the one the
  window names or draws over xdg-toplevel-icon (a drawn one is read back
  through the renderer, with no `unsafe`), or, for an X11 window, its
  `_NET_WM_ICON` or else the icon bitmap in its `WM_HINTS` (what xterm sets);
  else its application's, from its desktop entry (found by file name,
  `StartupWMClass`, the program `Exec` runs, or `Name`, in the entries of every
  data directory, Flatpak's and Snap's too) and that entry's `Icon`, looked up
  in the icon theme the desktop's settings name (`icon-theme` of
  `org.gnome.desktop.interface`, followed as it changes; else
  `gtk-icon-theme-name` in GTK's `settings.ini`), the themes it inherits, `hicolor`,
  and every other installed theme (by each theme's `index.theme`), and then in
  `pixmaps`: PNG, SVG, XPM and the other common picture formats; among entries
  that match, one that runs its program with nothing but field codes (`%U`)
  comes before one that runs it with arguments, as a browser's web apps do.
  What is found, and what is not, is remembered until a reload, and until
  half a second after a `.desktop` file is written, moved, created or deleted
  in an `applications` directory of any data directory (or one in it), so an
  installed program or an edited entry shows without a reload; vaht watches
  those directories, and one that appears later. A picture changed on its own
  shows after a reload; from
  `iconbar.usePixmap`), `[taskbar.tray]` with `pin_left` and `pin_right`
  (item ids, from `systray.pinLeft` and `systray.pinRight`). The clock's
  `format` is checked when read. The tray hosts
  StatusNotifierItems: it serves the watcher on the session bus, or hosts
  for another program's; it learns of items and their changes only from
  the bus's signals; a left, middle or right click asks the item to
  activate, act otherwise or show its menu, and the wheel scrolls it. A
  menu the item serves over dbusmenu is shown with vaht's menus, told it
  opens (`AboutToShow`) and told what is chosen: on a right click, and on
  a left click when the item is only a menu (`ItemIsMenu`) or has no action
  of its own (its `Activate` fails), as fluxland did; an item without one is
  asked to show its own. The taskbar spans the output; clicking an arrow shows the
  workspace before or after, clicking an entry brings its window forward
  or, if it has focus, minimizes it, and the `taskbar` and
  `window-list-entry` mouse bindings take every other press. A fullscreen
  window covers it.

A window is placed when its client first commits a size, so the smart
strategies know how large it is.

### 3.3 Settings dropped in conversion

| fluxland key | Why |
|---|---|
| `tabs.*`, `tab.*`, `tabFocusModel`, `tabsAttachArea`, `tabPadding` | Tabs removed |
| `slit.*`, `slitlistFile` | Slit removed |
| `*.alpha: 255` (window, menu, toolbar, slit) | Fully opaque is the default. Other values are kept and moved to the style, since opacity is appearance |
| `colorsPerChannel`, `cacheMax`, `cacheLife`, `configVersion`, `forcePseudoTransparency` | Have no effect on Wayland, or are already ignored by fluxland |
| `ignoreBorder` | The border is always part of the frame's move handle |
| `appsFile`, `keyFile`, `menuFile`, `windowMenu`, `styleFile`, `styleOverlay`, `slitlistFile` | Fixed file names (§1.4) |
| `toolbar.autoRaise`, `slit.autoRaise` | They raise a dock-layer panel that is already above windows |

---

## 4. Commands (shared by bindings, menus and IPC)

A command is written in one of three forms:

1. **An action**, as a string or as a table (both accepted, decided):

   | String | Table |
   |---|---|
   | `"close"` | `{ close = {} }` |
   | `"exec kitty"` | `{ exec = "kitty" }` |
   | `"workspace 3"` | `{ workspace = 3 }` |
   | `"snap-step left"` | `{ snap-step = "left" }` |
   | `"start-resizing nearest-corner"` | `{ start-resizing = "nearest-corner" }` |
   | `"set-setting taskbar.enabled true"` | `{ set-setting = { key = "taskbar.enabled", value = true } }` |

   - **One parser for both.** Each `Action` variant's serde form is the table;
     the string form is split into a name and its arguments and fed through
     the same typed parsing, so the two cannot disagree. A test round-trips
     every action through both forms.
   - **Writing.** Wherever vaht writes config (`vaht import`, SaveSettings),
     it uses the string form, so generated files look alike (P8).
   - **Reserved keys.** The structured forms below (`toggle`, `if`,
     `for_each`, `delay_milliseconds`, `repeat`, `action`) are never action names, so a
     table is never ambiguous.
2. **An array**, meaning a sequence (MacroCmd): `["raise", "focus", "start-moving"]`.
3. **A table**, for the structured forms:

   | Table | Meaning (Fluxbox) |
   |---|---|
   | `{ toggle = [cmd, cmd, ...] }` | ToggleCmd |
   | `{ if = condition, then = cmd, else = cmd }` | If / Cond |
   | `{ for_each = matcher, do = cmd }` | ForEach / Map |
   | `{ delay_milliseconds = 300, do = cmd }` | Delay |
   | `{ repeat = cmd, rate = 20 }` | Repeat (rate per second, optional) |
   | `{ action = "next-window", windows = matcher, order = "opening" }` | Action plus a window matcher argument; `order` is `focus` (the default: most recently focused first) or `opening` (the order windows opened in, as the taskbar lists them: Fluxbox's `{static}`) |

   A **condition** is a window matcher (§5), or `{ all = [..] }`,
   `{ any = [..] }`, or `{ not = .. }`.

**Action names (abridged).** All tab actions and Fluxbox aliases are gone.
`exec` is the only way to run a program.

| Area | Actions |
|---|---|
| Programs and session | `terminal`, `browser`, `lock` (start the program `[programs]` names or vaht finds; vaht also runs `lock` when logind asks to lock the session, as `loginctl lock-session` and idle managers do, unless it is locked already), `exec <command line>`, `focus-or-exec <app id> <command line>` (brings the topmost window with that application id forward, as the taskbar does, or runs the command if there is none; done again while that window has the focus, it goes on to the program's next; the id is compared without regard to case), `reload`, `exit`, `set-environment NAME value`, `set-setting key value`, `unset-setting key`, `save-settings` |
| Window state | `close`, `kill`, `minimize [on\|off]` (`off` puts the window back), `maximize [horizontal\|vertical] [on\|off]`, `fullscreen [on\|off]`, `shade [on\|off]`, `stick [on\|off]` (each toggles without `on` or `off`, as the next two do), `pseudo-transparent [on\|off]` (showing only the wallpaper through the window's clear parts, as the rule of that name does), `blur [on\|off]` (whether what is behind the window is blurred where its program asks, as the rule of that name does; the window menu has it as a checkbox), `raise`, `lower`, `set-layer <layer>`, `set-alpha <n>`, `toggle-frame`, `set-title [title]`, `set-title-dialog`, `mark-window <key>`, `go-to-marked-window <key>`, `focus-attention` (brings forward the window that last asked for attention) |
| Window placement | `move <dx> <dy>`, `move-to <x> <y>`, `resize <dw> <dh>`, `resize-to <w> <h>`, `snap-step <direction>`, `tile <cell>`, `send-to-output next\|previous\|<n>\|<connector>`, `arrange <style>` |
| Grabs | `start-moving`, `start-resizing [nearest-corner\|<corner>]` |
| Focus | `focus` (a window in sight), `activate` (brings the window into sight, above the others, and focuses it), `next-window`, `previous-window`, `focus-direction <direction>`, `show-desktop` (minimizes the windows shown; again, restores those it minimized and the focus, unless a window there has had focus since) |
| Workspaces | `workspace <n\|next\|previous\|last\|name>`, `send-to-workspace <target>`, `take-to-workspace <target>`, `add-workspace`, `remove-last-workspace`, `rename-workspace` |
| Keys | `key-mode <name> [<end chord>]` |
| Menus and dialogs | `root-menu`, `window-menu`, `workspace-menu`, `window-list-menu`, `custom-menu <name>`, `hide-menus`, `run-dialog`, `command-dialog`, `global-settings`, `output-settings`, `bindings-settings`, `menu-settings`, `rule-settings`, `add-window-rule` |
| Taskbar | `activate-window-list-entry <n>`, `activate-tray-item <n>`, `tray-item-menu <n>`, `toggle-taskbar`, `taskbar-to-output <target>`, `click-button <name> [<mouse button>]` |
| Outputs | `apply-profile <name>`, `save-profile <name>`, `output-settings` (the Output settings window), `cycle-profile`, `cycle-primary-output` |
| Screenshots | `screenshot [all\|output\|window\|framed-window] [<directory>]`: saves, in sRGB, every output that is on as one image laid out as the outputs are arranged (`all`, the default; each output turned upright, all drawn at the largest scale among them, what no output covers transparent), the output the pointer is on (`output`), the focused window's content alone (`window`), or the focused window as it looks with its frame (`framed-window`, nothing over or under it); as `vaht-YYYY-MM-DD-HHMMSS.png` in the directory, which is made if needed (the directory given; else `[screenshots] directory` of `settings.toml`; else `Screenshots` in the pictures directory, `XDG_PICTURES_DIR` from the environment or `user-dirs.dirs`, else `~/Pictures`); never replaces a file; the pointer is not drawn; a notification says where it went (the user's notification daemon shows it, `org.freedesktop.Notifications`, as it does vaht's brightness level; without one vaht draws it itself). Bound to `Print` (all) and `Alt+Print` (framed window) by default. Regions are for `grim` and `slurp`, which work through `wlr-screencopy` |
| Brightness | `brightness up [<percent>]`, `brightness down [<percent>]`, `brightness set <percent>` (the laptop screen; steps of 5% by default; percents are of how bright it looks, not of the raw level; a notification shows the result, for `[notifications] brightness_seconds` (2); the Global settings window has a slider for it, which changes it at once and is no setting, and `vaht subscribe brightness` tells of each change; `XF86MonBrightnessUp` and `Down` are bound to `up` and `down` by default; logind writes the level, so no root or udev rule is needed) |
| Screens | `screens-off`: puts every screen to sleep now, as `wlopm --off` does (still connected, nothing rearranged); any input wakes them. Unbound by default |
| Style | `set-style <name>`, or for particular outputs and workspaces `set-style [--output <connector>]... [--connector <connector>]... [--workspace <number>]... [--style-variant <variant>] <name>`; a variant's name with spaces in quotation marks (`set-style --style-variant "red tint" default`), and `--match-wider` in place of the name to have none of their own (§10.4) |

The complete table is generated from the `Action` enum's documentation, so it
cannot drift (D1).

---

## 5. Window matchers

These are used by rules, conditions, `for_each`, `next-window` and the window
list:

```toml
{ app_id = "kitty" }                              # exact: Wayland app_id, or X11 WM_CLASS class
{ app_id = "steam", title = { regex = "^Steam$" } }
{ instance = "Navigator", role = "browser" }      # X11 instance and role; also tag, layer, output
{ workspace = "current" }                         # or a number; output = "current" | name
{ minimized = false, hidden_from_window_list = false }
{ not = { app_id = "kitty" } }
```

- Plain strings match exactly. `{ regex = "..." }` is an anchored regex,
  compiled once at load. Fluxbox patterns were always regexes, which made
  `firefox.desktop` match `firefox_desktop`.
- All keys must match, so a matcher with several keys means "and".
- The `{N}` count from Fluxbox patterns is dropped; nothing in my setup uses
  it.
- `vaht import` turns a bare Fluxbox pattern (`(xterm)`), which Fluxbox
  matches against the `name` property, and `(name=...)` into an `app_id`
  regex matched in any letter case (`(?i)^(?:xterm)$`): WM_CLASS's instance
  is most often its class in other letters, and vaht keeps only the class.
- Built so far: `app_id`, `title`, `tag` (the program's name for which of its
  windows it is, xdg-toplevel-tag), `workspace`, `focused`, `minimized`, `sticky`,
  `wants_attention`,
  `transient` (whether it is a dialog of another window),
  `hidden_from_window_list` and `not`. The X11 keys, `layer` and `output`
  come with the features they describe.

---

## 6. `bindings.toml`

My `keys`, converted (repetitive lines shortened):

```toml
# Keys: modifiers Super, Alt, Ctrl, Shift joined by "+", then an xkb key name.
# A chain is several chords separated by spaces: "Super+A Super+B".
# "AnyModifiers+" lets other modifiers be held too. "|" lists several
# triggers for one command: "XF86AudioPlay | Super+P".
[keys]
"Alt+Tab"         = { action = "next-window",     windows = { workspace = "current" } }
"Alt+Shift+Tab"   = { action = "previous-window", windows = { workspace = "current" } }
"Super+R"         = "run-dialog"
"Super+D"         = "show-desktop"
"Super+T"         = "exec kitty"
"Super+B"         = "exec brave"
"Super+S"         = "exec spotify-launcher"
"Super+L"         = "exec xlock -mode noof -delay 7500"
"Super+minus"     = "cycle-profile"           # was av-output-switcher --cycle-profile
"Super+backslash" = "cycle-primary-output"    # was --cycle-primary
"Super+apostrophe" = "exec vaht-audio cycle" # the applied profile's audio sinks

"XF86AudioRaiseVolume"     = { repeat = "exec amixer sset Master 2%+" }
"XF86AudioLowerVolume"     = { repeat = "exec amixer sset Master 2%-" }
"XF86AudioMute"            = "exec amixer sset Master toggle"
"Alt+XF86AudioRaiseVolume" = { repeat = "exec mpris-control volume 0.02+" }
"Alt+XF86AudioLowerVolume" = { repeat = "exec mpris-control volume 0.02-" }
"Alt+XF86AudioPrev"        = { repeat = "exec mpris-control position 5-" }
"Alt+XF86AudioNext"        = { repeat = "exec mpris-control position 5+" }
"XF86AudioNext" = "exec mpris-control next"
"XF86AudioPlay" = "exec mpris-control play-pause"
"XF86AudioPrev" = "exec mpris-control previous"
"XF86AudioStop" = "exec mpris-control stop"

"Alt+F4"    = "close"
"Alt+F5"    = "kill"
"Alt+F9"    = "minimize"
"Alt+F10"   = "maximize"
"Alt+F11"   = "fullscreen"
"Alt+space" = "window-menu"

"Ctrl+Alt+Left"     = "workspace previous"
"Ctrl+Alt+Right"    = "workspace next"
"Super+Prior"       = "workspace previous"
"Super+Next"        = "workspace next"
"Super+Shift+Prior" = "take-to-workspace previous"
"Super+Shift+Next"  = "take-to-workspace next"
"Ctrl+Super+Left"   = "take-to-workspace previous"
"Ctrl+Super+Right"  = "take-to-workspace next"
"Super+Left"  = "snap-step left"
"Super+Right" = "snap-step right"
"Super+Up"    = "snap-step up"
"Super+Down"  = "snap-step down"
"Super+F1"       = "workspace 1"            # ... through F12
"Super+Shift+F1" = "send-to-workspace 1"    # ... through F12
"Ctrl+Super+F1"  = "take-to-workspace 1"    # ... through F12

# Key modes: [key_modes.<name>] holds the only keys bound after
# "key-mode <name>", until Escape (or the end chord "key-mode <name> <chord>"
# gives), unbound in the mode, goes back to [keys]. For example:
#   "Super+M" = "key-mode moving"
#   [key_modes.moving]
#   "Left" = "move -10 0"
# A mode shows a popup of its keys while it is on. To change it:
#   [key_mode_popups.moving]
#   title = "Move window"
#   show = "while-on"          # or "on-entry" (a few seconds), or "never"
#   labels = { Left = "Nudge left" }

# Mouse: [mouse.<context>]. Contexts: desktop, taskbar, window-list-entry,
# titlebar, window (anywhere on a window, normally with a modifier), border,
# grip-left, grip-right, handle.
# Events: Left, Middle, Right, ScrollUp, ScrollDown, Back, Forward; prefix
# "Double+" for a double click, "Drag+" for a drag that starts with that
# button (Fluxbox's MoveN).
[mouse.desktop]
"Left"       = "hide-menus"
"Middle"     = "workspace-menu"
"Right"      = "root-menu"
"Super+Right" = "root-menu"

[mouse.window]
"Alt+Left"   = ["raise", "focus", "start-moving"]
"Alt+Right"  = ["raise", "focus", "start-resizing nearest-corner"]
"Alt+Middle" = "lower"
"Super+Right" = "root-menu"

[mouse.grip-left]
"Drag+Left" = "start-resizing bottom-left"

[mouse.grip-right]
"Drag+Left" = "start-resizing bottom-right"

[mouse.titlebar]
"Double+Left" = "maximize"
"Left"        = ["raise", "focus"]
"Drag+Left"   = "start-moving"
"Middle"      = "lower"
"Right"       = "window-menu"

# Switches (fluxland's session.switch.*, which vaht import moves here):
# lid-close, lid-open, tablet-mode-on, tablet-mode-off.
[switches]
lid-close = "exec swaylock"

# A modifier (Super, Alt, Ctrl or Shift, either key of the pair) pressed and
# let go on its own, as the Windows key opens the start menu. This is vaht's
# own binding: the root menu at the "root-menu" taskbar button if one is
# shown, else at the pointer.
[modifiers]
Super = "click-button root-menu"
```

**How bindings behave (as built).**
- `bindings.toml` replaces the built-in bindings as a whole, as Fluxbox's
  `keys` file does. `vaht config check --print-defaults` prints the built-in file to
  start from.
- A binding needs exactly the modifiers it names held, so `XF86AudioPlay`
  does nothing while Shift is. Marked `AnyModifiers+`
  (`"AnyModifiers+XF86AudioPlay"`, `"AnyModifiers+Super+Drag+Left"`) it needs
  those it names and takes any others too. An unmarked binding of exactly
  what is held wins; else, of the marked ones, the one naming most. Two
  naming as many (`AnyModifiers+Ctrl+X` and `AnyModifiers+Shift+X`, both
  held) run neither: the press is taken and a notification names them. The mouse's
  contexts come first, then these rules within each; each chord of a chain
  follows them. One chord cannot be bound both marked and not in one table.
  A key mode's end chord is exact.
- One binding may list several triggers for its command, separated by `|`
  (`"XF86AudioPlay | Super+P"`; the `|` key itself is `bar`): keys and
  chains in `[keys]` and key modes, mouse triggers in `[mouse.*]`, not
  switches. They are one command, so a `toggle` takes its turns across all
  of them. A trigger listed twice, here or in another binding, is refused.
  This also settles a tie:
  `"AnyModifiers+Ctrl+X | Ctrl+Shift+X" = "exec one"`.
- A bound key press, and its release, never reach the focused window.
- A bound button press never reaches the window either: vaht holds the
  pointer until the button is released. A `Drag+` binding runs once the
  pointer has moved 3 pixels.
- `Double+` takes the place of the plain binding on the second press within
  250 ms. With no `Double+` binding, the plain one runs on both presses.
- `repeat` runs its command on the press, then again after the keyboard's
  repeat delay at its own rate, until any key is pressed or that key is
  released. Mouse bindings cannot repeat.
- A `[switches]` binding runs, for the focused window, when a laptop's lid
  or a convertible's tablet mode flips (on the DRM backend, which hears
  switches from libinput).
- A `[modifiers]` binding runs, for the focused window, when its modifier
  is let go after being pressed on its own: a modifier cannot be told from
  one about to be used with another key until it is let go, so it is on the
  release. Any other key, a mouse button, the wheel or a touch while it is
  down makes it a modifier of that, and nothing runs; holding it a long
  time is still a tap. The key is one bare modifier, `Super`, `Alt`, `Ctrl`
  or `Shift` (either key of the pair), never a chord, and the binding is
  the default key mode's alone. It runs through a menu being open, so the
  tap that opened the root menu closes it again, and not while a window
  takes every shortcut or the session is locked. With `Super = "root-menu"`
  the menu opens at the pointer; with `click-button root-menu` (vaht's
  default) at the taskbar button if one is shown.
- The titlebar is the strip from the line above it to the line under it,
  the lines at its sides between them included: a press anywhere on it is
  in the `titlebar` context, and the buttons reach its edge pixels, so a
  window at the top of the screen can be double clicked, or its close button
  pressed, on the screen's very top row. The `border` context is the lines
  below that, at the sides and bottom.
- Built into the frame, not bindings: titlebar buttons (pressed without
  modifiers), and, for a button the part has no binding for, dragging a
  border moves the window, as Fluxbox's does (`ignoreBorder` off), and
  dragging the handle or a grip resizes it. A `[mouse.border]` binding of
  `start-resizing nearest-corner` makes borders resize.
- Every action of §4 is built. The structured forms: a `toggle` runs its
  commands in turn, one per run (a reload starts it over); `if` asks its
  condition of the window the command is about (none never matches);
  `for_each` runs its command on each placed window matching, as the
  command's window; and `delay_milliseconds` runs its command that long later, put
  off again if run again first.
- `activate-window-list-entry <n>` does what clicking the taskbar's `n`th
  window list entry from the left does: it activates the window, or
  minimizes it if it has focus. `activate-tray-item <n>` and
  `tray-item-menu <n>` ask the `n`th tray item for its main action or its
  menu, as a left or right click does. `taskbar-to-output
  next|previous|<head>|<connector>` shows the taskbar on another output,
  heads counted as `send-to-output` counts them; it is a change of
  `taskbar.output` in place, as `set-setting` makes, which `save-settings`
  writes. `click-button <name> [<mouse button>]` clicks the taskbar button
  `[taskbar.buttons.<name>]` describes, with the left mouse button unless
  one is given, as the pointer would: a menu it opens starts at the button,
  which is drawn pressed while the menu is up. The button is looked for on
  the taskbar of the output the pointer is on, then on any; where none shows
  it the click runs all the same and a menu opens at the pointer. A button's
  own clicks cannot run it. vaht describes one button itself,
  `root-menu`, the text `vaht` that opens the root menu, so
  `click-button root-menu` always works; a `[taskbar.buttons.root-menu]` in
  `settings.toml` replaces it whole (text, an icon or both, and its clicks),
  and it is on a taskbar only where `button:root-menu` is among the widgets.
- A chain (`"Super+X Super+T"`) runs once its chords are pressed in turn,
  each within 5 seconds of the last, as Fluxbox waits. Escape gives up on
  a chain, as does a chord it does not go on with, which then reaches the
  focused window as an unbound key does; modifiers pressed for the next
  chord do neither. A chain's beginning cannot be bound too, and a chain
  cannot repeat. A key mode's bindings, in `[key_modes.<name>]`, are the
  only ones bound while it lasts; keys it leaves unbound reach the
  window. `key-mode default` goes back to `[keys]`, as does the end
  chord, and a reload that drops the mode. `vaht config check` rejects a
  `key-mode` naming a mode the file does not have.
- A key mode shows a popup on the output with the pointer, low and
  centered, in the style's menu look: a title bar (`menu.title`), then
  light keycaps for each key with what it does beside them (`menu.frame`),
  a rule, and the key that ends the mode with "to finish" ("to cancel" if the mode's keys end it themselves). The four arrow
  keys bound to one action are an inverted T of caps; a mode of one
  action has its title say it. A mode that binds nothing says "Keys go
  straight to the program" and the key that turns shortcuts back on.
  `[key_mode_popups.<mode>]` changes it: `title` (the
  action's phrase or the mode's name if absent), `show` (`while-on`, the
  default; `on-entry`, which shows it 3 seconds and again whenever a key
  that only `[keys]` binds is pressed, and is the default of a mode that
  binds nothing; or `never`) and `labels`, a table of a bound key to what
  it does in words (an action's own phrase, or for `exec` the program's
  name, if absent). `vaht config check` rejects a popup of a mode the
  file does not have and a label of a key the mode does not bind. The Bindings window edits all of
  this: a title and a choice of when to show under each mode, and a popup
  label in the editor of each key. "Add from a
  template…" on its Key modes tab adds a ready-made key mode in one step:
  Move window, Resize window, Power, Launcher, Screenshot, Volume and
  brightness, or Passthrough (every shortcut off until the same key). The
  window shows its keys, commands and popup labels to change before adding,
  with a key to start it; a name that is taken gets `-2`.
- `focus-direction <left|right|up|down>` focuses and raises the nearest
  shown window whose middle lies that way, within 45 degrees, from the
  focused one's (Fluxbox's `FocusLeft` and its kin). `mark-window <key>`
  marks the window with a word, one window per key, and
  `go-to-marked-window <key>` brings it forward. `send-to-output
  next|previous|<head>|<connector>` moves the window to another output, by connector or as heads
  numbered from 1 left to right then top to bottom: a floating window to
  the same place in proportion, a maximized or tiled one filling its part
  there (Fluxbox's `SendToNextHead`, `SendToPrevHead`, `SetHead`).
  `toggle-frame` shows the window without its frame, its content staying
  where it is, or with it again (Fluxbox's `ToggleDecor`).
  `toggle-taskbar` turns the taskbar off, giving back the room it
  reserved and resting its clock, or on again (Fluxbox's
  `ToggleToolbarHidden`). `rename-workspace <name>` names the workspace
  shown, until the settings are read again (Fluxbox's
  `SetWorkspaceName`). `arrange grid|columns|rows` tiles the windows shown
  on the window's output, in the order they opened: a grid with the last
  row sharing its width, side by side, or one above another (Fluxbox's
  `ArrangeWindows`, `ArrangeWindowsVertical`, `ArrangeWindowsHorizontal`);
  each can be restored as any tiled window can.
- `set-setting <key> <value>` changes a setting of `settings.toml` in
  place: the key is dotted (`taskbar.enabled`, `input.device."My
  Mouse".accel_speed`), the value TOML (`true`, `300`, `"sloppy"`) or a
  bare word taken as a string. `vaht config check` refuses a key or value
  `settings.toml` could not hold, and a change that leaves the whole
  configuration invalid (a style that is not there) is not made. As with
  `set-style`, which is `set-setting style <name>`, the change outlasts
  reloads until the file says otherwise at that key, and `save-settings`
  writes every change into `settings.toml`, keeping the rest of the file.
  A change back to what the file says, or (for a key the file leaves out)
  to what vaht has built in, is no change: nothing is left to save. So is
  a change of what the output profile in use carries back to what it says,
  or (for a key it leaves out) to what vaht has built in.
  `reapply-rules` gives the windows open the traits `rules.toml` now says
  (frame, layer, stickiness, opacity, pseudo-transparency, exemptions,
  focus stealing); where a window goes and how large it is are only for a
  window opening. `restart` and `reload-style` are refused with a pointer to `reload`,
  which reads every file, the style too; a Wayland compositor cannot
  restart without closing every window.
- `tile` takes a cell in thousandths of the usable area:
  `tile <x> <y> <width> <height>`, the left half being `tile 0 0 500 1000`.
- `next-window` and `previous-window` walk windows in the order they last
  had focus. The walk lasts while modifiers are held, and when they are
  let go the window reached becomes the most recent. Minimized windows
  count only if the matcher says `minimized = true` or `"any"`, and
  reaching one restores it. A window on another workspace shows that
  workspace.
- `snap-step` follows my fluxland ladder. A step down that minimizes can be
  undone by a step up while the modifiers are still held.
  A left or right step on a window already snapped that way goes on to the
  output beside it in that direction (the nearest sharing some height),
  onto the opposite half in the same row; past the last output it wraps to
  the first, as Windows does. The area it returns to when floating again
  goes along, as far into the new output as it was into the old.

Dropped in conversion, and reported by `vaht import`:
- `Mod4 Tab`, `Mod4 Shift Tab`, `Mod4 1`–`9`, `OnTitlebar Control Mouse1 :StartTabbing` (tabs removed);
- the `ActivateTab` part of the titlebar click.

Key names are xkb keysym names. Both `Super` and `Mod4` are accepted when
parsing, but `vaht` itself always writes `Super`.

---

## 7. `rules.toml`

An X program says what kind of window it opens (`_NET_WM_WINDOW_TYPE`), and
that gives it a start the rules change: a splash screen is frameless, on top,
in the middle of its output and on no list; a notification is the same but
where vaht places it, and takes no focus; a utility or toolbar window is off
the taskbar; a dock or desktop window is frameless, on every workspace, in
its own layer, on no list, and takes no focus. A window asking to skip the
taskbar (`_NET_WM_STATE_SKIP_TASKBAR`) is on no list.

```toml
# Only kitty shows the wallpaper through its translucency
[[rule]]
match = { app_id = "kitty" }
pseudo_transparent = true

# Steam's tray icon cannot pass a focus token; let its windows take focus
[[rule]]
match = { app_id = "steam" }
focus_stealing = "allow"        # FocusProtection {Gain}; also "deny", "default"
```

- vaht's own dialogs have the application ids `vaht-run`, `vaht-command`
  and `vaht-title` (set window title). They open in the middle of the output the pointer is on without
  any rule; a rule with a `position` (or an `output`) places one elsewhere.
  `vaht import` turns a rule for `fluxland-run` or `fbrun` into one for
  `vaht-run`, which still overrides.
- **Rule keys:**
  - placement: `workspace`, `output`, `layer`, `position` (with an anchor and
    offset), `size`, `placement` (`maximized`, `fullscreen`, `tile <cell>`);
  - window state: `minimized`, `sticky`, `shaded`;
  - frame and appearance: `frame` (`full`, `titlebar-only`, `border-only`,
    `none`), `alpha` (focused, unfocused);
  - behavior: `focus_stealing`, `hidden_from_window_list`,
    `hidden_from_cycling`, `pseudo_transparent`, `blur` (`false` keeps
    what is behind a window from being blurred where its program asks),
    `ignore_size_hints`,
    `refuse_maximize`, `refuse_fullscreen`.
- Rules apply in file order, and later matching rules override earlier ones
  key by key.
- **Built so far:** `workspace`, `sticky`, `minimized`, `placement`
  (`maximized`, `maximized horizontal|vertical`, `fullscreen`, `tile <x> <y>
  <width> <height>`), `position = { anchor, offset }`, `size` (the frame's
  size, as fluxland's `[Dimensions]` was) and `pseudo_transparent` (where
  the window is translucent, only the wallpaper shows through: a copy of
  the wallpaper under its content hides the windows below) and `layer`
  (`above-dock`, `dock`, `top`, `normal`, `bottom`, `desktop`: Fluxbox's
  layers; a window is always above those of lower layers, raising and
  lowering stay within its own, and `above-dock` windows are over the
  taskbar; `set-layer` moves one), and `focus_stealing` (`allow`: the
  window comes forward whenever its program asks, as Steam's tray menu
  needs, from `[FocusProtection] {Gain}`; `deny`: never by its program's
  asking; `default`: when the focused program made the token, recently, or
  vaht did for a program a key or menu item just started, which finds it in
  `XDG_ACTIVATION_TOKEN`: a second instance raising the first, as `exec
  discord` does.
  It decides a new window's first focus too: `allow` takes it even when
  `focus_new_windows` is off, `deny` gives it back to the window that had
  it), `output` (a head number, from 1 left to right as Fluxbox's
  `[Head]`, or a connector's name), `shaded`, `frame` (`full` or `none`;
  `full` frames even a window whose program draws its own, as Fluxbox's
  `[Deco]` does, though the program's own stays too; without a rule, a
  Wayland program asking to draw its own through xdg-decoration, as
  Chromium and Firefox do, one making no decoration object at all (Wine's
  windows without a caption), and an X program asking for no decorations,
  get no frame; `titlebar-only` and `border-only` are refused until frames
  can be drawn so), `alpha` (one opacity, or `[focused, unfocused]`, 0 to 255),
  `hidden_from_window_list` (left off the taskbar, `[IconHidden]`),
  `hidden_from_cycling` (`[FocusHidden]`; Fluxbox's `[Hidden]` sets
  both), `ignore_size_hints` (resizing by hand is not held to the sizes
  the program accepts) and `refuse_maximize` / `refuse_fullscreen` (the
  program's asking is refused; the user can still do either). They apply
  when the window first gets its place, an `output` before its position.
  The other keys are refused until their features exist.
  `vaht import fluxbox` converts `apps` (workspaces counted from 0 there)
  and reports the rest.
- **`vaht rules`** (`rules-read`, `rules-edit`) lists the running vaht's
  rules and changes them: `add`, `set`, `remove`, `move` and
  `restore-built-in`, each rule given as JSON with the file's keys and named
  by its number. A change applies at once to windows that open afterwards
  (`vaht run reapply-rules` applies what it can to those open); `vaht config
  save` writes it, keeping the file's comments, each rule's moving with it,
  and `vaht config revert rules` drops it. Changes not saved are dropped if
  the file is changed on disk meanwhile.

---

## 8. `menus.toml`

Menus are named tables. Submenus refer to other menus by name, which keeps
deep menus flat and readable in TOML.

A `menus.toml` need only say what it changes: a menu it defines replaces
vaht's built-in menu of that name (copy one to change it; define it with
`items = []` to have it empty), and a built-in menu it leaves out stays, so a
file with only `[menu.root]` still has the window and workspace menus. An item
`{ builtin = "window" }` puts the items of a built-in menu in place, to add to
them without copying; naming no built-in menu is an error.

```toml
[menu.root]
title = "vaht"
items = [
    { label = "kitty",   command = "exec kitty" },
    { label = "brave",   command = "exec brave" },
    { label = "steam",   command = "exec steam" },
    { label = "discord", command = "exec discord" },
    { label = "spotify", command = "exec spotify-launcher" },
    { label = "Misc",    submenu = "misc" },
    { label = "vaht",    submenu = "system" },
]

[menu.misc]
items = [{ label = "xterm", command = "exec xterm" }]

[menu.system]
items = [
    { label = "Styles",     generate = "styles" },
    { label = "Workspaces", generate = "workspaces" },
    { label = "vaht Command", command = "command-dialog" },
    { label = "Reload",     command = "reload" },
    { separator = true },
    { label = "Exit",       command = "exit" },
]

[menu.window]       # my windowmenu
items = [
    { toggle = "shade" }, { toggle = "stick" }, { toggle = "maximize" },
    { toggle = "minimize" }, { command = "raise" }, { command = "lower" },
    { command = "set-title" }, { generate = "send-to-workspace" },
    { generate = "layer" }, { generate = "alpha" },
    { separator = true }, { command = "close" },
]
```

- **Item forms:**
  - `command` (with a `label`; a missing label defaults to the action's name);
  - `submenu`;
  - `toggle` (a window state shown with a check mark);
  - `generate`: `styles` (the default, `classic`, first and
    a line under it if others follow; the style in use is checked or, if it
    has options, opens the `style-options` list as its submenu in place of
    the check), `style-options`, `interface` (the interface variants, and the
    settings of the one in effect where the menu is, each a checkbox or a
    choice, §10.3),
    `workspaces`, `window-list`, `send-to-workspace`, `layer`, `alpha`,
    `outputs`, `profiles`, `brightness` (10% to 100%, empty without a
    backlight), and `vaht`, vaht's own menu (Output Settings..., Global Settings..., Bindings..., Window Rules..., Run...
    and vaht Command..., the windows; Styles and Interface as submenus;
    Output Profiles (once there are any) and Brightness (with a backlight);
    Reload Config and Save Config; and Exit, each group under a line),
    the same wherever it is put;
  - `pipe` (a command whose output is a menu in this same TOML form);
  - `separator`;
  - `icon` (optional on any item).
- **Built so far:** `command`, `submenu`, `toggle` (`shade`, `stick`,
  `pseudo-transparent`, `maximize`, `minimize`, `fullscreen`), `generate` (`workspaces`,
  `send-to-workspace`, `window-list`, `alpha`, `layer`, `styles`; `inline =
  true` lists in place),
  `separator`, and a bare `label` (drawn disabled). The actions
  `root-menu`, `window-menu`, `workspace-menu`, `window-list-menu`,
  `custom-menu <name>` and `hide-menus`, bound as Fluxbox binds them by
  default. Menus open with their corner at the pointer and stay on the
  output; a submenu opens beside its item after `[menus] submenu_delay_milliseconds`
  or at once on a click; releasing a button on an item chooses it (choosing a
  style, an interface variant or a setting of one leaves the menus open, as Fluxbox's style menus do,
  so one can be tried after another, and the checked item moves; a middle or
  Shift click leaves any item's menus open); a menu's title is held and
  dragged to move that menu, within the output, and it stays where it was put
  when the menus open again after a choice that keeps them; a press
  elsewhere closes the menus and goes on. A menu stays in the usable
  area, off the taskbar; the action that opened it, run again while it is
  open, closes it, as in fluxland. A `custom-menu` naming no menu is an
  error when the files are read. Keys: Up, Down, Left, Right,
  Enter, Escape (Right or Enter into a submenu highlights its first item,
  as Windows does), and typing: `[menus] search` (`item-start`, `anywhere` or
  `off`, from Fluxbox's `menuSearch`) highlights the first item found by
  what was typed, a letter finding nothing is not kept, and Backspace takes
  one back. `[menus] icons` (on) turns every icon in menus off when it is false,
  whatever an item says; `window_icons` (from `clientMenu.usePixmap`) shows
  each window's icon in lists of windows. `generate` also lists the
  output profiles (`profiles`: those that can be applied, the one applied
  checked, then, under a line, an `Unavailable` submenu of those an output of
  which is not connected, disabled, for reference; nothing extra if there
  are none) and the outputs
  (`outputs`, choosing one makes it primary). An item running a command
  or opening a submenu (a `generate` list's, too) may show an `icon`: an icon
  theme's name for it (`firefox`), or an image file if it has a `/` in it
  (`~/` is the home directory, a relative path is from the configuration
  directory); Fluxbox's `<icon>` on `[exec]` and `[submenu]` converts. An
  item that runs a program and names no icon shows the program's, if
  `[menus] infer_icons` is on (it is): for `exec <command line>`, the icon of
  the program the line runs (a leading `NAME=value` and `exec` are skipped; a
  shell or wrapper such as `sh` and `env` gives none), and for
  `focus-or-exec <app id> <command line>`, the application's, then the
  program's; `global-settings`, `output-settings` and the run, command and title
  dialogs show their windows' (also in the `vaht` menu). They are found as a window's are: the desktop entry (by file
  name, `StartupWMClass`, the program its `Exec` runs, or its `Name`), then
  the icon theme. `icon = ""` says an item has none. An icon is drawn in the
  margin left of the text, so the text stays where it would be without one.
  A style whose marks are at the left (`bullet_position = "left"`, as
  Fluxbox's are) keeps its check mark there, so an item that is checked and
  has an icon puts the icon after the margin; with the marks at the right, as
  in the default style, they never meet. A pipe menu,
  `{ label = "Recent", pipe = "~/bin/recent" }`, runs its command with the
  shell each time it opens and shows what it prints: TOML with `items` (as
  a `[menu.<name>]` table holds them, `pipe` items too) and optionally a
  `title`. It shows "…" while the command runs, read as it prints so a
  slow one never stalls vaht; "(no menu)" if the output is not a menu or
  passes 256 KiB; and nothing changes if the menu closed meanwhile.
- **`vaht menus`** (`menus-read`, `menus-edit`) lists the running vaht's menus
  and changes them: `set` (a menu's name, its items and a `--title`; the
  items, each as JSON with the file's keys, replace the menu's, and an item
  left as it was keeps what is written beside it), `remove`, `rename` (every
  `submenu` item naming it follows), `opens` and `restore-built-in`. The list
  shows the file's menus, then the built-in ones the file leaves as they are,
  then a line for each of `root-menu`, `window-menu` and `workspace-menu` with
  the menu it opens. Setting a
  built-in menu's name changes it, and removing the file's menu of that name
  brings the built-in one back. A change applies at once, and is refused,
  changing nothing, if an item then opens a menu that is not there or a
  `custom-menu` in `bindings.toml` or `settings.toml` names a menu that is
  not; `vaht config save` writes it, keeping the file's comments (a file that
  is not there is made with the menus changed alone, so the built-in ones
  stay vaht's), and `vaht config revert menus` drops it. Changes not saved are
  dropped if the file is changed on disk meanwhile.
- **`[opens]`** says which menu each of `root-menu`, `window-menu` and
  `workspace-menu` opens: `root = "fluxbox"`. A key left out has the action
  open the menu of its own name, and a menu it names that is not there is an
  error. `vaht menus opens root fluxbox` writes it (`vaht menus opens root`
  puts it back), renaming the menu changes it with the menu, and removing a
  menu it names is refused. The Menus window says which actions open each
  menu, and "Open it with:" on a menu asks, naming the menu being replaced,
  before changing one.
- **`vaht import fluxbox-menu [FILE] [--name NAME]`** adds a Fluxbox menu file
  to the running vaht: the file's top menu as a menu called `fluxbox` (or
  `NAME`, made another if a menu has it) and each submenu as a menu of its
  own. The default file is the one `session.menuFile` in `~/.fluxbox/init`
  names, else `~/.fluxbox/menu`. It replaces nothing and leaves `[opens]`
  alone, so making the root menu open the new menu is a step of its own
  (`vaht menus opens root fluxbox`). The menus are changes waiting to be
  saved, added in one edit that vaht accepts whole or not at all, and each
  line not converted is printed with its file and line. `--preview` prints
  what would be added, as JSON, and changes nothing. A tag that is a Fluxbox
  command (`[workspace] (Two) {2}`) becomes an item running its vaht
  equivalent. The Menus window's "Import from Fluxbox…" runs the preview, lists
  the menus and the lines not converted, and adds them; a checkbox, off,
  then asks whether `root-menu` is to open the new menu, as "Open it with:" does.
- **Dropped:**
  - Fluxbox's `[config]` editor menu: settings are reached through
    `set-setting`.
  - `[extramenus]`: nothing in vaht adds menus to it.
  - The fluxbox-generate_menu header and the `[encoding]` tag: TOML is UTF-8.

---

## 9. `outputs.toml`

```toml
# vaht prints a ready-to-paste `match` for each output: vaht outputs
[[output]]
match = { connector = "HDMI-A-1" }    # or { make = "...", model = "...", serial = "..." }
mode = "1920x1080@60"                 # or "1920x1080": the fastest refresh
position = [0, 0]
scale = 1.0                           # 0.25 to 8; windows on it are told it
transform = "normal"                  # 90, 180, 270, flipped, flipped-90, ...
primary = true
vrr = "fullscreen"                    # off | on | fullscreen (default)
hdr = false                           # new: HDR10, if the output can
sdr_white = 203                       # in HDR: SDR content's white, cd/m²
# hdr_peak = 600                      # in HDR: the peak, when the EDID is wrong

[[output]]
match = { connector = "DP-2" }
mode = "1920x1080@60"
position = [1920, 0]

[[output]]
match = { connector = "eDP-1" }
enabled = false

# Output profiles (av-output-switcher's video half). Optional.
[[profile]]
name = "desk"
when_connected = [{ connector = "HDMI-A-1" }, { connector = "DP-2" }]
primary = [{ connector = "HDMI-A-1" }, { connector = "DP-2" }]   # candidates, in order
outputs = [
    { match = { connector = "HDMI-A-1" }, mode = "1920x1080@60", position = [0, 0] },
    { match = { connector = "DP-2" },     mode = "1920x1080@60", position = [1920, 0] },
]
# vaht itself writes { make = "...", model = "..." }, right on any connector
# cycle = false           # leave it out of `cycle-profile`; menus and `apply-profile` still apply it
# computers = ["legion"]  # only on these; on others it is not used
# outputs not listed are turned off while this profile is applied
audio = ['alsa_output\.pci-.*\.hdmi-stereo', 'alsa_output\.usb-.*']   # set as the profile applies (vaht-audio)
look = { style = "classic" }          # the style while it is in use (§10.4)
wallpaper = { image = "~/tv.png" }    # the wallpapers while it is in use (§4, `[wallpaper]`)
interface = { variant = "tv" }        # the interface variants while it is in use (§10.3)

lid_closed = "disconnect"    # or "ignore": what a closed laptop lid does to its screen

[hooks]
profile_applied = "~/bin/on-profile"           # the profile's name as $1
primary_output_changed = "~/bin/on-primary"    # the output's connector as $1
```

- **Built so far:** `[[output]]`, applied at start and when the person applies them:
  the first entry matching an output (every field of its `match` agrees)
  is the one it follows. One matching several outputs sets each up, and places
  only the first. An output no entry matches keeps its preferred
  mode and scale 1; outputs without a `position` go to the right of those
  with one, in the order found. Without an entry saying `primary`, the
  primary output is Fluxbox's head 1: the leftmost, then topmost. If
  every output would be off, the first stays on. Windows on an output
  turned off move to the primary one. Nested,
  the outputs are the ones `--outputs` asks for, side by side in the host's
  window and scaled to fit it; without it, there is one, `NESTED-1`, as large
  as the window. They are set up as any others are: moved, turned, scaled,
  given another mode, or turned off.
  `vrr` is read; only the DRM backend will act on it.
- **Modes (built).** Every mode an output offers (its EDID's and the
  kernel's, unfiltered) is told to programs that arrange outputs over
  `wlr-output-management` (wdisplays, wlr-randr), and any of them can be
  chosen, as `mode = "WxH@R"` in this file can.
- **HDR (built, new).** `hdr = true` drives an output whose EDID says it
  takes PQ in BT.2020 RGB in HDR10: vaht sets the connector's `Colorspace`
  to BT.2020 RGB and its `HDR_OUTPUT_METADATA` (the EDID's peak, or
  `hdr_peak`; its black and frame average), redraws everything in PQ, and
  tells programs (`wp_color_manager_v1`) the output shows BT.2100 PQ, so
  HDR games and video send PQ and show as they were mastered. SDR content
  (windows, vaht's own panels) is shown with its white at `sdr_white`
  (80 to 1000 cd/m², 203 by default, BT.2408's reference white); HDR
  content brighter than the output rolls off to its peak. An output that
  cannot is left in SDR; one the kernel refuses (a frame on its way) is
  asked again each frame, the refusal logged once. Leaving vaht takes
  every output out of HDR. Only the DRM backend acts on it.
  Screenshots and streams stay sRGB, HDR content tone-mapped into them.
  Alpha is blended in PQ rather than linear light, so translucent edges
  differ slightly from SDR.
- **Profiles for some computers (built).** One configuration directory can
  serve several computers. A profile whose `computers` names some is for those
  alone: on any other it never applies, by itself or by name, and
  `cycle-profile` and the menus leave it out. Without `computers` it is for any;
  an empty list is a mistake, since it could mean either. Of the profiles that
  could apply by themselves, one listing more outputs still wins; of those
  listing as many, one naming this computer.
  A computer goes by its host name up to the first dot, or by an alias, for two
  computers with one host name, or a new host name. The alias is in
  `~/.local/state/vaht/computer.toml` (`name = "legion-office"`), outside the
  configuration, so a copy of that on another computer does not take it along.
  A computer with neither (a host name of `localhost` says nothing), or whose
  alias cannot be read, uses only the profiles for any computer. `vaht computer`
  says the name and where it is from; `vaht computer name <name>`, or `--clear`,
  sets the alias, without a running vaht too. It changes no profile, and the
  outputs stay as they are: it counts from the next time a profile is chosen.
  Every computer's profiles can be seen, changed and removed on any. `vaht
  computer list` lists the computers named, with the profiles of each; `vaht
  computer rename <from> <to>` changes the name in every profile (and is the
  alias of this computer then, if it is the one renamed); `vaht computer remove
  <name>` takes it out of every profile, and with `--delete-profiles` deletes
  those for it alone, which it otherwise refuses, naming them. Both write
  `outputs.toml` at once, so they are refused while anything is changed and not
  saved.
- **Profiles (built).** A profile applies itself at start, if every output its
  `when_connected` lists is there (the one listing most wins, the first
  written on a tie), and never on a reload (editing the
  files applies nothing; the person does, by a command) or when an output is plugged
  in, unplugged, turned on or off, changed or when the lid moves. Such an
  event leaves every other output where it is: an output plugged in or
  turned on comes on as it was last on, by connector (from whatever last set
  it up: a profile, the Output settings window or a program), else as the
  profile applied lists it, else at its preferred mode and scale 1, and goes
  where it was or, if that overlaps an output on, to the right of them all.
  An output turned off or unplugged applies nothing: the others stay as they
  are, the profile stays named, and none that was off comes on, except that
  if none is left on, one is turned on. `apply-profile
  <name>`, `cycle-profile` (the next one written whose outputs are all
  connected, leaving out any with `cycle = false`) and `cycle-primary-output` (through the profile's `primary`
  candidates, else the outputs on, left to right) act at once;
  `set-primary-output <connector>` picks one. A primary output chosen so
  stays while it is on. Menus list them with `generate = "profiles"` and
  `generate = "outputs"`.
- **The Output settings window (built, `vaht-outputs`).** The `output-settings` action, or
  "Output Settings..." in the `vaht` menu. Along the top, the profile being edited is
  chosen from a list (the one in use marked, or "Current outputs" while none
  is); choosing one only shows it, and **Apply profile** beside the list tries it,
  if its outputs are connected. The **Profiles…** menu there makes one from the
  outputs as they are with the settings a profile has when nothing is said (in
  the cycle, applying itself when the outputs it turns on are connected, no
  audio), renames, deletes and moves one earlier
  or later in the cycle. Once a profile is for other computers only, the list has
  two headings, **This computer** and **Other computers**, and says which those
  are for. Choosing one of those shows it in the same tabs, to be changed, saved,
  renamed and deleted, but not applied; outputs not connected here are dashed.
  The Profile tab's **Used on** has a profile for any computer or for those ticked,
  of all that the profiles name and this one: ticking this one has another's used
  here too, and **Save as new profile…** makes a copy for this one instead.
  **Profiles… > Computers…** lists them all with their profiles, those there are
  no more too. It sets what this one is called (an alias, a name listed, or the
  host name), and does to any what `vaht computer rename` and `remove` do, asking
  first, with the profiles that would be deleted, before it removes one. Both are
  written at once, so they wait until nothing is unsaved. Under it, the outputs are drawn to scale, each with
  its wallpaper painted small (as vaht paints it, so a fit or a gradient looks
  as it will), to be clicked to select and dragged into place (each against
  another, none over another). Each that is on is drawn as a window in the
  style it uses there, as vaht paints it: titlebar with its connector as the
  title and its buttons (for show), borders, corners, and handle if it has one,
  the wallpaper where the content goes. The selected one looks focused, the
  others not; the box "Outline the selected output" over the
  picture (`[outputs_picture] outline_selected`, off by default) also draws
  a line around it, outside the frame, as one without a frame always has. The
  name on its dark plate, that line and the marks take nothing from the style.
  The picture, and the window if need be, grows until the smallest output has
  room for its whole title, icon, buttons and handle, up to 1200 by 480 pixels;
  it keeps its size during a drag. Past that, buttons are left out that would
  leave less than a fourth of the titlebar, and the handle where the frame would
  take more than half of the output's height with it. An output whose frame
  would without it too, or cannot be painted, is a plain rectangle.
  Five tabs follow, in the order Layout, Wallpaper, Style, Interface and Profile:
  - **Layout:** the output selected: on or off, mode, scale, rotation,
    position and the primary place; with the picture, how the profile sets
    the outputs up.
  - **Style:** first which style variant (§10.4) each output shows: a
    "Workspace" list (all workspaces, or one; those with choices of their own
    say so), then a line for the **Default** and one for each output, each with
    a list of the variants. An output's list begins with **Same as Default**,
    and on one workspace with **Same on every workspace** where the output, or
    the Default, has a choice without one. An output that is not connected has a
    line while it has a choice of its own. A variant is called by its name, and
    the built-in one by its style's ("Classic"); with several styles, a
    variant's own follows its name ("night (Classic)"). **New variant…** asks
    for a name, makes one whose parent is what the line shows, and shows it
    there. **Edit** edits what the line shows, below.
    Under a line and a heading, one variant is edited: the one the selected
    output shows, until another is chosen. It says what uses it, and has its
    **Parent**, the theme of vaht's windows, and a control for each option the
    style declares, under its group's heading. What the variant says itself has
    its name in bold and a **Reset** button, which has it as the parent does
    again; so does choosing what the parent has. **Reset all to** the parent
    does so for all of them. A style as it comes cannot be changed: a change
    asks for a name, and makes a variant with it, shown where the style was.
    All of it shows at once, and is kept with **Save**, whose words then name
    the style variants, or dropped with **Revert**. **New variant…** makes one
    whose parent is the one edited, which nothing shows yet. **Rename…** renames the
    variant wherever it is named. **Delete…** asks first, saying what uses it:
    what shows it then shows its parent, and a variant whose parent it is keeps
    all it had from it, and has its parent. A variant nothing uses is renamed
    and deleted as any change is made, until **Save**. For one in use both write
    the files at once, profiles not shown among them, so they wait until nothing
    is unsaved, which the line above says. **Absorb parent…**, for one whose parent
    is not built in, does to one variant what deleting its parent would: it says
    itself all it had from the parent, and then has the parent's parent. It asks
    first, saying that the variant stays the same, which settings become its
    own, what its parent is then, and that later changes to the old parent no
    longer reach it. It is a change like any other, so it waits for **Save**.
    The picture marks the outputs with a variant of their own. A
    style's options are read once; when vaht reloads its configuration they
    are read again, and if the style's file changed, the tab says so with
    **Reload options**, which shows them as the file has them now.
  - **Wallpaper:** the same "Workspace" list and lines. Each output's says
    whether it is **Same as Default** or has **Its own**, and what it shows: an
    image's file name, or the background's colors. One given its own starts
    with a copy of what it showed (§4, `[wallpaper]`). The Default on all
    workspaces always has its own. **Edit** edits what the line shows.
    Below, one wallpaper is edited, under a heading naming whose it is ("Wallpaper
    of DP-2"), with which lines show it: a solid color or a gradient (two
    colors and a direction) for the background, an image (a path typed or
    pasted, or **Browse...**, which asks the desktop's file dialog through the
    portal; the path is written from the configuration directory when it is in
    there, so it is right on any computer that has a copy, and else `~/` when it
    is in the home directory) with
    **Clear**, and the fit. "Also set:" lists every other output or workspace
    with a wallpaper of its own; clicking one shows it in the list. The picture
    shows that workspace's wallpapers,
    and marks the outputs showing one of their own, not the Default's, with
    an "own" tag in the corner. A note says where a change goes: into the profile, if it has
    wallpapers of its own, else into the default wallpapers
    (`settings.toml`'s), which every profile without its own shows (**Give "name" its own wallpaper** starts it with
    those shown).

    The lines of this tab, the Style tab and the Interface tab call an output by
    its connector, though its choice is written for its display (§10.4). One for a
    display on several outputs has a line of its own, "Every Dell Inc. U2720Q",
    and each of them can have **Same as every such display**. One of a display
    whose output has a choice by connector, which comes first, is called "DP-2
    (Dell Inc. U2720Q)", and one of an output not connected says so; each can be
    taken away there.
  - **Interface:** as the Style tab, with the interface variants (§10.3): which
    each output shows, then one to edit, with every interface setting under its
    table's heading (Windows, Taskbar, Menus, Blur), each with a control of the
    kind a setting of its kind is given. The built-in variant cannot be changed:
    a change makes a new one. The taskbar's buttons are below its settings
    (§3.2). The same note as on the Style and Wallpaper tabs says where a change
    of what the outputs show goes, with **Give "name" its own interface
    variants**.
  - **Profile:** whether `cycle-profile` stops there, which outputs being
    connected apply it by itself (a check box for each output it sets up,
    then any other its `when_connected` lists; those the layout turns on are
    always ticked and cannot be unticked, since the profile cannot apply
    without them; with none ticked, it applies only when chosen), with a line saying whether it would apply with the outputs
    connected now or which profile would instead and why, and its audio
    sinks (picked from the sinks there are: any device of that kind, or that
    one). Then what it carries of the style, the wallpaper and the interface
    variants: a line for each choice, its scope first ("Default: sky.png, fill, on ■ #1a1a1a",
    "DP-2 on workspace 2: as DP-2, with accent blue"), colors painted as small
    squares beside their names. One not carried says so, with **Carry the
    style shown** or **Carry the wallpapers shown**; one carried has
    **Remove style** or **Remove wallpaper**, and is changed on its tab. The
    Style and Wallpaper tabs say the same of the profile, with **Give "name"
    its own style** (or wallpaper).

  An output is named by its connector and model; the computer's own screen
  is "Built-in display", and a model that is only a number is left out.

  The profile in use (or "Current outputs") is edited live: **Apply layout**
  tries an arrangement, and vaht goes back after 15 seconds unless told to
  keep it, so a mode the output cannot show undoes itself; a wallpaper change
  shows at once. A profile not in use is shown as it would set the outputs up
  (an output it uses that is not connected drawn dashed, with the mode it
  gives it), and what is changed there is kept by the window until saved,
  the outputs staying as they are. Along the bottom, what is not saved is
  listed (an arrangement tried and kept that differs from what the profile
  in use says counts as its layout: the profile stays in use, and going
  back from a later try keeps that arrangement). A change to the default style,
  wallpapers or interface variants, or of a variant, shows at once, but is written into
  `settings.toml` only when saved. **Save** says what it writes: **Save to
  "name"** the profile (its layout as the outputs are if it is in use, as
  shown if it is not, and its settings), **Save defaults** the default
  style, wallpapers and interface variants into `settings.toml`, **Save style
  variants** or **Save interface variants** what those say, or all of these
  that are changed, as **Save to "name", defaults and style variants**. **Revert** drops all of it, applying the
  profile in use again if the outputs differ from it (to keep or go back
  from, as above). Both are offered only while something is not saved.
  Closing the window with something not saved asks first: a button
  saying what is saved to, such as **Save to "office", then close**, saves it
  and closes once vaht has; **Close without saving**
  closes, what vaht was changed staying in effect, unsaved, until it
  restarts, and the window opened again still offers **Save** and
  **Revert** for it (what only the window holds, a profile not in use's changes or
  a layout not applied, is dropped, and the prompt says so); **Cancel** (or
  Escape) stays. **Save as new
  profile…** saves a copy under a new name. It writes
  `outputs.toml` itself, keeping the comments.
- **Making profiles (built).** The window, or by hand: arrange the outputs
  with any program that speaks `wlr-output-management` (wlr-randr), then
  `save-profile <name>` writes the outputs as they are now as
  `[[profile]] name`: in place of the profile of that name, else after the
  others, the rest of the file and its comments untouched; a profile saved over
  keeps its `audio`, `cycle`, `look` and `wallpaper`. A new profile's `when_connected` is every
  output on now (so it applies itself when those are connected, whatever
  else is), its
  `outputs` the ones on with their mode, position, scale and rotation (and the
  `vrr` and HDR settings of the entry they followed), the others off, and its
  `primary` candidates the primary output first.
- **How a profile finds outputs (built).** A profile's entry is for one output:
  of two displays that are the same, each follows an entry of its own, and with
  one such entry the second is off. Entries naming a connector choose first,
  then those saying most of the display, then the first written; so it is for
  `when_connected` and `primary`. What vaht writes for an output a profile does
  not name yet is the display's `make` and `model`, so the profile is right on
  another connector and another computer, and another laptop's `eDP-1` is not
  taken for this one's. The connector is added only where another connected
  display is the same, and is used alone for one that does not say its make or
  model. The serial number is never written: it is personal, and the file may be
  published. A match already written stays as it is, until the other kind is
  chosen: the Layout tab's "Profile finds it by", which is written when the
  profile is saved, and `vaht profiles find-by desk HDMI-A-1 connector` (or
  `display`), which writes at once. Found by its connector, `{ connector =
  "HDMI-A-1" }`, an output is whatever display is there, on any computer that
  reads the file. Both change the output's match in `outputs`, `when_connected`
  and `primary`, and only for one connected whose display tells it from the
  others. Over IPC it is the profile's `by_connector`, and the edit `find-by`.
- **Over IPC (built).** `profiles` describes them, each with its `layout`
  (every entry of its `outputs` with the connected output it matches, if one
  does, then each connected output it turns off), and the look and wallpapers
  the outputs have now (`current_look`, `current_wallpaper`) and the look
  and wallpapers the settings say beneath the profile in use's
  (`general_look`, `general_wallpaper`); `style-options` tells the options
  of any style, with the choices asked about, so a style not in use can be
  offered; `apply-profile` and `arrange-outputs` take
  `revert_after_seconds`, kept with `keep-outputs` and gone back from with
  `revert-outputs` (outputs coming or going, or a new `outputs.toml`, end the
  wait); `edit-profiles` saves, renames, reorders and deletes them. A `save`
  writes a profile's settings and its layout: the outputs as they are
  (`as-the-outputs-are`, which counts as applying it), a layout given for a
  profile not in use (`given`: each output keeps its entry's match, VRR and HDR
  settings, and the primary one goes first among the `primary` candidates; the
  outputs stay as they are; a profile of a new name is made), or the layout it
  has (`unchanged`). `outputs`
  lists each output's modes and rotation.
- **Laptop lid (built).** While the lid is closed, `lid_closed = "disconnect"`
  (the default) makes the laptop's own screen (connectors `eDP`, `LVDS`
  and `DSI`) count as unplugged: profiles that list it do not apply or
  stay applied, and the screen is off, no profile being applied or chosen.
  Opening the lid turns the screen on again as it was, unless the profile
  in use turns it off. A laptop's only screen stays on whatever the lid says, and
  windows stay where they are (the screen is off, not removed). The lid
  is read at start from the kernel's ACPI button, then from the lid
  switch libinput reports; `lid_closed = "ignore"` leaves the screen to a
  `[switches]` binding (`lid-close = "exec swaylock"`) or to a program.
  Closing the lid does not count as the user being there; opening it does.
- **Hooks (built).** Each runs with the shell, given the profile's name
  or the primary output's connector as its one argument (`$1`), as
  av-output-switcher's hooks are: `profile_applied` after a profile is
  applied, `primary_output_changed` after the primary output changes,
  and both at start. `vaht outputs --json` gives the whole layout.
- **How the two sections combine.** `[[output]]` entries are the baseline.
  When `when_connected` selects a profile, that profile overrides the baseline
  for the outputs it lists. With no profiles, the baseline is everything.
- **What `vaht import` does.**
  - It converts fluxland's `session.output.*` into `[[output]]` entries, using
    connector names, because those are all fluxland records
    (`adaptiveSync` becomes `vrr` `on` or `off`). `toolbar.onoutput`
    becomes `[taskbar] output`, and so does `toolbar.onhead` past 1 when
    the positions in `init` say which output that head is.
- **Audio (built, `vaht-audio`).** Which speakers sound is the sound
  server's business, so it is a program of its own, beside vaht. A profile may
  list `audio`, regular expressions on sink names (matched at the start of
  the name), best first. When a profile that lists any is applied, vaht runs
  `vaht-audio for-profile <name>` (the one installed beside it), which makes
  the default sink the first one a pattern finds, so audio follows video;
  `vaht-audio cycle` (on a key: `"Super+apostrophe" = "exec vaht-audio
  cycle"`) steps through the sinks the applied profile picks, or through every
  sound card and Bluetooth sink where it picks none (`vaht-audio list` shows
  them and the default, `set <pattern>` sets one). It asks vaht which profile
  is applied, and reads `outputs.toml` itself; `--profile` names one without
  vaht. Sinks are found and set with `pactl`, so it works with PulseAudio and
  with PipeWire's pulse server. `save-profile` keeps the `audio` of the profile
  it replaces.
- **av-output-switcher gets no importer (decided).** It has one user, so
  my `profiles.json` was converted to `[[profile]]` entries by hand, its
  `pactl_sink_option_regexes` becoming `audio`.

---

**Windows and outputs coming and going (as built).** A window keeps its
place on the output showing most of it: when outputs are added, moved or
resized, floating windows keep their offset from that output's corner
(pulled inside its usable area if it shrank, never resized). When an
output leaves, its windows go to the output nearest it, in proportion and
keeping how they are placed, and each remembers a home: the output's name
(its connector), its offset from the output's corner and its placement. A
home is kept through any number of further moves, and ends only when the
person places the window (a move, resize, maximize, fullscreen, tile, snap,
send to an output, arrange or drag); a mode change or a program's own
request does not end it. When an output of that name comes back, each
window homed there returns (a floating one to the same offset, kept inside
the output's usable area; a maximized or tiled one filling its part of it),
and the home is dropped (`window_manager/output_changes.rs`).

## 10. Styles: `styles/<name>.toml`

### 10.1 Model

A style gives a `Style` to each **element** in each **state** (01 §6). Styles
are resolved in four layers, each overriding the one before:

1. `[default]`: applies to everything (`*.font`, `*.color` in Fluxbox).
2. `[state.<state>]`: one state, any element (`*.unfocused.textColor`).
3. `[<element>]`: one element, any state.
4. `[<element>.<state>]`: one element, one state.

These four fixed layers replace Fluxbox's wildcard resource matching.
`vaht config check --style <name>` prints the fully resolved table, so it shows
exactly what each element gets.

- **Elements:**
  - window: `window.titlebar`, `window.label`, `window.button`,
    `window.handle`, `window.grip`, `window.border`;
  - taskbar: `taskbar`, `taskbar.text-button`, `taskbar.workspace`,
    `taskbar.clock`,
    `taskbar.window-list.entry`, `taskbar.window-list.empty`, `taskbar.tray`;
  - menus: `menu.title`, `menu.frame`, `menu.item`;
  - other: `tooltip`, `snap-picker`, `wireframe`.
- **States:** `focused`, `unfocused`, `hovered`, `pressed`, `active`,
  `disabled`. A menu item's highlight is its `hovered` state. A window's
  titlebar buttons have one too: while the pointer is on one, what the element's
  `hovered` section sets (`[window.button.hovered]`: a texture, `glyph_color`,
  `glyph_images`) is laid over its look in the window's own state. A style
  without the section looks the same hovered or not, as Fluxbox's do.
- **Style keys:**
  - `texture`: `{ solid = "#rrggbb" }`, or
    `{ gradient = "vertical", from, to, bevel = "raised"|"sunken", interlaced }`,
    or `{ image = "file.xpm", fit = "stretch"|"tile" }` (an XPM beside the style
    file, as Fluxbox styles use; stretched to fill the element, or with `tile`
    repeated at its own size), or
    `"parent"`;
  - text: `font = { family, size, weight, style }` (`size` in points: a number, or
    a sum written as text, `"8 + 2"`), `text_color`,
    `text_effect` (`{ halo = color }` or `{ shadow = color, offset = [x, y] }`),
    `justify`;
  - menu items: `bullet` (`empty`, `triangle`, `square`, `diamond`,
    `chevron`, `double-chevron`: a submenu's mark, in the text color; a
    state's layer may give another, so a hovered item shows `double-chevron`
    where the others show `chevron`), `check` (`box`, the default, or `tick`:
    a chosen toggle's mark) and `bullet_position` (`left` or `right`: where
    it and the check go; the check takes `glyph_color`), from Fluxbox's
    `menu.bullet`, `menu.bullet.position` and `menu.hilite.color`; the
    chevrons and the tick are drawn by vaht, so they scale with the item and
    take the style's colors;
  - **lengths:** every length in a style (`padding`, `spacing`, `height`,
    a `border`'s `width`, `corner_radius`) is a plain number of logical pixels
    (which the output's scale then multiplies), or text of terms added and
    subtracted, each a number with a unit: `px` (pixels), `em` (times the size
    of the element's font) or `lh` (times a line of it: its ascent and descent,
    what Fluxbox calls the font's height). So `"1.5em"` is room that follows
    the text, and `"1lh + 2 + 6"` is a line of text with 2 pixels and a bevel
    of 3 at both ends, the rule Fluxbox sizes a titlebar by, which a style can
    change by editing its numbers (`"1lh + 1 + 4"`). vaht's own panels, its corner arcs and its wallpaper are painted at
    the physical resolution of the screen they show on (a window's frame at the scale of
    the output most of it is on), laid out and hit in logical
    pixels: a 1 pixel line is 2 sharp pixels at scale 2, and text is drawn at its larger size
    rather than enlarged. Which layer sets the font
    does not matter: the font is the one the element ends up with. Anything
    else (`"3 ems"`, a bare minus) is an error that says what a length is, at
    its line; a total below nothing is nothing. Font sizes themselves stay in
    points. `vaht import` writes a bar's height as it is where the Fluxbox
    style gives one, and as that rule, with the bar's font set, where the
    style leaves it to the font.
  - box: `border = { width, color }`, `padding = [top, right, bottom, left]` (or `padding = 5` for 5 on all four sides),
    `spacing`, `corner_radius`, `corners`, `alpha`. `padding` is the room kept
    free inside an element's edges, and for a bar that holds parts (`window.titlebar`,
    `taskbar`) it is the room around them, with `spacing` the gap between one
    part and the next: Fluxbox's `bevelWidth` for those bars, which `vaht import`
    writes as both. A border on the taskbar's parts (`taskbar.window-list.entry`,
    `.workspace`, `.clock`, `.button`) is drawn as a line inside each part;
  - sizes: `height` for bars and items;
  - glyphs: `glyph_color` for button pictures, and `glyph_images = { close =
    "file.xpm", minimize, maximize, restore, shade, unshade, stick, stuck,
    menu, submenu, check }` to draw a button
    from an image of the style's own instead (the whole button: stretched over
    it, the state's own in `[window.button.pressed]` and the like). Optional, as
    every property is: a glyph without an image is drawn as before. A style
    with a `maximize` image and no `restore` one keeps the maximize image on a
    maximized window's button, as Fluxbox styles do; likewise `shade` for
    `unshade` and `stick` for `stuck`. `restore_glyph = false`
    keeps the maximize button as it is while the window is maximized (true,
    the default, shows restore);
  - menu separators: `separator_color`, in `[menu.frame]` alone; without it
    they are drawn in the menu's text color, as Fluxbox draws them (so an
    imported style does), and vaht's own style gives them its border's;
- **Colors are `#rrggbb`, `#rrggbbaa`, or an X11 color name** such as `grey55`
  or `SteelBlue` (decided).
  - The X11 list (`rgb.txt`) is large, about 750 names, but it has been frozen
    since the 1990s, so it needs no maintenance.
  - The importer needs it anyway to read fluxbox styles, so accepting names in
    styles reuses the same table. That table is a static, sorted array in
    `vaht-ui::color`, generated once from X.org's `rgb.txt` and checked against
    fluxland's `x11_colors.h` in a test.
  - The published crates for this are tiny and little used (the most popular
    has fewer than 200 downloads), so vaht doesn't add a dependency for it (X2).
  - `vaht import` keeps names as written, so my converted style still says
    `grey55`.

**Built so far.**
- `settings.toml`'s `style = "<name>"` reads `styles/<name>.toml` from the
  configuration directory, then from `/usr/share/vaht/styles/`. The file is
  watched like the others: editing it restyles every open window.
- Elements: the window's six, and `taskbar`, `taskbar.button` (an arrow),
  `taskbar.text-button` (a button of your own),
  `taskbar.workspace`, `taskbar.clock`, `taskbar.window-list.entry`,
  `taskbar.window-list.empty`, `menu.title`, `menu.frame`, `menu.item`,
  `wireframe` (a resize's outline, drawn in its
  `border`) and `tooltip` (converted from fluxland's `systray.tooltip.*`,
  rounded as `corner_radius` says, as frames and menus are). `alpha`, 0
  (clear) to 255 (opaque), draws the whole of `taskbar`, a menu (in
  `menu.frame`) or a tooltip translucent, as Fluxbox's `toolbar.alpha`,
  `menu.alpha` and fluxland's `systray.tooltip.alpha`, which `vaht import`
  converts into the style. States: `focused`, `unfocused`, `pressed`, `hovered`,
  `disabled`.
- Properties: `texture` (solid or gradient, with a bevel), `font`,
  `text_color`, `text_effect`, `justify`, `glyph_color`, `padding`,
  `border` and `height`. Window borders take their color and width from
  `window.border`'s `border`.
- Rounded corners: `corner_radius` (pixels) and `corners` (which of
  `top-left`, `top-right`, `bottom-left`, `bottom-right`; all four when
  left out), on `window.border` alone so far: they round the frame. A top
  corner rounds within the titlebar and a bottom one within the handle,
  so window content is never cut; without a handle the bottom stays
  square, as in Fluxbox. The importer turns `window.roundCorners` into
  radius 8, which cuts as much as Fluxbox's fixed 8-pixel shape.
- Properties, states and elements still to come are refused by name, at
  their line in the file.
- The default style is itself a style file, `classic` (`data/styles/classic.toml`
  in the source): installed as `/usr/share/vaht/styles/classic.toml` for people to
  read and copy, and built into vaht, so it needs no file; printed by
  `vaht config check --print-defaults`. With no `style` chosen, `classic` is the
  style, and it is found like any other: a `classic.toml` in your `styles/`
  directory first, then the installed one, and the copy built in only when
  neither exists. So editing a `classic.toml` changes the default style. (The
  config-problem banner is the exception: it always uses the copy built in, so
  a style of yours cannot hide it. `/usr/share/vaht/styles` is not watched, so
  an edit there is read on the next reload.)
- A style file is a whole style: what it leaves out takes vaht's fallback,
  not the built-in style's value.

### 10.2 `nacitar_fbstyle`, converted

Shown in hex, with the original names in comments, so the values can be
checked. The importer itself would keep the names (`from = "grey55"`).

```toml
# styles/nacitar.toml (from nacitar_fbstyle by nacitar sevaht)
[default]
font = { family = "DejaVu Sans", size = 8, weight = "bold" }
text_effect = { halo = "#000000" }
text_color = "#ffffff"
glyph_color = "#ffffff"
justify = "center"
texture = { gradient = "vertical", from = "#4d4d4d", to = "#0d0d0d" }   # grey30 to grey5
border = { width = 0, color = "#999999" }                               # grey60

[state.focused]
texture = { gradient = "vertical", from = "#8c8c8c", to = "#0d0d0d" }   # grey55 to grey5

[state.unfocused]
text_color = "#8c8c8c"
glyph_color = "#8c8c8c"

[state.pressed]
texture = { gradient = "cross-diagonal", from = "#333333", to = "#666666", bevel = "sunken" }

[state.disabled]
text_color = "#8c8c8c"

[window.titlebar]
height = 20

[window.border]
border = { width = 1, color = "#999999" }

[window.handle]
height = 1
texture = { gradient = "vertical", from = "#ffffff", to = "#999999", bevel = "raised" }

[window.grip]
texture = { gradient = "vertical", from = "#ffffff", to = "#999999", bevel = "raised" }

[taskbar]
height = 20

[taskbar.window-list.entry.focused]
texture = { gradient = "vertical", from = "#8c8c8c", to = "#0d0d0d", bevel = "raised" }

[taskbar.window-list.entry.unfocused]
texture = { gradient = "vertical", from = "#4d4d4d", to = "#0d0d0d", bevel = "sunken" }

[menu.frame]
font = { family = "DejaVu Sans", size = 8 }
justify = "left"
texture = { solid = "#000000" }
border = { width = 1, color = "#999999" }
corner_radius = 4
submenu_indicator = { glyph = "triangle", side = "right" }

[menu.title]
height = 20

[menu.item]
height = 20
justify = "left"

[menu.item.hovered]
texture = { gradient = "vertical", from = "#8c8c8c", to = "#0d0d0d", bevel = "raised" }

[tooltip]
font = { family = "DejaVu Sans", size = 11 }
text_effect = "none"
texture = { solid = "#000000" }
border = { width = 1, color = "#191919" }
padding = [8, 14, 8, 13]
corner_radius = 5
```

**What changed in the conversion.**
- `window.font.effect: none` was there only for fluxland's clock-format
  dialog. Dialogs are now client windows, so it goes away.
- The tray tooltip settings became the `tooltip` element, which covers every
  tooltip (00 §5).
- `bevelWidth: 0` and `toolbar.shaped: false` are the defaults.

---

### 10.3 Interface variants, and which outputs and workspaces show them

**An interface variant is all a person sets once to suit themselves and keeps
when they change style, under a name:** the titlebar's buttons, whether frames
have a resize handle, window opacity, what the taskbar shows and where, menu
icons, the snap picker and blur. As a style variant (§10.4), it names no output,
so it suits any, on any machine:

```toml
[interface_variants.compact]
taskbar = { edge = "top", auto_hide = true }
[interface_variants.tv]
parent = "compact"
windows = { frame = { handle = false } }
```

- Its settings are `windows.frame.titlebar_buttons`, `.handle` and `.icon`,
  `windows.focused_alpha`, `.unfocused_alpha` and `.snapping.layout_picker`,
  `taskbar.edge`, `.rows`, `.auto_hide`, `.widgets` and `.clock.format`,
  `menus.icons`, `.window_icons` and `.infer_icons`, and `blur.enabled`. They are
  in variants alone: no other table of `settings.toml` has them.
- **`built-in` is a variant too,** always there and never changed: how vaht
  comes. Every output shows it until told otherwise.
- **One can have another as its `parent`,** and has from it every setting it
  leaves out; without one, from the built-in one. A change of a variant shows in
  all that have it from it. A setting that is a table
  (`titlebar_buttons`, `left` and `right`) is said whole. One that is its own
  parent, in however many steps, is refused.
- Names, and one that is named and not there, are as for style variants (§10.4).
- `vaht interface rename-variant`, `remove-variant [--use-parent]` and
  `absorb-parent` do what those of `vaht style` do (§10.4).

**The `interface` table says which is shown where, and nothing else:** for every
output on every workspace, and for a workspace, an output, or an output on a
workspace:

```toml
[interface]
variant = "compact"
[interface.workspaces.2]                 # every output, on workspace 2
variant = "built-in"
[interface.outputs.DP-2]                 # DP-2
variant = "tv"
[interface.outputs.DP-2.workspaces.2]    # DP-2, on workspace 2
variant = "compact"
```

An output shows the variant of the narrowest scope that names one, and is named
by connector or by make and model, as for its look (§10.4): its own on the
workspace shown, its own, the workspace's, then every output's. A taskbar follows its output on the
workspace shown, made anew when switching workspaces changes its settings; a
window's frame, opacity and blur follow the output whose look it has (the
one showing most of it); a menu follows the output it opens on, and the
layout picker the output being dragged on. A program is told vaht blurs if
any output does.

An output profile may carry its own: `interface`, as `settings.toml` has it
(`interface = { variant = "compact", outputs = { DP-2 = { variant = "tv" } } }`),
which replaces all of the settings' `interface` table while it is in use. The
variants stay the settings' own, and every profile can name them. Changes of
what is shown, made while such a profile is in use, last until it is left, as a
carried look's do (§10.4).

The root menu's **vaht ▸ Interface** (the `interface` list) has the variants, the
one shown checked, with submenus for the menu's output and workspace as the
`styles` list has (§10.4), then each setting of the one in effect where the
menu is.

- A choice changes that variant wherever it shows. The built-in one cannot be
  changed: a choice makes a variant with it, called `custom`, and names it there
  instead.
- **Titlebar Buttons** offers two arrangements of every button (buttons on
  the right, as Windows has them; buttons on the left, as macOS has them) and a checkbox for each button. `windows.frame.titlebar_buttons`
  is one table, so each choice is one change.
- Each choice leaves the menus open so several can be tried. **Reset All to
  Those of** the parent, or **to Defaults**, takes out all the variant says itself.
- Each is a change of the settings in place, as `set-setting` makes, until
  `save-settings`.

### 10.4 Looks: style variants, and which outputs and workspaces show them

**A style variant is all there is to choose of an appearance, under a name:** a
style, choices of its options, and the GTK theme of vaht's own windows
(`dialog_theme`). It names no output, so it suits any, on any machine:

```toml
[style_variants.classic.main]
style_options = { font = "Adwaita Sans", shading = "deep" }
[style_variants.classic."red tint"]
parent = "main"
style_options = { palette = "crimson" }
```

- **Each style as it comes is a variant too,** always there and never changed.
- **One can have another of its style as its `parent`,** and has from it every
  option, and the `dialog_theme`, that it leaves out; without one, from the
  style as it comes. A change of a variant shows in all that have it from it.
  An option it names is its own, the style's default included. One that is its
  own parent, in however many steps, is refused.
- Messages call it by its style and name: `classic (red tint)`. A name has no
  quotation mark, backslash or control character, and no space at its ends.
- Variants are the settings' own: every output profile can name them, and no
  profile replaces them.
- One that is named and not there is a problem (§3), and the style is shown as
  it comes.
- `vaht style rename-variant <style> <name> <new name>` renames one in the
  settings and in every profile that names it. The new name is written first and
  the old one taken away last, so all that names it names one that is there
  even if vaht is stopped between. `vaht style remove-variant <style> <name>`
  removes one, and is refused while something uses it, saying what; with
  `--use-parent`, outputs, workspaces and profiles that show it show its parent
  instead, and a variant whose parent it is takes on all it had from it, and
  its parent, so it looks as it did. `vaht style absorb-parent <style> <name>`
  does that last to one variant and leaves its parent as it is: the variant no
  longer has anything from it, and has its parent. All three
  write the files at once, and are refused while changes are unsaved.

**A look says which is shown where, and nothing else.** `style` and
`style_variant` (without it, the style as it comes) are for every output on
every workspace. Another may be named for a workspace (by number), for an
output, and for an output on a workspace:

```toml
style = "classic"
style_variant = "main"
[workspace_styles.2]            # every output, on workspace 2
style = "nord"
[outputs.DP-2]                  # DP-2
style = "classic"
style_variant = "red tint"
[outputs.DP-2.workspaces.2]     # DP-2, on workspace 2
style = "mine"
```

**An output's own comes first.** An output shows its own for the
workspace, else its own usual one, and only without either, every output's for
the workspace, else the common one. So `DP-2` above stays `classic (red tint)`
on every workspace but 2. An output given only `workspaces` shows what every
output does on the others. `style_variant` without `style` is of `classic`.

**An output is named by its connector or by its display.** `[outputs.DP-2]` is
whatever is on that connector, on any computer that reads the file.
`[outputs."Dell Inc. DELL E2416H"]`, the display's make and model as `vaht
outputs` lists them, is that display on any connector, and every other one that
is the same. Where an output has both, its connector's table comes first, and
what that leaves unsaid is its display's. The wallpaper's and the interface's
`outputs` tables are the same. The Output settings window, the menus and
`set-style` write the display's, and a connector's only where it has a table
already, another display connected is the same, or the display does not say what
it is. A setting named by its key is written where the key says.

A connector's can be asked for too: `set-style --connector DP-2`, and in the
window "An output's own is for: Its connector, with any display", which stands
by the workspace on the Style, Wallpaper and Interface tabs while an output's
display tells it from the others. It is how the window makes new choices, not a
setting, and is the display each time the window opens. A line of the window's
list that is a connector's while the display's are chosen says so, "DP-2 (the
connector)".

A window has the look of the output showing the most of it and of *its own*
workspace (one on every workspace, of the one shown), so switching workspaces
redraws and moves no window. The taskbar, menus and overlays have the look of
their output and the workspace shown. A window takes the style's sizes with
its colors: its content stays where it is while its frame changes around it,
and a maximized or tiled window is fitted again, to the room the taskbar of its
workspace's style leaves. vaht's own windows (dialogs, settings, Outputs) are
framed like any other.

`set-style <name>` sets the common style. `--output <connector>` and
`--workspace <number>`, each as often as wanted, set the choice of each output
named on each workspace named instead. An output may also be named by its
display, in quotation marks. `--connector <connector>` in place of `--output`
names whatever display is on it. `--style-variant <name>` names a variant of the
style, and `--match-wider` in place of the style has them name none, and match
the next choice again.

The `styles` list has each style, with its variants after it, for every output.
Before them are a submenu for the menu's output ("Only this output (DP-2)", with
several outputs) and one for the workspace shown ("Only this workspace (2)",
with several workspaces), each with the same list, "Same as Default" first (or "Same on every
workspace"); the
output's has the workspace's in it, for that output on that workspace. The
variant each names is checked, or opens its options, a choice of which changes
the variant wherever it shows. One of a style as it comes, which cannot be
changed, makes a variant with that choice, called `custom` (menus have nowhere
to type a name), and names it there instead. Like any menu choice, these are
changes in place until `save-settings`.

The Global settings window does not choose the style: the line along its top says
the style, wallpaper, interface and layout are chosen in the Output settings window, whose
Style tab chooses it for every output and workspace, or for one of either,
and edits the style variants.

An output profile may carry a look: `look`, with the keys `style`,
`style_variant`, `workspace_styles` and `outputs`, which together replace all of the settings' while that profile is in
use. A profile without one changes nothing.
Style changes made while such a profile is in use (menu, Output settings window,
`set-setting`) last until it is left: `save-settings` does not write them, and
only saving the profile in the Output settings window keeps them, in the profile.
Going back from a tried profile takes its look back too.

A profile may likewise carry `wallpaper`, written as `[wallpaper]` is, which
replaces all of the settings' wallpapers (every output's, and each output's and
workspace's) while it is in use, and `interface` (§10.3). A profile may carry a
look, wallpapers, interface variants, any of them or none; each part it carries is laid over the settings and each it does not is
the settings' own, so a change of a part it does not carry is an ordinary change
that `save-settings` writes. The Output settings window's Profile tab has an "Own
wallpaper" check box, and its Wallpaper tab edits the profile's own.

Each distinct choice is read once, when the configuration is applied
(`config/looks.rs`); each output's area on each workspace carries its look's
identity and sizes (`OutputArea::look`, `WorkspaceAreas`), which a window
keeps while it is there.

`dialog_theme` is part of a style variant, beside `style_options`: the GTK
theme vaht's own windows (GTK 4) are drawn in. `match_system`, the default, is
the desktop's theme, and its dark or light preference, as every GTK program
has them; a theme's name (`Adwaita`,
`HighContrast`, or the name of a theme with a `gtk-4.<minor>` directory in
`~/.local/share/themes`, `~/.themes` or `/usr/share/themes`) is that theme,
for vaht's windows alone. The Style tab lists those GTK 4 can use. An
open window follows changes.

### 10.5 Options: choices a style lets people make

A style can offer named choices, such as a color palette or a size, so one file
serves many looks. It declares each **option** under `[options.<option>]`:

```toml
[options.scheme]
label = "Color palette"            # optional: what to call it for people
default = "graphite"               # required, and written inline (below)
[options.scheme.graphite]          # a choice: a table of variables
face = { gradient = "vertical", from = "grey30", to = "grey5" }
line = "grey60"
[options.scheme.blue]              # the style's own, partial: leaves `line` out
face = { gradient = "vertical", from = "#3355aa", to = "#0a1a44" }
[options.scheme.green]
file = "green.toml"                # a choice in a file beside the style

[options.size.medium]
bar = "1lh + 2 + 6"

[window.titlebar]
texture = "$face"                  # a value that is "$name" is the variable's value
border = { width = 1, color = "$line" }
height = "$bar"                    # `$name` inside text is the variable's text
```

- **Variables.** A choice is a table of variables; their values may be
  anything a style value can be (a color, a texture, a length, a font, a
  border). A property whose whole value is `"$name"` takes the variable's value;
  `$name` inside text (`"1lh + $pad"`) is replaced by the variable's text,
  which must be text or a number. Names are letters, digits and `_`, and not
  start with a digit. Each variable belongs to one option, and a variable a
  property uses that no option defines is an error at its line.
  A variable's value may itself use variables, of its own option or another
  (`face = { gradient = "vertical", from = "$light", to = "$dark" }`): a
  choice that gives `light` anew changes `face` too. Variables that lead back
  to themselves are an error naming the circle.
- **The default choice is inline**, so a style loads with no other file: that
  is what the variables are when nothing is chosen, and it is the vocabulary
  of the option (a choice only takes the variables the default choice defines).
- **Where a choice comes from.** For the choice made, lowest to highest: the
  default choice; the style's own choice of that name (a table in the file, or
  `file = "name.toml"` beside the style, a table of variables); then the library
  of choices shared by every style, `options/<option>/<choice>.toml`, in
  `/usr/share/vaht/options` and then the configuration directory. So a choice
  that leaves variables out keeps the default's, a choice file made for the
  option `scheme` works with every style that declares `scheme` and uses the
  same variable names, and a file of yours replaces a style's own choice of the
  same name.
- An option may say `checkbox = "Menus"`: with exactly two choices it is then
  one checkbox in the `style-options` menu, checked when its second choice (not
  the default) is chosen, or the one `checked = "<choice>"` names, and
  independent of every other. A group (`group = "Menus"`) holds its options in
  one submenu, checkboxes and lists alike, groups in the order of their options' `order` numbers (an option that
  says none comes after those that do, by name). The
  default style has its two global checkboxes loose (Text Outlines, checked as
  it is on, and Softer Gradient Shading) and groups the rest by the part of the
  look they are for (Taskbar, Focused windows, Unfocused windows, Menus, Attention windows) and
  Sizes. The `styles` list opens this list from the style in use, as its
  submenu; the list ends with "Reset options to the style's own".
- A choice that does not exist, or cannot be read, is noted as a problem
  (against its own file) and the option's default is used. Options are listed
  sorted by name, each with its default choice first.
- **Choosing.** A style variant's `style_options = { palette = "blue", taskbar_size =
  "large" }` makes a choice for each option it names; an option left out is as
  the variant's parent has it (§10.4), in the end its default.
  `set-setting style_variants.classic.main.style_options.palette blue` (and the
  `style-options` menu list, a submenu of choices for each option of the style in use, the one in
  effect checked, which leaves the menus open as `styles` does) change it in
  place until `save-settings`. `vaht config files` lists each option's choices,
  the one in effect marked `*`, and the `ConfigFiles` reply carries them
  (`style_options`). A choice is listed with the default first and
  a line under it, as the styles are. Unsetting a variant's `style_options` puts every
  option back at once: the first item of the `style-options` list
  ("Reset options to the style's own") and the button of that name on the Outputs
  window's Style tab do it.
- A style's own choice files go in a directory of their own (`styles/<style>/
  green.toml`, named `file = "<style>/green.toml"`), not beside the style: a
  `.toml` directly in `styles/` is a style. The directories under `options/` and
  `styles/` are watched, so editing a choice file restyles open windows.
- **An option may take its choices from another's.** `library = "palette"`
  reads the choice files of `options/palette` instead of its own directory;
  `follows = "palette"` makes the option's variables a copy of that option's,
  named after its `prefix` (`prefix = "fc_"` gives `fc_accent` for `accent`,
  and every `$name` of the palette's values is renamed the same), and its
  `match_taskbar` choice (any name), empty in the style, is whatever the followed option chose.
  The followed option's default choice (`graphite`) is a choice of the follower
  too. A follower whose default choice says colors instead of being empty
  keeps them, whatever the followed option chose (`attention_palette`'s
  `amber`). An option follows one that follows none.
- **An option may be a font.** `kind = "font"` makes an option of any font
  family there is, rather than of choices the style lists:

  ```toml
  [options.font]
  label = "Font"
  kind = "font"
  default = "DejaVu Sans"          # the style's own

  [taskbar]
  font = { family = "$font", size = 8 }
  ```

  Its one variable is called as the option is, and is the family's name.
  `style_options = { font = "Adwaita Sans" }` chooses one; a family that is not
  installed is drawn in the font fontconfig has in its place, as any other font
  is. It has a `label`, `group` and `order` like any option, and nothing else.
  A style may have several, such as one for titles and one for menus. The Style
  tab shows a button that opens GTK's window of fonts (a list to search, each
  family in its own letters, and a line to try it on); the `style-options` menu
  has the style's own, the one chosen, and the way to that tab.
- **The default style has twenty-one options.** Its look is five parts, each
  with its own palette, outline and shading: the *taskbar* (the bar, workspace,
  tray and clock; `palette`, default `graphite`), *focused windows* (a
  focused titlebar, title, buttons, border and handles, and the taskbar's
  focused entry; `focused_palette`), *unfocused windows* (the same, and the
  taskbar's other entries; `unfocused_palette`), *menus* (`menu_palette`) and
  *windows that want attention* (a titlebar, its title and buttons' backgrounds,
  and the taskbar's entry; `attention_palette`). The first three of those are
  `match_taskbar`, the taskbar's unless one is chosen, so one choice
  colors everything and any part may be another palette. The attention part's
  default is `amber`, a choice of the style's own and so offered only there: no
  other part's palette, and no change of them, alters it, and any palette may be
  chosen for it. A style with no `urgent` look of its own (an imported Fluxbox
  style, one you wrote) takes the built-in style's, and says its own in its
  `urgent` sections (`[window.titlebar.urgent]`, `[window.label.urgent]`,
  `[window.button.urgent]`, `[taskbar.window-list.entry.urgent]`). A focused face is the
  palette's `accent`, a gradient; the border of a focused window and of a menu
  is the accent too, and an unfocused window's is its own muted color. Each
  part's `<part>_outline` (`match_global`, `on`, `off`) and `<part>_shading`
  (`match_global`, `deep`, `soft`) defaults to the global `outline` (on) and
  `shading` (`deep`; `soft`, "Softer Gradient Shading", fades to the palette's
  muted `dark_soft` instead of its near-black `dark`). A menu's body is dark,
  in the palette's hue (`menu`: that of 20% of the accent over #141414, at the
  brightness of 6% of it), and the palette gives it its own selection (a tint
  behind the item, and a bright color for its text and marks). A menu's marks
  are always the modern ones, chevrons (`>>` on the item under the pointer)
  and a tick; a style may use the classic ones (`bullet = "triangle"`, `check
  = "box"`). Windows are square and menus rounded. A palette is the seven
  colors a tint sets (`dark`, `mid`, `light`, `dim`, `press_dark`,
  `press_light`, `menu`) with the soft forms `dark_soft` and `mid_soft`, and
  the colors made of them (`text`, `accent`, `on_accent`, `select_bg` and
  `select_text`, `halo`, the color of the text outline, and the rest of the
  list in `data/styles/classic.toml`), which a palette may give whole. Then
  `titlebar_size`, `taskbar_size` and `menu_size` (each `small`, `medium`, the
  default, and `large`, the taskbar also `xlarge`: the heights and font sizes
  of that part). `font` is the font of every text, DejaVu Sans unless chosen; a
  font's size may be a number or a sum written as text, `"8 + 2"`, the way
  lengths are.
- vaht installs the palettes in `/usr/share/vaht/options/palette/`: blue, teal,
  green, bronze, crimson, purple, slate, red, orange, cyan, indigo, pink and
  brown set the seven colors, so every part follows (`blue` is the muted frost
  blue of the Nord colors). A choice's table or file may say `group =
  "Blues"` (not a variable): the `style-options` menu and the Global settings window
  list the choices of a group together, the default first, then the choices in
  no group, then each group. Any style that declares `palette` with the
  variables of the default style can take them.
- `vaht import fluxbox` writes styles without options; `fluxbox-style` folds
  variants into options (§11).

## 11. `vaht import`

```
vaht import fluxbox  [--from ~/.fluxbox] [--to ~/.config/vaht] [--force]
vaht import fluxbox-menu [FILE] [--name NAME] [--preview]
vaht import fluxbox-style <path>... [--to ~/.config/vaht/styles] [--force] [--notes]
                          [--separate] [--options base,accent]
```

- **There is one importer, for the Fluxbox format (decided).** fluxland was
  never released, so it gets no import path of its own. My fluxland setup is
  converted with `vaht import fluxbox --from ~/.config/fluxland`:
  - its files are in the Fluxbox format;
  - the importer follows the file paths in `init` (`session.keyFile`,
    `session.appsFile`, `session.menuFile`, `session.styleFile`, and so on),
    so the fluxland directory layout needs nothing special;
  - the few keys and actions my fork added to that format (`SnapStep`,
    `snapLayoutPicker`, `systray.*`, `session.output.*`, `session.xwayland.*`,
    `PseudoTransparent`, `FocusProtection`, `RunDialog`) are understood as
    extensions of it.

- **`fluxbox-style` converts styles alone.** It reads and writes nothing but
  styles: no `init`, keys, menus or `settings.toml`, so it cannot disturb the
  rest of a configuration. Each path is a style file, a style directory (one
  holding `theme.cfg`), or a directory of styles, which is searched through,
  nested directories included: a file in it counts when it reads as a Fluxbox
  style (a line setting a `window.`, `toolbar.` or `menu.` resource), so a
  `README` is left alone. A style `Name` (or `Name.style` or `Name.cfg`, or a
  directory `Name/`) becomes `<to>/Name.toml`, `--to` being a directory, by default the
  configuration directory's `styles`. Nothing is replaced without `--force`
  (so a second run over the same styles leaves the ones already there alone),
  a style that fails does not stop the others, and each is read as vaht reads
  a style before it is written. One style prints every line not converted;
  several print how many, and `--notes` lists them. Two styles of one run with
  the same name are not both written. Choosing the result is `vaht config set
  style Name`.
- **Variants fold into options.** Style authors ship one style in many colors
  as many files: `Accents-blue_red`, `Accents-blue_pink`, ..., or a style
  and its `Name-Sakura` and `Name-Bubbles`. Converted one by one they are
  hundreds of styles that differ in a few values, so a family is folded into
  one style whose options choose those values (§10.5). A family is the
  styles of one directory whose names share a start and differ by parts
  joined with `_` (each part an option: `blue_red` is the choices `blue` and
  `red` of two options, named `variant_1` and `variant_2`, or by `--options`),
  or a style and the `<style>-<word>` styles beside it (one option, `variant`,
  the style itself the choice `original`). The values that differ become
  variables, one for each set of values that change together; when they are
  all colors the variables are the option's shades, from the darkest
  (`base_1` ... `base_4`), and otherwise they are named for where they are
  used. It folds only when it holds: the styles are the same but for values,
  and each value that differs follows one part of the name alone (one that
  follows two cannot be said by options), or they stay the separate styles
  they were. Each choice is every file's value, so the fold gives every
  variant back, and the pairs that never were a file besides. `--separate`
  keeps every variant a style of its own.
- **Built so far:** `init` to `settings.toml`, `keys` to `bindings.toml`,
  `apps` to `rules.toml`, and the style `session.styleFile` names (a file,
  or a directory with `theme.cfg`) to `styles/<name>.toml`. What `init` sets
  that is presentation (the toolbar, the window buttons, ...) goes to
  `settings.toml` with the rest, which also names the converted `style`.
  A `button.<name>` in `toolbar.tools` becomes the taskbar button of that
  name (§3.2): its `label`, and its `commands`, split at colons as Fluxbox
  splits them (two together are one, so only a space between them leaves a
  mouse button blank), for the left, middle and right buttons and the wheel
  up and down. A button with no label is left off, as Fluxbox leaves it, and
  a command that is more than actions (a toggle, a repeat) is reported.
  Every setting, binding or pattern vaht lacks is reported as "not in vaht
  yet", so importing again as features arrive picks them up. The first
  wallpaper `startup` sets with `swaybg`, `feh --bg-*` or `fbsetbg` becomes
  `[wallpaper]` (`$HOME` written `~`). The rest of `startup` is
  reported, to be put in the `autostart` script by hand. Commands are translated by
  `FluxboxCommand`. A sequence loses the parts vaht drops on purpose
  (`ActivateTab`), but a part vaht lacks for now leaves the whole binding
  out.
- **The menus convert to `menus.toml`:** `session.menuFile` becomes
  `[menu.root]` and `session.screen0.windowMenu` becomes `[menu.window]`; each
  `[submenu]` becomes its own `[menu.<name>]`, named from its label and kept
  unique, and `[include]` files are read in place. A submenu with nothing
  vaht can show is left out. Vaht's own window and workspace menus are
  written where the source has none.
- **Restart converts to `reload`:** fluxland's `Restart` and `[restart]`
  reload the configuration; one naming another window manager to start is
  reported.
- **The styles menu converts:** `[stylesdir]` and `[stylesmenu]` become
  the `styles` list, which shows vaht's styles (the directory is reported).
  Choosing one runs `set-style <name>`, which uses the style at once
  without writing anything. The change outlasts reloads, until
  `settings.toml` is edited to name a style itself; `save-settings` writes
  it there (`style = "<name>"`, the rest of the file kept as it was).
- **The title dialog converts:** `SetTitleDialog` and the window menu's
  `[settitledialog]` become `set-title-dialog`, which shows the window's
  title to change (`vaht-dialog title --window <id>`); `SetTitle` becomes
  `set-title`, and `set-title` alone gives the program's title back.
- **The command dialog converts:** `CommandDialog` and the menu's
  `[commanddialog]` become `command-dialog`, a line for a vaht command.
  A command vaht refuses keeps the dialog open, with the reason in its
  title. Tab completes the action's name, then its first argument, from
  what vaht knows (its words, such as `maximize horizontal`, and the styles,
  profiles, outputs, menus, key modes and settings there are), as `vaht
  complete "<line>"` prints them; Up and Down go through the commands run
  before, kept in `~/.local/state/vaht/command_history` as the run dialog
  keeps `run_history`.
- **The run window converts to the run dialog:** `RunDialog`, and `Exec
  fbrun` or `Exec fluxland-run`, become `run-dialog`; their options are
  reported, since the dialog is vaht's own window (drawn by the toolkit of the
  Global settings window, not by the style) and rules place it.
- **The toolbar converts to `[taskbar]`:** its placement, tools, `maxOver`,
  `strftimeFormat`, `iconbar.mode` (a client pattern) and
  `iconbar.iconWidth`; settings that already ask for what vaht does are
  accepted silently.
- **How a style converts.** Each vaht element in each state gets what
  Fluxbox would give the resources behind it, looked up as Xlib's resource
  manager does (wildcards, tight before loose bindings) and through
  fluxland's fallback chains (`window.label.focus.font`, then
  `window.font`). The style is then written as the fewest layers that give
  every element exactly that, which a test checks against vaht's own
  resolver. Padding, borders and bar heights are written per element only.
  Colors keep their X11 names. Pixmaps, interlacing and the gradients vaht
  lacks are reported; `ParentRelative` takes the parent element's texture.
- It never overwrites an existing file without `--force`, and never touches
  the source.
- It writes only keys that differ from vaht's defaults, with a header comment
  naming the source.
- It prints a report of every source line it dropped, and why: tabs, slit,
  ignored settings, unsupported pattern features.
- It converts fluxbox styles (resource cascade, X11 color names, XPM and other
  pixmaps to PNG beside the style).
- `vaht config check` runs on the result before it reports success.

---

## 12. IPC

vaht listens on a Unix socket beside its Wayland one:
`$XDG_RUNTIME_DIR/<WAYLAND_DISPLAY>.vaht.sock`. Every program it starts
finds the path in `VAHT_SOCKET`. The protocol is one JSON object per line
in each direction. A client writes a request and reads one reply for it,
in order. The types live in the `vaht-ipc` crate, which `vaht`'s commands that
ask the running vaht and the dialogs use too.

| Request | Fields | Reply |
|---|---|---|
| `{"request":"version"}` | | `{"reply":"version","version":"0.1.0"}` |
| `{"request":"diagnostics"}` | | `{"reply":"diagnostics","version":"0.1.0","backend":"drm","is_lid_closed":false,"backlight":"nvidia_0","xwayland_display":":0"}`; what `vaht doctor` asks, with `outputs`: `backend` is `drm`, `winit` or `headless`; `backlight` and `xwayland_display` are `null` without one |
| `{"request":"run","command":"workspace 2"}` | `command`: in any form of §4; `on`: `"focused"` (the default), `"under-pointer"`, `{"id":7}`, `{"match":{…}}` (the topmost window matching) or `{"every-match":{…}}`, a match being a window matcher (§5) that may also have `id`, `pid` and `output` | `{"reply":"ran","windows":[7]}`, the windows it ran on; of several commands or windows each is run, and the answer tells of the first that did nothing: an error when the action has nothing to act on (no focused window, no workspace of that number, no such menu) or fails, saying which; bound to a key, the same only leaves a line in the log |
| `{"request":"windows"}` | `match`: only the windows matching, as in `run` | `{"reply":"windows","windows":[{"id":1,"title":"…","app_id":"kitty","workspace":1,"is_focused":true,"output":"DP-1","area":{"x":0,"y":0,"width":800,"height":626},"content_area":{"x":1,"y":25,"width":798,"height":600},"placement":"floating","layer":"normal","alpha":255,"pid":4242,"is_x11":false,"is_minimized":false,"is_shaded":false,"parent":null}]}`, topmost first; `workspace` is `null` for a window on every workspace; `area` is with the frame, as `move-to` takes it, and `content_area` without, as `resize-to` does; `placement` is `floating`, `maximized`, `maximized-horizontally`, `maximized-vertically`, `tiled` or `fullscreen`; `alpha` is the opacity it has now, as `set-alpha` takes it; `pid` is its program's process, `null` if unknown; `toplevel_identifier` is what `ext_foreign_toplevel_list_v1` calls it, and `x11_window` its X11 id, left out for others; `tag` (the program's name for the window), `description` (what it says the window is for), `is_unresponsive` and `wants_attention` are there only when set |
| `{"request":"wait-window","match":{…}}` | `until`: `open` (the default) or `closed` | `{"reply":"windows","windows":[…]}` once a window matches, with those that do, or once none does; at once if that is so already. The reply waits, and a client that has waited long enough closes its connection |
| `{"request":"pointer"}` | | `{"reply":"pointer","x":640,"y":400,"output":"DP-1","window":7}`: `window` is the one under it, its frame included, `null` over anything else and while the session is locked |
| `{"request":"move-pointer","to":{"x":"50%","y":10,"within":{"window":{"id":7}}}}` | `to`: `x` and `y`, each in logical pixels or a share (`"50%"`), and what they are `within`: `"layout"` (the default), `{"output":"DP-1"}`, `{"window":…}` (as `on` of `run`; with its frame) or `"pointer"` (where it is now); `over_milliseconds`: at once when absent; `holding`: a button (`left`, `middle`, `right`, `back`, `forward`) held from the start until it is there | `{"reply":"done"}` once it is there. A place on no output is the nearest that is. One move at a time; if the client goes, the pointer stops and the button is let go |
| `{"request":"press-pointer","button":"left"}` | `button` | `{"reply":"done"}`; it stays pressed until `release-pointer`, or the session locks |
| `{"request":"release-pointer","button":"left"}` | `button` | `{"reply":"done"}`, or an error if no client pressed it |
| `{"request":"scroll-pointer","notches":3}` | `notches`: down, or up if negative | `{"reply":"done"}` |
| `{"request":"workspaces"}` | | `{"reply":"workspaces","workspaces":[{"number":1,"name":"…","is_current":true,"window_count":2,"wants_attention":false,"last_focused_window":7}]}`; windows on every workspace count for none |
| `{"request":"status"}` | | `{"reply":"status","status":{"key_mode":"default","keyboard_layout":"English (US)","is_caps_lock_on":false,"is_num_lock_on":true,"is_locked":false,"is_lid_closed":false}}` |
| `{"request":"tray"}` | | `{"reply":"tray","items":[{"number":1,"id":"nm-applet","title":"Network","tooltip":null,"pid":4242,"has_menu":true,"wants_attention":false}]}`, from the left; `number` is what `activate-tray-item` and `tray-item-menu` take |
| `{"request":"input-devices"}` | | `{"reply":"input-devices","devices":[{"name":"Logitech G502","vendor_id":1133,"product_id":49291,"kinds":["keyboard","pointer"]}]}`; `name` is what `[input.device."<name>"]` takes, and a kind is `keyboard`, `pointer`, `touchpad`, `touch`, `tablet-tool`, `tablet-pad`, `gesture` or `switch`; none when vaht runs in a window or headless |
| `{"request":"wallpaper-previews"}` | | `{"reply":"wallpaper-previews","previews":[…]}`: a copy at most 480 pixels wide of each wallpaper vaht has painted for an output there is, each with `wallpaper`, `output_pixels`, `preview_pixels` and `path`: a file of premultiplied RGBA beside the socket, kept until previews are asked for again. A wallpaper not shown since vaht started is not painted and not listed, nor is a centered or tiled one painted at another scale than its output's |
| `{"request":"style"}` | `style`, `style_options`, `output` | `{"reply":"style","style":"classic","elements":{…}}`: a style with every option applied. `elements` is each element's look when focused, keyed as a style file writes it, with what differs in another state under that state's name. Without `style`, the style in use: every output's, or `output`'s. `vaht style show [<name>] [--option <name>=<choice>] [--output <connector>]` |
| `{"request":"frame-preview","size":[320,200]}` | `size`: with the borders, in logical pixels; `style`, `style_options` and `output` as `style` takes them, but `output` may come with a `style`, for its interface variant, and one not connected counts as every output; `title`; `scale`, from 0.5 to 8, 1 by default, for a picture at most 4096 pixels across and down; `is_focused`, true by default | `{"reply":"frame-preview","path":"…","content":{"x":1,"y":22,"width":318,"height":177},"complete_size":[90,46]}`: a window's frame painted without a window, as a PNG beside the socket, clear where the content goes: `content`, in logical pixels; `complete_size` is the smallest it can be with nothing left out. The file is written over after 63 more, so read it at once. The titlebar shows a stand-in icon where windows show theirs. Its buttons, and the icon, are left out where they would leave less than a fourth of it, and the handle where the content would have less than half the height with it. An error if the frame leaves no room for content |
| `{"request":"edit-style-variant","edit":{"edit":"rename","style":"classic","from":"red tint","to":"crimson"}}` | `edit`: `rename`, or `remove` with `style` and `name` (§10.4) | `{"reply":"done"}`, the files written and read again; or an error while changes are unsaved, or, for `remove`, while something starts from it |
| `{"request":"dialog-theme"}` | | `{"reply":"dialog-theme","theme":"match_system"}`, or a theme's name: the GTK theme a window of vaht's is to be drawn in on the output where the asking program's window is (where the pointer is, while it has none), as `dialog_theme` says. Subscribed to (`dialog-theme`), each subscriber is sent its own, whenever it changes |
| `{"request":"background-work"}` | | `{"reply":"background-work","pending":0}`: how many jobs vaht has running on threads of its own (icons being found, wallpapers being painted). Subscribed to (`background-work`), it comes at once and whenever the count changes, so a client waits for `0` rather than asking again |
| `{"request":"subscribe","events":["windows","workspaces"]}` | `events`: any of `windows`, `window-changes`, `workspaces`, `outputs`, `config`, `brightness`, `status`, `tray`, `input-devices`, `dialog-theme`, `background-work` | `{"reply":"done"}`, then each list at once and whenever it changes, as `{"event":"windows","windows":[…]}` (and `workspaces`, `outputs` with `profile`), the same fields as the reply to asking for it; a client is sent a list only when it differs from the one it was last sent, so the windows come again and again while one is moved. `window-changes` is `{"event":"window-changes","opened":[…],"changed":[…],"closed":[3]}`: every window as opened at first, then whole those that opened or changed and the ids of those that closed, but not how they are stacked |
| `{"request":"outputs"}` | | `{"reply":"outputs","outputs":[{"connector":"HDMI-A-1","make":"…","model":"…","serial":"…","is_enabled":true,"is_primary":true,"mode":{"width":1920,"height":1080,"refresh_millihertz":60000},"position":[0,0],"scale":1.0,"vrr":"fullscreen","hdr":false,"is_scanned_out":false}]}`, on and off, in the order found, with the `modes` each offers and its `preferred_mode` and `transform`; `mode` is `null` for an output off; `is_scanned_out` is true when its last changed frame was a program's own buffer shown with no copy |

- **Errors are replies:** `{"reply":"error","code":"no-window","message":"…"}`
  for a request that is not understood, names an unknown field, or cannot be
  carried out. `code` is `no-window` (there is no window it means),
  `not-understood`, `refused` (`allow_commands` is off) or `failed`; the
  commands exit with 1 for the first and last, 2 and 3. 3 is also no vaht.
- **What did not change costs little:** a list is written out only when it is
  not as it was last sent, or a new client is to have it.
- **Nothing is held for a client:** a line longer than 1 MiB, or replies
  left unread past 4 MiB, drop the connection.
- **The commands that ask the running vaht** are on the command line, with no
  prefix: `vaht run workspace 2`,
  `vaht run -` (each line of standard input, over one connection),
  `vaht windows`, `vaht wait-window`, `vaht pointer` (and `vaht pointer move`, `drag`, `click`, `press`, `release` and `scroll`), `vaht workspaces`, `vaht outputs` (each
  output with the `match` lines to paste into `outputs.toml`),
  `vaht version`, `vaht subscribe windows workspaces outputs`
  (each list as it changes, until vaht stops; `window-changes`, `config`, `brightness`,
  `status`, `tray`, `input-devices` and `background-work` can be subscribed to
  as well); `--json` prints the reply,
  or each event, as sent. `vaht config check` and `vaht config schema` need
  no running vaht.
- **Whatever can be asked has a command**, but for what is only between vaht and
  one of its own windows. A test (`arguments/completeness.rs`) fails when a
  request, a list to subscribe to or a file has none, or when the guide for
  scripts, `docs/scripting.md`, shows a command vaht does not take.
- **`vaht config`** reads and changes all five files as vaht has them, for the
  settings windows and for scripts, a key at a time or whole: `files` (what can be read, whether each
  has changes made in place and not written, and the styles there are),
  `schema [file]` (JSON Schema, draft 2020-12, of the file: every key with
  its type, its doc comment as `description`, its default, enum values and
  ranges; the ranges are the constants vaht's own validation uses), and
  `get [key]` (what the file says now, a `key = value` line each, `*` marking
  the keys changed in place; with a key, its value alone; `settings.toml`'s
  defaults are filled in; `--json` gives the value, the defaults and the
  changed keys as data). Reads are open to every client, as `windows` is.
  Edits are made in place and run at once: `set <key> <value>` (the value
  is JSON, or a bare word taken as a string) and `unset <key>` (the key is
  left out of the file when saved, so it is the default again). Those three
  are about `settings.toml` unless `--file` names another. `save [file]`
  writes the changes into the files, keeping their comments and layout, and
  `revert [file]` drops them, so the files run as they say; both are about
  every file without one. A change to `outputs.toml` does what changing the
  file does: it does not arrange again the outputs there are. Saving a
  profile, or choosing its look, writes the file at once and leaves what
  waits to be saved waiting. The
  `config-edit` request takes a list of edits and makes all of them or none:
  vaht checks the whole configuration with them made, and a refusal says
  which setting and why. A key is written as `set-setting` takes it:
  `focus.model`, or `input.device."My Mouse".accel_speed` where a part is
  not a plain word (one grammar, `vaht_ipc::ConfigPath`). Changing is a
  command, so `[ipc] allow_commands = false` refuses it except from vaht's
  own dialogs and the Global settings window. `vaht subscribe config` sends each file's state whenever
  vaht runs a new configuration (an edit, a save, a revert, a file changed
  on disk), with a counter so a refresh is never mistaken for the last one.
- **A definition** is what one or more of the files are to say, as one text
  in TOML or JSON: each file's keys under its name (`[settings.focus]`,
  `[bindings.keys]`, `[[rules.rule]]`), or with `--file`, one file's own keys
  as the file is written.
  - `vaht config export [file]` prints one: the configuration as it runs, with
    the files' comments, or in JSON with `--json`. With a file it prints that
    file's own text; `--directory` writes each file under its own name, over
    none already there.
  - `vaht config apply <file, directory or ->` makes the configuration say what
    one does, in place, and lists each key changed with what it said and what
    it says. All of it is made, in every file it names, or none of it. What it
    does not name stays, so applying it again changes nothing. A list is one
    value: the rules in a definition are put in the place of those there. In
    JSON, `null` puts a key back to its default.
  - `--replace` makes each file it names say nothing else; files it does not
    name stay. `--dry-run` lists what would change and changes nothing, so it
    also tells whether vaht would take it.
  - `vaht config diff [file]` lists what is changed in place and not written.

  The requests are `config-export`, `config-apply` (`definition`: a file's name
  to its keys; `extent`: `part` or `whole`; `is_dry_run`) and `config-diff`.
  A dry run is a read, so any client may ask for one.
- **`vaht outputs`** lists the outputs, `modes <connector>` the modes one
  offers, and `set <connector>` changes how one is set up: `--on` or `--off`,
  `--mode 1920x1080@60`, `--position X,Y`, `--scale`, `--transform`,
  `--primary`, `--vrr` and `--hdr`. What is not said stays as it is. `arrange`
  takes several outputs' changes as one step (`arrange-outputs`: a list of
  `OutputChange`). With `--revert-after <seconds>` the outputs go back unless
  `vaht outputs keep` comes first; `revert` goes back now. A change lasts until
  the outputs are set up again; it is kept as a profile.
- **`vaht profiles`** lists the output profiles; `apply <name>` applies one,
  with `--revert-after` too, and `save <name>` saves the outputs as they are as
  one. `show` prints them as JSON, `put` makes one of such JSON, and `set
  <name> <key> <value>` and `unset` change a key of one. `rename`, `remove` and
  `move` do what they say. The file is written at once, keeping its comments,
  and only if vaht can apply the profile (`edit-profiles`).
- **`vaht status`** prints the key mode, the keyboard's layout, Caps Lock and
  Num Lock, and whether the session is locked and the lid closed; **`vaht
  tray`** lists the tray's items and **`vaht input-devices`** the input devices.
- **`vaht actions`** lists every action (§4) with what it is given and what it
  does, or with `--json` as data. It needs no running vaht.
- **`vaht brightness`** prints how bright the backlit screen looks; `vaht run
  brightness up`, `down` or `set 40` changes it.
- **`vaht style options [name]`** lists a style's options and their choices;
  `vaht config set style_variants.<style>.<variant>.style_options.<option>
  <choice>` makes one in a style variant.
- **`vaht style preview <file> [name]`** saves a picture of a window's frame in a
  style, as PNG (`-` for standard output), clear where the content goes:
  `--option name=choice`, `--title`, `--size 320x200`, `--scale`, `--unfocused`,
  and `--output` for the titlebar buttons and handle of an output. Asked for with
  `frame-preview`, whose reply names the file and says where the content goes.
- **`vaht style list`** lists the styles, and the files of choices styles share
  (named `palette/blue` for `options/palette/blue.toml`), with those in use and
  whose each is. `export <name>` prints one, `put <name> <file>` writes one from
  TOML or JSON (`-` for standard input), `set <name> <key> <value>` and `unset`
  change a key of one, and `remove` takes one of yours away
  (`style-files`, `style-file-read`, `style-file-edit`), and `rename-variant`,
  `remove-variant` and `absorb-parent` change the style variants
  (`edit-style-variant`, §10.4). Each is written at once
  and drawn with at once, and only if vaht can draw with it: a choice is tried
  with the styles that have its option. What came with vaht is never written:
  changing it makes a copy of yours, which removing takes back. A file in use
  that has none under it cannot be removed. The images and choice files a style
  keeps in a directory of its own are not among these; copy them there.
- **`vaht interface`** changes the interface variants: `rename-variant`,
  `remove-variant` and `absorb-parent` (`edit-interface-variant`, §10.3).
- **`vaht bindings`** reads and changes `bindings.toml` the same way: `list`
  (each binding's table, trigger and command), `set <table> <trigger>
  <command>`, `remove`, `rename <table> <from> <to>`, `add-mode`,
  `remove-mode`, `rename-mode`,
  `popup <mode> [--title <text>] [--show while-on|on-entry|never]
  [--label KEY=TEXT]...` (which says what the mode's popup says, in place
  of what it said, so none of them removes it; `list` prints each as a
  `key-mode-popup` line) and `restore-built-in`. A table is named as the file heads it:
  `keys`, `key_modes.<mode>`, `mouse.<context>` or `switches` (whose
  triggers are the four flips, so none is renamed). Each change runs at once
  if vaht can run the whole configuration with it, and is refused with the
  reason if not. `vaht config save` writes the changes, keeping the file's
  comments and order, and `vaht config revert bindings` drops them. With no
  `bindings.toml` the changes are made to the built-in file, which saving
  writes out whole with them in it. The requests are `bindings-read` and
  `bindings-edit`. `vaht bindings record` (`record-chord`) takes the next
  chord pressed, whatever it is bound to, and prints its name. Escape alone,
  or the keyboard's focus moving on, ends it with none.
- **`vaht pick-window`** (`pick-window`) waits for a click on a window and
  prints its application id (an X11 window's class) and title, tab separated.
  Until then the pointer is a crosshair; the click goes no further, nor does
  its release. Any key, a click on no window, the session locking or the asker
  going away ends it with none. One runs at a time, and a program that may not
  run commands may not pick. The Window rules window's "Pick a window" button
  uses it: the application id is filled in as an exact match, and the title is
  offered beside it with "Use title".
- **Two settings windows, divided by scope.** The **Global settings** window
  (`vaht-settings`) holds the settings that have one value for the whole
  session. The **Output settings** window (`vaht-outputs`) holds what can
  differ by scope (the default, an output, a workspace) and be bundled into
  an output profile: the outputs' layout, the style, the wallpapers and the
  interface variants, besides the profiles themselves and their audio. Both
  apply their changes at once; each says in its top line where the other's
  settings are.
- **The Bindings window** (`vaht-bindings`, the `bindings-settings` action,
  "Bindings..." in vaht's menu) lists what the keys, key modes and mouse
  buttons do, in the file's order, with a search over triggers and commands.
  Its Switches tab lists the lid and tablet mode flips, each with what it
  does or nothing.
  A binding picked is changed in the fields under the list: several triggers,
  a chord recorded from the keyboard or typed, the mouse's modifiers, gesture
  and button, the commands with completion, and whether a key repeats. The
  other forms of command are edited as the file writes them. Apply runs the
  change at once, or shows why vaht refuses it; Save and Revert are as in the
  settings windows, and *Restore built-in bindings* asks first. It is a
  client of `vaht bindings`' requests and holds no rules of its own about
  what a trigger or command means.
- **The Window rules window** (`vaht-rules`, the `rule-settings` action,
  "Window Rules..." in vaht's menu) lists the rules in order, each as which
  windows and what happens to them, beside the fields of the one picked: the
  matcher (taken from an open window, or by "Pick a window" and a click on
  one, if wanted) and every rule key, each with what it does. Alt+Up and Alt+Down move a rule. "Window Rules..." in a
  window's menu (`add-window-rule`) starts a new rule for its application.
  It is a client of `vaht rules`' requests; vaht checks every change.
- **The Menus window** (`vaht-menus`, the `menu-settings` action, "Menus..."
  in vaht's menu) lists the menus: the root, window and workspace menus
  first, then the file's others, then vaht's other built-in ones, each marked
  *changed* (the file's, in place of a built-in menu's) or *built in*. The one
  picked shows its name, title and items, each a line (Up, Down and Remove
  beside it), and the fields of the item picked: its kind (a command, a
  submenu, a window state, a list vaht makes, a pipe menu, the items of a
  built-in menu, a line, text, or any other form as the file writes it), its
  label and icon, and the commands with completion. Applying a built-in menu
  makes the file's copy of it; *Put back the built-in menu* takes the copy
  away. A menu a binding or taskbar button opens cannot be removed or
  renamed, and vaht says so. It is a client of `vaht menus`' requests; vaht
  checks every change.
- **vaht's notification appearance** (soft dark, rounded, a larger title,
  icons to 32 pixels) is installed and removed by a button in the Global
  settings window, one for each of dunst and mako that is installed. It names
  no icon, and does not follow vaht's style.
  - dunst: `dunstrc.d/00-vaht.conf` in the user's dunst directory, over their
    `dunstrc` and under their later drop-ins; with no `dunstrc` of their own,
    one is made as a link to the system's, as dunst reads drop-ins only beside
    the `dunstrc` it uses.
  - mako (where brightness shades the box): `vaht.conf` in the user's mako
    directory and one `include` line at the top of mako's config, whose own
    settings, below it, win.
- **Dark or light**: every program is told one preference, gsettings'
  `color-scheme`, dark until another is chosen. *Colors* in the Global
  settings window sets it at once, as does the same control on the Output
  settings window's Style tab: it is one setting, with no value per output.
  The package makes dark the default for the desktop vaht alone
  (`50_vaht.gschema.override`). The GTK portal tells it to GTK 4, browsers,
  Electron and Qt 6 as it changes. GTK 3 asks no portal: the vaht that runs
  the session (as `[session] update_activation_environment` says) keeps the
  line `gtk-application-prefer-dark-theme` of `~/.config/gtk-3.0/settings.ini`
  to it, from before the first program starts, and leaves the file's other
  lines alone. GTK 3 reads it as a program starts, so vaht starts the
  session's own GTK 3 dialogs again after a change: the password prompt, which
  it started, and the file chooser (`xdg-desktop-portal-gtk`), if they run.
  One with a window open waits until it closes. The file chooser also waits
  for the portal to announce the change, as its program is what tells the
  portal.
- **`vaht-settings`** is the Global settings window (`vaht run global-settings`, the
  `global-settings` command, the root menu's *Global Settings*, or `vaht-settings` from a
  launcher). It is a separate program (GTK 4) and a client of
  `vaht config`: it draws the form from the schema vaht describes,
  sends each change as it is made, and so every change runs at once. Along
  its top, a line says the style, wallpaper, interface and layout are
  chosen in the Output settings window, with a button that opens it (none of them
  is among its settings), and a search box filters the settings by name or words. *Save*
  writes the changes into `settings.toml` and *Revert* drops them; both are
  enabled only while changes are pending. A value vaht refuses is shown
  with the reason and changes nothing. Settings that are optional
  (`log.keep_days`...) have a *Set* box; *Reset* puts one back to its
  default. Every control is labeled with the setting's name, so a screen
  reader announces it. Only `settings.toml` has a page so far. No
  setting is typed as JSON: a value that may be written several ways (`rows`,
  a number or `auto`; `entry_width`; a matcher's text, yes/no/either and
  workspace) has a list to choose the way and the control for it; tables by
  name (`[input.device]`) have a section each, with a name to add one by and
  a *Remove* (so do the wallpapers of a workspace or an output). The
  window shows settings in the order the schema declares them, which is the
  order of the fields in vaht's code (so a table lists what belongs
  together together, not alphabetically), and a `x-vaht-group` on a setting
  puts a heading above it and its neighbors (the taskbar's page is
  *Taskbar*, *Position*, *Hiding*, *Contents*). A
  matcher's `not` shows one level deep (a `not` inside it is for the file). A
  test fails if a setting of `settings.toml` has no control of its own. The
  schema names what the window shows: `title` is a setting's or a way's name,
  and `description` what it does or means (shown beside the chosen way).
- **`vaht pick`** (`pick` request) is a dmenu-style chooser: the lines
  on standard input show as a vaht menu at the pointer (`--title` above
  them), in the user's style, and the one chosen is printed; closing the
  menu prints nothing and exits 1. The reply waits for the user; a
  connection's later requests are answered after it, in order. One pick
  shows at a time (a new one answers the one before with nothing), and
  none while the session is locked. The screen-share portal uses it in
  vaht sessions (`data/xdg-desktop-portal-wlr-vaht`, installed as
  `/etc/xdg/xdg-desktop-portal-wlr/vaht`), so sharing asks with vaht's
  menu rather than whichever launcher happens to be installed.
- **`[ipc] allow_commands`** (on by default; from Fluxbox's
  `allowRemoteActions`): off, only vaht's own dialogs may run commands,
  known by the process at the other end of the socket; changing the log filter
  is a command too. Asking for windows
  and workspaces stays open to every client, and so does `pick`, which changes
  nothing and which the screen-share portal needs. The socket is the user's own
  (in `XDG_RUNTIME_DIR`, mode 0700), so this guards against the user's
  other programs, which can already type through the virtual keyboard
  protocol.
- **`vaht ipc-schema`** prints the protocol's JSON Schema (draft 2020-12),
  made from the message types themselves (`vaht_ipc::schema`), so it
  cannot drift: every message is a request, a reply or an event, each in
  `$defs`.

---

## 13. Resolved questions

1. **Reload on change:** yes, with inotify, debounced, all or nothing (§2).
2. **Colors:** hex or X11 names (§10.1).
3. **Commands:** both string and table forms (§4).
4. **Profile keys:** vaht's own profile actions, and `vaht-audio` for the
   audio sinks.
