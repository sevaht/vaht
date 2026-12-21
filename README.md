# vaht

A stacking Wayland compositor descended from Fluxbox, written in Rust on
[Smithay](https://github.com/Smithay/smithay).

vaht is early in development. It runs on the hardware from a virtual
terminal (DRM, libinput, libseat), nested in a window of another
compositor, or headless for tests. The design documents are in
[`docs/design/`](docs/design/), and [`DESIGN.md`](DESIGN.md) is the guide
to them.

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
frames have a resize handle, and the like, are *interface settings*: ordinary
settings in `settings.toml`, each also a checkbox or choice under the root
menu's vaht ▸ Interface, so they stay as they are whatever the style.

## Windows

Programs that ask for attention (an X window's urgency hint or demand for it,
or a Wayland window refused the focus) are colored in the taskbar and the
titlebar until focused, in a palette of their own; `focus-attention` brings
the latest forward. A program that stops answering is marked "(not
responding)", and closing its window again offers to kill it. Windows are
matched by the tag a program gives them, X windows are treated as the kind
they say they are (splash, dock, notification), app menus close when you
click elsewhere, and a fullscreen window's edges are fixed.

## Installing

`packaging/install.sh` builds vaht and installs it with the files it needs
from the system: the login-screen entry (`wayland-sessions/vaht.desktop`),
the choice of portals (`xdg-desktop-portal/vaht-portals.conf`), the session
target that ties the portals to vaht's session
(`systemd/user/vaht-session.target`), vaht's own portal backend, which tells
programs whether you prefer dark or light colors
(`xdg-desktop-portal/portals/vaht.portal`; `[session] color_scheme`), and
the screen-share portal's settings for vaht sessions (`/etc/xdg/xdg-desktop-portal-wlr/vaht`), which
ask which screen or window to share with vaht's own menu. It installs
`vaht-settings` too, the Global settings window, which edits the settings
that have one value everywhere (`vaht run global-settings`, or *Global
Settings* in the root menu), `vaht-outputs`, the Output settings window,
which arranges outputs, chooses the style, wallpaper and interface settings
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
installs the same files. vaht needs logind or seatd for the seat, and
`xdg-desktop-portal-wlr` for screen sharing in programs (the package
depends on it); `xdg-desktop-portal-gtk` gives programs file choosers. The
default style, and vaht's own windows, use DejaVu Sans (`ttf-dejavu` on Arch,
which the package depends on); without it another font stands in.

Working from this checkout, `./launch.sh` starts the installed vaht with
the logging it sets, after checking that the installed vaht was built from
the commit checked out with no changes since (`vaht --version` names the
commit). If not, it gives the commands to build and install it, and waits;
`./launch.sh --build` builds and installs the package itself, then starts it.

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
