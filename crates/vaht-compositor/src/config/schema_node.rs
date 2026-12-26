//! Walking a file's schema: what it says of the key at some path.
//!
//! A table in a configuration file is either a group of keys of their own
//! (`[focus]`, `[menu.games]`) or one value written as a table (`{ toggle =
//! [..] }`). Only the schema tells them apart: a group has `properties` or
//! `additionalProperties`, and a value may be written several ways.

use serde_json::Value;

/// What a schema says of one key.
#[derive(Debug, Clone, Copy)]
pub(crate) struct SchemaNode<'schema> {
    /// The whole schema, which `$ref`s are looked up in.
    root: &'schema Value,
    /// The part of it about the key, its `$ref`s followed.
    node: &'schema Value,
}

impl<'schema> SchemaNode<'schema> {
    /// What the schema `root` says of the whole file.
    pub(crate) fn of(root: &'schema Value) -> Self {
        Self {
            root,
            node: Self::resolved(root, root),
        }
    }

    /// Returns the node itself, as JSON Schema.
    #[cfg(test)]
    pub(crate) const fn schema(self) -> &'schema Value {
        self.node
    }

    /// Returns what the schema says of `key` inside this one, if this is a
    /// group with such a key.
    pub(crate) fn key(self, key: &str) -> Option<Self> {
        if !self.is_group() {
            return None;
        }
        self.node
            .get("properties")
            .and_then(|properties| properties.get(key))
            .or_else(|| self.free_keys())
            .map(|node| self.with(node))
    }

    /// Returns what the schema says of the key at `path` inside this one.
    pub(crate) fn at(self, path: &[String]) -> Option<Self> {
        path.iter().try_fold(self, |node, part| node.key(part))
    }

    /// Returns what the schema says of each element, if this is a list.
    pub(crate) fn element(self) -> Option<Self> {
        self.node.get("items").map(|node| self.with(node))
    }

    /// Returns whether this is a table of keys of their own, rather than a
    /// value.
    pub(crate) fn is_group(self) -> bool {
        let is_written_several_ways = ["oneOf", "anyOf"]
            .iter()
            .any(|ways| self.node.get(ways).is_some());
        !is_written_several_ways
            && (self.node.get("properties").is_some() || self.free_keys().is_some())
    }

    /// Returns where `key` goes among the keys written in a table of this: in
    /// the order the schema names them, and any other after them.
    pub(crate) fn place_of(self, key: &str) -> usize {
        self.node
            .get("properties")
            .and_then(Value::as_object)
            .and_then(|properties| properties.keys().position(|known| known == key))
            .unwrap_or(usize::MAX)
    }

    /// Returns the schema of the keys a table of this may name freely.
    fn free_keys(self) -> Option<&'schema Value> {
        self.node
            .get("additionalProperties")
            .filter(|schema| schema.is_object())
    }

    /// Returns `node`, of the same schema, its `$ref`s followed.
    fn with(self, node: &'schema Value) -> Self {
        Self {
            root: self.root,
            node: Self::resolved(self.root, node),
        }
    }

    /// Follows `schema`'s `$ref`s, single-member `allOf`s and "or `null`"s
    /// (an optional key) to the schema that says what it is.
    fn resolved(root: &'schema Value, mut schema: &'schema Value) -> &'schema Value {
        loop {
            let next = Self::referred(root, schema)
                .or_else(|| Self::only_member(schema))
                .or_else(|| Self::present_alternative(schema));
            match next {
                Some(next) => schema = next,
                None => return schema,
            }
        }
    }

    /// Returns the schema `schema`'s `$ref` (`#/$defs/Name`) names in `root`.
    fn referred(root: &'schema Value, schema: &'schema Value) -> Option<&'schema Value> {
        let reference = schema.get("$ref")?.as_str()?;
        root.pointer(reference.strip_prefix('#')?)
    }

    /// Returns the one member of `schema`'s `allOf`, if it has only one.
    fn only_member(schema: &'schema Value) -> Option<&'schema Value> {
        match schema.get("allOf")?.as_array()?.as_slice() {
            [only] => Some(only),
            _ => None,
        }
    }

    /// Returns what an optional key's schema (`anyOf` the type or `null`, "not
    /// set") says the type is.
    fn present_alternative(schema: &'schema Value) -> Option<&'schema Value> {
        let members = schema.get("anyOf")?.as_array()?;
        let is_null = |member: &&Value| member.get("type") == Some(&Value::from("null"));
        let mut present = members.iter().filter(|member| !is_null(member));
        let only = present.next()?;
        (present.next().is_none() && members.iter().any(|member| is_null(&member))).then_some(only)
    }
}

#[cfg(test)]
mod tests {
    use rstest::rstest;
    use vaht_ipc::{ConfigFile, ConfigPath};

    use super::*;
    use crate::config::schema;

    #[rstest]
    #[case::settings_table(ConfigFile::Settings, "focus", true)]
    #[case::a_setting(ConfigFile::Settings, "focus.model", false)]
    #[case::a_device(ConfigFile::Settings, "input.device.\"My Mouse\"", true)]
    #[case::keys(ConfigFile::Bindings, "keys", true)]
    #[case::a_command(ConfigFile::Bindings, "keys.\"Super+T\"", false)]
    #[case::a_key_mode(ConfigFile::Bindings, "key_modes.moving", true)]
    #[case::a_mouse_context(ConfigFile::Bindings, "mouse.titlebar", true)]
    #[case::a_menu(ConfigFile::Menus, "menu.games", true)]
    #[case::a_menus_items(ConfigFile::Menus, "menu.games.items", false)]
    #[case::the_rules(ConfigFile::Rules, "rule", false)]
    #[case::hooks(ConfigFile::Outputs, "hooks", true)]
    #[case::profiles(ConfigFile::Outputs, "profile", false)]
    fn a_group_of_keys_is_told_from_a_value(
        #[case] file: ConfigFile,
        #[case] key: &str,
        #[case] is_group: bool,
    ) {
        let path = ConfigPath::parse(key).expect("the test's key is well-formed");
        let node = SchemaNode::of(schema::schema_of(file))
            .at(path.parts())
            .expect("the schema describes the test's key");
        assert_eq!(node.is_group(), is_group, "{key}: {}", node.schema());
    }
}
