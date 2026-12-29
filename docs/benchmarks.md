# Comparing vaht with other compositors

`vaht-benchmark` runs vaht, labwc, Sway, Hyprland, niri and KWin one after the
other under the same load, and reports the memory and processor time each uses
and how its frames show. It is a development tool: it is built from this
repository and not installed.

## Preparing

```sh
cargo build --release
target/release/vaht-benchmark check
```

`check` lists the compositors, says how to install the missing ones, and has
those that can check the configuration they are measured with. Those that are
not installed are left out of a run.

Each is started with files, a home directory and a session bus of its own, so
your settings are neither used nor changed.

## On the desktop

```sh
target/release/vaht-benchmark run --vaht target/release/vaht
```

Each compositor opens a window of 1280x800, one at a time. Keep it in sight and
leave the computer alone: a window that is covered or on another workspace is
told to draw no frames. With all six, three rounds take about 25 minutes;
`--rounds 1 --seconds 5` is a quick look.

Memory and processor time compare well this way, with these limits:

- **Latency does not compare.** labwc, Sway, Hyprland and KWin say when the
  desktop showed a frame; vaht and niri say when they handed it to the desktop,
  one to two refreshes earlier.
- **No frame rate goes past the desktop's.** Where one stays below it, divide the
  processor time by the frames per second before comparing.
- **KWin tells of no frame of a fullscreen window.** It hands the window's
  picture to the desktop above its own, and waits to hear that its own showed.
- **labwc and Sway spend about 40% of their processor cycles reading the clock**
  with NVIDIA's OpenGL driver, most likely as it waits for the GPU. Drawing with
  Vulkan (`WLR_RENDERER=vulkan` set for the benchmark) labwc took 5% of a
  processor for 10 changing windows, not 18%.

## On the hardware

Log out, change to a text console (Ctrl+Alt+F3), log in there and name the one
output and mode that all are to show:

```sh
cd path/to/vaht
target/release/vaht-benchmark run --vaht target/release/vaht --output DP-1 --mode 2560x1440@165
```

`wlr-randr`, run in a session beforehand, lists the outputs and their modes; it
is needed for the run too (and `kscreen-doctor`, of libkscreen, for KWin). These are the numbers
to quote.

Stopping a run with Ctrl+C is safe: the compositor ends with it. What was
measured is kept as each compositor finishes, in
`~/.local/state/vaht-benchmark`, and `vaht-benchmark report FILE` prints a
report again.

## What is measured

Each round starts every compositor anew, in an order that changes, and loads it
with windows that hand over ready buffers and draw nothing: what is used is the
compositor's. Each load runs for 10 seconds, after 2 to settle:

| Load | Stands for |
|---|---|
| no windows | An idle session |
| one changing window | A video in a window, typing |
| 10 changing windows | A busy desktop |
| a fullscreen window | A game or a film |
| 20 still windows | Many programs open, nothing happening |
| all closed again | What is not given back |

| Number | Is |
|---|---|
| first window | From starting the program to its first window showing |
| memory | Its proportional share (`Pss`): what it has alone, and its part of what it shares with other programs. The kernel may count whole libraries here, used or not: the same compositor was seen at 102 and at 218 MiB an hour later. Compare what is written instead |
| of it private | What only it has: what ending it would free |
| of it written | The part of the private memory the kernel cannot drop when memory is short; the rest is mostly program code, which it can read again |
| its helpers | The memory of programs it started |
| GPU memory | What the driver says it has there; – where the driver does not. NVIDIA's leaves out buffers shared between programs, which is what labwc and Sway show their window with on a desktop: compare it on the hardware |
| processor time | 100% is one processor busy all the time |
| wakeups | How often its threads woke: with no windows it should hardly |
| frames per second | Those a window showed; the output's rate is the most |
| refreshes missed | Refreshes at which a changing window showed nothing new |
| latency | From handing a frame over to its showing; the least possible depends on when in a refresh the compositor lets windows draw |

## What makes it fair, and what it leaves out

- All are configured alike, in
  [`crates/vaht-benchmark/configurations`](../crates/vaht-benchmark/configurations):
  no animations, blur, shadows, panels, wallpaper or X11, and windows at the same
  places. This compares their cores, not how each is with its defaults.
- All run without the right to run ahead of other programs, which some packages
  give theirs.
- The report warns if the outputs' sizes or the windows' kind of buffer
  differed.
- Close other programs, and do not change the power profile between runs:
  the report names the processor's governor.
- It does not measure input latency, how busy the GPU is, or power used.
