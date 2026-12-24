//! Where the configuration comes from, and when it is read again (02 §2).
//!
//! [`ConfigSource`] owns the configuration directory and its watch. A
//! change to a configuration file starts a short timer; once the burst of
//! changes an editor's save makes has settled, the compositor reloads.

use std::path::{Path, PathBuf};
use std::time::Duration;

use smithay::reexports::calloop::LoopHandle;

use super::watch::ConfigWatch;
use super::{Config, ConfigError, ProfileList};
use crate::Compositor;
use crate::event_source::Timer;
use crate::resources::ResourceLedger;

/// The configuration directory, watched for changes while it exists.
#[derive(Debug)]
pub(crate) struct ConfigSource {
    /// Where the configuration files are.
    directory: PathBuf,
    /// Watches the directory, while it exists.
    watch: Option<ConfigWatch>,
    /// Whether the directory, or its styles directory, came or went since
    /// the watch began, so the watch must be renewed.
    is_watch_stale: bool,
    /// Reloads the configuration once a burst of file changes settles.
    reload_timer: Option<Timer<Compositor>>,
}

impl ConfigSource {
    /// How long the configuration files must be left alone after a change
    /// before they are read.
    ///
    /// An editor's save is several changes.
    const RELOAD_DELAY: Duration = Duration::from_millis(200);

    /// The configuration in `directory`, not watched yet.
    pub(crate) const fn new(directory: PathBuf) -> Self {
        Self {
            directory,
            watch: None,
            is_watch_stale: false,
            reload_timer: None,
        }
    }

    /// Returns where the configuration files are.
    pub(crate) fn directory(&self) -> &Path {
        &self.directory
    }

    /// Writes each of `settings`, a key's parts and a TOML value, into
    /// `settings.toml`.
    ///
    /// The rest of the file is kept as it is.
    ///
    /// The watch then reloads the configuration.
    ///
    /// # Errors
    ///
    /// Returns an error if `settings.toml` cannot be read, parsed or
    /// written.
    pub(crate) fn write_settings(
        &self,
        settings: &[(&[String], Option<&str>)],
    ) -> Result<(), ConfigError> {
        let (path, mut document) = self.read_document("settings.toml")?;
        let invalid = |error: &toml_edit::TomlError, text: &str| Self::invalid(&path, error, text);
        for (key, value) in settings {
            match value {
                Some(value) => {
                    let value: toml_edit::Value =
                        value.parse().map_err(|error| invalid(&error, value))?;
                    Self::write_setting(&mut document, key, value);
                }
                None => Self::remove_setting(&mut document, key),
            }
        }
        Self::write_document(path, &document)
    }

    /// Changes the profiles in `outputs.toml` as `change` does, keeping the
    /// rest of the file (comments and all) as it is.
    ///
    /// The watch then reloads the configuration.
    ///
    /// # Errors
    ///
    /// Returns what is wrong, for a person: `outputs.toml` cannot be read,
    /// parsed or written, or `change` refuses; nothing is written then.
    pub(crate) fn edit_profiles(
        &self,
        change: impl FnOnce(&mut ProfileList<'_>) -> Result<(), String>,
    ) -> Result<(), String> {
        let (path, mut document) = self
            .read_document("outputs.toml")
            .map_err(|error| error.to_string())?;
        change(&mut ProfileList::of(&mut document)?)?;
        Self::write_document(path, &document).map_err(|error| error.to_string())
    }

    /// Reads `file` in the configuration directory as a document, and returns
    /// its path too.
    ///
    /// It is an empty document if there is none yet.
    fn read_document(&self, file: &str) -> Result<(PathBuf, toml_edit::DocumentMut), ConfigError> {
        let path = self.directory.join(file);
        let text = match std::fs::read_to_string(&path) {
            Ok(text) => text,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => String::new(),
            Err(error) => return Err(ConfigError::Read { path, error }),
        };
        let document = text
            .parse()
            .map_err(|error| Self::invalid(&path, &error, &text))?;
        Ok((path, document))
    }

    /// Returns the error that `text`, the file at `path`, is not TOML.
    fn invalid(path: &Path, error: &toml_edit::TomlError, text: &str) -> ConfigError {
        let (line, column) = error
            .span()
            .map_or((1, 1), |span| Self::line_and_column(text, span.start));
        ConfigError::Invalid {
            path: path.to_path_buf(),
            line,
            column,
            message: error.message().to_owned(),
        }
    }

    /// Writes `document` to `path`, beside and renamed over, so a reader never
    /// sees half.
    ///
    /// A file linked to from `path` (one kept in a repository of dotfiles) is
    /// written where it is, and stays linked; the file keeps its permissions.
    pub(super) fn write_document(
        path: PathBuf,
        document: &toml_edit::DocumentMut,
    ) -> Result<(), ConfigError> {
        let is_link = std::fs::symlink_metadata(&path).is_ok_and(|metadata| metadata.is_symlink());
        // A link to nothing is replaced, as a missing file would be made.
        let target = is_link
            .then(|| std::fs::canonicalize(&path).ok())
            .flatten()
            .unwrap_or_else(|| path.clone());
        let temporary = target.with_extension("toml.vaht-new");
        let written = std::fs::write(&temporary, document.to_string())
            .and_then(|()| match std::fs::metadata(&target) {
                Ok(metadata) => std::fs::set_permissions(&temporary, metadata.permissions()),
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
                Err(error) => Err(error),
            })
            .and_then(|()| std::fs::rename(&temporary, &target));
        if written.is_err() {
            // The temporary file, if made, is of no use; its own error
            // matters less than the one returned.
            let _ = std::fs::remove_file(&temporary);
        }
        written.map_err(|error| ConfigError::Write { path, error })
    }

    /// Takes `key`, its parts, out of `document`, if it is there: the setting
    /// is back to its default.
    fn remove_setting(document: &mut toml_edit::DocumentMut, key: &[String]) {
        let Some((last, path)) = key.split_last() else {
            return;
        };
        let mut table: Option<&mut dyn toml_edit::TableLike> = Some(document.as_table_mut());
        for part in path {
            table = table.and_then(|table| table.get_mut(part)?.as_table_like_mut());
        }
        if let Some(table) = table {
            table.remove(last);
        }
    }

    /// Sets `key`, its parts, to `value` in `document`, making the tables
    /// on the way.
    fn write_setting(
        document: &mut toml_edit::DocumentMut,
        key: &[String],
        value: toml_edit::Value,
    ) {
        let Some((last, path)) = key.split_last() else {
            return;
        };
        if path.is_empty() {
            let is_new = !document.contains_key(last);
            Self::insert_keeping_comment(document.as_table_mut(), last, value);
            if is_new {
                Self::keep_leading_comment_first(document, last);
            }
            return;
        }
        let mut table: &mut dyn toml_edit::TableLike = document.as_table_mut();
        for part in path {
            let item = table.entry(part).or_insert_with(|| {
                // Shown only once it holds a value itself.
                let mut new = toml_edit::Table::new();
                new.set_implicit(true);
                toml_edit::Item::Table(new)
            });
            if item.as_table_like().is_none() {
                *item = toml_edit::Item::Table(toml_edit::Table::new());
            }
            let Some(next) = item.as_table_like_mut() else {
                return;
            };
            table = next;
        }
        Self::insert_keeping_comment(table, last, value);
    }

    /// Sets `name` in `table` to `value`, keeping the comment beside the
    /// value it replaces.
    fn insert_keeping_comment(
        table: &mut dyn toml_edit::TableLike,
        name: &str,
        mut value: toml_edit::Value,
    ) {
        if let Some(replaced) = table.get(name).and_then(toml_edit::Item::as_value) {
            *value.decor_mut() = replaced.decor().clone();
        }
        table.insert(name, toml_edit::Item::Value(value));
    }

    /// Moves the file's opening comment, which belongs to its first table, onto
    /// the top-level key `name` just added.
    ///
    /// A key is written above every table, and the comment would otherwise
    /// follow it.
    fn keep_leading_comment_first(document: &mut toml_edit::DocumentMut, name: &str) {
        let first_table = document
            .iter_mut()
            .filter_map(|(_, item)| item.as_table_mut())
            .min_by_key(|table| table.position().unwrap_or(isize::MAX));
        let Some(table) = first_table else {
            return;
        };
        let leading = table
            .decor()
            .prefix()
            .and_then(|prefix| prefix.as_str())
            .unwrap_or_default()
            .to_owned();
        if !leading.trim_start().starts_with('#') {
            return;
        }
        table.decor_mut().set_prefix("\n");
        if let Some(mut key) = document.key_mut(name) {
            key.leaf_decor_mut().set_prefix(leading);
        }
    }

    /// Returns the line and column, from 1, of byte `offset` in `text`.
    fn line_and_column(text: &str, offset: usize) -> (usize, usize) {
        let before = &text[..offset.min(text.len())];
        let line = before.matches('\n').count() + 1;
        let column = before
            .rfind('\n')
            .map_or(before.len(), |newline| before.len() - newline - 1)
            + 1;
        (line, column)
    }

    /// Reads `settings.toml` as a table, or its built-in version.
    ///
    /// # Errors
    ///
    /// Returns an error if it cannot be read or is not TOML.
    pub(crate) fn settings_table(&self) -> Result<toml::Table, ConfigError> {
        let [_, settings, ..] = Config::FILES;
        settings.read_table(&self.directory)
    }

    /// Watches the directory, unless it already is or the directory does
    /// not exist; a reload tries again.
    pub(crate) fn watch(
        &mut self,
        handle: &LoopHandle<'static, Compositor>,
        ledger: &ResourceLedger,
    ) {
        if self.watch.is_some() && !self.is_watch_stale {
            return;
        }
        match ConfigWatch::start(handle, ledger, &self.directory) {
            Ok(watch) => {
                self.watch = Some(watch);
                self.is_watch_stale = false;
                tracing::debug!(
                    directory = %self.directory.display(),
                    "watching the configuration"
                );
            }
            Err(error) => tracing::debug!(
                error = &error as &dyn std::error::Error,
                directory = %self.directory.display(),
                "not watching the configuration; it reloads on SIGHUP or the reload action"
            ),
        }
    }

    /// Notes that a configuration or style file changed, and schedules a reload
    /// once things settle.
    ///
    /// With `needs_new_watch`, the directory or its styles directory came or
    /// went too.
    pub(crate) fn note_change(
        &mut self,
        needs_new_watch: bool,
        handle: &LoopHandle<'static, Compositor>,
        ledger: &ResourceLedger,
    ) {
        self.is_watch_stale |= needs_new_watch;
        match Timer::once(
            handle,
            ledger,
            Self::RELOAD_DELAY,
            Compositor::reload_configuration,
        ) {
            // Replacing a pending timer cancels it: the burst goes on.
            Ok(timer) => self.reload_timer = Some(timer),
            Err(error) => tracing::warn!(
                error = &error as &dyn std::error::Error,
                "could not schedule a configuration reload"
            ),
        }
    }
}

#[cfg(test)]
mod tests {
    use std::os::unix::fs::PermissionsExt as _;

    use super::*;

    #[test]
    fn a_linked_file_is_written_where_it_is_and_keeps_its_permissions() {
        let directory =
            tempfile::tempdir().expect("the system's temporary directory takes new directories");
        let kept = directory.path().join("dotfiles");
        std::fs::create_dir(&kept).expect("a test's temporary directory takes directories");
        let file = kept.join("settings.toml");
        std::fs::write(&file, "").expect("a test's temporary directory takes files");
        std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o600))
            .expect("the test owns the file it changes");
        let link = directory.path().join("settings.toml");
        std::os::unix::fs::symlink(&file, &link).expect("a test's temporary directory takes links");
        let document: toml_edit::DocumentMut =
            "a = 1\n".parse().expect("the test's TOML is well-formed");
        ConfigSource::write_document(link.clone(), &document).expect("the file is writable");
        assert!(
            std::fs::symlink_metadata(&link)
                .expect("the link is there")
                .is_symlink()
        );
        assert_eq!(
            std::fs::read_to_string(&file).expect("the file is there"),
            "a = 1\n"
        );
        let mode = std::fs::metadata(&file)
            .expect("the file is there")
            .permissions()
            .mode();
        assert_eq!(mode & 0o777, 0o600);
    }

    #[test]
    fn settings_are_written_into_their_tables_keeping_the_rest() {
        let directory =
            tempfile::tempdir().expect("the system's temporary directory takes new directories");
        let path = directory.path().join("settings.toml");
        std::fs::write(&path, "# Mine.\n[focus]\nmodel = \"click\" # how\n")
            .expect("a test's temporary directory takes files");
        let source = ConfigSource::new(directory.path().to_path_buf());
        let key = |text: &str| text.split('.').map(str::to_owned).collect::<Vec<_>>();
        let (style, model, delay, speed) = (
            key("style"),
            key("focus.model"),
            key("taskbar.auto_hide_delay_milliseconds"),
            vec![
                "input".to_owned(),
                "device".to_owned(),
                "My Mouse".to_owned(),
                "accel_speed".to_owned(),
            ],
        );
        source
            .write_settings(&[
                (&style, Some("\"mine\"")),
                (&model, Some("\"sloppy\"")),
                (&delay, Some("250")),
                (&speed, Some("0.5")),
            ])
            .expect("a test's temporary directory takes files");
        let written =
            std::fs::read_to_string(&path).expect("the file was written before it is read");
        assert_eq!(
            written,
            "# Mine.\nstyle = \"mine\"\n\n[focus]\nmodel = \"sloppy\" # how\n\n[taskbar]\n\
             auto_hide_delay_milliseconds = 250\n\n[input.device.\"My Mouse\"]\naccel_speed = 0.5\n"
        );
    }

    #[test]
    fn a_setting_put_back_to_its_default_leaves_the_file_but_not_its_comments() {
        let directory =
            tempfile::tempdir().expect("the system's temporary directory takes new directories");
        let path = directory.path().join("settings.toml");
        std::fs::write(
            &path,
            "# Mine.\n[focus]\nmodel = \"click\" # how\nauto_raise = true # why\n\n[blur]\n\
             passes = 5\n",
        )
        .expect("a test's temporary directory takes files");
        let source = ConfigSource::new(directory.path().to_path_buf());
        let key = |text: &str| text.split('.').map(str::to_owned).collect::<Vec<_>>();
        let (model, passes, missing) =
            (key("focus.model"), key("blur.passes"), key("taskbar.rows"));
        source
            .write_settings(&[(&model, None), (&passes, None), (&missing, None)])
            .expect("a test's temporary directory takes files");
        assert_eq!(
            std::fs::read_to_string(&path).expect("the file was written before it is read"),
            "# Mine.\n[focus]\nauto_raise = true # why\n\n[blur]\n",
            "the keys are gone; the comment of the one kept, and the file's own, stay"
        );
    }

    /// A profile named `name` with one output on `connector`.
    fn profile(name: &str, connector: &str) -> toml_edit::Table {
        let mut table = toml_edit::Table::new();
        table["name"] = toml_edit::value(name);
        table["outputs"] = toml_edit::value(
            [connector]
                .iter()
                .map(|connector| {
                    let mut entry = toml_edit::InlineTable::new();
                    entry.insert("match", {
                        let mut matcher = toml_edit::InlineTable::new();
                        matcher.insert("connector", (*connector).into());
                        matcher.into()
                    });
                    toml_edit::Value::from(entry)
                })
                .collect::<toml_edit::Array>(),
        );
        table
    }

    /// Returns the change that writes `table` among the profiles.
    fn put(table: toml_edit::Table) -> impl FnOnce(&mut ProfileList<'_>) -> Result<(), String> {
        |profiles| {
            profiles.put(table);
            Ok(())
        }
    }

    #[test]
    fn a_profile_is_written_after_the_rest_and_replaces_one_of_its_name_in_place() {
        let directory =
            tempfile::tempdir().expect("the system's temporary directory takes new directories");
        let path = directory.path().join("outputs.toml");
        let source = ConfigSource::new(directory.path().to_path_buf());
        // No file yet: one is made.
        source
            .edit_profiles(put(profile("desk", "DP-2")))
            .expect("a test's temporary directory takes files");
        assert!(
            std::fs::read_to_string(&path)
                .expect("the file was written before it is read")
                .contains("name = \"desk\"")
        );

        std::fs::write(
            &path,
            "# Mine.\n[[output]]\nmatch = { connector = \"DP-2\" } # the right one\n\n\
             # The first.\n[[profile]]\nname = \"one\"\noutputs = []\n\n\
             # The second.\n[[profile]]\nname = \"two\"\noutputs = []\n",
        )
        .expect("a test's temporary directory takes files");
        source
            .edit_profiles(put(profile("one", "HDMI-A-1")))
            .expect("a test's temporary directory takes files");
        source
            .edit_profiles(put(profile("three", "DP-1")))
            .expect("a test's temporary directory takes files");
        let text = std::fs::read_to_string(&path).expect("the file was written before it is read");
        assert!(
            text.contains("# Mine.") && text.contains("# the right one"),
            "{text}"
        );
        assert!(
            text.contains("# The first.") && text.contains("# The second."),
            "{text}"
        );
        let place = |needle: &str| {
            text.find(needle)
                .unwrap_or_else(|| panic!("{needle} in {text}"))
        };
        assert!(
            place("HDMI-A-1") < place("name = \"two\"")
                && place("name = \"two\"") < place("name = \"three\""),
            "replaced where it was, the new one last: {text}"
        );
        assert_eq!(text.matches("name = \"one\"").count(), 1, "{text}");
        // A profile saved over keeps its audio sinks and `cycle`.
        std::fs::write(
            &path,
            "[[profile]]\nname = \"desk\"\naudio = [\"alsa_output.*\"]\ncycle = false\n\
             outputs = []\n",
        )
        .expect("a test's temporary directory takes files");
        source
            .edit_profiles(put(profile("desk", "DP-2")))
            .expect("a test's temporary directory takes files");
        let kept = std::fs::read_to_string(&path).expect("the file was written before it is read");
        assert!(
            kept.contains("audio = [\"alsa_output.*\"]")
                && kept.contains("cycle = false")
                && kept.contains("DP-2"),
            "{kept}"
        );
        // A file that is not TOML is left as it is, and the error says where.
        std::fs::write(&path, "[[profile\n").expect("a test's temporary directory takes files");
        assert!(source.edit_profiles(put(profile("x", "y"))).is_err());
        assert_eq!(
            std::fs::read_to_string(&path).expect("the file was written before it is read"),
            "[[profile\n"
        );
    }
}
