//! vaht's replies as lines for a person to read.
//!
//! The commands that ask it print them so when `--json` is not given.

use std::fmt::{self, Write as _};

use vaht_compositor::ActionDescription;
use vaht_ipc::{
    BindingList, ConfigChange, ConfigFileStatus, ConfigPath, ConfigState, Event,
    InputDeviceDescription, KeyModePopup, KnownComputer, MenuListing, MenuOpening,
    OutputDescription, OutputTransform, PickedWindow, ProfileDescription, Reply, SessionStatus,
    StyleFileDescription, StyleOptionChoice, StyleOptionKind, StyleVariantName,
    TrayItemDescription, Vrr, WallpaperPreview, WantedMode, WindowDescription, WindowPlacement,
    WorkspaceDescription,
};

/// The text of a reply, written a line at a time.
#[derive(Debug, Default)]
pub struct Readable {
    /// The lines so far, each ending in a newline.
    text: String,
}

impl Readable {
    /// Returns `reply` as lines for a person to read.
    #[must_use]
    pub fn of(reply: &Reply) -> String {
        let mut readable = Self::default();
        readable.reply(reply);
        readable.text
    }

    /// Returns `event` as lines for a person to read: a list, or what changed.
    #[must_use]
    pub fn of_event(event: Event) -> String {
        let Event::WindowChanges {
            opened,
            changed,
            closed,
        } = event
        else {
            return Self::of(&event.into_reply());
        };
        let mut readable = Self::default();
        for (what, windows) in [("opened", &opened), ("changed", &changed)] {
            for window in windows {
                readable.text.push_str(what);
                readable.text.push('\t');
                readable.windows(std::slice::from_ref(window));
            }
        }
        for id in closed {
            readable.line(format_args!("closed\t{id}"));
        }
        readable.text
    }

    /// Returns a line for each mode `output` offers: `*` marks the one it has,
    /// and `+` the one it prefers.
    #[must_use]
    pub fn modes(output: &OutputDescription) -> String {
        let mut readable = Self::default();
        for mode in &output.modes {
            let has = if output.mode == Some(*mode) { '*' } else { ' ' };
            let prefers = if output.preferred_mode == Some(*mode) {
                '+'
            } else {
                ' '
            };
            readable.line(format_args!("{has}{prefers} {}", WantedMode::from(*mode)));
        }
        readable.text
    }

    /// Returns a line for each of `computers`, `*` marking this one: its name,
    /// then the profiles for it, those for others too in parentheses.
    #[must_use]
    pub fn computers(computers: &[KnownComputer]) -> String {
        let mut readable = Self::default();
        for computer in computers {
            let mark = if computer.is_this { '*' } else { ' ' };
            let shared = computer
                .shared_profiles
                .iter()
                .map(|name| format!("({name})"));
            let profiles: Vec<String> = computer
                .own_profiles
                .iter()
                .cloned()
                .chain(shared)
                .collect();
            readable.line(format_args!(
                "{mark} {}\t{}",
                computer.name,
                profiles.join(", ")
            ));
        }
        readable.text
    }

    /// Returns a line for each of `actions`: how it is written, and what it does.
    #[must_use]
    pub fn actions(actions: &[ActionDescription]) -> String {
        let mut readable = Self::default();
        for action in actions {
            readable.line(format_args!("{}\t{}", action.usage(), action.summary));
        }
        readable.text
    }

    /// Appends a line: `line` and a newline.
    fn line(&mut self, line: fmt::Arguments<'_>) {
        self.text
            .write_fmt(format_args!("{line}\n"))
            .expect("writing to a String cannot fail");
    }

    /// Appends the lines of `reply`.
    fn reply(&mut self, reply: &Reply) {
        match reply {
            Reply::Version { version } => self.line(format_args!("{version}")),
            Reply::Diagnostics {
                version,
                backend,
                is_lid_closed,
                backlight,
                xwayland_display,
                ..
            } => self.named(&[
                ("version", version),
                ("backend", backend),
                ("lid closed", &is_lid_closed.to_string()),
                ("backlight", backlight.as_deref().unwrap_or("none")),
                (
                    "xwayland",
                    xwayland_display.as_deref().unwrap_or("not running"),
                ),
            ]),
            Reply::Brightness { percent } => match percent {
                Some(percent) => self.line(format_args!("{percent}%")),
                None => self.line(format_args!("no backlight")),
            },
            Reply::Status { status } => self.status(status),
            Reply::Tray { items } => self.tray(items),
            Reply::InputDevices { devices } => self.input_devices(devices),
            Reply::BackgroundWork { pending } => {
                self.line(format_args!("{pending} jobs running in the background"));
            }
            Reply::Done {} | Reply::Ran { .. } => {}
            Reply::Pointer {
                x,
                y,
                output,
                window,
            } => self.pointer([*x, *y], output.as_deref(), *window),
            Reply::LogFilter { directives } => self.line(format_args!("{directives}")),
            Reply::Windows { windows } => self.windows(windows),
            Reply::Workspaces { workspaces } => self.workspaces(workspaces),
            Reply::Outputs { outputs, profile } => self.outputs(outputs, profile.as_deref()),
            Reply::DialogTheme { theme } => {
                self.line(format_args!("{}", String::from(theme.clone())));
            }
            Reply::Style { elements, .. } => self.style(elements),
            Reply::WallpaperPreviews { previews } => self.previews(previews),
            Reply::FramePreview { path, .. } => self.line(format_args!("{path}")),
            Reply::Completions { names } => self.each(names),
            Reply::Profiles { profiles, .. } => self.profiles(profiles),
            Reply::ConfigFiles {
                files,
                styles,
                style_variants,
                style_options,
                problems,
                ..
            } => {
                self.config_files(files);
                self.styles(styles, style_variants);
                self.style_options(style_options);
                self.problems(problems);
            }
            Reply::StyleFiles { files } => self.style_files(files),
            Reply::StyleFile { text, .. } => self.text.push_str(text),
            Reply::StyleOptions { style_options } => self.style_options(style_options),
            Reply::ConfigSchema { schema } => {
                let schema = serde_json::to_string_pretty(schema).unwrap_or_default();
                self.line(format_args!("{schema}"));
            }
            Reply::ConfigRead {
                path,
                value,
                changed,
                ..
            } => self.config(path.as_ref(), value, changed),
            Reply::ConfigExport { files } => {
                for (file, text) in files {
                    self.line(format_args!("# {}\n{text}", file.file_name()));
                }
            }
            Reply::ConfigChanges { changes } => self.changes(changes),
            Reply::Bindings { tables, popups, .. } => {
                self.popups(popups);
                self.bindings(tables);
            }
            Reply::Rules { rules, .. } => self.rules(rules),
            Reply::Menus {
                menus,
                built_in,
                opens,
                ..
            } => self.menus(menus, built_in, opens),
            Reply::RuleSubject { app_id } => self.answer(app_id.as_deref()),
            Reply::Chord { name } => self.answer(name.as_deref()),
            Reply::PickedWindow { window } => self.picked_window(window.as_ref()),
            Reply::Picked { choice } => self.answer(choice.as_deref()),
            Reply::Error { message, .. } => self.line(format_args!("error: {message}")),
        }
    }

    /// Appends the styles there are, and their variants if there are any.
    fn styles(&mut self, styles: &[String], variants: &[StyleVariantName]) {
        self.line(format_args!("\nstyles: {}", styles.join(", ")));
        if !variants.is_empty() {
            let titles: Vec<String> = variants.iter().map(ToString::to_string).collect();
            self.line(format_args!("style variants: {}", titles.join(", ")));
        }
    }

    /// Appends where the pointer is: how far right and down, and the output and
    /// the window there, `-` for none.
    fn pointer(&mut self, [x, y]: [i32; 2], output: Option<&str>, window: Option<u64>) {
        let output = output.unwrap_or("-");
        let window = window.map_or_else(|| "-".to_owned(), |id| id.to_string());
        self.line(format_args!("{x}\t{y}\t{output}\t{window}"));
    }

    /// Appends the window clicked, if one was.
    fn picked_window(&mut self, window: Option<&PickedWindow>) {
        if let Some(PickedWindow { id, app_id, title }) = window {
            self.line(format_args!("{app_id}\t{title}\t{id}"));
        }
    }

    /// Appends the lines of an `outputs` reply: the profile applied, if there
    /// is one, and each output.
    fn outputs(&mut self, outputs: &[OutputDescription], profile: Option<&str>) {
        if let Some(profile) = profile {
            self.line(format_args!("profile {profile}"));
        }
        for output in outputs {
            self.output(output);
        }
    }

    /// Appends each of `rules`, numbered.
    fn rules(&mut self, rules: &[serde_json::Value]) {
        for (number, rule) in (1..).zip(rules) {
            self.line(format_args!("{number}\t{rule}"));
        }
    }

    /// Appends each of `lines`.
    fn each(&mut self, lines: &[String]) {
        for line in lines {
            self.line(format_args!("{line}"));
        }
    }

    /// Appends a `key = value` line for each key in `value`, which is at `path`,
    /// `*` marking those in `changed`, changed in place.
    ///
    /// Where `path` is one value, it is appended alone, for a script to use:
    /// text as it is, anything else as JSON.
    fn config(
        &mut self,
        path: Option<&ConfigPath>,
        value: &serde_json::Value,
        changed: &[ConfigPath],
    ) {
        if let Some(text) = value.as_str() {
            self.line(format_args!("{text}"));
        } else if value.is_null() {
            self.line(format_args!("unset"));
        } else if path.is_some() && !value.is_object() {
            self.line(format_args!("{value}"));
        } else {
            let mut path = path.map_or_else(Vec::new, |path| path.parts().to_vec());
            Settings {
                readable: self,
                changed,
            }
            .of(value, &mut path);
        }
    }

    /// Appends a line for each of `changes`: the file, the key, what it said
    /// and what it says, `unset` where it says nothing.
    fn changes(&mut self, changes: &[ConfigChange]) {
        let shown = |value: &Option<serde_json::Value>| {
            value
                .as_ref()
                .map_or_else(|| "unset".to_owned(), ToString::to_string)
        };
        for change in changes {
            self.line(format_args!(
                "{}\t{}\t{} -> {}",
                change.file.file_name(),
                change.path,
                shown(&change.before),
                shown(&change.after)
            ));
        }
    }

    /// Appends a line for each of `values`: its name, a tab and the value.
    fn named(&mut self, values: &[(&str, &str)]) {
        for (name, value) in values {
            self.line(format_args!("{name}\t{value}"));
        }
    }

    /// Appends a line for each of `workspaces`, `*` marking the one shown.
    fn workspaces(&mut self, workspaces: &[WorkspaceDescription]) {
        for workspace in workspaces {
            let mark = if workspace.is_current { '*' } else { ' ' };
            self.line(format_args!(
                "{mark} {}\t{}",
                workspace.number, workspace.name
            ));
        }
    }

    /// Appends a line for each output profile, `*` marking the one applied, with
    /// the computers it is for if it is not for any.
    fn profiles(&mut self, profiles: &[ProfileDescription]) {
        for profile in profiles {
            let mark = if profile.is_applied { '*' } else { ' ' };
            match &profile.fields.computers {
                Some(computers) => {
                    self.line(format_args!("{mark} {}\tonly on {computers}", profile.name));
                }
                None => self.line(format_args!("{mark} {}", profile.name)),
            }
        }
    }

    /// Appends a line for each menu, then one for each action that `opens` a
    /// menu.
    ///
    /// The file's `menus` come first, then each built-in one the file leaves as
    /// it is. An action's line has its command and the menu.
    fn menus(&mut self, menus: &[MenuListing], built_in: &[MenuListing], opens: &[MenuOpening]) {
        for menu in menus {
            self.menu(menu, "");
        }
        for menu in built_in {
            if menus.iter().all(|own| own.menu != menu.menu) {
                self.menu(menu, "\tbuilt-in");
            }
        }
        for opening in opens {
            self.line(format_args!(
                "opens\t{}\t{}",
                opening.action.command(),
                opening.menu
            ));
        }
    }

    /// Appends `answer` as a line, if there is one.
    ///
    /// An answer that waited for the user is none when the user chose nothing.
    fn answer(&mut self, answer: Option<&str>) {
        if let Some(answer) = answer {
            self.line(format_args!("{answer}"));
        }
    }

    /// Appends `menu`'s line: its name, then its title and items as JSON,
    /// then `note`.
    fn menu(&mut self, menu: &MenuListing, note: &str) {
        let body = serde_json::json!({ "title": menu.title, "items": menu.items });
        self.line(format_args!("{}\t{body}{note}", menu.menu));
    }

    /// Appends a line for each key mode's popup: the mode and what its popup
    /// says.
    fn popups(&mut self, popups: &std::collections::BTreeMap<String, KeyModePopup>) {
        for (mode, popup) in popups {
            let said = serde_json::to_string(popup).unwrap_or_default();
            self.line(format_args!("key-mode-popup\t{mode}\t{said}"));
        }
    }

    /// Appends a line for each binding of `tables`: its table, trigger and
    /// command.
    fn bindings(&mut self, tables: &[BindingList]) {
        for list in tables {
            for binding in &list.bindings {
                let command = binding
                    .command
                    .as_str()
                    .map_or_else(|| binding.command.to_string(), str::to_owned);
                self.line(format_args!(
                    "{}\t{}\t{command}",
                    list.table, binding.trigger
                ));
            }
        }
    }

    /// What `vaht windows --help` says of the columns' values.
    pub(crate) const WINDOWS_LEGEND: &'static str = "\
The state is six characters, one for each of these, or `-` where it does not apply:

  f  the window has the keyboard focus
  m  it is minimized
  s  it is shaded (rolled up to its titlebar)
  h  its program is not responding
  a  it wants attention it has not had
  x  it is maximized; `t` if it is tiled, `c` if it covers its output (fullscreen)

The program is the application id, followed by the program's own name for the window in \
parentheses when it gave one.";

    /// Appends a line for each of `windows`: its id, workspace, state,
    /// application id and title.
    fn windows(&mut self, windows: &[WindowDescription]) {
        for window in windows {
            let workspace = window
                .workspace
                .map_or_else(|| "*".to_owned(), |number| number.to_string());
            let state = [
                (window.is_focused, 'f'),
                (window.is_minimized, 'm'),
                (window.is_shaded, 's'),
                (window.is_unresponsive, 'h'),
                (window.wants_attention, 'a'),
            ]
            .iter()
            .map(|(is_set, letter)| if *is_set { *letter } else { '-' })
            .chain([match window.placement {
                WindowPlacement::Floating => '-',
                WindowPlacement::Maximized
                | WindowPlacement::MaximizedHorizontally
                | WindowPlacement::MaximizedVertically => 'x',
                WindowPlacement::Tiled => 't',
                WindowPlacement::Fullscreen => 'c',
            }])
            .collect::<String>();
            let output = window.output.as_deref().unwrap_or("-");
            let program = window.tag.as_ref().map_or_else(
                || window.app_id.clone(),
                |tag| format!("{} ({tag})", window.app_id),
            );
            self.line(format_args!(
                "{}\t{workspace}\t{output}\t{}\t{state}\t{program}\t{}",
                window.id, window.area, window.title
            ));
        }
    }

    /// Appends a line for each thing `status` says.
    fn status(&mut self, status: &SessionStatus) {
        let on = |is_on: bool| if is_on { "on" } else { "off" };
        let yes = |is_so: bool| if is_so { "yes" } else { "no" };
        self.named(&[
            ("key mode", &status.key_mode),
            ("keyboard layout", &status.keyboard_layout),
            ("caps lock", on(status.is_caps_lock_on)),
            ("num lock", on(status.is_num_lock_on)),
            ("locked", yes(status.is_locked)),
            ("lid closed", yes(status.is_lid_closed)),
        ]);
    }

    /// Appends a line for each of the tray's `items`.
    fn tray(&mut self, items: &[TrayItemDescription]) {
        for item in items {
            self.line(format_args!("{}\t{}\t{}", item.number, item.id, item.title));
        }
    }

    /// Appends a line for each of `devices`.
    fn input_devices(&mut self, devices: &[InputDeviceDescription]) {
        for device in devices {
            let kinds: Vec<String> = device.kinds.iter().map(ToString::to_string).collect();
            self.line(format_args!(
                "{}\t{}\t{:04x}:{:04x}",
                device.name,
                kinds.join(", "),
                device.vendor_id,
                device.product_id
            ));
        }
    }

    /// Appends a line for each of `files`: `*` marks one in use, and after its
    /// name is whose it is.
    fn style_files(&mut self, files: &[StyleFileDescription]) {
        for file in files {
            let mark = if file.is_in_use { '*' } else { ' ' };
            let whose = match (file.is_yours, file.is_installed) {
                (true, true) => "yours, in place of an installed one",
                (true, false) => "yours",
                (false, _) => "installed",
            };
            self.line(format_args!("{mark} {}\t{whose}", file.name));
        }
    }

    /// Appends the lines of a `style show` reply: each of the elements'
    /// values, by key.
    fn style(&mut self, elements: &serde_json::Value) {
        let mut settings = Self::default();
        for (name, look) in elements.as_object().into_iter().flatten() {
            // A style file heads `window.titlebar` as a table in a table.
            let mut path: Vec<String> = std::iter::once("elements")
                .chain(name.split('.'))
                .map(str::to_owned)
                .collect();
            Settings {
                readable: &mut settings,
                changed: &[],
            }
            .of(look, &mut path);
        }
        // No setting is marked as changed, so no line needs the mark's room.
        for line in settings.text.lines() {
            self.line(format_args!("{}", line.trim_start()));
        }
    }

    /// Appends a line for each of `previews`: the size of the output it is
    /// for and its file.
    fn previews(&mut self, previews: &[WallpaperPreview]) {
        for preview in previews {
            let [width, height] = preview.output_pixels;
            self.line(format_args!("{width}x{height}\t{}", preview.path));
        }
    }

    /// Appends a line for each configuration file: its name and state.
    fn config_files(&mut self, files: &[ConfigFileStatus]) {
        for info in files {
            let state = match info.state {
                ConfigState::Clean => "clean",
                ConfigState::Changed => "changed",
            };
            self.line(format_args!("{}\t{state}", info.file.file_name()));
        }
    }

    /// Appends the problems left out of the configuration, under a line
    /// counting them; nothing if there are none.
    fn problems(&mut self, problems: &[String]) {
        if problems.is_empty() {
            return;
        }
        self.line(format_args!(
            "\n{} problem(s) in the configuration, left out:",
            problems.len()
        ));
        for problem in problems {
            self.line(format_args!("  {problem}"));
        }
    }

    /// Appends a line for each of a style's `options`: its name and choices,
    /// `*` marking the one chosen.
    fn style_options(&mut self, options: &[StyleOptionChoice]) {
        for option in options {
            if option.kind == StyleOptionKind::Font {
                self.line(format_args!(
                    "style option {}: *{} (any font; {} is the style's own)",
                    option.name, option.chosen, option.default
                ));
                continue;
            }
            let choices: Vec<String> = option
                .choices
                .iter()
                .map(|choice| {
                    if *choice == option.chosen {
                        format!("*{choice}")
                    } else {
                        choice.clone()
                    }
                })
                .collect();
            self.line(format_args!(
                "style option {}: {}",
                option.name,
                choices.join(", ")
            ));
        }
    }

    /// Appends `output`'s lines: a line about it, then each `match` that
    /// finds it, ready to paste into `outputs.toml`.
    fn output(&mut self, output: &OutputDescription) {
        let mark = if !output.is_enabled {
            '-'
        } else if output.is_primary {
            '*'
        } else {
            ' '
        };
        let state = output.mode.map_or_else(
            || "off".to_owned(),
            |mode| {
                let [x, y] = output.position;
                let mut state = format!(
                    "{}\t{x},{y}\tscale {}",
                    WantedMode::from(mode),
                    output.scale
                );
                // What an output is not usually, only when it is.
                if output.transform != OutputTransform::Normal {
                    state.push_str("\tturned ");
                    state.push_str(output.transform.name());
                }
                if output.vrr != Vrr::default() {
                    state.push_str("\tvrr ");
                    state.push_str(output.vrr.name());
                }
                if output.hdr {
                    state.push_str("\thdr");
                }
                if output.is_scanned_out {
                    state.push_str("\tdirect scanout");
                }
                state
            },
        );
        let display = format!("{} {}", output.make, output.model);
        let about = format!("{mark} {}\t{state}\t{}", output.connector, display.trim());
        self.line(format_args!("{}", about.trim_end()));
        self.line(format_args!(
            "    match = {{ connector = {:?} }}",
            output.connector
        ));
        let display: Vec<String> = [
            ("make", &output.make),
            ("model", &output.model),
            ("serial", &output.serial),
        ]
        .iter()
        .filter(|(_, value)| !value.is_empty())
        .map(|(key, value)| format!("{key} = {value:?}"))
        .collect();
        if !display.is_empty() {
            self.line(format_args!("    match = {{ {} }}", display.join(", ")));
        }
    }
}

/// Settings written as `key = value` lines, `*` marking those changed in
/// place.
struct Settings<'readable, 'changed> {
    /// Where the lines go.
    readable: &'readable mut Readable,
    /// The keys changed in place.
    changed: &'changed [ConfigPath],
}

impl Settings<'_, '_> {
    /// Appends a line for each setting in `value`, reached through `path`; a
    /// setting with no value is written `unset`.
    fn of(&mut self, value: &serde_json::Value, path: &mut Vec<String>) {
        match value {
            serde_json::Value::Object(table) if !table.is_empty() || path.is_empty() => {
                for (key, inner) in table {
                    path.push(key.clone());
                    self.of(inner, path);
                    path.pop();
                }
            }
            serde_json::Value::Null => self.setting(path, "unset"),
            scalar @ (serde_json::Value::Bool(_)
            | serde_json::Value::Number(_)
            | serde_json::Value::String(_)
            | serde_json::Value::Array(_)
            | serde_json::Value::Object(_)) => self.setting(path, &scalar.to_string()),
        }
    }

    /// Appends the line of the setting at `path`, whose value is `shown`.
    fn setting(&mut self, path: &[String], shown: &str) {
        let Some(path) = ConfigPath::from_parts(path.to_vec()) else {
            return;
        };
        let mark = if self.changed.iter().any(|key| path.is_within(key)) {
            '*'
        } else {
            ' '
        };
        self.readable.line(format_args!("{mark} {path} = {shown}"));
    }
}

#[cfg(test)]
mod tests {
    use vaht_ipc::{AreaDescription, InputDeviceKind, ModeDescription};

    use super::*;

    /// What a test's window covers.
    const AREA: AreaDescription = AreaDescription {
        x: 0,
        y: 20,
        width: 800,
        height: 600,
    };

    #[test]
    fn the_windows_legend_names_every_state_in_the_order_it_is_printed() {
        let window = WindowDescription {
            id: 1,
            toplevel_identifier: None,
            x11_window: None,
            title: String::new(),
            app_id: String::new(),
            tag: None,
            description: None,
            workspace: Some(1),
            is_focused: true,
            output: None,
            area: AREA,
            content_area: AREA,
            placement: WindowPlacement::Maximized,
            layer: "normal".to_owned(),
            alpha: 255,
            pid: None,
            is_x11: false,
            is_minimized: true,
            is_shaded: true,
            is_unresponsive: true,
            wants_attention: true,
            parent: None,
        };
        let printed = Readable::of(&Reply::Windows {
            windows: vec![window],
        });
        let state = printed.split('\t').nth(4).expect("a state column");
        assert_eq!(state, "fmshax");
        let legend_letters: String = Readable::WINDOWS_LEGEND
            .lines()
            .filter_map(|line| line.strip_prefix("  "))
            .filter_map(|line| line.chars().next())
            .collect();
        assert_eq!(legend_letters, state);
    }

    #[test]
    fn windows_print_a_line_each() {
        let reply = Reply::Windows {
            windows: vec![WindowDescription {
                id: 7,
                toplevel_identifier: None,
                x11_window: None,
                title: "~/scm".to_owned(),
                app_id: "kitty".to_owned(),
                tag: Some("main window".to_owned()),
                description: None,
                workspace: None,
                is_focused: true,
                output: Some("DP-1".to_owned()),
                area: AREA,
                content_area: AREA,
                placement: WindowPlacement::Floating,
                layer: "normal".to_owned(),
                alpha: 255,
                pid: Some(42),
                is_x11: false,
                is_minimized: false,
                is_shaded: true,
                is_unresponsive: true,
                wants_attention: true,
                parent: None,
            }],
        };
        assert_eq!(
            Readable::of(&reply),
            "7\t*\tDP-1\t800x600+0+20\tf-sha-\tkitty (main window)\t~/scm\n"
        );
    }

    #[test]
    fn the_status_prints_a_line_for_each_thing() {
        let status = SessionStatus {
            key_mode: "default".to_owned(),
            keyboard_layout: "English (US)".to_owned(),
            is_caps_lock_on: true,
            is_num_lock_on: false,
            is_locked: false,
            is_lid_closed: false,
        };
        assert_eq!(
            Readable::of(&Reply::Status { status }),
            "key mode\tdefault\nkeyboard layout\tEnglish (US)\ncaps lock\ton\n\
             num lock\toff\nlocked\tno\nlid closed\tno\n"
        );
    }

    #[test]
    fn tray_items_and_input_devices_print_a_line_each() {
        let items = vec![TrayItemDescription {
            number: 1,
            id: "nm-applet".to_owned(),
            title: "Network".to_owned(),
            tooltip: None,
            pid: None,
            has_menu: true,
            wants_attention: false,
        }];
        assert_eq!(
            Readable::of(&Reply::Tray { items }),
            "1\tnm-applet\tNetwork\n"
        );
        let devices = vec![InputDeviceDescription {
            name: "Logitech G502".to_owned(),
            vendor_id: 0x046d,
            product_id: 0xc08b,
            kinds: vec![InputDeviceKind::Keyboard, InputDeviceKind::Pointer],
        }];
        assert_eq!(
            Readable::of(&Reply::InputDevices { devices }),
            "Logitech G502\tkeyboard, pointer\t046d:c08b\n"
        );
    }

    #[test]
    fn a_brightness_prints_in_percent_or_says_there_is_no_backlight() {
        let lit = Reply::Brightness { percent: Some(40) };
        assert_eq!(Readable::of(&lit), "40%\n");
        let none = Reply::Brightness { percent: None };
        assert_eq!(Readable::of(&none), "no backlight\n");
    }

    #[test]
    fn the_shown_workspace_is_marked() {
        let reply = Reply::Workspaces {
            workspaces: vec![
                WorkspaceDescription {
                    number: 1,
                    name: "one".to_owned(),
                    is_current: false,
                    window_count: 0,
                    wants_attention: false,
                    last_focused_window: None,
                },
                WorkspaceDescription {
                    number: 2,
                    name: "two".to_owned(),
                    is_current: true,
                    window_count: 0,
                    wants_attention: false,
                    last_focused_window: None,
                },
            ],
        };
        assert_eq!(Readable::of(&reply), "  1\tone\n* 2\ttwo\n");
    }

    #[test]
    fn outputs_print_with_matches_to_paste() {
        let reply = Reply::Outputs {
            outputs: vec![
                OutputDescription {
                    connector: "HDMI-A-1".to_owned(),
                    make: "Acer".to_owned(),
                    model: "XB271HU".to_owned(),
                    serial: String::new(),
                    is_enabled: true,
                    is_primary: true,
                    mode: Some(ModeDescription {
                        width: 1920,
                        height: 1080,
                        refresh_millihertz: 60_000,
                    }),
                    position: [0, 0],
                    scale: 1.0,
                    modes: Vec::new(),
                    preferred_mode: None,
                    transform: OutputTransform::Normal,
                    vrr: Vrr::default(),
                    hdr: false,
                    is_scanned_out: false,
                },
                OutputDescription {
                    connector: "eDP-1".to_owned(),
                    make: String::new(),
                    model: String::new(),
                    serial: String::new(),
                    is_enabled: false,
                    is_primary: false,
                    mode: None,
                    position: [0, 0],
                    scale: 1.0,
                    modes: Vec::new(),
                    preferred_mode: None,
                    transform: OutputTransform::Normal,
                    vrr: Vrr::default(),
                    hdr: false,
                    is_scanned_out: false,
                },
            ],
            profile: Some("desk".to_owned()),
        };
        assert_eq!(
            Readable::of(&reply),
            "profile desk\n\
             * HDMI-A-1\t1920x1080@60\t0,0\tscale 1\tAcer XB271HU\n    \
             match = { connector = \"HDMI-A-1\" }\n    \
             match = { make = \"Acer\", model = \"XB271HU\" }\n\
             - eDP-1\toff\n    \
             match = { connector = \"eDP-1\" }\n"
        );
    }
}
