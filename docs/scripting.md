# Scripting vaht

Everything vaht's own windows show and change can be asked and changed from a
script, with the `vaht` command. It talks to the vaht it runs under; set
`VAHT_SOCKET` to talk to another.

Every command ends with 0 if it did what it was asked, and with something else
if not, saying why on standard error. `--json` prints data for a program to
read. `vaht <command> --help` says what each takes.

For the commands that ask or run something, the number says what went wrong:

| It ends with | |
|---|---|
| 1 | There was nothing to do it to, nothing matched, or it could not be done |
| 2 | The command is not one, or is not written right |
| 3 | No vaht answered, or `[ipc] allow_commands` is off |

## Asking

| Command | What it prints |
|---|---|
| `vaht windows` | Each window: id, workspace, output, area, state, application and title |
| `vaht workspaces` | Each workspace, the shown one marked |
| `vaht pointer` | Where the pointer is, the output it is on, and the id of the window under it |
| `vaht outputs` | Each output: mode, position, scale, and what matches it in `outputs.toml` |
| `vaht profiles` | The output profiles, the one applied marked |
| `vaht status` | The key mode, the keyboard's layout and locks, whether the session is locked |
| `vaht brightness` | How bright the backlit screen looks |
| `vaht tray` | The tray's items |
| `vaht input-devices` | The input devices, by the names `settings.toml` takes |
| `vaht style list` | The styles, and the choices of their options |
| `vaht config get` | The settings in effect |
| `vaht actions` | Everything `vaht run` and a binding can do |

`--match` lists only some of the windows, by what a window rule matches them by
and by `id`, `pid` and `output`. `=` takes a text as it is, and `~=` a regular
expression for the whole of it. Given more than once, all must hold; for more
than that, such as `not`, it takes a matcher as JSON:

```sh
vaht windows --match app_id=kitty --match workspace=current
vaht windows --match 'title~=.*Inbox.*'
vaht windows --match '{ "minimized": false, "not": { "app_id": "steam" } }'
```

The JSON of a window says more than its line does, such as its opacity, its
layer, its program's process, and the ids that X11 programs (`x11_window`) and
Wayland's window lists and captures (`toplevel_identifier`) know it by. A
workspace's says how many windows are on it, whether one wants attention, and
which had the focus last:

```sh
# The process of the window in focus.
vaht --json windows --match focused=true | jq '.windows[].pid'
```

`vaht subscribe` prints what it names at once, and again whenever it changes,
so a bar need not ask again and again:

```sh
# The name of the workspace shown, a line each time another is.
vaht --json subscribe workspaces \
    | jq --unbuffered -r '.workspaces[] | select(.is_current) | .name'
# The key mode, whenever it changes.
vaht --json subscribe status | jq --unbuffered -r '.status.key_mode'
```

`windows` comes again at each step while a window is moved or resized.
`window-changes` says only what is new: every window at first, then those that
opened or changed, whole, and the ids of those that closed. It does not say how
they are stacked.

```sh
vaht --json subscribe window-changes | jq -c '.opened[] | [.id, .app_id]'
```

`vaht wait-window` ends once a window matches, and prints it, or with
`--closed`, once none does:

```sh
vaht run exec kitty --title notes
vaht wait-window --match title=notes --timeout 10
vaht run --match title=notes send-to-workspace 2
```

## Doing

`vaht run` does what a binding can do, to the focused window or to those named:
by id, by what they match (the topmost that does, or with `--all` each), or the
one under the pointer:

```sh
vaht run workspace 2
vaht run --window 7 send-to-output DP-1
vaht run --match app_id=mpv set-alpha 200
vaht run --match app_id=kitty --all close
vaht run --under-pointer raise
vaht run exec kitty --title "my notes"
```

`shade`, `stick`, `maximize`, `fullscreen`, `blur` and `pseudo-transparent` turn
their state on if it is off and off if it is on. With `on` or `off` after them
they set it, whatever it was, which is what a script most often wants; `minimize
off` puts a minimized window back:

```sh
vaht run --window 7 fullscreen on
vaht run --window 7 maximize vertical off
```

`activate` brings a window into sight wherever it is and focuses it; `focus`
only focuses one that is in sight already.

A command also takes the other forms a binding does, as JSON. Of several
commands each is run, whatever came of those before, and it fails if any did. A
`toggle` starts from its first command every time, since nothing remembers it
between two runs.

```sh
vaht run '["raise", "stick on"]'
vaht run '{ "for_each": { "app_id": "mpv" }, "do": "minimize" }'
```

`vaht run -` runs each line of standard input, all over one connection, which is
quicker than a `vaht` for each:

```sh
printf '%s\n' "workspace 2" "exec kitty" | vaht run -
```

It fails when there is nothing to do it to, so a script can do something else
instead:

```sh
vaht run go-to-marked-window notes || vaht run exec kitty --title notes
```

`vaht pick` shows the lines of standard input as a menu and prints the one
chosen, and `vaht pick-window` waits for a click on a window:

```sh
vaht --json windows | jq -r '.windows[] | "\(.id) \(.title)"' | vaht pick --title Windows
vaht pick-window
```

### Coming from xdotool and wmctrl

They reach X11 programs' windows only. What they do with windows, vaht does with
every window:

| Instead of | |
|---|---|
| `xdotool search --class kitty`, `wmctrl -l` | `vaht windows --match app_id=kitty`, `vaht windows` |
| `xdotool search --sync` | `vaht wait-window --match app_id=kitty` |
| `xdotool getactivewindow` | `vaht windows --match focused=true` |
| `xdotool getmouselocation` | `vaht pointer` |
| `xdotool selectwindow` | `vaht pick-window` |
| `xdotool windowactivate 7`, `wmctrl -i -a 7` | `vaht run --window 7 activate` |
| `xdotool windowmove 7 0 0` | `vaht run --window 7 move-to 0 0` |
| `xdotool windowsize 7 800 600` | `vaht run --window 7 resize-to 800 600` |
| `xdotool windowminimize 7` | `vaht run --window 7 minimize` |
| `xdotool windowclose 7`, `wmctrl -i -c 7` | `vaht run --window 7 close` |
| `xdotool set_desktop 1`, `wmctrl -s 1` | `vaht run workspace 2` (vaht counts from 1) |
| `xdotool set_desktop_for_window 7 1` | `vaht run --window 7 send-to-workspace 2` |
| `wmctrl -b add,fullscreen` | `vaht run fullscreen on` |

Typing and clicking are other programs' work: `wtype` and `ydotool`.

## Changing the configuration

Five files hold it: `settings`, `outputs`, `bindings`, `rules` and `menus`. Any
key of any of them is read and changed the same way. A change runs at once and
is not written until `vaht config save`, so `vaht config revert` takes back what
did not work out. One vaht cannot run is refused, and changes nothing.

```sh
vaht config get focus.model
vaht config set focus.model sloppy
vaht config unset focus.model
vaht config set 'keys."Super+E"' "exec thunar" --file bindings
vaht config diff
vaht config save
```

The value is JSON, or a bare word. `vaht config schema <file>` describes every
key: its type, what it does, its default and what it may be.

`vaht bindings`, `vaht rules` and `vaht menus` add, change, move and remove one
entry of a list at a time:

```sh
vaht bindings set keys Super+E "exec thunar"
vaht rules add '{ "match": { "app_id": "mpv" }, "sticky": true }'
vaht menus set games '{ "label": "Steam", "command": "exec steam" }' --title Games
```

### All at once

A definition says what one or more files are to say, in TOML or JSON: each
file's keys under its name.

```toml
[settings.focus]
model = "sloppy"

[bindings.keys]
"Super+E" = "exec thunar"

[[rules.rule]]
match = { app_id = "mpv" }
sticky = true
```

```sh
# What would change, changing nothing.
vaht config apply desktop.toml --dry-run
vaht config apply desktop.toml
# The whole configuration as one definition, and back.
vaht config export > desktop.toml
vaht config apply desktop.toml --replace
```

`apply` changes the keys the definition names and no others, so applying it
again changes nothing. A list, such as the window rules, is one value and is
replaced whole. With `--replace`, each file it names says nothing else. It takes
a directory of configuration files too, and `-` for standard input.

## Outputs and profiles

```sh
vaht outputs modes DP-1
vaht outputs set DP-1 --mode 2560x1440@144 --scale 1.25 --primary
# Goes back after 15 seconds unless `vaht outputs keep` comes first.
vaht outputs set DP-1 --transform 90 --revert-after 15
vaht profiles save desk
vaht profiles apply desk
```

How the outputs are set up lasts until they are set up again; a profile keeps
it.

## Styles

```sh
vaht style options
vaht config set style_options.palette blue
vaht config set style_options.font "Adwaita Sans"
vaht style export default > mine.toml
vaht style put mine mine.toml
vaht config set style mine
vaht style preview frame.png mine --option palette=blue --size 480x300
```

`preview` saves a picture of a window's frame in a style, clear where the
window's content goes. Style files are written at once, unlike the configuration.

## Without the command

The commands are requests over a Unix socket, one JSON object a line each way.
`$VAHT_SOCKET` names it, and `vaht ipc-schema` prints the JSON Schema of every
message:

```sh
echo '{"request":"workspaces"}' | socat - "UNIX-CONNECT:$VAHT_SOCKET"
```

A connection's requests are answered in order, and one that waits, such as
`wait-window` or `pick`, holds up those after it. A program that follows events
and also asks or runs things should have one connection for each.

Section 12 of vaht's design note `docs/design/02-config-format.md` describes the
protocol.

`[ipc] allow_commands = false` in `settings.toml` leaves scripts reading only
(and asking the user with `pick`).

## What belongs to other programs

- **Dark or light** is a setting of the desktop, which every program is told:
  `gsettings set org.gnome.desktop.interface color-scheme prefer-dark`, or
  `prefer-light`.
- **The audio output** is `vaht-audio`'s: `vaht-audio --help`.
