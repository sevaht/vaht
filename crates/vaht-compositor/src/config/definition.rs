//! A definition of what configuration files are to say, made with one request.

use std::collections::BTreeMap;

use serde_json::{Map, Value};
use vaht_ipc::{ConfigEdit, ConfigFile, ConfigPath, DefinitionExtent};

use super::key_comparison::{self, value_at};
use super::schema_node::SchemaNode;
use super::{ConfigSource, InPlaceChanges, schema};

/// What each file named is to say, in its own shape.
pub(crate) type Definition = BTreeMap<ConfigFile, Map<String, Value>>;

impl InPlaceChanges {
    /// Returns these with what makes the files say what `definition` does after
    /// them.
    ///
    /// With `extent` whole, each file it names says nothing else.
    ///
    /// # Errors
    ///
    /// Returns what is wrong, and in which file.
    pub(crate) fn with_definition(
        &self,
        source: &ConfigSource,
        definition: Definition,
        extent: DefinitionExtent,
    ) -> Result<Self, String> {
        definition
            .into_iter()
            .try_fold(self.clone(), |changes, (file, wanted)| {
                let current = changes.table_in_effect(source, file)?;
                edits(file, &current, wanted, extent)
                    .and_then(|edits| changes.with_edits(source, file, &edits))
                    .map_err(|message| format!("{}: {message}", file.file_name()))
            })
    }
}

/// Returns the edits that make `file`, which says `current`, say `wanted`.
fn edits(
    file: ConfigFile,
    current: &toml::Table,
    mut wanted: Map<String, Value>,
    extent: DefinitionExtent,
) -> Result<Vec<ConfigEdit>, String> {
    let schema = SchemaNode::of(schema::schema_of(file));
    let mut defaults = Vec::new();
    take_nulls(&mut wanted, &mut Vec::new(), &mut defaults);
    let toml::Value::Table(wanted) = schema::toml_from_json(&Value::Object(wanted))? else {
        return Err("a definition is a table of keys".to_owned());
    };
    let unset = defaults
        .into_iter()
        .filter(|path| value_at(current, path).is_some())
        .map(|path| ConfigEdit::Unset { path });
    Ok(unset
        .chain(key_comparison::edits_to(current, &wanted, schema, extent))
        .collect())
}

/// Takes the keys that are `null` out of `table`, which is at `path`, adding
/// where each was to `taken`.
fn take_nulls(table: &mut Map<String, Value>, path: &mut Vec<String>, taken: &mut Vec<ConfigPath>) {
    table.retain(|key, value| {
        path.push(key.clone());
        // A table that said only nulls says nothing.
        let says_something = if let Value::Object(inner) = value {
            let was_empty = inner.is_empty();
            take_nulls(inner, path, taken);
            was_empty || !inner.is_empty()
        } else {
            if value.is_null() {
                taken.extend(ConfigPath::from_parts(path.clone()));
            }
            !value.is_null()
        };
        path.pop();
        says_something
    });
}

#[cfg(test)]
mod tests {
    use rstest::rstest;
    use serde_json::json;

    use super::*;

    /// Returns the definition `value` is.
    fn definition(value: Value) -> Definition {
        serde_json::from_value(value).expect("the test's definition names files")
    }

    #[rstest]
    #[case::a_part_leaves_the_rest(
        json!({ "settings": { "blur": { "passes": 3 } } }),
        DefinitionExtent::Part,
        "[focus]\nmodel = \"sloppy\"\n[blur]\npasses = 3\n"
    )]
    #[case::a_null_goes_back_to_the_default(
        json!({ "settings": { "focus": { "model": null } } }),
        DefinitionExtent::Part,
        "[focus]\n[blur]\npasses = 5\n"
    )]
    #[case::a_null_for_what_is_not_said_changes_nothing(
        json!({ "settings": { "menus": { "icons": null } } }),
        DefinitionExtent::Part,
        "[focus]\nmodel = \"sloppy\"\n[blur]\npasses = 5\n"
    )]
    #[case::a_whole_file_says_nothing_else(
        json!({ "settings": { "blur": { "passes": 3 } } }),
        DefinitionExtent::Whole,
        "[blur]\npasses = 3\n"
    )]
    fn a_definition_makes_a_file_say_what_it_does(
        #[case] wanted: Value,
        #[case] extent: DefinitionExtent,
        #[case] expected: &str,
    ) {
        let directory =
            tempfile::tempdir().expect("the system's temporary directory takes new directories");
        std::fs::write(
            directory.path().join("settings.toml"),
            "[focus]\nmodel = \"sloppy\"\n[blur]\npasses = 5\n",
        )
        .expect("a test's temporary directory takes files");
        let source = ConfigSource::new(directory.path().to_path_buf());
        let changed = InPlaceChanges::default()
            .with_definition(&source, definition(wanted), extent)
            .expect("the test's definition suits the files");
        let table = changed
            .table(&source, ConfigFile::Settings)
            .expect("the test's file is well-formed");
        let expected: toml::Table =
            toml::from_str(expected).expect("the test's TOML is well-formed");
        assert_eq!(table, expected);
    }

    #[test]
    fn what_every_file_says_given_back_whole_changes_nothing() {
        let directory =
            tempfile::tempdir().expect("the system's temporary directory takes new directories");
        let source = ConfigSource::new(directory.path().to_path_buf());
        let unchanged = InPlaceChanges::default();
        let said = ConfigFile::ALL
            .into_iter()
            .map(|file| {
                let table = unchanged
                    .table(&source, file)
                    .expect("the built-in files are well-formed");
                let Value::Object(said) = schema::json_from_toml(&toml::Value::Table(table)) else {
                    panic!("a file is a table");
                };
                (file, said)
            })
            .collect();
        let changed = unchanged
            .with_definition(&source, said, DefinitionExtent::Whole)
            .expect("what the files say suits them");
        for file in ConfigFile::ALL {
            assert!(!changed.has_unsaved(file), "{file:?}");
        }
    }

    #[test]
    fn a_definition_that_cannot_be_made_names_its_file() {
        let directory =
            tempfile::tempdir().expect("the system's temporary directory takes new directories");
        let source = ConfigSource::new(directory.path().to_path_buf());
        let error = InPlaceChanges::default()
            .with_definition(
                &source,
                definition(json!({ "rules": { "rule": [{ "match": {}, "nope": true }] } })),
                DefinitionExtent::Part,
            )
            .expect_err("vaht applies no such rule");
        assert!(
            error.starts_with("rules.toml: ") && error.contains("nope"),
            "{error}"
        );
    }
}
