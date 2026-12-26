//! Comparing what a configuration file says with what it is to say, by its keys.
//!
//! A group of keys is compared key by key, and anything else as one value: a
//! list, or a command written as a table, changes whole.

use vaht_ipc::{ConfigChange, ConfigEdit, ConfigFile, ConfigPath, DefinitionExtent};

use super::key_edits::in_order;
use super::schema;
use super::schema_node::SchemaNode;

/// Returns the value `table` has at `path`, if it has one.
pub(super) fn value_at<'table>(
    table: &'table toml::Table,
    path: &ConfigPath,
) -> Option<&'table toml::Value> {
    let (last, parents) = path.split_last();
    parents
        .iter()
        .try_fold(table, |table, part| table.get(part)?.as_table())?
        .get(last)
}

/// Returns the edits that make a file saying `current` say `definition`.
///
/// They set each value that differs. A group of keys is gone into, so only what
/// the definition names in it changes; with `extent` whole, what it does not name
/// is taken out too.
pub(crate) fn edits_to(
    current: &toml::Table,
    definition: &toml::Table,
    schema: SchemaNode<'_>,
    extent: DefinitionExtent,
) -> Vec<ConfigEdit> {
    let mut collector = EditCollector {
        extent,
        path: Vec::new(),
        edits: Vec::new(),
    };
    collector.group(current, definition, Some(schema));
    collector.edits
}

/// Collects the edits [`edits_to`] returns, a group of keys at a time.
struct EditCollector {
    /// How much of the file the definition says.
    extent: DefinitionExtent,
    /// The group being gone through.
    path: Vec<String>,
    /// The edits so far.
    edits: Vec<ConfigEdit>,
}

impl EditCollector {
    /// Adds the edits of the group at the path, which `node` describes.
    fn group(
        &mut self,
        current: &toml::Table,
        definition: &toml::Table,
        node: Option<SchemaNode<'_>>,
    ) {
        if self.extent == DefinitionExtent::Whole {
            for key in current.keys().filter(|key| !definition.contains_key(*key)) {
                self.edit(key, |path| ConfigEdit::Unset { path });
            }
        }
        for (key, wanted) in in_order(definition, node) {
            let now = current.get(key);
            if now == Some(wanted) {
                continue;
            }
            let node = node.and_then(|node| node.key(key));
            match wanted {
                // An empty one is set as it is: a key mode with no bindings.
                toml::Value::Table(wanted)
                    if node.is_some_and(SchemaNode::is_group)
                        && (now.is_some() || !wanted.is_empty()) =>
                {
                    let empty = toml::Table::new();
                    let now = now.and_then(toml::Value::as_table).unwrap_or(&empty);
                    self.path.push(key.clone());
                    self.group(now, wanted, node);
                    self.path.pop();
                }
                toml::Value::Table(_)
                | toml::Value::Array(_)
                | toml::Value::String(_)
                | toml::Value::Integer(_)
                | toml::Value::Float(_)
                | toml::Value::Boolean(_)
                | toml::Value::Datetime(_) => {
                    let value = schema::json_from_toml(wanted);
                    self.edit(key, |path| ConfigEdit::Set { path, value });
                }
            }
        }
    }

    /// Adds the edit `edit` makes of the path of `key` in the group.
    fn edit(&mut self, key: &str, edit: impl FnOnce(ConfigPath) -> ConfigEdit) {
        let mut path = self.path.clone();
        path.push(key.to_owned());
        // A key TOML allows and vaht does not (an empty one) is in no file it
        // reads.
        self.edits.extend(ConfigPath::from_parts(path).map(edit));
    }
}

/// Returns each key `file` says something else of in `after` than in `before`.
pub(crate) fn changes(
    file: ConfigFile,
    before: &toml::Table,
    after: &toml::Table,
) -> Vec<ConfigChange> {
    let schema = SchemaNode::of(schema::schema_of(file));
    let said = |path: &ConfigPath| value_at(before, path).map(schema::json_from_toml);
    edits_to(before, after, schema, DefinitionExtent::Whole)
        .into_iter()
        .map(|edit| match edit {
            ConfigEdit::Set { path, value } => ConfigChange {
                file,
                before: said(&path),
                after: Some(value),
                path,
            },
            ConfigEdit::Unset { path } => ConfigChange {
                file,
                before: said(&path),
                after: None,
                path,
            },
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use rstest::rstest;
    use toml_edit::DocumentMut;

    use super::*;
    use crate::config::key_edits;

    #[rstest]
    #[case::a_part_changes_what_it_names(
        DefinitionExtent::Part,
        "[focus]\nmodel = \"click\"\nauto_raise = true\n[blur]\npasses = 5\n"
    )]
    #[case::a_whole_takes_out_the_rest(DefinitionExtent::Whole, "[focus]\nmodel = \"click\"\n")]
    fn a_definition_is_reached_by_edits(#[case] extent: DefinitionExtent, #[case] expected: &str) {
        let table = |text: &str| -> toml::Table {
            toml::from_str(text).expect("the test's TOML is well-formed")
        };
        let schema = SchemaNode::of(schema::schema_of(ConfigFile::Settings));
        let text = "[focus]\nmodel = \"sloppy\"\nauto_raise = true\n[blur]\npasses = 5\n";
        let definition = table("[focus]\nmodel = \"click\"\n");
        let mut document: DocumentMut = text.parse().expect("the test's TOML is well-formed");
        for edit in edits_to(&table(text), &definition, schema, extent) {
            key_edits::apply(&mut document, schema, &edit).expect("the edits suit the document");
        }
        let reached = table(&document.to_string());
        assert_eq!(reached, table(expected));
        assert_eq!(
            edits_to(&reached, &definition, schema, extent),
            [],
            "nothing is left to change"
        );
    }
}
