//! Finding icons by name, and applications' icons by app id.
//!
//! [`IconStore`] looks the way desktops do, as the icon theme and desktop
//! entry specifications describe, and then somewhat further, so a window
//! that has an icon anywhere on the system shows it:
//!
//! - **Where:** the directory an application brings its own icons in (a tray
//!   item's `IconThemePath`), then the icon themes in `~/.icons` and each XDG
//!   data directory's `icons` (and the Flatpak and Snap ones, which a session
//!   not started through a login shell may lack in `XDG_DATA_DIRS`), then the
//!   `pixmaps` directories.
//! - **Which theme:** the one named (the GTK settings', by default), the
//!   themes it `Inherits`, `hicolor`, and then every other theme installed:
//!   an application's icon often lives in only one theme.
//! - **Which file:** a theme's `index.theme` says its directories and their
//!   sizes; a theme without one is read as `hicolor` is laid out (`NxN` and
//!   `scalable`, each with `apps`, `status`, `devices` and `panel`). The size
//!   asked for is matched exactly, else a scalable picture (drawn at the size,
//!   sharper than any picture resized), else the closest bigger picture, else
//!   the closest smaller.
//! - **Which format:** PNG, SVG (and gzipped SVG), XPM, and the other raster
//!   formats [`crate::raster`] reads, in `pixmaps` and an application's own
//!   directory; themes hold PNG, SVG and XPM.
//! - **Which name:** as written, without an extension it was given, and in
//!   lower case (a class `Firefox` has an icon `firefox`).
//! - **Which entry:** an app id finds its desktop entry by file name (exactly,
//!   in any case, or as the last part of a reverse-DNS name), by its
//!   `StartupWMClass`, by the program its `Exec` runs, or by its `Name`, in
//!   that order, in the entries of every data directory and the directories
//!   in them. The entry's `Icon` names the icon, and without one the app id
//!   itself is tried as a name.
//!
//! Lookups are cached, misses too, until [`IconStore::forget`]. A store
//! finding icons in the background then goes on showing what it had found
//! until it has looked again; and while it looks for an icon at a new size,
//! it gives the one it has at another, which is resized as it is drawn. So
//! nothing shown goes blank meanwhile.

use std::collections::{BTreeSet, HashMap};
use std::path::{Path, PathBuf};

use super::Icon;

mod desktop_entry;
mod theme;

use self::desktop_entry::DesktopEntryIconKeys;
use self::theme::{ThemeDirectory, ThemeIndex};

/// The file name extensions of the pictures vaht reads as icons, in the order
/// they are tried.
const EXTENSIONS: [&str; 10] = [
    "png", "svg", "svgz", "xpm", "ico", "webp", "jpg", "jpeg", "bmp", "gif",
];

/// The extensions an icon theme's directories hold pictures in.
const THEME_EXTENSIONS: [&str; 4] = ["png", "svg", "svgz", "xpm"];

/// Finds and keeps icons, from the XDG data directories.
#[derive(Debug, Default)]
pub struct IconStore {
    /// Where to look, most important first.
    data_directories: Vec<PathBuf>,
    /// The directories holding icon themes, most important first.
    theme_roots: Vec<PathBuf>,
    /// The icon theme to prefer, if one is named.
    theme: Option<String>,
    /// The icon theme GTK's settings files name, preferred while no other is.
    files_theme: Option<String>,
    /// Icons found (or not) by name, size and the application's own
    /// directory.
    by_name: HashMap<(String, u32, Option<PathBuf>), Option<Icon>>,
    /// Icon names found (or not) by app id.
    names_by_app_id: HashMap<String, Option<String>>,
    /// The themes to look in, in order; read when first needed.
    themes: Option<Vec<String>>,
    /// Each theme's directories, by theme.
    theme_directories: HashMap<String, Vec<ThemeDirectory>>,
    /// The desktop entries; read when first needed.
    entries: Option<Vec<DesktopEntryIconKeys>>,
    /// The thread finding icons, if they are found in the background.
    background: Option<Background>,
}

/// What a lookup is for: an icon's name, its size, and the directory of
/// the application's own icons.
type NamedKey = (String, u32, Option<PathBuf>);

/// Something a store's thread is asked to find.
#[derive(Debug)]
enum Request {
    /// The icon `key` names.
    Named(u64, NamedKey),
    /// The icon of an application, at a size.
    App(u64, (String, u32)),
    /// Prefer this theme from now on.
    Theme(Option<String>),
    /// Look again at what is installed.
    Forget,
}

/// What a store's thread found.
#[derive(Debug)]
enum Reply {
    /// The icon `key` names, if there is one.
    Named(u64, NamedKey, Option<Icon>),
    /// The icon of an application at a size, if there is one.
    App(u64, (String, u32), Option<Icon>),
}

/// Finds icons on a thread of its own.
///
/// Looking for one (reading themes and desktop entries, decoding pictures)
/// then never holds anything up.
#[derive(Debug)]
struct Background {
    /// Asks the thread.
    requests: std::sync::mpsc::Sender<Request>,
    /// What the thread found.
    replies: std::sync::mpsc::Receiver<Reply>,
    /// Counts the times everything was forgotten, so what a lookup begun
    /// before is not taken for what is installed now.
    generation: u64,
    /// The lookups asked for and not answered.
    asked: std::collections::HashSet<NamedKey>,
    /// The applications' icons asked for and not answered.
    apps_asked: std::collections::HashSet<(String, u32)>,
    /// Applications' icons found (or not), by app id and size.
    apps: HashMap<(String, u32), Option<Icon>>,
    /// What was found by name before everything was forgotten and has not
    /// been looked up again.
    forgotten_named: HashMap<NamedKey, Option<Icon>>,
    /// The same for applications' icons.
    forgotten_apps: HashMap<(String, u32), Option<Icon>>,
}

impl Background {
    /// Returns what to give for `key`, an icon by name, while it is looked up.
    ///
    /// What was found for it before everything was forgotten, else the same
    /// icon at another size, among `found` and the forgotten.
    fn named_meanwhile(
        &self,
        key: &NamedKey,
        found: &HashMap<NamedKey, Option<Icon>>,
    ) -> Option<Icon> {
        if let Some(forgotten) = self.forgotten_named.get(key) {
            return forgotten.clone();
        }
        let (name, _, own_directory) = key;
        Self::largest(
            found
                .iter()
                .chain(&self.forgotten_named)
                .filter(|((other, _, directory), _)| other == name && directory == own_directory)
                .map(|((_, size, _), icon)| (*size, icon)),
        )
    }

    /// Returns what to give for `key`, an application's icon, while it is
    /// looked up, as [`Self::named_meanwhile`] does.
    fn app_meanwhile(&self, key: &(String, u32)) -> Option<Icon> {
        if let Some(forgotten) = self.forgotten_apps.get(key) {
            return forgotten.clone();
        }
        Self::largest(
            self.apps
                .iter()
                .chain(&self.forgotten_apps)
                .filter(|((app_id, _), _)| *app_id == key.0)
                .map(|((_, size), icon)| (*size, icon)),
        )
    }

    /// Returns the icon of the largest size among `sized` that has one: the
    /// one that resizes best.
    fn largest<'icon>(sized: impl Iterator<Item = (u32, &'icon Option<Icon>)>) -> Option<Icon> {
        sized
            .filter_map(|(size, icon)| Some((size, icon.as_ref()?)))
            .max_by_key(|&(size, _)| size)
            .map(|(_, icon)| icon.clone())
    }
}

impl IconStore {
    /// The theme directories icons are looked for in: applications', and
    /// the status icons tray items show.
    const CONTEXTS: [&str; 4] = ["apps", "status", "devices", "panel"];

    /// Where Flatpak and Snap put the entries and icons they export, which a
    /// session's `XDG_DATA_DIRS` does not always name.
    const EXTRA_DATA_DIRECTORIES: [&str; 2] =
        ["/var/lib/flatpak/exports/share", "/var/lib/snapd/desktop"];

    /// Returns the data directories the store looks in, most important
    /// first.
    #[must_use]
    pub fn data_directories(&self) -> &[PathBuf] {
        &self.data_directories
    }

    /// Creates a store looking in `data_directories`, most important first.
    #[must_use]
    pub fn new(data_directories: Vec<PathBuf>) -> Self {
        let theme_roots = data_directories
            .iter()
            .map(|directory| directory.join("icons"))
            .collect();
        Self {
            data_directories,
            theme_roots,
            ..Self::default()
        }
    }

    /// Creates a store looking where the environment says.
    ///
    /// That is `XDG_DATA_HOME` (or `~/.local/share`), then `XDG_DATA_DIRS`,
    /// and the icon theme the GTK settings name.
    #[must_use]
    pub fn from_environment() -> Self {
        let base = vaht_ipc::places::base_directories();
        let user_home = vaht_ipc::places::home();
        let home = base.get_data_home();
        let shared = base.get_data_dirs();
        let mut directories: Vec<PathBuf> = Vec::new();
        let flatpak = user_home
            .iter()
            .map(|home| home.join(".local/share/flatpak/exports/share"))
            .chain(Self::EXTRA_DATA_DIRECTORIES.iter().map(PathBuf::from));
        for directory in home.into_iter().chain(shared).chain(flatpak) {
            if directory.is_absolute() && !directories.contains(&directory) {
                directories.push(directory);
            }
        }
        let mut store = Self::new(directories);
        // The icon directory older programs expect in the home directory.
        if let Some(home) = &user_home {
            store.theme_roots.insert(0, home.join(".icons"));
        }
        store.files_theme = base
            .get_config_home()
            .as_deref()
            .and_then(Self::gtk_icon_theme);
        store.theme.clone_from(&store.files_theme);
        store
    }

    /// Prefers the icon theme `name`, or none to go back to the GTK
    /// settings' (as [`IconStore::from_environment`] found them).
    pub fn set_theme(&mut self, name: Option<String>) {
        let name = name.or_else(|| self.files_theme.clone());
        if let Some(background) = &self.background {
            // The worker is gone only while the store is dropped, when no answer is wanted.
            let _ = background.requests.send(Request::Theme(name.clone()));
        }
        self.theme = name;
        self.forget();
    }

    /// Returns the icon theme the GTK settings in `config` (`~/.config`)
    /// name, if they name one.
    fn gtk_icon_theme(config: &Path) -> Option<String> {
        ["gtk-3.0", "gtk-4.0"].iter().find_map(|version| {
            let text = std::fs::read_to_string(config.join(version).join("settings.ini")).ok()?;
            text.lines().find_map(|line| {
                let (key, value) = line.split_once('=')?;
                (key.trim() == "gtk-icon-theme-name")
                    .then(|| value.trim().to_owned())
                    .filter(|name| !name.is_empty())
            })
        })
    }

    /// Returns the icon of the application `app_id`, `size` wide, if one
    /// is found.
    pub fn app_icon(&mut self, app_id: &str, size: u32) -> Option<Icon> {
        if app_id.is_empty() {
            return None;
        }
        if let Some(background) = &mut self.background {
            let key = (app_id.to_owned(), size);
            if let Some(icon) = background.apps.get(&key) {
                return icon.clone();
            }
            let meanwhile = background.app_meanwhile(&key);
            if background.apps_asked.insert(key.clone()) {
                // The worker is gone only while the store is dropped, when no answer is wanted.
                let _ = background
                    .requests
                    .send(Request::App(background.generation, key));
            }
            return meanwhile;
        }
        let name = if let Some(name) = self.names_by_app_id.get(app_id) {
            name.clone()
        } else {
            let name = self.icon_name_of(app_id);
            self.names_by_app_id.insert(app_id.to_owned(), name.clone());
            name
        };
        // The entry's icon, else the app id as a name; and a reverse-DNS app
        // id's last part, which is how such applications often name theirs.
        let last = app_id.rsplit('.').next().unwrap_or(app_id);
        name.iter()
            .map(String::as_str)
            .chain([app_id, last])
            .find_map(|name| self.named(name, size))
    }

    /// Returns the icon named `name` (or at the absolute path `name`),
    /// `size` wide, if one is found.
    pub fn named(&mut self, name: &str, size: u32) -> Option<Icon> {
        self.named_in(name, size, None)
    }

    /// Returns the icon named `name`, `size` wide.
    ///
    /// It looks first in `own_directory`, the icons an application brings
    /// along (a tray item's `IconThemePath`).
    ///
    /// Its own files, or a theme inside it.
    pub fn named_in(
        &mut self,
        name: &str,
        size: u32,
        own_directory: Option<&Path>,
    ) -> Option<Icon> {
        let key = (name.to_owned(), size, own_directory.map(Path::to_path_buf));
        if let Some(icon) = self.by_name.get(&key) {
            return icon.clone();
        }
        if let Some(background) = &mut self.background {
            let meanwhile = background.named_meanwhile(&key, &self.by_name);
            if background.asked.insert(key.clone()) {
                // The worker is gone only while the store is dropped, when no answer is wanted.
                let _ = background
                    .requests
                    .send(Request::Named(background.generation, key));
            }
            return meanwhile;
        }
        let icon = self.find_file(name, size, own_directory).and_then(|path| {
            Icon::load(&path, size)
                .inspect_err(|error| {
                    tracing::debug!(
                        error = error as &dyn std::error::Error,
                        "an icon was not used"
                    );
                })
                .ok()
        });
        self.by_name.insert(key, icon.clone());
        icon
    }

    /// Forgets every lookup, so icons installed since are found.
    pub fn forget(&mut self) {
        if let Some(background) = &mut self.background {
            background.generation += 1;
            background.asked.clear();
            background.apps_asked.clear();
            background.forgotten_apps.extend(background.apps.drain());
            background.forgotten_named.extend(self.by_name.drain());
            // The worker is gone only while the store is dropped, when no answer is wanted.
            let _ = background.requests.send(Request::Forget);
        }
        self.by_name.clear();
        self.names_by_app_id.clear();
        self.themes = None;
        self.theme_directories.clear();
        self.entries = None;
    }

    /// Has the store find icons on a thread of its own from now on.
    ///
    /// A lookup of an icon not found yet returns none at once and starts the
    /// search. `notify` is called, from that thread, whenever something was
    /// found; [`IconStore::receive`] then takes it in, and the lookup again
    /// returns it.
    #[must_use]
    pub fn in_background(mut self, notify: impl Fn() + Send + Sync + 'static) -> Self {
        let (requests, asked) = std::sync::mpsc::channel();
        let (answers, replies) = std::sync::mpsc::channel();
        let mut finder = Self {
            data_directories: self.data_directories.clone(),
            theme_roots: self.theme_roots.clone(),
            theme: self.theme.clone(),
            files_theme: self.files_theme.clone(),
            ..Self::default()
        };
        let spawned = std::thread::Builder::new()
            .name("icons".to_owned())
            .spawn(move || {
                for request in asked {
                    let reply = match request {
                        Request::Named(asked_at, key) => {
                            let icon = finder.named_in(&key.0, key.1, key.2.as_deref());
                            Reply::Named(asked_at, key, icon)
                        }
                        Request::App(asked_at, key) => {
                            let icon = finder.app_icon(&key.0, key.1);
                            Reply::App(asked_at, key, icon)
                        }
                        Request::Theme(theme) => {
                            finder.theme = theme;
                            continue;
                        }
                        Request::Forget => {
                            finder.forget();
                            continue;
                        }
                    };
                    if answers.send(reply).is_err() {
                        return;
                    }
                    notify();
                }
            });
        match spawned {
            Ok(_) => {
                self.background = Some(Background {
                    requests,
                    replies,
                    generation: 0,
                    asked: std::collections::HashSet::new(),
                    apps_asked: std::collections::HashSet::new(),
                    apps: HashMap::new(),
                    forgotten_named: HashMap::new(),
                    forgotten_apps: HashMap::new(),
                });
            }
            Err(error) => tracing::warn!(
                error = &error as &dyn std::error::Error,
                "icons are found here, not on a thread of their own"
            ),
        }
        self
    }

    /// Returns how many lookups the store's thread has not answered yet.
    #[must_use]
    pub fn pending(&self) -> usize {
        self.background.as_ref().map_or(0, |background| {
            background.asked.len() + background.apps_asked.len()
        })
    }

    /// Takes in what the store's thread has found since the last call.
    ///
    /// Returns whether any icon was found, or one shown since before a
    /// [`Self::forget`] is gone, so what shows should be looked at again.
    pub fn receive(&mut self) -> bool {
        let Some(background) = &mut self.background else {
            return false;
        };
        let mut found = false;
        while let Ok(reply) = background.replies.try_recv() {
            match reply {
                Reply::Named(asked_at, key, icon) if asked_at == background.generation => {
                    background.asked.remove(&key);
                    let forgotten = background.forgotten_named.remove(&key).flatten();
                    found |= icon.is_some() || forgotten.is_some();
                    self.by_name.insert(key, icon);
                }
                Reply::App(asked_at, key, icon) if asked_at == background.generation => {
                    background.apps_asked.remove(&key);
                    let forgotten = background.forgotten_apps.remove(&key).flatten();
                    found |= icon.is_some() || forgotten.is_some();
                    background.apps.insert(key, icon);
                }
                Reply::Named(..) | Reply::App(..) => {}
            }
        }
        found
    }

    /// Returns the names to look for: `name` in lower case, without a
    /// picture's extension.
    ///
    /// `foo.png` is the icon `foo`.
    fn name_candidates(name: &str) -> Vec<String> {
        let stem = Path::new(name)
            .extension()
            .and_then(|extension| extension.to_str())
            .filter(|extension| {
                EXTENSIONS
                    .iter()
                    .any(|known| known.eq_ignore_ascii_case(extension))
            })
            .and_then(|_| name.rsplit_once('.').map(|(stem, _)| stem))
            .unwrap_or(name);
        let mut names = vec![stem.to_owned()];
        let lower = stem.to_lowercase();
        if lower != stem {
            names.push(lower);
        }
        names
    }

    /// Returns the file of the icon `name` best for `size`, from
    /// `own_directory` first, then from the themes, then from `pixmaps`.
    fn find_file(
        &mut self,
        name: &str,
        size: u32,
        own_directory: Option<&Path>,
    ) -> Option<PathBuf> {
        let path = Path::new(name);
        if path.is_absolute() {
            return path.is_file().then(|| path.to_path_buf());
        }
        if name.contains('/') || name.is_empty() {
            return None;
        }
        let own = own_directory.filter(|directory| directory.is_absolute());
        for candidate in Self::name_candidates(name) {
            if let Some(file) = self.find_candidate(&candidate, size, own) {
                return Some(file);
            }
        }
        None
    }

    /// Returns the file of the icon `name` (one name to look for) best for
    /// `size`.
    fn find_candidate(&mut self, name: &str, size: u32, own: Option<&Path>) -> Option<PathBuf> {
        let in_directory = |directory: &Path, extensions: &[&str]| {
            extensions
                .iter()
                .map(|extension| directory.join(format!("{name}.{extension}")))
                .find(|file| file.is_file())
        };
        if let Some(directory) = own
            && let Some(file) = in_directory(directory, &EXTENSIONS)
        {
            return Some(file);
        }
        if let Some(directory) = own {
            let own_themes = [directory.join("hicolor"), directory.to_path_buf()];
            if let Some(file) = own_themes.iter().find_map(|theme| {
                let directories = Self::guessed_directories(theme);
                Self::best_in(&directories, name, size)
            }) {
                return Some(file);
            }
        }
        for theme in self.theme_names() {
            let directories = self.directories_of(&theme);
            if let Some(file) = Self::best_in(&directories, name, size) {
                return Some(file);
            }
        }
        self.data_directories
            .iter()
            .find_map(|directory| in_directory(&directory.join("pixmaps"), &EXTENSIONS))
    }

    /// Returns the themes to look in, in order: the one named, what it
    /// inherits, `hicolor`, and every other theme installed.
    fn theme_names(&mut self) -> Vec<String> {
        if let Some(names) = &self.themes {
            return names.clone();
        }
        let mut names: Vec<String> = Vec::new();
        let mut queue: Vec<String> = self.theme.iter().cloned().collect();
        queue.push("hicolor".to_owned());
        while !queue.is_empty() {
            let name = queue.remove(0);
            if names.contains(&name) {
                continue;
            }
            let inherited = self.index_of(&name).map(|index| index.inherits);
            names.push(name);
            queue.splice(0..0, inherited.unwrap_or_default());
        }
        // Every other theme there is, by name.
        let others: BTreeSet<String> = self
            .theme_roots
            .iter()
            .filter_map(|root| std::fs::read_dir(root).ok())
            .flat_map(|entries| entries.filter_map(Result::ok))
            .filter(|entry| entry.path().is_dir())
            .filter_map(|entry| entry.file_name().into_string().ok())
            .collect();
        let fresh: Vec<String> = others
            .into_iter()
            .filter(|name| !names.contains(name))
            .collect();
        names.extend(fresh);
        self.themes = Some(names.clone());
        names
    }

    /// Returns where the theme `name` is: each root it has a directory in.
    fn theme_paths(&self, name: &str) -> Vec<PathBuf> {
        self.theme_roots
            .iter()
            .map(|root| root.join(name))
            .filter(|path| path.is_dir())
            .collect()
    }

    /// Returns what the first `index.theme` of the theme `name` says.
    fn index_of(&self, name: &str) -> Option<ThemeIndex> {
        self.theme_paths(name).iter().find_map(|path| {
            let text = std::fs::read_to_string(path.join("index.theme")).ok()?;
            Some(ThemeIndex::parse(&text))
        })
    }

    /// Returns the directories of the theme `name`, as its `index.theme` lists
    /// them.
    ///
    /// A theme without one is laid out as `hicolor` is.
    fn directories_of(&mut self, name: &str) -> Vec<ThemeDirectory> {
        if let Some(directories) = self.theme_directories.get(name) {
            return directories.clone();
        }
        let paths = self.theme_paths(name);
        let index = self.index_of(name);
        let directories: Vec<ThemeDirectory> = paths
            .iter()
            .flat_map(|path| match &index {
                Some(index) if !index.directories.is_empty() => index
                    .directories
                    .iter()
                    .map(|listed| ThemeDirectory {
                        path: path.join(&listed.relative),
                        size: listed.size,
                        scalable_range: listed.scalable_range,
                    })
                    .collect::<Vec<_>>(),
                Some(_) | None => Self::guessed_directories(path),
            })
            .collect();
        self.theme_directories
            .insert(name.to_owned(), directories.clone());
        directories
    }

    /// Returns the directories of the theme at `theme` laid out as `hicolor`
    /// is: `NxN/<context>/` and `scalable/<context>/`.
    fn guessed_directories(theme: &Path) -> Vec<ThemeDirectory> {
        let Ok(entries) = std::fs::read_dir(theme) else {
            return Vec::new();
        };
        let mut directories = Vec::new();
        for entry in entries.filter_map(Result::ok) {
            let name = entry.file_name();
            let Some(name) = name.to_str() else {
                continue;
            };
            let is_scalable = name == "scalable";
            let pixels = name.split_once('x').and_then(|(width, height)| {
                let pixels: u32 = width.parse().ok()?;
                (height.parse::<u32>().ok()? == pixels).then_some(pixels)
            });
            if !is_scalable && pixels.is_none() {
                continue;
            }
            for context in Self::CONTEXTS {
                directories.push(ThemeDirectory {
                    path: entry.path().join(context),
                    size: pixels.unwrap_or(0),
                    scalable_range: is_scalable.then_some((1, u32::MAX)),
                });
            }
        }
        directories
    }

    /// Returns the file of the icon `name` best for `size` in `directories`.
    ///
    /// A picture exactly that big is best, then a scalable one, then the
    /// closest bigger picture, then the closest smaller.
    fn best_in(directories: &[ThemeDirectory], name: &str, size: u32) -> Option<PathBuf> {
        let mut ranked: Vec<&ThemeDirectory> = directories.iter().collect();
        ranked.sort_by_key(|directory| directory.rank(size));
        ranked.into_iter().find_map(|directory| {
            THEME_EXTENSIONS
                .iter()
                .map(|extension| directory.path.join(format!("{name}.{extension}")))
                .find(|file| file.is_file())
        })
    }

    /// Returns the icon name the desktop entry of `app_id` gives, if it
    /// has one.
    fn icon_name_of(&mut self, app_id: &str) -> Option<String> {
        let entries = self.entries.get_or_insert_with(|| {
            let mut entries = Vec::new();
            for directory in &self.data_directories {
                Self::read_entries(&directory.join("applications"), 3, &mut entries);
            }
            entries
        });
        let last = |stem: &str| stem.rsplit('.').next().unwrap_or(stem).to_owned();
        let same = |text: &Option<String>| {
            text.as_deref()
                .is_some_and(|text| text.eq_ignore_ascii_case(app_id))
        };
        let passes: [&dyn Fn(&DesktopEntryIconKeys) -> bool; 5] = [
            &|entry| entry.stem == app_id,
            &|entry| {
                entry.stem.eq_ignore_ascii_case(app_id)
                    || last(&entry.stem).eq_ignore_ascii_case(app_id)
            },
            &|entry| same(&entry.window_class),
            &|entry| same(&entry.program),
            &|entry| same(&entry.name),
        ];
        // Of entries that match, one that is the application itself comes
        // before one that runs it with arguments (a browser's web apps run
        // the browser too).
        passes.iter().find_map(|matches| {
            let found = || {
                entries
                    .iter()
                    .filter(|entry| matches(entry) && entry.icon.is_some())
            };
            found()
                .find(|entry| entry.is_plain)
                .or_else(|| found().next())
                .and_then(|entry| entry.icon.clone())
        })
    }

    /// Reads the desktop entries in `directory`, and in the directories in it,
    /// `depth` levels down, into `entries`.
    ///
    /// An entry may be in a subdirectory. They are sorted by name so the
    /// result does not depend on the order the file system lists them in.
    fn read_entries(directory: &Path, depth: u32, entries: &mut Vec<DesktopEntryIconKeys>) {
        let Ok(listing) = std::fs::read_dir(directory) else {
            return;
        };
        let mut paths: Vec<PathBuf> = listing
            .filter_map(Result::ok)
            .map(|entry| entry.path())
            .collect();
        paths.sort();
        for path in paths {
            if path.is_dir() {
                if depth > 0 {
                    Self::read_entries(&path, depth - 1, entries);
                }
            } else if let Some(entry) = DesktopEntryIconKeys::read(&path) {
                entries.push(entry);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::fmt::Write as _;

    use tiny_skia::Pixmap;

    use super::*;
    use crate::Color;
    use crate::color::ToSkia;

    /// A data directory to fill.
    struct DataDirectory(tempfile::TempDir);

    impl DataDirectory {
        /// An empty one.
        fn new() -> Self {
            Self(
                tempfile::tempdir()
                    .expect("the system's temporary directory takes new directories"),
            )
        }

        /// Writes a PNG `pixels` wide at `relative`, colored `color`.
        fn picture(&self, relative: &str, pixels: u32, color: Color) {
            let path = self.0.path().join(relative);
            std::fs::create_dir_all(path.parent().expect("a file's path has a directory"))
                .expect("a test's temporary directory takes directories");
            let mut pixmap = Pixmap::new(pixels, pixels).expect("the size is not empty");
            pixmap.fill(color.to_skia());
            pixmap
                .save_png(&path)
                .expect("a test's temporary directory takes files");
        }

        /// Writes `text` at `relative`.
        fn file(&self, relative: &str, text: &str) {
            let path = self.0.path().join(relative);
            std::fs::create_dir_all(path.parent().expect("a file's path has a directory"))
                .expect("a test's temporary directory takes directories");
            std::fs::write(path, text).expect("a test's temporary directory takes files");
        }

        /// A store looking only here.
        fn store(&self) -> IconStore {
            IconStore::new(vec![self.0.path().to_path_buf()])
        }
    }

    /// Returns the color of the middle of `icon`.
    fn middle(icon: &Icon) -> (u8, u8, u8) {
        let size = icon.size();
        let pixel = icon
            .pixels()
            .pixel(size / 2, size / 2)
            .expect("the point is within the picture")
            .demultiply();
        (pixel.red(), pixel.green(), pixel.blue())
    }

    #[test]
    fn the_closest_size_at_least_as_big_is_chosen() {
        let data = DataDirectory::new();
        data.picture(
            "icons/hicolor/16x16/apps/editor.png",
            16,
            Color::rgb(255, 0, 0),
        );
        data.picture(
            "icons/hicolor/32x32/apps/editor.png",
            32,
            Color::rgb(0, 255, 0),
        );
        data.picture(
            "icons/hicolor/64x64/apps/editor.png",
            64,
            Color::rgb(0, 0, 255),
        );
        let mut store = data.store();
        let icon = store
            .named("editor", 18)
            .expect("the test installed the icon");
        assert_eq!(icon.size(), 18);
        assert_eq!(middle(&icon), (0, 255, 0), "32 is the closest above 18");
        let big = store
            .named("editor", 100)
            .expect("the test installed the icon");
        assert_eq!(middle(&big), (0, 0, 255), "none is that big: the biggest");
    }

    #[test]
    fn a_scalable_icon_beats_resizing_a_picture_but_not_an_exact_size() {
        let data = DataDirectory::new();
        data.picture(
            "icons/hicolor/16x16/apps/editor.png",
            16,
            Color::rgb(255, 0, 0),
        );
        data.picture(
            "icons/hicolor/256x256/apps/editor.png",
            256,
            Color::rgb(0, 255, 0),
        );
        data.file(
            "icons/hicolor/scalable/apps/editor.svg",
            "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"10\" height=\"10\">\
             <rect width=\"10\" height=\"10\" fill=\"#0000ff\"/></svg>",
        );
        let mut store = data.store();
        let drawn = store
            .named("editor", 18)
            .expect("the test installed the icon");
        assert_eq!(drawn.size(), 18);
        assert_eq!(middle(&drawn), (0, 0, 255), "the SVG, drawn at 18");
        let exact = store
            .named("editor", 16)
            .expect("the test installed the icon");
        assert_eq!(middle(&exact), (255, 0, 0), "a picture exactly 16");
    }

    #[test]
    fn an_app_id_finds_its_icon_through_its_desktop_entry() {
        let data = DataDirectory::new();
        data.picture(
            "icons/hicolor/48x48/apps/utilities-terminal.png",
            48,
            Color::rgb(255, 0, 0),
        );
        data.file(
            "applications/org.example.Terminal.desktop",
            "[Desktop Entry]\nName=Terminal\nIcon=utilities-terminal\n\
             [Desktop Action new]\nIcon=other\n",
        );
        data.file(
            "applications/legacy.desktop",
            "[Desktop Entry]\nIcon=utilities-terminal\nStartupWMClass=XTerm\n",
        );
        let mut store = data.store();
        for app_id in ["org.example.Terminal", "terminal", "xterm"] {
            assert!(store.app_icon(app_id, 20).is_some(), "{app_id}");
        }
        assert!(store.app_icon("nothing", 20).is_none());
    }

    #[test]
    fn an_xpm_in_pixmaps_is_an_icon_found_through_the_desktop_entry() {
        // How xterm installs its icon: an XPM in pixmaps, named by an entry
        // that matches the window's class.
        let data = DataDirectory::new();
        data.file(
            "pixmaps/xterm-color_48x48.xpm",
            "/* XPM */\nstatic char *icon[] = {\n\"2 2 2 1\",\n\"a c #ff0000\",\n\"b c None\",\n\
             \"ab\",\n\"ba\"\n};\n",
        );
        data.file(
            "applications/xterm.desktop",
            "[Desktop Entry]\nIcon=xterm-color_48x48\nStartupWMClass=XTerm\n",
        );
        let icon = data
            .store()
            .app_icon("XTerm", 20)
            .expect("the XPM is found and read");
        let pixel = icon
            .pixels()
            .pixel(2, 2)
            .expect("the point is within the picture");
        assert_eq!(
            (pixel.red(), pixel.green(), pixel.blue(), pixel.alpha()),
            (255, 0, 0, 255),
            "the red half, opaque"
        );
        let corner = icon
            .pixels()
            .pixel(17, 2)
            .expect("the point is within the picture");
        assert_eq!(corner.alpha(), 0, "the None half is clear");
    }

    #[test]
    fn without_an_entry_the_app_id_is_tried_as_a_name() {
        let data = DataDirectory::new();
        data.picture("pixmaps/kitty.png", 32, Color::rgb(255, 0, 0));
        assert!(data.store().app_icon("kitty", 20).is_some());
    }

    #[test]
    fn an_application_s_own_icons_come_first_and_status_icons_are_found() {
        let data = DataDirectory::new();
        data.picture(
            "icons/hicolor/22x22/status/network.png",
            22,
            Color::rgb(255, 0, 0),
        );
        let own = DataDirectory::new();
        own.picture("network.png", 22, Color::rgb(0, 0, 255));
        let mut store = data.store();
        let shared = store
            .named("network", 22)
            .expect("found among status icons");
        assert_eq!(middle(&shared), (255, 0, 0));
        let mine = store
            .named_in("network", 22, Some(own.0.path()))
            .expect("found in its own directory");
        assert_eq!(middle(&mine), (0, 0, 255));
    }

    #[test]
    fn lookups_are_kept_until_forgotten() {
        let data = DataDirectory::new();
        let mut store = data.store();
        assert!(store.named("late", 20).is_none());
        data.picture("pixmaps/late.png", 32, Color::rgb(255, 0, 0));
        assert!(store.named("late", 20).is_none(), "the miss is kept");
        store.forget();
        assert!(store.named("late", 20).is_some(), "found once forgotten");
    }

    /// Takes in what a background store found, waiting up to a few seconds
    /// for `notified` to say it found something.
    fn await_icons(store: &mut IconStore, notified: &std::sync::mpsc::Receiver<()>) -> bool {
        notified
            .recv_timeout(std::time::Duration::from_secs(5))
            .expect("the thread found something");
        store.receive()
    }

    #[test]
    fn a_background_store_answers_at_once_and_has_the_icon_later() {
        let data = DataDirectory::new();
        data.picture("pixmaps/late.png", 32, Color::rgb(255, 0, 0));
        let (notify, notified) = std::sync::mpsc::channel();
        let notify = std::sync::Mutex::new(notify);
        let mut store = data.store().in_background(move || {
            // The test may have stopped listening; then no one needs telling.
            let _ = notify
                .lock()
                .expect("no holder of the lock panics")
                .send(());
        });
        assert!(store.named("late", 20).is_none(), "not found yet");
        assert!(await_icons(&mut store, &notified));
        assert!(store.named("late", 20).is_some(), "found, and kept");
    }

    #[test]
    fn a_background_store_finds_an_application_by_its_entry() {
        let data = DataDirectory::new();
        data.picture("pixmaps/editor.png", 32, Color::rgb(0, 255, 0));
        data.file(
            "applications/edit.desktop",
            "[Desktop Entry]\nName=Edit\nIcon=editor\n",
        );
        let (notify, notified) = std::sync::mpsc::channel();
        let notify = std::sync::Mutex::new(notify);
        let mut store = data.store().in_background(move || {
            // The test may have stopped listening; then no one needs telling.
            let _ = notify
                .lock()
                .expect("no holder of the lock panics")
                .send(());
        });
        assert!(store.app_icon("edit", 20).is_none());
        assert!(await_icons(&mut store, &notified));
        assert!(store.app_icon("edit", 20).is_some());
        assert!(store.app_icon("nothing", 20).is_none());
    }

    #[test]
    fn a_background_store_forgets_what_it_found_and_what_was_on_its_way() {
        let data = DataDirectory::new();
        let (notify, notified) = std::sync::mpsc::channel();
        let notify = std::sync::Mutex::new(notify);
        let mut store = data.store().in_background(move || {
            // The test may have stopped listening; then no one needs telling.
            let _ = notify
                .lock()
                .expect("no holder of the lock panics")
                .send(());
        });
        assert!(store.named("late", 20).is_none());
        // The answer to the first asking is on its way when it is forgotten:
        // the picture exists only afterwards.
        store.forget();
        data.picture("pixmaps/late.png", 32, Color::rgb(255, 0, 0));
        assert!(store.named("late", 20).is_none());
        let mut found = false;
        while !found {
            found = await_icons(&mut store, &notified);
        }
        assert!(store.named("late", 20).is_some());
    }

    #[test]
    fn a_background_store_gives_another_size_while_it_looks_for_a_new_one() {
        let data = DataDirectory::new();
        data.picture("pixmaps/editor.png", 64, Color::rgb(0, 255, 0));
        data.file(
            "applications/edit.desktop",
            "[Desktop Entry]\nName=Edit\nIcon=editor\n",
        );
        let (notify, notified) = std::sync::mpsc::channel();
        let notify = std::sync::Mutex::new(notify);
        let mut store = data.store().in_background(move || {
            // The test may have stopped listening; then no one needs telling.
            let _ = notify
                .lock()
                .expect("no holder of the lock panics")
                .send(());
        });
        assert!(store.named("editor", 20).is_none());
        assert!(store.app_icon("edit", 20).is_none());
        while store.pending() > 0 {
            await_icons(&mut store, &notified);
        }
        let size = |icon: Option<Icon>| icon.map(|icon| icon.size());
        assert_eq!(size(store.named("editor", 40)), Some(20));
        assert_eq!(size(store.app_icon("edit", 40)), Some(20));
        while store.pending() > 0 {
            await_icons(&mut store, &notified);
        }
        assert_eq!(size(store.named("editor", 40)), Some(40));
        assert_eq!(size(store.app_icon("edit", 40)), Some(40));
    }

    #[test]
    fn a_background_store_shows_what_it_had_until_it_has_looked_again() {
        let data = DataDirectory::new();
        data.picture("pixmaps/editor.png", 32, Color::rgb(0, 255, 0));
        let (notify, notified) = std::sync::mpsc::channel();
        let notify = std::sync::Mutex::new(notify);
        let mut store = data.store().in_background(move || {
            // The test may have stopped listening; then no one needs telling.
            let _ = notify
                .lock()
                .expect("no holder of the lock panics")
                .send(());
        });
        assert!(store.named("editor", 20).is_none());
        assert!(await_icons(&mut store, &notified));
        std::fs::remove_file(data.0.path().join("pixmaps/editor.png"))
            .expect("the file was made before it is removed");
        store.forget();
        assert!(store.named("editor", 20).is_some(), "not blank meanwhile");
        assert!(await_icons(&mut store, &notified), "its going is news");
        assert!(store.named("editor", 20).is_none());
    }

    /// An `index.theme` listing `directories` (path, size, scalable), and
    /// inheriting `inherits`.
    fn index(inherits: &str, directories: &[(&str, u32, bool)]) -> String {
        let mut text = format!(
            "[Icon Theme]\nName=T\nInherits={inherits}\nDirectories={}\n",
            directories
                .iter()
                .map(|(path, ..)| *path)
                .collect::<Vec<_>>()
                .join(",")
        );
        for (path, size, is_scalable) in directories {
            let kind = if *is_scalable { "Scalable" } else { "Fixed" };
            writeln!(text, "[{path}]\nSize={size}\nType={kind}").expect("a string takes text");
        }
        text
    }

    #[test]
    fn a_theme_the_settings_name_is_looked_in_with_what_it_inherits() {
        let data = DataDirectory::new();
        data.file(
            "icons/Fancy/index.theme",
            &index("Base", &[("big", 48, false)]),
        );
        data.file(
            "icons/Base/index.theme",
            &index("", &[("apps/32", 32, false)]),
        );
        data.picture("icons/Base/apps/32/editor.png", 32, Color::rgb(255, 0, 0));
        data.picture("icons/Fancy/big/viewer.png", 48, Color::rgb(0, 255, 0));
        let mut store = data.store();
        store.set_theme(Some("Fancy".to_owned()));
        assert_eq!(
            middle(&store.named("viewer", 20).expect("the theme's own")),
            (0, 255, 0)
        );
        assert_eq!(
            middle(
                &store
                    .named("editor", 20)
                    .expect("the test installed the icon")
            ),
            (255, 0, 0)
        );
    }

    #[test]
    fn an_icon_only_some_other_installed_theme_has_is_still_found() {
        let data = DataDirectory::new();
        data.file(
            "icons/Elsewhere/index.theme",
            &index("", &[("apps/48", 48, false)]),
        );
        data.picture(
            "icons/Elsewhere/apps/48/tool.png",
            48,
            Color::rgb(0, 0, 255),
        );
        let mut store = data.store();
        assert_eq!(
            middle(&store.named("tool", 20).expect("found in any theme")),
            (0, 0, 255)
        );
    }

    #[test]
    fn a_themes_index_decides_where_its_pictures_are() {
        // Not the hicolor layout: sizes in directories named otherwise.
        let data = DataDirectory::new();
        data.file(
            "icons/Odd/index.theme",
            &index("", &[("small", 16, false), ("large", 64, false)]),
        );
        data.picture("icons/Odd/small/x.png", 16, Color::rgb(255, 0, 0));
        data.picture("icons/Odd/large/x.png", 64, Color::rgb(0, 255, 0));
        let mut store = data.store();
        store.set_theme(Some("Odd".to_owned()));
        assert_eq!(
            middle(&store.named("x", 16).expect("the test installed the icon")),
            (255, 0, 0)
        );
        assert_eq!(
            middle(&store.named("x", 40).expect("the test installed the icon")),
            (0, 255, 0)
        );
    }

    #[test]
    fn an_icon_is_found_without_the_extension_it_was_given_and_in_lower_case() {
        let data = DataDirectory::new();
        data.picture("pixmaps/firefox.png", 32, Color::rgb(255, 0, 0));
        let mut store = data.store();
        assert!(store.named("firefox.png", 20).is_some(), "an extension");
        assert!(store.named("Firefox", 20).is_some(), "a class in capitals");
        assert!(store.app_icon("Firefox", 20).is_some(), "as an app id");
    }

    #[test]
    fn pictures_of_other_formats_are_read_from_pixmaps() {
        let data = DataDirectory::new();
        data.picture("pixmaps/a.png", 16, Color::rgb(255, 0, 0));
        let png = std::fs::read(data.0.path().join("pixmaps/a.png"))
            .expect("the file was written before it is read");
        // The same picture in a format picked by its contents, not its name.
        std::fs::write(data.0.path().join("pixmaps/b.ico"), &png)
            .expect("a test's temporary directory takes files");
        std::fs::write(data.0.path().join("pixmaps/c.jpeg"), &png)
            .expect("a test's temporary directory takes files");
        let mut store = data.store();
        assert!(store.named("b", 16).is_some(), "an .ico");
        assert!(store.named("c", 16).is_some(), "a .jpeg");
    }

    #[test]
    fn an_entry_is_found_by_the_program_it_runs_and_by_its_name() {
        let data = DataDirectory::new();
        data.picture("pixmaps/shot.png", 32, Color::rgb(255, 0, 0));
        data.picture("pixmaps/pad.png", 32, Color::rgb(0, 255, 0));
        data.file(
            "applications/screenshooter.desktop",
            "[Desktop Entry]\nName=Screenshot Tool\n\
             Exec=env GDK_BACKEND=x11 /usr/bin/flameshot %U\nIcon=shot\n",
        );
        data.file(
            "applications/notes.desktop",
            "[Desktop Entry]\nName=Scratch Pad\nExec=notes\nIcon=pad\n",
        );
        let mut store = data.store();
        assert_eq!(
            middle(&store.app_icon("flameshot", 20).expect("by Exec")),
            (255, 0, 0)
        );
        assert_eq!(
            middle(&store.app_icon("scratch pad", 20).expect("by Name")),
            (0, 255, 0)
        );
    }

    #[test]
    fn the_application_comes_before_the_things_run_with_its_program() {
        // A browser's installed web apps run the browser with arguments, and
        // may be listed first; the browser's own entry is the plain one.
        let data = DataDirectory::new();
        data.picture("pixmaps/app.png", 32, Color::rgb(255, 0, 0));
        data.picture("pixmaps/web.png", 32, Color::rgb(0, 255, 0));
        data.file(
            "applications/browser-web-app.desktop",
            "[Desktop Entry]\nName=Torrents\nExec=/opt/browser/browser --app-id=abc\nIcon=web\n",
        );
        data.file(
            "applications/browser.desktop",
            "[Desktop Entry]\nName=Browser\nExec=browser %U\nIcon=app\n",
        );
        let mut store = data.store();
        assert_eq!(
            middle(&store.app_icon("browser", 20).expect("by Exec")),
            (255, 0, 0)
        );
        // With no plain entry, one that runs it with arguments still serves.
        let only = DataDirectory::new();
        only.picture("pixmaps/web.png", 32, Color::rgb(0, 255, 0));
        only.file(
            "applications/web-app.desktop",
            "[Desktop Entry]\nExec=browser --app-id=abc\nIcon=web\n",
        );
        assert!(only.store().app_icon("browser", 20).is_some());
    }

    #[test]
    fn an_entry_in_a_subdirectory_of_applications_is_found() {
        let data = DataDirectory::new();
        data.picture("pixmaps/k.png", 32, Color::rgb(255, 0, 0));
        data.file("applications/kde/kate.desktop", "[Desktop Entry]\nIcon=k\n");
        assert!(data.store().app_icon("kate", 20).is_some());
    }

    #[test]
    fn the_gtk_settings_name_the_icon_theme() {
        let config = DataDirectory::new();
        config.file(
            "gtk-3.0/settings.ini",
            "[Settings]\ngtk-theme-name=Adwaita\ngtk-icon-theme-name = Papirus\n",
        );
        assert_eq!(
            IconStore::gtk_icon_theme(config.0.path()),
            Some("Papirus".to_owned())
        );
        assert_eq!(IconStore::gtk_icon_theme(Path::new("/nonexistent")), None);
    }

    #[test]
    fn a_theme_set_and_then_unset_goes_back_to_the_gtk_settings_one() {
        let mut store = IconStore {
            files_theme: Some("Papirus".to_owned()),
            ..IconStore::default()
        };
        store.set_theme(Some("Adwaita".to_owned()));
        assert_eq!(store.theme.as_deref(), Some("Adwaita"));
        store.set_theme(None);
        assert_eq!(store.theme.as_deref(), Some("Papirus"));
    }

    #[test]
    fn the_program_an_exec_line_runs_is_named() {
        for (exec, program) in [
            ("kitty", "kitty"),
            ("/usr/bin/kitty --single-instance %U", "kitty"),
            ("env A=1 B=2 firefox %u", "firefox"),
        ] {
            assert_eq!(
                DesktopEntryIconKeys::program_of(exec).as_deref(),
                Some(program),
                "{exec}"
            );
        }
    }
}
