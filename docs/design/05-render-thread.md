# 05 — The render thread

*Status: **built; hardware verification pending** (phase 5). Headless and
DRM draw on the render thread; winit does not. Sections 1–3 describe what
vaht does; the phase table and the later sections record how it was built.*

## 1. Why

vaht ran everything on one thread: libinput, Wayland dispatch, window
management, building the scene (which imports clients' textures with a live
renderer), the atomic KMS commit, page flips, captures, dmabuf import checks,
and gamma, mode, VRR and HDR commits. On NVIDIA's proprietary driver (620.73),
when a game starts or exits the driver holds an internal rwlock (`D` state in
`os_acquire_rwlock_read`) for 100–300 ms, so every GPU or driver call blocks
that long, and with it input. A key's *release* then reaches clients late,
and a client repeating the key by its own clock (kitty typing `gggggame`)
repeats it. Stalls found one by one were fixed one by one (fences, worker
threads, closing input devices on a thread); what is left is structural.

## 2. The invariant

> **The control thread never makes a call that can wait on the GPU driver or
> KMS.** If the driver freezes rendering for 300 ms the screen may stop
> updating, but input and client round trips continue with no added latency.

The **control thread** (the process's main thread) owns libinput, libseat, udev,
the Wayland display and every global (the smithay `Output`s included), window
management, configuration, IPC, CPU painting of panels, and the *scene as data*.
The **render thread** (`vaht-render`) owns the renderers (`GpuManager` with all
GPUs: `GlesRenderer` is `!Send`, so it is created there), every `DrmOutput`,
vblank sources, frame state and throttling, texture caches, captures, dmabuf
trial imports, and HDR/VRR/gamma/power/mode commits. One thread serves all
GPUs: cross-GPU copies need one `GpuManager`, and the driver's lock is
device-wide, so more threads would protect input no better.

The threads talk by typed one-way messages; the control thread waits on the
render thread only at startup (`Settle`: the outputs found and what the
renderer can do) and shutdown (a bounded wait, after which a thread stuck in
the driver is left behind). A render thread that panics is noticed: vaht logs
it and stops, instead of running on with a frozen screen. Nested in a
window, vaht does not use the render thread at all: it draws on the control
thread, a documented exception, since the window and its EGL surface are bound to
it. Each output is drawn into an image of its own, and the window shows the
images (`backend/winit.rs`).

Both threads run at the lowest real-time priority in a session on the hardware
(`realtime.rs`): a program that keeps every processor busy would otherwise make
them wait their turn, 21 ms of each second in a trial with three busy programs
to a processor, and none with it. A program's right to that is a file capability, with
four effects on vaht: the C library hides some variables from it, which
`vaht::environment` gives back to the programs it starts; libxkbcommon ignores
the environment's keyboard layout and a person's own layouts, unless told not to
as the keyboard is made; the kernel closes it
to profilers, which vaht undoes; and the kernel does not end it with the
program that started it, so `vaht nested` starts its vaht without the right.

## 3. How a frame crosses

1. The control thread sends `SceneChanged` with the outputs that changed, once
   for each until it is asked for pictures. A client drawing in its window
   changes the outputs the window reaches; everything else changes them all.
2. When an output that changed is due, the render thread asks for a snapshot
   (`SnapshotWanted`): a *pull*, so at most one snapshot is in flight and
   nothing queues during a stall.
3. The control thread paints panels, takes each surface's render state (its
   `Buffer`, view, damage, opaque regions, transform, alpha) and each surface's
   presentation-feedback callbacks into an owned `SceneSnapshot`, and sends it.
   Geometry and buffer state are read in the same instant, so they agree.
4. The render thread builds vaht's own elements from the snapshot, imports
   textures, draws and queues the frame, and reports (`FrameDrawn`, then
   `FrameShown` at the page flip). The control thread sends every Wayland event
   in answer (frame callbacks, presentation, dmabuf feedback), except
   `wl_buffer.release`, sent when the last `Buffer` is dropped wherever that is.

When a due output is drawn is decided by `backend/drm/draw_start.rs`: at once,
right after the page flip, except under a fullscreen window. There it waits, so
the frame has the newest input and the program's newest picture in it: until
twice the longest one of the last thousand took before the next refresh, and
until three fifths of the time between refreshes at most. The time a frame takes
is measured from its beginning until the GPU has finished it. Nothing waits
where a refresh could be missed for it:

- on the desktop, where the GPU, at its idle clocks, was seen to take 13 ms
  when a window opened;
- after a pause, when the GPU has to wake (10 to 20 ms);
- until 1000 frames in a row would have been in time had they waited, and twice
  as many after each that missed its refresh by waiting, which is logged
  (`waiting_trust.rs`).

With VRR on, an output shows no frame sooner than its shortest time between
refreshes after the last, so a frame due before that waits in the same way. One
due later, of a game slower than the output, is drawn and shown at once.

When a window's program is told to draw its next frame (`wl_surface.frame`) is
decided by `draw_prompt.rs`: as soon as the output's frame is drawn, or, for a
program that draws steadily, later, so that its picture has the newest input in
it. It is told as late as leaves it twice the longest it took lately, and three
fifths of the time between refreshes at least, to be there for the next one.
How long it takes is measured from being told until its picture is there and
the GPU has finished it. At 165 Hz a quick program's picture shows 1.3 ms sooner,
at 60 Hz 5.6 ms. A late picture is a stutter, so a program is told at once:

- until 1000 of its frames in a row would have been in time had it been told
  late, with a quarter of what is left free to spare. A frame that was late by
  waiting doubles that number, and is logged; a hundred times that many good ones
  halve it again. Frames are counted, not time, as a program that rests proves
  nothing (`waiting_trust.rs`);
- for 10 frames after a pause;
- with VRR on, where the output would only show fewer frames;
- when its window is fullscreen, where the drawing waits, as above.

The wait grows by a sixty-fourth of the time between refreshes with each frame,
and ends at once.

A frame that changed nothing goes to no output, and vaht rests for a refresh
after it, so a program that commits nothing new cannot keep it busy. Up to three
times in that rest it looks again as soon as something is committed: es2gears commits
nothing and then its picture, half a millisecond apart, and ran at 40 frames per
second on a 60 Hz output while the picture waited out the rest. Programs hear
of a further look that found nothing only when the rest is over.

Smithay's `from_surface` is not used on the render thread: it holds the
surface's mutex across the GPU import, so a stalled import would block the
control thread's next commit. vaht's own element returns the same
`UnderlyingStorage::Wayland(&Buffer)`, so direct scanout is kept.

## 4. Shared locks, and how the invariant is checked

| Lock | Can the control thread wait long on it? | Decision |
|---|---|---|
| Surface data mutex | no, the render thread never takes it | snapshot on control; `clippy.toml` forbids smithay's importing helpers; a test scans the sources |
| `MemoryRenderBuffer` mutex (the pointer's picture) | no, never shared | panels cross as immutable pixel data |
| wayland-backend state mutex | microseconds (`wl_buffer.release`) | accepted |
| shm pool `RwLock` (held across the GL upload) | only if a client resizes a pool mid-stall | measured on hardware, mitigation ready |

## 5. Testing the invariant

`VAHT_DEBUG_HOOKS=1` allows `vaht stall-render <ms>`, which stalls the next
frame and logs `render stall begun`/`ended`. The end-to-end test
`a_stalled_frame_does_not_delay_input_or_round_trips` stalls a frame for a
second and requires 20 round trips and a key press and release to finish in a
quarter of that, with no `input waited for vaht` warning and no warning on the
`main` thread. It is `#[ignore]`d until rendering is on its own thread; it was
run once before the work and fails, as it must: the round trips wait out the
stall. On hardware: `tools/stall-watch --thread vaht` and `--thread
vaht-render`, `tools/render-metrics`, and starting and exiting a game while
typing.

## 6. Phases

| Phase | What | Status |
|---|---|---|
| 0 | Thread names in stall warnings; `stall-watch --thread`; `render-metrics`; the stall hook and the failing test | **done** |
| 1 | Icons read on the CPU; formats, feedback, capture constraints and gamma size cached, so no protocol handler asks the GPU | **done** (dmabuf import and captures remain: Phases 3 and 4) |
| 2a | Client surfaces as owned snapshots, imported with no surface locked (still one thread) | **done** |
| 2b | Panels, the pointer and corners as owned pictures, buffered on the renderer's side | **done** |
| 2c | A frame's contents read into owned, sendable pictures, realized by the renderer's side | **done** |
| 2d | Presentation feedback queued under tickets, driven by each frame's report | **done** |
| 2e | Backends and captures ask a `PictureSource` for pictures and never see the scene | **done** |
| 3 | The message protocol and the render-side state (`HeadlessRenderer`, `DrmGpu`), with the control thread pulling frames | done for headless and DRM; winit stays inline on the control thread |
| 4 | `RenderThread` for headless, then DRM; the invariant test enabled | done: a panic stops vaht cleanly, a stall at exit is bounded, the signal mask is checked, 20 suite runs passed |
| 5 | Hardware verification, measured mitigations, documentation | planned |

## 7. Baseline

Recorded before the change, to compare against (hardware figures are taken
by the user's session, not by the end-to-end tests):

- Whole test suite (`cargo nextest run --workspace`, 1524 tests, built): 22.9 s.
- On the NVIDIA machine, game start and exit with OBS capturing: stalls of
  43–303 ms on the main thread, `input waited for vaht` warnings, and the
  repeated keys above (see `upstream.md` issue 14).

## Phase 3e design note: the render thread may hold `Output`s

`Output`, `DisplayHandle` and `DrmDeviceFd` are `Send` (checked by a test in
`render.rs`). The DRM move therefore does not need the facts-and-registry
protocol first drawn up: the render thread scans connectors, makes each
`Output` and its global, and hands the `Output` to the control thread through
the mailbox as an `OutputEvent`. It still never reads or writes an `Output`'s
state after that; transform, scale and mode reach it in each frame's
`OutputView`, so the control thread stays the only writer.

What stays on the control thread: the seat session, libinput and its LEDs,
udev events (forwarded as `AddGpu`/`RescanGpu`/`RemoveGpu` with fds the
control thread opened), explicit sync, and the lease globals.

What needs a new asynchronous exchange: `import_dmabuf` (ticketed trial
import), `gamma_size` and HDR/VRR support (read at connect, cached with the
output), `is_scanned_out` (carried in each frame report), lease offers, and
the quiesce used by tests.

## Phase 3e as built

`backend/drm.rs` is the control half (seat, libinput, udev, explicit sync,
lease globals, the outputs' list); `backend/drm/gpu.rs` is the render half
(`DrmGpu`, which implements `RenderWork`) with `device.rs` and its helpers.
Where it differs from the plan above:

- Mode changes are optimistic: the control thread gives the output the mode
  nearest the one asked for (the same planner, over the modes the output
  advertises) and tells the render thread, which changes the output and
  sends `ModeRefused` if it cannot; the output then goes back and the layout
  is made again without asking for the refused mode.
- What the control thread reads of an output (gamma size, how the last frame
  reached it, whether a flip is on its way) is kept with the `Output` as
  `DrmOutputFacts`.
- A lease of a headset is claimed ahead by the render thread and kept by the
  control thread, so a program's request is answered at once. Only a request
  for exactly one headset can be answered this way; a request naming several
  is refused with a warning.
- Dmabuf imports and captures into GPU buffers are asynchronous (tickets);
  pending imports are failed when the backend is dropped.
- The render thread gives up on a snapshot whose pictures never come after
  two seconds, so rendering cannot stop for good on a lost answer.
- Startup waits (up to two minutes) for the render thread to say, through
  `Settle`, which outputs it found and what the renderer can do.

None of this can be exercised without a seat, so the hardware checklist in
the plan is what verifies it.

## Watching a play session

- `tools/stall-watch` (main thread) and `tools/stall-watch --thread
  vaht-render` say what each thread waited on, from outside.
- A frame sent to the output more than one refresh after it became due is
  logged at `warn` ("a frame was sent to the output late"), at most once a
  second per output with how many were left out. Its time is split into
  *before asking* (the render thread's own delay), *waiting for pictures* (the
  control thread building the snapshot: look for held event loops on thread
  `main`) and *drawing and queueing* (the GPU or driver: look at the render
  thread's stalls). `backend/drm/lateness.rs` holds the arithmetic.
- `tools/frame-report` sums the log up after a session: late frames and where
  their time went, held event loops by thread, input that waited, slow frames,
  failures. `tools/render-metrics` adds CPU per thread, memory and
  descriptors.
