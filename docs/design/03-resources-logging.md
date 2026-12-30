# 03 — Resources, leak detection, and logging

How vaht guarantees it releases everything it acquires, how a failure to do so is detected when
it doesn't, and how it logs. This is a draft for discussion.

---

## 1. What can leak in a compositor

| Kind | Examples | Released by |
|---|---|---|
| Heap objects | Windows, panels, menus, caches, per-client state | Owner dropped |
| File descriptors | Client sockets, dmabufs, syncobjs, DRM and input devices (via libseat), inotify, pidfds, IPC connections, D-Bus, log files | `OwnedFd` dropped |
| GPU memory | Textures (panel buffers, wallpaper, icons), framebuffers, swapchains | Smithay texture handles dropped |
| Event sources | Timers (auto-raise, key repeat, tooltip, debounce), fd sources | calloop `RegistrationToken` removed |
| Processes | Children vaht started, the menu helper, Xwayland | Reaped (pidfd) |
| Programs vaht's windows keep running | `pactl subscribe` in the Output settings window | The kernel, when the window's thread ends (`PR_SET_PDEATHSIG`) |
| Protocol state | Objects a disconnected client left behind | Smithay client cleanup; vaht's `UserData` dropped with it |
| Unbounded growth | Glyph cache, icon cache, history lists, IPC send buffers | **Bounds**, not ownership |

The last row matters: a cache that only ever grows is a leak no ownership
rule can catch.

---

## 2. Structural guarantees (bugs made impossible, not detected)

1. **One owner per resource; ids elsewhere** (01 §1.1). Nothing holds a
   reference into another subsystem's objects, so nothing can keep an object
   alive by accident or point at a freed one.
2. **`unsafe_code = "forbid"`** in every vaht crate (R-X2). File descriptors
   are `OwnedFd` / `BorrowedFd`; no raw-fd juggling is possible in vaht's code.
3. **No inherited descriptors.**
   - Rust's standard library and Smithay open every descriptor close-on-exec,
     so children never inherit the compositor's descriptors.
   - The `Launcher` is the only place that spawns. It passes an explicit
     environment and standard streams and nothing else. A test asserts that a
     child's `/proc/<pid>/fd` holds only 0, 1 and 2 (and the descriptor `ls`
     opens to list them).
   - It spawns with `posix_spawn`, which clears the signal mask and resets
     every signal's handling to the default in the child (all but SIGKILL
     and SIGSTOP, which cannot change). vaht blocks the signals it reads as
     events, and the standard library's `Command` does not unblock them for
     the child; the same test found programs started from vaht unable to
     receive SIGTERM. Resetting only SIGPIPE was not enough: a signal
     ignored by whatever started vaht (a build, or a shell without job
     control, ignores SIGTSTP, SIGTTIN and SIGTTOU) stayed ignored in every
     program. The test starts vaht with those ignored, so it checks that
     case every run.
4. **Every event-source registration is an RAII guard.**
   - **`EventSource`** holds the loop handle and token, and removes the source
     in `Drop`.
   - **`Timer`** wraps one for timeouts; dropping it cancels the timeout.
   - A window that owns an auto-raise `Timer` therefore cannot leave a timer
     firing after it closes. fluxland had to remove each one by hand.
   - The raw `insert_source` is called only inside `EventSource::new`, which a
     clippy `disallowed_methods` entry enforces.
5. **Processes are reaped by event, never by `waitpid(-1)`.**
   - SIGCHLD is read through the same signalfd as SIGTERM. On each one, the
     `Launcher` checks every child it started with `waitpid(pid, WNOHANG)`,
     reaps those that exited and logs their status. Children are counted
     (`program` in the resource report) until reaped.
   - Profile hooks and dialogs have a configurable timeout, after which they
     are killed and logged.
   - There are no double forks: fluxland needed them only because of the
     SIGCHLD race with wlroots, which pidfds don't have.
   - **A helper kept running ends with its starter, however that ends.**
     `Drop` does not run in a program that exits or is killed, so `Drop`
     alone leaves the helper behind: `pactl subscribe` outlived every Output
     settings window until the sound server took no more connections (it
     takes 64). A helper that does not end by itself is started through
     `setpriv --pdeathsig`. Clippy refuses `Command::new` and
     `gio::Subprocess` without an `#[expect]` that says what ends the program.
6. **Every cache has a bound and an eviction policy, in its type.**
   - `BoundedCache<K, V>` (in `vaht-ui`) has an entry limit, a byte limit and
     least-recently-used eviction. Glyph cache, icon cache, scaled wallpapers
     and text layouts all use it.
   - Per-output caches are dropped with their `Output`.
   - The capacities are named constants explaining "why this value" (K1).
7. **No reference-counted cycles.** `Rc<RefCell<…>>` graphs are not used
   (R-O4). The only shared ownership is what Smithay itself uses for surfaces
   (`Arc`), and any back-link vaht keeps is a `Weak` or an id.
8. **Client resources are scoped to the client.** Per-client data lives in
   Smithay's `ClientData` / `UserData`, and is dropped with the client. IPC
   connections are dropped on the first error or EOF. Their send buffers are
   bounded: a subscriber that stops reading is disconnected rather than buffered
   without limit.

---

## 3. Detection

### 3.1 `ResourceLedger`: live counts for every resource kind

- `ResourceKind` is an enum: `Window`, `Panel`, `PanelBuffer`, `Texture`,
  `Timer`, `EventSource`, `ChildProcess`, `IpcConnection`, `Output`,
  `MenuSession` and so on.
- Each owning type embeds a `Tracked<K>` field. Constructing the type
  increments a relaxed atomic counter for its kind, and dropping it decrements
  the counter. The cost is one atomic increment per object creation, which is
  negligible, so it is **always on**, in release builds too. That means
  `vaht debug resources` works on a real session, not only in a debug
  build.
- `vaht debug resources` reports:
  - live counts per kind, with their peak values;
  - open file descriptors grouped by what they point to (socket, `anon_inode`
    type such as dmabuf, syncfile or eventfd, DRM, pipe, file), read from
    `/proc/self/fd`;
  - resident memory;
  - each `BoundedCache`'s entries and bytes against its limit.
- **Descriptors are named, not only counted.** The census vaht logs (at
  start, "after clients left" and at exit) lists each descriptor's number
  and what it refers to (`/path`, `socket:[inode]`, `memfd:name`,
  `anon_inode:[eventfd]`), so an extra one is identified.
- **Measured at a defined point, not at a lucky moment.** A client that
  leaves is let go of over a few frames, not the first one: a frame holds
  what it draws until it ends, and the renderer what the last one drew until
  the next replaces it. vaht draws three frames after a client leaves
  (`CLEANUP_FRAMES`, scheduling each), and only then, with the last frame
  behind it, logs `client resources released` and a census; one saved
  failure showed a client's memory pool still open at the first frame and
  gone by the next. Before it measures at exit it finishes what is left
  (`quiesce`, until nothing is pending, a bounded number of waits), so what
  it holds at exit does not depend on when the signal came. What is still
  open after that is held for good. Tests wait for that event, never for
  "some frame", and a failure names the descriptors opened since the start
  and saves the whole log in a file.
- **A socket closed is not closed while a copy is open.** Tests run as
  threads of one process, and a program any of them starts holds a copy of
  every socket the process has open until it begins. A test that drops a
  connection and stops vaht at once can stop it while such a copy keeps the
  connection open, and vaht rightly counts it; so a test waits for vaht to
  notice the connection end (`wait_for_disconnections`,
  `wait_for_ipc_disconnections`) before measuring. A test holds a copy in
  a program on purpose to check it.
- **Every failing test leaves vaht's log behind.** A test that fails while
  its headless vaht runs saves vaht's whole log (commits and frame
  callbacks included, at trace) in `/tmp/vaht-test-failures/`, named for
  the test, and prints the path, so a failure seen once can be explained
  after its output has scrolled away.
- **Leaks show up as numbers that only go up.** Run the same workload twice (open
  and close 50 windows) and compare.

### 3.2 Invariant checks (debug builds)

After every dispatched event batch, `Compositor::check_invariants()` asserts
that:
- every `WindowId` in `Stack`, `Focus`, the taskbar window lists, marks and
  grabs exists in `Windows`;
- the `Window` count equals the number of mapped toplevels that Smithay reports;
- the panel count equals frames × 2 + taskbars + open menus + tooltip;
- no `EventSource` is registered for an object that no longer exists.

A failure is a bug (E1), so it panics with the invariant's name. Release
builds skip these checks.

### 3.3 Tests that would catch a leak

1. **The headless test compositor.** A `Backend::Headless` variant renders
   with Smithay's pixman renderer into memory. Integration tests start vaht in
   process and connect real Wayland test clients (`wayland-client`), so they
   need no GPU and no session.
2. **Churn tests.** Open and close 500 windows, open and close menus, hotplug
   outputs, and connect and disconnect IPC clients. After each, the ledger and
   the fd count must return to their baseline exactly. These run in
   `./checks`.
3. **Child descriptor test** (§2.3).
4. **Programs that outlive their test.** The ledger and the descriptor counts
   see vaht's own process only, and vaht's windows are others. So once a
   test's vaht has ended, `HeadlessVaht` looks through `/proc` for every
   process with the test's private runtime directory in its environment,
   whoever its parent is by now, and one that does not end fails the test.
   Window tests kill the windows they leave open, so this covers both ways
   to end. nextest's `leak-timeout` fails a test whose program still holds
   the test's output.
5. **Optional deeper runs**, not in `./checks`:
   - `valgrind --tool=massif` or `heaptrack` on a scripted session;
   - `dhat` behind a `heap-profiling` cargo feature;
   - a nightly CI job with `-Zsanitizer=leak`.

---

## 4. Logging

### 4.1 Mechanism

- **`tracing` throughout, with structured fields** (R-A1), for example
  `debug!(window = %id, app_id, "mapped")`. Smithay already logs through
  `tracing`, so its messages land in the same places.
- **Disabled levels cost almost nothing.** `tracing` caches each call site's
  enabled state, so an unused `trace!` costs a load and a branch. Detail can
  live in the code permanently and be switched on when needed.
- **Every write is off the compositor thread.** All file output goes through
  `tracing-appender`'s non-blocking writer, a bounded channel to a writer
  thread. The compositor never waits on disk.
  - If the disk can't keep up, lines are **dropped and counted** rather than
    stalling a frame.
  - The count is logged once the backlog clears, and appears in
    `vaht debug resources`.

### 4.2 Choosing what is logged

| Level | Contains |
|---|---|
| `error` | Failures that lost something: a config could not be applied, an output failed a modeset, a helper crashed |
| `warn` | Recoverable surprises: a client protocol error (with its pid and app id), a refused activation, a dropped log backlog |
| `info` (default) | Lifecycle, rarely: start and stop, output added or removed, profile applied, config reloaded, children exiting non-zero |
| `debug` | Per-window and per-action events: map, unmap, focus changes, commands executed, grabs |
| `trace` | Per-frame and per-input-event detail: scene composition, damage, input routing |

- **Filters use the `RUST_LOG` syntax**, for example
  `info,vaht::input=trace,smithay::backend::drm=debug`. They come from
  `--log` or `VAHT_LOG` at startup.
- **They can change while vaht runs:** `vaht log-filter "vaht::focus=debug"`,
  through `tracing-subscriber`'s reload layer. Tracking down a focus bug no
  longer needs a restart, and `vaht log-filter reset` returns to the
  startup filter.
- **No filter records pictures.** Smithay's `trace` spans for uploading a
  picture record every byte of it: a line of 35 megabytes for one 1920 by
  1080 picture, built on the thread drawing the screen, which froze every
  output for seconds. vaht refuses those spans by name whatever the filter
  says; the events inside them are recorded (`upstream.md`, issue 19).
- **Noisy events are off until asked for.** Logging costs, so what can come
  a thousand times a second is behind its own target:
  `vaht_compositor::event_source::removal` (`debug`) tells each event source
  as it is removed, with the name, where in vaht it was registered, and the
  token calloop's "Received an event for non-existent source" warning also
  names. Switch it on for a few seconds with
  `vaht log-filter "info,vaht_compositor::event_source::removal=debug"`,
  match the token to the warning, and `vaht log-filter reset`. A stall's
  warning (`work held the event loop up`) carries `at`, the file and line
  that registered the source. A slow pass of the work after each wait
  (`the work after a wait for events took long`) says how long handling
  clients' requests, releasing what gone clients held, and the rest took, and
  which client's requests took longest (its name and pid; vaht handles each
  connected client's requests on their own to know). `on_processor_milliseconds`
  is how much of it vaht was running: the rest it waited, for a processor or for
  an answer.
- **Input that waited** is warned of: a key or button the kernel saw 50 ms or
  more before vaht took it up is `input waited for vaht` (at most once a
  second), which is a held-up loop as the input saw it. The trace of every key
  and button as it is taken up, with how long each waited, is behind
  `vaht log-filter "info,vaht_compositor::input_latency::trace=debug"`.
- **Which thread** a stall or late input was on is the warning's `thread`
  field (`main` is the thread that reads input and talks to clients).
- **What a stall waited on** is not in the log: from outside, `tools/stall-watch`
  samples a thread's state (the main thread's, or with `--thread NAME` another's) and kernel wait point (`wchan`, readable
  without any permission, unlike a tracer, which Yama refuses) and prints one
  line per stall of 40 ms or more: running on the CPU, or asleep in, say, a
  GPU fence wait. Its times match the warnings in the log.
- **Stalls on purpose:** with `VAHT_DEBUG_HOOKS=1` in vaht's environment,
  `vaht stall-render 300` makes the next frame sleep for 300 ms, as a driver
  lock does, logging `render stall begun` and `render stall ended`. It is
  how the claim that a stuck frame delays nothing but the picture is tried,
  in the end-to-end tests and on real hardware (see 05). Without the
  variable the request is refused.
  `tools/render-metrics` reports each thread's share of a CPU, memory,
  descriptors and `frame composed` times (the `trace` events of
  `vaht_compositor::backend::drm::device`), to compare before and after a
  change to how rendering is threaded.
- **Privacy:** window titles are never logged: they name documents, pages
  and people, and an application id identifies a window as well for
  debugging. Command lines appear only at `debug` and below. Old log files
  can be deleted after a number of days (`[logging] delete_after_days`).

### 4.3 Where it goes, and rotation

| Sink | Default | Notes |
|---|---|---|
| **File**: `$XDG_STATE_HOME/vaht/vaht.log` (normally `~/.local/state/vaht/`) | on | Size-based rotation of vaht's own (`RotatingFile` in `crates/vaht/src/logging.rs`; `file-rotate` and every other size-rotating crate pulled in the unmaintained `chrono`, and `tracing-appender` rotates by time alone). It rotates to `vaht.log.1`, `.2`, … at **10 MB per file, keeping 5**, so 50 MB at most. **Each start also rotates**, so `vaht.log` is always the current session and `vaht.log.1` the previous one, which is the one you want after a crash. Both numbers are settings (`[logging]` `file_size_megabytes` and `files`), followed as they change |
| **stderr** | on when stderr is a terminal | Started from a TTY, this is the VT behind the compositor: useful if vaht dies before its file sink opens |
| **journald** | on when journald's socket exists | `tracing-journald` writes to `/run/systemd/journal/socket`. It works whether or not vaht itself is started as a systemd unit, and journald applies its own system-wide size limits. Structured fields become journal fields, so `journalctl -t vaht WINDOW=12` works. Read it with `journalctl -t vaht` |

**Why size-based rotation in-process, not logrotate.** logrotate is
system-level, runs on a schedule, and needs `copytruncate` for a process that
keeps its log open, which loses lines. journald is the canonical answer on
systemd systems and is offered as an option. Rotating inside vaht by size
works the same everywhere and needs nothing set up. `tracing-appender`'s own
rolling writer only rotates by time, which doesn't bound disk use.

### 4.4 Crashes and diagnostics

- **Panic hook.** It logs the panic message, location and backtrace to every
  sink, flushes the non-blocking writer (it keeps the `WorkerGuard`), restores
  the VT, and exits non-zero.
- **`vaht debug frames`** reports per-output frame statistics: render
  time, missed vblanks, direct scanout hits and misses, and whether VRR is
  active. This is the first stop when a game or video stutters.
- **`tracy` cargo feature (off by default).** `tracing-tracy` streams spans
  for scene composition, panel painting, rendering and input handling to the
  Tracy profiler. It replaces fluxland's compile-time `perf.c` probes and adds
  no cost when not compiled in.

---

### 4.5 Work that holds the event loop up

Everything between two waits for events runs on the control thread (the
main thread: input, clients, windows), so work that takes long delays all
else. Anything that can wait on the GPU driver is not on it: it runs on the
render thread (`docs/design/05-render-thread.md`), whose own slow work
delays only the picture. Work on the control thread that takes long delays: a key's release (a program repeating the key
until it sees the release then repeats it), a frame, a client. Each event
source's handler is timed (`EventSource::insert`), as is the work after each
wait, and one over 16 ms (about a frame at 60 Hz) is logged at `warn` with
the source's type and its time, at most once a second (with how many more
came since). Work that cannot be short goes off the thread: a screenshot's
pixels are asked of the GPU, read a frame later (so nothing waits for it)
and encoded and written by a thread of its own.

Waiting for the GPU is not done on the thread either: a capture's drawing
returns a sync point, and `GpuWait` calls the work that follows (reading the
pixels, handing a GPU buffer to a client, telling it the frame is ready)
when the GPU reaches it: through the fence's file descriptor on the event
loop, or by looking every millisecond where a fence cannot be exported. This
holds for screenshots and for both recording protocols, whether they copy
into shared memory or draw into a client's GPU buffer.

Opening and closing files can wait too. The last close of an input device
waits in the kernel, and that of a client's GPU buffer for the driver, which
NVIDIA's keeps locked for 12 to 36 ms while a program that drew with the GPU
ends: a thread makes both (`ReleaseThread`). The kernel makes room for more
descriptors only a doubling at a time, each a wait of 10 to 40 ms once there
are threads: vaht has it make room for 1024 before it starts any
(`vaht::descriptors`).

Images and icons are likewise made on threads. Wallpapers are decoded and
painted for each output on threads of their own (`Backdrop`); what showed
before shows until its replacement is there. Icons are found by a thread the
`IconStore` owns (`IconStore::in_background`): a lookup of an icon not found
yet answers none at once and starts the search; when the thread finds
something the store's owner is told, takes it in (`IconStore::receive`), and
what shows icons (taskbars, window frames, open menus) is drawn again. The
icons the menus show are asked for ahead of time, when the settings load, so
a menu opens with them. A thread hands what it made back through the
`Mailbox`: it posts a function, which the event loop runs on the
compositor's thread. How much is still on its way is `background_work` in
the IPC diagnostics, which the tests wait on before looking at a picture.

Reading a frame back is done with a buffer the driver keeps for reading
(`readback.rs`): smithay's own asks for one to write, which on the NVIDIA
driver puts the wait for the copy in the call that maps the buffer (a few
milliseconds idle, tens when the GPU is busy) and leaves any fence reached
before the copy is done. With a buffer to read, a fence after the copy is
reached when the pixels are there and taking them waits for nothing. The
tests `--ignored` in `readback.rs` compare it with smithay's byte for byte
on a GPU.

What remains on the thread is the copy of a finished screenshot's or
recording frame's pixels out of that buffer (a memory copy, about a
millisecond a 1080p frame), the
startup (fonts, configuration), and reading and parsing configuration files
on a reload, all small and none per frame.

### 4.6 Conventions for what a line records

- A condition that can repeat (a late frame, a slow handler, a client that
  breaks the protocol every frame) is logged through a `RateLimit`
  (`rate_limit.rs`): one line per gap, carrying how many were left out since
  (`skipped`, or a name that says what was skipped). A warning inside a
  per-frame path without one is a bug.
- A duration is a field named `*_milliseconds` holding the whole milliseconds
  from `log_fields::milliseconds`; an interpolated number in the message text
  is a field instead.
- An error is the field `error`, recorded as its text; a message names the
  domain event ("a frame was sent to the output late"), not the function.

## 5. Resolved questions

1. **File sink:** 10 MB × 5 files, plus a rotation at each start.
2. **journald:** on by default whenever it is present, alongside the file.
