//! Changing the `[[profile]]` tables of `outputs.toml` in place, keeping what
//! the person wrote around them.
//!
//! What is above a profile is in two parts. Everything up to the last blank
//! line belongs to the place in the file (its spacing, and a heading such as
//! the file's first comment); what follows belongs to the profile (the comment
//! about it). Reordering and removing profiles move only the second.

mod computers;

use toml_edit::{Array, ArrayOfTables, DocumentMut, InlineTable, Item, Table, Value};
use vaht_ipc::{ConfigEdit, ConfigFile, ProfileFields, ProfileOutput};

use super::schema_node::SchemaNode;
use super::{OutputMatcher, OutputMatches, OutputProfile, WrittenLayout, key_edits, lines, schema};

/// The profiles of one `outputs.toml` document.
#[derive(Debug)]
pub(crate) struct ProfileList<'document> {
    /// The `[[profile]]` tables; a file left with none writes nothing.
    profiles: &'document mut ArrayOfTables,
}

/// A profile with its own comment, apart from the place it was in.
struct Entry {
    /// The profile's table.
    table: Table,
    /// The comment about it.
    comment: String,
}

/// A place in the file a profile is written at.
struct Place {
    /// Where the table goes among the file's tables.
    position: Option<isize>,
    /// The spacing and headings above it.
    heading: String,
}

impl<'document> ProfileList<'document> {
    /// The key the profiles are under.
    const KEY: &'static str = "profile";

    /// Returns the profiles of `document`.
    ///
    /// # Errors
    ///
    /// Returns an error if `profile` is something other than `[[profile]]`
    /// tables.
    pub(crate) fn of(document: &'document mut DocumentMut) -> Result<Self, String> {
        let profiles = document
            .entry(Self::KEY)
            .or_insert_with(|| Item::ArrayOfTables(ArrayOfTables::new()))
            .as_array_of_tables_mut()
            .ok_or_else(|| "`profile` is not a list of [[profile]] tables".to_owned())?;
        Ok(Self { profiles })
    }

    /// Writes the layout `table` says into the profile of its name.
    ///
    /// The profile keeps whatever else it says; if there is none, it goes
    /// after the others.
    pub(crate) fn put(&mut self, table: Table) {
        let name = table.get("name").and_then(Item::as_str).map(str::to_owned);
        let index = name.as_deref().and_then(|name| self.index_of(name));
        let profiles = &mut *self.profiles;
        if let Some(slot) = index.and_then(|index| profiles.get_mut(index)) {
            for (key, item) in &table {
                if key != "name" {
                    slot.insert(key, item.clone());
                }
            }
        } else {
            // After the last profile, and before what follows it.
            let mut table = table;
            if let Some(position) = profiles.iter().filter_map(Table::position).last() {
                table.set_position(Some(position));
            }
            profiles.push(table);
        }
    }

    /// Adds a profile `name`, after the others, if there is none.
    ///
    /// It has no outputs yet, for a layout to be given.
    ///
    /// # Errors
    ///
    /// Returns an error if `name` is empty.
    pub(crate) fn add_if_absent(&mut self, name: &str) -> Result<(), String> {
        if name.is_empty() {
            return Err("a profile needs a name".to_owned());
        }
        if self.index_of(name).is_none() {
            let mut table = Table::new();
            table.insert("name", toml_edit::value(name));
            self.put(table);
        }
        Ok(())
    }

    /// Adds a profile `name`, after the others, that says what `from` does.
    ///
    /// # Errors
    ///
    /// Returns an error if there is no profile `from`, `name` is empty, or
    /// another profile is called `name`.
    pub(crate) fn add_copy(&mut self, from: &str, name: &str) -> Result<(), String> {
        let mut copy = self.table_named(from)?.clone();
        self.check_is_free(name)?;
        copy.decor_mut().clear();
        copy.insert("name", toml_edit::value(name));
        self.put(copy);
        Ok(())
    }

    /// Returns an error if no profile can be given the name `name`: it is empty,
    /// or another has it.
    fn check_is_free(&self, name: &str) -> Result<(), String> {
        if name.is_empty() {
            return Err("a profile needs a name".to_owned());
        }
        if self.index_of(name).is_some() {
            return Err(format!("there is already a profile called {name}"));
        }
        Ok(())
    }

    /// Makes the profile `name` say `fields`, leaving out what is as it would
    /// be unsaid. `matches` say how it names a connected output.
    ///
    /// # Errors
    ///
    /// Returns an error if there is no such profile.
    pub(crate) fn set_fields(
        &mut self,
        name: &str,
        fields: &ProfileFields,
        matches: &OutputMatches,
    ) -> Result<(), String> {
        let table = self.table_named(name)?;
        Self::set_computers(table, fields.computers.as_ref());
        if fields.is_cycled {
            table.remove("cycle");
        } else {
            table.insert("cycle", toml_edit::value(false));
        }
        Self::set_audio(table, &fields.audio);
        Self::set_carried(table, "look", fields.look.as_ref())?;
        Self::set_carried(table, "wallpaper", fields.wallpaper.as_deref())?;
        Self::set_carried(table, "interface", fields.interface.as_deref())?;
        Self::set_connections(table, &fields.when_connected, matches);
        Ok(())
    }

    /// Makes `profile` a profile, in place of the one of its name if there is
    /// one, whose comments stay.
    ///
    /// # Errors
    ///
    /// Returns what vaht cannot apply of it.
    pub(crate) fn put_whole(&mut self, profile: &toml::Table) -> Result<(), String> {
        let name = profile
            .get("name")
            .and_then(toml::Value::as_str)
            .ok_or_else(|| "a profile needs a name".to_owned())?;
        self.add_if_absent(name)?;
        let table = self.table_named(name)?;
        key_edits::put_all(table, Self::schema(), profile, true);
        Self::check(name, table)
    }

    /// Makes `edits` to the keys of the profile `name`.
    ///
    /// # Errors
    ///
    /// Returns an error if there is no such profile, an edit is of its name, or
    /// vaht cannot apply what they make.
    pub(crate) fn change(&mut self, name: &str, edits: &[ConfigEdit]) -> Result<(), String> {
        let table = self.table_named(name)?;
        for edit in edits {
            let (ConfigEdit::Set { path, .. } | ConfigEdit::Unset { path }) = edit;
            if path.parts() == ["name"] {
                return Err("a profile's name is changed by renaming it".to_owned());
            }
            key_edits::apply_within(table, Self::schema(), edit)?;
        }
        Self::check(name, table)
    }

    /// Returns what the file's schema says of a profile.
    fn schema() -> Option<SchemaNode<'static>> {
        SchemaNode::of(schema::schema_of(ConfigFile::Outputs))
            .key(Self::KEY)?
            .element()
    }

    /// Checks that vaht can apply the profile `name` that `table` writes.
    fn check(name: &str, table: &Table) -> Result<(), String> {
        OutputProfile::of_written(table)
            .map(|_| ())
            .map_err(|error| format!("the profile {name}: {error}"))
    }

    /// Makes `table`'s `when_connected` list the outputs `names` names.
    ///
    /// Each is written as the list or the profile's `outputs` already write its
    /// match, else as `connected` says of one connected, else by connector. A
    /// list of them already is left as it is, and one for no outputs is taken
    /// away.
    fn set_connections(table: &mut Table, names: &[String], connected: &OutputMatches) {
        if names.is_empty() {
            table.remove("when_connected");
            return;
        }
        let read = |key: &str| -> Vec<Option<OutputMatcher>> {
            table
                .get(key)
                .and_then(Item::as_array)
                .into_iter()
                .flatten()
                .map(|entry| {
                    let entry = entry.as_inline_table()?;
                    let matcher = entry
                        .get("match")
                        .map_or(Some(entry), Value::as_inline_table);
                    OutputMatcher::of_written(matcher?)
                })
                .collect()
        };
        let listed = read("when_connected");
        let written: Vec<OutputMatcher> = listed
            .iter()
            .cloned()
            .chain(read("outputs"))
            .flatten()
            .collect();
        let wanted: Vec<OutputMatcher> = names
            .iter()
            .map(|name| {
                written
                    .iter()
                    .find(|matcher| matcher.to_string() == *name)
                    .cloned()
                    .or_else(|| connected.named(name))
                    .unwrap_or_else(|| OutputMatcher::for_connector(name))
            })
            .collect();
        if listed
            .iter()
            .map(Option::as_ref)
            .eq(wanted.iter().map(Some))
        {
            return;
        }
        let matchers = wanted.iter().map(OutputMatcher::to_written).collect();
        table.insert("when_connected", toml_edit::value(lines(matchers)));
    }

    /// Makes the profile `name` set the outputs up as `layout` says.
    ///
    /// It keeps what else it and each of its outputs say. `matches` say how it
    /// names an output it turned off.
    ///
    /// The primary output goes first among the candidates for primary.
    ///
    /// # Errors
    ///
    /// Returns an error if there is no such profile, or the layout cannot be
    /// written ([`WrittenLayout::given`]).
    pub(crate) fn set_layout(
        &mut self,
        name: &str,
        layout: &[ProfileOutput],
        matches: &OutputMatches,
    ) -> Result<(), String> {
        let table = self.table_named(name)?;
        let outputs: Vec<InlineTable> = table
            .get("outputs")
            .and_then(Item::as_array)
            .into_iter()
            .flatten()
            .filter_map(|entry| entry.as_inline_table().cloned())
            .collect();
        let primary: Vec<Value> = table
            .get("primary")
            .and_then(Item::as_array)
            .into_iter()
            .flatten()
            .cloned()
            .collect();
        let written = WrittenLayout {
            outputs: &outputs,
            primary: &primary,
        };
        let given = written.given(layout, matches)?;
        table.insert("outputs", toml_edit::value(given.outputs));
        if let Some(primary) = given.primary {
            table.insert("primary", toml_edit::value(primary));
        }
        Ok(())
    }

    /// Makes the profile in `table` carry `value` as its `key`, or none.
    fn set_carried<T: serde::Serialize>(
        table: &mut Table,
        key: &str,
        value: Option<&T>,
    ) -> Result<(), String> {
        let Some(value) = value else {
            table.remove(key);
            return Ok(());
        };
        let written: Value = toml::Value::try_from(value)
            .map_err(|error| error.to_string())?
            .to_string()
            .parse()
            .map_err(|error: toml_edit::TomlError| error.to_string())?;
        table.insert(key, toml_edit::value(written));
        Ok(())
    }

    /// Gives the profile `from` the name `to`.
    ///
    /// # Errors
    ///
    /// Returns an error if there is no profile `from`, `to` is empty, or
    /// another profile is called `to`.
    pub(crate) fn rename(&mut self, from: &str, to: &str) -> Result<(), String> {
        if from != to {
            self.check_is_free(to)?;
        }
        self.table_named(from)?.insert("name", toml_edit::value(to));
        Ok(())
    }

    /// Removes the profile `name`.
    ///
    /// # Errors
    ///
    /// Returns an error if there is no such profile.
    pub(crate) fn remove(&mut self, name: &str) -> Result<(), String> {
        let index = self.existing_index(name)?;
        self.reorder(|entries| {
            entries.remove(index);
        });
        Ok(())
    }

    /// Moves the profile `name` to be the one at `to`, or the last if there
    /// are fewer.
    ///
    /// # Errors
    ///
    /// Returns an error if there is no such profile.
    pub(crate) fn move_to(&mut self, name: &str, to: usize) -> Result<(), String> {
        let index = self.existing_index(name)?;
        self.reorder(|entries| {
            let entry = entries.remove(index);
            entries.insert(to.min(entries.len()), entry);
        });
        Ok(())
    }

    /// Returns where the profile `name` is in the list.
    fn index_of(&self, name: &str) -> Option<usize> {
        self.profiles
            .iter()
            .position(|table| table.get("name").and_then(Item::as_str) == Some(name))
    }

    /// As [`Self::index_of`], with an error for a person if there is none.
    fn existing_index(&self, name: &str) -> Result<usize, String> {
        self.index_of(name)
            .ok_or_else(|| format!("outputs.toml has no profile called {name}"))
    }

    /// Returns the table of the profile `name`.
    fn table_named(&mut self, name: &str) -> Result<&mut Table, String> {
        let index = self.existing_index(name)?;
        self.profiles
            .get_mut(index)
            .ok_or_else(|| format!("outputs.toml has no profile called {name}"))
    }

    /// Lets `change` reorder or drop the profiles, each taking its comment
    /// with it into the places the file had.
    fn reorder(&mut self, change: impl FnOnce(&mut Vec<Entry>)) {
        let profiles = &mut *self.profiles;
        let (mut places, mut entries): (Vec<Place>, Vec<Entry>) = profiles
            .iter()
            .map(|table| {
                let prefix = table
                    .decor()
                    .prefix()
                    .and_then(|prefix| prefix.as_str())
                    .unwrap_or_default();
                let (heading, comment) = Self::split_prefix(prefix);
                let place = Place {
                    position: table.position(),
                    heading: heading.to_owned(),
                };
                let entry = Entry {
                    table: table.clone(),
                    comment: comment.to_owned(),
                };
                (place, entry)
            })
            .unzip();
        change(&mut entries);
        // A heading above a place no longer filled moves up to the one that
        // is now last.
        let dropped: String = places
            .split_off(entries.len().min(places.len()))
            .into_iter()
            .filter(|place| place.heading.contains('#'))
            .map(|place| place.heading)
            .collect();
        if let Some(last) = places.last_mut() {
            last.heading.push_str(&dropped);
        }
        profiles.clear();
        for (place, Entry { mut table, comment }) in places.into_iter().zip(entries) {
            table
                .decor_mut()
                .set_prefix(format!("{}{comment}", place.heading));
            table.set_position(place.position);
            profiles.push(table);
        }
    }

    /// Splits what is above a table after its last blank line.
    fn split_prefix(prefix: &str) -> (&str, &str) {
        let mut end_of_blank = 0;
        let mut offset = 0;
        for line in prefix.split_inclusive('\n') {
            offset += line.len();
            if line.trim().is_empty() {
                end_of_blank = offset;
            }
        }
        prefix.split_at(end_of_blank)
    }

    /// Makes `table`'s `audio` list `patterns`, as written if it already does.
    fn set_audio(table: &mut Table, patterns: &[String]) {
        if patterns.is_empty() {
            table.remove("audio");
            return;
        }
        let written = table.get("audio").and_then(Item::as_array);
        if written.is_some_and(|written| {
            written
                .iter()
                .map(Value::as_str)
                .eq(patterns.iter().map(|pattern| Some(pattern.as_str())))
        }) {
            return;
        }
        let mut array: Array = patterns.iter().map(String::as_str).collect();
        for value in array.iter_mut() {
            value.decor_mut().set_prefix("\n    ");
        }
        array.set_trailing_comma(true);
        array.set_trailing("\n");
        table.insert("audio", toml_edit::value(array));
    }
}

#[cfg(test)]
mod tests {
    use vaht_ipc::{Look, Wallpapers};

    use super::*;
    use crate::config::OutputIdentity;

    /// A file as a person writes one: a heading, and a comment on each profile.
    const FILE: &str = "\
# My outputs.

# At the desk.
[[profile]]
name = \"single\"
# Only the small one.
when_connected = [{ connector = \"DP-2\" }]
outputs = [{ match = { connector = \"DP-2\" } }]

# The television.
[[profile]]
name = \"hdmi\"
outputs = [{ match = { connector = \"HDMI-A-1\" } }]

# Both.
[[profile]]
name = \"office\"
outputs = []

[hooks]
profile_applied = \"true\"
";

    /// Returns [`FILE`] after `change`.
    fn changed(change: impl FnOnce(&mut ProfileList<'_>) -> Result<(), String>) -> String {
        let mut document: DocumentMut = FILE.parse().expect("the test's TOML is well-formed");
        change(&mut ProfileList::of(&mut document).expect("the test's file has a profile list"))
            .expect("the test's change suits the list");
        document.to_string()
    }

    /// Returns the profiles' names in the order `text` writes them.
    fn names(text: &str) -> Vec<&str> {
        text.lines()
            .filter_map(|line| line.strip_prefix("name = "))
            .collect()
    }

    /// What outputs not connected are found by: their connectors.
    fn none_connected() -> OutputMatches {
        OutputMatches::of(&[], None)
    }

    /// Returns `fields` for a profile applied by itself when `when_connected`
    /// are connected, saying nothing else.
    fn connected_when(when_connected: &[&str]) -> ProfileFields {
        ProfileFields {
            computers: None,
            is_cycled: true,
            when_connected: when_connected.iter().map(|&name| name.to_owned()).collect(),
            audio: Vec::new(),
            look: None,
            wallpaper: None,
            interface: None,
        }
    }

    #[test]
    fn outputs_that_apply_a_profile_keep_their_matches_and_absent_ones_name_a_connector() {
        let as_written = changed(|profiles| {
            profiles.set_fields("single", &connected_when(&["DP-2"]), &none_connected())
        });
        assert_eq!(as_written, FILE, "a list naming them already stays");
        let mut document: DocumentMut = FILE
            .replace(
                "outputs = []",
                "outputs = [{ match = { make = \"Acme\", model = \"TV\" } }]",
            )
            .parse()
            .expect("the test's TOML is well-formed");
        ProfileList::of(&mut document)
            .and_then(|mut profiles| {
                profiles.set_fields(
                    "office",
                    &connected_when(&["Acme TV", "eDP-1"]),
                    &none_connected(),
                )
            })
            .expect("the test's change suits the list");
        let text = document.to_string();
        assert!(
            text.contains(
                "when_connected = [\n    { make = \"Acme\", model = \"TV\" },\n    \
                 { connector = \"eDP-1\" },\n]"
            ),
            "{text}"
        );
        let text = changed(|profiles| {
            profiles.set_fields("single", &connected_when(&[]), &none_connected())
        });
        assert!(!text.contains("when_connected"), "{text}");
    }

    #[test]
    fn an_output_newly_named_to_apply_a_profile_is_found_by_its_display() {
        let connected = OutputMatches::of(
            &[OutputIdentity {
                connector: "DP-2",
                make: "Dell",
                model: "U2720Q",
                serial: "G0RH16",
            }],
            None,
        );
        for name in ["DP-2", "Dell U2720Q"] {
            let text = changed(|profiles| {
                profiles.set_fields("hdmi", &connected_when(&[name]), &connected)
            });
            assert!(
                text.contains(
                    "when_connected = [\n    { make = \"Dell\", model = \"U2720Q\" },\n]"
                ),
                "{name}: {text}"
            );
        }
    }

    #[test]
    fn a_copy_finds_outputs_not_connected_as_the_profile_it_is_of_does() {
        let text = changed(|profiles| {
            profiles.add_copy("hdmi", "television")?;
            let layout = [ProfileOutput {
                entry: Some(0),
                label: "HDMI-A-1".to_owned(),
                table: "HDMI-A-1".to_owned(),
                connector: None,
                is_enabled: true,
                mode: None,
                position: Some([0, 0]),
                scale: 1.0,
                transform: vaht_ipc::OutputTransform::Normal,
                is_primary: false,
            }];
            profiles.set_layout("television", &layout, &none_connected())
        });
        assert_eq!(
            names(&text),
            ["\"single\"", "\"hdmi\"", "\"office\"", "\"television\""]
        );
        assert_eq!(
            text.matches("{ connector = \"HDMI-A-1\" }").count(),
            2,
            "{text}"
        );
        assert_eq!(text.matches("# The television.").count(), 1, "{text}");
        let mut document: DocumentMut = FILE.parse().expect("the test's TOML is well-formed");
        let mut profiles = ProfileList::of(&mut document).expect("the file has profiles");
        assert!(profiles.add_copy("hdmi", "office").is_err(), "taken");
    }

    #[test]
    fn a_moved_profile_takes_its_comment_and_the_heading_stays_on_top() {
        let text = changed(|profiles| profiles.move_to("office", 0));
        assert_eq!(names(&text), ["\"office\"", "\"single\"", "\"hdmi\""]);
        assert!(
            text.starts_with("# My outputs.\n\n# Both.\n[[profile]]\nname = \"office\""),
            "{text}"
        );
        assert!(text.contains("\n# At the desk.\n[[profile]]\nname = \"single\""));
        assert!(text.ends_with("[hooks]\nprofile_applied = \"true\"\n"));
    }

    #[test]
    fn a_removed_profile_takes_only_its_own_comment() {
        let text = changed(|profiles| profiles.remove("single"));
        assert_eq!(names(&text), ["\"hdmi\"", "\"office\""]);
        assert!(
            text.starts_with("# My outputs.\n\n# The television.\n"),
            "{text}"
        );
        assert!(!text.contains("At the desk"), "{text}");
    }

    #[test]
    fn a_profiles_look_is_written_on_one_line_and_taken_away_again() {
        let mut fields = ProfileFields {
            computers: None,
            is_cycled: true,
            when_connected: Vec::new(),
            audio: Vec::new(),
            look: Some(Look {
                style: Some("red".to_owned()),
                ..Look::default()
            }),
            wallpaper: None,
            interface: None,
        };
        let text = changed(|profiles| profiles.set_fields("hdmi", &fields, &none_connected()));
        assert!(text.contains("look = { style = \"red\" }"), "{text}");
        fields.look = None;
        let mut document: DocumentMut = text.parse().expect("the test's TOML is well-formed");
        ProfileList::of(&mut document)
            .and_then(|mut profiles| profiles.set_fields("hdmi", &fields, &none_connected()))
            .expect("the test's change suits the list");
        assert!(!document.to_string().contains("look"), "{document}");
    }

    #[test]
    fn fields_are_written_only_where_they_differ_from_what_is_unsaid() {
        let fields = ProfileFields {
            computers: None,
            is_cycled: false,
            when_connected: vec!["HDMI-A-1".to_owned()],
            audio: vec!["alsa_output\\.usb-.*".to_owned()],
            look: None,
            wallpaper: None,
            interface: None,
        };
        let text = changed(|profiles| profiles.set_fields("hdmi", &fields, &none_connected()));
        assert!(text.contains("cycle = false"), "{text}");
        assert!(
            text.contains("when_connected = [\n    { connector = \"HDMI-A-1\" },\n]"),
            "{text}"
        );
        assert!(text.contains("alsa_output\\.usb-.*"), "{text}");

        let unsaid = ProfileFields {
            computers: None,
            is_cycled: true,
            when_connected: Vec::new(),
            audio: Vec::new(),
            look: None,
            wallpaper: None,
            interface: None,
        };
        let text = changed(|profiles| profiles.set_fields("single", &unsaid, &none_connected()));
        assert!(
            !text.contains("when_connected") && !text.contains("cycle"),
            "{text}"
        );
    }

    #[test]
    fn saving_a_layout_over_a_profile_keeps_the_rest_of_it_and_its_comments() {
        let mut layout = Table::new();
        layout["name"] = toml_edit::value("single");
        layout["outputs"] = toml_edit::value(Array::new());
        let text = changed(|profiles| {
            profiles.put(layout);
            Ok(())
        });
        assert!(
            text.contains("# Only the small one.\nwhen_connected"),
            "{text}"
        );
        assert!(text.contains("name = \"single\"\n# Only"), "{text}");
        assert!(text.contains("outputs = []"), "{text}");
    }

    #[test]
    fn mistakes_are_explained() {
        let mut document: DocumentMut = FILE.parse().expect("the test's TOML is well-formed");
        let mut profiles =
            ProfileList::of(&mut document).expect("the test's file has a profile list");
        for (result, expected) in [
            (profiles.rename("hdmi", "office"), "already"),
            (profiles.rename("hdmi", ""), "needs a name"),
            (profiles.remove("tv"), "no profile called tv"),
        ] {
            let error = result.expect_err(expected);
            assert!(error.contains(expected), "{error}");
        }
        let mut inline: DocumentMut = "profile = []\n"
            .parse()
            .expect("the test's TOML is well-formed");
        assert!(ProfileList::of(&mut inline).is_err());
    }

    #[test]
    fn a_profiles_wallpapers_are_written_and_taken_away_like_its_look() {
        let wallpapers: Wallpapers =
            toml::from_str("image = \"tv.png\"\n[outputs.DP-2]\nimage = \"desk.png\"\n")
                .expect("the test's TOML is well-formed");
        let mut fields = ProfileFields {
            computers: None,
            is_cycled: true,
            when_connected: Vec::new(),
            audio: Vec::new(),
            look: None,
            wallpaper: Some(Box::new(wallpapers.clone())),
            interface: None,
        };
        let text = changed(|profiles| profiles.set_fields("hdmi", &fields, &none_connected()));
        assert!(text.contains("wallpaper = {"), "{text}");
        let table: toml::Table = toml::from_str(&text).expect("the test's TOML is well-formed");
        let written = table["profile"][1]["wallpaper"].clone();
        assert_eq!(written.try_into::<Wallpapers>(), Ok(wallpapers));
        fields.wallpaper = None;
        let mut document: DocumentMut = text.parse().expect("the test's TOML is well-formed");
        ProfileList::of(&mut document)
            .and_then(|mut profiles| profiles.set_fields("hdmi", &fields, &none_connected()))
            .expect("the test's change suits the list");
        assert!(!document.to_string().contains("wallpaper"), "{document}");
    }
}
