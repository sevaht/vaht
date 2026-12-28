# 04 — wlroots → Smithay mapping

How what fluxland gets from wlroots maps onto Smithay, and what that means for
the design. Smithay facts are from its `master` branch tree as of 2026-11-12.
Items marked **(verify)** must be confirmed in a spike before the design
relies on them.

## 1. The shift that matters: Smithay is a toolkit, not a framework

| Concern | wlroots (fluxland) | Smithay (vaht) |
|---|---|---|
| Event loop | `wl_event_loop`, C callbacks via `wl_listener` | `calloop`, sources owned by a `RegistrationToken`; handlers are closures or trait methods on *vaht's* state |
| Compositor state | Library structs, with fluxland's state hung off them with listeners | **vaht owns one state struct**; Smithay calls `*Handler` traits implemented on it |
| Scene graph | `wlr_scene` does layout, damage, direct scanout | **None.** `desktop::Space` is optional and minimal. vaht produces a list of `RenderElement`s per output per frame; `OutputDamageTracker` / `DrmCompositor` diffs them |
| vaht's own drawing | Cairo surface → `wlr_scene_buffer` | Pixels → `TextureRenderBuffer` element, on the GPU alone and only for the outputs it shows on (the pointer: `MemoryRenderBuffer`, for the cursor plane), or `SolidColorRenderElement` for flat fills |
| Lifetimes | Manual `wl_list_remove` on destroy signals | Wayland objects carry `UserData`; dropping vaht's wrapper drops state; client disconnect cleans resources |
| X11 | wlroots xwm (C, xcb) | Smithay's `X11Wm` in Rust (x11rb); no xcb C dependencies |

**Design consequence.** Since there is no scene graph, *vaht* decides what is
drawn each frame. That fits the unified panel model very well. Every
compositor-drawn thing (a frame, the taskbar, a menu, a tooltip, an overlay)
implements one trait that yields render elements and handles hits. The
compositor collects `[client surfaces + panels]` per output in stacking order.
Damage tracking comes from element ids and commit counters, so a panel
re-renders its buffer only when its content changes.

## 2. Protocol mapping

### Provided by Smithay

vaht offers each protocol in the newest version Smithay has. As of December
2026, these are older than the newest published, in Smithay's main branch too,
and wait for it: `wl_compositor` 6 (of 7), `wl_data_device_manager` 3 (4),
`wl_fixes` 1 (2), `wl_seat` 10 (11), `wl_shm` 2 (3), `wp_presentation` 2 (3),
`zwp_tablet_manager_v2` 1 (2) and `zwp_text_input_manager_v3` 1 (2).

| Protocol / facility | fluxland file | Smithay module |
|---|---|---|
| compositor, subcompositor, shm, dmabuf, viewporter, single-pixel-buffer, alpha-modifier, fixes | `protocols.c` | `wayland::{compositor, shm, dmabuf, viewporter, single_pixel_buffer, alpha_modifier, fixes}` |
| xdg-shell, xdg-decoration, KDE server-decoration, xdg-dialog | `view_xdg.c`, `decoration.c` | `wayland::shell::{xdg, xdg::decoration, xdg::dialog, kde}`; both decoration protocols are always answered with server-side frames (`protocols/decoration.rs`); dialogs: §8.11 |
| layer-shell | `layer_shell.c` | `wayland::shell::wlr_layer` |
| xdg-output | | `wayland::output::xdg` |
| seat, data-device, primary selection, wlr and ext data-control | | `wayland::{seat, selection::*}` |
| cursor-shape, pointer-constraints, relative-pointer, pointer-gestures, pointer-warp | | `wayland::*` |
| tablet, text-input v3, input-method v2, virtual keyboard and pointer, keyboard-shortcuts-inhibit | `tablet.c`, `text_input.c` | `wayland::*` |
| xdg-activation, xdg-foreign, system-bell, toplevel-icon, toplevel-tag | `protocols.c` | `wayland::*` |
| session-lock, idle-notify, idle-inhibit, security-context | `session_lock.c`, `idle.c` | `wayland::*` |
| presentation-time, content-type, fractional-scale | `presentation.c` | `wayland::*` |
| **fifo-v1, commit-timing-v1** | `frame_pacing.c` (736 lines, hand-written) | `wayland::{fifo, commit_timing}` |
| linux-drm-syncobj (explicit sync), drm-lease | `drm_syncobj.c`, `drm_lease.c` | `wayland::{drm_syncobj, drm_lease}` |
| ext-image-copy-capture, image-capture-source | `screencopy.c` | `wayland::{image_copy_capture, image_capture_source}`; vaht draws the output again (`capture.rs`): on the DRM backend straight into the client's GPU buffer (dmabuf, allocated on the primary GPU's render node in a format its renderer draws into), waiting for the GPU before the frame is ready, so screen sharing and OBS copy nothing through the CPU; else into shared memory. A turned output is drawn as its output shows it, the frame saying the transform for grim and the portal to undo. A single window is captured too (`ext_foreign_toplevel_image_capture_source_manager_v1`, from its `ext_foreign_toplevel_list_v1` handle): its content alone, without frame or what covers it, at the scale of the output showing most of it, sharing the same GPU and shared-memory paths |
| ext-foreign-toplevel-list | `foreign_toplevel.c` | `wayland::foreign_toplevel_list` |
| **libei / EIS** (emulated input from X11 programs, Steam Input) | `eis.c` (959 lines, hand-written) | `backend::libei` |
| **Xwayland keyboard grab**, xwayland-shell | `xwayland_grab.c` | `wayland::{xwayland_keyboard_grab, xwayland_shell}` |
| background-effect (a client asks for blur behind it) | none | **built**: Smithay's `wayland::background_effect` serves the protocol and Smithay's framebuffer-effect hooks (#1910) tell an element when what is behind it changed; the blur itself is vaht's (`scene/blur.rs`: a dual Kawase blur in two OpenGL ES shaders, kept between frames), since Smithay has no blur element (Smithay#1363, open; cosmic-comp keeps its own). `tools/smithay-watch` watches for one |

### Not in Smithay; vaht implements them (niri and cosmic-comp are references)

| Protocol | Why vaht needs it | Note |
|---|---|---|
| wlr-output-management | wlr-randr, kanshi, outside tools | **built** (§8.10), through the same output arrangement as `outputs.toml` and its profiles |
| wlr-foreign-toplevel-management | Taskbars and docks outside the compositor | **built** (§8.7) |
| ext-workspace | External pagers | **built** (§8.11) |
| wlr-screencopy | Older capture tools (wf-recorder, OBS's wlrobs, grim before 1.5) | **built**, by vaht (not in this Smithay): shared memory, and GPU buffers for a whole output; `copy` and `copy_with_damage` both wait for vaht's next frame, so a program that asks again at once (wdisplays showing each screen) goes at vaht's pace, and a picture of an output is kept until something that shows changes, so a copy of an unchanged screen is not drawn and read back again; a region is cut from the output's image, shared memory only, not on a rotated output (`protocols/screencopy.rs`). The installed xdg-desktop-portal-wlr 0.8.4 and grim 1.5 use ext-image-copy-capture |
| xdg-toplevel-drag | Browsers dragging a tab out | **built**, by vaht (not in this Smithay): the window attached to a drag follows the pointer at its offset, is no drop target, and stays where dropped (`protocols/toplevel_drag.rs`) |
| wlr-gamma-control | Night-light tools | **built** (§8.9) |
| wlr-output-power-management | DPMS via `wlopm` | **built** (§8.8) |
| **tearing-control** | Games | not built: needs async page flips, which Smithay lacks ([#1948](https://github.com/Smithay/smithay/pull/1948), §3 below) |
| color-management | HDR | **built**, by vaht (Smithay#982 and #1143 are drafts): `wp_color_manager_v1` v3, parametric descriptions (named or given primaries; sRGB, gamma 2.2/2.8, BT.1886, linear and PQ; luminances and mastering metadata), Windows-scRGB and Windows-BT.2100, and ICC profiles of RGB colorants and tone curves, version 2 or 4 (`color/icc.rs`: the colorants give the primaries, the curve is taken for sRGB, linear or a power, and a profile of lookup tables, of curves that differ or of a curve that is none of those fails with `unsupported`), read on a thread of their own so a slow file never holds the compositor up (`protocols/color_management.rs`). Each element is converted from its surface's description into its output's by a texture shader of vaht's (`crate::color`, `scene/color_element.rs`); converted elements stay off planes. An output in HDR gets its connector's `Colorspace` and `HDR_OUTPUT_METADATA` set by vaht (`backend/drm/hdr.rs`), since Smithay sets neither. `tools/smithay-watch` follows both drafts |
| color-representation | YCbCr buffers' matrix and range | later |
| transient-seat, export-dmabuf | | drop: unused or deprecated |

Each of these sits behind a module of its own with a narrow handler (M4
gateway). They are mechanical work, not design work.

## 3. Backends and rendering

| Concern | Smithay | Plan |
|---|---|---|
| Real session | `backend::{session (libseat), udev, drm, libinput, allocator::gbm}` | `DrmCompositor` per output: plane assignment (direct scanout), damage, page flips |
| Nested session | `backend::winit` | **built**: one or more outputs in a window of another compositor (`vaht nested`), for tutorials and trying things out |
| Renderer | `renderer::{gles, glow, pixman, multigpu}`, `vulkan` allocator only | GLES via `multigpu` (hybrid laptops); pixman as a fallback |
| VRR | `DrmCompositor::{vrr_supported, use_vrr}` (verified, §6) | Output-level policy (see 00 §12) |
| vaht's own 2D drawing | Not provided | **Built**: `tiny-skia` for shapes, gradients and images, and Pango with Cairo for text (halo and shadow done by vaht), see §6 |
| Images and icons | Not provided | `image` (PNG, XPM via a small parser if Fluxbox pixmaps need it), `resvg` for SVG icons |
| D-Bus (tray, dbusmenu, activation environment) | Not provided | `zbus`, run on its own thread or executor and bridged to calloop through a channel |

## 4. Games and media: what Smithay makes possible

1. **Direct scanout.** `DrmCompositor` puts a fullscreen client buffer on the
   primary plane, or on overlay planes, when nothing covers it. vaht's job is to
   draw no panel or frame over a fullscreen window, and to keep cursor planes
   working.
2. **Explicit sync.** `drm_syncobj` is required for good NVIDIA and Proton
   behavior.
3. **Frame pacing.** fifo, commit-timing and presentation-time come built in,
   and Vulkan FIFO mode (Mesa's Wayland WSI) relies on them.
4. **Tearing.** It is off by default, and VRR is the low-latency path.
   Implement tearing-control so the hint is understood. Flip asynchronously only
   when a setting allows it and a fullscreen, directly scanned out surface asks
   **(verify)**.
5. **VRR policy.** Turn it on while a fullscreen surface whose content-type is
   game or video is shown.
6. **Input.** Relative pointer, pointer constraints and pointer warp; Xwayland
   keyboard grab for X11 games; libei for Steam Input.
7. **Idle inhibit** for video players, and a policy option to inhibit idle
   while a fullscreen surface is shown.
8. **DRM lease** for VR headsets.

## 5. Versioning

- The latest crates.io release is `smithay 0.7.0` (2025-06), and `master` is
  active (its last commit was on 2026-11-12). Serious compositors pin a
  `master` git revision; niri pins one, for example. **Plan:** pin a git rev in
  `Cargo.toml` and bump it deliberately, one bump per commit.
- Smithay is on edition 2024 with MSRV 1.88. The local toolchain is
  rustc 1.99.1.
- The project skeleton comes from the `sevaht-rust-project` template (R-T0)
  once the design is approved.

## 6. Spike results (2026-11-12, Smithay `ae6921b`)

1. **Text rendering.** `tiny-skia` + `cosmic-text` and `pangocairo` were given
   the same input: the `nacitar_fbstyle` focused label (DejaVu Sans Bold 8 at
   96 dpi, white text with a 2 px black halo, on a grey55 → grey5 gradient).
   Viewed at 4× zoom, the two are nearly indistinguishable.

   | | Pango + Cairo | tiny-skia + cosmic-text |
   |---|---|---|
   | Dynamically linked C libraries | 40 (GLib, HarfBuzz, FreeType, fontconfig…) | 5 |
   | Release binary | 0.5 MB | 4.4 MB (static) |
   | Startup cost | none measurable | about 55 ms once, to index system fonts |
   | Halo | `layout_path` + stroke | glyph outlines from swash + stroke (about 30 lines) |
   | Memory and leak analysis | GLib reference counting across FFI | Plain Rust ownership |

   **Decision:** `tiny-skia` draws every panel (gradients, bevels and rounded
   corners), and Pango with Cairo draws the text in it. vaht's own windows are
   GTK, so GLib, Pango and fontconfig are on every machine that runs vaht, and
   Pango lays text out and hints it as the user's other programs do. Compared
   at 1× on 2026-12-24, Pango's slight hinting drew sharper strokes than
   cosmic-text, which does not hint.
2. **VRR: supported.** `DrmCompositor::vrr_supported(connector)` reports
   `NotSupported`, `RequiresModeset` or `Supported`, and `use_vrr(bool)`
   applies from the next frame. The flag `FrameFlags::SKIP_CURSOR_ONLY_UPDATES`
   lets cursor movement skip a frame so it does not disturb the refresh rate.
3. **Tearing: not supported** by Smithay's DRM backend; there are no async page
   flips. That matches the decision. vaht does not advertise tearing-control,
   and games get vsync plus VRR. Tearing control only *allows* tearing: a
   game asks for its frames to be shown at once rather than at the next
   refresh, trading a torn image for less input latency; nothing tears
   unless a program asks. Without it, vsync plus VRR keeps latency low on a
   VRR output, and on others a frame waits at most one refresh. As of
   November 2026 the work is open upstream, none of it merged:
   - [Smithay#1948](https://github.com/Smithay/smithay/pull/1948), "Initial
     support for DRM async page flip v2": the DRM backend side vaht needs
     (active; supersedes
     [#1335](https://github.com/Smithay/smithay/pull/1335); the attempts
     [#2099](https://github.com/Smithay/smithay/pull/2099) and
     [#2274](https://github.com/Smithay/smithay/pull/2274) were closed).
   - [Smithay#1325](https://github.com/Smithay/smithay/pull/1325), "Implement
     wayland side of tearing control": the protocol side.
   - [Smithay#2276](https://github.com/Smithay/smithay/pull/2276): async flips
     for `GbmBufferedSurface`, a path vaht does not use.

   Once #1948 is in a Smithay vaht can take, tearing control can be built as
   decided in `00-feature-inventory.md`: a setting, off by default, and only
   for a fullscreen window that asks. Whether NVIDIA's driver takes async
   flips in atomic commits must then be tried on the hardware.
4. **Nested panel.** Smithay's `smallvil` example, extended with a taskbar-like
   `Panel`:
   - it draws with tiny-skia into a `MemoryRenderBuffer`;
   - it redraws only when its hover or pressed state changes;
   - it composites over client windows as a custom render element;
   - it hit-tests itself and consumes its own clicks.

   It builds against master. Interactive check: see the conversation.

## 7. Spikes before 01 is final (original plan)

These are short throwaway experiments in the scratchpad, not in vaht. Each one
answers a question the object model depends on.

1. **Nested winit compositor.** Check that xdg-shell windows plus one custom
   `MemoryRenderBuffer` panel render and take hits. This confirms the panel
   rendering approach.
2. **Text rendering.** Render a titlebar label in DejaVu Sans 8 bold with a
   halo, once with `tiny-skia` + `cosmic-text` and once with `pangocairo`.
   Compare quality against fluxland and the dependency weight.
3. **DRM tearing and VRR.** Find out what the DRM compositor exposes for async
   page flips and VRR at the pinned revision.

## 8. Xwayland problems: two fluxland could not solve on wlroots, and the clipboard

Both are recorded in fluxland's README ("Known issues") and
COMPATIBILITY.md; Smithay gives what wlroots lacked, so vaht builds them
right with Xwayland.

### 8.1 X Shape clipping, exactly

XWayland does not show a window's X Shape (the bounding region Wine's
layered windows and Proton's focus overlays use, which are rings), so the
compositor must. fluxland fetched the shape's rectangles over XCB and made
one clipped `wlr_scene` subsurface tree per rectangle, up to 32; a shape of
more (a ring with rounded corners easily has hundreds) fell back to the
whole, unclipped window.

vaht clips with one render element per surface and no limit: a
`ShapedElement` wraps the window's surface elements and holds the shape as
a list of rectangles (an X shape *is* a set of rectangles, so this is exact,
not an approximation). Its `draw` gets the damage to redraw and passes on
only the damage that lies within the shape; its `opaque_regions` and
`damage_since` are cut to the shape too, so the damage tracker never
assumes a hole is covered. Hit-testing (`Scene::target_at`) asks the same
shape, so a click in a hole goes to what shows through it. The shape comes
from a connection of vaht's own to Xwayland (x11rb with the `shape`
feature): `ShapeSelectInput` per managed window, `ShapeGetRectangles` on map
and on each `ShapeNotify`, so it follows the shape as it changes.

**Built.** `xwayland/shape.rs` follows shapes over vaht's own x11rb
connection; `scene/shaped_element.rs` clips. Each shape gives the
window's surfaces new element ids, so a shape that changes redraws the
window whole. Tests shape a window to a ring (its hole shows what is
below, and a click there goes to the window below) and to a hundred
rectangles. X11 windows whose Motif hints ask for no decorations (a
frameless Electron window, such as the ROTK launcher) get no frame, as in
Fluxbox.

A Wayland window is clipped in the same way, to its **window geometry**
(`xdg_surface.set_window_geometry`), as the compositors built on wlroots do:
what its surfaces draw outside it (a shadow, or part of an interface that a
program laid out past the size it was given) is not part of the window, is not
drawn, and takes no pointer input. Its popups are separate surfaces and are
not clipped. A window all of whose surfaces are inside its geometry has no
clip, and an X11 window is clipped by its X shape alone.

### 8.2 The pointer seen by an X11 window that vaht moves

Seen with the ROTK launcher (Wine/Chromium, a frameless Electron window
dragged by its own title bar): while it moves, title bar entries that slide
under where the drag began light up as if hovered. While the compositor
moves a window it sends the pointer to nobody, so XWayland's pointer stays
where the grab began; XWayland places the pointer on the X screen as (the
window's position it knows) + (the surface-local position last sent), and
the window's position comes over the X connection, unordered with the
Wayland events. An X client that asks (Wine's `GetCursorPos`) sees the two
out of step. fluxland's workaround, sending motion once a frame, changed
nothing, since it could not tell when the X server had the new position.

Smithay can tell: `XwmHandler::configure_notify` is called for every
`ConfigureNotify` of a mapped window. vaht's move of an X11 window will:

1. `configure()` it at the new position and remember the position asked for;
2. on `configure_notify()` with that position, send the pointer to the
   window's surface at its surface-local position relative to the position
   the X server now has (a motion with the pointer focus kept on the
   window during the grab, as the X server expects for a window being
   dragged);
3. on release, the same once more, so XWayland's pointer ends where the real
   one is before anything else is hovered.

**Built.** Each X11 toplevel keeps the position the X server last confirmed
(`Toplevel::confirm_position`, from `configure_notify`); the pointer is
given to an X11 surface relative to it (`Toplevel::pointer_origin`), and a
move an X11 window asked for keeps the pointer on it during the drag
(`Compositor::x11_drag_focus`), re-sent on every confirmation. The test
`an_x11_window_moving_itself_sees_the_pointer_where_it_is` asks the X
server where the pointer is, during and after such a drag; without the
fix it reports the drag's start, as fluxland's ROTK launcher showed.

Steps 2 and 3 order the pointer after the X server has the position, which
is the most a compositor can do; the rest of the race is XWayland's (one
request setting the window position and the pointer together would end it).
Test it with the ROTK launcher, and with `xdotool getmouselocation` during
and after a drag, which should follow the real pointer.

### 8.3 The stacking of X11 windows

The X server hands a click to the X window it finds under the pointer by
*its own* stacking, whichever surface vaht drew and hit-tested on top. Left
alone, that stacking is the order the windows were mapped in, so a window
vaht raised (a click on Steam's game list, over its friends list, which was
mapped later) lost its clicks to the window beneath it. Whenever things
settle, `Compositor::restack_x11_windows` gives Smithay's X window manager
the managed windows topmost first (`XwaylandServer::restack`, which sends it
only when it changed), and the test
`a_click_goes_to_the_x11_window_vaht_shows_on_top` clicks through two
overlapping X windows after raising the lower one.

### 8.4 The clipboard between X11 and Wayland programs

Smithay's X window manager stands in for X programs in both directions,
but the compositor must connect it to the Wayland selections itself
(`SelectionHandler::new_selection` and `send_selection`, in
`protocols/selection.rs`); without that, Wayland clients could neither
paste what an X program copied nor offer X programs what they copied.
`X11Wm::new_selection` also queues the change of owner without sending it,
so an X program pasting right after a Wayland copy found no owner until
the window manager next wrote to X; vaht sends it at once
(`XwaylandServer::offer_selection`). The tests
`an_x11_program_pastes_what_a_wayland_program_copied` and
`a_wayland_program_pastes_what_an_x11_program_copied` drive both
directions, and both selections, through a clipboard manager (data
control) and an X program of the tests' own.

### 8.5 Sandboxed programs

A sandbox engine (Flatpak) asks over `wp_security_context_v1` for a socket
of its own; vaht listens there until the engine closes its end
(`protocols/sandbox.rs`, with `event_source::EndingSource` noticing the
listener end), and marks each client accepted there as sandboxed
(`ClientState::is_unrestricted`). Sandboxed programs are not offered the
globals that reach beyond their own windows: data control (every
selection), the toplevel list and toplevel management, input methods,
output management, power and gamma, workspaces, session lock, screen and window capture, virtual
pointer and keyboard, layer shell, and security contexts themselves. The
test `a_sandboxed_program_is_offered_windows_but_not_the_privileged_globals`
drives a sandbox engine's socket and lists what each side is offered.

### 8.6 Input methods

fcitx5 or ibus binds `zwp_input_method_v2` and types for the focused
window through its `zwp_text_input_v3`; Smithay routes the text and
follows keyboard focus, and vaht shows the input method's candidate popup
over the window through its `PopupManager`
(`protocols/input_method.rs`). Sandboxed programs cannot be the input
method, which reads every key. The test
`an_input_method_types_into_the_focused_window` types Japanese through a
test input method into a test window.

### 8.7 Taskbars outside vaht

`zwlr_foreign_toplevel_manager_v1` is not in Smithay; vaht serves it
(`toplevel_management.rs`, `protocols/toplevel_management.rs`), as
fluxland did. Each program binding it gets a handle per window, told the
title, program, state and outputs; `WindowFacts::changes` decides what to
tell again, and requests to activate, minimize, maximize, fullscreen or
close a window go to the window manager. Sandboxed programs are not
offered it. The test `a_taskbar_outside_vaht_sees_and_works_the_windows`
works two windows through it.

### 8.8 Outputs off and on

`zwlr_output_power_manager_v1` (`output_power.rs`) turns an output's
output off without changing the layout, as `wlopm` and swayidle's
`output * power off` ask: on the DRM backend its CRTC is cleared (DPMS
off) and it is not drawn until turned on, when it is drawn anew. Any input
turns every output that is off on again, so a screen is never left dark
with no way back; each control is told the mode whenever it changes. The
test `an_output_turned_off_comes_on_again_when_asked_or_at_any_input`
drives two controls and the pointer.

### 8.9 Night light

`zwlr_gamma_control_manager_v1` (`gamma.rs`) lets one program at a time
set an output's gamma ramps, as wlsunset and gammastep do: it is told the
CRTC's ramp size and sends a red, green and blue ramp. On the DRM backend
they are set with the legacy gamma call, which atomic drivers turn into
the CRTC's gamma LUT, and set again when vaht's terminal is shown again;
when the control goes, or sends too little, the identity ramp puts the
colors back. Nested, the host's colors are used, so controls fail. The
test `one_night_light_at_a_time_changes_an_outputs_colors` drives three
controls. Not yet seen on hardware: whether NVIDIA's driver takes the
legacy call.

### 8.10 Outputs arranged by other programs

`zwlr_output_manager_v1` (`output_management.rs`) gives each program a
head per connected output with its modes and state, told again with a
new serial whenever anything changes (`HeadState`, compared after each
loop). A configuration applied is checked (some output stays on, each mode
is one the output has, scales from 0.25 to 8) and carried out as
`[[output]]` entries arranged exactly, no profile applying; it lasts until
`outputs.toml` is read again or outputs come or go, when `outputs.toml`
applies again (kanshi applies its own again then too). A configuration
made for outputs since changed is canceled. The test
`a_program_arranging_outputs_sees_them_and_moves_them` swaps two outputs,
is canceled, fails to turn both off, and turns one off.

### 8.11 Pagers outside vaht

`ext_workspace_manager_v1` (`workspace_pager.rs`): vaht's workspaces are
shared by every output, as Fluxbox's are, so a pager gets one group on
every output holding a handle per workspace (its number, name, place and
whether it is shown). Any workspace can be activated, only the last
removed, and the group can make one at the end, named; requests wait for
the commit. The test `a_pager_outside_vaht_sees_and_switches_the_workspaces`
switches, makes and removes workspaces through it.

### 8.12 Dialogs

A window names the window it is a dialog of (xdg-shell `set_parent`, X11
`WM_TRANSIENT_FOR`), and may be modal (`xdg_wm_dialog_v1`'s `set_modal`,
X11 `_NET_WM_STATE_MODAL`). The toplevel reads both (`Toplevel::family`),
the compositor maps the parent to its window, and the window manager keeps
the family (`window_manager/family.rs`), as fluxland did: a dialog opens
centered over its parent unless a rule places it, a window and its dialogs
are raised, lowered, minimized and restored together with the dialogs on
top, and a shown modal dialog takes the focus whenever its parent would. A
dialog outlives its parent as a window of its own, and a family never
loops. Rules and other matchers tell dialogs apart with `transient`, which
`vaht import` writes for Fluxbox's `[app]` (`false`) and `[transient]`
(`true`) blocks; IPC gives each window's `parent`.


### 8.13 A program that remakes its window's toplevel

A program may destroy a window's `xdg_toplevel` and `xdg_surface` and make
new ones for the same `wl_surface`: Wine does when a window gains a caption
(it can only ask for a server-side frame for a toplevel that is not yet
mapped), as a game does when it leaves fullscreen on losing the focus. To
vaht that was one window closing and another opening, and a new window takes
the focus and is placed under the pointer: leaving the game with Alt+Tab
handed the focus straight back, and a game on one output followed the
pointer to another. The window's identity to its program is its `wl_surface`,
which outlives the toplevel, so the surface now remembers the window it had
(`Succession`, in `toplevels.rs`) until it gets a new toplevel or is
destroyed: the new toplevel takes the window's place, with the focus only if
the old window had it, and on its workspace and output. It is not a matter of
time or of one batch of requests: Dark Souls Remastered destroys its toplevel
about 40 ms before it makes the next one, and a first version that matched
within one batch or one second did not keep it from taking the focus. The
tests are `a_window_that_replaces_its_toplevel_*` and
`a_window_remade_after_*`.

## 9. The DRM backend (built; on hardware since the render-thread move)

The backend is two halves. The control thread keeps the seat, libinput, udev,
explicit sync and the lease globals, and opens each GPU through the seat. The
render thread (`backend/drm/gpu.rs`) owns every renderer, `DrmOutput` and
frame, and tells the control thread what outputs came, what showed and what
the GPU said of a client's buffer; see `docs/design/05-render-thread.md`.

`vaht` with no host compositor (or `--backend drm`) takes the seat with
libseat (logind or seatd), opens every GPU udev lists, and drives each
output with a `DrmOutput`. Everything that decides is in
`backend/drm/plan.rs` and tested without hardware (RUST.md R-TEST8); the
rest only carries the decisions out.

- **GPUs.** The primary GPU (the one udev calls primary, else the first)
  composes. Every GPU with a render node is added to Smithay's `GpuManager`;
  a display-only device (no render node, such as `simpledrm`) is drawn for
  by the primary one. Smithay makes each GPU's EGL display and renderer
  itself, so the backend has no `unsafe` code.
- **Drivers.** vaht is GPU-agnostic; what one driver needs done differently
  is in `GpuQuirks::for_driver`, keyed by the driver's name. Today:
  NVIDIA's proprietary driver shows overlay planes wrongly, so windows are
  not put on them there (Smithay's anvil does the same). AMD (`amdgpu`),
  Intel and the rest use every plane. Machines in mind: the RTX 3080
  Mobile laptop now (NVIDIA 615, one GPU) and a flagship AMD desktop to
  come; each new quirk is a row in that function and its test.
- **Outputs.** Each connector is scanned when its GPU appears, on udev's
  change events (plugged and unplugged), and on resume. Outputs are named
  by connector (`HDMI-A-1`) and carry the EDID's make, model and serial,
  which `outputs.toml` matches. Modes come from `plan::choose_mode`: the
  size asked at the refresh rate nearest the one asked (within half a hertz
  counts as exact), the fastest of that size without one, the output's
  preferred mode when it lacks the size. Color is 10 bits per channel
  where possible. VR headsets (`non-desktop`) get no output: each GPU
  offers its headsets for lease (`wp_drm_lease_device_v1`,
  `backend/drm/lease.rs`), so SteamVR and Monado drive them directly with
  the headset's connector, CRTC and planes. Leases end when the program
  lets go, the headset is unplugged, or vaht gives the GPUs up for another
  terminal; each GPU's lease state lasts as long as vaht, since Smithay
  looks it up whenever a client names the GPU.
- **Frames.** Each output's `FrameState` (idle, due, queued, throttled)
  follows its vertical blank: a frame asked for while one is on its way
  waits for it, and a frame that changed nothing waits one refresh before
  the next, so a client committing unchanged frames cannot make vaht spin.
  Windows go on planes directly when they can (`FrameFlags::DEFAULT`).
- **Variable refresh.** Each frame, `plan::wants_vrr` decides per output from
  its `vrr` setting and whether a fullscreen window is on top there.
- **The pointer** is drawn by vaht (`Kind::Cursor`, so it goes on the cursor
  plane), from the xcursor theme the desktop's settings name (`cursor-theme`
  and `cursor-size` of `org.gnome.desktop.interface`, followed as they
  change), else `XCURSOR_THEME` and `XCURSOR_SIZE`. Programs started after
  a theme is named get it in those two variables.
- **Terminals.** Ctrl+Alt+F1…F12 switch terminals, before any binding or
  menu sees the key. Switching away pauses libinput and the GPUs; back,
  they are resumed, outputs scanned again and every output drawn anew.
- **Input** comes from libinput on the seat; keyboards' lights follow Caps,
  Num and Scroll Lock. Touchpad gestures go to the client under the
  pointer. A touch screen covers the laptop's panel (`eDP`), else the
  primary output: a touch on a client is its (`wl_touch`), focusing and
  raising its window; one on vaht's own parts presses and releases the
  pointer's left button there, one point at a time (`touch.rs`). A drawing
  tablet covers every output: its stylus goes to the client under it
  (`zwp_tablet_v2`: position, pressure, tilt, buttons) and moves the
  pointer too, and its tip on vaht's own parts presses the left button
  there (`tablet.rs`).
- **Sync.** A client's GPU buffer is shown only once drawn
  (`buffer_fences.rs`): at the acquire point the client named with
  explicit sync (`wp_linux_drm_syncobj_v1`, offered when the primary GPU
  supports `syncobj_eventfd`; NVIDIA needs it for games and Xwayland
  without flicker), else when the buffer's own fence allows reading.
- **Presentation.** Each frame carries its surfaces' presentation feedback
  to the page flip, reported with the flip's time and sequence; fifo
  barriers lift at the flip, or after the refresh wait of an unchanged
  frame (`frame_pacing.rs`).
- **Input settings** (`[input]`, 02 §3) are applied to each pointing
  device as libinput reports it, and to all again on reload
  (`pointing_devices.rs`, tested with a recording device).
- **Direct scan-out.** Each output builds one `linux-dmabuf` feedback from
  its planes when it connects (`device.rs`), and every surface on it is
  told that feedback, unchanged, for as long as the output lasts: the
  formats its planes take first, so a fullscreen game draws buffers that
  need no copy, then what the renderer reads. The scan-out tranche lists
  only formats the renderer reads too, so a buffer that cannot go on a
  plane is drawn instead, and it is left out where the display is on
  another GPU than the one that renders. The feedback does not follow each
  frame's scan-out decision, as Smithay's example compositor's does: a
  client that sees its feedback change rebuilds its swapchain, and
  NVIDIA's Vulkan stack made Wine's do so every frame, which juddered a
  fullscreen game and respawned the Steam overlay's helper at the same
  rate. Whether a frame went out that way is told, not guessed: the
  `frame composed` trace says what is on the primary plane and how many
  elements went on overlay planes or were refused one (`scanout.rs`), and
  `vaht outputs` marks an output `direct scanout` while its last changed
  frame was one client's buffer, with no copy. Kept off by what they are: a
  window with a client-drawn shadow past its geometry, a surface that
  needs a color conversion (HDR outputs), blur under it, and on NVIDIA
  every overlay plane (its driver shows them wrongly).
- **When programs are told to draw.** A program learns it may draw its
  next frame from a frame callback (`wl_surface.frame`), and only for an
  output drawn in that pass (`RenderPass::drawn`), never on every pass:
  passes run whenever any program commits, so a game told on each one
  drew 154 frames a second on a 60 Hz output (and kept the GPU at full
  clocks), where the output's own refreshes pace it to 60. An output
  asleep (`wlr-output-power`) is not drawn, so programs on it are not told
  to draw at all.
- **A window's frame is part of how it is placed.** A program that asks to
  open maximized (Brave restoring its window) is placed so the moment it
  opens, before it has said whether it draws its own frame; vaht then
  assumes a frame, and asks for a window a titlebar and borders smaller
  than the area. Once it has said (the decoration mode it acknowledges), it
  is placed again, and every time that mode changes afterwards, so it
  fills the whole area when it draws its own frame and the area inside
  vaht's when it does not. Placed once, from the size it had, a restored
  Brave stopped 23 pixels short of the taskbar and 2 short of the edge.
- **A maximized window has no borders** (`[windows.frame]
  hide_outer_borders_when_maximized`, on by default), as on Windows and in GNOME;
  Fluxbox keeps them. Placed maximized along both axes, a window's frame
  is its titlebar (and handle, if the frame has one) with square corners:
  the lines along the output's edge, which a stray press there would have
  dragged by, are gone, and the edge reaches the program's own content.
  The lines inside the frame (under the titlebar, over the handle) stay.
  The frame's geometry is worked out with `OuterLines::Hidden` for it
  (`Window::frame_look`), so placement, hit testing and painting agree;
  a window maximized along one axis, or tiled, keeps its borders. Turning
  the setting off or on places such windows again.
- **A maximized window dragged is restored under the pointer.** Moving a
  maximized or tiled window floats it first, at its floating size, the
  pointer at the same fraction across it. Down its height, it keeps its top
  (so a window grabbed by its titlebar stays where its titlebar was) unless
  the pointer is lower than the smaller window reaches, and then the
  pointer keeps the same fraction of its height. A press far down a
  maximized window (a border near its bottom corner, or Alt and a drag
  anywhere) once restored it with the pointer far below it, still dragging
  a window the pointer was no longer over.
- **Frames that fail.** A frame that cannot be drawn or queued (a GPU reset
  after a driver fault or a suspend) is tried again after 16 ms, then at
  growing intervals to a quarter of a second, with one warning for a run
  of failures; twelve in a row make vaht take the GPU back as it does when
  the terminal is shown again (`render_failures.rs`: pause, then resume,
  which re-activates the device and finds the outputs anew). The primary
  GPU is not replaced by another, and a renderer that is lost is not
  rebuilt in place; only this retry and re-activation are done.
- **Lid.** The lid switch libinput reports (and ACPI's button at start)
  makes the laptop's own screen count as unplugged while it is closed
  (`outputs.toml`, `lid_closed`): the screen is turned off, not removed,
  so its windows stay.
- **Not yet:** tearing (not in this Smithay; the upstream work is listed in
  "Tearing: not supported" above).
- **First run on hardware**, from a free terminal: `vaht` (log in
  `~/.local/state/vaht/vaht.log`); Ctrl+Alt+F<n> back to the old terminal
  at any time.

## Protocols vaht serves itself, until Smithay does

Where Smithay has no protocol vaht needs, vaht implements it itself
(`crates/vaht-compositor/src/protocols/`). `tools/smithay-watch.toml` lists
each, with the module name Smithay would give it, and the Smithay work vaht
waits for (tearing, HDR, session restore) with its pull requests; a test
fails when a protocol vaht serves itself is missing from the list.
`tools/smithay-watch` checks the list against Smithay's main branch, and says
which of vaht's own implementations Smithay now has and how far behind main
vaht's pinned Smithay is. Run it now and then, and before updating Smithay;
it asks GitHub's API, so `./checks` does not run it.

`tools/upstream-watch` is its counterpart for problems rather than missing
features: `upstream.md` lists what vaht works around in Smithay, calloop,
GTK and the drivers, and the tool finds out which are still there. It
reads the dependencies' source for the code that causes each (offline, or on
each project's main branch with `--main`); with `--probe` it runs the tests in
`crates/vaht/tests/upstream`, which reproduce each problem and say whether it
still happens (they are ignored, so `cargo test` skips them, and need a GPU,
Xwayland and a session to nest in); with `--drm`, run from a text console, it
runs vaht on the display to see the problems only a real display shows. So a
workaround that is no longer needed is noticed when the dependency is updated,
not years later.
