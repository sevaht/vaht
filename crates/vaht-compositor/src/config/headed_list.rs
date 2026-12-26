//! A list whose elements are tables under a heading of their own, `[[rule]]`.
//!
//! The comments above an element are that element's, and move with it. Those
//! above the first that a blank line sets apart are the file's, and stay where
//! they are.

use toml_edit::{ArrayOfTables, DocumentMut, Item, Table};

/// Returns the tables `elements` are; none if one is something else. An empty
/// list is one of no tables.
pub(super) fn tables_of(elements: &[toml::Value]) -> Option<Vec<&toml::Table>> {
    elements.iter().map(toml::Value::as_table).collect()
}

/// Takes the tables under `[[key]]` out of `document`, and the file's own
/// comments from above the first.
///
/// # Errors
///
/// Returns that the list is not written under headings.
pub(super) fn take(document: &mut DocumentMut, key: &str) -> Result<(Vec<Table>, String), String> {
    let mut tables: Vec<Table> = match document.remove(key) {
        None | Some(Item::None) => Vec::new(),
        Some(Item::ArrayOfTables(tables)) => tables.into_iter().collect(),
        Some(Item::Value(_) | Item::Table(_)) => {
            return Err(format!("write each {key} under a [[{key}]] line"));
        }
    };
    let header = if let Some(first) = tables.first_mut() {
        let above = above(first);
        let (header, own) = above
            .rfind("\n\n")
            .map_or(("", above.as_str()), |end| above.split_at(end + 2));
        first.decor_mut().set_prefix(own);
        header.to_owned()
    } else if document.as_table().is_empty() {
        // A file with nothing in it is comments alone.
        let header = document.trailing().as_str().unwrap_or_default().to_owned();
        document.set_trailing("");
        header
    } else {
        String::new()
    };
    Ok((tables, header))
}

/// Writes `tables` under `[[key]]` in `document`, in order, below the file's
/// comments `header`.
pub(super) fn put(document: &mut DocumentMut, key: &str, tables: Vec<Table>, header: &str) {
    let is_alone = document.as_table().is_empty();
    if tables.is_empty() {
        if !header.is_empty() {
            let trailing = document.trailing().as_str().unwrap_or_default().to_owned();
            document.set_trailing(format!("{header}{trailing}"));
        }
        return;
    }
    let mut list = ArrayOfTables::new();
    for (at, mut table) in tables.into_iter().enumerate() {
        let above = above(&table);
        let own = above.trim_start_matches('\n');
        let prefix = if at > 0 || (header.is_empty() && !is_alone) {
            format!("\n{own}")
        } else if header.is_empty() || header.ends_with("\n\n") {
            format!("{header}{own}")
        } else {
            format!("{}\n\n{own}", header.trim_end_matches('\n'))
        };
        table.decor_mut().set_prefix(prefix);
        // Placed where it is in the list.
        table.set_position(None);
        list.push(table);
    }
    document.insert(key, Item::ArrayOfTables(list));
}

/// Returns what is written above `table`'s heading.
pub(super) fn above(table: &Table) -> String {
    table
        .decor()
        .prefix()
        .and_then(|prefix| prefix.as_str())
        .unwrap_or_default()
        .to_owned()
}
