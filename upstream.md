# Upstream issues

Problems found while building vaht that belong to another project, kept here
until they are filed. Each entry says where it belongs, what happens, how to
see it, what is known about the cause, a fix if one is known, and what vaht
does meanwhile. Nothing here is filed yet. When one is filed, put its link
under **Status** and leave the entry in place.

Nothing is a guess unless it says **Unverified**.

## Watching for fixes

`tools/upstream-watch` finds out which of these problems are still there, in
three ways, from cheapest. `tools/upstream-watch.toml` has one entry for each
issue here (same numbers) with what to look for, the workaround in vaht a fix
would make unnecessary, and what to do then.

1. **Source** (`tools/upstream-watch`, offline; `--main` also reads each
   project's main branch on GitHub): looks for the code that causes the problem.
   A pattern that stops matching means the code changed, not that it is fixed:
   look by hand. It is the only way to know of a fix on main before updating.
2. **Reproduction, in a session** (`tools/upstream-watch --probe`): the tests in
   `crates/vaht/tests/upstream` cause each problem and see whether it happens.
   Each prints `reproduced` (still there), `gone` (it did not show where it is
   known to, and a control showed the probe could see it: the workaround can be
   looked at) or `inconclusive` (and why). They are all `#[ignore]`, so
   `cargo test` never runs them. They need a GPU, Xwayland, and a Wayland
   session to nest vaht in; a vaht window flashes up for eight seconds, and the
   run takes about a minute.
3. **Reproduction, on the display** (`tools/upstream-watch --drm`): from a text
   console (Ctrl+Alt+F3) with no session running, starts the installed vaht on
   the display for ten seconds with `VAHT_PROBE_RESTORE_STATE=1` (which keeps
   the restore attempt vaht skips on NVIDIA), cycles the output profile, stops
   it, and reads its log and the kernel's.

| Issue | Source | `--probe` | `--drm` | By hand |
|---|---|---|---|---|
| 1 calloop warning | yes | yes: calloop alone, and Xwayland's teardown in vaht | | |
| 2 GL readback | yes | yes: Smithay's copy against the same copy by hand with each buffer hint, so "Smithay fixed it" and "the driver fixed it" are told apart | | bytes: `cargo test -p vaht-compositor --lib readback -- --ignored` |
| 3 DRM restore | yes | | yes | |
| 4 flip timeout | | | looks, but it is intermittent: no timeout in one run proves nothing | `journalctl -k` after ordinary exits |
| 5 stuck wdisplays | | | | `ps` after a session ends |
| 6 BadWindow noise | yes | yes: 200 X11 windows opened and dropped together | | |
| 7 mode blob | yes | | yes (needs the mode set) | |
| 8 nested EGL errors | | yes: gone since vaht does not ask for the buffer's age | | |
| 9 `MultiRenderer` API | yes | | | an API gap cannot be reproduced |
| 11 overlay planes | | | | enable them on NVIDIA and look |
| 12 Steam, MangoHud | | | | launch a game |
| 17 mako replace crash | | | | read `dbus/xdg.c` on main; send an update with `notify-send -r` and the tag hint |
| 18 output off or on holds up the others | | | | change profiles with a video playing |
| 19 pixels in trace logs | yes | | | the test `a_picture_uploaded_is_not_written_into_the_log` |
| 21 X programs soft on scaled outputs | | | | `xrandr --listmonitors` from an X program on a scaled output: a size smaller than the output's mode is the problem |
| 22 keys lost when the focus is taken away | | | | the test `reset_leaves_the_focus_on_its_setting_where_space_adds_a_name` without its wait for the frame |
| 23 hinted glyphs lose their top row | | | | the outputs picture's labels with hinting left on |
| 24 XSETTINGS not sent | yes | | | the test `x_programs_are_told_the_desktops_settings_and_hear_them_change` without `send_queued` |
| 26 nested swaps wait twice | yes | | | the frames `vaht nested` draws in a drag, with and without the variables |

Run it before updating Smithay or calloop, and now and then.
`./checks` never runs it. When an entry is added here, add its entry to the
manifest, and a probe if one can be written; when a problem is fixed, take the
workaround out and note the version.

Last run on 2026-12-23, on Smithay `907cdaa` (`--probe` on this machine,
source checks also on main): every problem it can see was still there (issues
1, 2, 6, 8 and 13 reproduced; 3, 7, 9, 15 and 19 as source; 4 in the
kernel log of Dec 22 and 23; `--drm` has not been run yet). Smithay's main was
`907cdaa` itself, calloop's newest release 0.14.5,
mako's 1.11.0 with the bug still on its main branch, Xwayland's 26.1.0, and
GTK's 4.24.2, with 4.25 unreleased and nothing for 22 or 23 in its news.

## Environment

Everything below was seen on one machine unless it says otherwise.

| | |
|---|---|
| Machine | Lenovo Legion laptop, Ryzen 9 5900HX, RTX 3080 Laptop GPU (the only GPU `/dev/dri` shows: `card1`, `renderD128`) |
| Displays | HDMI-A-1 and DP-2, both 1920x1080, both on the NVIDIA GPU |
| Driver | NVIDIA 620.73.04 (`nvidia_drm`, `nvidia_modeset`; kernel taint `OE`) |
| Kernel | 6.18.65-1-lts (Arch Linux) |
| Rust | 1.99.1 |
| smithay | git rev `ae6921bbbf464ae90122f0c184e95e89093a4257` (workspace `Cargo.toml`) |
| calloop | 0.14.5 (also 0.13.0 in `Cargo.lock`, for other crates) |
| vaht | `443f6cd` (own readback) through `cf638ea`, plus the commit that adds this file |

The table is the machine as the first entries were written. Since then:
driver 620.85.02 (open kernel modules), kernel 6.18.68-2-lts, a third output (eDP-1, 2560x1600),
Smithay pinned at `907cdaa`; each later entry names what it was seen on.

Paths into smithay are in `~/.cargo/git/checkouts/smithay-*/ae6921b/`.

---

## 1. calloop: removing a source that returned `PostAction::Disable` warns

- **Project:** calloop (`src/loop_logic.rs`, `src/sources/generic.rs`)
- **Status:** not filed

**Symptom.** A WARN, once per Xwayland server, when it is dropped (at exit, and
whenever an Xwayland instance is replaced):

```
WARN calloop::loop_logic: Failed to unregister source from the polling system: IoError(Os { code: 2, kind: NotFound, message: "No such file or directory" })
```

vaht users see it in the terminal at every exit and take it for a failure.
(The same warning also came from vaht's own code every time a dialog closed,
which made it look like it happened mid-session; that was vaht's bug and is
fixed, see **vaht** below.)

**Cause.** Smithay's `XWayland` source returns `PostAction::Disable` once the
server is ready (`src/xwayland/xserver.rs`, `process_events`), after which
calloop has already unregistered its descriptor from epoll. Later,
`LoopHandle::remove` (`loop_logic.rs`, `fn remove`) calls `source.unregister`
unconditionally, which reaches `Generic::unregister` (`generic.rs`:
`poll.unregister(&self.file.as_ref().unwrap().0)?`) and fails with `ENOENT`
because the descriptor is no longer registered. The warning is logged at
`loop_logic.rs`, in `remove`.

**How to see it.** Run any compositor that inserts `smithay::xwayland::XWayland`
as a calloop source, let Xwayland become ready, then drop the source. In vaht:
run it nested inside another Wayland session with Xwayland enabled (the
default), start any X11 program (`xterm`), stop vaht with SIGTERM. The warning is logged right after `stopping` and before smithay's
`Cleaning up X11 lock.` An instrumented build confirmed it comes after every
field of vaht's own Xwayland state is dropped, at the drop of the `XWayland`
source itself.

**Not isolated.** There is no standalone calloop reproduction yet. Expected to
reproduce with a `Generic` source whose callback returns `PostAction::Disable`,
followed by `handle.remove(token)`.

**Fix (likely).** Either calloop's `remove` should skip `unregister` for a
source already disabled (it tracks enabled/disabled for `PostAction`), or
`Generic::unregister` should tolerate a descriptor that is not registered.

**vaht.** Harmless; nothing to do for the Xwayland case. vaht itself had the
same bug once: the reader of a dialog's error output (`launcher.rs`,
`read_errors`) returned `PostAction::Disable` when the dialog ended and was
dropped afterwards, so every closed dialog (the Run dialog, settings) logged the
warning. It now returns `PostAction::Remove`, and the test
`a_dialog_that_closes_leaves_no_warning_from_the_event_loop` fails with the old
behavior. Any source that returns `Disable` and is later dropped will trigger
it.

---

## 2. smithay (GLES): reading a frame back stalls in `map_texture` on NVIDIA

- **Project:** smithay (`src/backend/renderer/gles/mod.rs`: `copy_framebuffer`,
  `copy_texture`, `map_texture`); possibly also NVIDIA's driver
- **Status:** not filed

**Symptom.** After `ExportMem::copy_framebuffer`, the call to `map_texture`
blocks for the readback: about 1.25 ms for a 1920x1080 frame on an idle GPU,
and 15–22 ms while other programs (a video, OBS, wdisplays) keep the GPU
busy. In vaht it held up the compositor's thread at every screenshot and every
screen-sharing frame (`reading a capture's pixels was slow ... mapping_milliseconds=22`).
A fence made after `copy_framebuffer` does not help: it is reached at once,
before the copy has finished.

**Cause.** `copy_framebuffer` (and `copy_texture`) create the pixel-pack buffer
with `BufferData(PIXEL_PACK_BUFFER, size, NULL, STREAM_DRAW)`. `STREAM_DRAW` is
the hint for data the CPU writes and the GPU reads; a buffer the GPU writes and
the CPU reads wants `STREAM_READ`. On this driver the copy into a `STREAM_DRAW`
buffer is not ordered with the GL command stream's fences, so the wait happens in
`MapBufferRange`.

**Measurements** (RTX 3080 Laptop, driver 620.73.04, 1920x1080 BGRA, idle GPU,
one `ReadPixels` into a pack buffer, then `FenceSync` and `ClientWaitSync`, then
`MapBufferRange`, then a copy of the bytes out; six rounds each, steady values):

| usage hint | fence reached after | map | copy out |
|---|---|---|---|
| `STREAM_DRAW` (smithay's) | 0.09 ms | 1.25 ms | 1.2 ms |
| `STREAM_READ` | 1.3 ms | 0.00 ms | 1.5 ms |
| `DYNAMIC_READ` | 1.4 ms | 0.00 ms | 1.4 ms |
| `STATIC_READ` | 1.3–2.5 ms | 0.00 ms | 1.7 ms |

`ReadPixels` straight into client memory: about 1.5 ms. With `STREAM_READ` the
fence covers the readback, and mapping afterwards waits for nothing.

**Reproduce.** The two ignored tests in `crates/vaht-compositor/src/readback.rs`
(`cargo test -p vaht-compositor --lib readback -- --ignored`) render on the
machine's first render node and compare smithay's readback with the
`STREAM_READ` one byte for byte, and time both after a fence. They need a GPU.
Other drivers are untested; Mesa may not care about the hint.

**Fix.** Use `STREAM_READ` for the pack buffer in `copy_framebuffer` and
`copy_texture`. Also document that `map_texture` may block until the GPU is done.

**Related gap (same area).** There is no public way to get a fence for "the
readback is done": `GlesRenderer::export_sync_point` is private, and
`ExportMem` has no asynchronous variant. vaht gets one by rendering an empty
frame on the same framebuffer and calling `Frame::finish()`, whose
`SyncPoint` is created after the commands already issued. A public
`create_sync_point` (or a `copy_framebuffer` that returns one) would remove
that trick.

**vaht.** Does its own readback in `readback.rs` (raw GL through
`GlesRenderer::with_context`, `STREAM_READ`, an `ExportMem` fallback for
renderers without GL), and waits on the fence from the event loop.

---

## 3. smithay (DRM): restoring the display state at drop fails, logs ERROR, and can block 3 s

- **Project:** smithay (`src/backend/drm/device/atomic.rs`,
  `impl Drop for AtomicDrmDevice`)
- **Status:** not filed

**Symptom.** At every exit on NVIDIA, an ERROR line:

```
ERROR drm_atomic: smithay::backend::drm::device::atomic: Failed to restore previous state. Error: Invalid argument (os error 22)
```

It appeared in every ended session log vaht had kept (four of four). In some
exits the commit also waited about 3 seconds first (see issue 4), so the
outputs sat on the last frame for that long.

**Cause.** The drop path builds an atomic request from every property captured
when the device was opened (`old_state`) and commits it with `ALLOW_MODESET`
(`atomic.rs`, lines about 243–275). On NVIDIA that request is refused with
`EINVAL` every time. Why is **not known**: the request is logged at `trace`
(`Previous state: ...`) and was not inspected. Suspects: properties that are
immutable or read-only, a framebuffer or blob id owned by the earlier DRM
master (the console), or a connector state that no longer matches. The console
still comes back afterwards, so the kernel's own fbdev restore does the job.

**Suggestions for the maintainers.**
- Skip properties that cannot be set (`IMMUTABLE`), and commit per CRTC so one
  refusal does not lose the rest.
- Wait for any pending page flip before the restore commit (the 3 s wait).
- Log a refusal at `warn`/`debug` once instead of ERROR on every exit, or let
  the owner opt out.

**vaht.** `GpuDevice::prepare_to_let_go` calls `DrmDevice::pause()` (which
marks the device inactive, so `Drop` skips the restore, and drops master)
before letting go, for drivers whose quirk says the restore is refused
(`GpuQuirks::restores_state_at_exit`, false for NVIDIA). It works: none of
the four exits of Dec 21 to 24 (driver 620.85.02) logged the ERROR.

---

## 4. NVIDIA kernel driver (`nvidia-drm`): turning an output off waits 3 s for a flip event that is only delivered late ("Flip event timeout")

- **Project:** NVIDIA/open-gpu-kernel-modules (`kernel-open/nvidia-drm`)
- **Status:** not filed, and not planned; **Symptom** to **Not known** are
  written to be pasted into a report

**Symptom.** An atomic commit that turns an output off sometimes blocks for
3 s, then the kernel logs:

```
kernel: [drm:nv_drm_atomic_commit [nvidia_drm]] *ERROR* [nvidia-drm] [GPU ID 0x00000100] Flip event timeout on head 2
kernel: WARNING: CPU: 5 PID: 300 at nvidia-drm/nvidia-drm-crtc.h:371 __nv_drm_handle_flip_event+0x1f8/0x210 [nvidia_drm]
```

The WARNING's stack is the `nvidia-modeset/` thread's: `_main_loop`,
`nvKmsKapiHandleEventQueueChange`, `nv_drm_event_callback`.

**Seen on.** Driver 620.85.02 (open kernel modules), kernel 6.18.68-2-lts,
RTX 3080 Laptop GPU, `nvidia_drm` with `modeset=Y fbdev=Y vblank=N`; DP-2 and
HDMI-A-1 at 1920x1080 60 Hz, eDP-1 at 2560x1600. Also on kernel 6.18.67-lts.

**Reproduction.** With three outputs on, turn them off one after the other,
each with its own blocking `ALLOW_MODESET` commit (`ACTIVE` 0, no `MODE_ID`,
its planes and connector detached), with no pause between them. It is
intermittent: four of the ten exits from Dec 24 to 26, 2026 had one timeout.

| Exit (local time) | Outputs in the order turned off, and how long each took |
|---|---|
| Dec 24 15:44:58 | HDMI-A-1 109 ms, eDP-1 428 ms, DP-2 38 ms |
| Dec 24 23:20:24 | DP-2 53 ms, eDP-1 411 ms, HDMI-A-1 73 ms |
| Dec 25 00:14:18 | DP-2 79 ms, HDMI-A-1 97 ms, **eDP-1 3455 ms** |
| Dec 25 01:04:54 | eDP-1 407 ms, **DP-2 3098 ms**, HDMI-A-1 refused |
| Dec 25 14:37:32 | eDP-1 432 ms, DP-2 66 ms, HDMI-A-1 75 ms |
| Dec 25 23:31:24 | DP-2 68 ms, **eDP-1 3452 ms**, HDMI-A-1 refused, 431 ms |
| Dec 25 23:59:03 (200 ms apart) | eDP-1 457 ms, DP-2 63 ms, HDMI-A-1 75 ms |
| Dec 26 14:11:52 (200 ms apart) | eDP-1 443 ms, HDMI-A-1 98 ms, DP-2 39 ms |
| Dec 26 14:17:10 (200 ms apart) | DP-2 51 ms, HDMI-A-1 51 ms, **eDP-1 3608 ms** |
| Dec 26 22:47:15 (200 ms apart) | DP-2 57 ms, HDMI-A-1 82 ms, eDP-1 399 ms |

"Refused" is `EACCES`: vaht had given up its session by then (below). It is
not only at exit: all three outputs put to sleep on Dec 25 at 01:50:01 had
two timeouts in a row, 6.6 s in all, and a profile that turned outputs off on
Dec 22 at 07:41:48 had one.

**Cause (likely; read in the driver's source at 620.85.02, not traced).**

- `nv_drm_atomic_commit` (`nvidia-drm-modeset.c`), when blocking, waits up to
  `3 * HZ` for each head's `flip_list` to empty, which
  `__nv_drm_handle_flip_event` does on the flip's event. On a timeout it logs
  the error and empties the list itself. The commit holds `connection_mutex`
  all that time.
- The event is late, not lost. In all eight timeouts from Dec 22 to 25 the
  WARNING, which is the event finding the list already empty, came within 5 ms
  of the timeout (seven of them within 0.2 ms). So its delivery waits on
  something the commit lets go of as it returns.
- One thread delivers all events, in order (`nvKmsKapiHandleEventQueueChange`).
- When HDCP is disabled, inactive, restarted or failed on a display, NVKMS sends
  two events, one right after the other (`nvkms-event.c`): content protection
  changed, then topology changed.
- The first schedules `nv_drm_handle_content_protection_event_work`
  (`nvidia-drm-drv.c`), which takes `mode_config.mutex` and then waits for
  `connection_mutex`, which the commit holds.
- The second, on the event thread, takes `mode_config.mutex`
  (`nv_drm_handle_display_cp_topology_change`, `nvidia-drm-encoder.c`). If the
  work has it already, the event thread waits, and the flip event queued behind
  waits with it until the commit gives up. If the event thread is first,
  nothing stalls: that race would be why it is intermittent.

**Not known.** Whether these displays send HDCP events as they are turned off,
and why the first output turned off has never timed out in the ten exits above.
As root, kprobes on the two functions show the first; `echo w >
/proc/sysrq-trigger` during a stall writes the stack of every blocked task to
the kernel log, and would settle it.

**Suggestion for the maintainers.** Handle every event that needs
`mode_config.mutex` in a work item, as content protection changes are, so the
thread that delivers flip events takes no mode configuration lock.

**At its worst.** On Dec 7 at 21:15 and Dec 14 at 23:52:05 vaht closed the
device with its outputs on, and the kernel's console restore timed out on heads
0, 1 and 2, then on all three again: 21 s and 19.7 s, with vaht inside the
kernel and still holding the session, so the keyboard reached nothing. A frame
still on its way, an output in HDMI 2.0 mode and a client capturing are each not
needed: the second had none of them. Four earlier timeouts (Nov 30 and Dec 1)
are in logs since rotated away; the one of Dec 1 was at an exit.

**What vaht does,** at exit:

1. It tells the render thread to draw nothing more, then waits up to 500 ms for
   every frame on its way to land (`Compositor::land_frames`). Whether that
   helps is **not known**.
2. It turns every output off itself (`GpuDevice::blank_outputs`, with smithay's
   `DrmCompositor::clear`), so the console restore finds none to wait for. That
   works: no exit whose log was kept since has stalled there.
3. It takes each output's picture away (smithay's `DrmSurface::clear_plane`)
   just before turning it off, at exit, for sleep and for a profile
   (`GpuQuirks::clears_plane_before_turning_off`, NVIDIA alone). The driver
   expects a flip event only for a plane that showed something
   (`__will_generate_flip_event`), so turning the output off then waits for
   none; taking the picture away does wait for one, but without
   `connection_mutex`, so the work above cannot get stuck. It seems to
   help: the first four exits with it (Dec 26, 23:00) had no timeout and took
   1.4 s each. That is too few to be sure, and sleep is **not yet tried**.
4. It gives up on the render thread after 3 s (`RenderThread::SHUTDOWN_WAIT`)
   and lets go of the session, after which the kernel refuses the commits left
   (`EACCES`). That is why such an exit takes about 4 s (3.9 to 4.0 s seen) and
   not 3 s more for each output. It is no guarantee: an output refused is still
   on when the console comes back.

Turning everything off in one commit (smithay's `DrmDevice::reset_state`) was
not tried: the same commit as the device is opened took ten seconds with three
outputs on (`DrmGpu::open_device`). Waiting 200 ms between one output and the
next was tried and did not prevent it (the last four exits in the table).

**To check.** An exit without a timeout has no output near 3000 ms, and
`journalctl -k` no `Flip event timeout`:

```
grep -h 'turned the output off before' ~/.local/state/vaht/vaht.log*
journalctl -k --since 2026-12-26 | grep 'Flip event timeout'
```

---

## 5. wdisplays (and/or Mesa/NVIDIA EGL): a client survived its compositor, stuck in the kernel

- **Project:** wdisplays (or the driver); needs more data first
- **Status:** not filed; **Unverified** which project owns it

**Symptom.** After a vaht session ended, a `wdisplays` started in it was still
running 1h38m later: state `Sl`, parent PID 1, `wchan` =
`drm_syncobj_array_wait`, environment `WAYLAND_DISPLAY=wayland-1` and
`VAHT_SOCKET` of the old session. It never noticed the compositor was gone.
Because wdisplays is a single-instance `GApplication` (it uses
`g_application_register`, `g_application_get_is_remote`), every later launch
handed its request to the stuck copy and exited silently: "wdisplays does not
open". Killing it fixed that.

**What is known.** It was blocked in a DRM sync object wait, so it was waiting
on a GPU fence that was not signaled. wdisplays copies the screen with
`wlr-screencopy` (shared-memory buffers, per vaht's log) and draws with GTK3
and OpenGL. The vaht session it belonged to ended with the flip timeout of
issue 4.

**What is not.** Whether vaht ever left a fence unsignaled, whether the NVIDIA
driver stopped signaling fences when the compositor's DRM master went away, or
whether this is wdisplays' own wait. To gather next time, before killing it:
`cat /proc/<pid>/wchan`, `sudo cat /proc/<pid>/stack`, `journalctl -k`, and
which of the compositor's buffers it was waiting on.

---

## 6. smithay (XWM): bursts of `BadWindow` X11 errors at INFO

- **Project:** smithay (`src/xwayland/xwm`)
- **Status:** not filed

**Symptom.** Bursts of lines like

```
INFO smithay::xwayland::xwm: Got X11 Error err=X11Error { error_kind: Window, error_code: 3, sequence: 969, bad_value: 35651659, minor_opcode: 0, major_opcode: 18, extension_name: None, request_name: Some("ChangeProperty") }
```

20–40 lines within a second or two when X11 programs start, at INFO, in the
journal and the terminal. Seen in sessions with Steam, Brave and OBS running;
no single client was identified. The sequence numbers advance by about 40
between lines and the `bad_value` window ids by about 14, so one request is
sent per window as windows are created and destroyed in quick succession.

**Cause.** The window manager sets a property (`ChangeProperty`, opcode 18)
on a window the client has already destroyed; `BadWindow` is expected for that
race. In vaht's own sessions (Dec 18 to 24) every burst came about a second
after start, from `steam -silent` in the autostart script: six windows, each
erroring twice, about a second apart, as Steam's launcher runs twice. The
request is likely `X11Surface::set_mapped(false)` (it writes `WM_STATE`),
which vaht makes when a window unmaps, as Smithay's anvil does: a client that
unmaps and at once destroys a window wins the race. Nothing vaht could do
avoids it; only the level Smithay logs it at is wrong.

**Fix.** Ignore `BadWindow` for requests on windows known to be destroyed, or
log those errors at `debug`.

---

## 7. smithay (DRM): `Failed to destroy old mode property blob` at mode set

- **Project:** smithay (`src/backend/drm/surface/atomic.rs`)
- **Status:** not filed; minor

**Symptom.** After `Adding connector: HDMIA` / `Setting new mode: "1920x1080"`:

```
WARN smithay::backend::drm::surface::atomic: Failed to destroy old mode property blob: No such file or directory (os error 2)
```

Seen at the mode set that follows an output being rearranged (profile applied),
once or a few times per session log (1, 1 and 4 in three of five logs).

**Cause.** Not investigated. `ENOENT` suggests the blob id was already
destroyed (twice, or by the kernel with the previous state).

---

## 8. smithay (winit backend) on NVIDIA: EGL errors every frame when nested

- **Project:** smithay (`src/backend/egl`, winit backend), or NVIDIA's EGL
- **Status:** not filed; **Unverified** which project owns it

**Symptom.** Running a smithay compositor with the winit backend (nested in
another Wayland compositor) on this machine logs, at startup and again about
once per frame afterwards:

```
WARN  ...egl_context: smithay::backend::egl::error: Erroneous EGL call didn't set EGLError
ERROR smithay::backend::egl::ffi: [EGL] 0x300d (BAD_SURFACE) eglQuerySurface: EGL_BAD_SURFACE error: In internal function: Additional INFO may be available
```

(EGL platform `PLATFORM_WAYLAND_KHR`, version (1, 5).) The picture is correct;
only the log is affected. Also seen: the first winit event loop dispatch takes
60–100 ms. Only a development setup, so low priority.

**What vaht does.** Nothing for it, but the errors are gone (2026-12-28): the
only surface query was for the buffer's age, which vaht no longer asks for
since it draws each nested output into an image of its own.

---

## 9. smithay (multi-GPU): `MultiRenderer` offers no way to reach the renderer that holds offscreen buffers

- **Project:** smithay (`src/backend/renderer/multigpu/mod.rs`)
- **Status:** not filed; API request

`MultiRenderer: AsMut<<R::Device as ApiDevice>::Renderer>` returns the *render*
device's renderer, while `Offscreen::create_buffer` creates the buffer on the
*target* device when one is set (`self.target`). A caller that wants raw access
to the renderer that owns an offscreen texture (as vaht's `readback.rs` does,
to read it with its own GL calls) cannot tell which it is. vaht only uses
`single_renderer(...)`, where there is no separate target, so `AsMut` is
correct today. With render and display on different GPUs it would address the
wrong one. A `with_context`-style accessor for the target-side renderer, or
documenting that `AsMut` is the render side, would settle it.

---

## 11. NVIDIA proprietary driver: overlay planes show windows wrongly

- **Project:** NVIDIA; also noted in smithay's anvil, which does the same
- **Status:** not filed; **the symptom was not recorded**

vaht does not put windows on overlay planes on NVIDIA
(`GpuQuirks::allows_overlay_planes`, `backend/drm/plan.rs`), because the
driver "shows them wrongly" (`docs/design/04-smithay-mapping.md`); anvil
avoids them for the same reason. The repository does not say what the wrong
picture looks like. Before filing, enable them once on this machine
(`allows_overlay_planes: true` for NVIDIA), record what happens (wrong colors,
position, tearing, flicker?) with a screenshot or a photograph of the screen,
and the driver's version. They would also give direct scanout of more windows,
which matters for games.

---

## 12. Steam overlay and MangoHud do not draw on native Wayland games

- **Project:** Valve (Steam overlay, `gameoverlayrenderer.so`) and MangoHud
  (flightlessmango/MangoHud). Not a compositor bug; recorded because vaht's
  owner wants native Wayland, not Xwayland, to work for games.
- **Status:** not filed

**Symptom.** Golf With Your Friends (native Linux build) on vaht, running as a
native Wayland client:
- The Steam overlay does not appear. With `SDL_VIDEODRIVER=x11 %command%` (the
  game under Xwayland) the overlay works.
- `mangohud %command%` starts the game with no HUD. `MANGOHUD_DLSYM=1` made no
  difference.

**What is known.** As understood when this was looked at (not re-verified):
both overlays hook X11/GLX, and a game on Wayland draws through EGL, so there
is nothing for them to hook. It is a limitation of those programs, not of
vaht; the same setup on another Wayland compositor is expected to behave the
same, but that was not tried.

**To gather before filing.** The game's renderer (OpenGL via EGL, or Vulkan?),
the MangoHud version and whether `MANGOHUD_CONFIG`/`mangohud --dlsym` or the
Vulkan layer path is the supported one for it; whether the Steam overlay works
for a Vulkan/Wayland game. The frame-pacing finding from the same session
(frame callbacks on every render pass made a game draw too much) was vaht's
own and is fixed.

## 13. smithay (xdg-shell): `surface missing from known toplevels` logged at ERROR

- **Project:** Smithay/smithay, `src/wayland/shell/xdg/mod.rs`
  (`ToplevelSurface::pre_commit_hook`).
- **Status:** not filed

**Symptom.** vaht's log has `ERROR smithay::wayland::shell::xdg: surface
missing from known toplevels`, once every minute or two while Dark Souls,
Steam and OBS were open (four times in one session of ten minutes).

**What is known.** Reproduced (probe 13, `tools/upstream-watch --probe`; a
headless vaht and a client that makes an `xdg_surface` and `xdg_toplevel`,
destroys the toplevel before acknowledging the first configure, then attaches
a buffer and commits): the client commits a buffer without acknowledging a
configure, which is `xdg_surface.unconfigured_buffer`, a protocol violation by
the client. With the toplevel alive Smithay ends the connection with that
error and logs nothing (the probe's control). With the toplevel destroyed, the
hook goes to post the error on the toplevel's `xdg_surface`, but looks the
toplevel up in `known_toplevels` and does not find it, so it logs this line,
posts nothing, and the client carries on. So it is the client's violation plus
a gap in Smithay; vaht's own part is nothing (the sequence needs no vaht
behavior). Dark Souls' window replacement and Wine's role recreation, tried
as the test client's `replace_window_after_closing_it` and
`recreate_window_role`, do **not** cause it. Which program causes it in the
real session was **unverified** when this was written; vaht now warns with the
client's pid and app id (`a client attached a buffer to a surface whose
toplevel it destroyed`), once in ten seconds.

**Fix.** Post the error through the surface's `xdg_surface` (the hook knows
it) instead of requiring the toplevel, so the client is told, or log at a
lower level with the client's id.

**What vaht does.** `note_buffer_without_toplevel` (protocols/surfaces.rs) names
the client in a warning, which Smithay's line does not.

## 14. NVIDIA proprietary driver: other processes' GPU calls wait while one sets up or tears down GPU work (100-300 ms at a game's exit)

- **Project:** NVIDIA's proprietary kernel driver (`nvidia.ko`, driver 620.73.04
  on kernel 6.18 LTS, RTX 3080 Laptop).
- **Status:** not filed

**Symptom.** When a game closes, the compositor's main thread is blocked for
100-300 ms in whatever GPU call it makes next, so both outputs stop updating
for that long: a frame's draw (113, 147 and 303 ms seen, in `render_frame`) or
the handling of a screen-capture request (113 ms, from the desktop portal OBS
captures through). Dark Souls Remastered under Proton and Arc Raiders; the
user confirmed the timing at two exits ("the moment I exited").

**What is known.** `tools/stall-watch` sampled vaht's main thread at two of
the exits, 126 ms each, once while handling the portal's request and once
inside a frame's draw: 37 of 39 and 38 of 39 samples in state `D`
(uninterruptible sleep) in the kernel function `os_acquire_rwlock_read`, a lock
inside NVIDIA's driver, so the thread was waiting, not computing. The other
spikes (147 ms, 303 ms) were seen by vaht's own timing at exits before the
sampler existed, and are the same kind but not sampled. Who holds the lock is
**unverified**; the timing makes the game's GPU contexts being torn down the
likely holder.

Not only games: on 2026-12-24, vaht-settings' 17 window tests, each a GTK 4
program drawing with the GPU, held up vaht's render thread about 20 times in
7 seconds, for 13-56 ms each, with 1-3 ms of it on a CPU and the rest in
`os_acquire_rwlock_read` and `nvkms_ioctl_from_kapi_try_pmlock`. Nearly all
of the "took long to compose" warnings in the user's logs from Dec 18-24 (229
of 249) came while vaht's tests ran, and none came when the same 16 cores were
kept busy by 64 plain CPU loops. With the test windows drawing in software
(`GSK_RENDERER=cairo`, `GDK_DISABLE=gl,vulkan`), the same tests made no
stalls, and a full `./checks` logged no slow frame. So any program setting up
or tearing down a GPU context can hold the lock; a game's exit is only the
longest.

**To gather before filing.** The lock's holder (a kernel stack of the game's
process at exit, which needs root: `/proc/PID/stack`), and whether newer
drivers do it.

**What vaht does.** Its GPU and KMS calls run on a render thread of its own
(`docs/design/05-render-thread.md`), so a stall delays only the picture: input
and clients, on the control thread, keep their pace. `tools/stall-watch
--thread vaht-render` shows the render thread waiting. Each stall is logged
with where it was (`a frame took long to compose and send to the output`,
`the work after a wait for events took long` with the client named).

## 15. smithay (Xwayland): the server inherits the compositor's blocked signals

- **Project:** Smithay (`src/xwayland/xserver.rs`, `XWayland::spawn`).
- **Status:** not filed

**Symptom.** A compositor that blocks SIGTERM, SIGINT, SIGHUP and SIGCHLD to
read them through a signalfd (as vaht does, and as any calloop `Signals` user
does) starts Xwayland with those signals still blocked: `SigBlk` in
`/proc/PID/status` of the Xwayland process reads `0000000000014003`. `kill
-TERM` then does not stop it, and the programs it starts (`xkbcomp`) inherit the
same mask.

**Cause.** `spawn` runs `Command::new("Xwayland")`. `std::process::Command`
passes the calling thread's signal mask to the child, and Smithay's `pre_exec`
only clears the close-on-exec flag of the sockets. No parameter lets the
compositor add its own `pre_exec` or clear the mask.

**Fix, if filed.** Clear the mask in that `pre_exec` (`sigprocmask` with an
empty set), or let the caller pass a closure to run before the exec.

**What vaht does.** `ProcessSignals::unblocked_during` (signals.rs) unblocks
the four signals in the starting thread for the duration of the spawn, then
blocks them again. In that instant a stop request ends vaht without its clean
stop, and a child's exit goes unreaped until the next one. The end-to-end test
`xwayland_does_not_inherit_the_signals_vaht_blocks` reads the mask of the
running Xwayland.

---

## 17. mako: replacing a notification by number and tag at once crashes it

- **Project:** mako (emersion/mako)
- **Status:** not filed; still on main on 2026-12-23

**Symptom.** A `Notify` that names the notification it replaces and also
carries `x-canonical-private-synchronous` (or `x-dunst-stack-tag`) aborts mako.
Under vaht, dragging the brightness slider made its notification flicker and
then stop: D-Bus kept starting mako again, and each update killed it.

**See it.** With mako 1.11.0 running:
```
h=string:x-canonical-private-synchronous:level
id=$(notify-send -p -h $h Level 1)
notify-send -r $id -h $h Level 2
```
In an isolated instance mako aborted at the first update (`free(): chunks in
smallbin corrupted`); without the hint it took 100 updates.

**Cause.** `handle_notify` (`dbus/xdg.c`) takes the notification numbered
`replaces_id`, gives it the tag, and then looks for another with that tag:
`get_tagged_notification` finds the same one, which is inserted after itself
and destroyed while still in use.

**Fix, if filed.** Skip the tagged replacement when the one found is the
notification itself (`replace_notif != notif`).

**What vaht does.** It sends no tag hint: each notification replaces the last
by its number (`notifications.rs`). Other programs that send both still crash
mako.

## 18. NVIDIA proprietary driver: turning an output off or on holds up every output

- **Project:** NVIDIA's proprietary kernel driver (`nvidia.ko`, driver
  620.85.02, RTX 3080 Laptop).
- **Status:** not filed

**Symptom.** When an output profile turns outputs off, outputs that stay on
stop updating for about half a second (a video on one visibly freezes).
Turning on a laptop panel at 2560x1600 does the same for about 0.3 s.

**What is known.** `perf record` as root, sampling vaht's render thread on
leaving a three-output profile (2026-12-17): one atomic commit, under
Smithay's `DrmCompositor::clear`, took 454 ms, the samples in the `nvidia`
and `nvidia_modeset` modules. The commit is a blocking one, and the render
thread draws every output, so none gets a frame meanwhile. Which output's
commit it was is **unverified**, as is where the time of turning the panel on
goes (the thread sleeps in the kernel then, which sampling does not see).

It can be far worse: on Dec 22 at 14:41:44 UTC, changing to a one-output
profile held the render thread 3.6 s, and the kernel logged `Flip event
timeout on head 2` (issue 4's timeout, outside an exit).

**Fix.** Unknown. A non-blocking commit might let the other outputs go on, if
the driver does not hold them anyway (**unverified**). Smithay has no such
way, and vaht does not go around it: the user decided on 2026-12-17 that half
a second on a profile change is not worth leaving Smithay's way of doing it.

**What vaht does.** Nothing.

## 19. smithay (renderer): trace spans record the pixels being uploaded

- **Project:** Smithay (`backend/renderer`), at revision ae6921b.
- **Status:** not filed

**Symptom.** With `trace` on for the renderer, the log takes whole pictures
as text: 147 MB in 84 lines over ten seconds, the largest 35 MB, one 1920x1080
upload. Building them on the thread that draws froze every output for more
than ten seconds (2026-12-17).

**Cause.** `#[instrument(level = "trace", skip(self))]` on `import_memory` and
`update_memory` (GLES and multi-GPU renderers) records `data`; `skip(renderer)`
on `MemoryRenderBuffer`'s `import_texture` (`element/memory.rs`) records
`self`, the buffer and its bytes.

**Fix.** Skip `data` and `self` in those annotations (`skip_all`, naming the
fields worth having, such as size and format).

**What vaht does.** Refuses those spans by name whatever the log filter says
(`PixelSpans` in `crates/vaht/src/logging.rs`).

## 20. smithay (Xwayland): an X event is dropped after the primary output is set

- **Project:** Smithay (`xwayland/xwm`), at revision ae6921b.
- **Status:** not filed; fixed in Smithay by 908eee4889 (2026-12-06), which vaht has had since its pin moved to 5470feec6e (2026-12-22)

**Symptom.** After `X11Wm::set_randr_primary_output`, the next program's
window never shows: its map request is ignored.

**Cause.** The call records its own sequence number in `sequences_to_ignore`,
and every event carrying that number is dropped. An X event carries the number
of the last request the server took from the window manager, so another
program's events carry it too until the manager sends another request.

**Fix.** Ignore only the events the request itself causes (RandR's
notifications), or send a request after it that moves the number on.

**What vaht does.** Nothing: it calls it once (`tell_primary_output` in
`xwayland.rs`).

## 21. Xwayland: X programs on a scaled output are drawn at 1× and enlarged

- **Project:** Xwayland (xorg-server 26.1.0, `hw/xwayland`).
- **Status:** not filed; rootless Xwayland has no scaling in this version, so it is a missing feature and not a bug.

**Symptom.** On an output with a scale above 1 (vaht's `eDP-1` is 3.0), an X
program has the right size but is soft: its pixels are enlarged by the scale.
Wayland programs are sharp.

**Cause.** With a headless vaht at scales 1, 1.5 and 2 on a 1920x1080 output,
Xwayland reports the monitor as 1920x1080, 1280x720 and 960x540, the output's
logical size. In the source, X space is the xdg-output logical size
(`output_get_logical_extents`, `xwayland-output.c`). The buffer scale and the
input multiplier (`global_surface_scale`) only change when Xwayland is not
rootless (`xwl_screen_update_global_surface_scale`), and fractional scale is
off when rootless (`xwl_screen_should_use_fractional_scale`, both in
`xwayland-screen.c`). `-hidpi` is accepted and does nothing rootless.

**Fix.** Rootless scaling in Xwayland. Without it, a compositor must tell
Xwayland outputs whose xdg-output logical size is the physical size times a
scale it picks (the one lever there is), convert X geometry and pointer
coordinates itself, and publish `Gdk/WindowScalingFactor` and a scaled
`Xft/DPI` over XSETTINGS. One scale then serves every X program, so outputs of
different scales disagree. Hyprland's answer is `force_zero_scaling`: sharp
programs that do not scale, which the user sizes with `GDK_SCALE`
(wiki.hypr.land, Configuring, XWayland).

**What vaht does.** Nothing: X windows are placed and sized in logical pixels
and enlarged by the renderer. The README says so.

## 22. GTK 4: keys typed before the next frame are lost when the focused widget is taken away

- **Project:** GTK (GNOME/gtk), 4.24.2.
- **Status:** not filed

**Symptom.** Taking away or hiding the widget that has the focus (Escape
closing the Rules window's fields, Reset hiding itself) loses every key that
arrives before the window's next frame, even if vaht gives the focus to
another widget at once. At the next frame GTK, if vaht did not, gives the
focus to a widget of its own choosing, which a scrolled window then scrolls
to: in the Global settings window, the next section's heading after Reset.

**See it.** In `reset_leaves_the_focus_on_its_setting_where_space_adds_a_name`
(`crates/vaht-settings/tests/windows/settings.rs`), drop the wait for the
window's frame after Reset: the Space after it does nothing, though the focus
is already on Add (3 of 3 on 2026-12-23). A key controller in the capture
phase on the window sees none of those keys. Seen with `WAYLAND_DEBUG=client`
and `GDK_DEBUG=events` earlier: every key reaches the window's `wl_keyboard`
and GDK makes an event of each.

**Cause.** Not found. `gtk::Window::focus()` right after the widget is taken
away is still that widget (a `GtkText` with no root, or a hidden button), and
moving the focus forward from inside a holder starts from it, out of the
holder. Where GTK drops the keys was not found. **Unverified:** that they are
sent towards the old focus until the frame.

**Fix, if filed.** GTK moves the focus off a widget, or clears it, when the
widget leaves the window or is hidden, and sends keys to the focus at the
time they arrive.

**What vaht does.** Every window's `show` marks the focus first
(`widgets::mark_focus`) and, if the widget that had it is gone or hidden,
gives it to the first widget that takes it in the nearest holder still shown
(`widgets::keep_focus`), so nothing scrolls away. The Rules, Bindings and
Menus windows move it to the edited row themselves when the fields close, and
`widgets::rebuild` keeps it on a field of the same name. The keys typed before
the next frame are still lost; a person does not type that fast.

## 23. GTK 4: the GPU renderer cuts the top row off hinted glyphs

- **Project:** GTK (GNOME/gtk), 4.24.2.
- **Status:** not filed

**Symptom.** Text that vaht's Output settings window draws itself (the names
on the outputs in its picture, at 12 and 15 pixels in DejaVu Sans, the
window's font in the test session) lost the top row of pixels of every
flat-topped letter: the top bar of E, H, D and L, and the tops of h, d and l.
Round letters such as S kept theirs. A plain `GtkLabel` with the same text in
DejaVu Sans at 15 pixels is cut the same way; the window's own labels, at
10 points (13.33 pixels), were not seen cut.

**See it.** Take the font options out of `OutputPicture::layout`
(`crates/vaht-settings/src/outputs/picture.rs`), open the Output settings
window, and screenshot it: at 1:1, the E of an output's name has no top bar
row, which `GSK_RENDERER=cairo` draws (full brightness, 255 on 10). Or put a
`GtkLabel` with the markup `<span font_desc="DejaVu Sans 15px">HEADLESS</span>`
in the window: the same row is missing under the GL renderer and drawn under
Cairo. Vulkan failed to start in the headless test session and was not tried.
`gtk-font-rendering=manual` with `gtk-xft-hintstyle=hintnone` in
`settings.ini` also draws it whole. Fontconfig here has slight hinting on
(`fc-match -v Sans`: `hintstyle: 1`). Seen 2026-12-23; the sizing below is
unchanged on GTK's main branch that day.

**Cause.** `gsk_gpu_cached_glyph_lookup` (`gsk/gpu/gskgpucachedglyph.c`, read
at the 4.24.2 tag on GitHub's mirror) sizes the glyph's image from
`pango_font_get_glyph_extents` of the font reloaded with the default hint
style, then draws the glyph with `pango_cairo_show_glyph_string`. With slight
hinting, cairo moves a flat top up to the pixel grid, above the extents Pango
gave, and the row there falls outside the image. A round top already reaches
past the cap height, so its extents have room. **Unverified:** that Pango's
extents are the unhinted outline's; the rows lost fit it.

**Fix, if filed.** GTK sizes a glyph's image by the hinted outline it draws,
or pads it by a row on each side.

**What vaht does.** `OutputPicture::layout` gives the picture's text a Pango
context with hinting off, so the outline drawn and its extents agree. GTK's own
widgets are left as they are.

## 24. smithay (Xwayland): XSETTINGS and the root cursor are not sent when set

- **Project:** Smithay (`xwayland/xwm`), at revision 907cdaa; the same on
  its main branch on 2026-12-24.
- **Status:** not filed

**Symptom.** After `X11Wm::set_xsettings`, X programs see the old settings
until the window manager happens to send another request: a change of the
desktop's icon theme or cursor did not reach them while the X side was idle.
`X11Wm::set_cursor` is the same.

**See it.** `x_programs_are_told_the_desktops_settings_and_hear_them_change`
(`crates/vaht/tests/end_to_end/xwayland.rs`) fails with the call to
`send_queued` in `publish_x_settings` taken out: the settings read after the
change are the old ones.

**Cause.** `Settings::update` (`xwayland/xwm/settings.rs`) changes the
property through the window manager's connection and does not flush it;
`set_cursor` ends without a flush too. x11rb sends queued requests only when
flushed or when a reply is awaited.

**Fix, if filed.** Flush the connection at the end of `set_xsettings`,
`remove_xsettings`, `clear_xsettings` and `set_cursor`, as `set_showing_desktop`
does.

**What vaht does.** `XwaylandServer::send_queued` restacks nothing, which
grabs and lets go of the server and flushes, after each of the two calls.

## 25. GTK 4: a built-in high-contrast or dark theme leaves its preferences to the next

- **Project:** GTK 4.24.2 (`gtk/gtkcssprovider.c`); the same on its main
  branch on 2026-12-25.
- **Status:** not filed

**Symptom.** A program that names `HighContrast` as its theme
(`gtk-theme-name`), then `Adwaita`, is still drawn in high contrast; after
`HighContrastInverse` or `Adwaita-dark`, `Adwaita` stays dark whatever the
desktop prefers. Resetting the setting does the same. A window of vaht's
moved from an output whose `dialog_theme` is `HighContrast` to one that
matches the system kept the high contrast.

**See it.** In a GTK 4 program, set `gtk-theme-name` to
`HighContrastInverse`, then to `Adwaita`: the window stays dark. With the
desktop preferring light, a capture of it matches the first theme, not a
fresh window's.

**Cause.** `gtk_css_provider_load_named` sets the provider's own
`prefers_color_scheme` and `prefers_contrast` from the variant it loads, and
the built-in aliases load the default theme's `hc`, `hc-dark` or `dark`
variant. The settings' theme provider is that provider, and `get_theme_name`
(`gtk/gtksettings.c`) reads the variant of the next theme from those same
two properties, which the settings' `gtk-interface-color-scheme` and
`gtk-interface-contrast` reach only through a binding that copies them when
they change.

**Fix, if filed.** `get_theme_name` reads the preferences from the settings,
not from the provider, or `load_named` leaves the provider's preferences
alone.

**What vaht does.** `Appearance::name_theme` (`vaht-settings/src/appearance.rs`)
notifies `gtk-interface-color-scheme` and `gtk-interface-contrast` before
each change of the theme, so the binding copies the real preferences back.

## 26. smithay (winit backend): swapping buffers waits for the host although vsync is off

- **Project:** Smithay (`src/backend/egl`, winit backend), at revision 907cdaa
- **Status:** not filed

**Symptom.** Nested, a window dragged for two seconds on a 60 Hz host was drawn
88 times, most frames 17 or 33 ms apart, and each swap held the event loop up
for about 15 ms. With the driver told not to wait, it was drawn about 128 times
and nothing was held up (NVIDIA, 2026-12-28).

**See it.** `vaht nested` with trace logging of `vaht_compositor::compositor`,
its programs started with `__GL_SYNC_TO_VBLANK=1` set for vaht itself: count
"frame drawn" while `vaht pointer drag --over 2` drags a window.

**Cause.** The winit backend asks for a context without vsync
(`GlAttributes { vsync: false }`), as winit itself waits for the host's frame
callback before it asks for a redraw. That only chooses an EGL configuration
that allows a swap interval of 0; `eglSwapInterval` is never called, and EGL's
default is 1. So `eglSwapBuffers` waits for the host's callback, and then winit
for the next.

**Fix, if filed.** Call `eglSwapInterval` with 0 when `vsync` is false, once the
surface is current.

**What vaht does.** `vaht nested` starts the nested vaht with
`__GL_SYNC_TO_VBLANK=0` (NVIDIA) and `vblank_mode=0` (Mesa)
(`NESTED_SWAP_VARIABLES`), which its programs do not get. A plain `vaht` started
in a session waits twice.

## 27. smithay (winit backend): nothing drawn reaches the window on NVIDIA's driver

- **Project:** Smithay (`src/backend/winit`, `src/backend/renderer/gles`), at
  revision 907cdaa
- **Status:** not filed

**Symptom.** A nested vaht with one output was a black window, while programs in
it ran and its own screenshots were right. With two outputs it showed as it
should. Every frame of the window was lost, a plain rectangle drawn last too
(NVIDIA 620.85.02, 2026-12-28; Mesa's software renderer shows it).

**See it.** Take `draw_into_the_window` out of `backend/winit.rs` and run
`vaht nested --outputs A=1280x720 -- foot` on NVIDIA's driver.

**Cause.** `GlesRenderer::supported_capabilities` makes the context current for
the first time without a surface. OpenGL ES then starts with the default
framebuffer's draw buffer at `GL_NONE`, not `GL_BACK`, and it stays so when the
window's surface is made current later: `glGetIntegerv(GL_DRAW_BUFFER0)` says 0
in the window's frame. With two outputs the same frames did show, and niri's do
on the same backend; why is not known.

**Fix, if filed.** In `GlesTargetInternal::make_current`, call `glDrawBuffers`
with `GL_BACK` after binding framebuffer 0 for a surface; or make the context
current with the window's surface first.

**What vaht does.** `WinitBackend::draw_into_the_window` calls `glDrawBuffers`
at the start of each frame of the window.

## 28. smithay (GLES renderer): a framebuffer object is made for every frame

- **Project:** Smithay (`src/backend/renderer/gles/mod.rs`), at revision 907cdaa
  and on master on 2026-12-28
- **Status:** not filed

**Symptom.** Drawing costs more of the processor than it need: with one 60 Hz
window on three outputs, `bind_texture` took 20% of the drawing thread's cycles,
nearly all of it in NVIDIA's driver (620.85.02, RTX 3080 Laptop). It is paid for
each frame of each output, so it grows with the refresh rate.

**See it.** Record the drawing thread with `perf` and look at the callers of
`glBindFramebuffer`, `glFramebufferTexture2D` and `glCheckFramebufferStatus`. A
small OpenGL ES program drawing six rectangles into one of three textures took
52 to 61 µs of processor time a frame with a new framebuffer object each frame,
and 40 µs with one kept for each texture. By that, keeping them saves 0.1% of a
processor for an output at 60 Hz, and 0.3 to 0.5% at 240 Hz.

**Cause.** `bind_texture` makes a framebuffer object, attaches the texture and
checks it at each `bind`, and dropping the `GlesTarget` deletes it. An output
has a few buffers that it draws into in turn, so the same few objects are made
over and over. The renderbuffer path beside it keeps its framebuffers
(`GlesRenderer::buffers`), but `Bind<Dmabuf>` takes it only when binding the
buffer as a texture fails.

**Fix, if filed.** Keep the framebuffer object with the texture (in
`GlesTextureInternal`), made at the first `bind_texture` and deleted with the
texture. As framebuffer objects are not shared between contexts, it must be kept
by context where a texture is used in several.

**What vaht does.** Nothing for the cost itself: `GlesTarget`'s fields are
private and `DrmCompositor` calls `bind` itself, so keeping the object from
outside takes a renderer of vaht's own around Smithay's. vaht draws an output
only when something on it may have changed (`ChangedOutputs`).
