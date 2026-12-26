//! Changing a configuration file by its keys, whichever file it is.
//!
//! [`apply`] makes one [`ConfigEdit`] in a file's document, keeping the
//! comments and layout of all it does not change: a value that stays is not
//! written again, one changed keeps the comment beside it, and an element of a
//! list that is still in it keeps how it was written. `key_comparison` goes the
//! other way: it finds the edits that lead from one file to another.

use toml_edit::{Array, ArrayOfTables, DocumentMut, InlineTable, Item, Table, TableLike, Value};
use vaht_ipc::{ConfigEdit, ConfigPath};

use super::headed_list;
use super::schema;
use super::schema_node::SchemaNode;

/// What each element of a list written a line each is indented by.
const INDENT: &str = "    ";

/// Makes `edit` in `document`, a file `schema` describes.
///
/// # Errors
///
/// Returns why it cannot be made.
pub(super) fn apply(
    document: &mut DocumentMut,
    schema: SchemaNode<'_>,
    edit: &ConfigEdit,
) -> Result<(), String> {
    match edit {
        ConfigEdit::Set { path, value } => set(
            document,
            schema,
            path,
            &schema::toml_from_json(value).map_err(|error| format!("{path}: {error}"))?,
        ),
        ConfigEdit::Unset { path } => {
            unset(document, path);
            Ok(())
        }
    }
}

/// Makes `edit` in `table`, a table under a heading, which `node` describes.
///
/// # Errors
///
/// Returns why it cannot be made.
pub(super) fn apply_within(
    table: &mut Table,
    node: Option<SchemaNode<'_>>,
    edit: &ConfigEdit,
) -> Result<(), String> {
    match edit {
        ConfigEdit::Set { path, value } => {
            let value =
                schema::toml_from_json(value).map_err(|error| format!("{path}: {error}"))?;
            set_within(table, node, path, &value)
        }
        ConfigEdit::Unset { path } => {
            unset(table, path);
            Ok(())
        }
    }
}

/// Takes `path` out of `table`, if it is there.
pub(super) fn unset(table: &mut Table, path: &ConfigPath) {
    let (last, parents) = path.split_last();
    let mut table: Option<&mut dyn TableLike> = Some(table);
    for part in parents {
        table = table.and_then(|table| table.get_mut(part)?.as_table_like_mut());
    }
    if let Some(table) = table {
        table.remove(last);
    }
}

/// Makes `document` say `value` at `path`, making the tables on the way.
fn set(
    document: &mut DocumentMut,
    schema: SchemaNode<'_>,
    path: &ConfigPath,
    value: &toml::Value,
) -> Result<(), String> {
    let (last, parents) = path.split_last();
    if let ([], toml::Value::Array(elements)) = (parents, value)
        && let Some(tables) = headed_list::tables_of(elements)
    {
        return put_headed_list(document, schema.key(last), last, &tables);
    }
    let is_new = parents.is_empty() && !document.contains_key(last);
    set_within(document.as_table_mut(), Some(schema), path, value)?;
    if is_new && document.get(last).is_some_and(Item::is_value) {
        set_first(document, last);
    }
    Ok(())
}

/// Makes `table`, which `node` describes, say `value` at `path`, making the
/// tables on the way.
fn set_within(
    table: &mut Table,
    mut node: Option<SchemaNode<'_>>,
    path: &ConfigPath,
    value: &toml::Value,
) -> Result<(), String> {
    let (last, parents) = path.split_last();
    let mut is_inline = false;
    let mut table: &mut dyn TableLike = table;
    for part in parents {
        node = node.and_then(|node| node.key(part));
        if !table.contains_key(part) {
            table.insert(part, new_table(is_inline));
        }
        let item = table
            .get_mut(part)
            .ok_or_else(|| format!("{path}: `{part}` cannot be made"))?;
        is_inline |= item.is_inline_table();
        table = item
            .as_table_like_mut()
            .ok_or_else(|| format!("{path}: `{part}` is not a table"))?;
    }
    let node = node.and_then(|node| node.key(last));
    put(table, node, last, value, is_inline);
    Ok(())
}

/// Sets the top-level key `name`, just added, apart from the tables under it.
///
/// A key is written above every table, so the file's opening comment, which
/// belongs to the first of them, is moved onto the key to stay first.
pub(super) fn set_first(document: &mut DocumentMut, name: &str) {
    let first = document
        .iter_mut()
        .filter_map(|(_, item)| match item {
            Item::Table(table) => Some(table),
            Item::ArrayOfTables(tables) => tables.iter_mut().next(),
            Item::None | Item::Value(_) => None,
        })
        .min_by_key(|table| table.position().unwrap_or(isize::MAX));
    let Some(table) = first else {
        return;
    };
    let above = headed_list::above(table);
    if above.trim_start().starts_with('#') {
        table.decor_mut().set_prefix("\n");
        if let Some(mut key) = document.key_mut(name) {
            key.leaf_decor_mut().set_prefix(above);
        }
    } else if above.is_empty() {
        table.decor_mut().set_prefix("\n");
    }
}

/// Returns an empty table, to be written inline or under a heading.
fn new_table(is_inline: bool) -> Item {
    if is_inline {
        Item::Value(Value::InlineTable(InlineTable::new()))
    } else {
        let mut table = Table::new();
        // Headed only once it holds a value itself.
        table.set_implicit(true);
        Item::Table(table)
    }
}

/// Makes `table` say `value` at `key`, which `node` describes.
///
/// `is_inline` says that `table` is written inline, so nothing in it has a
/// heading.
fn put(
    table: &mut dyn TableLike,
    node: Option<SchemaNode<'_>>,
    key: &str,
    value: &toml::Value,
    is_inline: bool,
) {
    if table.get(key).and_then(value_of_item).as_ref() == Some(value) {
        return;
    }
    // Without a schema that says so, a table under a heading stays under it.
    let is_group =
        node.is_some_and(SchemaNode::is_group) || table.get(key).is_some_and(Item::is_table);
    if let toml::Value::Table(new) = value
        && is_group
    {
        if !table.get(key).is_some_and(Item::is_table_like) {
            let mut empty = new_table(is_inline);
            if let Some(empty) = empty.as_table_mut() {
                empty.set_implicit(false);
            }
            table.insert(key, empty);
        }
        if let Some(item) = table.get_mut(key) {
            let is_inline = is_inline || item.is_inline_table();
            if let Some(inner) = item.as_table_like_mut() {
                put_all(inner, node, new, is_inline);
            }
        }
        return;
    }
    let old = table.get(key).and_then(Item::as_value);
    let tables = value
        .as_array()
        .filter(|new| headed_list::tables_of(new).is_some());
    let mut written = if let Some(new) = tables {
        let old = old.and_then(Value::as_array).map(elements);
        let element = node.and_then(SchemaNode::element);
        Value::Array(lines(new, old.unwrap_or_default(), element))
    } else {
        written(value, node)
    };
    if let Some(old) = old {
        *written.decor_mut() = old.decor().clone();
    }
    table.insert(key, Item::Value(written));
}

/// Makes `table` say `new` and nothing else.
///
/// A key whose value stays keeps its layout, and one changed keeps the comment
/// beside it.
pub(super) fn put_all(
    table: &mut dyn TableLike,
    node: Option<SchemaNode<'_>>,
    new: &toml::Table,
    is_inline: bool,
) {
    let gone: Vec<String> = table
        .iter()
        .map(|(key, _)| key.to_owned())
        .filter(|key| !new.contains_key(key))
        .collect();
    for key in gone {
        table.remove(&key);
    }
    for (key, value) in in_order(new, node) {
        put(
            table,
            node.and_then(|node| node.key(key)),
            key,
            value,
            is_inline,
        );
    }
}

/// Makes the list `key` of `document`, each element under a `[[key]]` heading,
/// say `new`.
///
/// An element that was in it keeps its comments; where as many are listed as
/// were, a changed one takes the place, and the comments, of the one there.
fn put_headed_list(
    document: &mut DocumentMut,
    node: Option<SchemaNode<'_>>,
    key: &str,
    new: &[&toml::Table],
) -> Result<(), String> {
    // A list written as one value has no headings to keep.
    if document.get(key).is_some_and(Item::is_value) {
        document.remove(key);
    }
    let (tables, header) = headed_list::take(document, key)?;
    let is_as_long = tables.len() == new.len();
    let mut old: Vec<Option<Table>> = tables.into_iter().map(Some).collect();
    let mut kept: Vec<Option<Table>> = new
        .iter()
        .map(|wanted| {
            old.iter_mut()
                .find(|table| {
                    table
                        .as_ref()
                        .is_some_and(|table| value_of_table(table).as_ref() == Some(wanted))
                })
                .and_then(Option::take)
        })
        .collect();
    let element = node.and_then(SchemaNode::element);
    let tables = kept
        .iter_mut()
        .zip(new)
        .enumerate()
        .map(|(at, (kept, wanted))| {
            kept.take().unwrap_or_else(|| {
                let mut table = is_as_long
                    .then(|| old.get_mut(at).and_then(Option::take))
                    .flatten()
                    .unwrap_or_default();
                put_all(&mut table, element, wanted, true);
                table
            })
        })
        .collect();
    headed_list::put(document, key, tables, &header);
    Ok(())
}

/// An element of a list in the file: what it says, and how it is written.
pub(super) struct Element {
    /// What it says.
    value: toml::Value,
    /// The element as written, with what is written beside it.
    written: Value,
}

/// Returns the elements of `array` with the values they are.
pub(super) fn elements(array: &Array) -> Vec<Element> {
    array
        .iter()
        .filter_map(|written| {
            Some(Element {
                value: value_of(written)?,
                written: written.clone(),
            })
        })
        .collect()
}

impl Element {
    /// Returns whether it says `value`.
    pub(super) fn says(&self, value: &toml::Value) -> bool {
        self.value == *value
    }
}

/// Returns `new`, whose elements `node` describes, as a list written a line
/// each.
///
/// An element of `old` that is among them is kept as it was written.
pub(super) fn lines(
    new: &[toml::Value],
    mut old: Vec<Element>,
    node: Option<SchemaNode<'_>>,
) -> Array {
    let mut array = Array::new();
    for value in new {
        let mut element = match old.iter().position(|element| element.says(value)) {
            Some(at) => old.remove(at).written,
            None => written(value, node),
        };
        let has_line = element
            .decor()
            .prefix()
            .and_then(|prefix| prefix.as_str())
            .is_some_and(|prefix| prefix.contains('\n'));
        if !has_line {
            element.decor_mut().set_prefix(format!("\n{INDENT}"));
        }
        array.push_formatted(element);
    }
    if !new.is_empty() {
        array.set_trailing("\n");
        array.set_trailing_comma(true);
    }
    array
}

/// Returns `value`, which `node` describes, written inline.
fn written(value: &toml::Value, node: Option<SchemaNode<'_>>) -> Value {
    match value {
        toml::Value::String(text) => Value::from(text.as_str()),
        toml::Value::Integer(number) => Value::from(*number),
        toml::Value::Float(number) => Value::from(*number),
        toml::Value::Boolean(flag) => Value::from(*flag),
        toml::Value::Datetime(when) => Value::from(when.to_string()),
        toml::Value::Array(values) => {
            let element = node.and_then(SchemaNode::element);
            Value::Array(values.iter().map(|value| written(value, element)).collect())
        }
        toml::Value::Table(table) => {
            let mut inline = InlineTable::new();
            for (key, value) in in_order(table, node) {
                inline.insert(key, written(value, node.and_then(|node| node.key(key))));
            }
            Value::InlineTable(inline)
        }
    }
}

/// Returns the entries of `table` in the order its schema `node` names them,
/// any others after.
pub(super) fn in_order<'table>(
    table: &'table toml::Table,
    node: Option<SchemaNode<'_>>,
) -> Vec<(&'table String, &'table toml::Value)> {
    let mut entries: Vec<_> = table.iter().collect();
    if let Some(node) = node {
        // A stable sort: keys the schema does not name stay as they are.
        entries.sort_by_key(|(key, _)| node.place_of(key));
    }
    entries
}

/// Returns the value `value` writes.
fn value_of(value: &Value) -> Option<toml::Value> {
    let mut bare = value.clone();
    bare.decor_mut().clear();
    let mut table: toml::Table = toml::from_str(&format!("v = {bare}")).ok()?;
    table.remove("v")
}

/// Returns the value of `item`, whichever way it is written.
fn value_of_item(item: &Item) -> Option<toml::Value> {
    match item {
        Item::None => None,
        Item::Value(value) => value_of(value),
        Item::Table(table) => value_of_table(table).map(toml::Value::Table),
        Item::ArrayOfTables(tables) => value_of_tables(tables),
    }
}

/// Returns what the tables of a headed list say.
fn value_of_tables(tables: &ArrayOfTables) -> Option<toml::Value> {
    tables
        .iter()
        .map(|table| value_of_table(table).map(toml::Value::Table))
        .collect::<Option<Vec<_>>>()
        .map(toml::Value::Array)
}

/// Returns what `table` says.
fn value_of_table(table: &Table) -> Option<toml::Table> {
    table
        .iter()
        .map(|(key, item)| Some((key.to_owned(), value_of_item(item)?)))
        .collect()
}

#[cfg(test)]
mod tests {
    use rstest::rstest;
    use serde_json::json;
    use vaht_ipc::ConfigFile;

    use super::*;

    /// Returns `text`, `file`'s, with `key` set to `value`.
    fn with(file: ConfigFile, text: &str, key: &str, value: serde_json::Value) -> String {
        let mut document: DocumentMut = text.parse().expect("the test's TOML is well-formed");
        let edit = ConfigEdit::Set {
            path: ConfigPath::parse(key).expect("the test's key is well-formed"),
            value,
        };
        apply(
            &mut document,
            SchemaNode::of(schema::schema_of(file)),
            &edit,
        )
        .expect("the test's edit suits the document");
        document.to_string()
    }

    #[rstest]
    #[case::a_binding(
        ConfigFile::Bindings,
        "[keys]\n\"Super+T\" = \"exec foot\" # mine\n",
        "keys.\"Super+T\"",
        json!("exec kitty"),
        "[keys]\n\"Super+T\" = \"exec kitty\" # mine\n"
    )]
    #[case::a_command_written_as_a_table(
        ConfigFile::Bindings,
        "",
        "key_modes.moving.Left",
        json!({ "repeat": "move -10 0" }),
        "[key_modes.moving]\nLeft = { repeat = \"move -10 0\" }\n"
    )]
    #[case::a_menus_items_its_label_first(
        ConfigFile::Menus,
        "",
        "menu.games",
        json!({ "title": "Games", "items": [{ "command": "exec steam", "label": "Steam" }] }),
        "[menu.games]\ntitle = \"Games\"\nitems = [\n    { label = \"Steam\", command = \"exec \
         steam\" },\n]\n"
    )]
    #[case::a_rule_added_leaves_the_others_as_they_are(
        ConfigFile::Rules,
        "# Mine.\n\n# Games.\n[[rule]]\nmatch = { app_id = \"steam\" } # big\nworkspace = 2\n",
        "rule",
        json!([
            { "sticky": true, "match": { "app_id": "kitty" } },
            { "match": { "app_id": "steam" }, "workspace": 2 },
        ]),
        "# Mine.\n\n[[rule]]\nmatch = { app_id = \"kitty\" }\nsticky = true\n\n# \
         Games.\n[[rule]]\nmatch = { app_id = \"steam\" } # big\nworkspace = 2\n"
    )]
    #[case::a_rule_changed_keeps_its_comments(
        ConfigFile::Rules,
        "# Games.\n[[rule]]\nmatch = { app_id = \"steam\" } # big\nworkspace = 2 # two\n",
        "rule",
        json!([{ "match": { "app_id": "steam" }, "workspace": 3 }]),
        "# Games.\n[[rule]]\nmatch = { app_id = \"steam\" } # big\nworkspace = 3 # two\n"
    )]
    #[case::a_first_key_goes_under_the_files_comment(
        ConfigFile::Outputs,
        "# Mine.\n[[profile]]\nname = \"desk\"\noutputs = []\n",
        "lid_closed",
        json!("ignore"),
        "# Mine.\nlid_closed = \"ignore\"\n\n[[profile]]\nname = \"desk\"\noutputs = []\n"
    )]
    #[case::no_rules(
        ConfigFile::Rules,
        "# Mine.\n\n[[rule]]\nmatch = { app_id = \"steam\" }\nworkspace = 2\n",
        "rule",
        json!([]),
        "# Mine.\n\n"
    )]
    fn a_key_is_set_keeping_what_is_written_around_it(
        #[case] file: ConfigFile,
        #[case] text: &str,
        #[case] key: &str,
        #[case] value: serde_json::Value,
        #[case] expected: &str,
    ) {
        assert_eq!(with(file, text, key, value), expected);
    }
}
