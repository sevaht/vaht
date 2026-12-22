//! Converting Fluxbox's `menu` and `windowmenu` files to `menus.toml` (02 §8).
//!
//! A Fluxbox menu file is a line per item: `[tag] (label) {command} <icon>`,
//! with `[submenu] (label) {title}` opening a nested menu that `[end]`
//! closes. Each nested menu becomes a `[menu.<name>]` of its own, named
//! from its label, so deep menus stay flat. The root menu is `[menu.root]`
//! and the window menu `[menu.window]`; a menu defined in `menus.toml`
//! replaces only the built-in menu of its name, so the others stay vaht's.
//! A tag that is a Fluxbox command (`[workspace] (Two) {2}`) becomes an
//! item running it. Items vaht does not have are reported, each at its
//! line.

use std::collections::HashSet;
use std::path::{Path, PathBuf};

use toml_edit::{Array, DocumentMut, InlineTable, Item, Table, Value};

use crate::command::FluxboxCommand;
use crate::pattern::groups;
use crate::report::{Reason, Report};

/// One line of a menu file: its tag, label, command and icon.
#[derive(Debug, Clone, PartialEq, Eq)]
struct MenuLine {
    /// Its line, counting from 1.
    line: usize,
    /// The tag, lowercase: `exec`, `submenu`, `end`…
    tag: String,
    /// The text in parentheses, if any.
    label: Option<String>,
    /// The text in braces, if any.
    command: Option<String>,
    /// The text in angle brackets, if any.
    icon: Option<String>,
}

impl MenuLine {
    /// Reads `text`, the line numbered `line`; none for a blank line or a
    /// comment.
    fn parse(line: usize, text: &str) -> Option<Self> {
        let text = text.trim();
        if text.is_empty() || text.starts_with('#') || text.starts_with('!') {
            return None;
        }
        let tag = groups(text, '[', ']').first()?.to_ascii_lowercase();
        let after_tag = &text[text.find(']')? + 1..];
        let first = |open, close| {
            groups(after_tag, open, close)
                .first()
                .map(|group| (*group).to_owned())
        };
        Some(Self {
            line,
            tag,
            label: first('(', ')'),
            command: first('{', '}'),
            icon: first('<', '>'),
        })
    }
}

/// A menu converted, with its items as the protocol passes them.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct ConvertedMenu {
    /// The menu's name.
    pub(crate) name: String,
    /// The title above its items, if it has one.
    pub(crate) title: Option<String>,
    /// The items, each as `menus.toml` writes it.
    pub(crate) items: Vec<serde_json::Value>,
}

/// Returns `value`, as written in TOML, as JSON.
fn json_of(value: &Value) -> serde_json::Value {
    match value {
        Value::String(text) => serde_json::Value::from(text.value().as_str()),
        Value::Integer(number) => serde_json::Value::from(*number.value()),
        Value::Float(number) => serde_json::Value::from(*number.value()),
        Value::Boolean(flag) => serde_json::Value::from(*flag.value()),
        Value::Datetime(when) => serde_json::Value::from(when.value().to_string()),
        Value::Array(values) => serde_json::Value::Array(values.iter().map(json_of).collect()),
        Value::InlineTable(table) => serde_json::Value::Object(
            table
                .iter()
                .map(|(key, value)| (key.to_owned(), json_of(value)))
                .collect(),
        ),
    }
}

/// The lines of a menu file being read, and how far.
#[derive(Debug)]
struct Reading<'lines> {
    /// Each line, with the file it is in.
    lines: &'lines [(PathBuf, MenuLine)],
    /// The next line to read.
    position: usize,
}

impl<'lines> Reading<'lines> {
    /// Starts reading `lines` at the first.
    const fn new(lines: &'lines [(PathBuf, MenuLine)]) -> Self {
        Self { lines, position: 0 }
    }

    /// Returns the next line, with its file.
    fn next(&mut self) -> Option<(&'lines Path, &'lines MenuLine)> {
        let (file, line) = self.lines.get(self.position)?;
        self.position += 1;
        Some((file.as_path(), line))
    }
}

/// Fluxbox menu files being converted into one `menus.toml`.
#[derive(Debug)]
pub(crate) struct MenuFiles {
    /// The menus written so far, by name.
    menus: Table,
    /// The names given to menus so far.
    names: HashSet<String>,
}

impl MenuFiles {
    /// How deep `[include]` and `[submenu]` go before the conversion stops
    /// following them: a file that includes itself goes no deeper.
    const MAX_DEPTH: usize = 16;

    /// Starts an empty conversion.
    pub(crate) fn new() -> Self {
        Self::avoiding(std::iter::empty::<String>())
    }

    /// Starts an empty conversion whose menus are named other than `taken`.
    pub(crate) fn avoiding(taken: impl IntoIterator<Item = impl Into<String>>) -> Self {
        let mut menus = Table::new();
        menus.set_implicit(true);
        Self {
            menus,
            names: taken.into_iter().map(Into::into).collect(),
        }
    }

    /// Converts the menu file `text`, read from `path`, as a menu named
    /// `name`.
    ///
    /// The menu is given a name no other menu has, and that name is returned.
    pub(crate) fn convert_named(
        &mut self,
        name: &str,
        path: &Path,
        text: &str,
        report: &mut Report,
    ) -> String {
        let name = self.name_for(name);
        let lines = Self::lines(path, text, report, 0);
        self.convert_menu(&name, None, &mut Reading::new(&lines), report);
        name
    }

    /// Returns the menus converted, in the order they were met: a menu
    /// before its submenus.
    pub(crate) fn into_menus(self) -> Vec<ConvertedMenu> {
        self.menus
            .iter()
            .filter_map(|(name, item)| {
                let table = item.as_table()?;
                Some(ConvertedMenu {
                    name: name.to_owned(),
                    title: table.get("title").and_then(Item::as_str).map(str::to_owned),
                    items: table
                        .get("items")
                        .and_then(Item::as_array)
                        .map(|items| items.iter().map(json_of).collect())
                        .unwrap_or_default(),
                })
            })
            .collect()
    }

    /// Converts the root menu, `text` read from `path`.
    pub(crate) fn convert_root(&mut self, path: &Path, text: &str, report: &mut Report) {
        let lines = Self::lines(path, text, report, 0);
        self.convert_menu("root", None, &mut Reading::new(&lines), report);
    }

    /// Converts the window menu, `text` read from `path`. Without one, vaht's
    /// own is the one in use.
    pub(crate) fn convert_window(&mut self, path: &Path, text: &str, report: &mut Report) {
        let lines = Self::lines(path, text, report, 0);
        self.convert_menu("window", None, &mut Reading::new(&lines), report);
    }

    /// Returns the `menus.toml` written: the menus converted. A menu not
    /// converted is vaht's own, which a `menus.toml` leaves in use.
    pub(crate) fn document(self) -> DocumentMut {
        let mut document = DocumentMut::new();
        document.insert("menu", Item::Table(self.menus));
        document
    }

    /// Returns the lines of `text`, read from `path`, its `[include]`s read
    /// in their place, `depth` includes deep.
    fn lines(
        path: &Path,
        text: &str,
        report: &mut Report,
        depth: usize,
    ) -> Vec<(PathBuf, MenuLine)> {
        let mut lines = Vec::new();
        for (index, raw) in text.lines().enumerate() {
            let Some(line) = MenuLine::parse(index + 1, raw) else {
                continue;
            };
            if line.tag != "include" {
                lines.push((path.to_path_buf(), line));
                continue;
            }
            let Some(included) = line.label.as_deref() else {
                continue;
            };
            let included = Self::resolve(path, included);
            match std::fs::read_to_string(&included) {
                Ok(text) if depth < Self::MAX_DEPTH => {
                    lines.extend(Self::lines(&included, &text, report, depth + 1));
                }
                Ok(_) => report.note(
                    path,
                    line.line,
                    Reason::Dropped,
                    "an [include] nested too deep (it includes itself?)",
                ),
                Err(error) => report.note(
                    path,
                    line.line,
                    Reason::NotYetInVaht,
                    format!("[include] {}: {error}", included.display()),
                ),
            }
        }
        lines
    }

    /// Returns the path of `included`, named in the file at `path`.
    ///
    /// `~/` is the home directory, and a relative path is taken from the
    /// file's directory.
    fn resolve(path: &Path, included: &str) -> PathBuf {
        let expanded = match (included.strip_prefix("~/"), std::env::var_os("HOME")) {
            (Some(rest), Some(home)) => Path::new(&home).join(rest),
            (Some(_) | None, _) => PathBuf::from(included),
        };
        if expanded.is_absolute() {
            expanded
        } else {
            path.parent().unwrap_or(Path::new(".")).join(expanded)
        }
    }

    /// Converts the menu `reading` is at (its `[begin]`, or a `[submenu]`'s
    /// items) to `[menu.<name>]`, titled `title`, up to its `[end]`.
    fn convert_menu(
        &mut self,
        name: &str,
        title: Option<String>,
        reading: &mut Reading<'_>,
        report: &mut Report,
    ) {
        self.names.insert(name.to_owned());
        // Keeps the menu's place ahead of its submenus, which are written
        // as they are met.
        self.menus.insert(name, Item::Table(Table::new()));
        let mut title = title;
        let mut items = Array::new();
        while let Some((file, line)) = reading.next() {
            match line.tag.as_str() {
                "begin" => {
                    if title.is_none() {
                        title.clone_from(&line.label);
                    }
                }
                "end" => break,
                _ => {
                    let Some(mut item) = self.convert_item(file, line, reading, report) else {
                        continue;
                    };
                    if let Some(icon) = &line.icon {
                        match item.as_inline_table_mut() {
                            Some(table)
                                if table.contains_key("command")
                                    || table.contains_key("submenu") =>
                            {
                                table.insert("icon", Value::from(icon.as_str()));
                            }
                            _ => report.note(
                                file,
                                line.line,
                                Reason::NotYetInVaht,
                                "icons on items other than commands and submenus",
                            ),
                        }
                    }
                    items.push(item);
                }
            }
        }
        let mut menu = Table::new();
        if let Some(title) = title {
            menu.insert("title", toml_edit::value(title));
        }
        items.fmt();
        if !items.is_empty() {
            for item in items.iter_mut() {
                item.decor_mut().set_prefix("\n    ");
            }
            items.set_trailing("\n");
            items.set_trailing_comma(true);
        }
        menu.insert("items", toml_edit::value(items));
        self.menus.insert(name, Item::Table(menu));
    }

    /// Returns the item `line` (of `file`) is, reading a submenu's lines from
    /// `reading`.
    ///
    /// It is none, with a note, for what vaht lacks.
    fn convert_item(
        &mut self,
        file: &Path,
        line: &MenuLine,
        reading: &mut Reading<'_>,
        report: &mut Report,
    ) -> Option<Value> {
        let label = line.label.clone().or_else(|| {
            // Fluxbox's own labels for its window menu's commands.
            let fluxbox = match line.tag.as_str() {
                "raise" => "Raise",
                "lower" => "Lower",
                "close" => "Close",
                "kill" => "Kill",
                "settitledialog" => "Set Window Title",
                "commanddialog" => "vaht Command",
                _ => return None,
            };
            Some(fluxbox.to_owned())
        });
        let item = |pairs: &[(&str, Value)]| {
            let mut item = InlineTable::new();
            if let Some(label) = &label {
                item.insert("label", Value::from(label.as_str()));
            }
            for (key, value) in pairs {
                item.insert(*key, value.clone());
            }
            Some(Value::InlineTable(item))
        };
        let command = |vaht: &str| item(&[("command", Value::from(vaht))]);
        let mut note = |reason, what: &str| {
            report.note(file, line.line, reason, what);
            None
        };
        match line.tag.as_str() {
            "exec" => {
                if let Some(command_line) = &line.command {
                    command(&format!("exec {command_line}"))
                } else {
                    note(Reason::Dropped, "an [exec] with no command")
                }
            }
            "submenu" => {
                let label = line.label.clone().unwrap_or_else(|| "Menu".to_owned());
                self.convert_submenu(label, line.command.clone(), reading, report)
            }
            "separator" => item(&[("separator", Value::from(true))]),
            "nop" => line.label.as_ref().and_then(|_| item(&[])),
            "workspaces" => item(&[("generate", Value::from("workspaces"))]),
            "reconfig" => command("reload"),
            // fluxland's [restart] reloads; one naming another window
            // manager to start is not converted.
            "restart" if line.command.is_none() => command("reload"),
            "exit" => command("exit"),
            "commanddialog" => command("command-dialog"),
            "settitledialog" => command("set-title-dialog"),
            "shade" | "stick" | "maximize" => item(&[("toggle", Value::from(line.tag.as_str()))]),
            "iconify" => item(&[("toggle", Value::from("minimize"))]),
            "raise" | "lower" | "close" | "kill" => command(&line.tag),
            "sendto" => item(&[("generate", Value::from("send-to-workspace"))]),
            "alpha" => item(&[("generate", Value::from("alpha"))]),
            "layer" => item(&[("generate", Value::from("layer"))]),
            // vaht lists its own styles, wherever the Fluxbox styles were.
            "stylesdir" | "stylesmenu" => note(
                Reason::Dropped,
                "the styles directory: vaht's styles list shows vaht's styles",
            )
            .or_else(|| item(&[("generate", Value::from("styles"))])),
            "encoding" | "endencoding" => {
                note(Reason::Dropped, "the encoding: menus.toml is UTF-8")
            }
            "config" => note(
                Reason::Dropped,
                "[config]: settings are changed in settings.toml",
            ),
            "extramenus" => note(
                Reason::Dropped,
                "[extramenus]: nothing in vaht adds menus to it",
            ),
            other => Self::command_item(other, line, label.as_deref(), report, file),
        }
    }

    /// Returns the item running the Fluxbox command `tag` with `line`'s
    /// argument, labeled `label` (the command's name when there is none).
    ///
    /// None, with a note, if vaht has no such command.
    fn command_item(
        tag: &str,
        line: &MenuLine,
        label: Option<&str>,
        report: &mut Report,
        file: &Path,
    ) -> Option<Value> {
        let text = format!("{tag} {}", line.command.as_deref().unwrap_or_default());
        match FluxboxCommand(&text).to_vaht() {
            Ok(translated) => {
                for (reason, detail) in translated.losses {
                    report.note(file, line.line, reason, detail);
                }
                let mut item = InlineTable::new();
                item.insert("label", Value::from(label.unwrap_or(tag)));
                item.insert("command", translated.value);
                Some(Value::InlineTable(item))
            }
            Err(untranslated) => {
                report.note(
                    file,
                    line.line,
                    untranslated.reason,
                    format!("the menu item [{tag}]: {}", untranslated.detail),
                );
                None
            }
        }
    }

    /// Returns the item opening the submenu labeled `label`, titled `title`
    /// (its label when not given), whose lines `reading` is at.
    ///
    /// None if nothing in it converted, as an empty submenu would only be in
    /// the way (each of its items was reported).
    fn convert_submenu(
        &mut self,
        label: String,
        title: Option<String>,
        reading: &mut Reading<'_>,
        report: &mut Report,
    ) -> Option<Value> {
        let name = self.name_for(&label);
        let title = title.or_else(|| Some(label.clone()));
        self.convert_menu(&name, title, reading, report);
        let is_empty = self
            .menus
            .get(&name)
            .and_then(|menu| menu.get("items"))
            .and_then(Item::as_array)
            .is_some_and(Array::is_empty);
        if is_empty {
            self.menus.remove(&name);
            return None;
        }
        let mut item = InlineTable::new();
        item.insert("label", Value::from(label));
        item.insert("submenu", Value::from(name));
        Some(Value::InlineTable(item))
    }

    /// Returns a menu name for a submenu labeled `label`: its words in
    /// lowercase joined by `-`, made unique.
    fn name_for(&self, label: &str) -> String {
        let base: String = label
            .split(|character: char| !character.is_alphanumeric())
            .filter(|word| !word.is_empty())
            .map(str::to_lowercase)
            .collect::<Vec<_>>()
            .join("-");
        let base = if base.is_empty() || ["root", "window", "workspace"].contains(&base.as_str()) {
            format!("{base}-menu").trim_start_matches('-').to_owned()
        } else {
            base
        };
        // Of one more names than are taken, one is free.
        (1..=self.names.len() + 1)
            .map(|number| {
                if number == 1 {
                    base.clone()
                } else {
                    format!("{base}-{number}")
                }
            })
            .find(|name| !self.names.contains(name))
            .expect("some numbered name is free")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A root menu as fluxbox-generate_menu writes one.
    const MENU: &str = "\
[begin] (Fluxbox-1.3.7)
[encoding] {UTF-8}
      [exec] (kitty) {kitty}
[submenu] (Misc)
      [exec] (xterm) {xterm} <~/icons/xterm.png>
[end]
[submenu] (Fluxbox menu)
      [config] (Configure)
      [workspaces] (Workspace List)
      [reconfig] (Reload config)
      [restart] (Restart)
      [separator]
      [exit] (Exit)
[end]
[endencoding]
[end]
";

    /// Converts `menu` and the default window menu.
    fn convert(menu: &str) -> (String, Report) {
        let mut report = Report::default();
        let mut files = MenuFiles::new();
        files.convert_root(Path::new("menu"), menu, &mut report);
        (files.document().to_string(), report)
    }

    #[test]
    fn a_menu_file_becomes_flat_named_menus() {
        let (menus, _) = convert(MENU);
        assert!(
            menus.contains("[menu.root]\ntitle = \"Fluxbox-1.3.7\""),
            "{menus}"
        );
        assert!(
            menus.contains("{ label = \"kitty\", command = \"exec kitty\" }"),
            "{menus}"
        );
        assert!(
            menus.contains(
                "{ label = \"xterm\", command = \"exec xterm\", icon = \"~/icons/xterm.png\" }"
            ),
            "{menus}"
        );
        assert!(
            menus.contains("{ label = \"Misc\", submenu = \"misc\" }"),
            "{menus}"
        );
        assert!(
            menus.contains("{ label = \"Fluxbox menu\", submenu = \"fluxbox-menu\" }"),
            "{menus}"
        );
        assert!(menus.contains("[menu.misc]\ntitle = \"Misc\""), "{menus}");
        assert!(
            menus.contains("{ label = \"Workspace List\", generate = \"workspaces\" }"),
            "{menus}"
        );
        assert!(menus.contains("{ label = \"Reload config\", command = \"reload\" }"));
        assert!(menus.contains("{ separator = true }"));
        assert!(
            !menus.contains("[menu.workspace]") && !menus.contains("[menu.window]"),
            "the menus not converted stay vaht's: {menus}"
        );
    }

    #[test]
    fn what_vaht_lacks_is_reported_at_its_line() {
        let (_, report) = convert(MENU);
        let notes: Vec<(usize, Reason)> = report
            .notes()
            .iter()
            .filter(|note| note.file == Path::new("menu"))
            .map(|note| (note.line, note.reason))
            .collect();
        assert_eq!(
            notes,
            [
                (2, Reason::Dropped),
                (8, Reason::Dropped),
                (15, Reason::Dropped),
            ],
            "encoding, config, endencoding ([restart] reloads)"
        );
    }

    #[test]
    fn the_window_menu_becomes_toggles_and_commands() {
        let mut report = Report::default();
        let mut files = MenuFiles::new();
        files.convert_window(
            Path::new("windowmenu"),
            "[begin]\n[shade]\n[iconify]\n[settitledialog]\n[sendto]\n[close]\n[end]\n",
            &mut report,
        );
        let menus = files.document().to_string();
        assert!(
            menus.contains("{ toggle = \"minimize\" }"),
            "[iconify] is minimize: {menus}"
        );
        assert!(
            menus.contains("{ generate = \"send-to-workspace\" }"),
            "{menus}"
        );
        assert!(
            menus.contains("{ label = \"Close\", command = \"close\" }"),
            "{menus}"
        );
        assert!(
            menus.contains("{ label = \"Set Window Title\", command = \"set-title-dialog\" }"),
            "{menus}"
        );
        assert!(report.notes().is_empty(), "{report}");
    }

    #[test]
    fn submenu_names_stay_unique() {
        let (menus, _) = convert(
            "[begin]\n[submenu] (Games)\n[exit] (Exit)\n[end]\n[submenu] (Games)\n[exit] (Exit)\n\
             [end]\n\
             [submenu] (Window)\n[exit] (Exit)\n[end]\n[submenu] (Empty)\n[config] (Configure)\n\
             [end]\n[end]\n",
        );
        assert!(menus.contains("submenu = \"games\""), "{menus}");
        assert!(menus.contains("submenu = \"games-2\""), "{menus}");
        assert!(menus.contains("submenu = \"window-menu\""), "{menus}");
        assert!(
            !menus.contains("Empty"),
            "an empty submenu is left out: {menus}"
        );
    }
}
