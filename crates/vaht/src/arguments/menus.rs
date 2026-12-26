//! `vaht menus`: the menus, and the actions that open them.

/// What `vaht menus` does.
///
/// An item is JSON with the keys `menus.toml` gives one, each a word of its
/// own: `'{"label": "kitty", "command": "exec kitty"}' '{"separator": true}'`.
/// Setting a built-in menu's name changes it, and removing the file's menu of
/// that name brings the built-in one back. Changes are made in place: `vaht
/// config save` writes them, `vaht config revert menus` drops them.
#[derive(Debug, Clone, clap::Subcommand)]
pub enum MenusCommand {
    /// Lists every menu: its name, then its title and items as JSON, tabs
    /// between.
    ///
    /// A built-in menu the file does not change says so last. Then a line
    /// `opens`, the action and the menu it opens for each action.
    List,
    /// Adds a menu, or puts one in place of the file's of that name.
    Set {
        /// The menu's name.
        menu: String,
        /// The items, top to bottom.
        #[arg(value_parser = MenusCommand::item)]
        items: Vec<serde_json::Value>,
        /// The title shown above them.
        #[arg(long)]
        title: Option<String>,
    },
    /// Removes the file's menu of this name.
    Remove {
        /// The menu's name.
        menu: String,
    },
    /// Gives a menu of the file another name, in every item that opens it.
    Rename {
        /// The name it has.
        from: String,
        /// The name it is to have.
        to: String,
    },
    /// Makes an action open another menu.
    ///
    /// `vaht menus opens root games` has `root-menu` open `games`; with no
    /// menu, the action opens the menu of its own name again.
    Opens {
        /// The action.
        action: MenuActionArgument,
        /// The menu it is to open.
        menu: Option<String>,
    },
    /// Takes away every menu of the file: vaht's built-in ones remain.
    RestoreBuiltIn,
}

impl MenusCommand {
    /// Returns the request as the protocol writes it.
    #[must_use]
    pub fn to_request(&self) -> vaht_ipc::Request {
        use vaht_ipc::MenuEdit;
        let edit = match self.clone() {
            Self::List => return vaht_ipc::Request::MenusRead {},
            Self::Set { menu, items, title } => MenuEdit::Set { menu, title, items },
            Self::Remove { menu } => MenuEdit::Remove { menu },
            Self::Rename { from, to } => MenuEdit::Rename { from, to },
            Self::Opens { action, menu } => MenuEdit::Opens {
                action: action.to_action(),
                menu,
            },
            Self::RestoreBuiltIn => MenuEdit::RestoreBuiltIn {},
        };
        vaht_ipc::Request::MenusEdit { edits: vec![edit] }
    }

    /// Reads an item given on the command line.
    fn item(text: &str) -> Result<serde_json::Value, String> {
        serde_json::from_str(text).map_err(|error| format!("not JSON: {error}"))
    }
}

/// An action that opens a menu.
#[derive(Debug, Clone, Copy, PartialEq, Eq, clap::ValueEnum)]
pub enum MenuActionArgument {
    /// `root-menu`.
    Root,
    /// `window-menu`.
    Window,
    /// `workspace-menu`.
    Workspace,
}

impl MenuActionArgument {
    /// Returns the action as the protocol writes it.
    const fn to_action(self) -> vaht_ipc::MenuAction {
        match self {
            Self::Root => vaht_ipc::MenuAction::Root,
            Self::Window => vaht_ipc::MenuAction::Window,
            Self::Workspace => vaht_ipc::MenuAction::Workspace,
        }
    }
}
