# vaht

A stacking Wayland compositor descended from Fluxbox, written in Rust on
[Smithay](https://github.com/Smithay/smithay).

vaht is version 0.1.0. It runs on the hardware from a virtual terminal (DRM,
libinput, libseat), nested in a window of another compositor, or headless for
tests. It is used every day on one author's machine, with an NVIDIA GPU, so
expect rough edges elsewhere; HDR in particular is off by default and has not
been tried on a real HDR screen. Run `vaht doctor` and paste its report when
you report a problem. The design documents are in
[`docs/design/`](docs/design/), and [`DESIGN.md`](DESIGN.md) is the guide
to them.

Linux only, tried on x86_64, with logind or seatd for the seat. The
package and `launch.sh` are for Arch Linux; `packaging/install.sh` installs
into any other distribution's `/usr`.

## Getting started

```console
$ git clone https://github.com/sevaht/vaht && cd vaht
$ ./launch.sh --build       # builds, installs and starts vaht from a virtual terminal
```

Build it once as your own user (not root); it asks for your password to
install. It needs the Rust toolchain (rustup installs the pinned one), and
the libraries the package lists as `depends` in `packaging/arch/PKGBUILD`.
It installs two packages: `vaht`, and `vaht-defaults`, which depends on the
programs the default keys, menus and notifications use (kitty, swaylock, mako,
playerctl, libpulse, grim, wl-clipboard). Add
`--no-defaults` to install `vaht` alone and keep your own choices; the other
programs are then suggested (`pacman -Qi vaht` lists them) and nothing forces
them. After a change, commit it and run `./launch.sh --build` again: it tells you
when the installed vaht is not the checkout.

With no configuration, these keys work (change them in the Bindings window,
or in `~/.config/vaht/bindings.toml`):

| Keys | What they do |
|---|---|
| tap Super, or right-click the desktop | the root menu |
| Super+T, Super+B, Super+L | a terminal, the web browser, the screen locker |
| Super+R | the run dialog |
| Alt+drag with the left or right button | move or resize a window |
| Alt+Tab, Alt+F4 | cycle windows, close one |
| Super+arrows | step the window through its snapped places on the output |
| Super+F1…F12, Super+Shift+F1…F12 | go to a workspace, send the window to one |
| Print, Alt+Print | screenshot of every output, of the focused window |
| the volume and media keys | `pactl` and `playerctl` |

Which terminal, browser and locker the three Super keys start is found on the
machine (`[programs]` in `settings.toml` names them instead); `vaht doctor`
says which it found. vaht starts `playerctld` with the session if it is
installed, so the media keys act on the player used last, and polkit-gnome's
agent, which asks for your password when a program needs it to do something
(mount a disk, change a system setting); a session has one agent, so if you
start another, the one vaht starts exits. It also starts mako
with the session if it is installed, before your `autostart` script; mako
exits at once if a daemon already owns notifications, so it never replaces
one. If your own `autostart` script starts another daemon (dunst, say), set
`notifications = "none"` in `[programs]` of `settings.toml`, or name a command
line there to start instead; `vaht doctor` says what vaht starts. With none
started, the bus starts an installed daemon when the first notification is
sent. Coming from Fluxbox: `vaht import fluxbox --from
~/.fluxbox` converts your setup.

`vaht nested` opens a vaht in a window, with its own configuration and two
outputs side by side: for showing how something is done, or trying it.
[`docs/scripting.md`](docs/scripting.md) says how a script moves windows and the
pointer in it, and `examples/tutorial` is one.

`vaht config check` validates the configuration in `~/.config/vaht`, and
`vaht config check --print-defaults` prints the built-in files.
`vaht doctor` checks that vaht and the machine work together (the session,
the graphics driver, the configuration, a screen locker, a notification
daemon, the portal for screen sharing) and shows the log's last warnings;
run it first, and paste it, when reporting a bug.
`vaht import fluxbox --from ~/.fluxbox` converts a Fluxbox setup, and
reports every line it could not convert. `vaht import fluxbox-menu` adds a
Fluxbox menu file to the running vaht's menus, as menus of their own, without
replacing any (the Menus window does the same). `vaht import fluxbox-style <path>...`
converts just styles (colors, fonts, textures), from a style, a style
directory, or a whole directory of them such as `/usr/share/fluxbox/styles`,
without touching the rest of your configuration. Variants of one style (a
style in many colors, as `Name-blue_red` and `Name-blue_pink` files) fold into
one style with options, so a folder of 182 files becomes one style whose
options choose its colors (`--separate` keeps them apart).

Colors, fonts and textures are a *style* (`styles/<name>.toml`, the `style`
setting). Which taskbar widgets, clock and window buttons are shown, whether
frames have a resize handle, and the like, are an *interface variant*: a named
choice of them in `settings.toml`, which any output or workspace can show, and
which stays as it is whatever the style. The root menu's vaht ▸ Interface
chooses and changes them.

## Windows

Programs that ask for attention (an X window's urgency hint or demand for it,
or a Wayland window refused the focus) are colored in the taskbar and the
titlebar until focused, in a palette of their own; `focus-attention` brings
the latest forward. A program that stops answering is marked "(not
responding)", and closing its window again offers to kill it. Windows are
matched by the tag a program gives them, X windows are treated as the kind
they say they are (splash, dock, notification), app menus close when you
click elsewhere, and a fullscreen window's edges are fixed.

X programs (through Xwayland) are drawn at 1× and enlarged to the output's
scale, so on a scaled output they have the right size but look soft; Wayland
programs are not affected. X programs are told the desktop's settings
(theme, icons, font, as `gsettings` sets them), so GTK programs
look alike on X and on Wayland; `Xft.*` lines in `~/.Xresources` override
them for X programs alone, and the file is loaded again when edited.

Programs are told you prefer dark colors until you choose otherwise in the
Global settings window (or set gsettings' `color-scheme` with any program).
Most change at once; GTK 3 programs that are open change when next started,
except the file chooser and the password prompt, which vaht starts again.

Whatever vaht's windows show and change, a script can ask and change with the
`vaht` command: [Scripting vaht](docs/scripting.md) shows how.

`vaht-benchmark` compares vaht with other Wayland compositors, in memory,
processor time and how frames show: [Comparing vaht with other
compositors](docs/benchmarks.md).

## One configuration for several computers

`~/.config/vaht` can be a git repository, or come from your dotfiles, and serve
every computer you use. vaht writes its changes into the same files, and follows
them when a pull changes them.

- **What travels** is all of it: bindings, menus, window rules, settings, styles,
  `autostart`, and the output profiles of every computer, all in `outputs.toml`.
- **Displays are known by make and model**, never by serial number. Saving a
  profile writes `match = { make = "Dell Inc.", model = "DELL E2416H" }`, and a
  style, wallpaper or interface variant for one output is written under that name
  too, as in `[outputs."Dell Inc. DELL E2416H"]`. Both are right on any
  connector, and say nothing of another computer's `DP-2`. A connector's name is
  written only for a display that does not say what it is, beside another that is
  the same, or where you ask for it (**An output's own is for** and **Profile
  finds it by** in the window, `set-style --connector`, `vaht profiles
  find-by`); it then applies on every computer.
- **A profile can be for some computers only:** `computers = ["legion"]`, or **Used
  on** in the Output settings window's Profile tab. The others skip it, but it can
  be changed, renamed and deleted from any of them.
- **A computer is called its host name**, unless you give it another name there
  (**Profiles… > Computers…**, or `vaht computer name legion-office`), as when two
  have the same host name.
- **What stays** on each computer is that name, in `~/.local/state/vaht` with the
  log and the run dialog's history. So do the desktop's own settings, which vaht
  reads and does not keep: the GTK theme, icons, cursor and fonts.
- **Wallpapers can stay outside.** An image is named by its path (`~/Pictures/sky.png`),
  and a computer that has no such file shows the background color. One kept inside
  `~/.config/vaht` is named from there.

The taskbar's `output` and a window rule's `output` name connectors, so they mean
another output on another computer.

## Installing

`packaging/install.sh` builds vaht and installs it with the files it needs
from the system: the login-screen entry (`wayland-sessions/vaht.desktop`),
the choice of portals (`xdg-desktop-portal/vaht-portals.conf`), the session
target that ties the portals to vaht's session and starts them with it
(`systemd/user/vaht-session.target`), and the screen-share portal's settings for vaht sessions (`/etc/xdg/xdg-desktop-portal-wlr/vaht`), which
ask which screen or window to share with vaht's own menu. It installs
`vaht-settings` too, the Global settings window, which edits the settings
that have one value everywhere (`vaht run global-settings`, or *Global
Settings* in the root menu), `vaht-outputs`, the Output settings window,
which arranges outputs, chooses the style, wallpaper and interface variant
of each output and workspace, and manages output profiles and their audio
(`vaht run output-settings`, or *Output Settings* in the root menu),
`vaht-bindings`, the Bindings window, which changes what the keys and mouse
buttons do (`vaht run bindings-settings`, or *Bindings* in the root menu), `vaht-rules`,
the Window rules window (`vaht run rule-settings`, or *Window Rules* in the
root menu or a window's menu), `vaht-menus`, the Menus window (`vaht run
menu-settings`, or *Menus* in the root menu), and
`vaht-audio`,
which cycles the default audio sink and sets it for an output profile
(it runs `pactl`, from `libpulse`).

The windows work by keyboard alone. Tab and Shift+Tab, or Down and Up, go
from control to control, the window scrolling along; Left and Right go across
to the control beside; Enter or Space presses one. An open
list or menu takes the arrows, Home, End, the page keys and, in a list, an
entry's first letter; Enter chooses and Escape or Tab leaves it. Ctrl+W
closes a window; in Global settings and Bindings Ctrl+F goes to the search
and Ctrl+S saves; in Output settings and Bindings Ctrl+Tab or Ctrl+Page Down
goes to the next tab.
Arranging outputs by keyboard is done with the Position fields of the Layout
tab.

```console
$ sudo packaging/install.sh                 # into /usr (--prefix to change)
$ packaging/install.sh --user               # ~/.local/bin and ~/.config, no root
$ sudo packaging/install.sh --uninstall     # removes what it installed
```

On Arch Linux, `cd packaging/arch && makepkg -si` builds a package that
installs the same files. vaht needs logind or seatd for the seat, GTK 4 for
its own windows, and the desktop portals: `xdg-desktop-portal-wlr` for screen
sharing in programs and `xdg-desktop-portal-gtk` for file choosers (the
package depends on all of them). The
default style uses DejaVu Sans (`ttf-dejavu` on Arch, which the package depends
on) until another font is picked in the Output settings window's Style tab;
without it another font stands in.

Working from this checkout, `./launch.sh` starts the installed vaht with
the logging it sets, after checking that the installed vaht was built from
the commit checked out with no changes since (`vaht --version` names the
commit). If not, it gives the commands to build and install it, and waits;
`./launch.sh --build` builds and installs the package itself, then starts it.
`--no-defaults` leaves `vaht-defaults` out. Add `--debug-package` to also build and install `vaht-debug`, which lets the
backtraces in the log name source lines; without it the binaries are stripped
and that package is not made.

Both builds make vaht faster where a profile of it has been recorded on the
machine, and say whether one was used. `tools/record-profile` records it: the
end-to-end tests by itself, and with `--hardware OUTPUT MODE`, from a text
console, the drawing on real outputs. The profile stays in `target/profile`, out
of git, and has to be recorded again after an update of Rust or of a library
vaht uses; a build that finds it out of date says so.

The installed `vaht` is given one right others lack, `cap_sys_nice`, as Sway,
labwc and KWin are: it handles input and draws ahead of other programs, so a
game that keeps every processor busy does not make it miss refreshes. One
short-lived thread holds the right, and gives it up once vaht has started; what
vaht starts runs at the usual priority. An install with `--user` says how to
give it, and `vaht doctor` whether vaht has it: one run straight from `cargo
build` has not.

To start vaht, log in on a virtual terminal and run `vaht`, or choose
*vaht* at a display manager's login screen. Ctrl+Alt+F1…F12 switch
terminals. The log is `~/.local/state/vaht/vaht.log`.

## Development

The toolchain is pinned in `rust-toolchain.toml`; rustup installs it on first
use. The checks need four cargo extensions, and `shellcheck` for the shell
scripts:

```console
$ cargo install --locked cargo-nextest cargo-deny cargo-machete cargo-llvm-cov
```

Run every check (formatting, lints, tests, dependency audit), only the
documentation checks, or the tests with a coverage report:

```console
$ ./checks
$ ./checks --docs
$ ./checks --coverage
```

Browse the generated documentation, private items included:

```console
$ cargo doc --workspace --document-private-items --open
```

## License

[MIT](LICENSE), the same license as Smithay.
