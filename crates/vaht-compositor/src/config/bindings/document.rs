//! `bindings.toml` as a document to change: what [`BindingsDocument`] binds
//! can be listed, edited and read, keeping the file's comments and layout.

use toml_edit::{DocumentMut, Item, TableLike};
use vaht_ipc::{Binding, BindingEdit, BindingList, BindingTable, MouseContext};

use super::Bindings;
use crate::config::Config;

/// A bindings file's text, parsed to be changed.
#[derive(Debug, Clone)]
pub(super) struct BindingsDocument(DocumentMut);

impl BindingsDocument {
    /// Parses `text`.
    pub(super) fn parse(text: &str) -> Result<Self, String> {
        text.parse()
            .map(Self)
            .map_err(|error: toml_edit::TomlError| error.message().to_owned())
    }

    /// Returns the document, to be written out.
    pub(super) const fn document(&self) -> &DocumentMut {
        &self.0
    }

    /// Returns what the document binds, if vaht can run all of it.
    pub(super) fn bindings(&self) -> Result<Bindings, String> {
        toml::from_str(&self.0.to_string()).map_err(|error| error.message().to_owned())
    }

    /// Returns the document's values, without its comments and layout.
    pub(super) fn values(&self) -> Result<toml::Table, String> {
        self.0
            .to_string()
            .parse()
            .map_err(|error: toml::de::Error| error.message().to_owned())
    }

    /// Returns every table: `[keys]`, the key modes by name, each mouse
    /// context, then `[switches]`, with its bindings in the file's order.
    pub(super) fn tables(&self) -> Result<Vec<BindingList>, String> {
        let values = self.values()?;
        let mut modes: Vec<String> = self
            .table(&["key_modes"])
            .into_iter()
            .flat_map(|modes| modes.iter().map(|(mode, _)| mode.to_owned()))
            .collect();
        modes.sort();
        std::iter::once(BindingTable::Keys)
            .chain(modes.into_iter().map(BindingTable::KeyMode))
            .chain(MouseContext::ALL.map(BindingTable::Mouse))
            .chain([BindingTable::Switches])
            .map(|table| self.list(table, &values))
            .collect()
    }

    /// Makes `edit`.
    pub(super) fn apply(&mut self, edit: &BindingEdit) -> Result<(), String> {
        match edit {
            BindingEdit::Set {
                table,
                trigger,
                command,
            } => self.set(table, trigger, command),
            BindingEdit::Remove { table, trigger } => self
                .table_mut(&table.path())
                .and_then(|bindings| bindings.remove(trigger))
                .map(drop)
                .ok_or_else(|| Self::not_bound(table, trigger)),
            BindingEdit::Rename {
                table: BindingTable::Switches,
                ..
            } => Err("a switch cannot be another: remove its command".to_owned()),
            BindingEdit::Rename { table, from, to } => {
                let bindings = self
                    .headed_table_mut(&table.path())
                    .ok_or_else(|| Self::not_bound(table, from))?;
                Self::rename_key(bindings, from, to).map_err(|problem| match problem {
                    RenameProblem::Missing => Self::not_bound(table, from),
                    RenameProblem::Taken => format!("`{to}` is bound already in [{table}]"),
                })
            }
            BindingEdit::AddMode { mode } => self.add_mode(mode),
            BindingEdit::RestoreBuiltIn {} => {
                let [file, ..] = Config::FILES;
                *self = Self::parse(file.defaults)?;
                Ok(())
            }
            BindingEdit::RemoveMode { mode } => self
                .table_mut(&["key_modes"])
                .and_then(|modes| modes.remove(mode))
                .map(drop)
                .ok_or_else(|| Self::no_mode(mode)),
            BindingEdit::RenameMode { from, to } => {
                let modes = self
                    .headed_table_mut(&["key_modes"])
                    .ok_or_else(|| Self::no_mode(from))?;
                Self::rename_key(modes, from, to).map_err(|problem| match problem {
                    RenameProblem::Missing => Self::no_mode(from),
                    RenameProblem::Taken => format!("there is a key mode `{to}` already"),
                })
            }
        }
    }

    /// Returns the table at `path`, if the document has it.
    fn table(&self, path: &[&str]) -> Option<&dyn TableLike> {
        let mut table: &dyn TableLike = self.0.as_table();
        for part in path {
            table = table.get(part)?.as_table_like()?;
        }
        Some(table)
    }

    /// Returns the table at `path` to change, if the document has it.
    fn table_mut(&mut self, path: &[&str]) -> Option<&mut dyn TableLike> {
        let mut table: &mut dyn TableLike = self.0.as_table_mut();
        for part in path {
            table = table.get_mut(part)?.as_table_like_mut()?;
        }
        Some(table)
    }

    /// Returns the table at `path` to reorder, if it is written under a
    /// heading of its own rather than inline.
    fn headed_table_mut(&mut self, path: &[&str]) -> Option<&mut toml_edit::Table> {
        let mut table = self.0.as_table_mut();
        for part in path {
            table = table.get_mut(part)?.as_table_mut()?;
        }
        Some(table)
    }

    /// Returns the bindings of `table`, whose values are in `values`.
    fn list(&self, table: BindingTable, values: &toml::Table) -> Result<BindingList, String> {
        let path = table.path();
        let found = path
            .iter()
            .try_fold(values, |values, part| values.get(*part)?.as_table());
        let bindings = self
            .table(&path)
            .into_iter()
            .flat_map(|bindings| bindings.iter())
            .filter_map(|(trigger, _)| Some((trigger, found?.get(trigger)?)))
            .map(|(trigger, command)| {
                Ok(Binding {
                    trigger: trigger.to_owned(),
                    command: serde_json::to_value(command).map_err(|error| error.to_string())?,
                })
            })
            .collect::<Result<_, String>>()?;
        Ok(BindingList { table, bindings })
    }

    /// Binds `trigger` in `table` to `command`, making the table if need be.
    fn set(
        &mut self,
        table: &BindingTable,
        trigger: &str,
        command: &serde_json::Value,
    ) -> Result<(), String> {
        let mut value: toml_edit::Value = toml::Value::try_from(command)
            .map_err(|error| format!("`{trigger}`: not a command: {error}"))?
            .to_string()
            .parse()
            .map_err(|error: toml_edit::TomlError| error.message().to_owned())?;
        if let BindingTable::KeyMode(mode) = table
            && self.table(&table.path()).is_none()
        {
            return Err(Self::no_mode(mode));
        }
        let mut found: &mut dyn TableLike = self.0.as_table_mut();
        for part in table.path() {
            found = found
                .entry(part)
                .or_insert_with(|| {
                    let mut new = toml_edit::Table::new();
                    // Headed only once it holds a value itself.
                    new.set_implicit(true);
                    Item::Table(new)
                })
                .as_table_like_mut()
                .ok_or_else(|| format!("[{table}] is not a table"))?;
        }
        // The comment beside the value replaced stays.
        if let Some(replaced) = found.get(trigger).and_then(Item::as_value) {
            *value.decor_mut() = replaced.decor().clone();
        }
        found.insert(trigger, Item::Value(value));
        Ok(())
    }

    /// Adds the key mode `mode`, with no bindings.
    fn add_mode(&mut self, mode: &str) -> Result<(), String> {
        if mode.is_empty() {
            return Err("a key mode needs a name".to_owned());
        }
        let modes = self
            .0
            .entry("key_modes")
            .or_insert_with(|| {
                let mut new = toml_edit::Table::new();
                new.set_implicit(true);
                Item::Table(new)
            })
            .as_table_mut()
            .ok_or_else(|| "key_modes is not a table".to_owned())?;
        if modes.contains_key(mode) {
            return Err(format!("there is a key mode `{mode}` already"));
        }
        modes.insert(mode, Item::Table(toml_edit::Table::new()));
        Ok(())
    }

    /// Names the entry `from` of `table` `to`, where it is.
    fn rename_key(table: &mut toml_edit::Table, from: &str, to: &str) -> Result<(), RenameProblem> {
        if !table.contains_key(from) {
            return Err(RenameProblem::Missing);
        }
        if from != to && table.contains_key(to) {
            return Err(RenameProblem::Taken);
        }
        let names: Vec<String> = table.iter().map(|(name, _)| name.to_owned()).collect();
        // A table keeps the order its entries went in, so all go in again.
        for name in names {
            let Some((key, item)) = table.remove_entry(&name) else {
                continue;
            };
            let key = if name == from {
                toml_edit::Key::new(to).with_leaf_decor(key.leaf_decor().clone())
            } else {
                key
            };
            table.insert_formatted(&key, item);
        }
        Ok(())
    }

    /// Returns what to say of a `trigger` that `table` does not bind.
    fn not_bound(table: &BindingTable, trigger: &str) -> String {
        format!("`{trigger}` is not bound in [{table}]")
    }

    /// Returns what to say of a key mode there is none of.
    fn no_mode(mode: &str) -> String {
        format!("there is no key mode `{mode}`")
    }
}

/// Why an entry cannot be renamed.
#[derive(Debug, Clone, Copy)]
enum RenameProblem {
    /// There is no such entry.
    Missing,
    /// The new name is in use.
    Taken,
}

#[cfg(test)]
mod tests {
    use rstest::rstest;
    use serde_json::json;

    use super::*;

    /// A small file with comments.
    const FILE: &str = "# Mine.\n[keys]\n\"Super+T\" = \"exec kitty\" # terminal\n\
                        \"Super+Q\" = \"close\"\n\n# Moving.\n[key_modes.moving]\n\
                        \"Left\" = \"move -10 0\"\n\n[mouse.desktop]\n\"Right\" = \"root-menu\"\n";

    /// Returns [`FILE`] with `edits` made.
    fn edited(edits: &[BindingEdit]) -> Result<String, String> {
        let mut document = BindingsDocument::parse(FILE).expect("TOML");
        for edit in edits {
            document.apply(edit)?;
        }
        Ok(document.document().to_string())
    }

    fn set(table: &str, trigger: &str, command: serde_json::Value) -> BindingEdit {
        BindingEdit::Set {
            table: table.parse().expect("a table"),
            trigger: trigger.to_owned(),
            command,
        }
    }

    #[test]
    fn a_new_command_keeps_the_comment_beside_the_old_one() {
        let written = edited(&[set("keys", "Super+T", json!("exec foot"))]).expect("edited");
        assert_eq!(written, FILE.replace("exec kitty", "exec foot"));
    }

    #[test]
    fn a_renamed_trigger_stays_where_it_was() {
        let written = edited(&[BindingEdit::Rename {
            table: BindingTable::Keys,
            from: "Super+T".to_owned(),
            to: "Super+Return".to_owned(),
        }])
        .expect("edited");
        assert_eq!(written, FILE.replace("Super+T", "Super+Return"));
    }

    #[test]
    fn a_context_and_a_mode_are_made_when_first_needed() {
        let written = edited(&[
            set("mouse.titlebar", "Double+Left", json!("maximize")),
            BindingEdit::AddMode {
                mode: "resizing".to_owned(),
            },
            set(
                "key_modes.resizing",
                "a",
                json!({ "repeat": "close", "rate": 20 }),
            ),
        ])
        .expect("edited");
        assert!(written.starts_with("# Mine.\n"), "{written}");
        assert!(
            written.contains("[mouse.titlebar]\n\"Double+Left\" = \"maximize\"\n"),
            "{written}"
        );
        assert!(
            written.contains("[key_modes.resizing]\na = { rate = 20, repeat = \"close\" }\n"),
            "{written}"
        );
    }

    #[test]
    fn a_switch_is_bound_in_a_table_of_its_own() {
        let written =
            edited(&[set("switches", "lid-close", json!("exec swaylock"))]).expect("edited");
        assert!(
            written.ends_with("[switches]\nlid-close = \"exec swaylock\"\n"),
            "{written}"
        );
        let document = BindingsDocument::parse(&written).expect("TOML");
        assert!(document.bindings().is_ok());
    }

    #[test]
    fn tables_list_every_context_and_the_modes_in_the_files_order() {
        let tables = BindingsDocument::parse(FILE)
            .expect("TOML")
            .tables()
            .expect("listed");
        assert_eq!(tables.len(), 3 + MouseContext::ALL.len());
        let triggers: Vec<&str> = tables[0]
            .bindings
            .iter()
            .map(|binding| binding.trigger.as_str())
            .collect();
        assert_eq!(triggers, ["Super+T", "Super+Q"]);
        assert_eq!(tables[1].table, BindingTable::KeyMode("moving".to_owned()));
        assert_eq!(tables[1].bindings[0].command, json!("move -10 0"));
    }

    #[rstest]
    #[case::unbound(
        BindingEdit::Remove { table: BindingTable::Keys, trigger: "Super+Z".to_owned() },
        "not bound"
    )]
    #[case::taken(
        BindingEdit::Rename {
            table: BindingTable::Keys,
            from: "Super+T".to_owned(),
            to: "Super+Q".to_owned(),
        },
        "bound already"
    )]
    #[case::a_switch_renamed(
        BindingEdit::Rename {
            table: BindingTable::Switches,
            from: "lid-close".to_owned(),
            to: "lid-open".to_owned(),
        },
        "cannot be another"
    )]
    #[case::no_such_mode(set("key_modes.none", "a", json!("close")), "no key mode")]
    #[case::mode_twice(BindingEdit::AddMode { mode: "moving".to_owned() }, "already")]
    fn an_edit_that_cannot_be_made_says_why(#[case] edit: BindingEdit, #[case] expected: &str) {
        let error = edited(&[edit]).expect_err(expected);
        assert!(error.contains(expected), "{error}");
    }
}
