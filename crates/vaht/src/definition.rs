//! A whole configuration as one text: what `vaht config export` prints and
//! `vaht config apply` reads.
//!
//! A definition names each file and what it says, in the file's own shape:
//! `[settings.focus]` is `settings.toml`'s `[focus]`. It is TOML, or JSON of
//! the same shape, told apart by how it begins: no TOML begins with `{`.

use std::collections::BTreeMap;
use std::io;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use anyhow::Context as _;
use serde_json::{Map, Value};
use toml_edit::{DocumentMut, Item, Table};
use vaht_ipc::{Client, ClientError, ConfigFile, DefinitionExtent, Reply, Request};

use crate::message::{self, OutputFormat};
use crate::terminal;

/// What each file named is to say, in its own shape.
type Definition = BTreeMap<ConfigFile, Map<String, Value>>;

/// Where `vaht config export` puts the configuration.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ExportTo {
    /// Standard output, as one definition, or as one file's own text.
    Output,
    /// This directory, each file under its own name.
    Directory(PathBuf),
}

/// Prints the running vaht's configuration, or `file`'s part of it, with the
/// changes made in place.
///
/// `format` says whether it is printed as TOML or JSON.
#[must_use]
pub fn export(file: Option<ConfigFile>, to: &ExportTo, format: OutputFormat) -> ExitCode {
    let exported = ask_for_texts(file).and_then(|texts| match to {
        ExportTo::Output => {
            terminal::print(&printed(&texts, file, format)?);
            Ok(())
        }
        ExportTo::Directory(directory) => write_files(&texts, directory),
    });
    terminal::exit_code(exported)
}

/// Makes the running vaht's configuration say what the definition at `from`
/// does, and prints what changed.
///
/// `from` is a file, a directory of configuration files, or `-` for standard
/// input. With `file`, it says that file's keys alone, as the file is written.
#[must_use]
pub fn apply(
    from: &Path,
    file: Option<ConfigFile>,
    extent: DefinitionExtent,
    is_dry_run: bool,
    format: OutputFormat,
) -> ExitCode {
    match read(from, file) {
        Ok(definition) => message::send(
            &Request::ConfigApply {
                definition,
                extent,
                is_dry_run,
            },
            format,
        ),
        Err(error) => terminal::exit_code(Err(error)),
    }
}

/// Asks the running vaht for the text of `file`, or of every file.
fn ask_for_texts(file: Option<ConfigFile>) -> anyhow::Result<BTreeMap<ConfigFile, String>> {
    let reply = Client::connect_from_environment()?.request(&Request::ConfigExport { file })?;
    if let Reply::ConfigExport { files } = reply {
        Ok(files)
    } else if let Reply::Error { message, .. } = reply {
        Err(anyhow::anyhow!(message))
    } else {
        Err(ClientError::Unexpected(format!("{reply:?}")).into())
    }
}

/// Returns `texts` as they are printed: `file`'s alone as it is, every file's
/// as one definition.
fn printed(
    texts: &BTreeMap<ConfigFile, String>,
    file: Option<ConfigFile>,
    format: OutputFormat,
) -> anyhow::Result<String> {
    if format == OutputFormat::Json {
        let mut said = texts
            .iter()
            .map(|(&file, text)| Ok((file, parsed(text)?)))
            .collect::<anyhow::Result<Definition>>()?;
        let value = match file {
            Some(file) => serde_json::to_string_pretty(&said.remove(&file).unwrap_or_default()),
            None => serde_json::to_string_pretty(&said),
        };
        return Ok(format!("{}\n", value.context("could not write the JSON")?));
    }
    match file.and_then(|file| texts.get(&file)) {
        Some(text) => Ok(text.clone()),
        None => together(texts),
    }
}

/// Writes each of `texts` into `directory`, made if it is not there.
///
/// A file already there is not written over.
fn write_files(texts: &BTreeMap<ConfigFile, String>, directory: &Path) -> anyhow::Result<()> {
    std::fs::create_dir_all(directory)
        .with_context(|| format!("could not make {}", directory.display()))?;
    let paths: Vec<(PathBuf, &String)> = texts
        .iter()
        .map(|(file, text)| (directory.join(file.file_name()), text))
        .collect();
    if let Some((taken, _)) = paths.iter().find(|(path, _)| path.exists()) {
        anyhow::bail!(
            "{} is there already: give a directory without vaht's files",
            taken.display()
        );
    }
    for (path, text) in paths {
        std::fs::write(&path, text)
            .with_context(|| format!("could not write {}", path.display()))?;
    }
    Ok(())
}

/// Returns `texts` as one definition in TOML, each file's keys under its name,
/// with their comments and layout.
fn together(texts: &BTreeMap<ConfigFile, String>) -> anyhow::Result<String> {
    let mut whole = DocumentMut::new();
    let mut next = 0;
    for (&file, text) in texts {
        let document: DocumentMut = text
            .parse()
            .with_context(|| format!("{} is not TOML", file.file_name()))?;
        let mut table = document.as_table().clone();
        // Tables are written by position, which counts from 0 in each file.
        let start = next;
        next = start + 1;
        for (_, item) in table.iter_mut() {
            move_after(item, start + 1, &mut next);
        }
        table.set_position(Some(start));
        // A file that says nothing is still named: it is part of the whole.
        table.set_implicit(!table.is_empty());
        if start > 0 {
            set_apart(&mut table);
        }
        whole.insert(name_of(file), Item::Table(table));
    }
    Ok(whole.to_string())
}

/// Puts a blank line above what is written first of `file`, a file's table.
fn set_apart(file: &mut Table) {
    if !file.is_implicit() || file.iter().any(|(_, item)| item.is_value()) {
        file.decor_mut().set_prefix("\n");
        return;
    }
    let first = file
        .iter_mut()
        .filter_map(|(_, item)| first_heading(item))
        .min_by_key(|table| table.position());
    if let Some(table) = first {
        let above = table.decor().prefix().and_then(|above| above.as_str());
        let above = format!("\n{}", above.unwrap_or_default().trim_start_matches('\n'));
        table.decor_mut().set_prefix(above);
    }
}

/// Returns the table in `item` whose heading is written first.
fn first_heading(item: &mut Item) -> Option<&mut Table> {
    match item {
        Item::Table(table) => {
            if !table.is_implicit() {
                return Some(table);
            }
            table
                .iter_mut()
                .filter_map(|(_, item)| first_heading(item))
                .min_by_key(|table| table.position())
        }
        Item::ArrayOfTables(tables) => tables.iter_mut().next(),
        Item::None | Item::Value(_) => None,
    }
}

/// Moves the tables in `item` to be written `offset` later, and `next` past
/// them.
fn move_after(item: &mut Item, offset: isize, next: &mut isize) {
    let mut move_table = |table: &mut Table| {
        if let Some(position) = table.position() {
            table.set_position(Some(position + offset));
            *next = (*next).max(position + offset + 1);
        }
        for (_, item) in table.iter_mut() {
            move_after(item, offset, next);
        }
    };
    match item {
        Item::Table(table) => move_table(table),
        Item::ArrayOfTables(tables) => tables.iter_mut().for_each(move_table),
        Item::None | Item::Value(_) => {}
    }
}

/// Returns what a definition calls `file`.
fn name_of(file: ConfigFile) -> &'static str {
    let name = file.file_name();
    name.strip_suffix(".toml").unwrap_or(name)
}

/// Reads the definition at `from`, as [`apply`] takes it.
fn read(from: &Path, file: Option<ConfigFile>) -> anyhow::Result<Definition> {
    if from.is_dir() {
        return read_directory(from, file);
    }
    let text = text_at(from)?;
    definition(&text, file).with_context(|| format!("in {}", from.display()))
}

/// Returns the text of the file at `from`; `-` is standard input.
pub(crate) fn text_at(from: &Path) -> anyhow::Result<String> {
    if from == Path::new("-") {
        io::read_to_string(io::stdin()).context("could not read standard input")
    } else {
        std::fs::read_to_string(from).with_context(|| format!("could not read {}", from.display()))
    }
}

/// Reads each configuration file in `directory`, or `file` alone.
fn read_directory(directory: &Path, file: Option<ConfigFile>) -> anyhow::Result<Definition> {
    let mut definition = Definition::new();
    for each in ConfigFile::ALL
        .into_iter()
        .filter(|each| file.is_none_or(|file| file == *each))
    {
        let path = directory.join(each.file_name());
        match std::fs::read_to_string(&path) {
            Ok(text) => {
                let said = parsed(&text).with_context(|| format!("in {}", path.display()))?;
                definition.insert(each, said);
            }
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            Err(error) => {
                return Err(error).with_context(|| format!("could not read {}", path.display()));
            }
        }
    }
    anyhow::ensure!(
        !definition.is_empty(),
        "{} has none of vaht's configuration files",
        directory.display()
    );
    Ok(definition)
}

/// Returns the definition `text` is: of every file it names, or with `file`, of
/// that file's keys.
fn definition(text: &str, file: Option<ConfigFile>) -> anyhow::Result<Definition> {
    let said = parsed(text)?;
    if let Some(file) = file {
        return Ok(Definition::from([(file, said)]));
    }
    said.into_iter()
        .map(|(name, said)| {
            let Some(file) = ConfigFile::ALL
                .into_iter()
                .find(|&file| name_of(file) == name)
            else {
                anyhow::bail!(
                    "a definition has no `{name}`: it names {}; for one file's own keys, say \
                     which with --file",
                    ConfigFile::ALL.map(name_of).join(", ")
                );
            };
            let Value::Object(said) = said else {
                anyhow::bail!("`{name}` is a table of keys, not {said}");
            };
            Ok((file, said))
        })
        .collect()
}

/// Returns whether `text` is JSON rather than TOML, which never begins so.
pub(crate) fn is_json(text: &str) -> bool {
    text.trim_start().starts_with('{')
}

/// Returns the table `text` is, in JSON or TOML.
pub(crate) fn parsed(text: &str) -> anyhow::Result<Map<String, Value>> {
    if is_json(text) {
        Ok(serde_json::from_str(text)?)
    } else {
        Ok(toml::from_str(text)?)
    }
}

#[cfg(test)]
mod tests {
    use rstest::rstest;
    use serde_json::json;

    use super::*;

    #[rstest]
    #[case::toml("[settings.focus]\nmodel = \"click\"\n")]
    #[case::json(" {\"settings\": {\"focus\": {\"model\": \"click\"}}}")]
    fn a_definition_is_toml_or_json(#[case] text: &str) {
        let read = definition(text, None).expect("the test's definition is well-formed");
        assert_eq!(
            Value::Object(read[&ConfigFile::Settings].clone()),
            json!({ "focus": { "model": "click" } })
        );
    }

    #[test]
    fn a_files_own_keys_without_its_name_are_explained() {
        let error = definition("[focus]\nmodel = \"click\"\n", None).expect_err("no such file");
        assert!(error.to_string().contains("--file"), "{error}");
    }

    #[test]
    fn files_together_keep_their_comments_and_say_what_each_did() {
        let texts = BTreeMap::from([
            (
                ConfigFile::Settings,
                "# Mine.\nstyle = \"red\"\n\n[focus]\nmodel = \"click\" # how\n".to_owned(),
            ),
            (ConfigFile::Outputs, String::new()),
            (
                ConfigFile::Rules,
                "# Games.\n[[rule]]\nmatch = { app_id = \"steam\" }\nworkspace = 2\n\n[[rule]]\n\
                 match = {}\nsticky = true\n"
                    .to_owned(),
            ),
        ]);
        let whole = together(&texts).expect("the test's files are TOML");
        assert_eq!(
            whole,
            "[settings]\n# Mine.\nstyle = \"red\"\n\n[settings.focus]\nmodel = \"click\" # how\n\n\
             [outputs]\n\n# Games.\n[[rules.rule]]\nmatch = { app_id = \"steam\" }\nworkspace = 2\n\n\
             [[rules.rule]]\nmatch = {}\nsticky = true\n"
        );
        let read = definition(&whole, None).expect("a definition vaht wrote");
        for (file, text) in &texts {
            assert_eq!(read[file], parsed(text).expect("the test's files are TOML"));
        }
    }
}
