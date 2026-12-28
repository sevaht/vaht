# Scripting vaht

Everything vaht's own windows show and change can be asked and changed from a
script, with the `vaht` command. It talks to the vaht it runs under; set
`VAHT_SOCKET` to talk to another.

Every command ends with 0 if it did what it was asked, and with something else
if not, saying why on standard error. `--json` prints data for a program to
read. `vaht <command> --help` says what each takes.

## Asking

| Command | What it prints |
|---|---|
| `vaht windows` | Each window: id, workspace, output, area, state, application and title |
| `vaht workspaces` | Each workspace, the shown one marked |
| `vaht outputs` | Each output: mode, position, scale, and what matches it in `outputs.toml` |
| `vaht profiles` | The output profiles, the one applied marked |
| `vaht status` | The key mode, the keyboard's layout and locks, whether the session is locked |
| `vaht brightness` | How bright the backlit screen looks |
| `vaht tray` | The tray's items |
| `vaht input-devices` | The input devices, by the names `settings.toml` takes |
| `vaht style list` | The styles, and the choices of their options |
| `vaht config get` | The settings in effect |
| `vaht actions` | Everything `vaht run` and a binding can do |

The JSON of a window says more than its line does, such as its opacity, its
layer and its program's process:

```sh
# The process of the window in focus.
vaht --json windows | jq '.windows[] | select(.is_focused) | .pid'
# The ids of every window of an application.
vaht --json windows | jq '.windows[] | select(.app_id == "kitty") | .id'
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

## Doing

`vaht run` does what a binding can do, to the focused window or the one named:

```sh
vaht run workspace 2
vaht run --window 7 send-to-output next
vaht run set-alpha 200
vaht run "exec kitty"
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

Section 12 of vaht's design note `docs/design/02-config-format.md` describes the
protocol.

`[ipc] allow_commands = false` in `settings.toml` leaves scripts reading only.

## What belongs to other programs

- **Dark or light** is a setting of the desktop, which every program is told:
  `gsettings set org.gnome.desktop.interface color-scheme prefer-dark`, or
  `prefer-light`.
- **The audio output** is `vaht-audio`'s: `vaht-audio --help`.
